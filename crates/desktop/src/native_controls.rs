//! Standalone emulators own their controller profiles and device numbering.
//! Do not write RetroArch mappings for these backends.
use eframe::egui;
use frontend_core::{Backend, CoreProfile};

#[derive(Default)]
pub struct Manager {
    child: Option<std::process::Child>,
    pub error: Option<String>,
}
impl Manager {
    pub fn is_running(&self) -> bool {
        self.child.is_some()
    }
    pub fn poll(&mut self) {
        if let Some(child) = &mut self.child {
            match child.try_wait() {
                Ok(Some(status)) => {
                    self.child = None;
                    self.error = if status.success() {
                        None
                    } else {
                        Some(format!("The emulator setup exited with {status}. Check its required files in Emulators and try again."))
                    };
                }
                Ok(None) => {}
                Err(e) => {
                    self.error = Some(format!("Could not check the emulator setup window: {e}"))
                }
            }
        }
    }
    fn open(&mut self, profile: &CoreProfile) -> frontend_core::Result<()> {
        self.poll();
        if self.is_running() {
            return Err("Close the emulator setup window first.".into());
        }
        self.child = Some(
            settings_command(profile)?
                .spawn()
                .map_err(|e| format!("Could not open {}: {e}", profile.name))?,
        );
        self.error = None;
        Ok(())
    }
}

pub fn has_setup(system: &str) -> bool {
    matches!(
        system,
        "wiiu"
            | "ps2"
            | "ps3"
            | "ps4"
            | "ps5"
            | "vita"
            | "xbox"
            | "xbox360"
            | "xboxone"
            | "xboxseries"
    )
}

pub fn local_multiplayer(profile: &CoreProfile) -> bool {
    matches!(profile.backend, Backend::Standalone { .. })
        && matches!(
            profile.system.as_str(),
            "wiiu" | "ps2" | "ps3" | "xbox" | "xbox360"
        )
}

