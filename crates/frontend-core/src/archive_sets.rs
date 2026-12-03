//! Explicit console selection preserves a disc set or an extracted title's layout.
use super::*;
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn ext(path: &Path) -> String {
    path.extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
}

fn descriptor(path: &Path) -> bool {
    matches!(ext(path).as_str(), "cue" | "m3u" | "toc" | "ccd")
}

pub(super) fn layout_console(
    payload: &Path,
    entries: &[(PathBuf, bool, u64)],
) -> Result<Option<&'static str>> {
    let files = entries
        .iter()
        .filter(|(_, dir, _)| !*dir)
        .map(|(p, _, _)| p);
    let has_sbi = files.clone().any(|p| ext(p) == "sbi");
    let split = files.clone().any(|p| ext(p) == "wbf1");
    let has_disc_set = files.clone().any(|p| descriptor(p));
    let xbox_fragments = files
        .clone()
        .any(|p| p.parent().is_some_and(|dir| ext(dir) == "data"));
    if !has_sbi
        && !split
        && !has_disc_set
        && !xbox_fragments
        && !files.clone().any(|p| folder_entry(p))
    {
        return Ok(None);
    }
    let mut systems = BTreeSet::new();
    if has_sbi {
        systems.insert("ps1");
    }
    if split {
        systems.insert("wii");
    }
    for p in files {
        let source = payload.join(p);
        if let Ok(Some((system, _))) = detect_console(&source) {
            systems.insert(system);
        } else if p
            .file_name()
            .is_some_and(|s| s.eq_ignore_ascii_case("EBOOT.BIN"))
            && signature(&source, &[b"SCE\0"])
        {
            systems.insert("ps3");
        } else if ext(p) == "rpx" && signature(&source, &[b"\x7fELF\x01\x02\x01\xca\xfe"]) {
            systems.insert("wiiu");
        } else if ext(p) == "xex" && signature(&source, &[b"XEX2", b"XEX1"]) {
            systems.insert("xbox360");
        } else if matches!(ext(p).as_str(), "toc" | "ccd") {
            systems.insert("ps1");
        }
    }
    if systems.len() == 1 {
        return Ok(systems.first().copied());
    }
    if has_sbi || split || has_disc_set {
        return Err("Choose the console in Add games and import this archive again to keep its disc files together.".into());
    }
    Ok(None)
}

/// A folder scan may encounter the playlist, disc descriptor and raw tracks.
/// Keep the uppermost entry and preserve a user's explicitly selected single file.
pub(crate) fn hide_companions(
    result: &mut ImportResult,
    seen: &HashSet<PathBuf>,
    profile: &CoreProfile,
) {
    if !result.games.iter().any(|g| descriptor(&g.path)) {
        return;
    }
    let names = seen
        .iter()
        .map(|p| {
            (
                p.to_string_lossy().replace('\\', "/").to_lowercase(),
                p.clone(),
            )
        })
        .collect();
    let mut hidden = BTreeSet::new();
    for g in &result.games {
        if descriptor(&g.path) {
            if let Ok(deps) = companions(Path::new(""), &g.path, &names, profile) {
                hidden.extend(deps);
            }
        }
    }
    result.games.retain(|g| !hidden.contains(&g.path));
}
fn folder_entry(path: &Path) -> bool {
    matches!(ext(path).as_str(), "rpx" | "xex" | "self" | "tmd")
        || path.file_name().is_some_and(|s| {
            s.eq_ignore_ascii_case("EBOOT.BIN") || s.eq_ignore_ascii_case("EBOOT.PBP")
        })
}

pub(super) fn loose_companions(path: &Path) -> bool {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    matches!(ext(path).as_str(), "chd" | "pbp" | "bin" | "img" | "iso")
        && (path.with_extension("sbi").is_file()
            || (1..=8).any(|n| path.with_file_name(format!("{stem}_{n}.sbi")).is_file()))
        || ext(path) == "wbfs" && path.with_extension("wbf1").is_file()
        || crate::console_detection::xbox_data_dir(path).is_dir()
}

fn reference(dir: &Path, name: &str, names: &BTreeMap<String, PathBuf>) -> Result<PathBuf> {
    let path = dir.join(safe_name(name)?);
    let key = path.to_string_lossy().replace('\\', "/").to_lowercase();
    names
        .get(&key)
        .cloned()
        .ok_or_else(|| format!("Missing companion file: {}", path.display()))
}

