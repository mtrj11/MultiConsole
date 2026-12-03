//! Scanned, bounded archive imports. No archive content is executed.
use crate::{
    detect_console, now_seconds, path_id, save_json, CoreProfile, Game, ImportResult, Result, Store,
};
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    fs::{self, File, OpenOptions},
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};
use tempfile::TempDir;

#[path = "archive_formats.rs"]
mod formats;
#[path = "archive_sets.rs"]
mod sets;
pub(crate) use sets::hide_companions;

const MAX_ENTRIES: usize = 4096;
const MAX_FILE: u64 = 32 * 1024 * 1024 * 1024;
const MAX_TOTAL: u64 = 64 * 1024 * 1024 * 1024;

#[derive(Clone, Debug, Default)]
pub struct ImportControl(Arc<AtomicBool>);
impl ImportControl {
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Relaxed);
    }
    pub(crate) fn check(&self) -> Result<()> {
        if self.0.load(Ordering::Relaxed) {
            Err("Import cancelled. No games from this batch were added.".into())
        } else {
            Ok(())
        }
    }
}

/// An extracted import stays private until the UI commits the library update.
#[derive(Debug)]
pub struct PreparedZipImport {
    // Windows locks must release before TempDir attempts to remove the files.
    _locked: Vec<File>,
    _staging: TempDir,
    files: Vec<(PathBuf, PathBuf, String)>,
    existing: HashSet<PathBuf>,
    repeated_in_batch: usize,
    control: ImportControl,
    pub result: ImportResult,
}

impl PreparedZipImport {
    /// Publish without overwrites; roll back newly published files if saving fails.
    pub fn commit(self, store: &mut Store) -> Result<(usize, Vec<String>)> {
        let mut published = Vec::new();
        let outcome = (|| {
            for (source, target, _) in &self.files {
                self.control.check()?;
                plain_ancestors(target.parent().ok_or("Missing game directory")?)?;
                fs::create_dir_all(target.parent().unwrap()).map_err(|e| e.to_string())?;
                if target.exists() {
                    plain_ancestors(target)?;
                    if !self.existing.contains(target) {
                        return Err(format!("Import destination appeared during import: {}. Retry; no file was overwritten.", target.display()));
                    }
                    continue;
                }
                // A hard link is atomic, refuses replacement, and stays on the staging volume.
                fs::hard_link(source, target)
                    .map_err(|e| format!("Cannot publish {}: {e}", target.display()))?;
                published.push(target.clone());
            }
            let mut library = store.library.clone();
            let count = library.merge(self.result.games.clone());
            library.validate()?;
            self.control.check()?;
            save_json(&store.home.join("library.json"), &library)?;
            store.library = library;
            Ok(count)
        })();
        match outcome {
            Ok(count) => {
                let duplicates = self.repeated_in_batch + self.result.games.len() - count;
                let mut warnings = self.result.warnings;
                if duplicates > 0 {
                    warnings.push(format!("Skipped {duplicates} duplicate game files already in the library or this batch (identical contents)."));
                }
                Ok((count, warnings))
            }
            Err(mut error) => {
                for path in published {
                    if let Err(cleanup) = fs::remove_file(&path) {
                        error.push_str(&format!(
                            " Recovery file retained at {}: {cleanup}",
                            path.display()
                        ));
                    }
                }
                Err(error)
            }
        }
    }
}

/// Scanned ZIP/7z/RAR import. Raw files and ambiguous game formats use explicit profiles.
pub fn prepare_zip_import(
    paths: &[PathBuf],
    home: &Path,
    profiles: &[CoreProfile],
    progress: impl Fn(&str),
) -> Result<PreparedZipImport> {
    prepare_zip_import_controlled(paths, home, profiles, progress, ImportControl::default())
}

pub fn prepare_zip_import_controlled(
    paths: &[PathBuf],
    home: &Path,
    profiles: &[CoreProfile],
    progress: impl Fn(&str),
    control: ImportControl,
) -> Result<PreparedZipImport> {
    prepare_game_files(paths, home, profiles, None, progress, control)
}

