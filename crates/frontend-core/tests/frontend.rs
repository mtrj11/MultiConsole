use frontend_core::{
    import_paths, load_json, save_json, Backend, CoreProfile, LaunchPlan, Library, Settings, Store,
};
use std::{fs, path::Path};

fn fixture(root: &Path) -> (Settings, CoreProfile) {
    let mut settings = Settings::new(root);
    settings.retroarch = root.join("runtime with spaces.exe");
    fs::write(&settings.retroarch, b"fixture").unwrap();
    let core_path = root.join("test core.dll");
    fs::write(&core_path, b"fixture").unwrap();
    settings.profiles[0].backend = Backend::Libretro { core_path };
    settings.firmware_dir = root.join("firmware");
    let profile = settings.profiles[0].clone();
    (settings, profile)
}

#[test]
fn importing_is_recursive_case_insensitive_and_preserves_favorites_on_repeat() {
    let dir = tempfile::tempdir().unwrap();
    let (_, profile) = fixture(dir.path());
    let nested = dir.path().join("nested");
    fs::create_dir(&nested).unwrap();
    fs::write(nested.join("A_Game.Z64"), b"rom").unwrap();
    fs::write(nested.join("B_game.n64"), b"rom").unwrap();
    fs::write(nested.join("notes.txt"), b"not a game").unwrap();
    let result = import_paths(&[nested.clone(), nested.join("A_Game.Z64")], &profile).unwrap();
    assert_eq!(result.games.len(), 2);
    assert_eq!(result.games[0].title, "A Game");
    let mut library = Library::default();
    assert_eq!(library.merge(result.games), 2);
    library.games[0].favorite = true;
    assert_eq!(
        library.merge(import_paths(&[nested], &profile).unwrap().games),
        0
    );
    assert!(library.games[0].favorite);
}

#[test]
fn same_filename_in_different_directories_has_distinct_save_identity() {
    let dir = tempfile::tempdir().unwrap();
    let (settings, profile) = fixture(dir.path());
    for folder in ["one", "two"] {
        fs::create_dir(dir.path().join(folder)).unwrap();
        fs::write(dir.path().join(folder).join("game.z64"), b"rom").unwrap();
    }
    let result = import_paths(&[dir.path().into()], &profile).unwrap();
    assert_eq!(result.games.len(), 2);
    let first = LaunchPlan::prepare(dir.path(), &settings, &profile, &result.games[0]).unwrap();
    let second = LaunchPlan::prepare(dir.path(), &settings, &profile, &result.games[1]).unwrap();
    assert_ne!(first.save_dir, second.save_dir);
}

#[test]
fn launch_uses_literal_argument_boundaries_and_isolated_configs() {
    let dir = tempfile::tempdir().unwrap();
    let (settings, profile) = fixture(dir.path());
    let path = dir.path().join("Game & echo SURPRISE.z64");
    fs::write(&path, b"rom").unwrap();
    let game = import_paths(&[path], &profile).unwrap().games.remove(0);
    let plan = LaunchPlan::prepare(dir.path(), &settings, &profile, &game).unwrap();
    let args: Vec<_> = plan
        .command()
        .get_args()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    assert_eq!(args.len(), 8);
    assert_eq!(args[5], "--libretro");
    assert!(args[7].ends_with("Game & echo SURPRISE.z64"));
    assert!(!args.iter().any(|a| a == "&"));
    let config = fs::read_to_string(&args[4]).unwrap();
    assert!(config.contains("savefile_directory"));
    assert!(config.contains(&game.id));
    assert!(config.contains("video_fullscreen = \"false\""));
    assert!(!config.contains("\\?\\"));
}

#[test]
fn user_runtime_preferences_are_not_replaced_on_next_launch() {
    let dir = tempfile::tempdir().unwrap();
    let (settings, profile) = fixture(dir.path());
    let path = dir.path().join("game.z64");
    fs::write(&path, b"rom").unwrap();
    let game = import_paths(&[path], &profile).unwrap().games.remove(0);
    LaunchPlan::prepare(dir.path(), &settings, &profile, &game).unwrap();
    fs::write(
        dir.path().join("retroarch.cfg"),
        "custom_user_setting = \"preserve me\"\n",
    )
    .unwrap();
    LaunchPlan::prepare(dir.path(), &settings, &profile, &game).unwrap();
    assert_eq!(
        fs::read_to_string(dir.path().join("retroarch.cfg")).unwrap(),
        "custom_user_setting = \"preserve me\"\n"
    );
}

#[test]
fn missing_game_core_and_runtime_have_actionable_errors() {
    let dir = tempfile::tempdir().unwrap();
    let (mut settings, mut profile) = fixture(dir.path());
    let path = dir.path().join("game.z64");
    fs::write(&path, b"rom").unwrap();
    let mut game = import_paths(&[path], &profile).unwrap().games.remove(0);
    game.path = dir.path().join("missing.z64");
    game.id = frontend_core::path_id("n64", &game.path);
    assert!(LaunchPlan::prepare(dir.path(), &settings, &profile, &game)
        .unwrap_err()
        .contains("Game not found"));
    profile.backend = Backend::Libretro {
        core_path: dir.path().join("missing.dll"),
    };
    assert!(settings
        .readiness(&profile)
        .unwrap_err()
        .contains("Core file not found"));
    settings.retroarch = dir.path().join("missing.exe");
    assert!(settings
        .readiness(&profile)
        .unwrap_err()
        .contains("RetroArch"));
}

#[test]
fn excluded_consoles_duplicate_ids_and_invalid_profiles_are_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let (mut settings, mut profile) = fixture(dir.path());
    settings.profiles.push(profile.clone());
    assert!(settings.validate().unwrap_err().contains("Duplicate"));
    for excluded in ["ds", "dsi", "3ds", "2ds"] {
        profile.system = excluded.into();
        assert!(profile.validate().is_err());
    }
    profile.system = "n64".into();
    profile.id = "../outside".into();
    assert!(profile.validate().is_err());
}

#[test]
fn standalone_profiles_substitute_rom_without_a_shell() {
    let dir = tempfile::tempdir().unwrap();
    let (settings, mut profile) = fixture(dir.path());
    profile.system = "ps2".into();
    profile.extensions = vec!["iso".into()];
    profile.backend = Backend::Standalone {
        executable: settings.retroarch.clone(),
        args: vec!["-batch".into(), "{rom}".into()],
    };
    let path = dir.path().join("my game.iso");
    fs::write(&path, b"fixture").unwrap();
    let game = import_paths(&[path], &profile).unwrap().games.remove(0);
    let plan = LaunchPlan::prepare(dir.path(), &settings, &profile, &game).unwrap();
    assert_eq!(plan.args.len(), 2);
    assert_eq!(plan.args[0], "-batch");
    assert!(plan.args[1].to_string_lossy().ends_with("my game.iso"));
    profile.backend = Backend::Standalone {
        executable: settings.retroarch,
        args: vec!["-batch".into()],
    };
    assert!(profile.validate().unwrap_err().contains("{rom}"));
}

#[test]
fn settings_round_trip_and_atomic_replace_work() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path()).unwrap();
    store.settings.fullscreen = true;
    store.save_settings().unwrap();
    drop(store);
    assert!(Store::open(dir.path()).unwrap().settings.fullscreen);
    let path = dir.path().join("extra.json");
    save_json(&path, &vec![1, 2]).unwrap();
    save_json(&path, &vec![3]).unwrap();
    assert_eq!(load_json::<Vec<u8>>(&path).unwrap(), vec![3]);
}

#[test]
fn catalog_upgrade_preserves_custom_profiles_and_is_idempotent() {
    let dir = tempfile::tempdir().unwrap();
    let mut settings = Settings::new(dir.path());
    settings.profiles.truncate(1);
    settings.profiles[0].name = "My N64".into();
    settings.fullscreen = true;
    let mut custom = frontend_core::core_presets()
        .iter()
        .find(|p| p.system == "wii")
        .unwrap()
        .profile(dir.path());
    custom.id = "my-wii".into();
    custom.backend = Backend::Standalone {
        executable: dir.path().join("My Dolphin.exe"),
        args: vec!["-e".into(), "{rom}".into()],
    };
    settings.profiles.push(custom.clone());
    save_json(&dir.path().join("settings.json"), &settings).unwrap();
    let store = Store::open(dir.path()).unwrap();
    assert!(store.settings.fullscreen);
    assert_eq!(store.settings.profiles[0].name, "My N64");
    assert_eq!(
        store
            .settings
            .profiles
            .iter()
            .filter(|p| p.system == "wii")
            .collect::<Vec<_>>(),
        vec![&custom]
    );
    let count = store.settings.profiles.len();
    assert_eq!(count, frontend_core::core_presets().len());
    drop(store);
    let mut reopened = Store::open(dir.path()).unwrap();
    assert!(!reopened.settings.add_missing_presets(dir.path()));
    assert_eq!(reopened.settings.profiles.len(), count);
}

