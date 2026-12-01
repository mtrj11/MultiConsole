//! Opt-in integration check against the actual installed RetroArch/Dolphin pair.
//! Scan runtime/core/game files first. Never uses the player's save directory.
use frontend_core::{import_paths, load_json, LaunchPlan, Settings};
use std::{
    fs,
    path::PathBuf,
    process::Stdio,
    thread,
    time::{Duration, Instant},
};

#[test]
#[ignore = "Requires Defender-scanned RetroArch, Dolphin and Wii game; set MULTICONSOLE_WII_TEST_SETTINGS and MULTICONSOLE_WII_TEST_ROM"]
fn one_to_four_real_slots_reach_dolphin_without_collapsing_assignments() {
    let config =
        PathBuf::from(std::env::var_os("MULTICONSOLE_WII_TEST_SETTINGS").expect("settings path"));
    let rom = PathBuf::from(std::env::var_os("MULTICONSOLE_WII_TEST_ROM").expect("ROM path"));
    let mut settings: Settings = load_json(&config).unwrap();
    settings.fullscreen = false;
    let profile = settings
        .profiles
        .iter()
        .find(|p| p.id == "wii-dolphin")
        .unwrap()
        .clone();
    let game = import_paths(&[rom], &profile).unwrap().games.remove(0);
    let output = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../local/wii-multiplayer-runtime")
        .join(format!("{}", frontend_core::now_seconds()));
    for count in 1..=4 {
        settings.wii_controls.enable_real_remotes(count).unwrap();
        let home = output.join(format!("{count}-remotes"));
        let plan = LaunchPlan::prepare(&home, &settings, &profile, &game).unwrap();
        let log = fs::File::create(&plan.log_path).unwrap();
        let mut child = plan
            .command()
            .args(["--max-frames", "180"])
            .stdin(Stdio::null())
            .stderr(log.try_clone().unwrap())
            .stdout(log)
            .spawn()
            .unwrap();
        let start = Instant::now();
        let status = loop {
            if let Some(status) = child.try_wait().unwrap() {
                break status;
            }
            if start.elapsed() > Duration::from_secs(60) {
                child.kill().unwrap();
                child.wait().unwrap();
                panic!(
                    "Wii {count}-remote boot timed out; {}",
                    plan.log_path.display()
                );
            }
            thread::sleep(Duration::from_millis(100));
        };
        assert!(
            status.success(),
            "Wii {count}-remote boot failed; {}",
            plan.log_path.display()
        );
        let ini = fs::read_to_string(plan.save_dir.join("User/Config/WiimoteNew.ini")).unwrap();
        let mut slot = None;
        let mut sources: [Option<String>; 4] = Default::default();
        for line in ini.lines() {
            if line.starts_with('[') {
                slot = (0..4).find(|i| line == format!("[Wiimote{}]", i + 1));
            }
            if let Some((key, value)) = line.split_once('=') {
                if key.trim() == "Source" {
                    if let Some(slot) = slot {
                        sources[slot] = Some(value.trim().into());
                    }
                }
            }
        }
        for (index, source) in sources.iter().enumerate() {
            assert_eq!(
                source.as_deref(),
                Some(if index < count { "2" } else { "0" })
            );
        }
        println!(
            "{count} remotes: {sources:?}; log {}",
            plan.log_path.display()
        );
    }
}

#[test]
#[ignore = "Requires Defender-scanned RetroArch, Dolphin and Wii game; set MULTICONSOLE_WII_TEST_SETTINGS and MULTICONSOLE_WII_TEST_ROM"]
fn real_remote_selection_reaches_the_running_dolphin_core() {
    let config =
        PathBuf::from(std::env::var_os("MULTICONSOLE_WII_TEST_SETTINGS").expect("settings path"));
    let rom = PathBuf::from(std::env::var_os("MULTICONSOLE_WII_TEST_ROM").expect("ROM path"));
    let mut settings: Settings = load_json(&config).unwrap();
    settings.wii_controls.enable_real_remotes(1).unwrap();
    settings.fullscreen = false;
    let profile = settings
        .profiles
        .iter()
        .find(|p| p.id == "wii-dolphin")
        .unwrap()
        .clone();
    let game = import_paths(&[rom], &profile).unwrap().games.remove(0);
    let output = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../local/wii-controller-runtime")
        .join(format!(
            "{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_millis()
        ));
    for baseline in [true, false] {
        let home = output.join(if baseline {
            "old-config-only"
        } else {
            "fixed-cli"
        });
        let mut plan = LaunchPlan::prepare(&home, &settings, &profile, &game).unwrap();
        if baseline {
            // Reproduce the old bug: remap keys in --appendconfig are ignored.
            let mut i = 0;
            while i < plan.args.len() {
                if plan.args[i] == "--device" {
                    plan.args.drain(i..i + 2);
                } else {
                    i += 1;
                }
            }
            let session = PathBuf::from(&plan.args[4]);
            let mut text = fs::read_to_string(&session).unwrap();
            text.push_str("\ninput_libretro_device_p1 = \"1536\"\ninput_libretro_device_p2 = \"0\"\ninput_libretro_device_p3 = \"0\"\ninput_libretro_device_p4 = \"0\"\n");
            fs::write(session, text).unwrap();
        }
        let log = fs::File::create(&plan.log_path).unwrap();
        let mut child = plan
            .command()
            .args(["--max-frames", "180"])
            .stdin(Stdio::null())
            .stderr(log.try_clone().unwrap())
            .stdout(log)
            .spawn()
            .unwrap();
        let start = Instant::now();
        let status = loop {
            if let Some(status) = child.try_wait().unwrap() {
                break status;
            }
            if start.elapsed() > Duration::from_secs(90) {
                child.kill().unwrap();
                child.wait().unwrap();
                panic!(
                    "Isolated runtime timed out; log: {}",
                    plan.log_path.display()
                );
            }
            thread::sleep(Duration::from_millis(100));
        };
        assert!(
            status.success(),
            "Runtime failed: {status}; log {}",
            plan.log_path.display()
        );
        let ini = fs::read_to_string(plan.save_dir.join("User/Config/WiimoteNew.ini")).unwrap();
        let mut section = "";
        let mut sources = std::collections::BTreeMap::new();
        for line in ini.lines() {
            if line.starts_with('[') {
                section = line;
            }
            if let Some((key, value)) = line.split_once('=') {
                if key.trim() == "Source" {
                    sources.insert(section.to_owned(), value.trim().to_owned());
                }
            }
        }
        println!(
            "{}: {sources:?}; log {}",
            if baseline { "OLD" } else { "FIXED" },
            plan.log_path.display()
        );
        assert_eq!(
            sources.get("[Wiimote1]").map(String::as_str),
            Some(if baseline { "1" } else { "2" })
        );
        if !baseline {
            for port in 2..=4 {
                assert_eq!(
                    sources.get(&format!("[Wiimote{port}]")).map(String::as_str),
                    Some("0")
                );
            }
        }
    }
}
