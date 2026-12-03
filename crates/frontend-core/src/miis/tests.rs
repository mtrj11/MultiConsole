use super::*;

fn fixture(name: &str) -> Vec<u8> {
    let mut bytes = vec![0; DB_SIZE];
    bytes[..4].copy_from_slice(b"RNOD");
    bytes[7424..7428].copy_from_slice(b"RNHD");
    for (i, c) in name.encode_utf16().take(10).enumerate() {
        bytes[6 + i * 2..8 + i * 2].copy_from_slice(&c.to_be_bytes());
    }
    bytes[100_000] = 37; // Parade bytes must survive every transfer.
    bytes[600_000] = 81;
    let crc = crc16(&bytes[..CRC_OFFSET]);
    bytes[CRC_OFFSET..CRC_OFFSET + 2].copy_from_slice(&crc.to_be_bytes());
    bytes
}
fn home() -> tempfile::TempDir {
    let home = tempfile::tempdir().unwrap();
    write(&root(home.path()).join("enabled"), b"1").unwrap();
    home
}
fn game() -> Game {
    let path = PathBuf::from("example.iso");
    Game {
        id: crate::path_id("wii", &path),
        title: "Example".into(),
        system: "wii".into(),
        profile_id: "wii-dolphin".into(),
        path,
        favorite: false,
        added_at: 0,
        last_played: None,
    }
}
#[test]
fn validates_structure_checksum_and_names_without_rewriting() {
    assert_eq!(crc16(b"123456789"), 0x31c3);
    let bytes = fixture("Miles");
    assert_eq!(names(&bytes).unwrap(), ["Miles"]);
    for len in [0, 4, 7428, CRC_OFFSET, DB_SIZE - 1] {
        assert!(names(&bytes[..len]).is_err());
    }
    for offset in [0, 7424, 100, CRC_OFFSET] {
        let mut invalid = bytes.clone();
        invalid[offset] ^= 1;
        assert!(names(&invalid).is_err());
    }
}
#[test]
fn synchronizes_full_collection_and_preserves_other_nand_files() {
    let home = home();
    let game = game();
    let save = home.path().join("saves").join(&game.id);
    let original = fixture("Original");
    let changed = fixture("Edited");
    write(&master(home.path()), &original).unwrap();
    let progress = save.join("User/Wii/title/00010000/data/progress.bin");
    write(&progress, b"campaign").unwrap();
    let lease = Lease::begin(home.path(), &save, Path::new("retroarch.exe"))
        .unwrap()
        .unwrap();
    assert_eq!(read(&save.join(DB_REL), DB_SIZE).unwrap(), original);
    write(&save.join(DB_REL), &changed).unwrap();
    lease.finish().unwrap();
    drop(lease);
    assert_eq!(read(&master(home.path()), DB_SIZE).unwrap(), changed);
    assert_eq!(read(&progress, 100).unwrap(), b"campaign");
    assert_eq!(
        read(&backup(home.path(), &original).unwrap(), DB_SIZE).unwrap(),
        original
    );
}
#[test]
fn rejects_conflict_and_explicit_resolution_backs_up_old_collection() {
    let home = home();
    let game = game();
    let save = home.path().join("saves").join(&game.id);
    let shared = fixture("Shared");
    let existing = fixture("Existing");
    write(&master(home.path()), &shared).unwrap();
    write(&save.join(DB_REL), &existing).unwrap();
    assert!(Lease::begin(home.path(), &save, Path::new("retroarch.exe")).is_err());
    assert_eq!(read(&save.join(DB_REL), DB_SIZE).unwrap(), existing);
    use_shared_for_game(home.path(), &game).unwrap();
    assert_eq!(read(&save.join(DB_REL), DB_SIZE).unwrap(), shared);
    assert_eq!(
        read(&backup(home.path(), &existing).unwrap(), DB_SIZE).unwrap(),
        existing
    );
    Lease::begin(home.path(), &save, Path::new("retroarch.exe"))
        .unwrap()
        .unwrap()
        .abort()
        .unwrap();
}
#[test]
fn backup_failure_and_invalid_output_cannot_replace_shared_miis() {
    let home = home();
    let game = game();
    let save = home.path().join("saves").join(&game.id);
    let original = fixture("Original");
    write(&master(home.path()), &original).unwrap();
    let lease = Lease::begin(home.path(), &save, Path::new("retroarch.exe"))
        .unwrap()
        .unwrap();
    write(&save.join(DB_REL), b"broken").unwrap();
    assert!(lease.finish().is_err());
    write(&save.join(DB_REL), &fixture("Edited")).unwrap();
    write(&backups_dir(home.path()), b"blocks directory creation").unwrap();
    assert!(lease.finish().is_err());
    assert_eq!(read(&master(home.path()), DB_SIZE).unwrap(), original);
    assert!(lease.guard.journal_path().is_file());
}
#[test]
fn concurrent_collection_change_is_not_silently_overwritten() {
    let home = home();
    let game = game();
    let save = home.path().join("saves").join(&game.id);
    write(&master(home.path()), &fixture("Original")).unwrap();
    let lease = Lease::begin(home.path(), &save, Path::new("retroarch.exe"))
        .unwrap()
        .unwrap();
    assert!(Guard::acquire(home.path()).is_err());
    let external = fixture("External");
    write(&master(home.path()), &external).unwrap();
    write(&save.join(DB_REL), &fixture("Edited")).unwrap();
    assert!(lease.finish().is_err());
    assert_eq!(read(&master(home.path()), DB_SIZE).unwrap(), external);
}
#[test]
fn interrupted_commit_can_be_retried_and_does_not_duplicate_backups() {
    let home = home();
    let game = game();
    let save = home.path().join("saves").join(&game.id);
    write(&master(home.path()), &fixture("Original")).unwrap();
    let lease = Lease::begin(home.path(), &save, Path::new("retroarch.exe"))
        .unwrap()
        .unwrap();
    let changed = fixture("Edited");
    write(&save.join(DB_REL), &changed).unwrap();
    let journal = lease.guard.journal().unwrap().unwrap();
    lease.guard.finish(&journal).unwrap();
    lease.guard.save_journal(&journal).unwrap();
    lease.guard.finish(&journal).unwrap();
    assert_eq!(read(&master(home.path()), DB_SIZE).unwrap(), changed);
    assert_eq!(fs::read_dir(backups_dir(home.path())).unwrap().count(), 1);
}
#[cfg(windows)]
#[test]
fn launcher_close_leaves_live_child_protected_then_recovers_after_exit() {
    use std::os::windows::process::CommandExt;
    let home = home();
    let game = game();
    let save = home.path().join("saves").join(&game.id);
    write(&master(home.path()), &fixture("Original")).unwrap();
    let lease = Lease::begin(home.path(), &save, Path::new("retroarch.exe"))
        .unwrap()
        .unwrap();
    let mut child = Command::new("powershell.exe")
        .creation_flags(0x08000000)
        .args(["-NoProfile", "-Command", "Start-Sleep -Seconds 30"])
        .spawn()
        .unwrap();
    lease.started(child.id()).unwrap();
    drop(lease);
    assert!(inspect(home.path()).is_err());
    write(&save.join(DB_REL), &fixture("Recovered")).unwrap();
    child.kill().unwrap();
    child.wait().unwrap();
    assert_eq!(inspect(home.path()).unwrap().names, ["Recovered"]);
}
#[test]
fn unknown_launch_never_recovers_while_child_might_exist() {
    let home = home();
    let game = game();
    let save = home.path().join("saves").join(&game.id);
    drop(
        Lease::begin(home.path(), &save, Path::new("retroarch.exe"))
            .unwrap()
            .unwrap(),
    );
    assert!(inspect(home.path()).is_err());
}
#[test]
fn channel_validation_rejects_wrong_title_and_truncated_sections() {
    let ticket_start = 64;
    let tmd_start = 64 + 0x2c0;
    let data_start = tmd_start + 0x200;
    let mut bytes = vec![0; data_start + 64];
    bytes[..4].copy_from_slice(&32_u32.to_be_bytes());
    bytes[4..6].copy_from_slice(b"Is");
    // One content record requires 0x208 TMD bytes, padded to 0x240.
    bytes.resize(tmd_start + 0x240 + 64, 0);
    bytes[16..20].copy_from_slice(&0x2a4_u32.to_be_bytes());
    bytes[20..24].copy_from_slice(&0x208_u32.to_be_bytes());
    bytes[24..28].copy_from_slice(&64_u32.to_be_bytes());
    bytes[tmd_start + 0x1df] = 1;
    bytes[tmd_start + 0x1e4 + 15] = 64;
    for (start, offset) in [(ticket_start, 0x1dc), (tmd_start, 0x18c)] {
        bytes[start..start + 4].copy_from_slice(&0x0001_0001_u32.to_be_bytes());
        bytes[start + offset..start + offset + 8].copy_from_slice(&CHANNEL_ID.to_be_bytes());
    }
    validate_wad(&bytes).unwrap();
    assert!(validate_wad(&bytes[..bytes.len() - 1]).is_err());
    bytes[tmd_start + 0x193] ^= 1;
    assert!(validate_wad(&bytes).is_err());
}