#[test]
fn library_lock_blocks_second_writer_and_releases_on_close() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    assert!(Store::open(dir.path())
        .err()
        .unwrap()
        .contains("already open"));
    drop(store);
    assert!(Store::open(dir.path()).is_ok());
}

#[test]
fn removed_placeholders_stay_readable_but_are_not_added_to_new_setups() {
    let dir = tempfile::tempdir().unwrap();
    let mut settings = Settings::new(dir.path());
    for id in [
        "ps4",
        "ps5",
        "vita",
        "switch",
        "switch2",
        "xboxone",
        "xboxseries",
    ] {
        assert!(!frontend_core::supported_system(id));
        assert!(!settings.profiles.iter().any(|p| p.system == id));
    }
    let mut legacy = settings.profiles[0].clone();
    legacy.id = "my-old-ps5".into();
    legacy.system = "ps5".into();
    legacy.name = "Preserved custom setup".into();
    settings.profiles.push(legacy.clone());
    save_json(&dir.path().join("settings.json"), &settings).unwrap();
    let store = Store::open(dir.path()).unwrap();
    assert_eq!(
        store.settings.profiles.iter().find(|p| p.id == legacy.id),
        Some(&legacy)
    );
    assert_eq!(
        store.settings.profiles.len(),
        frontend_core::core_presets().len() + 1
    );
    for console in &frontend_core::console_install::catalog().consoles {
        assert!(frontend_core::supported_system(&console.system));
    }
    assert_eq!(
        frontend_core::core_presets().len(),
        frontend_core::console_install::catalog().consoles.len()
    );
}

#[test]
fn startup_update_checks_default_on_and_keep_a_saved_opt_out() {
    let dir = tempfile::tempdir().unwrap();
    let original = Settings::new(dir.path());
    assert!(original.check_updates_on_startup);
    let mut old_json = serde_json::to_value(&original).unwrap();
    old_json
        .as_object_mut()
        .unwrap()
        .remove("check_updates_on_startup");
    save_json(&dir.path().join("settings.json"), &old_json).unwrap();
    let mut store = Store::open(dir.path()).unwrap();
    assert!(store.settings.check_updates_on_startup);
    let mut settings = store.settings.clone();
    settings.check_updates_on_startup = false;
    store.commit_settings(settings).unwrap();
    drop(store);
    let store = Store::open(dir.path()).unwrap();
    assert!(!store.settings.check_updates_on_startup);
    assert_eq!(store.settings.profiles, original.profiles);
}

#[test]
fn console_search_and_collection_filters_intersect_and_recent_sorts_newest() {
    use frontend_core::{Collection, Game};
    let make = |id: &str, system: &str, favorite, last_played| Game {
        id: id.into(),
        title: format!("Game {id}"),
        system: system.into(),
        profile_id: "test".into(),
        path: id.into(),
        favorite,
        added_at: 0,
        last_played,
    };
    let library = Library {
        version: 1,
        games: vec![
            make("A", "wii", true, Some(10)),
            make("B", "wiiu", true, Some(30)),
            make("C", "wii", false, Some(20)),
            make("D", "wii", true, None),
        ],
    };
    assert_eq!(
        library.visible_indices(Some("wii"), Collection::All, ""),
        vec![0, 2, 3]
    );
    assert_eq!(
        library.visible_indices(Some("wii"), Collection::Favorites, ""),
        vec![0, 3]
    );
    assert_eq!(
        library.visible_indices(Some("wii"), Collection::Recent, ""),
        vec![2, 0]
    );
    assert_eq!(
        library.visible_indices(None, Collection::Recent, ""),
        vec![1, 2, 0]
    );
    assert_eq!(
        library.visible_indices(Some("wii"), Collection::Favorites, " GAME d "),
        vec![3]
    );
    assert!(library
        .visible_indices(Some("wiiu"), Collection::All, "Game A")
        .is_empty());
}

#[test]
fn bundled_profiles_validate_and_wii_u_launch_keeps_argument_boundaries() {
    let dir = tempfile::tempdir().unwrap();
    let settings = Settings::new(dir.path());
    settings.validate().unwrap();
    for preset in frontend_core::core_presets() {
        let profile = preset.profile(dir.path());
        profile.validate().unwrap();
        assert!(preset.docs.starts_with("https://"));
        assert!(!preset.setup.is_empty());
    }
    let mut profile = settings
        .profiles
        .iter()
        .find(|p| p.system == "wiiu")
        .unwrap()
        .clone();
    let executable = dir.path().join("Cemu.exe");
    fs::write(&executable, b"fixture").unwrap();
    if let Backend::Standalone {
        executable: path, ..
    } = &mut profile.backend
    {
        *path = executable;
    } else {
        panic!("Cemu must be standalone");
    }
    let rom = dir.path().join("Game & name.wua");
    fs::write(&rom, b"fixture").unwrap();
    let game = import_paths(&[rom], &profile).unwrap().games.remove(0);
    let plan = LaunchPlan::prepare(dir.path(), &settings, &profile, &game).unwrap();
    assert_eq!(plan.args.len(), 2);
    assert_eq!(plan.args[0], "-g");
    assert!(plan.args[1].to_string_lossy().ends_with("Game & name.wua"));
}

#[test]
fn extracted_playstation_scan_ignores_binary_assets_and_uses_game_folder_title() {
    let dir = tempfile::tempdir().unwrap();
    let profile = frontend_core::core_presets()
        .iter()
        .find(|p| p.system == "ps3")
        .unwrap()
        .profile(dir.path());
    let game_dir = dir.path().join("My_PS3_Game/PS3_GAME/USRDIR");
    fs::create_dir_all(&game_dir).unwrap();
    fs::write(game_dir.join("EBOOT.BIN"), b"fixture").unwrap();
    fs::write(game_dir.join("textures.bin"), b"fixture").unwrap();
    let result = import_paths(&[dir.path().into()], &profile).unwrap();
    assert_eq!(result.games.len(), 1);
    assert_eq!(result.games[0].title, "My PS3 Game");
}

#[test]
fn each_bundled_adapter_builds_a_launch_plan_for_a_supported_file() {
    let dir = tempfile::tempdir().unwrap();
    let (settings, _) = fixture(dir.path());
    for asset in ["PPSSPP/flash0/font/ltn0.pgf", "PPSSPP/ppge_atlas.zim"] {
        let path = settings.firmware_dir.join(asset);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "fixture asset").unwrap();
    }
    for preset in frontend_core::core_presets() {
        let mut profile = preset.profile(dir.path());
        match &mut profile.backend {
            Backend::Libretro { core_path } => {
                fs::create_dir_all(core_path.parent().unwrap()).unwrap();
                fs::write(core_path, b"fixture").unwrap();
            }
            Backend::Standalone { executable, .. } => {
                fs::create_dir_all(executable.parent().unwrap()).unwrap();
                fs::write(executable, b"fixture").unwrap();
            }
        }
        let folder = dir.path().join(&profile.system);
        fs::create_dir_all(&folder).unwrap();
        let game_path = folder.join(format!("EBOOT.{}", profile.extensions[0]));
        fs::write(&game_path, b"fixture").unwrap();
        let game = import_paths(&[game_path], &profile)
            .unwrap()
            .games
            .remove(0);
        let plan = LaunchPlan::prepare(dir.path(), &settings, &profile, &game).unwrap();
        assert!(
            plan.args
                .iter()
                .any(|arg| arg.to_string_lossy().contains("EBOOT.")),
            "{}",
            preset.id
        );
        assert!(!plan
            .args
            .iter()
            .any(|arg| arg.to_string_lossy().contains("{rom}")));
    }
}

