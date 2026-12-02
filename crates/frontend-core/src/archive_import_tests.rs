use super::*;
use zip::write::SimpleFileOptions;

#[derive(Default)]
struct FakeScanner {
    calls: Vec<PathBuf>,
    fail_on: usize,
}
impl Scanner for FakeScanner {
    fn scan(&mut self, path: &Path) -> Result<()> {
        self.calls.push(path.to_owned());
        if self.calls.len() == self.fail_on {
            Err("Simulated Defender scan rejection".into())
        } else {
            Ok(())
        }
    }
}
fn rom(system: &str) -> Vec<u8> {
    let mut bytes = vec![0; 4096];
    match system {
        "n64" => bytes[..4].copy_from_slice(&[0x80, 0x37, 0x12, 0x40]),
        "gamecube" => bytes[28..32].copy_from_slice(&[0xc2, 0x33, 0x9f, 0x3d]),
        "wii" => bytes[24..28].copy_from_slice(&[0x5d, 0x1c, 0x9e, 0xa3]),
        _ => {}
    }
    bytes
}
fn zip_fixture(path: &Path, entries: &[(&str, &[u8])]) {
    let mut archive = zip::ZipWriter::new(File::create(path).unwrap());
    for (name, bytes) in entries {
        archive
            .start_file(
                *name,
                SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored),
            )
            .unwrap();
        archive.write_all(bytes).unwrap();
    }
    archive.finish().unwrap();
}
fn prepare(path: &Path, store: &Store, scanner: &mut FakeScanner) -> Result<PreparedZipImport> {
    prepare_with_scanner(
        &[path.into()],
        &store.home,
        &store.settings.profiles,
        &|_| {},
        scanner,
        &ImportControl::default(),
    )
}

#[test]
fn detects_real_headers_including_byte_orders_and_rejects_guesses() {
    let temp = tempfile::tempdir().unwrap();
    for (system, extension) in [("n64", "z64"), ("gamecube", "iso"), ("wii", "iso")] {
        let path = temp.path().join("Misleading-name.bin");
        fs::write(&path, rom(system)).unwrap();
        assert_eq!(detect_console(&path).unwrap(), Some((system, extension)));
    }
    let path = temp.path().join("Wii Sports.iso");
    fs::write(&path, rom("unknown")).unwrap();
    assert_eq!(detect_console(&path).unwrap(), None);
    fs::write(&path, [0x80, 0x37, 0x12, 0x40]).unwrap();
    assert_eq!(detect_console(&path).unwrap(), None);
    for (magic, extension) in [
        ([0x37, 0x80, 0x40, 0x12], "v64"),
        ([0x40, 0x12, 0x37, 0x80], "n64"),
    ] {
        let mut bytes = rom("n64");
        bytes[..4].copy_from_slice(&magic);
        fs::write(&path, bytes).unwrap();
        assert_eq!(detect_console(&path).unwrap(), Some(("n64", extension)));
    }
}

#[test]
fn game_boy_zip_scans_and_sorts_by_header_instead_of_extension() {
    let temp = tempfile::tempdir().unwrap();
    let mut store = Store::open(&temp.path().join("library")).unwrap();
    let mut bytes = vec![0u8; 32768];
    bytes[0x104..0x108].copy_from_slice(&[0xce, 0xed, 0x66, 0x66]);
    bytes[0x143] = 0x80;
    bytes[0x14d] = bytes[0x134..0x14d]
        .iter()
        .fold(0u8, |sum, b| sum.wrapping_sub(*b).wrapping_sub(1));
    let archive = temp.path().join("Handheld.zip");
    zip_fixture(&archive, &[("Color game.gb", &bytes)]);
    let mut scanner = FakeScanner::default();
    let prepared = prepare(&archive, &store, &mut scanner).unwrap();
    assert_eq!(scanner.calls.len(), 2);
    prepared.commit(&mut store).unwrap();
    assert_eq!(store.library.games.len(), 1);
    let game = &store.library.games[0];
    assert_eq!(game.system, "gbc");
    assert_eq!(game.profile_id, "gbc-mgba");
    assert_eq!(game.path.extension().unwrap(), "gbc");
    assert_eq!(fs::read(&game.path).unwrap(), bytes);
}

