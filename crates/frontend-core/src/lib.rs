//! Configuration, game library, and emulator process adapters. No GUI dependency.
mod archive_import;
mod console_detection;
pub mod console_install;
pub mod control_profiles;
mod controllers;
mod graphics;
pub mod guest_keyboard;
mod launch;
mod library;
pub mod miis;
pub mod multiplayer;
mod presets;
mod remote_compat;
pub mod remote_play;
mod settings;
mod stream_profile;
pub mod tailscale;
mod thumbnail_scan_cache;
pub mod updates;
mod wii_helper;
pub mod wii_input;
pub mod wii_stream;

pub use archive_import::{
    prepare_game_files, prepare_zip_import, prepare_zip_import_controlled, scan_thumbnail_bytes,
    ImportControl, PreparedZipImport,
};
pub use archive_import::{
    prepare_zip_import as prepare_archive_import,
    prepare_zip_import_controlled as prepare_archive_import_controlled,
    PreparedZipImport as PreparedArchiveImport,
};
pub use console_detection::{artwork_disc_id, detect_console};
pub use controllers::{KeyboardControls, WiiControls, WiiDevice, KEY_BUTTONS, STICK_BUTTONS};
pub use graphics::{GraphicsSettings, ResolutionPreset};
pub use launch::{LaunchPlan, Session};
pub use library::{import_paths, Collection, Game, ImportResult, Library};
pub use presets::{core_presets, supported_system, CorePreset};
pub use settings::{default_home, load_json, save_json, Backend, CoreProfile, Settings, Store};
pub use thumbnail_scan_cache::ThumbnailScanCache;

pub type Result<T> = std::result::Result<T, String>;

pub fn now_seconds() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

pub fn system_name(id: &str) -> &str {
    emulator_core::system(id).map_or(id, |system| system.name)
}

/// Stable path identity; this is an identifier, not a cryptographic checksum.
pub fn path_id(system: &str, path: &std::path::Path) -> String {
    let text = format!("{system}:{}", path.to_string_lossy());
    #[cfg(windows)]
    let text = text.to_lowercase();
    let hash = text
        .as_bytes()
        .iter()
        .fold(0xcbf29ce484222325u64, |hash, b| {
            (hash ^ u64::from(*b)).wrapping_mul(0x100000001b3)
        });
    format!("{hash:016x}")
}
