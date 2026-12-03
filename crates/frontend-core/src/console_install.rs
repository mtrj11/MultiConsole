//! Explicit, per-console installation. No work is started by loading the catalog.
use crate::{archive_import, Backend, ImportControl, Result, Settings};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Read, Seek, Write},
    path::{Path, PathBuf},
    sync::LazyLock,
    time::Duration,
};

#[derive(Deserialize)]
pub struct Catalog {
    pub release: String,
    pub packages: Vec<Package>,
    pub consoles: Vec<Console>,
}
#[derive(Deserialize)]
pub struct Package {
    pub id: String,
    pub url: String,
    pub sha256: String,
    pub entry: String,
    #[serde(default)]
    pub release_asset: Option<String>,
    #[serde(default)]
    pub release_tag: Option<String>,
    #[serde(default)]
    pub portable: Option<String>,
    #[serde(default)]
    pub firmware: Option<String>,
    #[serde(default)]
    pub prefix: Option<String>,
}
#[derive(Deserialize)]
pub struct Console {
    pub system: String,
    pub components: Vec<String>,
    pub requirement: String,
}
pub fn catalog() -> &'static Catalog {
    static CATALOG: LazyLock<Catalog> = LazyLock::new(|| {
        serde_json::from_str(include_str!("../../../resources/console-downloads.json"))
            .expect("console catalog")
    });
    &CATALOG
}
pub fn plan(systems: &[String]) -> Result<Vec<&'static Package>> {
    if systems.is_empty() {
        return Err("Choose a console to install.".into());
    }
    let mut result = Vec::new();
    for system in systems {
        let console = catalog()
            .consoles
            .iter()
            .find(|c| &c.system == system)
            .ok_or_else(|| format!("Automatic installation is unavailable for {system}."))?;
        for id in &console.components {
            let package = catalog()
                .packages
                .iter()
                .find(|p| &p.id == id)
                .ok_or("Incomplete console download catalog.")?;
            if !result.iter().any(|p: &&Package| p.id == package.id) {
                result.push(package);
            }
        }
    }
    Ok(result)
}
pub fn root(home: &Path) -> PathBuf {
    home.join("console-packages")
}
fn package_root(home: &Path, package: &Package) -> PathBuf {
    root(home).join(&package.id)
}
fn package_ready(home: &Path, package: &Package) -> bool {
    let folder = package_root(home, package);
    folder.join(&package.entry).is_file()
        && fs::read_to_string(folder.join("multiconsole.sha256"))
            .is_ok_and(|s| s.trim() == package.sha256)
}

pub fn current(home: &Path, system: &str) -> bool {
    plan(&[system.to_owned()]).is_ok_and(|packages| packages.iter().all(|p| package_ready(home, p)))
}

/// Select an explicitly installed Wii module without overwriting an external core.
pub fn use_installed_wii(home: &Path, settings: &Settings) -> Result<Settings> {
    let package = catalog()
        .packages
        .iter()
        .find(|p| p.id == "dolphin-mouse-v1")
        .ok_or("Wii module unavailable")?;
    if !current(home, "wii") {
        return Err("Finish installing the Wii module first.".into());
    }
    let mut result = settings.clone();
    let profile = result
        .profiles
        .iter_mut()
        .find(|p| p.id == "wii-dolphin")
        .ok_or("Wii profile unavailable")?;
    profile.backend = Backend::Libretro {
        core_path: package_root(home, package).join(&package.entry),
    };
    Ok(result)
}

/// Returns only after every selected component and firmware asset has passed its scan.
/// Settings publication is separate, so a failed install cannot replace active profiles.
pub fn install(
    home: &Path,
    firmware: &Path,
    systems: &[String],
    control: &ImportControl,
    progress: impl Fn(&str),
) -> Result<()> {
    let packages = plan(systems)?;
    install_packages(home, firmware, packages, control, &progress)?;
    if systems.iter().any(|s| s == "wii") {
        install_mii_copy(home, control, &progress)?;
    }
    control.check()?;
    progress("Checking Windows runtime…");
    prerequisites(home)?;
    control.check()?;
    Ok(())
}