#[test]
fn scans_before_parsing_and_blocks_failed_post_scan() {
    let temp = tempfile::tempdir().unwrap();
    let mut store = Store::open(&temp.path().join("library")).unwrap();
    let archive = temp.path().join("bad.zip");
    fs::write(&archive, b"not even a ZIP").unwrap();
    let mut scanner = FakeScanner {
        fail_on: 1,
        ..Default::default()
    };
    let error = prepare(&archive, &store, &mut scanner).unwrap_err();
    assert!(error.contains("Simulated Defender"));
    assert_eq!(scanner.calls.len(), 1);
    assert!(!store.home.join("games").exists());
    zip_fixture(&archive, &[("test.z64", &rom("n64"))]);
    let mut scanner = FakeScanner {
        fail_on: 2,
        ..Default::default()
    };
    assert!(prepare(&archive, &store, &mut scanner).is_err());
    assert_eq!(scanner.calls.len(), 2);
    assert!(store.library.games.is_empty());
    assert!(!store.home.join("games").exists());
    assert_eq!(fs::read_dir(store.home.join("imports")).unwrap().count(), 0);
    let mut scanner = FakeScanner::default();
    let ready = prepare(&archive, &store, &mut scanner).unwrap();
    assert_eq!(ready.commit(&mut store).unwrap().0, 1);
}

#[test]
fn mixed_archive_sorts_and_repeat_repacked_import_is_idempotent() {
    let temp = tempfile::tempdir().unwrap();
    let mut store = Store::open(&temp.path().join("library")).unwrap();
    let archive = temp.path().join("mixed.zip");
    zip_fixture(
        &archive,
        &[
            ("a/BattleTanx.z64", &rom("n64")),
            ("b/Wind_Waker.nkit.iso", &rom("gamecube")),
            ("c/Wii_Sports.iso", &rom("wii")),
            ("Unknown.iso", &rom("unknown")),
            ("readme.txt", b"text"),
        ],
    );
    let mut scanner = FakeScanner::default();
    let ready = prepare(&archive, &store, &mut scanner).unwrap();
    assert_eq!(ready.result.ignored, 2);
    assert_eq!(ready.commit(&mut store).unwrap().0, 3);
    assert_eq!(scanner.calls.len(), 2);
    for game in &store.library.games {
        assert!(game
            .path
            .starts_with(store.home.join("games").join(&game.system)));
        assert_eq!(detect_console(&game.path).unwrap().unwrap().0, game.system);
    }
    store.library.games[0].favorite = true;
    let original_id = store.library.games[0].id.clone();
    zip_fixture(&archive, &[("renamed.z64", &rom("n64"))]);
    assert_eq!(
        prepare(&archive, &store, &mut scanner)
            .unwrap()
            .commit(&mut store)
            .unwrap()
            .0,
        0
    );
    assert_eq!(store.library.games.len(), 3);
    assert!(
        store
            .library
            .games
            .iter()
            .find(|g| g.id == original_id)
            .unwrap()
            .favorite
    );
    assert!(archive.exists());
}

#[test]
fn rejects_windows_paths_case_collisions_and_prefix_collisions() {
    for name in [
        "../evil",
        "/absolute",
        "C:/evil",
        "a\\..\\b",
        "a:stream",
        "CON.txt",
        "COM1",
        "LPT².bin",
        "trailing.",
        "trailing ",
        "a//b",
        "a\0b",
    ] {
        assert!(safe_name(name).is_err(), "accepted {name:?}");
    }
    assert_eq!(
        safe_name("nested\\okay.z64").unwrap(),
        PathBuf::from("nested/okay.z64")
    );
    let temp = tempfile::tempdir().unwrap();
    let store = Store::open(&temp.path().join("library")).unwrap();
    let archive = temp.path().join("bad.zip");
    for names in [
        ["Game.z64", "game.z64"],
        ["folder", "folder/game.z64"],
        ["../escape.z64", "okay.z64"],
    ] {
        zip_fixture(
            &archive,
            &[(names[0], &rom("n64")), (names[1], &rom("n64"))],
        );
        let mut scanner = FakeScanner::default();
        assert!(prepare(&archive, &store, &mut scanner).is_err());
        assert_eq!(scanner.calls.len(), 1);
        assert!(!store.home.join("games").exists());
    }
}

