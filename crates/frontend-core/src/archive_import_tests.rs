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
        None,
        &|_| {},
        scanner,
        &ImportControl::default(),
    )
}

fn selected(path: &Path, store: &Store, profile: &CoreProfile) -> Result<PreparedZipImport> {
    prepare_with_scanner(
        &[path.into()],
        &store.home,
        &store.settings.profiles,
        Some(profile),
        &|_| {},
        &mut FakeScanner::default(),
        &ImportControl::default(),
    )
}

fn ciso_fixture(system: &str, trailer: &[u8]) -> Vec<u8> {
    let mut bytes = vec![0; 0x8000];
    bytes[..4].copy_from_slice(b"CISO");
    bytes[4..8].copy_from_slice(&4096_u32.to_le_bytes());
    bytes[8] = 1;
    bytes[10] = 1;
    let mut first = rom(system);
    first[..6].copy_from_slice(if system == "wii" {
        b"RSPE01"
    } else {
        b"GF7E01"
    });
    bytes.extend_from_slice(&first);
    bytes.extend_from_slice(&[0; 4096]);
    bytes.extend_from_slice(trailer);
    bytes
}

#[test]
fn sparse_ciso_keeps_nkit_footer_and_deduplicates_archive_and_file() {
    let temp = tempfile::tempdir().unwrap();
    let mut store = Store::open(&temp.path().join("library")).unwrap();
    let path = temp.path().join("disc.ciso");
    let zip = temp.path().join("disc.zip");
    for (system, trailer) in [("wii", &b""[..]), ("gamecube", b"NKIT  v2 recovery data")] {
        let bytes = ciso_fixture(system, trailer);
        fs::write(&path, &bytes).unwrap();
        assert_eq!(detect_console(&path).unwrap(), Some((system, "ciso")));
        assert_eq!(
            crate::artwork_disc_id(&path, system).unwrap().as_deref(),
            Some(if system == "wii" { "RSPE01" } else { "GF7E01" })
        );
        zip_fixture(&zip, &[("Disc.ciso", &bytes)]);
        let p = prepare(&zip, &store, &mut FakeScanner::default()).unwrap();
        assert_eq!(p.commit(&mut store).unwrap().0, 1);
        assert_eq!(
            fs::read(
                &store
                    .library
                    .games
                    .iter()
                    .find(|g| g.system == system)
                    .unwrap()
                    .path
            )
            .unwrap(),
            bytes
        );
        let p = prepare(&path, &store, &mut FakeScanner::default()).unwrap();
        assert_eq!(p.commit(&mut store).unwrap().0, 0);
    }
    for bytes in [
        ciso_fixture("wii", b"bad trailer"),
        {
            let mut bytes = ciso_fixture("wii", b"");
            bytes[9] = 2;
            bytes
        },
        {
            let mut bytes = ciso_fixture("gamecube", b"");
            bytes.pop();
            bytes
        },
    ] {
        fs::write(&path, bytes).unwrap();
        assert!(detect_console(&path).is_err());
    }
}

#[test]
fn gcz_and_wia_read_the_embedded_disc_identity() {
    use flate2::{write::ZlibEncoder, Compression};
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("disc.gcz");
    let mut block = rom("gamecube");
    block[..6].copy_from_slice(b"GC6E01");
    for raw in [false, true] {
        let data = if raw {
            block.clone()
        } else {
            let mut z = ZlibEncoder::new(Vec::new(), Compression::fast());
            z.write_all(&block).unwrap();
            z.finish().unwrap()
        };
        let mut bytes = vec![0; 44];
        bytes[..4].copy_from_slice(&[1, 0xc0, 0x0b, 0xb1]);
        bytes[8..16].copy_from_slice(&(data.len() as u64).to_le_bytes());
        bytes[16..24].copy_from_slice(&(block.len() as u64).to_le_bytes());
        bytes[24..28].copy_from_slice(&(block.len() as u32).to_le_bytes());
        bytes[28..32].copy_from_slice(&1u32.to_le_bytes());
        if raw {
            bytes[39] = 0x80;
        }
        bytes.extend_from_slice(&data);
        fs::write(&path, bytes).unwrap();
        assert_eq!(detect_console(&path).unwrap(), Some(("gamecube", "gcz")));
        assert_eq!(
            crate::artwork_disc_id(&path, "gamecube")
                .unwrap()
                .as_deref(),
            Some("GC6E01")
        );
    }
    let path = temp.path().join("disc.wia");
    let mut wia = crate::console_detection::tests::rvz_fixture("wii");
    wia[..4].copy_from_slice(b"WIA\x01");
    wia[0x4c..0x50].copy_from_slice(&4u32.to_be_bytes());
    fs::write(&path, wia).unwrap();
    assert_eq!(detect_console(&path).unwrap(), Some(("wii", "wia")));
}