/// Add the channel to an existing Wii setup without reinstalling its emulator.
pub fn install_mii_channel(
    home: &Path,
    control: &ImportControl,
    progress: impl Fn(&str),
) -> Result<()> {
    let package = catalog()
        .packages
        .iter()
        .find(|p| p.id == "wii-miis")
        .ok_or("Mii Channel package is missing")?;
    install_packages(
        home,
        &home.join("firmware"),
        vec![package],
        control,
        &progress,
    )?;
    install_mii_copy(home, control, &progress)
}
fn install_mii_copy(home: &Path, control: &ImportControl, progress: &impl Fn(&str)) -> Result<()> {
    control.check()?;
    if crate::miis::channel_game(home, "wii-dolphin").is_ok() {
        return Ok(());
    }
    let package = catalog()
        .packages
        .iter()
        .find(|p| p.id == "wii-miis")
        .ok_or("Mii Channel package is missing")?;
    progress("Setting up Mii Channel…");
    crate::miis::install_channel(home, &package_root(home, package).join(&package.entry))
}
fn install_packages(
    home: &Path,
    firmware: &Path,
    packages: Vec<&Package>,
    control: &ImportControl,
    progress: &impl Fn(&str),
) -> Result<()> {
    archive_import::plain_ancestors(&root(home))?;
    fs::create_dir_all(root(home).join("downloads")).map_err(|e| e.to_string())?;
    // One installer per app home, including across launcher processes.
    let lock = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(root(home).join("install.lock"))
        .map_err(|e| e.to_string())?;
    lock.try_lock()
        .map_err(|_| "A console installation is already running.")?;
    for package in packages {
        control.check()?;
        if !package_ready(home, package) {
            if package_root(home, package).exists() {
                return Err(format!("{} has an incomplete or different installation. Existing files were preserved.", package.id));
            }
            let archive = root(home)
                .join("downloads")
                .join(format!("{}.archive", package.id));
            progress(&format!("Downloading {}…", package.id));
            download(home, package, &archive, control)
                .map_err(|error| format!("Could not install {}. {error}", package.id))?;
            let _archive_lock = archive_import::locked_read(&archive)?;
            if hash(&archive)? != package.sha256 {
                return Err("Console archive changed before extraction.".into());
            }
            progress(&format!("Scanning {}…", package.id));
            archive_import::scan_update(home, &archive)?;
            control.check()?;
            let stage = tempfile::Builder::new()
                .prefix("pending-")
                .tempdir_in(root(home))
                .map_err(|e| e.to_string())?;
            progress(&format!("Installing {}…", package.id));
            extract(&archive, stage.path(), package.prefix.as_deref(), control)?;
            if !stage.path().join(&package.entry).is_file() {
                return Err(format!("{} package is incomplete.", package.id));
            }
            if let Some(portable) = &package.portable {
                let path = stage.path().join(safe_path(portable)?);
                fs::create_dir_all(path.parent().unwrap()).map_err(|e| e.to_string())?;
                if !path.exists() {
                    fs::OpenOptions::new()
                        .write(true)
                        .create_new(true)
                        .open(path)
                        .map_err(|e| e.to_string())?;
                }
            }
            archive_import::scan_package_tree(home, stage.path(), control)?;
            control.check()?;
            fs::write(stage.path().join("multiconsole.sha256"), &package.sha256)
                .map_err(|e| e.to_string())?;
            archive_import::plain_ancestors(&package_root(home, package))?;
            fs::rename(stage.path(), package_root(home, package)).map_err(|e| e.to_string())?;
        }
        if let Some(folder) = &package.firmware {
            archive_import::scan_package_tree(home, &package_root(home, package), control)?;
            let source =
                package_root(home, package).join(package.prefix.as_deref().unwrap_or(folder));
            copy_missing(&source, &firmware.join(folder), control)?;
        }
    }
    control.check()?;
    Ok(())
}

fn hash(path: &Path) -> Result<String> {
    let mut file = archive_import::locked_read(path)?;
    let mut digest = Sha256::new();
    std::io::copy(&mut file, &mut digest).map_err(|e| e.to_string())?;
    Ok(format!("{:x}", digest.finalize()))
}

