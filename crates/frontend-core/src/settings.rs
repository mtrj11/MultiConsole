use crate::{Library, Result};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::{
    collections::HashSet,
    fs,
    io::Write,
    path::{Path, PathBuf},
};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Backend {
    Libretro {
        core_path: PathBuf,
    },
    /// Each entry is one literal argument. {rom} is replaced without using a shell.
    Standalone {
        executable: PathBuf,
        args: Vec<String>,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CoreProfile {
    pub id: String,
    pub system: String,
    pub name: String,
    pub extensions: Vec<String>,
    pub backend: Backend,
}

impl CoreProfile {
    pub fn accepts(&self, path: &Path) -> bool {
        if self.system == "xbox360" && path.extension().is_none() {
            return self
                .extensions
                .iter()
                .any(|ext| ext.eq_ignore_ascii_case("stfs"))
                && matches!(crate::detect_console(path), Ok(Some(("xbox360", "stfs"))));
        }
        if self.system == "wiiu"
            && path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("tmd"))
            && !path
                .file_name()
                .is_some_and(|name| name.eq_ignore_ascii_case("title.tmd"))
        {
            return false;
        }
        // Extracted PlayStation games contain many unrelated .bin assets.
        // Only the executable is a library entry, never every binary in a scan.
        if matches!(self.system.as_str(), "ps3" | "ps4" | "ps5")
            && path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("bin"))
            && !path
                .file_name()
                .is_some_and(|name| name.eq_ignore_ascii_case("eboot.bin"))
        {
            return false;
        }
        path.extension()
            .and_then(|s| s.to_str())
            .is_some_and(|extension| {
                self.extensions
                    .iter()
                    .any(|supported| supported.eq_ignore_ascii_case(extension))
            })
    }

    pub fn validate(&self) -> Result<()> {
        if self.id.is_empty()
            || !self
                .id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        {
            return Err(
                "Profile IDs may contain only letters, digits, hyphens, and underscores.".into(),
            );
        }
        if emulator_core::system(&self.system).is_none() {
            return Err(format!("Unknown or excluded console: {}", self.system));
        }
        if self.name.trim().is_empty() {
            return Err("Give the profile a name.".into());
        }
        if self.extensions.is_empty()
            || self
                .extensions
                .iter()
                .any(|ext| ext.is_empty() || !ext.chars().all(|c| c.is_ascii_alphanumeric()))
        {
            return Err(
                "Extensions must be letters/digits without dots, separated by commas.".into(),
            );
        }
        if let Backend::Standalone { args, .. } = &self.backend {
            if !args.iter().any(|arg| arg.contains("{rom}")) {
                return Err("Standalone arguments must include {rom}.".into());
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Settings {
    pub version: u32,
    pub retroarch: PathBuf,
    pub firmware_dir: PathBuf,
    pub fullscreen: bool,
    pub profiles: Vec<CoreProfile>,
    #[serde(default)]
    pub wii_controls: crate::WiiControls,
    #[serde(default)]
    pub keyboard_controls: crate::KeyboardControls,
    #[serde(default)]
    pub console_controls: crate::control_profiles::Controls,
    #[serde(default)]
    pub graphics: crate::GraphicsSettings,
    #[serde(default = "default_true")]
    pub artwork_after_import: bool,
    #[serde(default = "default_true")]
    pub check_updates_on_startup: bool,
}

fn default_true() -> bool {
    true
}

impl Settings {
    pub fn new(home: &Path) -> Self {
        let local = home.parent().unwrap_or(home);
        #[cfg(windows)]
        let runtime = local.join("runtime/RetroArch-Win64/retroarch.exe");
        #[cfg(not(windows))]
        let runtime = local.join("runtime/retroarch");
        Self {
            version: 1,
            retroarch: runtime,
            firmware_dir: home.join("firmware"),
            fullscreen: false,
            wii_controls: crate::WiiControls::default(),
            keyboard_controls: crate::KeyboardControls::default(),
            console_controls: crate::control_profiles::Controls::default(),
            graphics: crate::GraphicsSettings::default(),
            artwork_after_import: true,
            check_updates_on_startup: true,
            profiles: crate::core_presets()
                .iter()
                .map(|p| p.profile(local))
                .collect(),
        }
    }

    /// Add newly supported systems without replacing any user's existing setup.
    pub fn add_missing_presets(&mut self, home: &Path) -> bool {
        let mut changed = false;
        for preset in crate::core_presets() {
            if let Some(existing) = self
                .profiles
                .iter_mut()
                .find(|p| p.id == preset.id && p.system == preset.system)
            {
                if !preset.previous_extensions.is_empty()
                    && existing.extensions == preset.previous_extensions
                {
                    existing.extensions.clone_from(&preset.extensions);
                    changed = true;
                }
                continue;
            }
            if !self
                .profiles
                .iter()
                .any(|p| p.system == preset.system || p.id == preset.id)
            {
                self.profiles
                    .push(preset.profile(home.parent().unwrap_or(home)));
                changed = true;
            }
        }
        // Materialize disabled defaults once, so merely opening Controls does not
        // create an unsaved draft or block updates. Existing named layouts stay intact.
        for system in crate::control_profiles::MAPPED_SYSTEMS {
            let console = self.console_controls.console_mut(system).unwrap();
            if console.profiles.is_empty() {
                console.initialize(system, &self.keyboard_controls);
                changed = true;
            }
        }
        changed
    }

    pub fn validate(&self) -> Result<()> {
        if self.version != 1 {
            return Err(format!("Unsupported settings version {}.", self.version));
        }
        let mut ids = HashSet::new();
        self.wii_controls.validate()?;
        self.keyboard_controls.validate()?;
        self.console_controls.validate()?;
        for profile in &self.profiles {
            profile.validate()?;
            if !ids.insert(&profile.id) {
                return Err(format!("Duplicate profile ID: {}", profile.id));
            }
        }
        Ok(())
    }

    pub fn readiness(&self, profile: &CoreProfile) -> Result<()> {
        profile.validate()?;
        match &profile.backend {
            Backend::Libretro { core_path } => {
                if !self.retroarch.is_file() {
                    return Err(
                        "Open Consoles to install this emulator, or choose your RetroArch executable in Settings."
                            .into(),
                    );
                }
                if !core_path.is_file() {
                    return Err(format!("Core file not found: {}", core_path.display()));
                }
                if profile.system == "psp"
                    && crate::control_profiles::supported(profile)
                    && ["PPSSPP/flash0/font/ltn0.pgf", "PPSSPP/ppge_atlas.zim"]
                        .iter()
                        .any(|path| !self.firmware_dir.join(path).is_file())
                {
                    return Err("PSP support files are missing. Open Consoles and install PSP, or follow its setup guide to add matching assets.".into());
                }
            }
            Backend::Standalone { executable, .. } => {
                if !executable.is_file() {
                    return Err(format!(
                        "Emulator executable not found: {}",
                        executable.display()
                    ));
                }
            }
        }
        Ok(())
    }
}

pub fn default_home() -> PathBuf {
    if let Some(home) = std::env::var_os("MULTICONSOLE_HOME") {
        return PathBuf::from(home);
    }
    if let Ok(executable) = std::env::current_exe() {
        for ancestor in executable.ancestors().skip(1) {
            if ancestor.join("Cargo.toml").is_file()
                && ancestor.join("crates/frontend-core").is_dir()
            {
                // Running a development binary directly must not open the
                // working library even when the wrapper environment is absent.
                let development = ancestor.join("local/development-v1");
                if cfg!(debug_assertions) || executable.starts_with(&development) {
                    return development.join("data/frontend");
                }
                return ancestor.join("local/frontend");
            }
        }
    }
    let base = std::env::var_os("LOCALAPPDATA")
        .or_else(|| std::env::var_os("XDG_DATA_HOME"))
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|p| PathBuf::from(p).join(".local/share")))
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("MultiConsole")
}

pub fn load_json<T: DeserializeOwned>(path: &Path) -> Result<T> {
    let bytes =
        fs::read(path).map_err(|error| format!("Cannot read {}: {error}", path.display()))?;
    serde_json::from_slice(&bytes).map_err(|error| {
        format!(
            "Cannot parse {}: {error}. The original file has been preserved.",
            path.display()
        )
    })
}

pub fn save_json<T: Serialize>(path: &Path, value: &T) -> Result<()> {
    let bytes = serde_json::to_vec_pretty(value).map_err(|e| e.to_string())?;
    atomic_write(path, &bytes)
}

pub(crate) fn atomic_write(path: &Path, bytes: &[u8]) -> Result<()> {
    let parent = path.parent().ok_or("Invalid settings location")?;
    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let mut temp = tempfile::NamedTempFile::new_in(parent).map_err(|e| e.to_string())?;
    temp.write_all(bytes).map_err(|e| e.to_string())?;
    temp.as_file().sync_all().map_err(|e| e.to_string())?;
    temp.persist(path)
        .map_err(|e| format!("Cannot save {}: {e}", path.display()))?;
    Ok(())
}

pub struct Store {
    // Kept open for the store's lifetime; the OS releases it even after a crash.
    _lock: fs::File,
    pub home: PathBuf,
    pub settings: Settings,
    pub library: Library,
}

impl Store {
    /// Keep the exact four Wii slots. Persist before changing the active settings.
    /// Saving this setup must not overwrite unrelated keyboard/profile drafts.
    pub fn save_wii_controls(&mut self, controls: &crate::WiiControls) -> Result<()> {
        let mut settings = self.settings.clone();
        settings.wii_controls = controls.clone();
        settings.validate()?;
        save_json(&self.home.join("settings.json"), &settings)?;
        self.settings = settings;
        Ok(())
    }
    /// Persist first so a failed save never changes the visible library.
    pub fn commit_import(&mut self, result: crate::ImportResult) -> Result<(usize, Vec<String>)> {
        let mut library = self.library.clone();
        let count = library.merge(result.games);
        library.validate()?;
        save_json(&self.home.join("library.json"), &library)?;
        self.library = library;
        Ok((count, result.warnings))
    }
    pub fn open(home: &Path) -> Result<Self> {
        fs::create_dir_all(home).map_err(|e| e.to_string())?;
        let home = fs::canonicalize(home).map_err(|e| e.to_string())?;
        let lock = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(home.join("library.lock"))
            .map_err(|e| format!("Cannot open library lock: {e}"))?;
        lock.try_lock().map_err(|e| match e {
            fs::TryLockError::WouldBlock => "This library is already open. Close the other MultiConsole window or CLI session and try again.".to_owned(),
            fs::TryLockError::Error(error) => format!("Cannot lock library: {error}"),
        })?;
        let settings_path = home.join("settings.json");
        let library_path = home.join("library.json");
        let mut settings: Settings = if settings_path.exists() {
            load_json(&settings_path)?
        } else {
            Settings::new(&home)
        };
        settings.validate()?;
        let library: Library = if library_path.exists() {
            load_json(&library_path)?
        } else {
            Library::default()
        };
        library.validate()?;
        let added_presets = settings.add_missing_presets(&home);
        let store = Self {
            _lock: lock,
            home,
            settings,
            library,
        };
        if !settings_path.exists() || added_presets {
            store.save_settings()?;
        }
        if !library_path.exists() {
            store.save_library()?;
        }
        Ok(store)
    }
    pub fn save_settings(&self) -> Result<()> {
        self.settings.validate()?;
        save_json(&self.home.join("settings.json"), &self.settings)
    }
    pub fn save_library(&self) -> Result<()> {
        self.library.validate()?;
        save_json(&self.home.join("library.json"), &self.library)
    }
    /// Publish a draft only after the atomic disk save succeeds.
    pub fn commit_settings(&mut self, candidate: Settings) -> Result<()> {
        candidate.validate()?;
        save_json(&self.home.join("settings.json"), &candidate)?;
        self.settings = candidate;
        Ok(())
    }
    pub fn commit_library(&mut self, candidate: Library) -> Result<()> {
        candidate.validate()?;
        save_json(&self.home.join("library.json"), &candidate)?;
        self.library = candidate;
        Ok(())
    }
}