#[test]
fn compressed_game_containers_keep_formats_and_report_real_duplicates_and_skips() {
    use crate::console_detection::tests::{rvz_fixture, wbfs_fixture, wua_fixture};
    let temp = tempfile::tempdir().unwrap();
    let mut store = Store::open(&temp.path().join("library")).unwrap();
    let archive = temp.path().join("containers.zip");
    let wbfs = wbfs_fixture();
    zip_fixture(
        &archive,
        &[
            ("Mario.wbfs", &wbfs),
            ("Mario copy.wbfs", &wbfs),
            ("Potter.rvz", &rvz_fixture("wii")),
            ("GameCube.rvz", &rvz_fixture("gamecube")),
            ("Zelda.wua", &wua_fixture(&["000500001019e500_v0"])),
            ("unsupported.wux", b"unknown"),
            ("readme.txt", b"text"),
        ],
    );
    let mut scanner = FakeScanner::default();
    let prepared = prepare(&archive, &store, &mut scanner).unwrap();
    assert_eq!(scanner.calls.len(), 2);
    let (count, warnings) = prepared.commit(&mut store).unwrap();
    assert_eq!(count, 4);
    assert!(warnings.iter().any(|s| s.contains("Skipped 1 duplicate")));
    assert!(warnings.iter().any(|s| s.contains("1 .wux")));
    assert!(warnings.iter().any(|s| s.contains("Ignored 1 support")));
    for game in &store.library.games {
        let detected = detect_console(&game.path).unwrap().unwrap();
        assert_eq!(detected.0, game.system);
        assert_eq!(game.path.extension().unwrap(), detected.1);
    }
    let (count, warnings) = prepare(&archive, &store, &mut scanner)
        .unwrap()
        .commit(&mut store)
        .unwrap();
    assert_eq!(count, 0);
    assert!(warnings.iter().any(|s| s.contains("Skipped 5 duplicate")));
    zip_fixture(
        &archive,
        &[("bad.wua", b"not a game"), ("notes.txt", b"text")],
    );
    let (count, warnings) = prepare(&archive, &store, &mut scanner)
        .unwrap()
        .commit(&mut store)
        .unwrap();
    assert_eq!(count, 0);
    assert!(!warnings.iter().any(|s| s.contains("duplicate")));
    assert!(warnings
        .iter()
        .any(|s| s.contains("bad.wua") && s.contains("WUA")));
}

#[test]
fn rejects_corrupted_crc_and_oversized_directory_before_extracting() {
    let temp = tempfile::tempdir().unwrap();
    let store = Store::open(&temp.path().join("library")).unwrap();
    let archive = temp.path().join("bad.zip");
    zip_fixture(&archive, &[("test.z64", &rom("n64"))]);
    let clean = fs::read(&archive).unwrap();
    let mut corrupt = clean.clone();
    let data = 30 + le16(&corrupt[26..]) as usize + le16(&corrupt[28..]) as usize;
    corrupt[data + 100] ^= 1;
    fs::write(&archive, corrupt).unwrap();
    let mut scanner = FakeScanner::default();
    assert!(prepare(&archive, &store, &mut scanner).is_err());
    assert_eq!(scanner.calls.len(), 1);
    let mut corrupt = clean;
    let end = corrupt.len() - 22;
    corrupt[end + 8..end + 12].copy_from_slice(&[0x01, 0x20, 0x01, 0x20]);
    fs::write(&archive, corrupt).unwrap();
    assert!(prepare(&archive, &store, &mut FakeScanner::default()).is_err());
    assert!(!store.home.join("games").exists());
    assert!(bounded_copy(
        &mut &b"12345"[..],
        &mut Vec::new(),
        4,
        &ImportControl::default()
    )
    .is_err());
}

#[test]
fn save_failure_rolls_back_files_and_in_memory_library() {
    let temp = tempfile::tempdir().unwrap();
    let mut store = Store::open(&temp.path().join("library")).unwrap();
    let archive = temp.path().join("test.zip");
    zip_fixture(&archive, &[("test.z64", &rom("n64"))]);
    let ready = prepare(&archive, &store, &mut FakeScanner::default()).unwrap();
    let target = ready.result.games[0].path.clone();
    fs::remove_file(store.home.join("library.json")).unwrap();
    fs::create_dir(store.home.join("library.json")).unwrap();
    assert!(ready.commit(&mut store).is_err());
    assert!(store.library.games.is_empty());
    assert!(!target.exists());
}

