use frontend_core::{
    control_profiles::{Console, Device},
    import_paths, Backend, CoreProfile, LaunchPlan, Settings,
};
use std::{fs, path::Path};

fn config(plan: &LaunchPlan) -> String {
    let i = plan
        .args
        .iter()
        .position(|a| a == "--appendconfig")
        .unwrap();
    fs::read_to_string(Path::new(&plan.args[i + 1])).unwrap()
}

#[test]
fn local_profiles_are_console_specific_and_do_not_rewrite_global_settings() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    let mut settings = Settings::new(home);
    settings.retroarch = home.join("retroarch.exe");
    fs::write(&settings.retroarch, b"fixture").unwrap();
    settings
        .console_controls
        .n64
        .initialize("n64", &settings.keyboard_controls);
    settings.console_controls.n64.enabled = true;
    settings.console_controls.n64.profiles[0].keyboard.keys[1] = "v".into();
    settings.console_controls.n64.players[1].profile = Some("playstation".into());
    for (system, filename, ext) in [
        ("n64", "mupen64plus_next_libretro.dll", "z64"),
        ("gamecube", "dolphin_libretro.dll", "iso"),
    ] {
        let core_path = home.join(filename);
        fs::write(&core_path, b"fixture").unwrap();
        let profile = CoreProfile {
            id: system.into(),
            system: system.into(),
            name: system.into(),
            extensions: vec![ext.into()],
            backend: Backend::Libretro { core_path },
        };
        let rom = home.join(format!("fixture.{ext}"));
        fs::write(&rom, b"fixture").unwrap();
        let game = import_paths(&[rom], &profile).unwrap().games.remove(0);
        let before = serde_json::to_string(&settings).unwrap();
        let plan = LaunchPlan::prepare(home, &settings, &profile, &game).unwrap();
        let text = config(&plan);
        if system == "n64" {
            assert!(text.contains("input_player1_b = \"v\""));
            assert!(text.contains("input_player2_joypad_index = \"1\""));
            assert!(text.contains("input_player2_l2_axis = \"+5\""));
            assert!(plan
                .args
                .windows(2)
                .any(|a| a[0] == "--device" && a[1] == "3:0"));
        } else {
            assert!(!text.contains("input_player2_l2_axis"));
        }
        assert_eq!(before, serde_json::to_string(&settings).unwrap());
        assert!(!fs::read_to_string(home.join("retroarch.cfg"))
            .unwrap()
            .contains("input_player1_b = \"v\""));
    }
}

#[test]
fn saved_profiles_roundtrip_and_reject_conflicting_local_devices() {
    let dir = tempfile::tempdir().unwrap();
    let mut settings = Settings::new(dir.path());
    let mut console = Console::default();
    console.initialize("gamecube", &settings.keyboard_controls);
    console.enabled = true;
    console.players[0].profile = Some("xbox".into());
    console.players[1].profile = Some("playstation".into());
    console.profiles[2].name = "Player two DualSense".into();
    settings.console_controls.gamecube = console;
    frontend_core::save_json(&dir.path().join("settings.json"), &settings).unwrap();
    let restored: Settings = frontend_core::load_json(&dir.path().join("settings.json")).unwrap();
    assert_eq!(restored.console_controls, settings.console_controls);
    assert_eq!(
        restored
            .console_controls
            .gamecube
            .profile(1)
            .unwrap()
            .device,
        Device::PlayStation
    );
    let mut broken = restored.console_controls.gamecube;
    broken.players[1].controller = 0;
    assert!(broken.apply_local(&mut String::new(), "gamecube").is_err());
}

#[test]
fn failed_profile_save_preserves_active_settings_and_can_be_retried() {
    let dir = tempfile::tempdir().unwrap();
    let mut settings = Settings::new(dir.path());
    settings
        .console_controls
        .n64
        .initialize("n64", &settings.keyboard_controls);
    let old = serde_json::to_string(&settings).unwrap();
    let mut candidate = settings.console_controls.n64.clone();
    candidate.profiles[1].name = "Miles".into();
    candidate.profiles[1].pad[1] = 4;
    candidate.players[0].profile = Some("xbox".into());
    let obstruction = dir.path().join("settings.json");
    fs::create_dir(&obstruction).unwrap();
    assert!(frontend_core::control_profiles::save_console(
        dir.path(),
        &mut settings,
        "n64",
        &candidate,
        true
    )
    .is_err());
    assert_eq!(serde_json::to_string(&settings).unwrap(), old);
    fs::remove_dir(&obstruction).unwrap();
    frontend_core::control_profiles::save_console(
        dir.path(),
        &mut settings,
        "n64",
        &candidate,
        true,
    )
    .unwrap();
    assert_eq!(settings.console_controls.n64.profiles[1].name, "Miles");
    assert_eq!(
        settings.console_controls.n64.players[0].profile.as_deref(),
        Some("keyboard")
    );
    let restored: Settings = frontend_core::load_json(&obstruction).unwrap();
    assert_eq!(restored.console_controls, settings.console_controls);
}

