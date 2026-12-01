//! Pinned multi-format decoder. It only writes stdout; Rust owns every output path.
use super::*;
use std::{collections::BTreeMap, sync::mpsc};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Format {
    Zip,
    SevenZip,
    Rar,
    Rar5,
}
impl Format {
    fn handler(self) -> &'static str {
        match self {
            Self::Zip => "zip",
            Self::SevenZip => "7z",
            Self::Rar => "rar",
            Self::Rar5 => "rar5",
        }
    }
}
pub(super) fn detect(file: &mut File) -> Result<Format> {
    file.rewind().map_err(|e| e.to_string())?;
    let mut bytes = [0; 8];
    let size = file.read(&mut bytes).map_err(|e| e.to_string())?;
    file.rewind().map_err(|e| e.to_string())?;
    if size >= 4 && matches!(&bytes[..4], b"PK\x03\x04" | b"PK\x05\x06" | b"PK\x06\x06") {
        return Ok(Format::Zip);
    }
    if size >= 6 && bytes[..6] == [0x37, 0x7a, 0xbc, 0xaf, 0x27, 0x1c] {
        return Ok(Format::SevenZip);
    }
    if size >= 7 && &bytes[..7] == b"Rar!\x1a\x07\0" {
        return Ok(Format::Rar);
    }
    if size == 8 && &bytes == b"Rar!\x1a\x07\x01\0" {
        return Ok(Format::Rar5);
    }
    Err("Unsupported archive. Choose ZIP, 7z or RAR; formats are identified from contents, not the filename. Self-extracting executables and split volumes are not supported.".into())
}

pub(super) struct Entry {
    pub path: PathBuf,
    pub directory: bool,
    pub size: u64,
    pub crc: Option<u32>,
}
pub(super) struct Decoder {
    executable: PathBuf,
    _locks: Vec<File>,
    deadline: Instant,
}

impl Decoder {
    pub fn new(
        home: &Path,
        scanner: &mut impl Scanner,
        control: &ImportControl,
        deadline: Instant,
    ) -> Result<Self> {
        let runtime = home.ancestors().take(6).map(|p| p.join("runtime/7zip"))
            .find(|p| p.join("7z.exe").is_file())
            .ok_or("Archive runtime is missing. Run scripts/setup-archive-tools.ps1, then retry. Standard ZIP Store/Deflate imports do not need this runtime.")?;
        plain_ancestors(&runtime)?;
        for entry in fs::read_dir(&runtime).map_err(|e| e.to_string())? {
            let name = entry
                .map_err(|e| e.to_string())?
                .file_name()
                .to_string_lossy()
                .to_ascii_lowercase();
            if !matches!(
                name.as_str(),
                "7z.exe" | "7z.dll" | "license.txt" | "history.txt"
            ) {
                return Err("Archive runtime contains unexpected files. Reinstall the project archive runtime.".into());
            }
        }
        let mut locks = Vec::new();
        for (name, expected) in [
            (
                "7z.exe",
                "dc0493429fe28136fcb177a0e77c9875cbb3b0bff5f2f8eeba4df302e98cef76",
            ),
            (
                "7z.dll",
                "500db9eb17f3c21b729ba41dd02ecfe1823da05028c7e4ba129084cc74cc364e",
            ),
        ] {
            let path = runtime.join(name);
            plain_ancestors(&path)?;
            let mut file = locked_read(&path).map_err(|e| format!("Archive runtime is incomplete: {e}. Re-run scripts/setup-archive-tools.ps1 to repair it."))?;
            if digest_reader(&mut file, control)? != expected {
                return Err(format!("Archive runtime integrity check failed for {name}. Re-run scripts/setup-archive-tools.ps1."));
            }
            locks.push(file);
        }
        scanner.scan(&runtime)?;
        Ok(Self {
            executable: runtime.join("7z.exe"),
            _locks: locks,
            deadline,
        })
    }

