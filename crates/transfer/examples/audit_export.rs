//! Developer-only smoke test: makes a separate state/runtime copy on the same
//! volume, hardlinks immutable ROMs, then validates every real launch plan.
use multiconsole_setup::{hash, initialize, manifest, safe_join, Result};
use std::{fs, path::PathBuf};

fn main() -> Result<()> {
    let source = PathBuf::from(std::env::args_os().nth(1).ok_or("package path required")?);
    let destination = PathBuf::from(
        std::env::args_os()
            .nth(2)
            .ok_or("new audit folder required")?,
    );
    let reuse = std::env::args().nth(3).as_deref() == Some("--check-existing");
    if destination.exists() && !reuse {
        return Err("Audit destination must be new".into());
    }
    if !reuse {
        fs::create_dir(&destination)?;
    }
    let destination = fs::canonicalize(destination)?;
    let manifest = manifest(&source)?;
    let original: frontend_core::Library =
        frontend_core::load_json(&source.join("local/frontend/library.json"))?;
    let roms: std::collections::HashSet<_> = original
        .games
        .iter()
        .map(|g| {
            multiconsole_setup::plain(&g.path)
                .strip_prefix(&manifest.source_root)
                .unwrap()
                .trim_start_matches('\\')
                .replace('\\', "/")
        })
        .collect();
    for entry in &manifest.files {
        if reuse {
            continue;
        }
        if entry.path.starts_with("Source/") || entry.path.starts_with("Provenance/") {
            continue;
        }
        let from = safe_join(&source, &entry.path)?;
        let to = safe_join(&destination, &entry.path)?;
        fs::create_dir_all(to.parent().unwrap())?;
        if roms.contains(&entry.path) {
            fs::hard_link(from, to)?;
        } else {
            fs::copy(from, to)?;
        }
    }
    fs::copy(
        source.join("transfer-manifest.json"),
        destination.join("transfer-manifest.json"),
    )?;
    fs::create_dir_all(destination.join("local/runtime/cemu/portable"))?;
    initialize(&destination, &manifest)?;
    let store = frontend_core::Store::open(&destination.join("local/active"))?;
    for (old, game) in original.games.iter().zip(&store.library.games) {
        let old_cover = source.join(format!("local/frontend/thumbnails/{}.png", old.id));
        let new_cover = store.home.join(format!("thumbnails/{}.png", game.id));
        if hash(&old_cover)? != hash(&new_cover)? {
            return Err("Cover changed".into());
        }
        let prefix = format!("local/frontend/saves/{}/", old.id);
        for entry in &manifest.files {
            if let Some(suffix) = entry.path.strip_prefix(&prefix) {
                if !["cfg", "ini", "xml", "json", "opt", "rmp"]
                    .contains(&suffix.rsplit('.').next().unwrap_or(""))
                {
                    let copied = store.home.join("saves").join(&game.id).join(suffix);
                    if hash(&copied)? != entry.sha256 {
                        return Err(format!("Save bytes changed: {suffix}").into());
                    }
                }
            }
        }
        let profile = store
            .settings
            .profiles
            .iter()
            .find(|p| p.id == game.profile_id)
            .ok_or("Missing profile")?;
        let plan = frontend_core::LaunchPlan::prepare_with_display(
            &store.home,
            &store.settings,
            profile,
            game,
            Some(1440),
        )?;
        if format!("{plan:?}").contains(&manifest.source_root) {
            return Err("Launch plan contains old computer path".into());
        }
        println!("PASS {}: {}", game.system, game.title);
    }
    println!(
        "All {} launch plans, covers, IDs, and binary saves passed. Audit folder: {}",
        store.library.games.len(),
        destination.display()
    );
    Ok(())
}
