use crate::{Backend, CoreProfile};
use serde::Deserialize;
use std::{path::Path, sync::LazyLock};

#[derive(Debug, Deserialize)]
pub struct CorePreset {
    pub id: String,
    pub system: String,
    pub name: String,
    #[serde(default)]
    pub core: String,
    #[serde(default)]
    pub executable: Option<String>,
    #[serde(default)]
    pub args: Vec<String>,
    pub extensions: Vec<String>,
    #[serde(default)]
    pub previous_extensions: Vec<String>,
    pub setup: String,
    pub docs: String,
}

/// Shared with the Windows installer so core filenames cannot drift.
pub fn core_presets() -> &'static [CorePreset] {
    static PRESETS: LazyLock<Vec<CorePreset>> = LazyLock::new(|| {
        serde_json::from_str(include_str!("../../../resources/core-presets.json"))
            .expect("bundled core catalog must be valid")
    });
    &PRESETS
}

/// Consoles with a maintained launch integration. The broader system registry
/// stays readable for old libraries, but is not an installation/support list.
pub fn supported_system(id: &str) -> bool {
    core_presets().iter().any(|preset| preset.system == id)
}

impl CorePreset {
    pub fn profile(&self, local: &Path) -> CoreProfile {
        let suffix = if cfg!(windows) {
            "dll"
        } else if cfg!(target_os = "macos") {
            "dylib"
        } else {
            "so"
        };
        CoreProfile {
            id: self.id.clone(),
            system: self.system.clone(),
            name: self.name.clone(),
            extensions: self.extensions.clone(),
            backend: if let Some(executable) = &self.executable {
                Backend::Standalone {
                    executable: local.join(if cfg!(windows) {
                        executable.as_str()
                    } else {
                        executable.trim_end_matches(".exe")
                    }),
                    args: self.args.clone(),
                }
            } else {
                Backend::Libretro {
                    core_path: local.join(format!("cores/{}_libretro.{suffix}", self.core)),
                }
            },
        }
    }
}