/// Import with content detection, or keep a selected console's disc and folder sets together.
pub fn prepare_game_files(
    paths: &[PathBuf],
    home: &Path,
    profiles: &[CoreProfile],
    selected: Option<&CoreProfile>,
    progress: impl Fn(&str),
    control: ImportControl,
) -> Result<PreparedZipImport> {
    let mut scanner = Defender {
        home,
        control: &control,
        timeout: Duration::from_secs(15 * 60),
        log_folder: "import-logs",
    };
    prepare_with_scanner(
        paths,
        home,
        profiles,
        selected,
        &progress,
        &mut scanner,
        &control,
    )
}

trait Scanner {
    fn scan(&mut self, path: &Path) -> Result<()>;
}

pub(crate) fn scan_update(home: &Path, path: &Path) -> Result<()> {
    plain_ancestors(path)?;
    let _lock = locked_read(path)?;
    Defender {
        home,
        control: &ImportControl::default(),
        timeout: Duration::from_secs(900),
        log_folder: "update-scan-logs",
    }
    .scan(path)
}

/// Scan a staged, verified publisher package before publishing its directory.
pub(crate) fn scan_package_tree(home: &Path, path: &Path, control: &ImportControl) -> Result<()> {
    fn lock_files(path: &Path, locks: &mut Vec<fs::File>, control: &ImportControl) -> Result<()> {
        control.check()?;
        plain_ancestors(path)?;
        if path.is_dir() {
            for entry in fs::read_dir(path).map_err(|e| e.to_string())? {
                lock_files(&entry.map_err(|e| e.to_string())?.path(), locks, control)?;
            }
        } else {
            locks.push(locked_read(path)?);
        }
        Ok(())
    }
    let mut locks = Vec::new();
    lock_files(path, &mut locks, control)?;
    Defender {
        home,
        control,
        timeout: Duration::from_secs(900),
        log_folder: "update-scan-logs",
    }
    .scan(path)
}

/// Fail-closed scan of the exact downloaded bytes before an image decoder sees
/// them. The private staged file is read-locked until the scan has completed.
pub fn scan_thumbnail_bytes(home: &Path, bytes: &[u8], control: &ImportControl) -> Result<()> {
    if bytes.is_empty() || bytes.len() > 16 * 1024 * 1024 {
        return Err("Thumbnail has an invalid size.".into());
    }
    control.check()?;
    let root = home.join("artwork-staging");
    plain_ancestors(&root)?;
    fs::create_dir_all(&root).map_err(|e| e.to_string())?;
    let mut file = tempfile::Builder::new()
        .prefix("scan-")
        .suffix(".download")
        .tempfile_in(&root)
        .map_err(|e| e.to_string())?;
    file.write_all(bytes).map_err(|e| e.to_string())?;
    file.as_file().sync_all().map_err(|e| e.to_string())?;
    let path = file.into_temp_path();
    let _lock = locked_read(&path)?;
    Defender {
        home,
        control,
        timeout: Duration::from_secs(60),
        log_folder: "artwork-scan-logs",
    }
    .scan(&path)
    .map_err(|error| format!("Thumbnail blocked: {error}"))
}