#[cfg(windows)]
#[test]
fn explicit_recovery_handles_corrupt_first_save_and_divergent_collections() {
    let home = home();
    let game = game();
    let save = home.path().join("saves").join(&game.id);
    let lease = Lease::begin(
        home.path(),
        &save,
        Path::new("definitely-not-a-running-emulator.exe"),
    )
    .unwrap()
    .unwrap();
    write(&save.join(DB_REL), b"truncated").unwrap();
    drop(lease);
    assert!(resolve_session(home.path(), true).is_err());
    resolve_session(home.path(), false).unwrap();
    assert!(!save.join(DB_REL).exists());
    assert!(!master(home.path()).exists());
    assert!(backups_dir(home.path())
        .join(format!("{}.dat", hash(b"truncated")))
        .is_file());
    write(&master(home.path()), &fixture("Original")).unwrap();
    let lease = Lease::begin(
        home.path(),
        &save,
        Path::new("definitely-not-a-running-emulator.exe"),
    )
    .unwrap()
    .unwrap();
    write(&save.join(DB_REL), &fixture("Edited")).unwrap();
    write(&master(home.path()), &fixture("External")).unwrap();
    drop(lease);
    resolve_session(home.path(), true).unwrap();
    assert_eq!(inspect(home.path()).unwrap().names, ["Edited"]);
}

