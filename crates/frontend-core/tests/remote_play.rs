use frontend_core::{import_paths, remote_play, Backend, CoreProfile, LaunchPlan, Settings};
use std::{fs, path::PathBuf};

#[test]
fn lan_launch_overrides_two_ports_without_changing_normal_settings_or_saves() {
    for (system, core, extension) in [
        ("n64", "mupen64plus_next_libretro.dll", "z64"),
        ("gamecube", "dolphin_libretro.dll", "iso"),
    ] {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let mut settings = Settings::new(root);
        settings.retroarch = root.join("retroarch.exe");
        fs::write(&settings.retroarch, "fixture").unwrap();
        let game_runtime = root.join("remote-play/GameOnly/retroarch.exe");
        fs::create_dir_all(game_runtime.parent().unwrap()).unwrap();
        fs::write(&game_runtime, "fixture").unwrap();
        let core_path = root.join(core);
        fs::write(&core_path, "fixture").unwrap();
        let profile = CoreProfile {
            id: "test".into(),
            system: system.into(),
            name: "Test".into(),
            extensions: vec![extension.into()],
            backend: Backend::Libretro { core_path },
        };
        let rom = root.join(format!("game.{extension}"));
        fs::write(&rom, "fixture").unwrap();
        let game = import_paths(&[rom], &profile).unwrap().games.remove(0);
        settings.keyboard_controls.enabled = true;
        settings.keyboard_controls.keys[0] = "c".into();
        let normal = LaunchPlan::prepare(root, &settings, &profile, &game).unwrap();
        let base = fs::read(root.join("retroarch.cfg")).unwrap();
        let original_settings = serde_json::to_string(&settings).unwrap();
        let options = frontend_core::multiplayer::LobbyOptions {
            players: 4,
            manual_limit: Some(4),
            ..Default::default()
        };
        let lan =
            remote_play::prepare_game_for_lobby(root, &settings, &profile, &game, None, &options)
                .unwrap();
        assert_eq!(lan.save_dir, normal.save_dir);
        assert_eq!(base, fs::read(root.join("retroarch.cfg")).unwrap());
        assert_eq!(original_settings, serde_json::to_string(&settings).unwrap());
        let args: Vec<_> = lan
            .args
            .iter()
            .map(|a| a.to_string_lossy().to_string())
            .collect();
        for port in ["1:1", "2:1", "3:1", "4:1"] {
            assert!(args.windows(2).any(|p| p == ["--device", port]));
        }
        let config_index = args.iter().position(|a| a == "--appendconfig").unwrap() + 1;
        let config = fs::read_to_string(&args[config_index]).unwrap();
        assert!(config.contains("input_player1_a = \"x\""));
        assert!(config.contains("input_player2_a = \"nul\""));
        assert!(config.contains("input_player2_l_x_minus = \"nul\""));
        assert_eq!(lan.game_input_token.as_ref().unwrap().len(), 64);
        assert!(lan.executable.ends_with("GameOnly/retroarch.exe"));
        assert!(normal.game_input_token.is_none());
        assert!(config.contains("input_autodetect_enable = \"false\""));
        for player in 1..=4 {
            for button in frontend_core::KEY_BUTTONS
                .iter()
                .chain(frontend_core::STICK_BUTTONS.iter())
            {
                for suffix in ["btn", "axis", "mbtn"] {
                    assert!(config
                        .contains(&format!("input_player{player}_{button}_{suffix} = \"nul\"")));
                }
            }
        }
        assert!(config.contains("input_player1_joypad_index = \"0\""));
        assert!(config.contains("input_player2_joypad_index = \"1\""));
        assert!(config.contains("config_save_on_exit = \"false\""));
        // Normal next launch restores customized P1 and drops the temporary P2 keys.
        let restored = LaunchPlan::prepare(root, &settings, &profile, &game).unwrap();
        let index = restored
            .args
            .iter()
            .position(|a| a == "--appendconfig")
            .unwrap()
            + 1;
        let restored = fs::read_to_string(PathBuf::from(&restored.args[index])).unwrap();
        assert!(restored.contains("input_player1_a = \"c\""));
        assert!(!restored.contains("input_player2_a"));
    }
}

