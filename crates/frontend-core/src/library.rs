use crate::{now_seconds, path_id, CoreProfile, Result};
use serde::{Deserialize, Serialize};
use std::{collections::HashSet, fs, path::PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Game {
    pub id: String,
    pub title: String,
    pub system: String,
    pub profile_id: String,
    pub path: PathBuf,
    pub favorite: bool,
    pub added_at: u64,
    pub last_played: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Library {
    pub version: u32,
    pub games: Vec<Game>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Collection {
    All,
    Favorites,
    Recent,
}
impl Default for Library {
    fn default() -> Self {
        Self {
            version: 1,
            games: vec![],
        }
    }
}
impl Library {
    /// Console, collection, and search are independent intersecting filters.
    pub fn visible_indices(
        &self,
        system: Option<&str>,
        collection: Collection,
        search: &str,
    ) -> Vec<usize> {
        let query = search.trim().to_lowercase();
        let mut indices: Vec<_> = self
            .games
            .iter()
            .enumerate()
            .filter(|(_, game)| {
                system.is_none_or(|s| s == game.system)
                    && (collection != Collection::Favorites || game.favorite)
                    && (collection != Collection::Recent || game.last_played.is_some())
                    && game.title.to_lowercase().contains(&query)
            })
            .map(|(index, _)| index)
            .collect();
        indices.sort_by_key(|i| {
            (
                self.games[*i].title.to_lowercase(),
                self.games[*i].id.clone(),
            )
        });
        if collection == Collection::Recent {
            indices.sort_by_key(|i| std::cmp::Reverse(self.games[*i].last_played));
        }
        indices
    }

    pub fn validate(&self) -> Result<()> {
        if self.version != 1 {
            return Err(format!("Unsupported library version {}", self.version));
        }
        let mut ids = HashSet::new();
        for game in &self.games {
            if !ids.insert(&game.id) {
                return Err(format!("Duplicate library ID: {}", game.id));
            }
            if game.id != path_id(&game.system, &game.path) {
                return Err(format!("Invalid library ID for {}", game.title));
            }
        }
        Ok(())
    }

    pub fn merge(&mut self, games: Vec<Game>) -> usize {
        let mut ids: HashSet<String> = self.games.iter().map(|g| g.id.clone()).collect();
        let before = self.games.len();
        for game in games {
            if ids.insert(game.id.clone()) {
                self.games.push(game);
            }
        }
        self.games.len() - before
    }
}

#[derive(Debug, Default)]
pub struct ImportResult {
    pub games: Vec<Game>,
    pub warnings: Vec<String>,
    pub ignored: usize,
}

/// Read-only scanning. Does not move ROMs, traverse symlinks, or delete files.
/// Bounded to avoid accidental scans of an entire drive.
pub fn import_paths(paths: &[PathBuf], profile: &CoreProfile) -> Result<ImportResult> {
    profile.validate()?;
    let mut result = ImportResult::default();
    let mut pending = paths.to_vec();
    let mut seen = HashSet::new();
    let mut visited = 0usize;
    while let Some(path) = pending.pop() {
        visited += 1;
        if visited > 100_000 {
            result
                .warnings
                .push("Scan stopped at 100,000 entries. Import smaller folders separately.".into());
            break;
        }
        let metadata = match fs::symlink_metadata(&path) {
            Ok(metadata) => metadata,
            Err(e) => {
                if result.warnings.len() < 20 {
                    result.warnings.push(format!("{}: {e}", path.display()));
                }
                continue;
            }
        };
        if metadata.file_type().is_symlink() {
            result.ignored += 1;
            continue;
        }
        let path = match fs::canonicalize(&path) {
            Ok(path) => path,
            Err(e) => {
                if result.warnings.len() < 20 {
                    result.warnings.push(e.to_string());
                }
                continue;
            }
        };
        if !seen.insert(path.clone()) {
            continue;
        }
        if metadata.is_dir() {
            match fs::read_dir(&path) {
                Ok(entries) => {
                    for entry in entries {
                        match entry {
                            Ok(entry) => {
                                if pending.len() + visited >= 100_000 {
                                    if result.warnings.len() < 20 {
                                        result.warnings.push("Folder limit reached; import smaller folders separately.".into());
                                    }
                                    break;
                                }
                                pending.push(entry.path());
                            }
                            Err(e) => {
                                if result.warnings.len() < 20 {
                                    result.warnings.push(e.to_string());
                                }
                            }
                        }
                    }
                }
                Err(e) => {
                    if result.warnings.len() < 20 {
                        result.warnings.push(e.to_string());
                    }
                }
            }
        } else if metadata.is_file() && profile.accepts(&path) {
            let stem = path.file_stem().unwrap_or_default().to_string_lossy();
            let generic_entry = stem.eq_ignore_ascii_case("eboot")
                || stem.eq_ignore_ascii_case("default")
                || (profile.system == "wiiu"
                    && path
                        .extension()
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("rpx")));
            let mut title_path = path.as_path();
            if generic_entry {
                if let Some(parent) = path.parent() {
                    title_path = parent;
                    while title_path.file_name().is_some_and(|name| {
                        ["USRDIR", "PS3_GAME", "code"]
                            .iter()
                            .any(|n| name.eq_ignore_ascii_case(n))
                    }) {
                        if let Some(parent) = title_path.parent() {
                            title_path = parent;
                        } else {
                            break;
                        }
                    }
                }
            }
            let title = if generic_entry {
                title_path.file_name()
            } else {
                path.file_stem()
            }
            .unwrap_or_default()
            .to_string_lossy()
            .replace('_', " ");
            result.games.push(Game {
                id: path_id(&profile.system, &path),
                title,
                system: profile.system.clone(),
                profile_id: profile.id.clone(),
                path,
                favorite: false,
                added_at: now_seconds(),
                last_played: None,
            });
        } else {
            result.ignored += 1;
        }
    }
    result.games.sort_by_key(|game| game.title.to_lowercase());
    Ok(result)
}
