//! Opt-in two-PC runtime verification. Scan the helper/runtime/game before running.
//! Args: host|guest HOME HOST_TAILSCALE_ADDRESS. Both processes need MC_CHECK_PIN;
//! host also needs MC_CHECK_PEER (the expected guest address). No credentials printed.
use frontend_core::{
    multiplayer::LobbyOptions,
    remote_play,
    wii_stream::{Endpoint, Provider, Room, Setup},
};
use serde_json::{json, Value};
use std::{
    fs,
    path::Path,
    process::Stdio,
    thread,
    time::{Duration, Instant},
};

fn input(endpoint: &Endpoint, body: Option<Value>) -> Value {
    let Endpoint::Guest { client, address } = endpoint else {
        panic!("guest input only")
    };
    let url = format!("https://{address}:47984/multiconsole/wii");
    let posting = body.is_some();
    let request = match body {
        Some(body) => client.post(url).json(&body),
        None => client.get(url),
    };
    // First-stream encoder probing can briefly occupy Sunshine's HTTPS loop.
    // This transport check reports that delay; it is not an input-latency test.
    let started = Instant::now();
    let value = request.timeout(Duration::from_secs(8)).send().unwrap();
    if started.elapsed() > Duration::from_millis(750) {
        println!("Wii API response delayed by {:?}", started.elapsed());
    }
    // Viewer teardown can change the epoch between GET and POST. Like the
    // provider, acquire a fresh lease and send a new packet on the next pass.
    if posting && value.status() == reqwest::StatusCode::CONFLICT {
        println!("Input epoch changed during viewer teardown; refreshing lease");
        return Value::Null;
    }
    value.error_for_status().unwrap().json().unwrap()
}

fn poll_room(endpoint: &Endpoint, room: &Room) -> Room {
    let started = Instant::now();
    loop {
        match endpoint.room(room.request("poll")) {
            Ok(room) => {
                if started.elapsed() > Duration::from_millis(750) {
                    println!("Lobby poll recovered after {:?}", started.elapsed());
                }
                return room;
            }
            Err(error) => {
                assert!(
                    started.elapsed() < Duration::from_secs(8),
                    "lobby poll failed: {error}"
                );
                thread::sleep(Duration::from_millis(100));
            }
        }
    }
}

