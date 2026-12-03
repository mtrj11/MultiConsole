//! Opt-in Mii Channel check. Uses a new isolated home; never the normal library.
use frontend_core::{miis, LaunchPlan, Settings, Store, WiiDevice};
use std::path::PathBuf;
fn main() -> frontend_core::Result<()> {
    let mut args = std::env::args().skip(1);
    let source_home = PathBuf::from(args.next().ok_or("Pass a development settings home")?);
    let target = PathBuf::from(args.next().ok_or("Pass a NEW isolated test home")?);
    let wad = PathBuf::from(args.next().ok_or("Pass your Mii Channel WAD")?);
    if target.exists() {
        return Err("Test home must not exist yet.".into());
    }
    let mut settings: Settings = frontend_core::load_json(&source_home.join("settings.json"))?;
    let mut store = Store::open(&target)?;
    settings.fullscreen = false;
    settings.wii_controls.enabled = true;
    settings.wii_controls.bluetooth_passthrough = false;
    settings.wii_controls.ports = [
        WiiDevice::Upright,
        WiiDevice::Disconnected,
        WiiDevice::Disconnected,
        WiiDevice::Disconnected,
    ];
    settings.wii_controls.keyboard_enabled = true;
    settings.wii_controls.keyboard_motion = false;
    store.commit_settings(settings)?;
    miis::install_channel(&store.home, &wad)?;
    let profile = store
        .settings
        .profiles
        .iter()
        .find(|p| p.id == "wii-dolphin")
        .ok_or("Wii profile not installed")?;
    let game = miis::channel_game(&store.home, &profile.id)?;
    let plan = LaunchPlan::prepare(&store.home, &store.settings, profile, &game)?;
    let mut session = plan.spawn(game.title.clone())?;
    println!(
        "Mii Channel PID: {}. Home: {}. Log: {}",
        session.id(),
        store.home.display(),
        session.log_path.display()
    );
    println!("Result: {}", session.wait()?);
    println!("Miis: {:?}", miis::inspect(&store.home)?.names);
    Ok(())
}
