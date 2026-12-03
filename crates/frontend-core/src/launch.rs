use crate::{Backend, CoreProfile, Game, Result, Settings};
use std::{
    ffi::OsString,
    fs::{self, File},
    io::Write,
    path::{Path, PathBuf},
    process::{Child, Command, ExitStatus, Stdio},
};

#[derive(Debug, Clone)]
pub struct LaunchPlan {
    pub executable: PathBuf,
    pub args: Vec<OsString>,
    pub working_dir: PathBuf,
    pub save_dir: PathBuf,
    pub log_path: PathBuf,
    pub graphics_note: Option<String>,
    pub game_input_token: Option<String>,
    pub wii_input_mask: u8,
    mouse_pointer_player: Option<u8>,
    mii_home: Option<PathBuf>,
}

fn absolute_file(path: &Path, label: &str) -> Result<PathBuf> {
    if !path.is_file() {
        return Err(format!("{label} not found: {}", path.display()));
    }
    fs::canonicalize(path).map_err(|e| e.to_string())
}

fn core_supports_mouse_ir(path: &Path) -> Result<bool> {
    use std::io::Read;
    let mut file = File::open(path).map_err(|e| e.to_string())?;
    let marker = b"MULTICONSOLE_MOUSE_IR_V1";
    let mut buffer = vec![0u8; 65536 + marker.len()];
    let mut carry = 0;
    loop {
        let count = file.read(&mut buffer[carry..]).map_err(|e| e.to_string())?;
        if count == 0 {
            return Ok(false);
        }
        let end = carry + count;
        if buffer[..end].windows(marker.len()).any(|s| s == marker) {
            return Ok(true);
        }
        carry = marker.len().saturating_sub(1).min(end);
        buffer.copy_within(end - carry..end, 0);
    }
}

/// RetroArch config parser uses quoted strings; normalize Windows separators.
/// Reject characters that could inject additional config entries.
fn config_path(path: &Path) -> Result<String> {
    let text = path.to_str().ok_or("Path is not valid Unicode")?;
    let text = text
        .strip_prefix(r"\\?\")
        .unwrap_or(text)
        .replace('\\', "/");
    if text.contains(['"', '\n', '\r']) {
        return Err(
            "Paths cannot contain quotes or line breaks in RetroArch configuration.".into(),
        );
    }
    Ok(text)
}

/// Use the installed, open-source Slang implementation. Never modify its assets
/// or the user's preset. Explicit pass paths keep includes relative to each source.
fn fsr_preset(runtime: &Path, sessions: &Path) -> Result<PathBuf> {
    let shaders = runtime.join("shaders/shaders_slang/edge-smoothing/fsr/shaders");
    for name in [
        "fsr-pass0.slang",
        "fsr-pass1.slang",
        "ffx_a.h",
        "ffx_fsr1.h",
    ] {
        if !shaders.join(name).is_file() {
            return Err(format!(
                "FSR shader asset missing: {}. Install RetroArch's Slang shader pack.",
                shaders.join(name).display()
            ));
        }
    }
    let preset = format!(
        concat!(
            "shaders = 2\nshader0 = \"{}\"\nfilter_linear0 = true\n",
            "scale_type0 = viewport\nscale0 = 1.0\nwrap_mode0 = clamp_to_edge\n",
            "shader1 = \"{}\"\nfilter_linear1 = true\n",
            "scale_type1 = source\nscale1 = 1.0\nwrap_mode1 = clamp_to_edge\n",
            "parameters = \"FSR_SHARPENING;FSR_FILMGRAIN;FSR_GRAINCOLOR;FSR_GRAINPDF\"\n",
            "FSR_SHARPENING = 0.3\nFSR_FILMGRAIN = 0.0\nFSR_GRAINCOLOR = 1.0\nFSR_GRAINPDF = 0.3\n"
        ),
        config_path(&shaders.join("fsr-pass0.slang"))?,
        config_path(&shaders.join("fsr-pass1.slang"))?
    );
    let path = sessions.join("fsr1.slangp");
    crate::settings::atomic_write(&path, preset.as_bytes())?;
    Ok(path)
}

pub(crate) fn native_path(path: &Path) -> PathBuf {
    // Emulators and Windows PowerShell's path commands may reject Rust's
    // verbatim Windows prefix. Preserve UNC shares when converting it.
    #[cfg(windows)]
    if let Some(text) = path.to_str() {
        if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
            return PathBuf::from(format!(r"\\{rest}"));
        }
        if let Some(rest) = text.strip_prefix(r"\\?\") {
            return PathBuf::from(rest);
        }
    }
    path.to_owned()
}

