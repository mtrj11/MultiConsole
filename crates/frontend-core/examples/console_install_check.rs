//! Real download/scan/extraction smoke test. Always creates a fresh isolated home.
use frontend_core::{console_install, ImportControl, Store};
use std::{fs, path::PathBuf};
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let workspace = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()?;
    let area = workspace.join("local/development-v1/installer-tests");
    fs::create_dir_all(&area)?;
    let mut systems: Vec<_> = std::env::args().skip(1).collect();
    let release_downloads = systems.first().is_some_and(|s| s == "--release-downloads");
    if release_downloads {
        systems.remove(0);
    }
    let home = if systems.first().is_some_and(|s| s == "--resume") {
        systems.remove(0);
        let name = systems.remove(0);
        assert!(
            name.starts_with("console-")
                && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
        );
        let path = area.join(name).canonicalize()?;
        assert!(path.starts_with(area.canonicalize()?));
        path
    } else {
        tempfile::Builder::new()
            .prefix("console-")
            .tempdir_in(area)?
            .keep()
    };
    let mut store = Store::open(&home)?;
    if release_downloads {
        let helper = frontend_core::updates::helper(&workspace.join("local/frontend"))
            .ok_or("Sign in with the GitHub helper before testing private downloads")?;
        let target = home.join("updates/github-cli");
        fs::create_dir_all(&target)?;
        fs::copy(&helper, target.join("gh.exe"))?;
        // Match the managed helper's integrity receipt; without it the app
        // correctly treats this copy as unverified and uses the public API.
        use sha2::{Digest, Sha256};
        fs::write(
            target.join("gh.sha256"),
            format!("{:x}", Sha256::digest(fs::read(&helper)?)),
        )?;
        assert!(frontend_core::updates::helper(&home).is_some());
    }
    let cache = console_install::root(&home).join("downloads");
    fs::create_dir_all(&cache)?;
    for package in console_install::plan(&systems)? {
        // Exercise the release API and downloaded bytes rather than a local core cache.
        if release_downloads && package.release_asset.is_some() {
            continue;
        }
        let name = package
            .release_asset
            .as_deref()
            .unwrap_or_else(|| package.url.rsplit('/').next().unwrap());
        let name = if package.id == "retroarch" {
            "RetroArch-1.22.2.7z"
        } else if package.id == "ppsspp-assets" {
            "ppsspp-cdf563b85c42-source.zip"
        } else {
            name
        };
        let source = workspace.join("local/downloads").join(name);
        let destination = cache.join(format!("{}.archive", package.id));
        if source.is_file() && !destination.exists() {
            fs::copy(source, destination)?;
        }
    }
    println!("Isolated home: {}", home.display());
    console_install::install(
        &home,
        &store.settings.firmware_dir,
        &systems,
        &ImportControl::default(),
        |message| println!("{message}"),
    )?;
    store.commit_settings(console_install::configured(
        &home,
        &store.settings,
        &systems,
    )?)?;
    for system in systems {
        let profile = store
            .settings
            .profiles
            .iter()
            .find(|p| p.system == system)
            .unwrap();
        store.settings.readiness(profile)?;
        println!("PASS: {system} files installed and selected");
    }
    assert!(store.library.games.is_empty());
    assert!(
        !home.join("remote-play").exists(),
        "console setup must not install multiplayer"
    );
    println!("PASS: no games or multiplayer tools installed");
    Ok(())
}