fn prepare_with_scanner(
    paths: &[PathBuf],
    home: &Path,
    profiles: &[CoreProfile],
    selected: Option<&CoreProfile>,
    progress: &impl Fn(&str),
    scanner: &mut impl Scanner,
    control: &ImportControl,
) -> Result<PreparedZipImport> {
    control.check()?;
    if paths.is_empty() || paths.len() > 16 {
        return Err("Choose between 1 and 16 game files or archives.".into());
    }
    let mut archive_bytes = 0_u64;
    for path in paths {
        plain_ancestors(path)?;
        let meta = fs::metadata(path).map_err(|e| e.to_string())?;
        if !meta.is_file() || meta.len() > MAX_FILE {
            return Err("Each file must be a regular file no larger than 32 GiB.".into());
        }
        archive_bytes += meta.len();
        if archive_bytes > MAX_TOTAL {
            return Err("Selected files exceed the 64 GiB batch limit.".into());
        }
    }
    let staging_root = home.join("imports");
    plain_ancestors(&staging_root)?;
    fs::create_dir_all(&staging_root).map_err(|e| e.to_string())?;
    let staging = tempfile::Builder::new()
        .prefix("pending-")
        .tempdir_in(&staging_root)
        .map_err(|e| e.to_string())?;
    let mut prepared = PreparedZipImport {
        _staging: staging,
        files: Vec::new(),
        existing: HashSet::new(),
        repeated_in_batch: 0,
        _locked: Vec::new(),
        control: control.clone(),
        result: ImportResult::default(),
    };
    let mut total = 0_u64;
    let mut identities = HashSet::new();
    let mut skipped_formats = std::collections::BTreeMap::<String, usize>::new();
    let mut support_files = 0;
    let deadline = Instant::now() + Duration::from_secs(30 * 60);
    for (index, path) in paths.iter().enumerate() {
        progress(&format!(
            "Copying file {}/{}: {}",
            index + 1,
            paths.len(),
            path.file_name().unwrap_or_default().to_string_lossy()
        ));
        let archive_path = prepared
            ._staging
            .path()
            .join(format!("archive-{index}.zip"));
        let mut source = locked_read(path)?;
        let mut copy = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&archive_path)
            .map_err(|e| e.to_string())?;
        let copied = bounded_copy(&mut source, &mut copy, MAX_FILE, control)?;
        copy.sync_all().map_err(|e| e.to_string())?;
        drop(copy);
        let mut archive_file = locked_read(&archive_path)?;
        progress("Windows Defender: scanning file…");
        scanner.scan(&archive_path)?;
        control.check()?;
        // Do not parse even the central directory until the scanner succeeds.
        let payload = prepared._staging.path().join(format!("files-{index}"));
        fs::create_dir(&payload).map_err(|e| e.to_string())?;
        let format = formats::detect(&mut archive_file);
        let archived = format.is_ok();
        let entries = if let Err(error) = &format {
            let name = path
                .file_name()
                .and_then(|n| n.to_str())
                .ok_or("Invalid game filename.")?;
            let relative = safe_name(name)?;
            if matches!(sets::ext(path).as_str(), "zip" | "7z" | "rar") {
                return Err(error.clone());
            }
            if sets::loose_companions(path) {
                return Err(format!("{} has companion files. Choose its complete archive or use files in their current folder.",name));
            }
            let target = payload.join(&relative);
            fs::hard_link(&archive_path, &target).map_err(|e| e.to_string())?;
            prepared._locked.push(archive_file);
            if !profiles.iter().any(|p| p.accepts(&target)) && detect_console(&target)?.is_none() {
                return Err(error.clone());
            }
            total = total.checked_add(copied).ok_or("Import size overflow")?;
            if total > MAX_TOTAL {
                return Err("Import exceeds the 64 GiB total limit.".into());
            }
            vec![(relative, false, copied)]
        } else if format == Ok(formats::Format::Zip) {
            progress("Validating ZIP paths and size limits…");
            preflight(&mut archive_file)?;
            let mut archive = zip::ZipArchive::with_config(
                zip::read::Config {
                    archive_offset: zip::read::ArchiveOffset::Known(0),
                },
                archive_file,
            )
            .map_err(|e| format!("Invalid ZIP: {e}"))?;
            if archive.len() > MAX_ENTRIES {
                return Err("ZIP has more than 4,096 entries.".into());
            }
            if archive.has_duplicate_names()
                || archive
                    .has_overlapping_entries()
                    .map_err(|e| e.to_string())?
            {
                return Err("ZIP contains duplicate names or overlapping entries.".into());
            }
            let mut names = HashSet::new();
            let mut file_names = HashSet::new();
            let mut entries = Vec::new();
            for i in 0..archive.len() {
                control.check()?;
                let entry = archive
                    .by_index_raw(i)
                    .map_err(|e| format!("Cannot read ZIP entry: {e}"))?;
                let entry_name = entry.name().map_err(|e| e.to_string())?;
                let relative = safe_name(&entry_name)?;
                let key = relative.to_string_lossy().replace('\\', "/").to_lowercase();
                if !names.insert(key.clone()) {
                    return Err(format!("Duplicate/case-colliding ZIP path: {entry_name}"));
                }
                if entry.encrypted() || entry.is_symlink() {
                    return Err("Encrypted ZIP entries and links are not supported.".into());
                }
                if let Some(mode) = entry.unix_mode() {
                    let kind = mode & 0o170000;
                    if kind != 0 && kind != 0o100000 && kind != 0o040000 {
                        return Err("ZIP contains a non-regular entry.".into());
                    }
                }
                if !entry.is_dir() {
                    file_names.insert(key);
                    total = total.checked_add(entry.size()).ok_or("ZIP size overflow")?;
                    if entry.size() > MAX_FILE || total > MAX_TOTAL {
                        return Err(
                            "Import exceeds the 32 GiB per-file or 64 GiB total extraction limit."
                                .into(),
                        );
                    }
                }
                entries.push((relative, entry.is_dir(), entry.size()));
            }
            for (path, _, _) in &entries {
                for parent in path
                    .ancestors()
                    .skip(1)
                    .filter(|p| !p.as_os_str().is_empty())
                {
                    if file_names
                        .contains(&parent.to_string_lossy().replace('\\', "/").to_lowercase())
                    {
                        return Err("ZIP contains a file/directory path collision.".into());
                    }
                }
            }
            let mut decoder = None;
            for (i, (relative, directory, size)) in entries.iter().enumerate() {
                control.check()?;
                let target = payload.join(relative);
                plain_ancestors(&target)?;
                if *directory {
                    fs::create_dir_all(&target).map_err(|e| e.to_string())?;
                } else {
                    progress(&format!("Extracting file {}/{}…", i + 1, entries.len()));
                    fs::create_dir_all(target.parent().unwrap()).map_err(|e| e.to_string())?;
                    let mut output = OpenOptions::new()
                        .write(true)
                        .create_new(true)
                        .open(&target)
                        .map_err(|e| e.to_string())?;
                    let raw = archive.by_index_raw(i).map_err(|e| e.to_string())?;
                    let method = raw.compression();
                    let crc = raw.crc32();
                    drop(raw);
                    if matches!(
                        method,
                        zip::CompressionMethod::Stored | zip::CompressionMethod::Deflated
                    ) {
                        let mut entry = archive.by_index(i).map_err(|e| e.to_string())?;
                        let written = bounded_copy(&mut entry, &mut output, *size, control)?;
                        if written != *size {
                            return Err("ZIP entry size mismatch.".into());
                        }
                        drop(output);
                    } else {
                        if decoder.is_none() {
                            decoder =
                                Some(formats::Decoder::new(home, scanner, control, deadline)?);
                        }
                        decoder.as_ref().unwrap().extract(
                            &archive_path,
                            formats::Format::Zip,
                            &formats::Entry {
                                path: relative.clone(),
                                directory: false,
                                size: *size,
                                crc: Some(crc),
                            },
                            output,
                            control,
                        )?;
                    }
                    prepared._locked.push(locked_read(&target)?);
                }
            }
            entries
        } else {
            let format = format?;
            progress("Validating archive paths and size limits…");
            let decoder = formats::Decoder::new(home, scanner, control, deadline)?;
            let entries = decoder.entries(&archive_path, format, control)?;
            for entry in &entries {
                total = total
                    .checked_add(entry.size)
                    .ok_or("Archive size overflow")?;
                if total > MAX_TOTAL {
                    return Err("Import exceeds the 64 GiB extraction limit.".into());
                }
            }
            for (i, entry) in entries.iter().enumerate() {
                control.check()?;
                let target = payload.join(&entry.path);
                plain_ancestors(&target)?;
                if entry.directory {
                    fs::create_dir_all(&target).map_err(|e| e.to_string())?;
                } else {
                    progress(&format!("Extracting file {}/{}…", i + 1, entries.len()));
                    fs::create_dir_all(target.parent().unwrap()).map_err(|e| e.to_string())?;
                    let output = OpenOptions::new()
                        .write(true)
                        .create_new(true)
                        .open(&target)
                        .map_err(|e| e.to_string())?;
                    decoder.extract(&archive_path, format, entry, output, control)?;
                    prepared._locked.push(locked_read(&target)?);
                }
            }
            entries
                .into_iter()
                .map(|entry| (entry.path, entry.directory, entry.size))
                .collect()
        };
        if archived {
            progress("Windows Defender: scanning extracted files…");
            scanner.scan(&payload)?;
        }
        control.check()?;
        progress("Detecting consoles and preparing the library…");
        let detected_profile = if archived && selected.is_none() {
            match sets::layout_console(&payload, &entries) {
                Ok(Some(system)) => profiles.iter().find(|p| p.system == system),
                Ok(None) => None,
                Err(message) => {
                    prepared.result.warnings.push(format!(
                        "{}: {message}",
                        path.file_name().unwrap_or_default().to_string_lossy()
                    ));
                    continue;
                }
            }
        } else {
            None
        };
        let chosen = selected.or(detected_profile);
        if let Some(profile) = chosen {
            if sets::prepare(
                &payload,
                &entries,
                home,
                profile,
                &mut prepared,
                &mut identities,
                archived,
            )? {
                continue;
            }
        }
        for (relative, directory, _) in entries {
            if directory {
                continue;
            }
            let source = payload.join(&relative);
            let detected = detect_console(&source);
            let (system, extension) = match detected {
                Ok(Some(found)) => found,
                other => {
                    prepared.result.ignored += 1;
                    let ext = relative
                        .extension()
                        .and_then(|e| e.to_str())
                        .unwrap_or("no extension")
                        .to_ascii_lowercase();
                    if matches!(ext.as_str(), "txt" | "nfo" | "png" | "jpg" | "jpeg") {
                        support_files += 1;
                    } else {
                        // Bound user-controlled summaries as well as detailed errors.
                        let ext = if ext.len() > 16
                            || skipped_formats.len() >= 16 && !skipped_formats.contains_key(&ext)
                        {
                            "other".into()
                        } else {
                            ext
                        };
                        *skipped_formats.entry(ext).or_default() += 1;
                        if prepared.result.warnings.len() < 12 {
                            let reason = match other {
                                Err(e) => e,
                                _ if profiles.iter().any(|p| p.accepts(&source)) =>
                                    "Choose its console in Add games. For a disc set or game folder, choose the complete archive.".into(),
                                _ => "Could not identify a game. Check the supported formats in Add games.".into(),
                            };
                            prepared
                                .result
                                .warnings
                                .push(format!("Skipped {}: {reason}", relative.display()));
                        }
                    }
                    continue;
                }
            };
            let Some(profile) = chosen
                .into_iter()
                .chain(profiles.iter())
                .find(|p| p.system == system && p.accepts(Path::new(&format!("game.{extension}"))))
            else {
                if prepared.result.warnings.len() < 20 {
                    prepared.result.warnings.push(format!(
                        "No compatible {system} profile for {}.",
                        relative.display()
                    ));
                }
                continue;
            };
            profile.validate()?;
            let hash = digest_file(&source, control)?;
            let target = home
                .join("games")
                .join(system)
                .join(format!("{hash}.{extension}"));
            if !identities.insert(target.clone()) {
                prepared.repeated_in_batch += 1;
                continue;
            }
            plain_ancestors(&target)?;
            if target.exists() {
                progress("Verifying an existing copy of this game…");
                let mut locked = locked_read(&target)?;
                if digest_reader(&mut locked, control)? != hash {
                    return Err(format!(
                        "Managed game changed: {}. No file was overwritten.",
                        target.display()
                    ));
                }
                prepared._locked.push(locked);
                prepared.existing.insert(target.clone());
            }
            let title = relative
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .trim_end_matches(".nkit")
                .replace('_', " ");
            prepared.result.games.push(Game {
                id: path_id(system, &target),
                title,
                system: system.into(),
                profile_id: profile.id.clone(),
                path: target.clone(),
                favorite: false,
                added_at: now_seconds(),
                last_played: None,
            });
            prepared.files.push((source, target, hash));
        }
    }
    if support_files > 0 {
        prepared.result.warnings.push(format!(
            "Ignored {support_files} support files (text/artwork)."
        ));
    }
    if !skipped_formats.is_empty() {
        let formats = skipped_formats
            .iter()
            .map(|(ext, count)| format!("{count} .{ext}"))
            .collect::<Vec<_>>()
            .join(", ");
        prepared.result.warnings.push(format!(
            "Unrecognized or unsupported game files: {formats}. Originals were kept."
        ));
    }
    progress("Scans complete. Saving games to their console folders…");
    Ok(prepared)
}