#[test]
fn ps1_playlist_keeps_tracks_and_subchannels_in_both_import_modes() {
    let temp = tempfile::tempdir().unwrap();
    let mut store = Store::open(&temp.path().join("library")).unwrap();
    let profile = store
        .settings
        .profiles
        .iter()
        .find(|p| p.system == "ps1")
        .unwrap()
        .clone();
    let source = temp.path().join("game.zip");
    zip_fixture(
        &source,
        &[
            ("Game.m3u", b"Disc 1/disc.cue\n"),
            ("Disc 1/disc.cue", b"FILE \"Track 01.bin\" BINARY\n"),
            ("Disc 1/Track 01.bin", &rom("unknown")),
            ("Disc 1/disc.sbi", b"SBI\0"),
        ],
    );
    let p = selected(&source, &store, &profile).unwrap();
    assert_eq!(p.commit(&mut store).unwrap().0, 1);
    let game = &store.library.games[0];
    assert!(game.path.ends_with("Game.m3u"));
    let folder = game.path.parent().unwrap();
    assert_eq!(
        fs::read(folder.join("Disc 1/Track 01.bin")).unwrap(),
        rom("unknown")
    );
    assert!(folder.join("Disc 1/disc.sbi").is_file());
    let scan = crate::import_paths(&[folder.to_owned()], &profile).unwrap();
    assert_eq!(scan.games.len(), 1);
    assert!(scan.games[0].path.ends_with("Game.m3u"));
    assert_eq!(
        selected(&source, &store, &profile)
            .unwrap()
            .commit(&mut store)
            .unwrap()
            .0,
        0
    );
    for cue in [
        "FILE \"missing.bin\" BINARY",
        "FILE \"../outside.bin\" BINARY",
    ] {
        zip_fixture(&source, &[("disc.cue", cue.as_bytes())]);
        assert!(selected(&source, &store, &profile).is_err());
    }
    zip_fixture(
        &source,
        &[("game.m3u", b"disc.chd"), ("disc.chd", b"broken")],
    );
    assert!(selected(&source, &store, &profile).is_err());
}

#[test]
fn split_wii_disc_and_selected_profile_survive_import() {
    let temp = tempfile::tempdir().unwrap();
    let mut store = Store::open(&temp.path().join("library")).unwrap();
    let zip = temp.path().join("Wii.zip");
    let bytes = crate::console_detection::tests::wbfs_fixture();
    let (a, b) = bytes.split_at(3 * 1024 * 1024);
    zip_fixture(&zip, &[("Game.wbfs", a), ("Game.wbf1", b)]);
    let prepared = prepare(&zip, &store, &mut FakeScanner::default()).unwrap();
    assert_eq!(prepared.commit(&mut store).unwrap().0, 1);
    let game = &store.library.games[0];
    assert_eq!(game.system, "wii");
    assert_eq!(fs::read(game.path.with_extension("wbf1")).unwrap(), b);
    assert!(prepare(&game.path, &store, &mut FakeScanner::default()).is_err());

    let n64 = temp.path().join("Game.u1");
    fs::write(&n64, rom("n64")).unwrap();
    let mut custom = store
        .settings
        .profiles
        .iter()
        .find(|p| p.system == "n64")
        .unwrap()
        .clone();
    custom.id = "n64-custom".into();
    store.settings.profiles.push(custom.clone());
    let prepared = selected(&n64, &store, &custom).unwrap();
    assert_eq!(prepared.result.games[0].profile_id, custom.id);
}

