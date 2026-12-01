use crate::{Backend, CoreProfile};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResolutionPreset {
    #[default]
    Auto,
    Performance,
    Balanced,
    Quality,
    Clean,
    Ultra,
    EmulatorDefault,
}

impl ResolutionPreset {
    pub const ALL: [Self; 7] = [
        Self::Auto,
        Self::Performance,
        Self::Balanced,
        Self::Quality,
        Self::Clean,
        Self::Ultra,
        Self::EmulatorDefault,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto (up to 1440p)",
            Self::Performance => "Performance (720p)",
            Self::Balanced => "Balanced (1080p)",
            Self::Quality => "Quality (1440p)",
            Self::Clean => "Clean (1440p + anti-aliasing)",
            Self::Ultra => "Ultra (4K + anti-aliasing)",
            Self::EmulatorDefault => "Use emulator settings",
        }
    }

    pub fn native_quality(self) -> bool {
        matches!(self, Self::Clean | Self::Ultra)
    }

    pub fn allows_fsr(self) -> bool {
        !self.native_quality() && self != Self::EmulatorDefault
    }

    pub fn enhancement_detail(self, system: &str) -> Option<&'static str> {
        match (self, system) {
            (Self::Clean, "n64") => Some("1440p / 2× MSAA"),
            (Self::Ultra, "n64") => Some("2160p / 4× MSAA"),
            (Self::Clean, "gamecube" | "wii") => Some("1440p / 2× MSAA / 16× AF"),
            (Self::Ultra, "gamecube" | "wii") => Some("2160p / 4× MSAA / 16× AF"),
            _ => None,
        }
    }

    /// Display height is physical pixels, not DPI-scaled UI points. Unknown
    /// displays (including CLI launches) use the conservative 720p target.
    pub fn target_height(self, display_height: Option<u32>) -> Option<u32> {
        match self {
            Self::Auto => Some(match display_height.unwrap_or(720) {
                0..=1079 => 720,
                1080..=1439 => 1080,
                _ => 1440,
            }),
            Self::Performance => Some(720),
            Self::Balanced => Some(1080),
            Self::Quality | Self::Clean => Some(1440),
            Self::Ultra => Some(2160),
            Self::EmulatorDefault => None,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GraphicsSettings {
    pub n64: ResolutionPreset,
    pub gamecube: ResolutionPreset,
    pub wii: ResolutionPreset,
    pub fsr_n64: bool,
    pub fsr_gamecube: bool,
    pub fsr_wii: bool,
}

impl GraphicsSettings {
    pub fn fsr_enabled(&self, system: &str) -> bool {
        match system {
            "n64" => self.fsr_n64,
            "gamecube" => self.fsr_gamecube,
            "wii" => self.fsr_wii,
            _ => false,
        }
    }

    pub fn preset(&self, system: &str) -> ResolutionPreset {
        match system {
            "n64" => self.n64,
            "gamecube" => self.gamecube,
            "wii" => self.wii,
            _ => ResolutionPreset::EmulatorDefault,
        }
    }
}

pub(crate) fn core_name(profile: &CoreProfile) -> Option<&'static str> {
    let Backend::Libretro { core_path } = &profile.backend else {
        return None;
    };
    let stem = core_path.file_stem()?.to_str()?;
    match profile.system.as_str() {
        "n64" if stem.eq_ignore_ascii_case("mupen64plus_next_libretro") => Some("Mupen64Plus-Next"),
        "gamecube" | "wii" if stem.eq_ignore_ascii_case("dolphin_libretro") => Some("dolphin-emu"),
        _ => None,
    }
}

pub(crate) fn option_value<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    text.lines()
        .filter_map(|line| line.split_once('='))
        .find(|(key, _)| key.trim() == name)
        .map(|(_, value)| value.trim().trim_matches('"'))
}

/// Replace every duplicate managed key; RetroArch uses the first occurrence.
pub(crate) fn set_option(text: &mut String, key: &str, value: &str) {
    let mut updated = String::new();
    for line in text.lines() {
        if !line.split_once('=').is_some_and(|(k, _)| k.trim() == key) {
            updated.push_str(line);
            updated.push('\n');
        }
    }
    updated.push_str(&format!("{key} = \"{value}\"\n"));
    *text = updated;
}

/// Returns None when the active renderer cannot honor our resolution controls.
/// Never switches a user's renderer, aspect ratio, timing, or compatibility hacks.
pub(crate) fn apply_resolution(options: &mut String, system: &str, height: u32) -> Option<String> {
    if system == "n64" {
        let renderer = option_value(options, "mupen64plus-rdp-plugin").unwrap_or("gliden64");
        if renderer != "gliden64" {
            return None;
        }
        if option_value(options, "mupen64plus-aspect").is_some_and(|v| v != "4:3") {
            let wide = option_value(options, "mupen64plus-169screensize").unwrap_or("960x540");
            let standard_wide = wide
                .split_once('x')
                .and_then(|(w, h)| Some((w.parse::<u64>().ok()?, h.parse::<u64>().ok()?)))
                .is_some_and(|(w, h)| w > 0 && h > 0 && w.checked_mul(9) == h.checked_mul(16));
            // Adjusted widescreen derives its aspect from these dimensions.
            // Do not silently turn an ultrawide setup into 16:9.
            if !standard_wide {
                return None;
            }
        }
        let (standard, wide) = match height {
            480 => ("640x480", "960x540"),
            720 => ("960x720", "1280x720"),
            1080 => ("1440x1080", "1920x1080"),
            2160 => ("2880x2160", "3840x2160"),
            _ => ("1920x1440", "2560x1440"),
        };
        set_option(options, "mupen64plus-43screensize", standard);
        set_option(options, "mupen64plus-169screensize", wide);
        set_option(options, "mupen64plus-EnableNativeResFactor", "0");
        Some(if height == 480 {
            "N64: 480p (4:3) / 540p (16:9), aspect ratio preserved".into()
        } else {
            format!("N64: {height}p target (aspect ratio preserved)")
        })
    } else {
        if option_value(options, "dolphin_renderer").is_some_and(|v| v != "Hardware") {
            return None;
        }
        let scale = match height {
            480 => "1",
            720 => "2",
            1080 => "3",
            2160 => "6",
            _ => "4",
        };
        set_option(options, "dolphin_efb_scale", scale);
        Some(format!(
            "{}: {scale}x native ({height}p target)",
            crate::system_name(system)
        ))
    }
}

/// Called only after the renderer/aspect guards in apply_resolution succeed.
/// These overrides live in the launch snapshot, never the source core options.
pub(crate) fn apply_quality(options: &mut String, system: &str, preset: ResolutionPreset) {
    let ultra = preset == ResolutionPreset::Ultra;
    if !preset.native_quality() {
        return;
    }
    if system == "n64" {
        set_option(
            options,
            "mupen64plus-MultiSampling",
            if ultra { "4" } else { "2" },
        );
        set_option(options, "mupen64plus-FXAA", "0");
    } else if matches!(system, "gamecube" | "wii") {
        // Dolphin uses enum indices, not literal sample/anisotropy counts.
        set_option(
            options,
            "dolphin_anti_aliasing",
            if ultra { "2" } else { "1" },
        );
        set_option(options, "dolphin_max_anisotropy", "4");
    }
}