pub(crate) fn safe_name(name: &str) -> Result<PathBuf> {
    // Windows rules on every platform, including ADS and Win32 name normalization.
    let normalized = name.replace('\\', "/");
    let trimmed = normalized.strip_suffix('/').unwrap_or(&normalized);
    if trimmed.is_empty() || trimmed.len() > 220 {
        return Err("ZIP entry path is empty or too long.".into());
    }
    let mut path = PathBuf::new();
    for part in trimmed.split('/') {
        let stem = part.split('.').next().unwrap_or("").to_uppercase();
        let reserved = matches!(
            stem.as_str(),
            "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
        ) || ["COM", "LPT"].iter().any(|prefix| {
            stem.strip_prefix(prefix).is_some_and(|n| {
                matches!(
                    n,
                    "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
                )
            })
        });
        if part.is_empty()
            || part == "."
            || part == ".."
            || part.ends_with(['.', ' '])
            || reserved
            || part
                .chars()
                .any(|c| c.is_control() || ":<>\"|?*".contains(c))
        {
            return Err(format!("Unsafe ZIP path: {name}"));
        }
        path.push(part);
    }
    Ok(path)
}

pub(crate) fn plain_ancestors(path: &Path) -> Result<()> {
    for part in path.ancestors() {
        match fs::symlink_metadata(part) {
            Ok(metadata) => {
                #[cfg(windows)]
                let reparse = {
                    use std::os::windows::fs::MetadataExt;
                    metadata.file_attributes() & 0x400 != 0
                };
                #[cfg(not(windows))]
                let reparse = false;
                if metadata.file_type().is_symlink() || reparse {
                    return Err(format!(
                        "Links/reparse points are not allowed in import paths: {}",
                        part.display()
                    ));
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.to_string()),
        }
    }
    Ok(())
}

pub(crate) fn locked_read(path: &Path) -> Result<File> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.share_mode(1);
    }
    options
        .open(path)
        .map_err(|e| format!("Cannot safely open {}: {e}", path.display()))
}

