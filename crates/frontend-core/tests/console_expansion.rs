use frontend_core::{control_profiles::Console, import_paths, Backend, LaunchPlan, Settings};
use std::{fs, path::PathBuf};

fn session_text(plan: &LaunchPlan) -> String {
    let index = plan
        .args
        .iter()
        .position(|v| v == "--appendconfig")
        .unwrap();
    fs::read_to_string(PathBuf::from(&plan.args[index + 1])).unwrap()
}

#[test]
fn ps1_four_to_two_players_replaces_only_session_options() {
    let temp = tempfile::tempdir().unwrap();
    let mut settings = Settings::new(temp.path());
    settings.retroarch = temp.path().join("retroarch.exe");
    fs::write(&settings.retroarch, "fixture").unwrap();
    let mut profile = settings
        .profiles
        .iter()
        .find(|p| p.system == "ps1")
        .unwrap()
        .clone();
    let core = temp.path().join("mednafen_psx_hw_libretro.dll");
    fs::write(&core, "fixture").unwrap();
    profile.backend = Backend::Libretro { core_path: core };
    let path = temp.path().join("PS1 disc & title.chd");
    fs::write(&path, "fixture").unwrap();
    let game = import_paths(&[path], &profile).unwrap().games.remove(0);
    let c = &mut settings.console_controls.ps1;
    c.initialize("ps1", &settings.keyboard_controls);
    c.enabled = true;
    c.ps1_dualshock = true;
    for player in &mut c.players {
        player.profile = Some("playstation".into());
    }
    assert!(LaunchPlan::prepare(temp.path(), &settings, &profile, &game).is_err());
    settings.console_controls.ps1.ps1_multitap = true;
    let plan = LaunchPlan::prepare(temp.path(), &settings, &profile, &game).unwrap();
    for port in 1..=4 {
        assert!(plan.args.contains(&format!("{port}:517").into()));
    }
    for port in 5..=8 {
        assert!(plan.args.contains(&format!("{port}:0").into()));
    }
    let config = session_text(&plan);
    assert!(config.contains("input_player4_a_btn = \"1\""));
    let option_path = temp
        .path()
        .join("sessions")
        .join(format!("{}.opt", game.id));
    let options = fs::read_to_string(&option_path).unwrap();
    assert!(options.contains("beetle_psx_hw_enable_multitap_port1 = \"enabled\""));
    assert!(options.contains("beetle_psx_hw_enable_multitap_port2 = \"disabled\""));
    let c = &mut settings.console_controls.ps1;
    c.players[2].profile = None;
    c.players[3].profile = None;
    c.ps1_multitap = false;
    c.ps1_dualshock = false;
    let plan = LaunchPlan::prepare(temp.path(), &settings, &profile, &game).unwrap();
    assert!(plan.args.contains(&"1:257".into()));
    assert!(plan.args.contains(&"2:257".into()));
    assert!(plan.args.contains(&"3:0".into()));
    assert!(plan.args.contains(&"4:0".into()));
    assert!(fs::read_to_string(option_path)
        .unwrap()
        .contains("beetle_psx_hw_enable_multitap_port1 = \"disabled\""));
    assert!(!frontend_core::remote_play::supported(&profile));
}

#[test]
fn handheld_metadata_cannot_authorize_extra_local_players() {
    for system in ["gb", "gbc", "gba", "psp"] {
        let game = frontend_core::Game {
            id: "fixture".into(),
            title: "Fixture".into(),
            system: system.into(),
            profile_id: "fixture".into(),
            path: "fixture".into(),
            favorite: false,
            added_at: 0,
            last_played: None,
        };
        let limit = frontend_core::multiplayer::player_limit(&game)
            .unwrap()
            .unwrap();
        assert!(frontend_core::multiplayer::validate_local_slots(
            [true, true, false, false],
            Some(&limit),
            Some(4)
        )
        .is_err());
        let mut c = Console::default();
        c.initialize(system, &Default::default());
        c.enabled = true;
        c.players[3].profile = Some("xbox".into());
        assert!(c.validate_for_system(system).is_err());
    }
}

#[test]
fn native_presets_preserve_literal_rom_arguments_and_use_native_controls() {
    let temp = tempfile::tempdir().unwrap();
    let settings = Settings::new(temp.path());
    for (system, expected) in [("ps2", "--"), ("xbox", "-dvd_path")] {
        let mut profile = settings
            .profiles
            .iter()
            .find(|p| p.system == system)
            .unwrap()
            .clone();
        if let Backend::Standalone { executable, .. } = &mut profile.backend {
            *executable = temp.path().join(format!("{system}.exe"));
            fs::write(executable, "fixture").unwrap();
        } else {
            panic!("expected standalone");
        }
        let path = temp.path().join("A game & name.iso");
        fs::write(&path, "fixture").unwrap();
        let game = import_paths(std::slice::from_ref(&path), &profile)
            .unwrap()
            .games
            .remove(0);
        let plan = LaunchPlan::prepare(temp.path(), &settings, &profile, &game).unwrap();
        assert_eq!(plan.args.len(), 2);
        assert_eq!(plan.args[0], expected);
        assert!(plan.args[1]
            .to_string_lossy()
            .ends_with("A game & name.iso"));
        assert!(!frontend_core::control_profiles::supported(&profile));
        assert!(!frontend_core::remote_play::supported(&profile));
    }
}