#[test]
fn wii_controls_are_scoped_and_preserve_existing_emulator_options() {
    use frontend_core::WiiDevice;
    let dir = tempfile::tempdir().unwrap();
    let (mut settings, mut profile) = fixture(dir.path());
    profile.system = "wii".into();
    profile.extensions = vec!["iso".into()];
    let core = dir.path().join("dolphin_libretro.dll");
    fs::write(&core, b"fixture").unwrap();
    profile.backend = Backend::Libretro { core_path: core };
    let rom = dir.path().join("Wii game.iso");
    fs::write(&rom, b"fixture").unwrap();
    let game = import_paths(&[rom], &profile).unwrap().games.remove(0);
    let base = "dolphin_efb_scale = \"3\"\ndolphin_ir_mode = \"1\"\ndolphin_bluetooth_passthrough = \"enabled\"\ndolphin_ir_passthrough = \"enabled\"\ndolphin_save_load_settings = \"enabled\"\ndolphin_alt_gc_ports_on_wii = \"enabled\"\n";
    fs::write(dir.path().join("core-options.cfg"), base).unwrap();
    let input_folder = dir.path().join("saves").join(&game.id).join("User/Config");
    fs::create_dir_all(&input_folder).unwrap();
    fs::write(input_folder.join("WiimoteNew.ini"), "my original controls").unwrap();
    let legacy_folder = dir
        .path()
        .join("saves")
        .join(&game.id)
        .join("dolphin-emu/User/Config");
    fs::create_dir_all(&legacy_folder).unwrap();
    fs::write(legacy_folder.join("GCPadNew.ini"), "legacy controls").unwrap();
    settings.wii_controls.enabled = true;
    settings.wii_controls.keyboard_enabled = true;
    settings.wii_controls.ports[1] = WiiDevice::Nunchuk;
    let plan = LaunchPlan::prepare(dir.path(), &settings, &profile, &game).unwrap();
    assert_eq!(
        fs::read_to_string(legacy_folder.join("GCPadNew.ini.before-multiconsole")).unwrap(),
        "legacy controls"
    );
    assert_eq!(
        fs::read_to_string(input_folder.join("WiimoteNew.ini.before-multiconsole")).unwrap(),
        "my original controls"
    );
    fs::write(input_folder.join("WiimoteNew.ini"), "Dolphin rewrote this").unwrap();
    LaunchPlan::prepare(dir.path(), &settings, &profile, &game).unwrap();
    assert_eq!(
        fs::read_to_string(input_folder.join("WiimoteNew.ini.before-multiconsole")).unwrap(),
        "my original controls"
    );
    let session = fs::read_to_string(Path::new(&plan.args[4])).unwrap();
    let devices: Vec<_> = plan
        .args
        .windows(2)
        .filter(|pair| pair[0] == "--device")
        .map(|pair| pair[1].to_string_lossy().into_owned())
        .collect();
    assert_eq!(devices, ["1:1536", "2:769", "3:0", "4:0"]);
    assert!(!session.contains("input_libretro_device"));
    assert!(session.contains("global_core_options = \"true\""));
    assert!(session.contains("config_save_on_exit = \"false\""));
    assert!(session.contains("input_player1_a = \"x\""));
    assert!(session.contains("input_enable_hotkey = \"f12\""));
    assert!(session.contains("input_analog_deadzone = \"0.15\""));
    let options = fs::read_to_string(dir.path().join("wii-controller-core-options.cfg")).unwrap();
    assert!(options.contains("dolphin_efb_scale = \"3\""));
    assert!(options.contains("dolphin_wiimote_default_device = \"frontend\""));
    assert!(options.contains("dolphin_wiimote_continuous_scanning = \"enabled\""));
    assert_eq!(options.matches("dolphin_ir_mode =").count(), 1);
    for key in [
        "dolphin_ir_passthrough",
        "dolphin_bluetooth_passthrough",
        "dolphin_save_load_settings",
        "dolphin_alt_gc_ports_on_wii",
    ] {
        assert!(options.contains(&format!("{key} = \"disabled\"")));
        assert_eq!(options.matches(&format!("{key} =")).count(), 1);
    }
    assert_eq!(
        fs::read_to_string(dir.path().join("core-options.cfg")).unwrap(),
        base
    );
    settings.wii_controls.enabled = false;
    let plan = LaunchPlan::prepare(dir.path(), &settings, &profile, &game).unwrap();
    assert!(!plan.args.iter().any(|arg| arg == "--device"));
    assert!(!fs::read_to_string(Path::new(&plan.args[4]))
        .unwrap()
        .contains("input_libretro_device"));
    settings.wii_controls.enabled = true;
    profile.system = "gamecube".into();
    let mut gc = game;
    gc.system = "gamecube".into();
    gc.id = frontend_core::path_id(&gc.system, &gc.path);
    let plan = LaunchPlan::prepare(dir.path(), &settings, &profile, &gc).unwrap();
    assert!(!plan.args.iter().any(|arg| arg == "--device"));
    assert!(!fs::read_to_string(Path::new(&plan.args[4]))
        .unwrap()
        .contains("input_libretro_device"));
}

#[test]
fn controller_settings_persist_and_reject_invalid_bindings() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path()).unwrap();
    assert!(!store.settings.wii_controls.enabled);
    store.settings.wii_controls.enabled = true;
    store.settings.wii_controls.sensor_bar_top = true;
    store.save_settings().unwrap();
    drop(store);
    let store = Store::open(dir.path()).unwrap();
    assert!(store.settings.wii_controls.enabled);
    assert!(store.settings.wii_controls.sensor_bar_top);
    let mut controls = store.settings.wii_controls.clone();
    controls.keys[0] = "x\"\ninjected = true".into();
    assert!(controls.retroarch_config().is_err());
    controls = Default::default();
    controls.pointer_mode = 99;
    assert!(controls.merge_core_options("").is_err());
    let mut legacy = serde_json::to_value(&store.settings).unwrap();
    legacy.as_object_mut().unwrap().remove("wii_controls");
    let loaded: Settings = serde_json::from_value(legacy).unwrap();
    assert!(!loaded.wii_controls.enabled);
}

#[test]
fn managed_wii_migrates_active_core_options_without_overwriting_dedicated_values() {
    let dir = tempfile::tempdir().unwrap();
    let (mut settings, mut profile) = fixture(dir.path());
    profile.system = "wii".into();
    profile.extensions = vec!["iso".into()];
    let core = dir.path().join("dolphin_libretro.dll");
    fs::write(&core, b"fixture").unwrap();
    profile.backend = Backend::Libretro { core_path: core };
    let path = dir.path().join("game.iso");
    fs::write(&path, b"rom").unwrap();
    let game = import_paths(&[path], &profile).unwrap().games.remove(0);
    let per_core = dir.path().join("config/dolphin-emu/dolphin-emu.opt");
    fs::create_dir_all(per_core.parent().unwrap()).unwrap();
    let original = "dolphin_efb_scale = \"3\"\ndolphin_dsp_hle = \"enabled\"\ndolphin_swing_modifier = \"Disabled\"\n";
    fs::write(&per_core, original).unwrap();
    fs::write(
        dir.path().join("retroarch.cfg"),
        "global_core_options = \"false\"\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("wii-controller-core-options.cfg"),
        "dolphin_efb_scale = \"2\"\n",
    )
    .unwrap();
    settings.wii_controls = frontend_core::WiiControls::keyboard_preset();
    let plan = LaunchPlan::prepare(dir.path(), &settings, &profile, &game).unwrap();
    let merged = fs::read_to_string(dir.path().join("wii-controller-core-options.cfg")).unwrap();
    assert!(merged.contains("dolphin_efb_scale = \"2\""));
    assert!(merged.contains("dolphin_dsp_hle = \"enabled\""));
    assert!(merged.contains("dolphin_swing_modifier = \"None\""));
    assert_eq!(merged.matches("dolphin_efb_scale =").count(), 1);
    assert_eq!(fs::read_to_string(per_core).unwrap(), original);
    let config = fs::read_to_string(Path::new(&plan.args[4])).unwrap();
    assert!(config.contains("global_core_options = \"true\""));
    assert!(config.contains("game_specific_options = \"false\""));
}