#[test]
fn changed_destination_never_gets_overwritten_or_added() {
    let temp = tempfile::tempdir().unwrap();
    let mut store = Store::open(&temp.path().join("library")).unwrap();
    let archive = temp.path().join("test.zip");
    zip_fixture(&archive, &[("test.z64", &rom("n64"))]);
    let ready = prepare(&archive, &store, &mut FakeScanner::default()).unwrap();
    let target = ready.result.games[0].path.clone();
    fs::create_dir_all(target.parent().unwrap()).unwrap();
    fs::write(&target, b"existing data").unwrap();
    assert!(ready.commit(&mut store).is_err());
    assert_eq!(fs::read(&target).unwrap(), b"existing data");
    assert!(prepare(&archive, &store, &mut FakeScanner::default()).is_err());
}

#[test]
fn secondary_end_records_and_zip64_overrides_cannot_bypass_limits() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("evil.zip");
    zip_fixture(&path, &[("test.z64", &rom("n64"))]);
    let clean = fs::read(&path).unwrap();
    let mut bytes = clean.clone();
    let end = bytes.len() - 22;
    bytes[end + 20..end + 22].copy_from_slice(&30_u16.to_le_bytes());
    let mut comment = [0; 30];
    comment[..4].copy_from_slice(b"PK\x05\x06");
    comment[8..12].copy_from_slice(&[0xfe, 0xff, 0xfe, 0xff]);
    bytes.extend_from_slice(&comment);
    fs::write(&path, bytes).unwrap();
    assert!(preflight(&mut File::open(&path).unwrap())
        .unwrap_err()
        .contains("ambiguous"));
    // ZIP64 records are authoritative even when the ordinary EOCD has no sentinels.
    let end = clean.len() - 22;
    let mut bytes = clean[..end].to_vec();
    let mut record = [0; 56];
    record[..4].copy_from_slice(b"PK\x06\x06");
    record[4..12].copy_from_slice(&44_u64.to_le_bytes());
    record[24..32].copy_from_slice(&5000_u64.to_le_bytes());
    record[32..40].copy_from_slice(&5000_u64.to_le_bytes());
    bytes.extend_from_slice(&record);
    let mut locator = [0; 20];
    locator[..4].copy_from_slice(b"PK\x06\x07");
    locator[8..16].copy_from_slice(&(end as u64).to_le_bytes());
    locator[16..20].copy_from_slice(&1_u32.to_le_bytes());
    bytes.extend_from_slice(&locator);
    bytes.extend_from_slice(&clean[end..]);
    fs::write(&path, &bytes).unwrap();
    assert!(preflight(&mut File::open(&path).unwrap()).is_err());
    // Inverse mismatch: a small ZIP64 count must not hide a large ordinary count.
    bytes[end + 24..end + 32].copy_from_slice(&1_u64.to_le_bytes());
    bytes[end + 32..end + 40].copy_from_slice(&1_u64.to_le_bytes());
    bytes[end + 40..end + 48].copy_from_slice(&(le32(&clean[end + 12..]) as u64).to_le_bytes());
    bytes[end + 48..end + 56].copy_from_slice(&(le32(&clean[end + 16..]) as u64).to_le_bytes());
    let ordinary = end + 76;
    bytes[ordinary + 8..ordinary + 10].copy_from_slice(&5000_u16.to_le_bytes());
    bytes[ordinary + 10..ordinary + 12].copy_from_slice(&5000_u16.to_le_bytes());
    fs::write(&path, &bytes).unwrap();
    assert!(preflight(&mut File::open(&path).unwrap())
        .unwrap_err()
        .contains("disagree"));
    // A consistent ZIP64 footer remains supported.
    bytes[ordinary + 8..ordinary + 12].fill(0xff);
    bytes[ordinary + 12..ordinary + 20].fill(0xff);
    fs::write(&path, &bytes).unwrap();
    preflight(&mut File::open(&path).unwrap()).unwrap();
    let store = Store::open(&temp.path().join("library")).unwrap();
    assert_eq!(
        prepare(&path, &store, &mut FakeScanner::default())
            .unwrap()
            .result
            .games
            .len(),
        1
    );
}