fn read_optional_config(path: &Path) -> Result<String> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(text),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(error) => Err(format!("Cannot read {}: {error}", path.display())),
    }
}

/// Keep explicit values in the dedicated file; fill missing graphics/audio
/// options from the previously active file before replacing managed inputs.
fn fill_missing_options(primary: &str, fallback: &str) -> String {
    let mut keys: std::collections::HashSet<String> = primary
        .lines()
        .filter_map(|line| line.split_once('=').map(|(key, _)| key.trim().to_owned()))
        .collect();
    let mut text = primary.to_owned();
    if !text.ends_with('\n') {
        text.push('\n');
    }
    for line in fallback.lines() {
        if let Some((key, _)) = line.split_once('=') {
            if keys.insert(key.trim().to_owned()) {
                text.push_str(line);
                text.push('\n');
            }
        }
    }
    text
}

/// Snapshot the standard RetroArch option hierarchy without changing source files.
fn active_core_options(
    home: &Path,
    runtime: &Path,
    base: &str,
    core: &str,
    rom: &Path,
) -> Result<String> {
    let configured_path = |key: &str, fallback: PathBuf| {
        crate::graphics::option_value(base, key)
            .filter(|value| !value.is_empty() && *value != "default")
            .map(|value| {
                // RetroArch's portable configs use :/ (or :\ on Windows)
                // for paths relative to the runtime executable directory.
                if let Some(relative) = value.strip_prefix(':') {
                    return runtime.join(relative.trim_start_matches(['/', '\\']));
                }
                let path = PathBuf::from(value);
                if path.is_absolute() {
                    path
                } else {
                    runtime.join(path)
                }
            })
            .unwrap_or(fallback)
    };
    let global = configured_path("core_options_path", home.join("core-options.cfg"));
    let config_dir = configured_path("rgui_config_directory", runtime.join("config"));
    let core_dir = config_dir.join(core);
    if crate::graphics::option_value(base, "game_specific_options") != Some("false") {
        for name in [rom.file_stem(), rom.parent().and_then(Path::file_name)]
            .into_iter()
            .flatten()
        {
            let mut file = name.to_os_string();
            file.push(".opt");
            let path = core_dir.join(file);
            if path.is_file() {
                return read_optional_config(&path);
            }
        }
    }
    if crate::graphics::option_value(base, "global_core_options") != Some("true") {
        let path = core_dir.join(format!("{core}.opt"));
        if path.is_file() {
            return read_optional_config(&path);
        }
    }
    read_optional_config(&global)
}

impl LaunchPlan {
    pub fn prepare(
        home: &Path,
        settings: &Settings,
        profile: &CoreProfile,
        game: &Game,
    ) -> Result<Self> {
        Self::prepare_with_display(home, settings, profile, game, None)
    }

