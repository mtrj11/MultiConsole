//! Prepare an isolated, reproducible graphics comparison without launching a game.
//! Usage: graphics_probe HOME GAME_ID high|low|fsr|clean|ultra
//! HOME must contain a COPY of settings.json, library.json and retroarch.cfg.
use frontend_core::{load_json, LaunchPlan, Library, ResolutionPreset, Settings};
use std::{env, path::PathBuf};

fn main() -> Result<(), String> {
    let args: Vec<_> = env::args().skip(1).collect();
    if args.len() != 3 || !["high", "low", "fsr", "clean", "ultra"].contains(&args[2].as_str()) {
        return Err("Usage: graphics_probe ISOLATED_HOME GAME_ID high|low|fsr|clean|ultra".into());
    }
    let home = PathBuf::from(&args[0]);
    let mut settings: Settings = load_json(&home.join("settings.json"))?;
    let library: Library = load_json(&home.join("library.json"))?;
    let game = library
        .games
        .iter()
        .find(|g| g.id == args[1])
        .ok_or("Game not in copied library")?;
    let profile = settings
        .profiles
        .iter()
        .find(|p| p.id == game.profile_id)
        .ok_or("No profile")?
        .clone();
    settings.fullscreen = true;
    let resolution = match args[2].as_str() {
        "low" => ResolutionPreset::Performance,
        "clean" => ResolutionPreset::Clean,
        "ultra" => ResolutionPreset::Ultra,
        _ => ResolutionPreset::Quality,
    };
    settings.graphics.n64 = resolution;
    settings.graphics.gamecube = resolution;
    settings.graphics.wii = resolution;
    settings.graphics.fsr_n64 = args[2] == "fsr";
    settings.graphics.fsr_gamecube = args[2] == "fsr";
    settings.graphics.fsr_wii = args[2] == "fsr";
    let plan = LaunchPlan::prepare_with_display(&home, &settings, &profile, game, Some(1440))?;
    println!(
        "{}",
        serde_json::json!({"executable": plan.executable, "args": plan.args.iter().map(|a|a.to_string_lossy()).collect::<Vec<_>>(), "working_dir": plan.working_dir, "note": plan.graphics_note})
    );
    Ok(())
}