fn guest(home: &Path, address: &str, pin: &str) {
    remote_play::prepare_client(home, address).unwrap();
    let mut endpoint = Endpoint::guest(home, address);
    let mut joined = endpoint
        .as_ref()
        .ok()
        .and_then(|e| e.room(json!({"action":"join"})).ok());
    if joined.is_none() {
        let mut pair = remote_play::client(home, address, Some(pin), false).unwrap();
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            if let Some(status) = pair.poll().unwrap() {
                assert!(status.success());
                break;
            }
            assert!(Instant::now() < deadline, "pairing timed out");
            thread::sleep(Duration::from_millis(100));
        }
        endpoint = Endpoint::guest(home, address);
        joined = Some(
            endpoint
                .as_ref()
                .unwrap()
                .room(json!({"action":"join"}))
                .unwrap(),
        );
    }
    let endpoint = endpoint.unwrap();
    let mut room = joined.unwrap();
    assert_eq!(room.phase, "waiting");
    println!("Joined waiting lobby over {address}; real paired TLS client");
    let assigned_until = Instant::now() + Duration::from_secs(30);
    while room.slots[0].uuid != "@host" {
        assert!(Instant::now() < assigned_until, "host remote not assigned");
        thread::sleep(Duration::from_millis(100));
        room = poll_room(&endpoint, &room);
    }
    // A remote client cannot take the host's claimed Player 1.
    assert!(endpoint.room(room.claim(0, "", false, false)).is_err());
    let device = "f".repeat(64);
    let started = Instant::now();
    let mut seq = 1u64;
    let mut viewer = None;
    let mut playing_at = None;
    let mut viewer_started = Instant::now();
    let mut reopened = false;
    let mut disconnect_epoch = None;
    let mut frames = 0u64;
    while started.elapsed() < Duration::from_secs(150) {
        let lease = input(&endpoint, None);
        let attached = started.elapsed().as_secs() % 8 >= 4;
        let sample = json!({"device":device,"sequence":seq,"age_ms":0u32,"buttons":if seq%40<20 {8u32}else{4u32},"accel_valid":true,"gyro_valid":false,"accel":[0.25,0.,1.],"gyro":[0.,0.,0.],"ir":[[0.25,0.75],[0.75,0.75],null,null],"stick":[0.5,-0.5],"nunchuk_buttons":if attached {1u32}else{0u32},"nunchuk_connected":attached,"nunchuk_age_ms":if attached {0u32}else{60000u32},"nunchuk_accel_valid":attached,"nunchuk_accel":[0.,0.,1.]});
        let accepted = input(
            &endpoint,
            Some(
                json!({"v":2,"session":lease["session"],"epoch":lease["epoch"],"sequence":seq,"samples":[sample]}),
            ),
        );
        seq += 1;
        if accepted.is_null() {
            thread::sleep(Duration::from_millis(40));
            continue;
        }
        frames += 1;
        room = poll_room(&endpoint, &room);
        if room.slots[1].device != device {
            room = endpoint.room(room.claim(1, &device, true, false)).unwrap();
            println!("Claimed Player 2; host Player 1 ownership preserved");
        }
        assert_eq!(room.slots[0].uuid, "@host");
        assert_eq!(room.slots[1].uuid, room.you);
        let assigned = input(&endpoint, None);
        assert_eq!(assigned["assignments"][0]["player"], 2);
        if room.phase == "playing" {
            let at = *playing_at.get_or_insert_with(Instant::now);
            if let Some(epoch) = disconnect_epoch {
                if lease["epoch"].as_u64() == Some(epoch) {
                    assert!(
                        viewer_started.elapsed() < Duration::from_secs(15),
                        "host did not release closed viewer"
                    );
                    thread::sleep(Duration::from_millis(40));
                    continue;
                }
                println!(
                    "Host released closed viewer after {:?}; reconnecting",
                    viewer_started.elapsed()
                );
                disconnect_epoch = None;
            }
            if viewer.is_none() {
                viewer = Some(remote_play::client(home, address, None, false).unwrap());
                viewer_started = Instant::now();
                println!("Opened game stream");
            }
            assert!(
                viewer.as_mut().unwrap().poll().unwrap().is_none(),
                "viewer exited"
            );
            let log = fs::read_to_string(home.join("remote-play/join.log")).unwrap_or_default();
            if viewer_started.elapsed() > Duration::from_secs(12) {
                assert!(
                    log.contains("Received first video packet")
                        && log.contains("Received first audio packet"),
                    "no stream media"
                );
            }
            if at.elapsed() > Duration::from_secs(20) && !reopened {
                drop(viewer.take());
                disconnect_epoch = lease["epoch"].as_u64();
                assert!(disconnect_epoch.is_some());
                viewer_started = Instant::now();
                room = poll_room(&endpoint, &room);
                assert_eq!(room.phase, "playing");
                println!("Viewer closed: room still playing and Player 2 retained");
                reopened = true;
            }
            if at.elapsed() > Duration::from_secs(50) {
                assert!(reopened);
                assert!(viewer_started.elapsed() > Duration::from_secs(12));
                drop(viewer.take());
                endpoint.leave(&room).unwrap();
                println!("PASS: two-PC Tailscale TLS, P1 protection/P2 assignment, {frames} synthetic button/motion/IR/Nunchuk packets, video+audio, viewer reconnect and clean leave. Guest physical controller/gameplay not tested.");
                return;
            }
        }
        thread::sleep(Duration::from_millis(40));
    }
    panic!("host did not start game before deadline");
}