#[test]
fn unsupported_system_is_rejected_before_any_session_files_are_written() {
    let root = tempfile::tempdir().unwrap();
    let settings = Settings::new(root.path());
    let profile = CoreProfile {
        id: "wiiu".into(),
        system: "wiiu".into(),
        name: "Wii U".into(),
        extensions: vec!["iso".into()],
        backend: Backend::Libretro {
            core_path: root.path().join("dolphin_libretro.dll"),
        },
    };
    let rom = root.path().join("game.iso");
    fs::write(&rom, "fixture").unwrap();
    let game = import_paths(&[rom], &profile).unwrap().games.remove(0);
    assert!(
        remote_play::prepare_game(root.path(), &settings, &profile, &game, None)
            .unwrap_err()
            .contains("Online play supports")
    );
    assert!(!root.path().join("sessions").exists());
}

#[test]
fn online_wii_launch_routes_four_sensor_ports_without_overwriting_local_setup() {
    use frontend_core::{multiplayer::LobbyOptions, wii_stream::Setup};
    let root = tempfile::tempdir().unwrap();
    let home = root.path();
    let mut settings = Settings::new(home);
    settings.retroarch = home.join("retroarch.exe");
    fs::write(&settings.retroarch, "fixture").unwrap();
    let runtime = home.join("remote-play/GameOnly/retroarch.exe");
    fs::create_dir_all(runtime.parent().unwrap()).unwrap();
    fs::write(runtime, "fixture").unwrap();
    fs::write(
        home.join("remote-play/GameOnly/dolphin_libretro.dll"),
        "fixture",
    )
    .unwrap();
    let core_path = home.join("dolphin_libretro.dll");
    fs::write(&core_path, "fixture").unwrap();
    let profile = CoreProfile {
        id: "wii".into(),
        system: "wii".into(),
        name: "Wii".into(),
        extensions: vec!["iso".into()],
        backend: Backend::Libretro { core_path },
    };
    let rom = home.join("game.iso");
    fs::write(&rom, "fixture").unwrap();
    let game = import_paths(&[rom], &profile).unwrap().games.remove(0);
    LaunchPlan::prepare(home, &settings, &profile, &game).unwrap();
    settings.wii_controls.enable_real_remotes(2).unwrap();
    settings.wii_controls.mouse_pointer_player = Some(2);
    let settings_before = serde_json::to_string(&settings).unwrap();
    let base = fs::read(home.join("retroarch.cfg")).unwrap();
    for players in 2..=4 {
        let options = LobbyOptions {
            players,
            manual_limit: Some(4),
            wii: Some(Setup {
                local: [true, false, true, false],
                nunchuk: [false, true, false, true],
            }),
            ..Default::default()
        };
        let plan =
            remote_play::prepare_game_for_lobby(home, &settings, &profile, &game, None, &options)
                .unwrap();
        assert_eq!(plan.wii_input_mask, (1 << players) - 1);
        let args: Vec<_> = plan
            .args
            .iter()
            .map(|a| a.to_string_lossy().to_string())
            .collect();
        for port in 0..4 {
            let id = if port >= usize::from(players) {
                0
            } else {
                2305
            };
            assert!(args
                .windows(2)
                .any(|p| p == ["--device", &format!("{}:{id}", port + 1)]));
        }
        let config =
            fs::read_to_string(&args[args.iter().position(|a| a == "--appendconfig").unwrap() + 1])
                .unwrap();
        assert!(config.contains("input_sensors_enable = \"true\""));
        let opt_path = config
            .lines()
            .find(|l| l.starts_with("core_options_path = "))
            .unwrap()
            .split('"')
            .nth(1)
            .unwrap();
        let core = fs::read_to_string(opt_path).unwrap();
        assert!(core.contains("dolphin_ir_passthrough = \"enabled\""));
        assert!(core.contains("dolphin_wiimote_default_device = \"frontend\""));
        assert_eq!(base, fs::read(home.join("retroarch.cfg")).unwrap());
        assert_eq!(settings_before, serde_json::to_string(&settings).unwrap());
    }
}

