use frontend_core::{
    import_paths, load_json, Backend, LaunchPlan, Settings, Store, WiiControls, WiiDevice,
};
use std::fs;

#[test]
fn mouse_pointing_is_opt_in_requires_new_core_and_tracks_only_real_slots() {
    let root = tempfile::tempdir().unwrap();
    let mut settings = Settings::new(root.path());
    settings.retroarch = root.path().join("retroarch.exe");
    fs::write(&settings.retroarch, b"fixture").unwrap();
    let core = root.path().join("dolphin_libretro.dll");
    fs::write(&core, b"old core").unwrap();
    let mut profile = settings
        .profiles
        .iter()
        .find(|p| p.id == "wii-dolphin")
        .unwrap()
        .clone();
    profile.backend = Backend::Libretro {
        core_path: core.clone(),
    };
    let rom = root.path().join("test.iso");
    fs::write(&rom, b"fixture").unwrap();
    let game = import_paths(&[rom], &profile).unwrap().games.remove(0);
    settings.wii_controls.enable_real_remotes(4).unwrap();
    assert!(settings.wii_controls.mouse_pointer_player.is_none());
    LaunchPlan::prepare(root.path(), &settings, &profile, &game).unwrap();
    settings.wii_controls.mouse_pointer_player = Some(2);
    assert!(LaunchPlan::prepare(root.path(), &settings, &profile, &game)
        .unwrap_err()
        .contains("needs an update"));
    let marker = b"MULTICONSOLE_MOUSE_IR_V1";
    let mut capable = vec![0; 65540];
    capable.extend_from_slice(marker);
    fs::write(&core, capable).unwrap();
    let plan = LaunchPlan::prepare(root.path(), &settings, &profile, &game).unwrap();
    assert!(plan
        .command()
        .get_envs()
        .any(|(k, v)| k == "MULTICONSOLE_MOUSE_IR_PLAYER" && v == Some(std::ffi::OsStr::new("2"))));
    settings.wii_controls.ports[1] = WiiDevice::Disconnected;
    assert!(settings.wii_controls.validate().is_err());
    settings.wii_controls.normalize_mouse_pointer();
    assert_eq!(settings.wii_controls.mouse_pointer_player, None);
    settings.wii_controls.mouse_pointer_player = Some(1);
    settings.wii_controls.enable_bluetooth_passthrough();
    assert_eq!(settings.wii_controls.mouse_pointer_player, None);
    let old: WiiControls = serde_json::from_str("{}").unwrap();
    assert_eq!(old.mouse_pointer_player, None);
}

#[test]
fn four_saved_slots_survive_restart_without_a_game_or_unrelated_changes() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path()).unwrap();
    store.settings.keyboard_controls.keys[0] = "c".into();
    store.save_settings().unwrap();
    let mut draft = store.settings.wii_controls.clone();
    draft.sensor_bar_top = true;
    draft.keys[0] = "v".into();
    draft.enable_real_remotes(4).unwrap();
    draft.mouse_pointer_player = Some(2);
    store.save_wii_controls(&draft).unwrap();
    assert!(store.library.games.is_empty());
    drop(store);
    let store = Store::open(dir.path()).unwrap();
    assert_eq!(store.settings.wii_controls, draft);
    assert_eq!(
        store.settings.wii_controls.ports,
        [WiiDevice::RealRemote; 4]
    );
    assert_eq!(store.settings.keyboard_controls.keys[0], "c");
}

#[test]
fn failed_save_preserves_active_setup_and_allows_retry() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path()).unwrap();
    let original = store.settings.wii_controls.clone();
    let mut draft = original.clone();
    draft.enable_real_remotes(4).unwrap();
    let path = dir.path().join("settings.json");
    let backup = dir.path().join("original-settings.json");
    fs::rename(&path, &backup).unwrap();
    fs::create_dir(&path).unwrap();
    assert!(store.save_wii_controls(&draft).is_err());
    assert_eq!(store.settings.wii_controls, original);
    assert_eq!(draft.ports, [WiiDevice::RealRemote; 4]);
    fs::remove_dir(&path).unwrap();
    fs::rename(&backup, &path).unwrap();
    store.save_wii_controls(&draft).unwrap();
    let persisted: Settings = load_json(&path).unwrap();
    assert_eq!(persisted.wii_controls, draft);
}

#[test]
fn launch_preserves_exact_standard_slots_and_separates_passthrough() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut store = Store::open(root).unwrap();
    store.settings.retroarch = root.join("retroarch.exe");
    fs::write(&store.settings.retroarch, b"fixture").unwrap();
    let core = root.join("dolphin_libretro.dll");
    fs::write(&core, b"fixture").unwrap();
    let mut profile = store
        .settings
        .profiles
        .iter()
        .find(|p| p.id == "wii-dolphin")
        .unwrap()
        .clone();
    profile.backend = Backend::Libretro { core_path: core };
    let rom = root.join("test.iso");
    fs::write(&rom, b"fixture").unwrap();
    let game = import_paths(&[rom], &profile).unwrap().games.remove(0);
    let mut setups: Vec<WiiControls> = (1..=4)
        .map(|count| {
            let mut draft = WiiControls::default();
            draft.enable_real_remotes(count).unwrap();
            draft
        })
        .collect();
    setups.push(WiiControls {
        enabled: true,
        ports: [
            WiiDevice::Upright,
            WiiDevice::RealRemote,
            WiiDevice::Disconnected,
            WiiDevice::RealRemote,
        ],
        ..Default::default()
    });
    for draft in setups {
        store.save_wii_controls(&draft).unwrap();
        let persisted: Settings = load_json(&root.join("settings.json")).unwrap();
        let plan = LaunchPlan::prepare(root, &persisted, &profile, &game).unwrap();
        let devices: Vec<_> = plan
            .args
            .windows(2)
            .filter(|pair| pair[0] == "--device")
            .map(|pair| pair[1].to_string_lossy().into_owned())
            .collect();
        let expected: Vec<_> = draft
            .ports
            .iter()
            .enumerate()
            .map(|(i, p)| format!("{}:{}", i + 1, p.libretro_id()))
            .collect();
        assert_eq!(devices, expected);
    }
    let mut passthrough = WiiControls::default();
    passthrough.enable_bluetooth_passthrough();
    store.save_wii_controls(&passthrough).unwrap();
    let plan = LaunchPlan::prepare(root, &store.settings, &profile, &game).unwrap();
    assert!(!plan.args.iter().any(|a| a == "--device"));
}