fn host(home: &Path, pin: &str) {
    let peer = std::env::var("MC_CHECK_PEER").expect("expected guest address");
    let host = remote_play::Host::open_room(
        home,
        LobbyOptions {
            players: 2,
            manual_limit: Some(4),
            wii: Some(Setup::default()),
            ..Default::default()
        },
    )
    .unwrap();
    let provider = Provider::start(home, Endpoint::Host(host.api.clone())).unwrap();
    let until = Instant::now() + Duration::from_secs(180);
    let starting = loop {
        for pairing in host.api.pairings().unwrap() {
            if pairing.address == peer {
                host.api.approve(&pairing, pin).unwrap();
                println!("Approved expected test PC pairing");
            }
        }
        let mut room = host.api.room(None).unwrap();
        if room.slots[0].device.is_empty() {
            if let Some(sample) = provider.snapshot().samples.iter().find(|s| s.age_ms < 250) {
                // A fresh local sample can precede its first network publication.
                // Concurrent guest claims also advance the room revision.
                if let Ok(updated) = host
                    .api
                    .room(Some(room.claim(0, &sample.device, true, false)))
                {
                    room = updated;
                    println!("Physical host Wii Remote assigned to Player 1");
                }
            }
        }
        if room.slots[..2].iter().all(|s| s.ready) {
            let mut start = room.request("start");
            start["revision"] = room.revision.into();
            if let Ok(starting) = host.api.room(Some(start)) {
                break starting;
            }
        }
        assert!(
            Instant::now() < until,
            "waiting for physical host remote and test guest"
        );
        thread::sleep(Duration::from_millis(100));
    };
    let settings: frontend_core::Settings =
        frontend_core::load_json(&home.join("settings.json")).unwrap();
    let library: frontend_core::Library =
        frontend_core::load_json(&home.join("library.json")).unwrap();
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
    let test_home = home.parent().unwrap().join("wii-two-pc-core-test");
    let runtime = test_home.join("remote-play/GameOnly");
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
            home.join("remote-play/GameOnly").join(name),
            runtime.join(name),
        )
        .unwrap();
    }
    let mut plan = remote_play::prepare_game_for_lobby(
        &test_home,
        &settings,
        profile,
        game,
        Some(720),
        &LobbyOptions {
            players: 2,
            manual_limit: Some(4),
            wii: Some(starting.setup()),
            ..Default::default()
        },
    )
    .unwrap();
    plan.game_input_token = Some(host.input_token.clone());
    let log = fs::File::create(&plan.log_path).unwrap();
    struct Game(std::process::Child);
    impl Drop for Game {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    let mut game = Game(
        plan.command()
            .args(["--max-frames", "12000"])
            .stdin(Stdio::null())
            .stdout(log.try_clone().unwrap())
            .stderr(log)
            .spawn()
            .unwrap(),
    );
    let created = remote_play::game_creation_time(game.0.id()).unwrap();
    let room=host.api.room(Some(json!({"action":"bind","pid":game.0.id().to_string(),"created":created,"revision":starting.revision}))).unwrap();
    assert_eq!(room.phase, "playing");
    println!(
        "Wii Sports running with physical host P1 and synthetic remote P2; isolated test saves"
    );
    let at = Instant::now();
    loop {
        assert!(
            game.0.try_wait().unwrap().is_none(),
            "game stopped during test"
        );
        assert!(
            host.api.lobby().unwrap().capture_alive,
            "game capture stopped"
        );
        let room = host.api.room(None).unwrap();
        assert_eq!(room.slots[0].uuid, "@host");
        if at.elapsed() > Duration::from_secs(20) && room.clients == 0 {
            break;
        }
        assert!(
            at.elapsed() < Duration::from_secs(100),
            "guest did not complete test"
        );
        thread::sleep(Duration::from_millis(200));
    }
    // Disconnection alone is not a successful guest test: the guest must also
    // exit successfully and print its own PASS after checking both streams.
    println!("OBSERVED: guest disconnected without stopping host game; host P1 retained; normal saves untouched. Check the guest's exit code and PASS result separately.");
    drop(game);
    drop(provider);
    host.stop();
}

fn main() {
    let args: Vec<_> = std::env::args().collect();
    assert!(args.len() == 4, "host|guest HOME HOST_ADDRESS");
    let pin = std::env::var("MC_CHECK_PIN").expect("ephemeral test pairing PIN");
    remote_play::validate_pin(&pin).unwrap();
    match args[1].as_str() {
        "host" => host(Path::new(&args[2]), &pin),
        "guest" => guest(Path::new(&args[2]), &args[3], &pin),
        _ => panic!("host or guest required"),
    }
}