#[test]
#[ignore = "Runs scanned emulator/games. Set MULTICONSOLE_LAN_GAME_SETTINGS and MULTICONSOLE_LAN_GAME_LIBRARY"]
fn two_keyboard_sessions_boot_real_n64_and_gamecube_cores() {
    use std::{
        process::Stdio,
        thread,
        time::{Duration, Instant},
    };
    let settings_path = PathBuf::from(std::env::var_os("MULTICONSOLE_LAN_GAME_SETTINGS").unwrap());
    let settings: Settings = frontend_core::load_json(&settings_path).unwrap();
    let source_runtime = settings_path.parent().unwrap().join("remote-play/GameOnly");
    let library: frontend_core::Library = frontend_core::load_json(std::path::Path::new(
        &std::env::var("MULTICONSOLE_LAN_GAME_LIBRARY").unwrap(),
    ))
    .unwrap();
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../local/lan-game-runtime")
        .join(frontend_core::now_seconds().to_string());
    for title in ["BattleTanx (USA)", "Mario Kart - Double Dash!! (USA)"] {
        let game = library.games.iter().find(|g| g.title == title).unwrap();
        let profile = settings
            .profiles
            .iter()
            .find(|p| p.id == game.profile_id)
            .unwrap();
        let home = root.join(&game.system);
        let runtime = home.join("remote-play/GameOnly");
        fs::create_dir_all(&runtime).unwrap();
        for name in [
            "retroarch.exe",
            "liblzma-5.dll",
            "libwinpthread-1.dll",
            "libstdc++-6.dll",
            "libgcc_s_seh-1.dll",
        ] {
            fs::copy(source_runtime.join(name), runtime.join(name)).unwrap();
        }
        let plan = remote_play::prepare_game(&home, &settings, profile, game, Some(1080)).unwrap();
        let log = fs::File::create(&plan.log_path).unwrap();
        let mut child = plan
            .command()
            .args(["--max-frames", "360"])
            .stdin(Stdio::null())
            .stderr(log.try_clone().unwrap())
            .stdout(log)
            .spawn()
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(90);
        let status = loop {
            if let Some(status) = child.try_wait().unwrap() {
                break status;
            }
            if Instant::now() >= deadline {
                let _ = child.kill();
                let _ = child.wait();
                panic!(
                    "Game did not render 360 frames: {}",
                    plan.log_path.display()
                );
            }
            thread::sleep(Duration::from_millis(100));
        };
        assert!(
            status.success(),
            "{title}: {status}; {}",
            plan.log_path.display()
        );
        let log = fs::read_to_string(&plan.log_path).unwrap();
        assert!(log.contains("dinput"), "DInput not initialized");
        assert!(!log.contains("Failed to load content"), "Content failed");
        println!(
            "{title}: rendered 360 frames, exited normally; {}",
            plan.log_path.display()
        );
    }
}

