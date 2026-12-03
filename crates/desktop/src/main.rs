#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

mod app;
mod artwork;
mod artwork_source;
mod cartridges;
mod console_setup;
mod control_profiles;
mod controller_guide;
mod controllers;
mod gamepad_input;
mod lan_play;
mod local_play;
mod miis;
mod native_controls;
mod remote_tools;
mod thumbnails;
mod updates;
mod wii_cards;

fn main() -> eframe::Result<()> {
    if std::env::args().any(|arg| arg == "--gamepad-input-monitor") {
        if let Err(error) = gamepad_input::run() {
            let snapshot = gamepad_input::Snapshot {
                error: Some(error),
                ..Default::default()
            };
            if let Ok(json) = serde_json::to_string(&snapshot) {
                println!("{json}");
            }
        }
        return Ok(());
    }
    if std::env::args().any(|arg| arg == "--wii-input-monitor") {
        if let Err(error) = frontend_core::wii_input::run_monitor() {
            let snapshot = frontend_core::wii_input::Snapshot {
                error: Some(error),
                ..Default::default()
            };
            if let Ok(json) = serde_json::to_string(&snapshot) {
                println!("{json}");
            }
            std::process::exit(1);
        }
        return Ok(());
    }
    let home = frontend_core::default_home();
    let _ = std::fs::create_dir_all(&home);
    let _ = std::fs::write(home.join("desktop.log"), "Starting desktop renderer\n");
    let size = if std::env::args().any(|arg| arg == "--compact") {
        [900.0, 640.0]
    } else {
        [1180.0, 780.0]
    };
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_icon(
                eframe::icon_data::from_png_bytes(include_bytes!(
                    "../../../resources/multiconsole.png"
                ))
                .expect("bundled application icon"),
            )
            .with_inner_size(size)
            .with_min_inner_size([900.0, 640.0]),
        ..Default::default()
    };
    eframe::run_native(
        if cfg!(debug_assertions) || std::env::var_os("MULTICONSOLE_DEVELOPMENT").is_some() {
            "MultiConsole · Development"
        } else {
            "MultiConsole"
        },
        options,
        Box::new(|cc| {
            let _ = std::fs::write(
                frontend_core::default_home().join("desktop.log"),
                "Renderer ready; opening library\n",
            );
            Ok(Box::new(app::App::new(cc)))
        }),
    )
}