#[test]
fn keyboard_controls_are_scoped_persistent_and_validate_analog_keys() {
    let dir = tempfile::tempdir().unwrap();
    let (mut settings, profile) = fixture(dir.path());
    let path = dir.path().join("game.z64");
    fs::write(&path, b"rom").unwrap();
    let game = import_paths(&[path], &profile).unwrap().games.remove(0);
    let base = "input_player1_l_x_minus = \"a\"\nconfig_save_on_exit = \"true\"\n";
    fs::write(dir.path().join("retroarch.cfg"), base).unwrap();
    settings.keyboard_controls.enabled = true;
    settings.keyboard_controls.stick_keys[0] = "h".into();
    save_json(&dir.path().join("settings.json"), &settings).unwrap();
    let settings: Settings = load_json(&dir.path().join("settings.json")).unwrap();
    let plan = LaunchPlan::prepare(dir.path(), &settings, &profile, &game).unwrap();
    let config = fs::read_to_string(Path::new(&plan.args[4])).unwrap();
    assert!(config.contains("input_player1_l_x_minus = \"h\""));
    assert!(config.contains("input_player1_r_y_plus = \"5\""));
    assert!(config.contains("config_save_on_exit = \"false\""));
    assert!(config.contains("auto_remaps_enable = \"false\""));
    assert!(!config.contains("input_player1_l_x_minus_axis"));
    assert_eq!(
        fs::read_to_string(dir.path().join("retroarch.cfg")).unwrap(),
        base
    );
    let mut disabled = settings.clone();
    disabled.keyboard_controls.enabled = false;
    let plan = LaunchPlan::prepare(dir.path(), &disabled, &profile, &game).unwrap();
    assert!(!fs::read_to_string(Path::new(&plan.args[4]))
        .unwrap()
        .contains("input_player1_"));
    let mut invalid = settings.keyboard_controls.clone();
    invalid.stick_keys[0] = "f12".into();
    assert!(invalid.validate().is_err());
    invalid.stick_keys[0] = "x\"\ninjected = true".into();
    assert!(invalid.validate().is_err());
    let mut legacy = serde_json::to_value(&settings).unwrap();
    legacy.as_object_mut().unwrap().remove("keyboard_controls");
    legacy["wii_controls"]
        .as_object_mut()
        .unwrap()
        .remove("stick_keys");
    let loaded: Settings = serde_json::from_value(legacy).unwrap();
    assert!(!loaded.keyboard_controls.enabled);
    assert_eq!(loaded.wii_controls.stick_keys[0], "j");
}

#[test]
fn wii_keyboard_motion_enables_swing_without_pointer_or_orientation_conflicts() {
    let controls = frontend_core::WiiControls::keyboard_preset();
    controls.validate().unwrap();
    assert_eq!(controls.ports[0], frontend_core::WiiDevice::Upright);
    let enabled = controls.merge_core_options("dolphin_swing_modifier = \"Disabled\"\ndolphin_ir_modifier = \"None\"\ndolphin_efb_scale = \"2\"\n").unwrap();
    assert!(enabled.contains("dolphin_ir_mode = \"0\""));
    assert!(enabled.contains("dolphin_ir_modifier = \"L3\""));
    assert!(enabled.contains("dolphin_swing_modifier = \"None\""));
    assert!(enabled.contains("dolphin_hotkey_sideways_toggle = \"Disabled\""));
    assert!(enabled.contains("dolphin_hotkey_upright_toggle = \"Disabled\""));
    assert_eq!(enabled.matches("dolphin_swing_modifier =").count(), 1);
    assert!(enabled.contains("dolphin_efb_scale = \"2\""));
    let mut disabled = controls.clone();
    disabled.keyboard_motion = false;
    let restored = disabled.merge_core_options(&enabled).unwrap();
    assert!(restored.contains("dolphin_ir_modifier = \"None\""));
    assert!(restored.contains("dolphin_swing_modifier = \"Disabled\""));
    let mut invalid = controls.clone();
    invalid.pointer_mode = 2;
    assert!(invalid.validate().is_err());
    invalid = controls.clone();
    invalid.keyboard_enabled = false;
    assert!(invalid.validate().is_err());
    invalid = controls.clone();
    invalid.ports[0] = frontend_core::WiiDevice::RealRemote;
    assert!(invalid.validate().is_err());
    let mut legacy = serde_json::to_value(controls).unwrap();
    legacy.as_object_mut().unwrap().remove("keyboard_motion");
    let loaded: frontend_core::WiiControls = serde_json::from_value(legacy).unwrap();
    assert!(!loaded.keyboard_motion);
}

#[test]
fn wii_keyboard_override_wins_only_when_enabled_and_standalone_is_untouched() {
    let dir = tempfile::tempdir().unwrap();
    let (mut settings, mut profile) = fixture(dir.path());
    profile.system = "wii".into();
    profile.extensions = vec!["iso".into()];
    let core = dir.path().join("dolphin_libretro.dll");
    fs::write(&core, b"fixture").unwrap();
    profile.backend = Backend::Libretro { core_path: core };
    let path = dir.path().join("game.iso");
    fs::write(&path, b"rom").unwrap();
    let game = import_paths(&[path], &profile).unwrap().games.remove(0);
    settings.keyboard_controls.enabled = true;
    settings.wii_controls.enabled = true;
    settings.wii_controls.keyboard_enabled = true;
    settings.wii_controls.stick_keys[0] = "h".into();
    for (managed, keyboard, expected) in [(true, true, "h"), (true, false, "j"), (false, true, "j")]
    {
        settings.wii_controls.enabled = managed;
        settings.wii_controls.keyboard_enabled = keyboard;
        let plan = LaunchPlan::prepare(dir.path(), &settings, &profile, &game).unwrap();
        let config = fs::read_to_string(Path::new(&plan.args[4])).unwrap();
        assert_eq!(config.matches("input_player1_l_x_minus =").count(), 1);
        assert_eq!(
            config
                .lines()
                .find(|line| line.starts_with("input_player1_l_x_minus ="))
                .unwrap(),
            format!("input_player1_l_x_minus = \"{expected}\"")
        );
    }
    let standalone_home = dir.path().join("standalone");
    profile.backend = Backend::Standalone {
        executable: settings.retroarch.clone(),
        args: vec!["{rom}".into()],
    };
    let plan = LaunchPlan::prepare(&standalone_home, &settings, &profile, &game).unwrap();
    assert_eq!(plan.args.len(), 1);
    assert!(!standalone_home.join("retroarch.cfg").exists());
    assert_eq!(
        fs::read_dir(standalone_home.join("sessions"))
            .unwrap()
            .count(),
        0
    );
}

#[test]
fn corrupt_or_future_config_is_preserved_and_never_silently_replaced() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("settings.json"), "broken JSON").unwrap();
    assert!(Store::open(dir.path()).is_err());
    assert_eq!(
        fs::read_to_string(dir.path().join("settings.json")).unwrap(),
        "broken JSON"
    );
    let mut settings = Settings::new(dir.path());
    settings.version = 999;
    save_json(&dir.path().join("settings.json"), &settings).unwrap();
    assert!(Store::open(dir.path()).is_err());
    assert_eq!(
        load_json::<Settings>(&dir.path().join("settings.json"))
            .unwrap()
            .version,
        999
    );
}

#[test]
fn mismatched_console_and_path_traversal_identifier_are_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let (settings, profile) = fixture(dir.path());
    let path = dir.path().join("game.z64");
    fs::write(&path, b"fixture").unwrap();
    let mut game = import_paths(&[path], &profile).unwrap().games.remove(0);
    game.id = "../../outside".into();
    assert!(LaunchPlan::prepare(dir.path(), &settings, &profile, &game).is_err());
    game.system = "ps1".into();
    assert!(LaunchPlan::prepare(dir.path(), &settings, &profile, &game)
        .unwrap_err()
        .contains("different consoles"));
}

#[test]
fn a_second_libretro_console_needs_only_a_profile() {
    let dir = tempfile::tempdir().unwrap();
    let (settings, mut profile) = fixture(dir.path());
    profile.id = "gba-mgba".into();
    profile.system = "gba".into();
    profile.name = "mGBA".into();
    profile.extensions = vec!["gba".into()];
    let path = dir.path().join("homebrew.gba");
    fs::write(&path, b"fixture").unwrap();
    let game = import_paths(&[path], &profile).unwrap().games.remove(0);
    let plan = LaunchPlan::prepare(dir.path(), &settings, &profile, &game).unwrap();
    assert_eq!(game.system, "gba");
    assert!(plan
        .args
        .last()
        .unwrap()
        .to_string_lossy()
        .ends_with("homebrew.gba"));
}