#[test]
#[cfg(windows)]
#[ignore = "Runs scanned Wii Sports and the packaged runtime. Set MULTICONSOLE_WII_TEST_HOME"]
fn online_wii_four_sensor_ports_boot_real_core() {
    use std::{
        io::Write,
        process::Stdio,
        thread,
        time::{Duration, Instant},
    };
    let source = PathBuf::from(std::env::var_os("MULTICONSOLE_WII_TEST_HOME").unwrap());
    let settings: Settings = frontend_core::load_json(&source.join("settings.json")).unwrap();
    let library: frontend_core::Library =
        frontend_core::load_json(&source.join("library.json")).unwrap();
    let game = library
        .games
        .iter()
        .find(|g| g.title.starts_with("Wii Sports ("))
        .unwrap();
    let profile = settings
        .profiles
        .iter()
        .find(|p| p.id == game.profile_id)
        .unwrap();
    let home = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../local/wii-online-core-test");
    let runtime = home.join("remote-play/GameOnly");
    fs::create_dir_all(&runtime).unwrap();
    for name in [
        "retroarch.exe",
        "dolphin_libretro.dll",
        "liblzma-5.dll",
        "libwinpthread-1.dll",
        "libstdc++-6.dll",
        "libgcc_s_seh-1.dll",
    ] {
        fs::copy(
            source.join("remote-play/GameOnly").join(name),
            runtime.join(name),
        )
        .unwrap();
    }
    let options = frontend_core::multiplayer::LobbyOptions {
        players: 4,
        manual_limit: Some(4),
        wii: Some(frontend_core::wii_stream::Setup {
            local: [true, true, false, false],
            nunchuk: [false, true, false, true],
        }),
        ..Default::default()
    };
    let plan =
        remote_play::prepare_game_for_lobby(&home, &settings, profile, game, Some(720), &options)
            .unwrap();
    let token = plan.game_input_token.clone().unwrap();
    let log = fs::File::create(&plan.log_path).unwrap();
    let mut child = plan
        .command()
        .args(["--max-frames", "900"])
        .stdin(Stdio::null())
        .stdout(log.try_clone().unwrap())
        .stderr(log)
        .spawn()
        .unwrap();
    let name = format!("\\\\.\\pipe\\MultiConsoleGame-{token}");
    let deadline = Instant::now() + Duration::from_secs(75);
    let mut pipe = None;
    let mut seq = 0u32;
    let start = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if Instant::now() > deadline {
            child.kill().unwrap();
            child.wait().unwrap();
            panic!("Wii game timed out; {}", plan.log_path.display());
        }
        if pipe.is_none() {
            pipe = fs::OpenOptions::new().write(true).open(&name).ok();
        }
        if let Some(writer) = pipe.as_mut() {
            let mut data = [0u8; 304];
            data[..8].copy_from_slice(b"MCWI\x02\x04\0\0");
            seq += 1;
            data[8..12].copy_from_slice(&seq.to_le_bytes());
            data[12..16].copy_from_slice(&15u32.to_le_bytes());
            for p in 0..4 {
                let offset = 16 + 64 * p;
                let a = start.elapsed().as_secs() >= 3 && start.elapsed().as_millis() % 2000 < 300;
                data[offset..offset + 2]
                    .copy_from_slice(&(if a { 1u16 << 8 } else { 0 }).to_le_bytes());
                let secs = start.elapsed().as_secs();
                let attached = (p == 1 || p == 3) && ((2..5).contains(&secs) || secs >= 8);
                data[offset + 48] = if attached { 3 } else { 0 };
                // Separate alternating hand pulses; untouched hands stay at rest.
                let nc_pulse = (p == 1 || p == 3) && start.elapsed().as_millis() % 1000 < 200;
                data[offset + 52..offset + 56]
                    .copy_from_slice(&(if nc_pulse { 2.0f32 } else { 0.0 }).to_le_bytes());
                data[offset + 60..offset + 64].copy_from_slice(&1.0f32.to_le_bytes());
                data[offset + 2] = 3;
                data[offset + 3] = 3;
                data[offset + 16..offset + 20].copy_from_slice(&1.0f32.to_le_bytes());
                data[offset + 20..offset + 24].copy_from_slice(&(p as f32 * 0.01).to_le_bytes());
                for dot in 0..2 {
                    data[offset + 32 + dot * 4..offset + 34 + dot * 4]
                        .copy_from_slice(&(14000i16 + dot as i16 * 4000).to_le_bytes());
                    data[offset + 34 + dot * 4..offset + 36 + dot * 4]
                        .copy_from_slice(&16000i16.to_le_bytes());
                }
            }
            for i in 0..32 {
                data[272 + i] = u8::from_str_radix(&token[i * 2..i * 2 + 2], 16).unwrap();
            }
            if writer.write_all(&data).is_err() {
                pipe = None;
            }
        }
        thread::sleep(Duration::from_millis(20));
    };
    assert!(status.success(), "{status}; {}", plan.log_path.display());
    assert!(seq > 50, "Core never opened its Wii input pipe");
    let log = fs::read_to_string(&plan.log_path).unwrap();
    assert!(log.contains("Starting core = Wii mode"));
    for port in 0..4 {
        assert!(
            log.contains(&format!(
                "Sensor interface: Port: {port} ACCELEROMETER: true GYROSCOPE: true"
            )),
            "Missing core sensor callback for port {port}"
        );
    }
    for player in [2, 4] {
        assert!(
            log.contains(&format!(
                "MultiConsole independent Remote + Nunchuk motion: player {player}"
            )),
            "Nunchuk mapping missing for P{player}"
        );
    }
    for player in [2, 4] {
        assert!(
            log.matches(&format!(
                "MultiConsole attachment: player {player} Nunchuk connected"
            ))
            .count()
                >= 2,
            "Missing reattach for P{player}"
        );
        assert!(
            log.contains(&format!(
                "MultiConsole attachment: player {player} Nunchuk disconnected"
            )),
            "Missing detach for P{player}"
        );
    }
    for player in [1, 3] {
        assert!(!log.contains(&format!(
            "MultiConsole attachment: player {player} Nunchuk connected"
        )));
    }
    assert!(!log.contains("Failed to load content"));
    println!("Wii Sports: four Remote Plus ports, {seq} synthetic motion/IR packets, 900 frames and clean exit; {}",plan.log_path.display());
}

