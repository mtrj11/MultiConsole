//! Console-specific local player profiles. Physical pad inputs use SDL's common
//! controller layout, so Xbox and PlayStation labels describe the same positions.
use crate::{graphics::set_option, KeyboardControls, Result, KEY_BUTTONS, STICK_BUTTONS};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Device {
    #[default]
    Keyboard,
    Xbox,
    PlayStation,
}
impl Device {
    pub fn label(self) -> &'static str {
        match self {
            Self::Keyboard => "Keyboard",
            Self::Xbox => "Xbox controller",
            Self::PlayStation => "PlayStation controller",
        }
    }
}

/// 0 = unbound; 1..=15 = common pad buttons; 16..=25 = signed stick/trigger axes.
/// Values are validated before any config is generated.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Profile {
    pub id: String,
    pub name: String,
    pub device: Device,
    pub keyboard: KeyboardControls,
    pub pad: [u8; 24],
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Player {
    pub profile: Option<String>,
    pub controller: u8,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Console {
    pub enabled: bool,
    pub profiles: Vec<Profile>,
    pub players: [Player; 4],
    #[serde(default)]
    pub ps1_dualshock: bool,
    #[serde(default)]
    pub ps1_multitap: bool,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Controls {
    pub n64: Console,
    pub gamecube: Console,
    pub gb: Console,
    pub gbc: Console,
    pub gba: Console,
    pub ps1: Console,
    pub psp: Console,
}

pub const MAPPED_SYSTEMS: &[&str] = &["n64", "gamecube", "gb", "gbc", "gba", "ps1", "psp"];

/// Local mapping and online streaming are separate capabilities.
pub fn supported(profile: &crate::CoreProfile) -> bool {
    let crate::Backend::Libretro { core_path } = &profile.backend else {
        return false;
    };
    let core = match profile.system.as_str() {
        "n64" => "mupen64plus_next",
        "gamecube" => "dolphin",
        "gb" | "gbc" | "gba" => "mgba",
        "ps1" => "mednafen_psx_hw",
        "psp" => "ppsspp",
        _ => return false,
    };
    core_path.file_stem().is_some_and(|name| {
        name.to_string_lossy()
            .eq_ignore_ascii_case(&format!("{core}_libretro"))
    })
}

pub fn max_players(system: &str) -> usize {
    match system {
        "gb" | "gbc" | "gba" | "psp" => 1,
        "n64" | "gamecube" | "ps1" => 4,
        _ => 0,
    }
}

/// Persist a console edit atomically before replacing the active settings.
/// Saving a named layout does not also apply unfinished player-slot changes.
pub fn save_console(
    home: &std::path::Path,
    settings: &mut crate::Settings,
    system: &str,
    candidate: &Console,
    profiles_only: bool,
) -> Result<()> {
    if candidate.enabled && !profiles_only {
        candidate.validate_for_system(system)?;
    } else {
        candidate.validate()?;
    }
    let mut updated = settings.clone();
    let target = updated
        .console_controls
        .console_mut(system)
        .ok_or("This console does not support saved control profiles yet.")?;
    if profiles_only {
        target.profiles = candidate.profiles.clone();
    } else {
        *target = candidate.clone();
    }
    updated.validate()?;
    crate::save_json(&home.join("settings.json"), &updated)?;
    *settings = updated;
    Ok(())
}

pub fn actions(system: &str) -> [&'static str; 24] {
    if matches!(system, "gb" | "gbc" | "gba") {
        return [
            "A",
            "B",
            "",
            "",
            "Select",
            "Start",
            "D-pad up",
            "D-pad down",
            "D-pad left",
            "D-pad right",
            if system == "gba" { "L" } else { "" },
            if system == "gba" { "R" } else { "" },
            "",
            "",
            "",
            "",
            "",
            "",
            "",
            "",
            "",
            "",
            "",
            "",
        ];
    }
    if matches!(system, "ps1" | "psp") {
        let mut result = [
            "Circle",
            "Cross",
            "Triangle",
            "Square",
            "Select",
            "Start",
            "D-pad up",
            "D-pad down",
            "D-pad left",
            "D-pad right",
            "L1",
            "R1",
            "L2",
            "R2",
            "L3",
            "R3",
            "Left stick left",
            "Left stick right",
            "Left stick up",
            "Left stick down",
            "Right stick left",
            "Right stick right",
            "Right stick up",
            "Right stick down",
        ];
        if system == "psp" {
            result[10] = "L";
            result[11] = "R";
            result[12..16].fill("");
            result[20..24].fill("");
        }
        return result;
    }
    if system == "n64" {
        [
            "B",
            "A",
            "",
            "",
            "",
            "Start",
            "D-pad up",
            "D-pad down",
            "D-pad left",
            "D-pad right",
            "L",
            "R",
            "Z trigger",
            "",
            "",
            "",
            "Stick left",
            "Stick right",
            "Stick up",
            "Stick down",
            "C left",
            "C right",
            "C up",
            "C down",
        ]
    } else if system == "gamecube" {
        [
            "A",
            "B",
            "X",
            "Y",
            "",
            "Start",
            "D-pad up",
            "D-pad down",
            "D-pad left",
            "D-pad right",
            "",
            "Z",
            "L trigger (full press)",
            "R trigger (full press)",
            "L half-press",
            "R half-press",
            "Stick left",
            "Stick right",
            "Stick up",
            "Stick down",
            "C-stick left",
            "C-stick right",
            "C-stick up",
            "C-stick down",
        ]
    } else {
        [""; 24]
    }
}

pub fn pad_label(binding: u8, device: Device) -> &'static str {
    let ps = device == Device::PlayStation;
    match binding {
        0 => "Unbound",
        1 => {
            if ps {
                "Cross (bottom)"
            } else {
                "A (bottom)"
            }
        }
        2 => {
            if ps {
                "Circle (right)"
            } else {
                "B (right)"
            }
        }
        3 => {
            if ps {
                "Square (left)"
            } else {
                "X (left)"
            }
        }
        4 => {
            if ps {
                "Triangle (top)"
            } else {
                "Y (top)"
            }
        }
        5 => {
            if ps {
                "Share / Create"
            } else {
                "View / Back"
            }
        }
        6 => {
            if ps {
                "Options"
            } else {
                "Menu / Start"
            }
        }
        7 => "D-pad up",
        8 => "D-pad down",
        9 => "D-pad left",
        10 => "D-pad right",
        11 => {
            if ps {
                "L1"
            } else {
                "LB"
            }
        }
        12 => {
            if ps {
                "R1"
            } else {
                "RB"
            }
        }
        13 => "Left stick click",
        14 => "Right stick click",
        15 => "Guide / PS (not recommended)",
        16 => "Left stick left",
        17 => "Left stick right",
        18 => "Left stick up",
        19 => "Left stick down",
        20 => "Right stick left",
        21 => "Right stick right",
        22 => "Right stick up",
        23 => "Right stick down",
        24 => {
            if ps {
                "L2"
            } else {
                "LT"
            }
        }
        25 => {
            if ps {
                "R2"
            } else {
                "RT"
            }
        }
        _ => "Unbound",
    }
}

impl Profile {
    pub fn preset(system: &str, device: Device, keyboard: &KeyboardControls) -> Self {
        let mut keyboard = keyboard.clone();
        keyboard.enabled = true;
        let mut pad = [
            1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 24, 25, 13, 14, 16, 17, 18, 19, 20, 21, 22, 23,
        ];
        if system == "n64" {
            pad[0] = 3;
            pad[1] = 1;
            pad[12] = 25;
        }
        if matches!(system, "gb" | "gbc" | "gba" | "ps1" | "psp") {
            // RetroPad A/B/X/Y are east/south/north/west respectively.
            // N64/GameCube retain their established semantic layout above.
            pad[..4].copy_from_slice(&[2, 1, 4, 3]);
        }
        for (i, label) in actions(system).iter().enumerate() {
            if label.is_empty() {
                pad[i] = 0;
                if i < 16 {
                    keyboard.keys[i] = "nul".into();
                } else {
                    keyboard.stick_keys[i - 16] = "nul".into();
                }
            }
        }
        Self {
            id: match device {
                Device::Keyboard => "keyboard",
                Device::Xbox => "xbox",
                Device::PlayStation => "playstation",
            }
            .into(),
            name: device.label().into(),
            device,
            keyboard,
            pad,
        }
    }
    pub fn validate(&self) -> Result<()> {
        if self.id.is_empty()
            || self.id.len() > 64
            || !self
                .id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        {
            return Err("Invalid control profile ID.".into());
        }
        if self.name.trim().is_empty()
            || self.name.len() > 128
            || self.name.chars().any(char::is_control)
        {
            return Err("Give each control profile a name (up to 128 bytes).".into());
        }
        self.keyboard.validate()?;
        if self.pad.iter().any(|&b| b > 25) {
            return Err("Invalid controller button in profile.".into());
        }
        Ok(())
    }
}
impl Controls {
    pub fn console(&self, system: &str) -> Option<&Console> {
        match system {
            "n64" => Some(&self.n64),
            "gamecube" => Some(&self.gamecube),
            "gb" => Some(&self.gb),
            "gbc" => Some(&self.gbc),
            "gba" => Some(&self.gba),
            "ps1" => Some(&self.ps1),
            "psp" => Some(&self.psp),
            _ => None,
        }
    }
    pub fn console_mut(&mut self, system: &str) -> Option<&mut Console> {
        match system {
            "n64" => Some(&mut self.n64),
            "gamecube" => Some(&mut self.gamecube),
            "gb" => Some(&mut self.gb),
            "gbc" => Some(&mut self.gbc),
            "gba" => Some(&mut self.gba),
            "ps1" => Some(&mut self.ps1),
            "psp" => Some(&mut self.psp),
            _ => None,
        }
    }
    pub fn validate(&self) -> Result<()> {
        for system in MAPPED_SYSTEMS {
            self.console(system).unwrap().validate()?;
        }
        Ok(())
    }
}
impl Console {
    pub fn validate_for_system(&self, system: &str) -> Result<()> {
        self.validate_players()?;
        let limit = if system == "ps1" && !self.ps1_multitap {
            2
        } else {
            max_players(system)
        };
        if limit == 0 || self.players[limit..].iter().any(|p| p.profile.is_some()) {
            return Err(if system == "ps1" {
                "Enable Multitap for Players 3–4, and check that the game supports it.".into()
            } else {
                format!(
                    "{} supports {limit} local player(s) with this emulator.",
                    crate::system_name(system)
                )
            });
        }
        Ok(())
    }

    pub fn libretro_device(&self, system: &str, player: usize) -> u32 {
        if self.profile(player).is_none() {
            return 0;
        }
        if system == "ps1" {
            if self.ps1_dualshock {
                517
            } else {
                257
            }
        } else {
            1
        }
    }
    pub fn initialize(&mut self, system: &str, keyboard: &KeyboardControls) {
        if self.profiles.is_empty() {
            self.profiles = [Device::Keyboard, Device::Xbox, Device::PlayStation]
                .into_iter()
                .map(|d| Profile::preset(system, d, keyboard))
                .collect();
            self.players[0].profile = Some("keyboard".into());
            for (i, player) in self.players.iter_mut().enumerate() {
                player.controller = i as u8;
            }
        }
    }
    pub fn profile(&self, player: usize) -> Option<&Profile> {
        let id = self.players.get(player)?.profile.as_ref()?;
        self.profiles.iter().find(|p| &p.id == id)
    }
    pub fn validate(&self) -> Result<()> {
        if self.profiles.len() > 32 {
            return Err("Keep at most 32 profiles per console.".into());
        }
        let mut ids = HashSet::new();
        for profile in &self.profiles {
            profile.validate()?;
            if !ids.insert(&profile.id) {
                return Err("Duplicate control profile ID.".into());
            }
        }
        for player in &self.players {
            if player.controller > 3 || player.profile.as_ref().is_some_and(|id| !ids.contains(id))
            {
                return Err(
                    "Choose an existing profile and controller 1–4 for each player.".into(),
                );
            }
        }
        Ok(())
    }
    /// Validate selected local players at save/launch time, without rejecting old
    /// disabled presets or preventing a draft from being edited.
    pub fn validate_players(&self) -> Result<()> {
        self.validate()?;
        let mut devices = HashSet::new();
        let mut keys = HashSet::new();
        for i in 0..4 {
            if let Some(profile) = self.profile(i) {
                if profile.device == Device::Keyboard {
                    let player_keys: HashSet<_> = profile
                        .keyboard
                        .keys
                        .iter()
                        .chain(&profile.keyboard.stick_keys)
                        .filter(|k| k.as_str() != "nul")
                        .collect();
                    for key in player_keys {
                        if !keys.insert(key) {
                            return Err(format!("Keyboard key {key} is assigned more than once across local players. Use separate keybinds."));
                        }
                    }
                } else if !devices.insert(self.players[i].controller) {
                    return Err("Each local player needs a different controller number.".into());
                }
            }
        }
        if self.profile(0).is_none() {
            return Err("Choose a profile for Player 1.".into());
        }
        Ok(())
    }
    pub fn apply_local(&self, config: &mut String, system: &str) -> Result<()> {
        if !self.enabled {
            return Ok(());
        }
        self.validate_for_system(system)?;
        for (key, value) in [
            ("input_joypad_driver", "sdl2"),
            ("input_autodetect_enable", "false"),
            ("input_max_users", "4"),
            ("config_save_on_exit", "false"),
            ("auto_remaps_enable", "false"),
            ("input_remap_binds_enable", "false"),
            ("auto_overrides_enable", "false"),
            ("input_enable_hotkey", "f12"),
            ("input_enable_hotkey_btn", "nul"),
            ("input_enable_hotkey_axis", "nul"),
        ] {
            set_option(config, key, value);
        }
        for i in 0..4 {
            self.apply_player(config, i, "sdl2", system)?;
        }
        Ok(())
    }
    /// Host uses the existing native runtime's XInput/DirectInput drivers.
    /// Extra same-PC players are intentionally not enabled for remote sessions yet.
    pub fn apply_host(&self, config: &mut String, controller: u8, system: &str) -> Result<()> {
        if controller > 3 {
            return Err("Choose host controller 1–4.".into());
        }
        let profile = self
            .profile(0)
            .ok_or("Choose a Player 1 profile in Controls.")?;
        profile.validate()?;
        let driver = if profile.device == Device::PlayStation {
            "dinput"
        } else {
            "xinput"
        };
        set_option(config, "input_joypad_driver", driver);
        let mut host = self.clone();
        host.players[0].controller = controller;
        host.apply_player(config, 0, driver, system)
    }
    fn apply_player(
        &self,
        config: &mut String,
        player: usize,
        driver: &str,
        system: &str,
    ) -> Result<()> {
        let prefix = format!("input_player{}", player + 1);
        set_option(
            config,
            &format!("{prefix}_joypad_index"),
            &self.players[player].controller.to_string(),
        );
        set_option(config, &format!("{prefix}_analog_dpad_mode"), "0");
        let profile = self.profile(player);
        for button in KEY_BUTTONS.iter().chain(STICK_BUTTONS.iter()) {
            for suffix in ["", "_btn", "_axis", "_mbtn"] {
                set_option(config, &format!("{prefix}_{button}{suffix}"), "nul");
            }
        }
        for (i, button) in KEY_BUTTONS.iter().chain(STICK_BUTTONS.iter()).enumerate() {
            if actions(system)[i].is_empty() {
                continue;
            }
            // Saved layouts use semantic action indices, not RetroPad IDs.
            // Keep existing N64 B mappings at index 0 but send them to RetroPad
            // Y, which Mupen reads as B. RetroPad A is a C button in that core.
            let button = if system == "n64" && i == 0 {
                "y"
            } else {
                button
            };
            if let Some(profile) = profile {
                if profile.device == Device::Keyboard {
                    let key = if i < 16 {
                        &profile.keyboard.keys[i]
                    } else {
                        &profile.keyboard.stick_keys[i - 16]
                    };
                    set_option(config, &format!("{prefix}_{button}"), key);
                } else if let Some((suffix, value)) = physical_binding(profile.pad[i], driver) {
                    set_option(config, &format!("{prefix}_{button}_{suffix}"), &value);
                }
            }
        }
        Ok(())
    }
}

fn physical_binding(value: u8, driver: &str) -> Option<(&'static str, String)> {
    if value == 0 {
        return None;
    }
    let buttons = match driver {
        "dinput" => [
            "1", "2", "0", "3", "8", "9", "h0up", "h0down", "h0left", "h0right", "4", "5", "10",
            "11", "12",
        ],
        "xinput" => [
            "0", "1", "2", "3", "7", "6", "h0up", "h0down", "h0left", "h0right", "4", "5", "8",
            "9", "10",
        ],
        _ => [
            "0", "1", "2", "3", "4", "6", "11", "12", "13", "14", "9", "10", "7", "8", "5",
        ],
    };
    if value <= 15 {
        return Some(("btn", buttons[usize::from(value - 1)].into()));
    }
    let axes = if driver == "dinput" {
        ["-0", "+0", "-1", "+1", "-2", "+2", "-5", "+5", "+3", "+4"]
    } else {
        ["-0", "+0", "-1", "+1", "-2", "+2", "-3", "+3", "+4", "+5"]
    };
    axes.get(usize::from(value - 16))
        .map(|axis| ("axis", (*axis).into()))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn handhelds_clear_unused_inputs_and_enforce_one_player() {
        for system in ["gb", "gbc", "gba", "psp"] {
            let mut c = Console::default();
            c.initialize(system, &KeyboardControls::default());
            c.enabled = true;
            assert!(c.validate_for_system(system).is_ok());
            for (i, action) in actions(system).iter().enumerate() {
                if action.is_empty() {
                    assert_eq!(c.profiles[1].pad[i], 0);
                    let key = if i < 16 {
                        &c.profiles[0].keyboard.keys[i]
                    } else {
                        &c.profiles[0].keyboard.stick_keys[i - 16]
                    };
                    assert_eq!(key, "nul");
                }
            }
            c.players[1].profile = Some("xbox".into());
            assert!(c.apply_local(&mut String::new(), system).is_err());
        }
    }

    #[test]
    fn playstation_faces_and_trigger_sides_match_physical_positions() {
        for system in ["ps1", "psp"] {
            for device in ["xbox", "playstation"] {
                let mut c = Console::default();
                c.initialize(system, &KeyboardControls::default());
                c.enabled = true;
                c.players[0].profile = Some(device.into());
                let mut config = String::new();
                c.apply_local(&mut config, system).unwrap();
                for (key, value) in [
                    ("a_btn", "1"),
                    ("b_btn", "0"),
                    ("x_btn", "3"),
                    ("y_btn", "2"),
                ] {
                    assert_eq!(
                        crate::graphics::option_value(&config, &format!("input_player1_{key}")),
                        Some(value)
                    );
                }
                if system == "ps1" {
                    assert_eq!(
                        crate::graphics::option_value(&config, "input_player1_l2_axis"),
                        Some("+4")
                    );
                    assert_eq!(
                        crate::graphics::option_value(&config, "input_player1_r2_axis"),
                        Some("+5")
                    );
                }
            }
        }
    }

    #[test]
    fn new_console_defaults_preserve_old_named_profiles() {
        let mut old = Controls::default();
        old.n64.initialize("n64", &KeyboardControls::default());
        old.n64.profiles[0].name = "Miles".into();
        old.n64.profiles[0].keyboard.keys[1] = "v".into();
        let mut value = serde_json::to_value(&old).unwrap();
        for name in ["gb", "gbc", "gba", "ps1", "psp"] {
            value.as_object_mut().unwrap().remove(name);
        }
        value["n64"].as_object_mut().unwrap().remove("ps1_multitap");
        value["n64"]
            .as_object_mut()
            .unwrap()
            .remove("ps1_dualshock");
        let loaded: Controls = serde_json::from_value(value).unwrap();
        assert_eq!(loaded.n64, old.n64);
        assert!(!loaded.ps1.enabled);
        assert!(loaded.gb.profiles.is_empty());
        assert_eq!(actions("unknown"), [""; 24]);
    }
    #[test]
    fn four_players_use_independent_bindings_and_device_indices() {
        let mut c = Console::default();
        c.initialize("gamecube", &KeyboardControls::default());
        c.enabled = true;
        for (i, player) in c.players.iter_mut().enumerate() {
            player.profile = Some(if i % 2 == 0 { "xbox" } else { "playstation" }.into());
        }
        c.profiles[1].pad[0] = 4;
        let mut config = String::new();
        c.apply_local(&mut config, "gamecube").unwrap();
        assert!(config.contains("input_player1_a_btn = \"3\""));
        assert!(config.contains("input_player2_a_btn = \"0\""));
        assert!(config.contains("input_player4_joypad_index = \"3\""));
        assert!(config.contains("input_player4_r2_axis = \"+5\""));
        c.players[3].controller = 0;
        assert!(c.apply_local(&mut config, "gamecube").is_err());
    }
    #[test]
    fn disabled_settings_preserve_existing_controls_and_old_json_loads() {
        let controls: Controls = serde_json::from_str("{}").unwrap();
        let mut config = "custom = \"keep\"\n".to_owned();
        controls.n64.apply_local(&mut config, "n64").unwrap();
        assert_eq!(config, "custom = \"keep\"\n");
    }
    #[test]
    fn sharing_a_keyboard_requires_distinct_bindings_and_ids_are_validated() {
        let mut c = Console::default();
        c.initialize("n64", &KeyboardControls::default());
        c.players[1].profile = Some("keyboard".into());
        assert!(c.validate_players().is_err());
        c.players[1].profile = Some("missing".into());
        assert!(c.validate().is_err());
        c.players[1].profile = None;
        c.profiles[0].pad[0] = 255;
        assert!(c.validate().is_err());
    }
    #[test]
    fn host_profiles_map_xbox_and_playstation_without_touching_guest_ports() {
        let mut c = Console::default();
        c.initialize("n64", &KeyboardControls::default());
        for (id, driver, z) in [("xbox", "xinput", "+5"), ("playstation", "dinput", "+4")] {
            c.players[0].profile = Some(id.into());
            let mut text = String::new();
            c.apply_host(&mut text, 2, "n64").unwrap();
            assert_eq!(
                crate::graphics::option_value(&text, "input_player1_joypad_index"),
                Some("2")
            );
            assert_eq!(
                crate::graphics::option_value(&text, "input_joypad_driver"),
                Some(driver)
            );
            assert_eq!(
                crate::graphics::option_value(&text, "input_player1_l2_axis"),
                Some(z)
            );
            assert!(!text.contains("input_player2"));
        }
    }
}