#[test]
fn portable_and_channel_packages_identify_their_bootable_payloads() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("title.pbp");
    let mut image = vec![0; 4096];
    image[..4].copy_from_slice(b"\0PBP");
    for slot in 0..8 {
        image[8 + slot * 4..12 + slot * 4].copy_from_slice(&64u32.to_le_bytes());
    }
    for (system, tag) in [("ps1", b"PSISOIMG0000"), ("psp", b"NPUMDIMG\0\0\0\0")] {
        image[64..76].copy_from_slice(tag);
        fs::write(&path, &image).unwrap();
        assert_eq!(detect_console(&path).unwrap(), Some((system, "pbp")));
    }
    let path = temp.path().join("title.wad");
    let mut wad = vec![0; 4096];
    wad[3] = 32;
    wad[4..6].copy_from_slice(b"Is");
    for i in [16, 20] {
        wad[i..i + 4].copy_from_slice(&512u32.to_be_bytes());
    }
    wad[27] = 32;
    for offset in [64 + 0x1dc, 576 + 0x18c] {
        wad[offset..offset + 8].copy_from_slice(b"\0\x01\0\x01ABCD");
    }
    fs::write(&path, &wad).unwrap();
    assert_eq!(detect_console(&path).unwrap(), Some(("wii", "wad")));
    wad[576 + 0x18c + 3] = 0;
    fs::write(&path, &wad).unwrap();
    assert!(detect_console(&path).is_err());
    let path = temp.path().join("58410001");
    let mut stfs = vec![0; 0xa000];
    stfs[..4].copy_from_slice(b"LIVE");
    stfs[0x340..0x344].copy_from_slice(&0x971au32.to_be_bytes());
    stfs[0x344..0x348].copy_from_slice(&0x000d0000u32.to_be_bytes());
    stfs[0x34b] = 2;
    fs::write(&path, &stfs).unwrap();
    assert_eq!(detect_console(&path).unwrap(), Some(("xbox360", "stfs")));
    stfs[0x345] = 0;
    fs::write(&path, &stfs).unwrap();
    assert_eq!(detect_console(&path).unwrap(), None);
}

#[test]
fn games_on_demand_keeps_the_header_name_and_all_fragments() {
    let temp = tempfile::tempdir().unwrap();
    let mut store = Store::open(&temp.path().join("library")).unwrap();
    let zip = temp.path().join("game.zip");
    let mut header = vec![0; 0xa000];
    header[..4].copy_from_slice(b"LIVE");
    header[0x340..0x344].copy_from_slice(&0x971au32.to_be_bytes());
    header[0x344..0x348].copy_from_slice(&0x7000u32.to_be_bytes());
    header[0x34b] = 2;
    header[0x39d..0x3a1].copy_from_slice(&2u32.to_be_bytes());
    header[0x3ac] = 1;
    zip_fixture(
        &zip,
        &[
            ("12345678", &header),
            ("12345678.data/Data0000", b"first"),
            ("12345678.data/Data0001", b"second"),
        ],
    );
    assert_eq!(
        prepare(&zip, &store, &mut FakeScanner::default())
            .unwrap()
            .commit(&mut store)
            .unwrap()
            .0,
        1
    );
    let game = &store.library.games[0];
    assert_eq!(game.system, "xbox360");
    assert!(game.path.ends_with("12345678"));
    assert_eq!(
        fs::read(crate::console_detection::xbox_data_dir(&game.path).join("Data0001")).unwrap(),
        b"second"
    );
    zip_fixture(
        &zip,
        &[("12345678", &header), ("12345678.data/Data0000", b"first")],
    );
    assert!(prepare(&zip, &store, &mut FakeScanner::default())
        .unwrap()
        .result
        .games
        .is_empty());
}

