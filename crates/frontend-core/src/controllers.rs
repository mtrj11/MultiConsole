//! Keyboard and Wii input settings translated to RetroArch and Dolphin.
use crate::Result;
use serde::{Deserialize, Serialize};
use std::{fs, io::Write, path::Path};

/// Dolphin may rewrite input INIs when managed settings are enabled. Keep the
/// first original atomically, beside it, without following links outside saves.
pub(crate) fn backup_dolphin_input(savedir: &Path) -> Result<()> {
    // Current core uses User/Config; retain known older layouts. Inspect only
    // these folders instead of traversing an entire NAND/cache tree.
    for relative in [
        "User/Config",
        "dolphin-emu/User/Config",
        "dolphin-emu/Config",
    ] {
        let mut folder = savedir.to_owned();
        let mut safe = true;
        for component in Path::new(relative).components() {
            folder.push(component);
            match fs::symlink_metadata(&folder) {
                Ok(meta) if meta.is_dir() && !meta.file_type().is_symlink() => {}
                Ok(_) => {
                    safe = false;
                    break;
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    safe = false;
                    break;
                }
                Err(e) => return Err(format!("Cannot inspect controller folder: {e}")),
            }
        }
        if !safe {
            continue;
        }
        for name in ["WiimoteNew.ini", "GCPadNew.ini", "GCPad.ini"] {
            let path = folder.join(name);
            match fs::symlink_metadata(&path) {
                Ok(meta) if meta.is_file() && !meta.file_type().is_symlink() => {}
                Ok(_) => continue,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                Err(e) => return Err(format!("Cannot inspect controller settings: {e}")),
            }
            let backup = path.with_extension("ini.before-multiconsole");
            if fs::symlink_metadata(&backup).is_ok() {
                continue;
            }
            let mut temp = tempfile::NamedTempFile::new_in(&folder).map_err(|e| e.to_string())?;
            temp.write_all(&fs::read(&path).map_err(|e| e.to_string())?)
                .map_err(|e| e.to_string())?;
            temp.as_file().sync_all().map_err(|e| e.to_string())?;
            temp.persist_noclobber(&backup)
                .map_err(|e| format!("Cannot preserve {}: {e}", path.display()))?;
        }
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WiiDevice {
    Disconnected,
    RealRemote,
    Upright,
    Sideways,
    Nunchuk,
    Classic,
    MotionPlusNunchuk,
    GameCube,
}
impl WiiDevice {
    pub const ALL: [Self; 8] = [
        Self::Disconnected,
        Self::RealRemote,
        Self::Upright,
        Self::Sideways,
        Self::Nunchuk,
        Self::Classic,
        Self::MotionPlusNunchuk,
        Self::GameCube,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::Disconnected => "Disconnected",
            Self::RealRemote => "Real Wii Remote",
            Self::Upright => "Emulated Wii Remote",
            Self::Sideways => "Emulated Wii Remote (sideways)",
            Self::Nunchuk => "Emulated Remote + Nunchuk",
            Self::Classic => "Emulated Classic Controller",
            Self::MotionPlusNunchuk => "Emulated MotionPlus + Nunchuk",
            Self::GameCube => "GameCube controller",
        }
    }
    pub fn libretro_id(self) -> u32 {
        match self {
            Self::Disconnected => 0,
            Self::RealRemote => 1536,
            Self::Upright => 1,
            Self::Sideways => 513,
            Self::Nunchuk => 769,
            Self::Classic => 1025,
            Self::MotionPlusNunchuk => 2305,
            Self::GameCube => 1537,
        }
    }

    pub fn supports_motion(self) -> bool {
        matches!(
            self,
            Self::Upright | Self::Sideways | Self::Nunchuk | Self::MotionPlusNunchuk
        )
    }
}

pub const KEY_BUTTONS: [&str; 16] = [
    "a", "b", "x", "y", "select", "start", "up", "down", "left", "right", "l", "r", "l2", "r2",
    "l3", "r3",
];

pub const STICK_BUTTONS: [&str; 8] = [
    "l_x_minus",
    "l_x_plus",
    "l_y_minus",
    "l_y_plus",
    "r_x_minus",
    "r_x_plus",
    "r_y_minus",
    "r_y_plus",
];

fn default_stick_keys() -> [String; 8] {
    ["j", "l", "i", "k", "4", "6", "8", "5"].map(String::from)
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct KeyboardControls {
    pub enabled: bool,
    pub keys: [String; 16],
    pub stick_keys: [String; 8],
}

impl Default for KeyboardControls {
    fn default() -> Self {
        Self {
            enabled: false,
            keys: WiiControls::default().keys,
            stick_keys: default_stick_keys(),
        }
    }
}

impl KeyboardControls {
    pub fn validate(&self) -> Result<()> {
        WiiControls {
            keys: self.keys.clone(),
            stick_keys: self.stick_keys.clone(),
            ..Default::default()
        }
        .validate()
    }

    pub fn retroarch_config(&self) -> Result<String> {
        self.validate()?;
        let mut text = String::from("config_save_on_exit = \"false\"\nauto_remaps_enable = \"false\"\ninput_remap_binds_enable = \"false\"\ninput_enable_hotkey = \"f12\"\ninput_enable_hotkey_btn = \"nul\"\ninput_enable_hotkey_axis = \"nul\"\n");
        for (button, key) in KEY_BUTTONS
            .iter()
            .chain(STICK_BUTTONS.iter())
            .zip(self.keys.iter().chain(self.stick_keys.iter()))
        {
            text += &format!("input_player1_{button} = \"{key}\"\n");
        }
        Ok(text)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct WiiControls {
    pub enabled: bool,
    /// Opt-in access to a dedicated USB Bluetooth adapter through Dolphin.
    /// Driver installation is deliberately outside the frontend.
    pub bluetooth_passthrough: bool,
    pub ports: [WiiDevice; 4],
    pub continuous_scan: bool,
    pub sensor_bar_top: bool,
    /// One-based real Wii Remote player whose camera is replaced by the mouse.
    pub mouse_pointer_player: Option<u8>,
    /// 0 = relative right stick, 1 = absolute right stick, 2 = mouse.
    pub pointer_mode: u8,
    pub pointer_offset: i16,
    pub pointer_yaw: u8,
    pub pointer_pitch: u8,
    pub deadzone_percent: u8,
    pub keyboard_enabled: bool,
    /// Split right-stick controls into pointer (hold L3) and swing (release L3).
    pub keyboard_motion: bool,
    pub keys: [String; 16],
    pub stick_keys: [String; 8],
}
impl Default for WiiControls {
    fn default() -> Self {
        Self {
            enabled: false,
            bluetooth_passthrough: false,
            ports: [
                WiiDevice::RealRemote,
                WiiDevice::Disconnected,
                WiiDevice::Disconnected,
                WiiDevice::Disconnected,
            ],
            continuous_scan: true,
            sensor_bar_top: false,
            mouse_pointer_player: None,
            pointer_mode: 2,
            pointer_offset: 0,
            pointer_yaw: 25,
            pointer_pitch: 25,
            deadzone_percent: 15,
            keyboard_enabled: false,
            keyboard_motion: false,
            stick_keys: default_stick_keys(),
            keys: [
                "x", "z", "s", "a", "rshift", "enter", "up", "down", "left", "right", "q", "w",
                "e", "r", "t", "y",
            ]
            .map(String::from),
        }
    }
}
impl WiiControls {
    pub fn normalize_mouse_pointer(&mut self) {
        if self.bluetooth_passthrough
            || self.mouse_pointer_player.is_some_and(|p| {
                !(1..=4).contains(&p)
                    || self.ports[usize::from(p.saturating_sub(1)).min(3)] != WiiDevice::RealRemote
            })
        {
            self.mouse_pointer_player = None;
        }
    }
    /// Preserve mapping/calibration preferences while selecting real multiplayer
    /// slots. No Bluetooth changes occur until Dolphin scans during a game.
    pub fn enable_real_remotes(&mut self, players: usize) -> Result<()> {
        if !(1..=4).contains(&players) {
            return Err("Select one to four Wii Remotes.".into());
        }
        self.enabled = true;
        self.bluetooth_passthrough = false;
        self.continuous_scan = true;
        self.keyboard_enabled = false;
        self.keyboard_motion = false;
        self.ports = std::array::from_fn(|i| {
            if i < players {
                WiiDevice::RealRemote
            } else {
                WiiDevice::Disconnected
            }
        });
        if self
            .mouse_pointer_player
            .is_some_and(|p| usize::from(p) > players)
        {
            self.mouse_pointer_player = None;
        }
        Ok(())
    }

    pub fn enable_bluetooth_passthrough(&mut self) {
        self.mouse_pointer_player = None;
        self.enabled = true;
        self.bluetooth_passthrough = true;
        self.continuous_scan = false;
        self.keyboard_enabled = false;
        self.keyboard_motion = false;
        self.ports = [WiiDevice::RealRemote; 4];
    }

    pub fn keyboard_preset() -> Self {
        Self {
            enabled: true,
            ports: [
                WiiDevice::Upright,
                WiiDevice::Disconnected,
                WiiDevice::Disconnected,
                WiiDevice::Disconnected,
            ],
            keyboard_enabled: true,
            keyboard_motion: true,
            pointer_mode: 0,
            ..Default::default()
        }
    }

    pub fn validate(&self) -> Result<()> {
        if let Some(player) = self.mouse_pointer_player {
            if self.bluetooth_passthrough
                || !(1..=4).contains(&player)
                || self.ports[usize::from(player.saturating_sub(1)).min(3)] != WiiDevice::RealRemote
            {
                return Err(
                    "Mouse pointing needs a Real Wii Remote slot with Standard Bluetooth.".into(),
                );
            }
        }
        if self.bluetooth_passthrough
            && (self.keyboard_enabled
                || self.keyboard_motion
                || self
                    .ports
                    .iter()
                    .any(|port| !matches!(port, WiiDevice::RealRemote | WiiDevice::Disconnected)))
        {
            return Err("Bluetooth passthrough uses physical Wii Remotes only. Select the passthrough preset to turn off keyboard and emulated Wii controllers.".into());
        }
        if self.keyboard_motion
            && (!self.keyboard_enabled
                || self.pointer_mode != 0
                || !self.ports[0].supports_motion())
        {
            return Err("Keyboard motion needs Wii keyboard bindings and relative right-stick pointer mode. Use the Keyboard + motion preset.".into());
        }
        if self.pointer_mode > 2
            || !(-50..=50).contains(&self.pointer_offset)
            || self.pointer_yaw > 100
            || self.pointer_pitch > 100
            || self.deadzone_percent > 50
        {
            return Err("Controller calibration is outside its supported range.".into());
        }
        for key in self.keys.iter().chain(self.stick_keys.iter()) {
            if !(key.len() == 1
                && key
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit()))
                && ![
                    "up", "down", "left", "right", "enter", "space", "tab", "lshift", "rshift",
                    "lctrl", "rctrl", "lalt", "ralt", "nul",
                ]
                .contains(&key.as_str())
            {
                return Err(format!("Invalid keyboard binding: {key}. Use a lowercase letter, digit, arrow name, enter, space, tab, modifier, or nul."));
            }
        }
        Ok(())
    }
    pub fn retroarch_config(&self) -> Result<String> {
        self.validate()?;
        let mut text = String::from("config_save_on_exit = \"false\"\nglobal_core_options = \"true\"\ngame_specific_options = \"false\"\nauto_remaps_enable = \"false\"\ninput_remap_binds_enable = \"false\"\n");
        // Port device IDs belong to remap files, not ordinary RetroArch cfgs.
        // LaunchPlan passes supported --device PORT:ID overrides instead.
        text += &format!(
            "input_analog_deadzone = \"{:.2}\"\n",
            f32::from(self.deadzone_percent) / 100.0
        );
        if self.keyboard_enabled {
            // Keep gameplay bindings from also resetting/pausing the emulator.
            // F12 is deliberately outside the accepted gameplay key set.
            text += &KeyboardControls {
                enabled: true,
                keys: self.keys.clone(),
                stick_keys: self.stick_keys.clone(),
            }
            .retroarch_config()?;
        }
        Ok(text)
    }
    /// Replace only managed controller options; preserve graphics/audio options.
    pub fn merge_core_options(&self, existing: &str) -> Result<String> {
        self.validate()?;
        let mut values = vec![
            ("dolphin_ir_passthrough", "disabled".into()),
            (
                "dolphin_bluetooth_passthrough",
                if self.bluetooth_passthrough {
                    "enabled"
                } else {
                    "disabled"
                }
                .into(),
            ),
            ("dolphin_save_load_settings", "disabled".into()),
            ("dolphin_alt_gc_ports_on_wii", "disabled".into()),
            ("dolphin_wiimote_default_device", "frontend".into()),
            (
                "dolphin_wiimote_continuous_scanning",
                if self.continuous_scan && !self.bluetooth_passthrough {
                    "enabled"
                } else {
                    "disabled"
                }
                .into(),
            ),
            (
                "dolphin_sensor_bar_position",
                u8::from(self.sensor_bar_top).to_string(),
            ),
            ("dolphin_ir_mode", self.pointer_mode.to_string()),
            ("dolphin_ir_offset", self.pointer_offset.to_string()),
            ("dolphin_ir_yaw", self.pointer_yaw.to_string()),
            ("dolphin_ir_pitch", self.pointer_pitch.to_string()),
        ];
        // Emit both states so disabling motion cannot leave its old gates active.
        // L3 gates pointer input; None makes swing use the inverse of that gate.
        values.extend([
            ("dolphin_hotkey_upright_toggle", "Disabled".into()),
            (
                "dolphin_ir_modifier",
                if self.keyboard_motion { "L3" } else { "None" }.into(),
            ),
            (
                "dolphin_swing_modifier",
                if self.keyboard_motion {
                    "None"
                } else {
                    "Disabled"
                }
                .into(),
            ),
            (
                "dolphin_hotkey_sideways_toggle",
                if self.keyboard_motion {
                    "Disabled"
                } else {
                    "L3"
                }
                .into(),
            ),
        ]);
        let mut text = String::new();
        for line in existing.lines() {
            let key = line.split_once('=').map(|(key, _)| key.trim());
            if !values.iter().any(|(managed, _)| Some(*managed) == key) {
                text += line;
                text.push('\n');
            }
        }
        for (key, value) in values {
            text += &format!("{key} = \"{value}\"\n");
        }
        Ok(text)
    }
}