#[test]
fn cancelled_prepared_import_cleans_up_without_publishing() {
    let temp = tempfile::tempdir().unwrap();
    let mut store = Store::open(&temp.path().join("library")).unwrap();
    let path = temp.path().join("test.zip");
    zip_fixture(&path, &[("test.z64", &rom("n64"))]);
    let control = ImportControl::default();
    let prepared = prepare_with_scanner(
        &[path],
        &store.home,
        &store.settings.profiles,
        &|_| {},
        &mut FakeScanner::default(),
        &control,
    )
    .unwrap();
    control.cancel();
    assert!(prepared
        .commit(&mut store)
        .unwrap_err()
        .contains("cancelled"));
    assert!(store.library.games.is_empty());
    assert_eq!(fs::read_dir(store.home.join("imports")).unwrap().count(), 0);
}

#[test]
fn cancellation_during_extraction_cleans_pending_files() {
    let temp = tempfile::tempdir().unwrap();
    let store = Store::open(&temp.path().join("library")).unwrap();
    let path = temp.path().join("test.zip");
    zip_fixture(&path, &[("test.z64", &rom("n64"))]);
    let control = ImportControl::default();
    let mut scanner = FakeScanner::default();
    let result = prepare_with_scanner(
        &[path],
        &store.home,
        &store.settings.profiles,
        &|stage| {
            if stage.starts_with("Extracting file") {
                control.cancel();
            }
        },
        &mut scanner,
        &control,
    );
    assert!(result.unwrap_err().contains("cancelled"));
    assert_eq!(scanner.calls.len(), 1);
    assert!(store.library.games.is_empty());
    assert_eq!(fs::read_dir(store.home.join("imports")).unwrap().count(), 0);
}

#[cfg(windows)]
#[test]
fn scanned_payload_cannot_be_changed_until_commit_or_drop() {
    let temp = tempfile::tempdir().unwrap();
    let store = Store::open(&temp.path().join("library")).unwrap();
    let path = temp.path().join("test.zip");
    zip_fixture(&path, &[("test.z64", &rom("n64"))]);
    let prepared = prepare(&path, &store, &mut FakeScanner::default()).unwrap();
    let source = prepared.files[0].0.clone();
    assert!(fs::write(&source, b"replacement").is_err());
    assert!(fs::remove_file(&source).is_err());
    let staging = prepared._staging.path().to_path_buf();
    drop(prepared);
    assert!(!staging.exists());
}

// Generated stored RAR fixtures contain only our synthetic ROM bytes.
fn rar4_fixture(name: &str, data: &[u8]) -> Vec<u8> {
    fn header(kind: u8, flags: u16, body: &[u8]) -> Vec<u8> {
        let mut h = vec![kind];
        h.extend(flags.to_le_bytes());
        h.extend(((body.len() + 7) as u16).to_le_bytes());
        h.extend(body);
        let mut result = (crc32fast::hash(&h) as u16).to_le_bytes().to_vec();
        result.extend(h);
        result
    }
    let mut archive = b"Rar!\x1a\x07\0".to_vec();
    archive.extend(header(0x73, 0, &[0; 6]));
    let mut body = (data.len() as u32).to_le_bytes().to_vec();
    body.extend((data.len() as u32).to_le_bytes());
    body.push(2);
    body.extend(crc32fast::hash(data).to_le_bytes());
    body.extend(0_u32.to_le_bytes());
    body.extend([20, 0x30]);
    body.extend((name.len() as u16).to_le_bytes());
    body.extend(0x20_u32.to_le_bytes());
    body.extend(name.as_bytes());
    archive.extend(header(0x74, 0x8000, &body));
    archive.extend(data);
    archive.extend(header(0x7b, 0, &[]));
    archive
}
fn rar5_fixture(name: &str, data: &[u8]) -> Vec<u8> {
    fn vint(mut n: usize) -> Vec<u8> {
        let mut out = Vec::new();
        loop {
            let byte = (n & 127) as u8;
            n >>= 7;
            out.push(byte | if n > 0 { 128 } else { 0 });
            if n == 0 {
                return out;
            }
        }
    }
    fn header(body: &[u8]) -> Vec<u8> {
        let mut value = vint(body.len());
        value.extend(body);
        let mut out = crc32fast::hash(&value).to_le_bytes().to_vec();
        out.extend(value);
        out
    }
    let mut archive = b"Rar!\x1a\x07\x01\0".to_vec();
    archive.extend(header(&[1, 0, 0]));
    let mut body = vec![2, 2];
    body.extend(vint(data.len()));
    body.push(4);
    body.extend(vint(data.len()));
    body.push(0x20);
    body.extend(crc32fast::hash(data).to_le_bytes());
    body.extend([0, 0]);
    body.extend(vint(name.len()));
    body.extend(name.as_bytes());
    archive.extend(header(&body));
    archive.extend(data);
    archive.extend(header(&[5, 0, 0]));
    archive
}