#[test]
fn saved_n64_layout_activates_without_swapping_b_or_triggers_locally_and_online() {
    use frontend_core::control_profiles::save_console;
    fn option_value<'a>(text: &'a str, name: &str) -> Option<&'a str> {
        text.lines().find_map(|line| {
            line.strip_prefix(&format!("{name} = \""))?
                .strip_suffix('"')
        })
    }
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    let mut settings = Settings::new(home);
    settings.graphics.n64 = frontend_core::ResolutionPreset::EmulatorDefault;
    settings.retroarch = home.join("retroarch.exe");
    fs::write(&settings.retroarch, b"fixture").unwrap();
    let core_path = home.join("mupen64plus_next_libretro.dll");
    fs::write(&core_path, b"fixture").unwrap();
    let profile = CoreProfile {
        id: "n64".into(),
        system: "n64".into(),
        name: "N64".into(),
        extensions: vec!["z64".into()],
        backend: Backend::Libretro { core_path },
    };
    let rom = home.join("fixture.z64");
    fs::write(&rom, b"fixture").unwrap();
    let game = import_paths(&[rom], &profile).unwrap().games.remove(0);
    let original_options = "mupen64plus-alt-map = \"True\"\nunrelated_option = \"keep\"\n";
    fs::write(home.join("core-options.cfg"), original_options).unwrap();
    let mut candidate = Console::default();
    candidate.initialize("n64", &settings.keyboard_controls);
    candidate.profiles[1].name = "Xbox 1".into();
    candidate.profiles[1].pad[0] = 2; // User chooses physical Xbox B for N64 B.
    candidate.profiles[1].pad[12] = 25; // User chooses RT for N64 Z.
    save_console(home, &mut settings, "n64", &candidate, true).unwrap();
    assert!(!settings.console_controls.n64.enabled);
    assert!(settings.console_controls.n64.profile(0).is_none());
    candidate.enabled = true;
    candidate.players[0].profile = Some("xbox".into());
    save_console(home, &mut settings, "n64", &candidate, false).unwrap();
    let restored: Settings = frontend_core::load_json(&home.join("settings.json")).unwrap();
    assert_eq!(restored.console_controls.n64, candidate);
    let local = LaunchPlan::prepare(home, &restored, &profile, &game).unwrap();
    let runtime = home.join("remote-play/GameOnly/retroarch.exe");
    fs::create_dir_all(runtime.parent().unwrap()).unwrap();
    fs::write(runtime, b"fixture").unwrap();
    let lobby = frontend_core::multiplayer::LobbyOptions {
        use_console_profile: true,
        manual_limit: Some(4),
        host_controller: Some(0),
        ..Default::default()
    };
    let local_config = config(&local);
    assert_eq!(
        option_value(&local_config, "input_joypad_driver"),
        Some("sdl2")
    );
    let local_options =
        fs::read_to_string(option_value(&local_config, "core_options_path").unwrap()).unwrap();
    assert_eq!(
        option_value(&local_options, "mupen64plus-alt-map"),
        Some("False")
    );
    let online = frontend_core::remote_play::prepare_game_for_lobby(
        home, &restored, &profile, &game, None, &lobby,
    )
    .unwrap();
    assert_eq!(
        online.args.iter().filter(|arg| *arg == "--device").count(),
        4
    );
    for port in ["1:1", "2:1", "3:1", "4:1"] {
        assert_eq!(
            online
                .args
                .windows(2)
                .filter(|a| a[0] == "--device" && a[1] == port)
                .count(),
            1
        );
    }
    assert_eq!(
        option_value(&config(&online), "input_joypad_driver"),
        Some("xinput")
    );
    for text in [local_config, config(&online)] {
        assert_eq!(option_value(&text, "input_player1_y_btn"), Some("1"));
        assert_eq!(option_value(&text, "input_player1_a_btn"), Some("nul"));
        assert_eq!(option_value(&text, "input_player1_l2_axis"), Some("+5"));
        assert_eq!(option_value(&text, "input_player1_r2_axis"), Some("nul"));
        let options =
            fs::read_to_string(option_value(&text, "core_options_path").unwrap()).unwrap();
        assert_eq!(option_value(&options, "mupen64plus-alt-map"), Some("False"));
        assert_eq!(option_value(&options, "unrelated_option"), Some("keep"));
    }
    assert_eq!(
        fs::read_to_string(home.join("core-options.cfg")).unwrap(),
        original_options
    );
    assert_eq!(restored.console_controls.n64, candidate);
}