pub fn show(
    ui: &mut egui::Ui,
    system: &str,
    profiles: &[CoreProfile],
    running: bool,
    manager: &mut Manager,
) {
    if matches!(system, "vita" | "xboxone" | "xboxseries") {
        ui.heading(frontend_core::system_name(system));
        ui.label("Not integrated in MultiConsole yet. Controller mapping and multiplayer are unavailable here.");
        if system == "vita" {
            ui.hyperlink_to(
                "Vita3K setup and compatibility",
                "https://vita3k.org/quickstart",
            );
        }
        return;
    }
    let (name, steps, limit, url) = match system {
        "wiiu" => ("Cemu", "Open Input settings. Choose a controller slot, select the emulated Wii U controller the game needs, then choose your keyboard or gamepad and map its buttons. Save a named profile for each player.", "Local multiplayer depends on the game. Assign each player a separate controller; some games require the Wii U GamePad.", "https://wiki.cemu.info/wiki/Installation_guide"),
        "ps2" => ("PCSX2", "Open Settings → Controllers. Enable SDL, choose a controller port, then use Automatic Mapping or click a button to bind it. Save a named input profile for reuse.", "Two controller ports by default. Enable Multitap only for games that support it; our multiplayer view covers up to four players.", "https://pcsx2.net/docs/configuration/controllers/"),
        "ps3" => ("RPCS3", "Open Pads. Choose a player, select the Keyboard, XInput, DualShock 4 or DualSense handler for your device, then map buttons and save the profile. Repeat for each player.", "Local multiplayer depends on the game. Assign a different device to each player.", "https://rpcs3.net/quickstart"),
        "xbox" => ("xemu", "Open Input. Assign a keyboard or gamepad to each port, then adjust its bindings. Xbox and supported PlayStation controllers can both be used.", "Up to four controllers in games with local multiplayer. Black and White are separate Xbox buttons; check those mappings too.", "https://xemu.app/docs/controller/"),
        "xbox360" => ("Xenia", "Use Xbox/XInput controllers, or the input backend supported by your Xenia build. Controller remapping and keyboard support depend on that build; launcher profiles do not apply here.", "Up to four players where the game and emulator support local multiplayer. PlayStation controllers may need a compatible input backend.", "https://github.com/xenia-canary/xenia-canary"),
        "ps4" => ("shadPS4", "Set up controllers in the matching shadPS4 launcher or input configuration. This experimental integration launches games only; it does not edit controller settings.", "Compatibility varies by title. Multiplayer has not been verified in this launcher.", "https://github.com/shadps4-emu/shadPS4"),
        "ps5" => ("KytyPS5", "Experimental manual setup only. Configure input in the emulator; launcher control profiles do not apply.", "No PS5 games or multiplayer have been verified in MultiConsole. Check the emulator's compatibility list before setting up a game.", "https://github.com/KytyPS5/KytyPS5"),
        _ => return,
    };
    ui.heading(format!("{name} controller setup"));
    if running {
        ui.label("Close the game or leave the multiplayer session before configuring controllers.");
    }
    ui.label(steps);
    ui.label(limit);
    ui.small("These settings are saved by the emulator. Online lobbies in MultiConsole currently support N64, GameCube and Wii.");
    if manager.is_running() {
        ui.label("Emulator setup is open. Close that window before starting a game.");
    }
    if let Some(error) = &manager.error {
        ui.colored_label(egui::Color32::LIGHT_YELLOW, error);
    }
    if !matches!(system, "ps4" | "ps5") {
        let matches: Vec<_> = profiles
            .iter()
            .filter(|p| p.system == system && matches!(p.backend, Backend::Standalone { .. }))
            .collect();
        if matches.is_empty() {
            ui.label("Add this emulator from Emulators first.");
        }
        for profile in matches {
            let Backend::Standalone { executable, .. } = &profile.backend else {
                continue;
            };
            let id = egui::Id::new(("native_controls_status", &profile.id));
            if ui
                .add_enabled(
                    !running && !manager.is_running() && executable.is_file(),
                    egui::Button::new(format!("Open {}", profile.name)),
                )
                .on_disabled_hover_text(
                    "Close the running game and check the executable in Emulators.",
                )
                .clicked()
            {
                let result = manager.open(profile);
                ui.data_mut(|d| {
                    d.insert_temp(
                        id,
                        match result {
                            Ok(()) => String::new(),
                            Err(error) => error,
                        },
                    )
                });
            }
            if !executable.is_file() {
                ui.label("Not installed. Install the emulator, then choose its executable in Emulators → Edit emulator.");
            }
            if let Some(status) = ui
                .data(|d| d.get_temp::<String>(id))
                .filter(|s| !s.is_empty())
            {
                ui.label(status);
            }
        }
    }
    ui.hyperlink_to("Controller setup guide", url);
}

fn settings_command(profile: &CoreProfile) -> frontend_core::Result<std::process::Command> {
    let Backend::Standalone { executable, .. } = &profile.backend else {
        return Err("This emulator does not have a separate settings window.".into());
    };
    if !executable.is_file() {
        return Err("Emulator executable not found. Choose it in Emulators.".into());
    }
    let executable = std::fs::canonicalize(executable).map_err(|e| e.to_string())?;
    let mut command = std::process::Command::new(&executable);
    // Exactly the same working directory as game launches; no game args or shell.
    if let Some(parent) = executable.parent() {
        command.current_dir(parent);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    command
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    Ok(command)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn settings_command_resolves_relative_executable_and_never_passes_game_args() {
        let dir = tempfile::Builder::new()
            .prefix("native settings ")
            .tempdir_in(std::env::current_dir().unwrap())
            .unwrap();
        let path = dir.path().join("emulator.exe");
        std::fs::write(&path, "fixture").unwrap();
        let mut profile = frontend_core::core_presets()
            .iter()
            .find(|p| p.system == "xbox")
            .unwrap()
            .profile(dir.path());
        profile.backend = Backend::Standalone {
            executable: path
                .strip_prefix(std::env::current_dir().unwrap())
                .unwrap()
                .into(),
            args: vec!["-dvd_path".into(), "{rom}".into()],
        };
        let command = settings_command(&profile).unwrap();
        assert_eq!(command.get_program(), std::fs::canonicalize(&path).unwrap());
        assert_eq!(
            command.get_current_dir().unwrap(),
            std::fs::canonicalize(dir.path()).unwrap()
        );
        assert_eq!(command.get_args().count(), 0);
    }
}