    pub fn prepare_with_display(
        home: &Path,
        settings: &Settings,
        profile: &CoreProfile,
        game: &Game,
        display_height: Option<u32>,
    ) -> Result<Self> {
        settings.readiness(profile)?;
        if game.system != profile.system {
            return Err("Game and core profile target different consoles.".into());
        }
        if !profile.accepts(&game.path) {
            return Err("This file type is not accepted by the selected profile.".into());
        }
        if game.id != crate::path_id(&game.system, &game.path) {
            return Err("Invalid game identifier.".into());
        }
        let rom = native_path(&absolute_file(&game.path, "Game")?);
        fs::create_dir_all(home).map_err(|e| e.to_string())?;
        let home = native_path(&fs::canonicalize(home).map_err(|e| e.to_string())?);
        let save_dir = home.join("saves").join(&game.id);
        let config_dir = home.join("sessions");
        let log_dir = home.join("logs");
        for directory in [&save_dir, &config_dir, &log_dir] {
            fs::create_dir_all(directory).map_err(|e| e.to_string())?;
        }
        let log_path = log_dir.join(format!("{}.log", game.id));
        let mut graphics_note = None;
        let mut mouse_pointer_player = None;
        let (executable, args) = match &profile.backend {
            Backend::Libretro { core_path } => {
                let mut shader = None;
                let executable = native_path(&absolute_file(&settings.retroarch, "RetroArch")?);
                let core = native_path(&absolute_file(core_path, "Core")?);
                fs::create_dir_all(&settings.firmware_dir).map_err(|e| e.to_string())?;
                let firmware = native_path(
                    &fs::canonicalize(&settings.firmware_dir).map_err(|e| e.to_string())?,
                );
                let runtime_dir = executable
                    .parent()
                    .ok_or("RetroArch has no parent directory")?;
                let base_config = home.join("retroarch.cfg");
                if !base_config.exists() {
                    // A separate persistent base configuration: RetroArch's F1 menu can save
                    // controller mappings and other preferences without modifying its install.
                    let config = format!(
                        concat!(
                            "menu_driver = \"ozone\"\nvideo_driver = \"glcore\"\n",
                            "config_save_on_exit = \"true\"\n",
                            "input_autodetect_enable = \"true\"\n",
                            "assets_directory = \"{}\"\njoypad_autoconfig_dir = \"{}\"\n",
                            "libretro_info_path = \"{}\"\n",
                            "core_options_path = \"{}\"\n"
                        ),
                        config_path(&runtime_dir.join("assets"))?,
                        config_path(&runtime_dir.join("autoconfig"))?,
                        config_path(&runtime_dir.join("info"))?,
                        config_path(&home.join("core-options.cfg"))?
                    );
                    fs::write(&base_config, config).map_err(|e| e.to_string())?;
                }
                let session_config = config_dir.join(format!("{}.cfg", game.id));
                let mut config = format!(concat!(
                    "savefile_directory = \"{}\"\nsavestate_directory = \"{}\"\n",
                    "system_directory = \"{}\"\nvideo_fullscreen = \"{}\"\n",
                    "video_windowed_fullscreen = \"true\"\n",
                    "video_window_auto_width_max = \"1280\"\nvideo_window_auto_height_max = \"960\"\n",
                    "sort_savefiles_enable = \"false\"\nsort_savestates_enable = \"false\"\n",
                    "savefiles_in_content_dir = \"false\"\nsavestates_in_content_dir = \"false\"\n",
                    "menu_show_load_core = \"false\"\n"),
                    config_path(&save_dir)?, config_path(&save_dir)?, config_path(&firmware)?, settings.fullscreen);
                let managed_wii = game.system == "wii"
                    && settings.wii_controls.enabled
                    && core.file_name().is_some_and(|name| {
                        name.to_string_lossy().starts_with("dolphin_libretro.")
                    });
                if managed_wii && rom == crate::miis::channel_path(&home) {
                    config += "input_driver = \"sdl2\"\npause_nonactive = \"false\"\n";
                }
                // RetroArch keeps the first duplicate entry within a config.
                // Emit only the effective keyboard profile, never competing keys.
                if settings.keyboard_controls.enabled
                    && !(managed_wii && settings.wii_controls.keyboard_enabled)
                {
                    config += &settings.keyboard_controls.retroarch_config()?;
                }
                let mut managed_options = None;
                if managed_wii {
                    settings.wii_controls.validate()?;
                    mouse_pointer_player = settings.wii_controls.mouse_pointer_player;
                    if mouse_pointer_player.is_some() {
                        if !core_supports_mouse_ir(&core)? {
                            return Err("This Wii module needs an update for mouse pointing with a real remote. Update Wii in Consoles, then choose Use installed Wii module if shown. You can also turn off mouse pointing in Controls → Wii.".into());
                        }
                        config.push_str(
                            "input_driver = \"sdl2\"\ninput_auto_mouse_grab = \"false\"\n",
                        );
                    }
                    let options_path = home.join("wii-controller-core-options.cfg");
                    crate::controllers::backup_dolphin_input(&save_dir)?;
                    let base_text = read_optional_config(&base_config)?;
                    let active =
                        active_core_options(&home, runtime_dir, &base_text, "dolphin-emu", &rom)?;
                    let existing =
                        fill_missing_options(&read_optional_config(&options_path)?, &active);
                    let merged = settings.wii_controls.merge_core_options(&existing)?;
                    // Library lock prevents another frontend from writing this file.
                    crate::settings::atomic_write(&options_path, merged.as_bytes())?;
                    managed_options = Some((options_path, merged));
                    config += &settings.wii_controls.retroarch_config()?;
                    if settings.wii_controls.bluetooth_passthrough {
                        // The pinned Dolphin core uses raw F12 for adapter sync.
                        // Our usual F12 RetroArch modifier would consume it.
                        crate::graphics::set_option(&mut config, "input_enable_hotkey", "f11");
                        crate::graphics::set_option(&mut config, "input_enable_hotkey_btn", "nul");
                        crate::graphics::set_option(&mut config, "input_enable_hotkey_axis", "nul");
                        crate::graphics::set_option(&mut config, "input_grab_mouse_toggle", "nul");
                    }
                }
                let preset = settings.graphics.preset(&game.system);
                if let Some(height) = preset.target_height(display_height) {
                    if let Some(core_name) = crate::graphics::core_name(profile) {
                        let mut options = match &managed_options {
                            Some((_, text)) => text.clone(),
                            None => active_core_options(
                                &home,
                                runtime_dir,
                                &read_optional_config(&base_config)?,
                                core_name,
                                &rom,
                            )?,
                        };
                        if let Some(mut note) =
                            crate::graphics::apply_resolution(&mut options, &game.system, height)
                        {
                            if preset.native_quality() {
                                crate::graphics::apply_quality(&mut options, &game.system, preset);
                                note += &format!(
                                    "; {}; post-processing shaders off.",
                                    preset
                                        .enhancement_detail(&game.system)
                                        .unwrap_or("native quality")
                                );
                                for (key, value) in [
                                    ("video_shader_enable", "false"),
                                    ("auto_shaders_enable", "false"),
                                    ("video_smooth", "true"),
                                ] {
                                    crate::graphics::set_option(&mut config, key, value);
                                }
                            } else if preset.allows_fsr()
                                && settings.graphics.fsr_enabled(&game.system)
                            {
                                let base_text = read_optional_config(&base_config)?;
                                if crate::graphics::option_value(&base_text, "video_driver")
                                    != Some("glcore")
                                {
                                    note += "; FSR skipped: select the glcore video driver in RetroArch.";
                                } else {
                                    match fsr_preset(runtime_dir, &config_dir) {
                                        Ok(path) => {
                                            let output_height = if settings.fullscreen {
                                                display_height.unwrap_or(height).min(height)
                                            } else {
                                                (display_height.unwrap_or(960).saturating_mul(3)
                                                    / 4)
                                                .clamp(240, 720)
                                                .min(height)
                                            };
                                            // A fixed source per launch; resizing does not
                                            // reconfigure the core while it is running.
                                            if output_height >= 720 {
                                                let source =
                                                    if output_height >= 1080 { 720 } else { 480 };
                                                note = crate::graphics::apply_resolution(
                                                    &mut options,
                                                    &game.system,
                                                    source,
                                                )
                                                .expect("renderer validated above");
                                                note += "; FSR 1 requested for the output viewport (lower internal resolution).";
                                                shader = Some(path);
                                                for (key, value) in [
                                                    ("video_shader_enable", "true"),
                                                    ("video_shader_delay", "0"),
                                                    ("auto_shaders_enable", "false"),
                                                ] {
                                                    crate::graphics::set_option(
                                                        &mut config,
                                                        key,
                                                        value,
                                                    );
                                                }
                                            } else {
                                                note +=
                                                    "; FSR skipped: output window is below 720p.";
                                            }
                                        }
                                        Err(error) => note += &format!("; FSR skipped: {error}"),
                                    }
                                }
                            }
                            let path = config_dir.join(format!("{}.opt", game.id));
                            crate::settings::atomic_write(&path, options.as_bytes())?;
                            managed_options = Some((path, options));
                            if !settings.fullscreen {
                                // Internal geometry can exceed the desktop. RetroArch's
                                // auto window caps are not honored by every video path.
                                // Keep rendering quality separate from the visible window.
                                let window_height =
                                    (display_height.unwrap_or(960).saturating_mul(3) / 4)
                                        .clamp(240, 720);
                                crate::graphics::set_option(
                                    &mut config,
                                    "video_window_custom_size_enable",
                                    "true",
                                );
                                // Windows otherwise enforces the core's internal
                                // geometry as the minimum window size (RA 1.22.2).
                                // config_save_on_exit=false keeps this session-only.
                                crate::graphics::set_option(
                                    &mut config,
                                    "video_window_save_positions",
                                    "true",
                                );
                                crate::graphics::set_option(
                                    &mut config,
                                    "video_windowed_position_width",
                                    &(window_height * 16 / 9).to_string(),
                                );
                                crate::graphics::set_option(
                                    &mut config,
                                    "video_windowed_position_height",
                                    &window_height.to_string(),
                                );
                            }
                            for (key, value) in [
                                ("global_core_options", "true"),
                                ("game_specific_options", "false"),
                                ("config_save_on_exit", "false"),
                            ] {
                                crate::graphics::set_option(&mut config, key, value);
                            }
                            graphics_note = Some(note);
                        } else {
                            graphics_note = Some("Resolution preset not applied: this renderer or aspect setup is unsupported. Emulator settings kept.".into());
                        }
                    } else {
                        graphics_note = Some("Resolution preset not applied: this core is unsupported. Emulator settings kept.".into());
                    }
                }
                if settings.graphics.fsr_enabled(&game.system) && graphics_note.is_none() {
                    graphics_note = Some(
                        "FSR skipped: choose a resolution preset instead of Use emulator settings."
                            .into(),
                    );
                }
                let console_controls = settings
                    .console_controls
                    .console(&game.system)
                    .filter(|c| c.enabled);
                if console_controls.is_some() && game.system == "n64" {
                    let mut options = match &managed_options {
                        Some((_, text)) => text.clone(),
                        None => active_core_options(
                            &home,
                            runtime_dir,
                            &read_optional_config(&base_config)?,
                            "Mupen64Plus-Next",
                            &rom,
                        )?,
                    };
                    crate::graphics::set_option(&mut options, "mupen64plus-alt-map", "False");
                    let path = config_dir.join(format!("{}.opt", game.id));
                    crate::settings::atomic_write(&path, options.as_bytes())?;
                    managed_options = Some((path, options));
                    crate::graphics::set_option(&mut config, "global_core_options", "true");
                    crate::graphics::set_option(&mut config, "game_specific_options", "false");
                }
                if let Some(controls) = console_controls.filter(|_| game.system == "ps1") {
                    controls.validate_for_system("ps1")?;
                    let mut options = active_core_options(
                        &home,
                        runtime_dir,
                        &read_optional_config(&base_config)?,
                        "Beetle PSX HW",
                        &rom,
                    )?;
                    for (key, value) in [
                        (
                            "beetle_psx_hw_enable_multitap_port1",
                            if controls.ps1_multitap {
                                "enabled"
                            } else {
                                "disabled"
                            },
                        ),
                        ("beetle_psx_hw_enable_multitap_port2", "disabled"),
                        ("beetle_psx_hw_analog_toggle", "enabled"),
                    ] {
                        crate::graphics::set_option(&mut options, key, value);
                    }
                    let path = config_dir.join(format!("{}.opt", game.id));
                    crate::settings::atomic_write(&path, options.as_bytes())?;
                    managed_options = Some((path, options));
                    crate::graphics::set_option(&mut config, "global_core_options", "true");
                    crate::graphics::set_option(&mut config, "game_specific_options", "false");
                }
                if let Some((path, _)) = managed_options {
                    crate::graphics::set_option(
                        &mut config,
                        "core_options_path",
                        &config_path(&path)?,
                    );
                }
                if let Some(controls) = console_controls {
                    if !crate::control_profiles::supported(profile) {
                        return Err("Saved controls do not support this emulator. Choose the recommended emulator in Emulators, or turn off saved profiles in Controls.".into());
                    }
                    controls.apply_local(&mut config, &game.system)?;
                }
                fs::write(&session_config, config).map_err(|e| e.to_string())?;
                let mut args = vec![
                    "--verbose".into(),
                    "--config".into(),
                    base_config.into_os_string(),
                    "--appendconfig".into(),
                    session_config.into_os_string(),
                    "--libretro".into(),
                    core.into_os_string(),
                ];
                if managed_wii && !settings.wii_controls.bluetooth_passthrough {
                    // input_libretro_device_pN is parsed only in .rmp files.
                    // Explicit CLI overrides reach retro_set_controller_port_device
                    // even when automatic remaps are disabled for managed controls.
                    for (port, device) in settings.wii_controls.ports.iter().enumerate() {
                        args.push("--device".into());
                        args.push(format!("{}:{}", port + 1, device.libretro_id()).into());
                    }
                }
                if let Some(controls) = console_controls {
                    for i in 0..4 {
                        args.push("--device".into());
                        args.push(
                            format!("{}:{}", i + 1, controls.libretro_device(&game.system, i))
                                .into(),
                        );
                    }
                    // Beetle exposes extra ports when a multitap is enabled. Explicitly
                    // disconnect those outside our four-player layout; don't inherit defaults.
                    if game.system == "ps1" {
                        for port in 5..=8 {
                            args.extend(["--device".into(), format!("{port}:0").into()]);
                        }
                    }
                }
                args.push(rom.into_os_string());
                if let Some(path) = shader {
                    args.push("--set-shader".into());
                    args.push(path.into_os_string());
                }
                (executable, args)
            }
            Backend::Standalone { executable, args } => {
                let executable = native_path(&absolute_file(executable, "Emulator")?);
                let rom = rom.to_str().ok_or("Game path is not Unicode")?;
                let args = args
                    .iter()
                    .map(|arg| OsString::from(arg.replace("{rom}", rom)))
                    .collect();
                (executable, args)
            }
        };
        let working_dir = executable
            .parent()
            .ok_or("Emulator has no parent directory")?
            .to_owned();
        Ok(Self {
            executable,
            args,
            working_dir,
            save_dir,
            log_path,
            graphics_note,
            game_input_token: None,
            wii_input_mask: 0,
            mouse_pointer_player,
            mii_home: (game.system == "wii" && matches!(&profile.backend, Backend::Libretro { core_path } if core_path.file_name().is_some_and(|n| n.to_string_lossy().starts_with("dolphin_libretro."))))
                .then_some(home),
        })
    }