fn companions(
    root: &Path,
    path: &Path,
    names: &BTreeMap<String, PathBuf>,
    profile: &CoreProfile,
) -> Result<BTreeSet<PathBuf>> {
    let kind = ext(path);
    let dir = path.parent().unwrap_or(Path::new(""));
    let mut refs = BTreeSet::new();
    if kind == "ccd" {
        let img = path.with_extension("img");
        refs.insert(reference(
            dir,
            &img.file_name().unwrap_or_default().to_string_lossy(),
            names,
        )?);
        return Ok(refs);
    }
    if fs::metadata(root.join(path))
        .map_err(|e| e.to_string())?
        .len()
        > 256 * 1024
    {
        return Err(format!("Disc descriptor is too large: {}", path.display()));
    }
    let text = fs::read_to_string(root.join(path)).map_err(|_| {
        format!(
            "Could not read {} as UTF-8. Add the extracted disc set in place.",
            path.display()
        )
    })?;
    for line in text
        .trim_start_matches('\u{feff}')
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        if kind == "m3u" {
            if line.starts_with('#') {
                if line.starts_with("#EXT") || line.starts_with("# ") {
                    continue;
                }
                // Emulator-specific directives can themselves name files.
                return Err(format!(
                    "Unsupported playlist directive in {}. Add the extracted playlist in place.",
                    path.display()
                ));
            }
            let dep = reference(dir, line, names)?;
            if ext(&dep) == "m3u" || !profile.accepts(&dep) {
                return Err(format!("Unsupported disc in playlist: {}", dep.display()));
            }
            refs.insert(dep);
        } else {
            let (cmd, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
            if cmd.eq_ignore_ascii_case("FIFO") {
                return Err("FIFO tracks cannot be imported.".into());
            }
            if ["FILE", "DATAFILE", "AUDIOFILE", "CDTEXTFILE"]
                .iter()
                .any(|s| cmd.eq_ignore_ascii_case(s))
            {
                let rest = rest.trim_start();
                let name = if let Some(quoted) = rest.strip_prefix('"') {
                    quoted.split_once('"').map(|p| p.0)
                } else {
                    rest.split_whitespace().next()
                };
                let dep = reference(dir, name.ok_or("Missing track filename.")?, names)?;
                refs.insert(dep);
            }
        }
    }
    if refs.is_empty() {
        return Err(format!(
            "No disc or track files listed in {}.",
            path.display()
        ));
    }
    Ok(refs)
}

fn signature(path: &Path, starts: &[&[u8]]) -> bool {
    let mut b = [0; 16];
    File::open(path)
        .and_then(|mut f| f.read(&mut b))
        .is_ok_and(|n| starts.iter().any(|s| b[..n].starts_with(s)))
}