#[cfg(unix)]
#[test]
fn scanning_skips_symlink_cycles() {
    let dir = tempfile::tempdir().unwrap();
    let (_, profile) = fixture(dir.path());
    std::os::unix::fs::symlink(dir.path(), dir.path().join("loop")).unwrap();
    assert!(
        import_paths(&[dir.path().into()], &profile)
            .unwrap()
            .ignored
            > 0
    );
}

#[test]
fn real_remote_multiplayer_setup_preserves_preferences_and_validates_count() {
    use frontend_core::{WiiControls, WiiDevice};
    let mut controls = WiiControls::keyboard_preset();
    controls.keys[0] = "c".into();
    controls.sensor_bar_top = true;
    for count in 1..=4 {
        controls.enable_real_remotes(count).unwrap();
        controls.validate().unwrap();
        assert!(controls.enabled && controls.continuous_scan);
        assert!(!controls.keyboard_enabled && !controls.keyboard_motion);
        assert_eq!(controls.keys[0], "c");
        assert!(controls.sensor_bar_top);
        for (i, port) in controls.ports.iter().enumerate() {
            assert_eq!(
                *port,
                if i < count {
                    WiiDevice::RealRemote
                } else {
                    WiiDevice::Disconnected
                }
            );
        }
        let roundtrip: WiiControls =
            serde_json::from_str(&serde_json::to_string(&controls).unwrap()).unwrap();
        assert_eq!(roundtrip, controls);
    }
    let before = controls.clone();
    assert!(controls.enable_real_remotes(0).is_err());
    assert!(controls.enable_real_remotes(5).is_err());
    assert_eq!(controls, before);
}

#[test]
fn passthrough_is_opt_in_and_rejects_mixed_emulated_controllers() {
    use frontend_core::{WiiControls, WiiDevice};
    let mut controls = WiiControls::keyboard_preset();
    let mut legacy = serde_json::to_value(&controls).unwrap();
    legacy
        .as_object_mut()
        .unwrap()
        .remove("bluetooth_passthrough");
    let legacy: WiiControls = serde_json::from_value(legacy).unwrap();
    assert!(!legacy.bluetooth_passthrough);
    controls.keys[0] = "c".into();
    controls.enable_bluetooth_passthrough();
    controls.validate().unwrap();
    assert!(controls.enabled && controls.bluetooth_passthrough);
    assert!(!controls.keyboard_enabled && !controls.keyboard_motion && !controls.continuous_scan);
    assert_eq!(controls.ports, [WiiDevice::RealRemote; 4]);
    assert_eq!(controls.keys[0], "c");
    let restored: WiiControls =
        serde_json::from_value(serde_json::to_value(&controls).unwrap()).unwrap();
    assert_eq!(restored, controls);
    for port in [WiiDevice::Upright, WiiDevice::Nunchuk, WiiDevice::GameCube] {
        let mut invalid = controls.clone();
        invalid.ports[1] = port;
        assert!(invalid.validate().is_err());
    }
    let mut invalid = controls.clone();
    invalid.keyboard_enabled = true;
    assert!(invalid.validate().is_err());
    controls.enable_real_remotes(2).unwrap();
    controls.validate().unwrap();
    assert!(!controls.bluetooth_passthrough);
    assert!(controls.continuous_scan);
    assert_eq!(controls.ports[2], WiiDevice::Disconnected);
    assert_eq!(controls.keys[0], "c");
}

#[test]
fn passthrough_launch_frees_sync_key_preserves_pairings_and_reverts_cleanly() {
    let dir = tempfile::tempdir().unwrap();
    let (mut settings, mut profile) = fixture(dir.path());
    profile.system = "wii".into();
    profile.extensions = vec!["iso".into()];
    let core = dir.path().join("dolphin_libretro.dll");
    fs::write(&core, b"fixture").unwrap();
    profile.backend = Backend::Libretro { core_path: core };
    let path = dir.path().join("Wii game.iso");
    fs::write(&path, b"fixture").unwrap();
    let game = import_paths(&[path], &profile).unwrap().games.remove(0);
    let base = "input_enable_hotkey = \"f12\"\ninput_grab_mouse_toggle = \"f11\"\n";
    fs::write(dir.path().join("retroarch.cfg"), base).unwrap();
    let options = "dolphin_bluetooth_passthrough = \"disabled\"\ndolphin_dsp_hle = \"enabled\"\n";
    fs::write(dir.path().join("core-options.cfg"), options).unwrap();
    let user_config = dir.path().join("saves").join(&game.id).join("User/Config");
    fs::create_dir_all(&user_config).unwrap();
    let pairings = "[BluetoothPassthrough]\nLinkKeys = fixture-pairing-key\n";
    fs::write(user_config.join("Dolphin.ini"), pairings).unwrap();
    settings.keyboard_controls.enabled = true;
    settings.wii_controls.enable_bluetooth_passthrough();
    let plan = LaunchPlan::prepare(dir.path(), &settings, &profile, &game).unwrap();
    let session = fs::read_to_string(Path::new(&plan.args[4])).unwrap();
    assert_eq!(session.matches("input_enable_hotkey =").count(), 1);
    assert!(session.contains("input_enable_hotkey = \"f11\""));
    assert!(session.contains("input_enable_hotkey_btn = \"nul\""));
    assert!(session.contains("input_enable_hotkey_axis = \"nul\""));
    assert!(session.contains("input_grab_mouse_toggle = \"nul\""));
    assert!(!session.contains("input_enable_hotkey = \"f12\""));
    let options_path = dir.path().join("sessions").join(format!("{}.opt", game.id));
    let generated = fs::read_to_string(&options_path).unwrap();
    assert!(generated.contains("dolphin_bluetooth_passthrough = \"enabled\""));
    assert_eq!(
        generated.matches("dolphin_bluetooth_passthrough =").count(),
        1
    );
    assert!(generated.contains("dolphin_wiimote_continuous_scanning = \"disabled\""));
    assert!(generated.contains("dolphin_dsp_hle = \"enabled\""));
    assert!(generated.contains("dolphin_efb_scale ="));
    assert_eq!(
        fs::read_to_string(user_config.join("Dolphin.ini")).unwrap(),
        pairings
    );
    assert_eq!(
        fs::read_to_string(dir.path().join("retroarch.cfg")).unwrap(),
        base
    );
    assert_eq!(
        fs::read_to_string(dir.path().join("core-options.cfg")).unwrap(),
        options
    );

    // Passthrough's sync/menu keys must work without the general keyboard preset.
    settings.keyboard_controls.enabled = false;
    let plan = LaunchPlan::prepare(dir.path(), &settings, &profile, &game).unwrap();
    let session = fs::read_to_string(Path::new(&plan.args[4])).unwrap();
    assert!(session.contains("input_enable_hotkey = \"f11\""));
    assert!(!session.contains("input_enable_hotkey = \"f12\""));
    settings.keyboard_controls.enabled = true;

    settings.wii_controls.enable_real_remotes(1).unwrap();
    let plan = LaunchPlan::prepare(dir.path(), &settings, &profile, &game).unwrap();
    let session = fs::read_to_string(Path::new(&plan.args[4])).unwrap();
    assert!(session.contains("input_enable_hotkey = \"f12\""));
    assert!(!session.contains("input_enable_hotkey = \"f11\""));
    let generated = fs::read_to_string(&options_path).unwrap();
    assert!(generated.contains("dolphin_bluetooth_passthrough = \"disabled\""));
    assert!(generated.contains("dolphin_wiimote_continuous_scanning = \"enabled\""));
    assert_eq!(
        fs::read_to_string(user_config.join("Dolphin.ini")).unwrap(),
        pairings
    );

    settings.wii_controls.enable_bluetooth_passthrough();
    for system in ["gamecube", "n64"] {
        profile.system = system.into();
        let filename = if system == "n64" {
            "mupen64plus_next_libretro.dll"
        } else {
            "dolphin_libretro.dll"
        };
        let core_path = dir.path().join(filename);
        fs::write(&core_path, b"fixture").unwrap();
        profile.backend = Backend::Libretro { core_path };
        let mut other_game = game.clone();
        other_game.system = system.into();
        other_game.id = frontend_core::path_id(system, &other_game.path);
        let plan = LaunchPlan::prepare(dir.path(), &settings, &profile, &other_game).unwrap();
        let session = fs::read_to_string(Path::new(&plan.args[4])).unwrap();
        assert!(!session.contains("input_enable_hotkey = \"f11\""));
        let generated = fs::read_to_string(
            dir.path()
                .join("sessions")
                .join(format!("{}.opt", other_game.id)),
        )
        .unwrap();
        assert!(!generated.contains("dolphin_bluetooth_passthrough = \"enabled\""));
    }
}