/// The free starter HDD is a data file, not a console BIOS. Never replace a disk
/// once it exists: xemu may already have stored the player's saves on it.
pub fn xbox_starter_disk(home: &Path, control: &ImportControl) -> Result<PathBuf> {
    control.check()?;
    let package = catalog()
        .packages
        .iter()
        .find(|p| p.id == "xbox-disk")
        .ok_or("Starter disk is unavailable.")?;
    let folder = root(home).join("xbox-user-data");
    archive_import::plain_ancestors(&folder)?;
    fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
    let destination = folder.join(&package.entry);
    archive_import::plain_ancestors(&destination)?;
    if destination.is_file() {
        return Ok(destination);
    }
    let stage = tempfile::tempdir_in(&folder).map_err(|e| e.to_string())?;
    let downloaded = stage.path().join(&package.entry);
    download(home, package, &downloaded, control)?;
    archive_import::scan_update(home, &downloaded)?;
    control.check()?;
    // Hard-link publication is atomic and fails if another install won the race.
    fs::hard_link(&downloaded, &destination).map_err(|e| e.to_string())?;
    Ok(destination)
}
fn download(
    home: &Path,
    package: &Package,
    destination: &Path,
    control: &ImportControl,
) -> Result<()> {
    archive_import::plain_ancestors(destination)?;
    if destination.is_file() && hash(destination)? == package.sha256 {
        return Ok(());
    }
    let mut staged = tempfile::NamedTempFile::new_in(destination.parent().unwrap())
        .map_err(|e| e.to_string())?;
    if let Some(asset) = &package.release_asset {
        let bytes = crate::updates::console_asset(
            home,
            package.release_tag.as_deref().unwrap_or(&catalog().release),
            asset,
        )?;
        staged.write_all(&bytes).map_err(|e| e.to_string())?;
    } else {
        let mut response = reqwest::blocking::Client::builder()
            .https_only(true)
            .connect_timeout(Duration::from_secs(20))
            .timeout(Duration::from_secs(600))
            .user_agent("MultiConsole-console-setup")
            .build()
            .map_err(|e| e.to_string())?
            .get(&package.url)
            .send()
            .and_then(|r| r.error_for_status())
            .map_err(|e| e.to_string())?;
        let mut size = 0_u64;
        let mut buffer = [0_u8; 65536];
        loop {
            control.check()?;
            let n = response.read(&mut buffer).map_err(|e| e.to_string())?;
            if n == 0 {
                break;
            }
            size += n as u64;
            if size > 1024 * 1024 * 1024 {
                return Err("Console download exceeded 1 GB.".into());
            }
            staged.write_all(&buffer[..n]).map_err(|e| e.to_string())?;
        }
    }
    verify_staged(&mut staged, &package.sha256)?;
    staged.persist(destination).map_err(|e| e.to_string())?;
    Ok(())
}
fn verify_staged(staged: &mut tempfile::NamedTempFile, expected: &str) -> Result<()> {
    staged.flush().map_err(|e| e.to_string())?;
    staged.as_file_mut().rewind().map_err(|e| e.to_string())?;
    let mut digest = Sha256::new();
    std::io::copy(staged.as_file_mut(), &mut digest).map_err(|e| e.to_string())?;
    if format!("{:x}", digest.finalize()) != expected {
        return Err("The download did not match its expected checksum and was discarded.".into());
    }
    staged.as_file().sync_all().map_err(|e| e.to_string())?;
    Ok(())
}
fn safe_path(name: &str) -> Result<PathBuf> {
    archive_import::safe_name(name)
}
fn extract(
    archive: &Path,
    stage: &Path,
    prefix: Option<&str>,
    control: &ImportControl,
) -> Result<()> {
    let mut file = archive_import::locked_read(archive)?;
    let mut magic = [0; 4];
    file.read_exact(&mut magic).map_err(|e| e.to_string())?;
    if magic == *b"PK\x03\x04" {
        let mut zip = zip::ZipArchive::new(archive_import::locked_read(archive)?)
            .map_err(|e| e.to_string())?;
        if zip.len() > 50000 || zip.has_duplicate_names() {
            return Err("Invalid package file list.".into());
        }
        let mut size = 0;
        for i in 0..zip.len() {
            control.check()?;
            let mut entry = zip.by_index(i).map_err(|e| e.to_string())?;
            let relative = safe_path(&entry.name().map_err(|e| e.to_string())?)?;
            if prefix.is_some_and(|prefix| !relative.starts_with(prefix)) {
                continue;
            }
            if entry.is_symlink() || entry.encrypted() {
                return Err("Linked or encrypted package entry.".into());
            }
            if entry.is_dir() {
                continue;
            }
            size += entry.size();
            if size > 3 * 1024 * 1024 * 1024_u64 {
                return Err("Package exceeds extraction limit.".into());
            }
            let target = stage.join(relative);
            fs::create_dir_all(target.parent().unwrap()).map_err(|e| e.to_string())?;
            let mut output = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(target)
                .map_err(|e| e.to_string())?;
            std::io::copy(&mut entry, &mut output).map_err(|e| e.to_string())?;
        }
    } else {
        if prefix.is_some() {
            return Err("Filtered extraction requires a ZIP package.".into());
        }
        let tar = std::env::var_os("SystemRoot")
            .map(PathBuf::from)
            .ok_or("Windows archive tools are unavailable.")?
            .join("System32/tar.exe");
        let mut list = std::process::Command::new(&tar);
        list.arg("-tf").arg(archive);
        crate::remote_play::hidden(&mut list);
        let output = list.output().map_err(|e| e.to_string())?;
        if !output.status.success() {
            return Err("Cannot read the emulator archive.".into());
        }
        for name in String::from_utf8_lossy(&output.stdout).lines() {
            safe_path(name)?;
        }
        control.check()?;
        let mut unpack = std::process::Command::new(tar);
        unpack.arg("-xf").arg(archive).arg("-C").arg(stage);
        crate::remote_play::hidden(&mut unpack);
        if !unpack.status().map_err(|e| e.to_string())?.success() {
            return Err("Could not extract the emulator.".into());
        }
        check_tree(stage)?;
    }
    Ok(())
}
fn check_tree(root: &Path) -> Result<()> {
    archive_import::plain_ancestors(root)?;
    for entry in fs::read_dir(root).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        archive_import::plain_ancestors(&entry.path())?;
        if entry.file_type().map_err(|e| e.to_string())?.is_dir() {
            check_tree(&entry.path())?;
        }
    }
    Ok(())
}
fn copy_missing(source: &Path, destination: &Path, control: &ImportControl) -> Result<()> {
    control.check()?;
    archive_import::plain_ancestors(destination)?;
    fs::create_dir_all(destination).map_err(|e| e.to_string())?;
    for entry in fs::read_dir(source).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let target = destination.join(entry.file_name());
        archive_import::plain_ancestors(&entry.path())?;
        archive_import::plain_ancestors(&target)?;
        if entry.file_type().map_err(|e| e.to_string())?.is_dir() {
            copy_missing(&entry.path(), &target, control)?;
        } else if !target.exists() {
            let mut staged =
                tempfile::NamedTempFile::new_in(destination).map_err(|e| e.to_string())?;
            std::io::copy(
                &mut fs::File::open(entry.path()).map_err(|e| e.to_string())?,
                &mut staged,
            )
            .map_err(|e| e.to_string())?;
            staged
                .persist_noclobber(target)
                .map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}
fn prerequisites(home: &Path) -> Result<()> {
    let script = root(home).join("windows-runtime.ps1");
    fs::write(
        &script,
        include_str!("../../../scripts/console-prerequisites.ps1"),
    )
    .map_err(|e| e.to_string())?;
    let mut command = prerequisite_command(
        &script,
        &root(home).join("downloads"),
        std::env::var_os("MULTICONSOLE_DEVELOPMENT").is_some(),
    );
    let output = command.output().map_err(|e| e.to_string())?;
    fs::write(root(home).join("runtime.log"), &output.stdout).map_err(|e| e.to_string())?;
    if !output.status.success() {
        return Err(format!(
            "Windows runtime setup: {}",
            String::from_utf8_lossy(&output.stdout).trim()
        ));
    }
    Ok(())
}

fn prerequisite_command(
    script: &Path,
    downloads: &Path,
    check_only: bool,
) -> std::process::Command {
    let mut command = std::process::Command::new("powershell.exe");
    command
        .env_remove("PSModulePath")
        .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"])
        .arg(crate::launch::native_path(script))
        .arg("-DownloadFolder")
        .arg(crate::launch::native_path(downloads));
    if check_only {
        command.arg("-CheckOnly");
    }
    crate::remote_play::hidden(&mut command);
    command
}

pub fn configured(home: &Path, settings: &Settings, systems: &[String]) -> Result<Settings> {
    let packages = plan(systems)?;
    if packages.iter().any(|p| !package_ready(home, p)) {
        return Err("Console installation is incomplete.".into());
    }
    let mut candidate = settings.clone();
    for system in systems {
        let preset = crate::core_presets()
            .iter()
            .find(|p| &p.system == system)
            .ok_or("No emulator profile.")?;
        let component = catalog()
            .consoles
            .iter()
            .find(|c| &c.system == system)
            .unwrap()
            .components
            .iter()
            .filter_map(|id| catalog().packages.iter().find(|p| &p.id == id))
            .find(|p| p.id != "retroarch" && p.firmware.is_none())
            .ok_or("Missing emulator component.")?;
        let path = package_root(home, component).join(&component.entry);
        let mut profile = preset.profile(home);
        profile.backend = if preset.executable.is_some() {
            Backend::Standalone {
                executable: path,
                args: preset.args.clone(),
            }
        } else {
            Backend::Libretro { core_path: path }
        };
        if let Some(existing) = candidate.profiles.iter_mut().find(|p| p.id == preset.id) {
            // Keep a user's name, extensions, launch arguments and working path.
            // Missing support assets alone must never reset their emulator profile.
            let current_path = match &mut existing.backend {
                Backend::Standalone { executable, .. } => executable,
                Backend::Libretro { core_path } => core_path,
            };
            let old_managed_dolphin = preset.system == "wii" || preset.system == "gamecube";
            let old_managed_dolphin = old_managed_dolphin
                && crate::launch::native_path(current_path)
                    == crate::launch::native_path(&root(home).join("dolphin/dolphin_libretro.dll"));
            if !current_path.is_file() || old_managed_dolphin {
                let installed_path = match profile.backend {
                    Backend::Standalone { executable, .. } => executable,
                    Backend::Libretro { core_path } => core_path,
                };
                // Do not change backend type on a custom profile that reused an ID.
                if preset.executable.is_some()
                    == matches!(existing.backend, Backend::Standalone { .. })
                {
                    match &mut existing.backend {
                        Backend::Standalone { executable, .. } => *executable = installed_path,
                        Backend::Libretro { core_path } => *core_path = installed_path,
                    }
                }
            }
        } else {
            candidate.profiles.push(profile);
        }
    }
    if !candidate.retroarch.is_file() && packages.iter().any(|p| p.id == "retroarch") {
        let package = catalog()
            .packages
            .iter()
            .find(|p| p.id == "retroarch")
            .unwrap();
        candidate.retroarch = package_root(home, package).join(&package.entry);
    }
    candidate.validate()?;
    Ok(candidate)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn optional_plans_are_small_and_shared_dependencies_are_unique() {
        assert!(plan(&[]).is_err());
        assert_eq!(
            plan(&["gb".into()])
                .unwrap()
                .iter()
                .map(|p| p.id.as_str())
                .collect::<Vec<_>>(),
            ["retroarch", "mgba"]
        );
        assert_eq!(plan(&["gb".into(), "gba".into()]).unwrap().len(), 2);
        assert_eq!(plan(&["ps2".into()]).unwrap().len(), 1);
        assert!(plan(&["ps5".into()]).is_err());
        for package in &catalog().packages {
            assert_eq!(package.sha256.len(), 64);
            assert!(package.sha256.bytes().all(|b| b.is_ascii_hexdigit()));
            assert!(package.release_asset.is_some() || package.url.starts_with("https://"));
            assert!(safe_path(&package.entry).is_ok());
        }
    }
    #[test]
    fn paths_and_incomplete_settings_are_rejected() {
        for path in [
            "../escape",
            "C:/escape",
            "/escape",
            "a/../../b",
            "a:stream",
            "bad. ",
        ] {
            assert!(safe_path(path).is_err(), "{path}");
        }
        let home = tempfile::tempdir().unwrap();
        let settings = Settings::new(home.path());
        assert!(configured(home.path(), &settings, &["gb".into()]).is_err());
        assert!(!root(home.path()).exists(), "checking never downloads");
    }
    #[test]
    fn download_is_verified_through_its_open_writer_handle() {
        let mut staged = tempfile::NamedTempFile::new().unwrap();
        staged.write_all(b"verified download").unwrap();
        let expected = format!("{:x}", Sha256::digest(b"verified download"));
        verify_staged(&mut staged, &expected).unwrap();
        assert!(verify_staged(&mut staged, &"0".repeat(64)).is_err());
    }

    fn installed_fixture(home: &Path, system: &str) {
        for package in plan(&[system.into()]).unwrap() {
            let folder = package_root(home, package);
            let entry = folder.join(&package.entry);
            fs::create_dir_all(entry.parent().unwrap()).unwrap();
            fs::write(entry, b"fixture, never executable").unwrap();
            fs::write(folder.join("multiconsole.sha256"), &package.sha256).unwrap();
        }
    }

    #[test]
    fn partial_wii_install_cannot_select_the_core_without_its_support_files() {
        let dir = tempfile::tempdir().unwrap();
        installed_fixture(dir.path(), "wii");
        fs::remove_file(root(dir.path()).join("dolphin-assets/multiconsole.sha256")).unwrap();
        assert!(use_installed_wii(dir.path(), &Settings::new(dir.path())).is_err());
    }

    #[test]
    fn wii_update_migrates_managed_core_but_external_core_requires_selection() {
        let dir = tempfile::tempdir().unwrap();
        installed_fixture(dir.path(), "wii");
        let mut settings = Settings::new(dir.path());
        let old = root(dir.path()).join("dolphin/dolphin_libretro.dll");
        fs::create_dir_all(old.parent().unwrap()).unwrap();
        fs::write(&old, b"original").unwrap();
        settings
            .profiles
            .iter_mut()
            .find(|p| p.id == "wii-dolphin")
            .unwrap()
            .backend = Backend::Libretro {
            core_path: old.clone(),
        };
        let updated = configured(dir.path(), &settings, &["wii".into()]).unwrap();
        assert_ne!(updated.profiles, settings.profiles);
        assert_eq!(fs::read(&old).unwrap(), b"original");
        let custom = dir.path().join("custom.dll");
        fs::write(&custom, b"custom").unwrap();
        settings
            .profiles
            .iter_mut()
            .find(|p| p.id == "wii-dolphin")
            .unwrap()
            .backend = Backend::Libretro {
            core_path: custom.clone(),
        };
        let updated = configured(dir.path(), &settings, &["wii".into()]).unwrap();
        assert_eq!(updated.profiles, settings.profiles);
        let selected = use_installed_wii(dir.path(), &settings).unwrap();
        assert_ne!(selected.profiles, settings.profiles);
        assert_eq!(fs::read(custom).unwrap(), b"custom");
    }

    #[test]
    fn installing_preserves_existing_profile_and_only_fills_a_missing_path() {
        let dir = tempfile::tempdir().unwrap();
        installed_fixture(dir.path(), "ps2");
        let mut settings = Settings::new(dir.path());
        let profile = settings
            .profiles
            .iter_mut()
            .find(|p| p.system == "ps2")
            .unwrap();
        profile.name = "My PS2".into();
        profile.extensions.push("custom".into());
        let Backend::Standalone { executable, args } = &mut profile.backend else {
            panic!()
        };
        *args = vec!["-fullscreen".into(), "{rom}".into()];
        let custom_path = dir.path().join("my emulator.exe");
        fs::write(&custom_path, b"fixture").unwrap();
        *executable = custom_path.clone();
        let original = profile.clone();
        let candidate = configured(dir.path(), &settings, &["ps2".into()]).unwrap();
        assert_eq!(
            candidate.profiles.iter().find(|p| p.system == "ps2"),
            Some(&original)
        );
        fs::remove_file(custom_path).unwrap();
        let candidate = configured(dir.path(), &settings, &["ps2".into()]).unwrap();
        let installed = candidate
            .profiles
            .iter()
            .find(|p| p.system == "ps2")
            .unwrap();
        assert_eq!(installed.name, original.name);
        assert_eq!(installed.extensions, original.extensions);
        let Backend::Standalone { executable, args } = &installed.backend else {
            panic!()
        };
        assert!(executable.starts_with(root(dir.path())) && executable.is_file());
        assert_eq!(args, &["-fullscreen", "{rom}"]);
    }

    #[test]
    fn cancelled_installs_do_not_publish_components_or_change_settings() {
        let dir = tempfile::tempdir().unwrap();
        let control = ImportControl::default();
        control.cancel();
        assert!(install(
            dir.path(),
            &dir.path().join("firmware"),
            &["gb".into()],
            &control,
            |_| {}
        )
        .is_err());
        assert!(!root(dir.path()).join("mgba").exists());
        assert!(!dir.path().join("settings.json").exists());
        assert!(!dir.path().join("firmware").exists());
    }

    #[test]
    fn zip_paths_cannot_escape_the_pending_package() {
        let dir = tempfile::tempdir().unwrap();
        let archive = dir.path().join("bad.zip");
        let mut zip = zip::ZipWriter::new(fs::File::create(&archive).unwrap());
        zip.start_file("../outside.exe", zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(b"fixture").unwrap();
        zip.finish().unwrap();
        let stage = dir.path().join("pending");
        fs::create_dir(&stage).unwrap();
        assert!(extract(&archive, &stage, None, &ImportControl::default()).is_err());
        assert!(!dir.path().join("outside.exe").exists());
        assert_eq!(fs::read_dir(stage).unwrap().count(), 0);
    }

    #[test]
    #[ignore = "Installs the locally built Wii pointer core with real Defender scans; set MULTICONSOLE_MOUSE_CORE_ZIP"]
    fn pointer_core_installs_beside_existing_module() {
        let archive = std::env::var_os("MULTICONSOLE_MOUSE_CORE_ZIP").expect("core ZIP");
        let home = tempfile::tempdir().unwrap();
        let previous = root(home.path()).join("dolphin/dolphin_libretro.dll");
        fs::create_dir_all(previous.parent().unwrap()).unwrap();
        fs::write(&previous, b"previous core preserved").unwrap();
        let package = catalog()
            .packages
            .iter()
            .find(|p| p.id == "dolphin-mouse-v1")
            .unwrap();
        let downloads = root(home.path()).join("downloads");
        fs::create_dir_all(&downloads).unwrap();
        fs::copy(archive, downloads.join(format!("{}.archive", package.id))).unwrap();
        for _ in 0..2 {
            install_packages(
                home.path(),
                &home.path().join("firmware"),
                vec![package],
                &ImportControl::default(),
                &|_| {},
            )
            .unwrap();
            assert!(package_ready(home.path(), package));
            assert_eq!(fs::read(&previous).unwrap(), b"previous core preserved");
        }
    }

    #[cfg(windows)]
    #[test]
    fn prerequisite_paths_work_with_windows_powershell_and_spaces() {
        let dir = tempfile::Builder::new()
            .prefix("console setup ")
            .tempdir()
            .unwrap();
        let folder = dir.path().canonicalize().unwrap();
        let script = folder.join("path check.ps1");
        fs::write(&script, "param([string]$DownloadFolder, [switch]$CheckOnly)\n$ErrorActionPreference='Stop'\nif (!$CheckOnly) { throw 'CheckOnly missing' }\nJoin-Path -Path $DownloadFolder -ChildPath 'vc_redist.x64.exe'\n").unwrap();
        let result = prerequisite_command(&script, &folder, true)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let expected = crate::launch::native_path(&folder.join("vc_redist.x64.exe"));
        assert_eq!(
            String::from_utf8_lossy(&result.stdout).trim(),
            expected.to_string_lossy()
        );
        assert!(
            !folder.join("vc_redist.x64.exe").exists(),
            "path check never installs"
        );
    }
}