    pub fn entries(
        &self,
        archive: &Path,
        format: Format,
        control: &ImportControl,
    ) -> Result<Vec<Entry>> {
        let args = vec![
            "l".into(),
            "-slt".into(),
            format!("-t{}", format.handler()),
            "--".into(),
            native_path(archive),
        ];
        let (_, _, bytes) = self.run(&args, None, 8 * 1024 * 1024, control)?;
        let text = String::from_utf8(bytes).map_err(|_| "Archive listing is not valid UTF-8")?;
        parse_listing(&text, format)
    }

    pub fn extract(
        &self,
        archive: &Path,
        format: Format,
        entry: &Entry,
        output: File,
        control: &ImportControl,
    ) -> Result<()> {
        let name = entry
            .path
            .to_str()
            .ok_or("Archive name cannot be represented safely")?;
        let args = vec![
            "x".into(),
            "-so".into(),
            "-bso0".into(),
            format!("-t{}", format.handler()),
            "--".into(),
            native_path(archive),
            name.into(),
        ];
        let (size, crc, _) = self.run(&args, Some(output), entry.size, control)?;
        if size != entry.size || entry.crc.is_some_and(|expected| expected != crc) {
            return Err("Extracted archive member did not match its listed size/checksum. Nothing was imported.".into());
        }
        Ok(())
    }

    #[cfg(windows)]
    fn run(
        &self,
        args: &[String],
        output: Option<File>,
        limit: u64,
        control: &ImportControl,
    ) -> Result<(u64, u32, Vec<u8>)> {
        use std::os::windows::process::CommandExt;
        control.check()?;
        if Instant::now() >= self.deadline {
            return Err("Archive batch exceeded its 30-minute decoding deadline.".into());
        }
        let mut command = Command::new(&self.executable);
        // Switches precede '--'; no shell and no caller-supplied command switches.
        command
            .args([
                "-sccUTF-8",
                "-bsp0",
                "-bse2",
                "-spd",
                "-ssc",
                "-r-",
                "-mmt=2",
                "-smemx1g",
            ])
            .current_dir(self.executable.parent().unwrap())
            .creation_flags(0x08000000)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        // RAR5 rejects memuse as an unsupported property; its decoder limit is
        // smemx above. The Windows process memory cap applies to every format.
        if args.iter().any(|arg| arg == "-t7z" || arg == "-tzip") {
            command.arg("-mmemuse=1g");
        }
        command.args(args);
        let (mut child, guard) = job_limits::Limits::new()
            .process_memory(2 * 1024 * 1024 * 1024)
            .spawn(&mut command)
            .map_err(|e| format!("Cannot start memory-limited archive decoder: {e}"))?;
        let stdout = child.stdout.take().ok_or("Missing decoder stdout")?;
        let stderr = child.stderr.take().ok_or("Missing decoder stderr")?;
        let (sender, receiver) = mpsc::channel();
        let control_out = control.clone();
        let out_sender = sender.clone();
        let out_thread = std::thread::spawn(move || {
            let _ = out_sender.send((true, capture(stdout, output, limit, &control_out)));
        });
        let control_err = control.clone();
        let err_thread = std::thread::spawn(move || {
            let _ = sender.send((false, capture(stderr, None, 64 * 1024, &control_err)));
        });
        let mut out = None;
        let mut err = None;
        let mut status = None;
        let result = loop {
            if let Err(error) = control.check() {
                break Err(error);
            }
            if Instant::now() >= self.deadline {
                break Err("Archive batch exceeded its 30-minute decoding deadline.".into());
            }
            while let Ok((is_out, value)) = receiver.try_recv() {
                if is_out {
                    out = Some(value);
                } else {
                    err = Some(value);
                }
            }
            if let Some(Err(error)) = out.as_ref().or_else(|| err.as_ref().filter(|v| v.is_err())) {
                break Err(error.clone());
            }
            if err.as_ref().is_some_and(|v| v.is_err()) {
                break Err("Archive error output exceeded its limit.".into());
            }
            match child.try_wait() {
                Ok(Some(value)) => status = Some(value),
                Ok(None) => {}
                Err(error) => break Err(error.to_string()),
            }
            if let (Some(status), Some(out), Some(err)) = (status, out.as_ref(), err.as_ref()) {
                if !status.success() {
                    let detail = err
                        .as_ref()
                        .map(|v| {
                            String::from_utf8_lossy(&v.2)
                                .chars()
                                .take(1200)
                                .collect::<String>()
                        })
                        .unwrap_or_default();
                    break Err(format!("Archive decoding failed (damaged, encrypted, split or over resource limits): {detail}"));
                }
                break out.clone();
            }
            std::thread::sleep(Duration::from_millis(20));
        };
        // Kill-on-close also closes pipe writers before joining reader threads.
        drop(guard);
        let _ = child.wait();
        let _ = out_thread.join();
        let _ = err_thread.join();
        result
    }
    #[cfg(not(windows))]
    fn run(
        &self,
        _: &[String],
        _: Option<File>,
        _: u64,
        _: &ImportControl,
    ) -> Result<(u64, u32, Vec<u8>)> {
        Err("Multi-format decoding currently requires Windows.".into())
    }
}