    pub fn command(&self) -> Command {
        let mut command = Command::new(&self.executable);
        command.args(&self.args).current_dir(&self.working_dir);
        command.env_remove("MULTICONSOLE_GAME_INPUT_PIPE");
        command.env_remove("MULTICONSOLE_WII_MASK");
        command.env_remove("MULTICONSOLE_MOUSE_IR_PLAYER");
        if self.game_input_token.is_none() {
            if let Some(player) = self.mouse_pointer_player {
                command.env("MULTICONSOLE_MOUSE_IR_PLAYER", player.to_string());
            }
        }
        if let Some(token) = &self.game_input_token {
            command.env("MULTICONSOLE_GAME_INPUT_PIPE", token);
            if self.wii_input_mask != 0 {
                command.env("MULTICONSOLE_WII_MASK", self.wii_input_mask.to_string());
            }
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x08000000); // CREATE_NO_WINDOW: no console flash; GUI still opens.
        }
        command
    }

    pub fn spawn(&self, title: String) -> Result<Session> {
        if self.game_input_token.is_some() {
            let home = self
                .executable
                .parent()
                .and_then(Path::parent)
                .and_then(Path::parent)
                .ok_or("Invalid game-only runtime location")?;
            crate::remote_play::verify_game_only(home)?;
        }
        // Keep the previous run for restart diagnosis instead of silently truncating it.
        if self.log_path.is_file() {
            let previous = self.log_path.with_extension("previous.log");
            fs::copy(&self.log_path, previous).map_err(|e| e.to_string())?;
        }
        let mut log = File::create(&self.log_path).map_err(|e| e.to_string())?;
        writeln!(
            log,
            "[MultiConsole] Launch at UNIX {}. LAN session: {}",
            crate::now_seconds(),
            self.game_input_token.is_some()
        )
        .map_err(|e| e.to_string())?;
        let stderr = log.try_clone().map_err(|e| e.to_string())?;
        let miis = self
            .mii_home
            .as_ref()
            .map(|home| crate::miis::Lease::begin(home, &self.save_dir, &self.executable))
            .transpose()?
            .flatten();
        let spawned = self
            .command()
            .stdin(Stdio::null())
            .stdout(log)
            .stderr(stderr)
            .spawn();
        let mut child = match spawned {
            Ok(child) => child,
            Err(error) => {
                if let Some(miis) = miis {
                    miis.abort()?;
                }
                return Err(format!(
                    "Could not start {}: {error}",
                    self.executable.display()
                ));
            }
        };
        let mut game_creation_time = None;
        if self.game_input_token.is_some() && matches!(child.try_wait(), Ok(None)) {
            game_creation_time = crate::remote_play::game_creation_time(child.id()).ok();
            if !matches!(child.try_wait(), Ok(None)) {
                game_creation_time = None;
            }
        }
        let mut session = Session {
            child,
            title,
            log_path: self.log_path.clone(),
            game_input_token: self.game_input_token.clone(),
            game_creation_time,
            miis,
            warning: None,
        };
        session.track_miis();
        Ok(session)
    }
}