#[test]
fn shared_iso_name_uses_the_boot_file_for_playstation_and_xbox() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("disc.iso");
    for (system, line) in [
        ("ps1", "BOOT = cdrom:\\GAME.EXE;1"),
        ("ps2", "BOOT2 = cdrom0:\\GAME.ELF;1"),
    ] {
        let mut image = vec![0; 32 * 2048];
        let pvd = &mut image[16 * 2048..17 * 2048];
        pvd[..7].copy_from_slice(b"\x01CD001\x01");
        let root = &mut pvd[156..190];
        root[0] = 34;
        root[2] = 20;
        root[10..14].copy_from_slice(&2048u32.to_le_bytes());
        root[25] = 2;
        let cnf = &mut image[20 * 2048..21 * 2048];
        cnf[0] = 45;
        cnf[2] = 24;
        cnf[10] = line.len() as u8;
        cnf[32] = 12;
        cnf[33..45].copy_from_slice(b"SYSTEM.CNF;1");
        image[24 * 2048..24 * 2048 + line.len()].copy_from_slice(line.as_bytes());
        fs::write(&path, &image).unwrap();
        assert_eq!(detect_console(&path).unwrap(), Some((system, "iso")));
        image[20 * 2048 + 2..20 * 2048 + 6].fill(0xff);
        fs::write(&path, &image).unwrap();
        assert_eq!(detect_console(&path).unwrap(), None);
    }
    for (system, name, magic) in [
        ("xbox", b"default.xbe", b"XBEH"),
        ("xbox360", b"default.xex", b"XEX2"),
    ] {
        let mut image = vec![0; 40 * 2048];
        let header = &mut image[32 * 2048..33 * 2048];
        header[..20].copy_from_slice(b"MICROSOFT*XBOX*MEDIA");
        header[20] = 34;
        header[24] = 64;
        let entry = &mut image[34 * 2048..35 * 2048];
        entry[4] = 36;
        entry[8] = 4;
        entry[13] = 11;
        entry[14..25].copy_from_slice(name);
        image[36 * 2048..36 * 2048 + 4].copy_from_slice(magic);
        fs::write(&path, &image).unwrap();
        assert_eq!(detect_console(&path).unwrap(), Some((system, "iso")));
        image[36 * 2048..36 * 2048 + 4].fill(0);
        fs::write(&path, &image).unwrap();
        assert_eq!(detect_console(&path).unwrap(), None);
    }
}

#[test]
fn existing_builtin_profiles_get_new_formats_and_custom_lists_persist() {
    let temp = tempfile::tempdir().unwrap();
    let mut store = Store::open(temp.path()).unwrap();
    let gc = store
        .settings
        .profiles
        .iter_mut()
        .find(|p| p.system == "gamecube")
        .unwrap();
    gc.extensions.retain(|e| e != "wia" && e != "m3u");
    gc.name = "My Dolphin".into();
    let wii = store
        .settings
        .profiles
        .iter_mut()
        .find(|p| p.system == "wii")
        .unwrap();
    wii.extensions = vec!["iso".into()];
    assert!(store.settings.add_missing_presets(temp.path()));
    let gc = store
        .settings
        .profiles
        .iter()
        .find(|p| p.system == "gamecube")
        .unwrap();
    assert!(gc.accepts(Path::new("game.wia")));
    assert_eq!(gc.name, "My Dolphin");
    assert_eq!(
        store
            .settings
            .profiles
            .iter()
            .find(|p| p.system == "wii")
            .unwrap()
            .extensions,
        ["iso"]
    );
    assert!(!store.settings.add_missing_presets(temp.path()));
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
        None,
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
        None,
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