#[test]
fn resolution_presets_persist_and_auto_is_bounded_with_unknown_display_fallback() {
    use frontend_core::{GraphicsSettings, ResolutionPreset as R};
    for (display, expected) in [
        (None, 720),
        (Some(0), 720),
        (Some(768), 720),
        (Some(1080), 1080),
        (Some(1440), 1440),
        (Some(4320), 1440),
    ] {
        assert_eq!(R::Auto.target_height(display), Some(expected));
    }
    assert_eq!(R::EmulatorDefault.target_height(Some(2160)), None);
    assert_eq!(R::Performance.target_height(Some(2160)), Some(720));
    assert_eq!(R::Balanced.target_height(None), Some(1080));
    assert_eq!(R::Quality.target_height(Some(720)), Some(1440));
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path()).unwrap();
    store.settings.graphics.n64 = R::Clean;
    store.settings.graphics.gamecube = R::Ultra;
    store.settings.graphics.wii = R::EmulatorDefault;
    store.settings.graphics.fsr_gamecube = true;
    store.save_settings().unwrap();
    let expected = store.settings.graphics.clone();
    drop(store);
    let store = Store::open(dir.path()).unwrap();
    assert_eq!(store.settings.graphics, expected);
    let mut legacy = serde_json::to_value(&store.settings).unwrap();
    legacy.as_object_mut().unwrap().remove("graphics");
    assert_eq!(
        serde_json::from_value::<Settings>(legacy).unwrap().graphics,
        GraphicsSettings::default()
    );
}

#[test]
fn graphics_sessions_preserve_inputs_sources_and_revert_to_emulator_settings() {
    use frontend_core::ResolutionPreset as R;
    let dir = tempfile::tempdir().unwrap();
    let (mut settings, mut profile) = fixture(dir.path());
    for (system, filename, ext) in [
        ("n64", "mupen64plus_next_libretro.dll", "z64"),
        ("gamecube", "dolphin_libretro.dll", "iso"),
        ("wii", "dolphin_libretro.dll", "iso"),
    ] {
        profile.system = system.into();
        profile.extensions = vec![ext.into()];
        let core = dir.path().join(filename);
        fs::write(&core, b"core").unwrap();
        profile.backend = Backend::Libretro { core_path: core };
        let path = dir.path().join(format!("{system}.{ext}"));
        fs::write(&path, b"rom").unwrap();
        let game = import_paths(&[path], &profile).unwrap().games.remove(0);
        let source = "dolphin_efb_scale = \"1\"\ndolphin_dsp_hle = \"enabled\"\nmupen64plus-43screensize = \"640x480\"\nmupen64plus-43screensize = \"320x240\"\nmupen64plus-aspect = \"4:3\"\nmupen64plus-EnableNativeResFactor = \"4\"\n";
        fs::write(dir.path().join("core-options.cfg"), source).unwrap();
        settings.wii_controls = frontend_core::WiiControls::keyboard_preset();
        settings.graphics = Default::default();
        let plan =
            LaunchPlan::prepare_with_display(dir.path(), &settings, &profile, &game, Some(1080))
                .unwrap();
        let config = fs::read_to_string(Path::new(&plan.args[4])).unwrap();
        assert_eq!(config.matches("core_options_path =").count(), 1);
        assert_eq!(config.matches("global_core_options =").count(), 1);
        assert!(config.contains("game_specific_options = \"false\""));
        assert!(config.contains("video_window_custom_size_enable = \"true\""));
        assert!(config.contains("video_window_save_positions = \"true\""));
        assert!(config.contains("video_windowed_position_width = \"1280\""));
        assert!(config.contains("video_windowed_position_height = \"720\""));
        let session_options = dir.path().join("sessions").join(format!("{}.opt", game.id));
        let options = fs::read_to_string(&session_options).unwrap();
        assert!(options.contains("dolphin_dsp_hle = \"enabled\""));
        assert!(options.contains("mupen64plus-aspect = \"4:3\""));
        if system == "n64" {
            assert!(options.contains("mupen64plus-43screensize = \"1440x1080\""));
            assert!(options.contains("mupen64plus-EnableNativeResFactor = \"0\""));
            assert_eq!(options.matches("mupen64plus-43screensize =").count(), 1);
        } else {
            assert!(options.contains("dolphin_efb_scale = \"3\""));
        }
        if system == "wii" {
            assert!(options.contains("dolphin_ir_modifier = \"L3\""));
            assert!(config.contains("input_player1_a = \"x\""));
            assert!(
                fs::read_to_string(dir.path().join("wii-controller-core-options.cfg"))
                    .unwrap()
                    .contains("dolphin_efb_scale = \"1\"")
            );
        }
        assert_eq!(
            fs::read_to_string(dir.path().join("core-options.cfg")).unwrap(),
            source
        );
        let small =
            LaunchPlan::prepare_with_display(dir.path(), &settings, &profile, &game, Some(768))
                .unwrap();
        let small_config = fs::read_to_string(Path::new(&small.args[4])).unwrap();
        assert!(small_config.contains("video_windowed_position_width = \"1024\""));
        assert!(small_config.contains("video_windowed_position_height = \"576\""));
        settings.fullscreen = true;
        let full =
            LaunchPlan::prepare_with_display(dir.path(), &settings, &profile, &game, Some(1080))
                .unwrap();
        assert!(!fs::read_to_string(Path::new(&full.args[4]))
            .unwrap()
            .contains("video_window_custom_size_enable"));
        settings.fullscreen = false;
        settings.graphics = frontend_core::GraphicsSettings {
            n64: R::EmulatorDefault,
            gamecube: R::EmulatorDefault,
            wii: R::EmulatorDefault,
            ..Default::default()
        };
        let restored = LaunchPlan::prepare(dir.path(), &settings, &profile, &game).unwrap();
        let config = fs::read_to_string(Path::new(&restored.args[4])).unwrap();
        assert!(!config.contains(&format!("{}.opt", game.id)));
        assert!(restored.graphics_note.is_none());
    }
}

#[test]
fn graphics_uses_winning_game_or_folder_options_even_with_global_options_enabled() {
    let dir = tempfile::tempdir().unwrap();
    let (settings, mut profile) = fixture(dir.path());
    let core = dir.path().join("mupen64plus_next_libretro.dll");
    fs::write(&core, b"core").unwrap();
    profile.backend = Backend::Libretro { core_path: core };
    let folder = dir.path().join("games.v1");
    fs::create_dir(&folder).unwrap();
    let path = folder.join("test.z64");
    fs::write(&path, b"rom").unwrap();
    let game = import_paths(&[path], &profile).unwrap().games.remove(0);
    let custom_dir = dir.path().join("custom-config");
    let core_dir = custom_dir.join("Mupen64Plus-Next");
    fs::create_dir_all(&core_dir).unwrap();
    fs::write(
        dir.path().join("retroarch.cfg"),
        format!(
            "global_core_options = \"true\"\nrgui_config_directory = \"{}\"\n",
            custom_dir.display().to_string().replace('\\', "/")
        ),
    )
    .unwrap();
    fs::write(
        dir.path().join("core-options.cfg"),
        "stale_compatibility = \"bad\"\n",
    )
    .unwrap();
    fs::write(
        core_dir.join("games.v1.opt"),
        "folder_compatibility = \"keep\"\n",
    )
    .unwrap();
    LaunchPlan::prepare(dir.path(), &settings, &profile, &game).unwrap();
    let output = dir.path().join("sessions").join(format!("{}.opt", game.id));
    let folder_options = fs::read_to_string(&output).unwrap();
    assert!(folder_options.contains("folder_compatibility"));
    assert!(!folder_options.contains("stale_compatibility"));
    fs::write(core_dir.join("test.opt"), "game_compatibility = \"keep\"\n").unwrap();
    LaunchPlan::prepare(dir.path(), &settings, &profile, &game).unwrap();
    let game_options = fs::read_to_string(output).unwrap();
    assert!(game_options.contains("game_compatibility"));
    assert!(!game_options.contains("folder_compatibility"));
    assert!(!game_options.contains("stale_compatibility"));
}