fn native_path(path: &Path) -> String {
    path.to_string_lossy()
        .strip_prefix("\\\\?\\")
        .unwrap_or(&path.to_string_lossy())
        .to_owned()
}

fn capture(
    mut reader: impl Read,
    mut output: Option<File>,
    limit: u64,
    control: &ImportControl,
) -> Result<(u64, u32, Vec<u8>)> {
    let mut length = 0_u64;
    let mut crc = crc32fast::Hasher::new();
    let mut bytes = Vec::new();
    let mut buffer = [0; 128 * 1024];
    loop {
        control.check()?;
        let count = reader.read(&mut buffer).map_err(|e| e.to_string())?;
        if count == 0 {
            break;
        }
        length += count as u64;
        if length > limit {
            return Err("Archive decoder exceeded the allowed output size.".into());
        }
        crc.update(&buffer[..count]);
        if let Some(file) = &mut output {
            file.write_all(&buffer[..count])
                .map_err(|e| format!("Cannot write extracted file: {e}"))?;
        } else {
            bytes.extend_from_slice(&buffer[..count]);
        }
    }
    Ok((length, crc.finalize(), bytes))
}

fn fields(record: &str) -> Result<BTreeMap<&str, &str>> {
    let mut map = BTreeMap::new();
    for line in record.lines().filter(|line| !line.is_empty()) {
        let (key, value) = line
            .split_once(" = ")
            .ok_or("Ambiguous archive listing metadata")?;
        if map.insert(key, value).is_some() {
            return Err("Duplicate archive listing metadata".into());
        }
    }
    Ok(map)
}