fn bounded_copy(
    reader: &mut impl Read,
    writer: &mut impl Write,
    limit: u64,
    control: &ImportControl,
) -> Result<u64> {
    let mut count = 0_u64;
    let mut buffer = [0_u8; 128 * 1024];
    loop {
        control.check()?;
        let n = reader
            .read(&mut buffer)
            .map_err(|e| format!("Archive read failed: {e}"))?;
        if n == 0 {
            return Ok(count);
        }
        count += n as u64;
        if count > limit {
            return Err("Archive exceeds its declared size or import limit.".into());
        }
        writer
            .write_all(&buffer[..n])
            .map_err(|e| format!("Cannot write imported file (check free disk space): {e}"))?;
    }
}

fn digest_file(path: &Path, control: &ImportControl) -> Result<String> {
    let mut file = locked_read(path)?;
    digest_reader(&mut file, control)
}

fn digest_reader(file: &mut File, control: &ImportControl) -> Result<String> {
    let mut hash = Sha256::new();
    let mut buffer = [0_u8; 128 * 1024];
    loop {
        control.check()?;
        let n = file.read(&mut buffer).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        hash.update(&buffer[..n]);
    }
    Ok(format!("{:x}", hash.finalize()))
}

// Bound allocation before the ZIP library reads the central directory. ZIP64 is
// supported, but split archives, appended data and self-extracting layouts aren't.
fn preflight(file: &mut File) -> Result<()> {
    file.rewind().map_err(|e| e.to_string())?;
    let mut signature = [0_u8; 6];
    file.read_exact(&mut signature)
        .map_err(|_| "File is too short to be a ZIP archive".to_owned())?;
    if signature == [0x37, 0x7a, 0xbc, 0xaf, 0x27, 0x1c] {
        return Err("This file is a 7z archive despite its .zip name. Renaming it does not convert it. Use a real ZIP, or manually import already-extracted games. Nothing from this batch was imported.".into());
    }
    if &signature[..2] != b"PK" {
        return Err("File is not a supported ZIP archive. Renaming another archive format to .zip does not convert it.".into());
    }
    let length = file.metadata().map_err(|e| e.to_string())?.len();
    let tail_length = length.min(65_557) as usize;
    file.seek(SeekFrom::End(-(tail_length as i64)))
        .map_err(|e| e.to_string())?;
    let mut tail = vec![0; tail_length];
    file.read_exact(&mut tail).map_err(|e| e.to_string())?;
    let offset = (0..tail.len().saturating_sub(21))
        .rev()
        .find(|&i| {
            tail[i..i + 4] == *b"PK\x05\x06"
                && i + 22 + le16(&tail[i + 20..]) as usize == tail.len()
        })
        .ok_or("ZIP end record is missing or invalid")?;
    let end = &tail[offset..];
    if end[4..].windows(4).any(|w| w == b"PK\x05\x06") {
        return Err("ZIP comment contains ambiguous end records.".into());
    }
    let end_pos = length - tail_length as u64 + offset as u64;
    if le16(&end[4..]) != 0 || le16(&end[6..]) != 0 || le16(&end[8..]) != le16(&end[10..]) {
        return Err("Split ZIP archives are unsupported.".into());
    }
    let mut count = le16(&end[10..]) as u64;
    let mut size = le32(&end[12..]) as u64;
    let mut start = le32(&end[16..]) as u64;
    let mut directory_end = end_pos;
    let mut locator = [0; 20];
    if end_pos >= 20 {
        file.seek(SeekFrom::Start(end_pos - 20))
            .map_err(|e| e.to_string())?;
        file.read_exact(&mut locator).map_err(|e| e.to_string())?;
    }
    if locator[..4] == *b"PK\x06\x07"
        || count == 0xffff
        || size == 0xffff_ffff
        || start == 0xffff_ffff
    {
        if end_pos < 20 {
            return Err("Invalid ZIP64 locator.".into());
        }
        file.seek(SeekFrom::Start(end_pos - 20))
            .map_err(|e| e.to_string())?;
        file.read_exact(&mut locator).map_err(|e| e.to_string())?;
        if locator[..4] != *b"PK\x06\x07" || le32(&locator[4..]) != 0 || le32(&locator[16..]) != 1 {
            return Err("Invalid/split ZIP64 archive.".into());
        }
        let pos = le64(&locator[8..]);
        if pos.checked_add(56).is_none_or(|p| p > end_pos - 20) {
            return Err("Invalid ZIP64 record position.".into());
        }
        file.seek(SeekFrom::Start(pos)).map_err(|e| e.to_string())?;
        let mut record = [0; 56];
        file.read_exact(&mut record).map_err(|e| e.to_string())?;
        if record[..4] != *b"PK\x06\x06"
            || le64(&record[4..]) != 44
            || le32(&record[16..]) != 0
            || le32(&record[20..]) != 0
            || le64(&record[24..]) != le64(&record[32..])
            || pos + 56 != end_pos - 20
        {
            return Err("Unsupported ZIP64 metadata layout.".into());
        }
        let zip64_count = le64(&record[32..]);
        let zip64_size = le64(&record[40..]);
        let zip64_start = le64(&record[48..]);
        if (count != 0xffff && count != zip64_count)
            || (size != 0xffff_ffff && size != zip64_size)
            || (start != 0xffff_ffff && start != zip64_start)
        {
            return Err(
                "ZIP/ZIP64 end records disagree; metadata limits cannot be verified.".into(),
            );
        }
        count = zip64_count;
        size = zip64_size;
        start = zip64_start;
        directory_end = pos;
    }
    if count > MAX_ENTRIES as u64
        || size > 8 * 1024 * 1024
        || start.checked_add(size) != Some(directory_end)
    {
        return Err("ZIP metadata exceeds import limits or has an unsupported layout.".into());
    }
    // Validate the directory's actual count and length, not just its advertised size.
    file.seek(SeekFrom::Start(start))
        .map_err(|e| e.to_string())?;
    let mut cursor = start;
    for _ in 0..count {
        let mut header = [0; 46];
        file.read_exact(&mut header).map_err(|e| e.to_string())?;
        if header[..4] != *b"PK\x01\x02" {
            return Err("Invalid ZIP directory entry.".into());
        }
        cursor = cursor
            .checked_add(
                46 + le16(&header[28..]) as u64
                    + le16(&header[30..]) as u64
                    + le16(&header[32..]) as u64,
            )
            .ok_or("ZIP metadata overflow")?;
        if cursor > directory_end {
            return Err("ZIP directory exceeds its declared size.".into());
        }
        file.seek(SeekFrom::Start(cursor))
            .map_err(|e| e.to_string())?;
    }
    if cursor != directory_end {
        return Err("ZIP directory count mismatch.".into());
    }
    file.rewind().map_err(|e| e.to_string())?;
    Ok(())
}
fn le16(b: &[u8]) -> u16 {
    u16::from_le_bytes(b[..2].try_into().unwrap())
}
fn le32(b: &[u8]) -> u32 {
    u32::from_le_bytes(b[..4].try_into().unwrap())
}
fn le64(b: &[u8]) -> u64 {
    u64::from_le_bytes(b[..8].try_into().unwrap())
}