#[test]
fn unsupported_renderers_and_custom_cores_do_not_get_graphics_overrides() {
    let dir = tempfile::tempdir().unwrap();
    let (settings, mut profile) = fixture(dir.path());
    let path = dir.path().join("test.z64");
    fs::write(&path, b"rom").unwrap();
    let game = import_paths(&[path], &profile).unwrap().games.remove(0);
    let plan = LaunchPlan::prepare(dir.path(), &settings, &profile, &game).unwrap();
    assert!(plan.graphics_note.unwrap().contains("unsupported"));
    let core = dir.path().join("mupen64plus_next_libretro.dll");
    fs::write(&core, b"core").unwrap();
    profile.backend = Backend::Libretro { core_path: core };
    fs::write(
        dir.path().join("core-options.cfg"),
        "mupen64plus-rdp-plugin = \"parallel\"\n",
    )
    .unwrap();
    let plan = LaunchPlan::prepare(dir.path(), &settings, &profile, &game).unwrap();
    assert!(plan
        .graphics_note
        .unwrap()
        .contains("renderer or aspect setup is unsupported"));
    assert!(!fs::read_to_string(Path::new(&plan.args[4]))
        .unwrap()
        .contains("core_options_path"));
    assert!(!dir
        .path()
        .join("sessions")
        .join(format!("{}.opt", game.id))
        .exists());
    fs::write(dir.path().join("core-options.cfg"), "mupen64plus-rdp-plugin = \"gliden64\"\nmupen64plus-aspect = \"16:9 adjusted\"\nmupen64plus-169screensize = \"2560x1080\"\n").unwrap();
    let plan = LaunchPlan::prepare(dir.path(), &settings, &profile, &game).unwrap();
    assert!(plan
        .graphics_note
        .unwrap()
        .contains("aspect setup is unsupported"));
    assert!(!fs::read_to_string(Path::new(&plan.args[4]))
        .unwrap()
        .contains("core_options_path"));
}

#[test]
fn graphics_preserves_options_from_retroarch_portable_paths() {
    let dir = tempfile::tempdir().unwrap();
    let (settings, mut profile) = fixture(dir.path());
    let core = dir.path().join("mupen64plus_next_libretro.dll");
    fs::write(&core, b"core").unwrap();
    profile.backend = Backend::Libretro { core_path: core };
    let path = dir.path().join("game.z64");
    fs::write(&path, b"rom").unwrap();
    let game = import_paths(&[path], &profile).unwrap().games.remove(0);
    let core_dir = dir.path().join("config/Mupen64Plus-Next");
    fs::create_dir_all(&core_dir).unwrap();
    let source = "mupen64plus-EnableCopyColorToRDRAM = \"Sync\"\n";
    fs::write(core_dir.join("Mupen64Plus-Next.opt"), source).unwrap();
    let base = "global_core_options = \"false\"\nrgui_config_directory = \":\\config\"\n";
    fs::write(dir.path().join("retroarch.cfg"), base).unwrap();
    LaunchPlan::prepare(dir.path(), &settings, &profile, &game).unwrap();
    let output =
        fs::read_to_string(dir.path().join("sessions").join(format!("{}.opt", game.id))).unwrap();
    assert!(output.contains(source));
    assert_eq!(
        fs::read_to_string(core_dir.join("Mupen64Plus-Next.opt")).unwrap(),
        source
    );
}

#[test]
fn fsr_is_opt_in_preserves_sources_and_uses_lower_resolution_for_each_console() {
    for system in ["n64", "gamecube", "wii"] {
        let dir = tempfile::tempdir().unwrap();
        let (mut settings, mut profile) = fixture(dir.path());
        profile.system = system.into();
        profile.extensions = vec!["rom".into()];
        let core = dir.path().join(if system == "n64" {
            "mupen64plus_next_libretro.dll"
        } else {
            "dolphin_libretro.dll"
        });
        fs::write(&core, b"fixture").unwrap();
        profile.backend = Backend::Libretro { core_path: core };
        let rom = dir.path().join("test.rom");
        fs::write(&rom, b"fixture").unwrap();
        let game = import_paths(&[rom], &profile).unwrap().games.remove(0);
        let assets = dir
            .path()
            .join("shaders/shaders_slang/edge-smoothing/fsr/shaders");
        fs::create_dir_all(&assets).unwrap();
        for name in [
            "fsr-pass0.slang",
            "fsr-pass1.slang",
            "ffx_a.h",
            "ffx_fsr1.h",
        ] {
            fs::write(assets.join(name), "source").unwrap();
        }
        let base = "video_driver = \"glcore\"\nvideo_shader_enable = \"true\"\nvideo_shader = \"custom.slangp\"\n";
        fs::write(dir.path().join("retroarch.cfg"), base).unwrap();
        let off =
            LaunchPlan::prepare_with_display(dir.path(), &settings, &profile, &game, Some(1440))
                .unwrap();
        assert!(!off.args.iter().any(|a| a == "--set-shader"));
        assert!(!fs::read_to_string(Path::new(&off.args[4]))
            .unwrap()
            .contains("video_shader"));
        settings.graphics.fsr_n64 = true;
        settings.graphics.fsr_gamecube = true;
        settings.graphics.fsr_wii = true;
        // Re-loading old graphics JSON must keep FSR off.
        let old: frontend_core::GraphicsSettings =
            serde_json::from_str("{\"n64\":\"auto\"}").unwrap();
        assert!(!old.fsr_enabled(system));
        let on =
            LaunchPlan::prepare_with_display(dir.path(), &settings, &profile, &game, Some(1440))
                .unwrap();
        assert!(on.args.iter().any(|a| a == "--set-shader"));
        assert!(on.graphics_note.unwrap().contains("FSR 1 requested"));
        let config = fs::read_to_string(Path::new(&on.args[4])).unwrap();
        assert!(config.contains("video_shader_delay = \"0\""));
        assert!(config.contains("auto_shaders_enable = \"false\""));
        let options_path = dir.path().join("sessions").join(format!("{}.opt", game.id));
        let options = fs::read_to_string(&options_path).unwrap();
        assert!(options.contains(if system == "n64" {
            "640x480"
        } else {
            "dolphin_efb_scale = \"1\""
        }));
        let preset = fs::read_to_string(dir.path().join("sessions/fsr1.slangp")).unwrap();
        assert!(preset.contains("FSR_FILMGRAIN = 0.0"));
        assert!(preset.contains("scale_type0 = viewport"));
        settings.fullscreen = true;
        LaunchPlan::prepare_with_display(dir.path(), &settings, &profile, &game, Some(1440))
            .unwrap();
        let options = fs::read_to_string(&options_path).unwrap();
        assert!(options.contains(if system == "n64" {
            "960x720"
        } else {
            "dolphin_efb_scale = \"2\""
        }));
        assert_eq!(
            fs::read_to_string(dir.path().join("retroarch.cfg")).unwrap(),
            base
        );
        settings.fullscreen = false;
        let small =
            LaunchPlan::prepare_with_display(dir.path(), &settings, &profile, &game, Some(768))
                .unwrap();
        assert!(!small.args.iter().any(|a| a == "--set-shader"));
        assert!(small.graphics_note.unwrap().contains("below 720p"));
        settings.graphics.n64 = frontend_core::ResolutionPreset::EmulatorDefault;
        settings.graphics.gamecube = frontend_core::ResolutionPreset::EmulatorDefault;
        settings.graphics.wii = frontend_core::ResolutionPreset::EmulatorDefault;
        let unmanaged = LaunchPlan::prepare(dir.path(), &settings, &profile, &game).unwrap();
        assert!(!unmanaged.args.iter().any(|a| a == "--set-shader"));
        assert!(unmanaged
            .graphics_note
            .unwrap()
            .contains("Use emulator settings"));
        settings.graphics.n64 = frontend_core::ResolutionPreset::Auto;
        settings.graphics.gamecube = frontend_core::ResolutionPreset::Auto;
        settings.graphics.wii = frontend_core::ResolutionPreset::Auto;
        settings.fullscreen = true;
        // Missing includes must not lower resolution or silently claim success.
        fs::remove_file(assets.join("ffx_fsr1.h")).unwrap();
        let missing =
            LaunchPlan::prepare_with_display(dir.path(), &settings, &profile, &game, Some(1440))
                .unwrap();
        assert!(!missing.args.iter().any(|a| a == "--set-shader"));
        assert!(missing.graphics_note.unwrap().contains("asset missing"));
        let options = fs::read_to_string(&options_path).unwrap();
        assert!(options.contains(if system == "n64" {
            "1920x1440"
        } else {
            "dolphin_efb_scale = \"4\""
        }));
        fs::write(
            dir.path().join("retroarch.cfg"),
            "video_driver = \"d3d11\"\n",
        )
        .unwrap();
        let incompatible = LaunchPlan::prepare(dir.path(), &settings, &profile, &game).unwrap();
        assert!(!incompatible.args.iter().any(|a| a == "--set-shader"));
        assert!(incompatible
            .graphics_note
            .unwrap()
            .contains("glcore video driver"));
    }
}