pub struct Session {
    child: Child,
    pub title: String,
    pub log_path: PathBuf,
    pub game_input_token: Option<String>,
    pub game_creation_time: Option<String>,
    miis: Option<crate::miis::Lease>,
    pub warning: Option<String>,
}

impl Session {
    fn track_miis(&mut self) {
        // Always retain the child even if recovery metadata can't be saved.
        self.warning = self
            .miis
            .as_ref()
            .and_then(|miis| miis.started(self.child.id()).err());
    }
    pub fn poll(&mut self) -> Result<Option<ExitStatus>> {
        let status = self.child.try_wait().map_err(|e| e.to_string())?;
        if status.is_some() {
            if let Some(miis) = &self.miis {
                miis.finish()?;
            }
            self.miis = None;
        }
        Ok(status)
    }
    pub fn wait(&mut self) -> Result<ExitStatus> {
        let status = self.child.wait().map_err(|e| e.to_string())?;
        if let Some(miis) = &self.miis {
            miis.finish()?;
        }
        self.miis = None;
        Ok(status)
    }
    pub fn id(&self) -> u32 {
        self.child.id()
    }
}

// Deliberately do not kill the emulator when the frontend closes. Normal emulator
// exit flushes saves; a forced process kill can lose game progress.

#[cfg(all(test, windows))]
mod mii_lifecycle_tests {
    use super::*;
    #[test]
    fn failed_mii_recording_keeps_the_live_child_tracked() {
        use std::os::windows::process::CommandExt;
        let home = tempfile::tempdir().unwrap();
        fs::create_dir(home.path().join("wii-miis")).unwrap();
        fs::write(home.path().join("wii-miis/enabled"), b"1").unwrap();
        let lease = crate::miis::Lease::begin(
            home.path(),
            &home.path().join("saves/0123456789abcdef"),
            Path::new("powershell.exe"),
        )
        .unwrap();
        let journal = home.path().join("wii-miis/session.json");
        let record = fs::read(&journal).unwrap();
        fs::remove_file(&journal).unwrap();
        fs::create_dir(&journal).unwrap();
        let child = Command::new("powershell.exe")
            .creation_flags(0x08000000)
            .args(["-NoProfile", "-Command", "Start-Sleep -Seconds 30"])
            .spawn()
            .unwrap();
        let id = child.id();
        let mut session = Session {
            child,
            title: "Mii lifecycle test".into(),
            log_path: home.path().join("test.log"),
            game_input_token: None,
            game_creation_time: None,
            miis: lease,
            warning: None,
        };
        session.track_miis();
        assert!(session.warning.is_some());
        assert_eq!(session.id(), id);
        assert!(session.poll().unwrap().is_none());
        assert!(crate::miis::inspect(home.path()).is_err());
        fs::remove_dir(&journal).unwrap();
        fs::write(journal, record).unwrap();
        session.child.kill().unwrap();
        session.wait().unwrap();
    }
}