#[test]
#[ignore = "Runs scanned installed streaming engines. Set MULTICONSOLE_LAN_TEST_HOME to a prepared test home"]
fn installed_host_pairs_real_client_and_stops_without_orphaning() {
    use std::{
        net::{Ipv4Addr, TcpListener},
        thread,
        time::{Duration, Instant},
    };
    let home = PathBuf::from(std::env::var_os("MULTICONSOLE_LAN_TEST_HOME").expect("test home"));
    let game_pid = std::env::var("MULTICONSOLE_LAN_TEST_PID")
        .unwrap()
        .parse()
        .unwrap();
    let creation = std::env::var("MULTICONSOLE_LAN_TEST_CREATED").unwrap();
    let token = std::env::var("MULTICONSOLE_LAN_TEST_TOKEN").unwrap();
    let host = remote_play::Host::start(
        &home,
        game_pid,
        creation,
        token,
        frontend_core::multiplayer::LobbyOptions {
            players: 4,
            ..Default::default()
        },
    )
    .unwrap();
    let address = remote_play::local_address().unwrap().to_string();
    let pin = remote_play::new_pin().unwrap();
    let guest = remote_play::client(&home, &address, Some(&pin), false).unwrap();
    let deadline = Instant::now() + Duration::from_secs(25);
    let pairing = loop {
        let pending = host.api.pairings().unwrap();
        if let Some(pairing) = pending.into_iter().next() {
            break pairing;
        }
        assert!(
            Instant::now() < deadline,
            "No pending pairing request. See pair.log"
        );
        thread::sleep(Duration::from_millis(200));
    };
    host.api.approve(&pairing, &pin).unwrap();
    // Moonlight's CLI pairing displays an OK dialog after the crypto handshake;
    // process exit alone is not evidence of success. approve() waits for success.
    thread::sleep(Duration::from_secs(1));
    drop(guest);
    assert!(host.api.pairings().unwrap().is_empty());
    host.stop();
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if TcpListener::bind((Ipv4Addr::UNSPECIFIED, 47990)).is_ok() {
            break;
        }
        assert!(Instant::now() < deadline, "Host listener survived Stop");
        thread::sleep(Duration::from_millis(100));
    }
}