#[test]
fn clean_and_ultra_use_native_quality_and_restore_source_enhancements_when_disabled() {
    use frontend_core::ResolutionPreset as R;
    for system in ["n64", "gamecube", "wii"] {
        let dir = tempfile::tempdir().unwrap();
        let (mut settings, mut profile) = fixture(dir.path());
        profile.system = system.into();
        profile.extensions = vec!["rom".into()];
        let core = dir.path().join(if system == "n64" {
            "mupen64plus_next_libretro.dll"
        } else {
            "dolphin_libretro.dll"
        });
        fs::write(&core, b"fixture").unwrap();
        profile.backend = Backend::Libretro { core_path: core };
        let rom = dir.path().join("test.rom");
        fs::write(&rom, b"fixture").unwrap();
        let game = import_paths(&[rom], &profile).unwrap().games.remove(0);
        let source = concat!(
            "mupen64plus-MultiSampling = \"8\"\nmupen64plus-FXAA = \"1\"\n",
            "dolphin_anti_aliasing = \"6\"\ndolphin_max_anisotropy = \"1\"\n",
            "dolphin_efb_to_texture = \"disabled\"\nmupen64plus-EnableCopyColorToRDRAM = \"Sync\"\n",
            "dolphin_load_custom_textures = \"enabled\"\n"
        );
        fs::write(dir.path().join("core-options.cfg"), source).unwrap();
        let base = "video_driver = \"glcore\"\nvideo_shader_enable = \"true\"\nvideo_shader = \"user.slangp\"\n";
        fs::write(dir.path().join("retroarch.cfg"), base).unwrap();
        settings.wii_controls = frontend_core::WiiControls::keyboard_preset();
        // A stale true flag from persisted JSON must never lower native quality.
        settings.graphics.fsr_n64 = true;
        settings.graphics.fsr_gamecube = true;
        settings.graphics.fsr_wii = true;
        for (preset, height, n64_size, scale, n64_aa, dolphin_aa) in [
            (R::Clean, 1440, "1920x1440", "4", "2", "1"),
            (R::Ultra, 2160, "2880x2160", "6", "4", "2"),
        ] {
            settings.graphics.n64 = preset;
            settings.graphics.gamecube = preset;
            settings.graphics.wii = preset;
            assert_eq!(preset.target_height(Some(720)), Some(height));
            assert!(!preset.allows_fsr());
            let plan = LaunchPlan::prepare_with_display(
                dir.path(),
                &settings,
                &profile,
                &game,
                Some(1440),
            )
            .unwrap();
            assert!(!plan.args.iter().any(|arg| arg == "--set-shader"));
            assert!(plan
                .graphics_note
                .as_ref()
                .unwrap()
                .contains("post-processing shaders off"));
            let config = fs::read_to_string(Path::new(&plan.args[4])).unwrap();
            assert!(config.contains("video_shader_enable = \"false\""));
            assert!(config.contains("auto_shaders_enable = \"false\""));
            assert!(config.contains("config_save_on_exit = \"false\""));
            let text =
                fs::read_to_string(dir.path().join("sessions").join(format!("{}.opt", game.id)))
                    .unwrap();
            if system == "n64" {
                assert!(text.contains(&format!("mupen64plus-43screensize = \"{n64_size}\"")));
                assert!(text.contains(&format!("mupen64plus-MultiSampling = \"{n64_aa}\"")));
                assert!(text.contains("mupen64plus-FXAA = \"0\""));
                assert_eq!(text.matches("mupen64plus-MultiSampling =").count(), 1);
                if preset == R::Ultra {
                    assert!(text.contains("3840x2160"));
                }
            } else {
                assert!(text.contains(&format!("dolphin_efb_scale = \"{scale}\"")));
                assert!(text.contains(&format!("dolphin_anti_aliasing = \"{dolphin_aa}\"")));
                assert!(text.contains("dolphin_max_anisotropy = \"4\""));
                assert_eq!(text.matches("dolphin_anti_aliasing =").count(), 1);
            }
            assert!(text.contains("dolphin_efb_to_texture = \"disabled\""));
            assert!(text.contains("mupen64plus-EnableCopyColorToRDRAM = \"Sync\""));
            assert!(text.contains("dolphin_load_custom_textures = \"enabled\""));
            if system == "wii" {
                assert!(text.contains("dolphin_ir_modifier = \"L3\""));
                assert!(config.contains("input_player1_a = \"x\""));
                let dedicated =
                    fs::read_to_string(dir.path().join("wii-controller-core-options.cfg")).unwrap();
                assert!(dedicated.contains("dolphin_anti_aliasing = \"6\""));
            }
        }
        settings.graphics = Default::default();
        let plan = LaunchPlan::prepare(dir.path(), &settings, &profile, &game).unwrap();
        let restored =
            fs::read_to_string(dir.path().join("sessions").join(format!("{}.opt", game.id)))
                .unwrap();
        for line in source.lines() {
            assert!(restored.contains(line), "missing {line}");
        }
        assert!(!fs::read_to_string(Path::new(&plan.args[4]))
            .unwrap()
            .contains("video_shader_enable"));
        assert_eq!(
            fs::read_to_string(dir.path().join("core-options.cfg")).unwrap(),
            source
        );
        assert_eq!(
            fs::read_to_string(dir.path().join("retroarch.cfg")).unwrap(),
            base
        );
    }
}

#[test]
fn clean_and_ultra_do_not_override_unsupported_renderers_or_aspects() {
    use frontend_core::ResolutionPreset as R;
    let dir = tempfile::tempdir().unwrap();
    let (mut settings, mut profile) = fixture(dir.path());
    let core = dir.path().join("mupen64plus_next_libretro.dll");
    fs::write(&core, b"fixture").unwrap();
    profile.backend = Backend::Libretro { core_path: core };
    let rom = dir.path().join("test.z64");
    fs::write(&rom, b"fixture").unwrap();
    let game = import_paths(&[rom], &profile).unwrap().games.remove(0);
    for preset in [R::Clean, R::Ultra] {
        settings.graphics.n64 = preset;
        for source in [
            "mupen64plus-rdp-plugin = \"parallel\"\n",
            "mupen64plus-aspect = \"16:9 adjusted\"\nmupen64plus-169screensize = \"2560x1080\"\n",
        ] {
            fs::write(dir.path().join("core-options.cfg"), source).unwrap();
            let plan = LaunchPlan::prepare(dir.path(), &settings, &profile, &game).unwrap();
            let config = fs::read_to_string(Path::new(&plan.args[4])).unwrap();
            assert!(plan.graphics_note.unwrap().contains("unsupported"));
            assert!(!config.contains("core_options_path"));
            assert!(!config.contains("video_shader_enable"));
            assert_eq!(
                fs::read_to_string(dir.path().join("core-options.cfg")).unwrap(),
                source
            );
        }
    }
}