fn parse_listing(text: &str, format: Format) -> Result<Vec<Entry>> {
    let text = text.replace("\r\n", "\n");
    let (header, content) = text
        .split_once("\n----------\n")
        .ok_or("Archive listing is incomplete or encrypted")?;
    let (_, header) = header
        .rsplit_once("\n--\n")
        .ok_or("Archive listing has no format header")?;
    let meta = fields(header)?;
    if !meta
        .get("Type")
        .is_some_and(|v| v.eq_ignore_ascii_case(format.handler()))
    {
        return Err("Archive format disagrees with its signature.".into());
    }
    if meta.iter().any(|(key, value)| {
        (key.contains("Volume") && *value != "1" && *value != "-")
            || (key.contains("Encrypted") && *value == "+")
    }) {
        return Err("Split or encrypted archives are unsupported.".into());
    }
    let mut entries = Vec::new();
    let mut names = HashSet::new();
    let mut files = HashSet::new();
    for record in content.split("\n\n").filter(|s| !s.trim().is_empty()) {
        if entries.len() >= MAX_ENTRIES {
            return Err("Archive has more than 4,096 entries.".into());
        }
        let meta = fields(record)?;
        let path = safe_name(meta.get("Path").ok_or("Missing archive member name")?)?;
        let attributes = meta.get("Attributes").copied().unwrap_or("");
        if meta.get("Encrypted").is_some_and(|v| *v != "-")
            || meta.iter().any(|(key, value)| {
                (key.contains("Link")
                    || key.contains("Reparse")
                    || key.contains("Anti")
                    || key.starts_with("Split"))
                    && !value.is_empty()
                    && *value != "-"
            })
            || attributes
                .split_whitespace()
                .any(|p| p.starts_with(['l', 'b', 'c', 'p', 's']))
        {
            return Err(
                "Encrypted entries, links, special files and split members are unsupported.".into(),
            );
        }
        let directory =
            meta.get("Folder").is_some_and(|v| *v == "+") || attributes.starts_with('D');
        let size: u64 = meta
            .get("Size")
            .ok_or("Missing archive member size")?
            .parse()
            .map_err(|_| "Invalid archive member size")?;
        if size > MAX_FILE {
            return Err("Archive member exceeds 32 GiB.".into());
        }
        let key = path.to_string_lossy().replace('\\', "/").to_lowercase();
        if !names.insert(key.clone()) {
            return Err("Archive has duplicate/case-colliding paths.".into());
        }
        if !directory {
            files.insert(key);
        }
        let crc = meta
            .get("CRC")
            .filter(|v| !v.is_empty())
            .map(|v| {
                u32::from_str_radix(v, 16).map_err(|_| "Invalid archive member CRC".to_owned())
            })
            .transpose()?;
        entries.push(Entry {
            path,
            directory,
            size,
            crc,
        });
    }
    for entry in &entries {
        for parent in entry
            .path
            .ancestors()
            .skip(1)
            .filter(|p| !p.as_os_str().is_empty())
        {
            if files.contains(&parent.to_string_lossy().replace('\\', "/").to_lowercase()) {
                return Err("Archive has a file/directory collision.".into());
            }
        }
    }
    Ok(entries)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn listing(content: &str) -> String {
        format!("7-Zip\n\n--\nPath = staged.zip\nType = 7z\n\n----------\n{content}\n")
    }
    #[test]
    fn listing_rejects_ambiguous_metadata_and_unsafe_members() {
        let good =
            "Path = nested/Game.iso\nSize = 4096\nAttributes = A\nCRC = 12345678\nEncrypted = -\n";
        let entries = parse_listing(&listing(good), Format::SevenZip).unwrap();
        assert_eq!(entries[0].size, 4096);
        for value in [
            good.replace("nested/Game.iso", "../escape.iso"),
            good.replace("Encrypted = -", "Encrypted = +"),
            good.replace("Attributes = A", "Attributes = A_ lrwxrwxrwx"),
            format!("{good}Size = 1\n"),
            format!("{good}\n{good}"),
            format!("{good}Unexpected multiline value\n"),
        ] {
            assert!(parse_listing(&listing(&value), Format::SevenZip).is_err());
        }
    }
    #[test]
    fn output_capture_checks_actual_size_and_cancellation() {
        assert!(capture(&b"12345"[..], None, 4, &ImportControl::default()).is_err());
        let control = ImportControl::default();
        control.cancel();
        assert!(capture(&b""[..], None, 10, &control).is_err());
        let result = capture(&b"12345"[..], None, 5, &ImportControl::default()).unwrap();
        assert_eq!(result.0, 5);
        assert_eq!(result.1, crc32fast::hash(b"12345"));
    }

    #[test]
    #[ignore = "Requires the pinned, Defender-scanned local 7-Zip runtime; run explicitly after setup"]
    fn native_decoder_cancellation_and_output_limits_stop_the_child() {
        struct NoScan;
        impl Scanner for NoScan {
            fn scan(&mut self, _: &Path) -> Result<()> {
                Ok(())
            }
        }
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../local/import-review");
        fs::create_dir_all(&root).unwrap();
        let temp = tempfile::tempdir_in(root).unwrap();
        let home = fs::canonicalize(temp.path()).unwrap();
        let control = ImportControl::default();
        let decoder = Decoder::new(
            &home,
            &mut NoScan,
            &control,
            Instant::now() + Duration::from_secs(10),
        )
        .unwrap();
        assert!(decoder
            .run(&["i".into()], None, 1, &control)
            .unwrap_err()
            .contains("output size"));
        let cancel = control.clone();
        let thread = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            cancel.cancel();
        });
        let start = Instant::now();
        assert!(decoder
            .run(&["b".into()], None, 8 * 1024 * 1024, &control)
            .unwrap_err()
            .contains("cancelled"));
        thread.join().unwrap();
        assert!(start.elapsed() < Duration::from_secs(3));
    }
}