pub(super) fn prepare(
    payload: &Path,
    entries: &[(PathBuf, bool, u64)],
    home: &Path,
    profile: &CoreProfile,
    prepared: &mut PreparedZipImport,
    identities: &mut HashSet<PathBuf>,
    archived: bool,
) -> Result<bool> {
    profile.validate()?;
    let mut names = BTreeMap::new();
    for (relative, dir, _) in entries {
        if !dir {
            names.insert(
                relative.to_string_lossy().replace('\\', "/").to_lowercase(),
                relative.clone(),
            );
        }
    }
    let mut candidates = BTreeSet::new();
    let mut referenced = BTreeSet::new();
    let mut playlist_discs = BTreeSet::new();
    let mut detected = BTreeSet::new();
    let mut has_folder = false;
    for path in names.values().filter(|p| profile.accepts(&payload.join(p))) {
        let source = payload.join(path);
        let detection = if ext(path) == "wbfs"
            && profile.system == "wii"
            && source.with_extension("wbf1").is_file()
        {
            let mut bytes = fs::metadata(&source).map_err(|e| e.to_string())?.len();
            let mut gap = false;
            for n in 1..=9 {
                let part = source.with_extension(format!("wbf{n}"));
                if part.is_file() {
                    if gap {
                        return Err("Missing a numbered part of the WBFS disc.".into());
                    }
                    bytes += fs::metadata(part).map_err(|e| e.to_string())?.len();
                } else {
                    gap = true;
                }
            }
            crate::console_detection::validate_split_wbfs(&source, bytes)
                .map(|()| Some(("wii", "wbfs")))
        } else {
            detect_console(&source)
        };
        match detection {
            Ok(Some((system, _))) if system == profile.system => {
                detected.insert(path.clone());
            }
            Ok(Some(_)) => continue,
            Err(e) => {
                if prepared.result.warnings.len() < 12 {
                    prepared
                        .result
                        .warnings
                        .push(format!("Skipped {}: {e}", path.display()));
                }
                continue;
            }
            Ok(None) => {
                let valid = match ext(path).as_str() {
                    "exe" | "stfs" | "con" | "live" | "pirs" | "wad" => false,
                    "xex" => signature(&source, &[b"XEX2", b"XEX1"]),
                    "chd" => signature(&source, &[b"MComprHD"]),
                    "elf" | "rpx" => signature(&source, &[b"\x7fELF"]),
                    "cso" => signature(&source, &[b"CISO"]),
                    "zso" => signature(&source, &[b"ZISO"]),
                    "gz" => signature(&source, &[b"\x1f\x8b"]),
                    "pbp" => signature(&source, &[b"\0PBP"]),
                    "self" => signature(&source, &[b"SCE\0"]),
                    "bin" if profile.system == "ps3" => signature(&source, &[b"SCE\0", b"\x7fELF"]),
                    _ => {
                        !matches!(profile.system.as_str(), "gb" | "gbc" | "gba" | "n64")
                            && !matches!(
                                ext(path).as_str(),
                                "ciso"
                                    | "gcz"
                                    | "gcm"
                                    | "rvz"
                                    | "wia"
                                    | "wbfs"
                                    | "wud"
                                    | "wux"
                                    | "wua"
                                    | "wuhb"
                                    | "tgc"
                            )
                    }
                };
                if !valid {
                    continue;
                }
            }
        }
        has_folder |= folder_entry(path);
        if profile.system == "xbox360" && crate::console_detection::xbox_data_dir(&source).is_dir()
        {
            let directory = crate::console_detection::xbox_data_dir(path);
            let prefix = format!(
                "{}/",
                directory
                    .to_string_lossy()
                    .replace('\\', "/")
                    .to_lowercase()
            );
            referenced.extend(
                names
                    .iter()
                    .filter(|(key, _)| key.starts_with(&prefix))
                    .map(|(_, p)| p.clone()),
            );
        }
        if descriptor(path) {
            let dependencies = companions(payload, path, &names, profile)?;
            if ext(path) == "m3u" {
                playlist_discs.extend(dependencies.iter().cloned());
            }
            referenced.extend(dependencies);
        }
        candidates.insert(path.clone());
    }
    if let Some(invalid) = playlist_discs.difference(&candidates).next() {
        return Err(format!(
            "The playlist contains an invalid disc for this console: {}",
            invalid.display()
        ));
    }
    candidates.retain(|p| !referenced.contains(p));
    if has_folder {
        // Executables and data inside the game's content tree are not extra discs.
        // Hide auxiliary executables beside a game's main entry point.
        let primary = if profile.system == "ps3" {
            "EBOOT.BIN"
        } else if profile.system == "xbox360" {
            "default.xex"
        } else {
            ""
        };
        let roots: Vec<_> = candidates
            .iter()
            .filter(|p| {
                p.file_name()
                    .is_some_and(|s| s.eq_ignore_ascii_case(primary))
            })
            .filter_map(|p| p.parent().map(Path::to_owned))
            .collect();
        candidates.retain(|p| {
            !matches!(ext(p).as_str(), "elf" | "self" | "xex" | "bin")
                || !roots.iter().any(|root| p.starts_with(root))
                || p.file_name()
                    .is_some_and(|s| s.eq_ignore_ascii_case(primary))
        });
    }
    if candidates.is_empty() {
        prepared.result.warnings.push(format!("No {} games found in the selected file. Check the console or add the extracted game in place.",crate::system_name(&profile.system)));
        return Ok(true);
    }
    // Reuse the normal content-addressed path for independently detectable games.
    let optional = names
        .values()
        .any(|p| matches!(ext(p).as_str(), "sbi" | "sub" | "wbf1"));
    if !has_folder
        && !optional
        && referenced.is_empty()
        && candidates == detected
        && names.values().all(|p| {
            detected.contains(p)
                || matches!(ext(p).as_str(), "txt" | "nfo" | "png" | "jpeg" | "jpg")
        })
    {
        return Ok(false);
    }
    if !archived && (has_folder || !referenced.is_empty()) {
        return Err(
            "Choose the archive containing the complete game, or add the extracted game in place."
                .into(),
        );
    }
    let mut members = BTreeMap::new();
    let mut tree = Sha256::new();
    for path in names.values() {
        prepared.control.check()?;
        if !has_folder
            && !candidates.contains(path)
            && !referenced.contains(path)
            && !matches!(
                ext(path).as_str(),
                "sbi"
                    | "sub"
                    | "wbf1"
                    | "wbf2"
                    | "wbf3"
                    | "wbf4"
                    | "wbf5"
                    | "wbf6"
                    | "wbf7"
                    | "wbf8"
                    | "wbf9"
            )
        {
            continue;
        }
        let hash = digest_file(&payload.join(path), &prepared.control)?;
        tree.update(path.to_string_lossy().replace('\\', "/").as_bytes());
        tree.update([0]);
        tree.update(hash.as_bytes());
        members.insert(path.clone(), hash);
    }
    let dest = home
        .join("games")
        .join(&profile.system)
        .join("sets")
        .join(format!("{:x}", tree.finalize()));
    for (path, hash) in members {
        let target = dest.join(&path);
        if identities.insert(target.clone()) {
            plain_ancestors(&target)?;
            if target.exists() {
                let mut f = locked_read(&target)?;
                if digest_reader(&mut f, &prepared.control)? != hash {
                    return Err(format!("Managed game file changed: {}", target.display()));
                }
                prepared._locked.push(f);
                prepared.existing.insert(target.clone());
            }
            prepared.files.push((payload.join(path), target, hash));
        }
    }
    for path in candidates {
        let target = dest.join(&path);
        let title = crate::library::entry_title(&path, &profile.system);
        prepared.result.games.push(Game {
            id: path_id(&profile.system, &target),
            title,
            system: profile.system.clone(),
            profile_id: profile.id.clone(),
            path: target,
            favorite: false,
            added_at: now_seconds(),
            last_played: None,
        });
    }
    Ok(true)
}