struct Defender<'a> {
    home: &'a Path,
    control: &'a ImportControl,
    timeout: Duration,
    log_folder: &'static str,
}
impl Scanner for Defender<'_> {
    fn scan(&mut self, path: &Path) -> Result<()> {
        self.control.check()?;
        let executable = defender_path()?;
        let log_dir = self.home.join(self.log_folder);
        plain_ancestors(&log_dir)?;
        fs::create_dir_all(&log_dir).map_err(|e| e.to_string())?;
        let log = tempfile::Builder::new()
            .prefix("defender-")
            .suffix(".log")
            .tempfile_in(&log_dir)
            .map_err(|e| e.to_string())?;
        let (mut log, log_path) = log.keep().map_err(|e| e.to_string())?;
        writeln!(log, "Windows Defender custom scan: {}", path.display())
            .map_err(|e| e.to_string())?;
        // Native paths: MpCmdRun does not reliably accept Win32 extended-length prefixes.
        let native = path
            .to_string_lossy()
            .strip_prefix("\\\\?\\")
            .unwrap_or(&path.to_string_lossy())
            .to_owned();
        let mut command = Command::new(executable);
        command
            .args([
                "-Scan",
                "-ScanType",
                "3",
                "-File",
                &native,
                "-DisableRemediation",
            ])
            .stdin(Stdio::null())
            .stdout(log.try_clone().map_err(|e| e.to_string())?)
            .stderr(log.try_clone().map_err(|e| e.to_string())?);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x08000000);
        }
        let mut child = command.spawn().map_err(|e| {
            format!(
                "Windows Defender could not start: {e}. Import stopped. Log: {}",
                log_path.display()
            )
        })?;
        let start = Instant::now();
        let status = loop {
            if let Err(error) = self.control.check() {
                let _ = child.kill();
                let _ = child.wait();
                let _ = writeln!(log, "Import cancelled; scanner process stopped.");
                return Err(error);
            }
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) => {}
                Err(e) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(format!("Defender scan failed: {e}"));
                }
            }
            if start.elapsed() > self.timeout
                || log.metadata().map_err(|e| e.to_string())?.len() > 8 * 1024 * 1024
            {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!(
                    "Defender scan exceeded its time/output limit. Import stopped. Log: {}",
                    log_path.display()
                ));
            }
            std::thread::sleep(Duration::from_millis(100));
        };
        writeln!(log, "\nExit status: {status}").map_err(|e| e.to_string())?;
        if !status.success() {
            log.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;
            return Err(format!("Windows Defender did not approve the scan (threat detected or scan failed). Nothing from this batch was imported. Log: {}", log_path.display()));
        }
        Ok(())
    }
}