#[test]
#[ignore = "Requires the pinned, Defender-scanned local 7-Zip runtime; run explicitly after setup"]
fn native_multiformat_decoder_round_trips_and_rejects_encryption() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../local/import-review");
    fs::create_dir_all(&root).unwrap();
    let temp = tempfile::tempdir_in(&root).unwrap();
    let mut store = Store::open(&temp.path().join("library")).unwrap();
    let source = temp.path().join("source");
    fs::create_dir_all(source.join("nested")).unwrap();
    fs::write(source.join("root.z64"), rom("n64")).unwrap();
    fs::write(source.join("nested/GameCube.iso"), rom("gamecube")).unwrap();
    let mut distinct = rom("n64");
    distinct[100] = 1;
    fs::write(source.join("@literal.z64"), &distinct).unwrap();
    distinct[100] = 2;
    fs::write(source.join("nested/Étoile.z64"), &distinct).unwrap();
    let runtime = fs::canonicalize(root.join("../runtime/7zip/7z.exe")).unwrap();
    for (name, options) in [
        ("solid.7z", vec!["-t7z", "-ms=on"]),
        ("bzip2.zip", vec!["-tzip", "-mm=BZip2"]),
        ("lzma.zip", vec!["-tzip", "-mm=LZMA"]),
        ("ppmd.zip", vec!["-tzip", "-mm=PPMd"]),
        ("deflate64.zip", vec!["-tzip", "-mm=Deflate64"]),
    ] {
        let path = fs::canonicalize(temp.path()).unwrap().join(name);
        let output = Command::new(&runtime)
            .arg("a")
            .args(options)
            .arg("--")
            .arg(&path)
            .args(["root.z64", "nested", "@literal.z64"])
            .current_dir(&source)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let prepared = prepare(&path, &store, &mut FakeScanner::default()).unwrap();
        assert_eq!(prepared.result.games.len(), 4, "{name}");
        let (count, _) = prepared.commit(&mut store).unwrap();
        assert_eq!(count, if name == "solid.7z" { 4 } else { 0 });
    }
    for (name, data) in [
        ("stored4.rar", rar4_fixture("sample.z64", &rom("n64"))),
        ("stored5.rar", rar5_fixture("sample.z64", &rom("n64"))),
    ] {
        let path = temp.path().join(name);
        fs::write(&path, data).unwrap();
        let diagnostic = Command::new(&runtime)
            .args(["l", "-slt"])
            .arg(&path)
            .output()
            .unwrap();
        assert!(
            diagnostic.status.success(),
            "Fixture {name} is invalid: {}",
            String::from_utf8_lossy(&diagnostic.stderr)
        );
        assert_eq!(
            prepare(&path, &store, &mut FakeScanner::default())
                .unwrap_or_else(|error| panic!("{name}: {error}"))
                .result
                .games
                .len(),
            1,
            "{name}"
        );
    }
    let encrypted = fs::canonicalize(temp.path()).unwrap().join("encrypted.7z");
    assert!(Command::new(&runtime)
        .args(["a", "-t7z", "-pfixture-password", "-mhe=on"])
        .arg(&encrypted)
        .arg("root.z64")
        .current_dir(&source)
        .output()
        .unwrap()
        .status
        .success());
    assert!(prepare(&encrypted, &store, &mut FakeScanner::default()).is_err());
    let mut truncated = fs::read(temp.path().join("solid.7z")).unwrap();
    truncated.truncate(truncated.len() / 2);
    let broken = temp.path().join("broken.7z");
    fs::write(&broken, truncated).unwrap();
    assert!(prepare(&broken, &store, &mut FakeScanner::default()).is_err());
    assert_eq!(fs::read_dir(store.home.join("imports")).unwrap().count(), 0);
}