#[test]
fn channel_keyboard_controls_do_not_change_game_settings() {
    let settings = crate::Settings::new(Path::new("test"));
    let before = settings.wii_controls.clone();
    let channel = channel_settings(&settings, true);
    channel.wii_controls.validate().unwrap();
    assert!(channel.wii_controls.keyboard_enabled);
    assert_eq!(channel.wii_controls.pointer_mode, 2);
    assert_eq!(settings.wii_controls, before);
    assert_eq!(channel_settings(&settings, false).wii_controls, before);
}

#[test]
fn only_wii_installs_the_channel() {
    for (system, expected) in [
        ("wii", true),
        ("gamecube", false),
        ("n64", false),
        ("gb", false),
    ] {
        assert_eq!(
            crate::console_install::plan(&[system.into()])
                .unwrap()
                .iter()
                .any(|p| p.id == "wii-miis"),
            expected
        );
    }
}

#[test]
#[ignore = "Requires user-supplied Mii Channel ZIP, a Mii database, and real Defender scans"]
fn mii_module_live_install_keeps_existing_collection() {
    let zip = PathBuf::from(
        std::env::var_os("MULTICONSOLE_MII_TEST_ZIP").expect("Set MULTICONSOLE_MII_TEST_ZIP"),
    );
    let database = PathBuf::from(
        std::env::var_os("MULTICONSOLE_MII_TEST_DB").expect("Set MULTICONSOLE_MII_TEST_DB"),
    );
    let home = tempfile::tempdir().unwrap();
    import_collection(home.path(), &database).unwrap();
    let original = read(&master(home.path()), DB_SIZE).unwrap();
    let cache = home
        .path()
        .join("console-packages/downloads/wii-miis.archive");
    fs::create_dir_all(cache.parent().unwrap()).unwrap();
    fs::copy(zip, cache).unwrap();
    for _ in 0..2 {
        crate::console_install::install_mii_channel(
            home.path(),
            &crate::ImportControl::default(),
            |_| {},
        )
        .unwrap();
        assert!(channel_game(home.path(), "wii-dolphin").is_ok());
        assert_eq!(read(&master(home.path()), DB_SIZE).unwrap(), original);
    }
}