fn defender_path() -> Result<PathBuf> {
    if !cfg!(windows) {
        return Err("Automatic ZIP import requires Windows Defender on Windows.".into());
    }
    let root = std::env::var_os("ProgramData")
        .map(PathBuf::from)
        .ok_or("ProgramData is missing; Windows Defender unavailable.")?
        .join("Microsoft/Windows Defender/Platform");
    let mut candidates: Vec<_> = fs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            // CurrentVersion is a Windows-managed junction, not a version folder.
            let version = entry
                .file_name()
                .to_string_lossy()
                .split(['.', '-'])
                .map(str::parse::<u64>)
                .collect::<std::result::Result<Vec<_>, _>>()
                .ok()?;
            let path = entry.path().join("MpCmdRun.exe");
            path.is_file().then_some((version, path))
        })
        .collect();
    candidates.sort();
    if let Some((_, path)) = candidates.pop() {
        plain_ancestors(&path)?;
        return Ok(path);
    }
    if let Some(root) = std::env::var_os("ProgramFiles") {
        let path = PathBuf::from(root).join("Windows Defender/MpCmdRun.exe");
        if path.is_file() {
            plain_ancestors(&path)?;
            return Ok(path);
        }
    }
    Err("Windows Defender is unavailable. ZIP import was stopped before extraction. Enable/update Defender and retry.".into())
}

#[cfg(test)]
#[path = "archive_import_tests.rs"]
mod tests;
