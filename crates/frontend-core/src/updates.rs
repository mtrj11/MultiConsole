//! Explicit GitHub release checks. Credentials stay with the user's GitHub CLI.
use crate::Result;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

pub const REPOSITORY: &str = "mtrj11/MultiConsole";
pub const RELEASES_URL: &str = "https://github.com/mtrj11/MultiConsole/releases";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
const EXE: &str = "multiconsole-desktop.exe";
const SPEC: &str = "multiconsole-update.json";
const MAX_EXE: u64 = 128 * 1024 * 1024;
const MAX_JSON: u64 = 2 * 1024 * 1024;

#[derive(Clone, Debug, Deserialize)]
struct Asset {
    id: u64,
    name: String,
    size: u64,
    digest: Option<String>,
}
#[derive(Debug, Deserialize)]
struct Release {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    assets: Vec<Asset>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Spec {
    schema: u32,
    version: String,
    runtime_sha256: String,
}
#[derive(Clone, Debug)]
pub struct Update {
    pub version: String,
    pub url: String,
    executable: Asset,
    private: bool,
}
#[derive(Debug)]
pub enum Check {
    Current,
    NoRelease,
    Available(Update),
}
pub struct Prepared {
    staging: tempfile::TempDir,
    root: PathBuf,
    pub version: String,
}

fn client() -> Result<reqwest::blocking::Client> {
    reqwest::blocking::Client::builder()
        .user_agent("MultiConsole-updates")
        .https_only(true)
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(120))
        .build()
        .map_err(|e| e.to_string())
}
fn read_bounded(reader: impl Read, limit: u64) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    reader
        .take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "Could not read the download.")?;
    if bytes.len() as u64 > limit {
        return Err("Download exceeded its size limit.".into());
    }
    Ok(bytes)
}
fn public_get(endpoint: &str, limit: u64, binary: bool) -> Result<Vec<u8>> {
    let response = client()?
        .get(format!("https://api.github.com/{endpoint}"))
        .header(
            "Accept",
            if binary {
                "application/octet-stream"
            } else {
                "application/vnd.github+json"
            },
        )
        .send()
        .map_err(|_| "Could not reach GitHub. Check your connection and retry.")?;
    if !response.status().is_success() {
        return Err(format!(
            "GitHub returned {}. Try again later.",
            response.status().as_u16()
        ));
    }
    read_bounded(response, limit)
}
pub fn helper(home: &Path) -> Option<PathBuf> {
    let managed = home.join("updates/github-cli/gh.exe");
    if managed.is_file() {
        let expected = fs::read_to_string(managed.with_extension("sha256")).ok()?;
        if hash(&managed).ok().as_deref() == Some(expected.trim()) {
            return Some(managed);
        }
    }
    std::env::var_os("ProgramFiles")
        .map(PathBuf::from)
        .map(|p| p.join("GitHub CLI/gh.exe"))
        .filter(|p| p.is_file())
}
fn command(home: &Path) -> Result<Command> {
    let exe = helper(home)
        .ok_or("Private updates need the GitHub sign-in helper. Install it below, then sign in.")?;
    let mut cmd = Command::new(exe);
    for key in [
        "GH_TOKEN",
        "GITHUB_TOKEN",
        "GH_ENTERPRISE_TOKEN",
        "GITHUB_ENTERPRISE_TOKEN",
        "GH_CONFIG_DIR",
        "GH_DEBUG",
        "DEBUG",
        "GH_BROWSER",
        "GH_PAGER",
        "GIT_TRACE",
        "GIT_CURL_VERBOSE",
    ] {
        cmd.env_remove(key);
    }
    cmd.env("GH_HOST", "github.com")
        .env("GH_PROMPT_DISABLED", "1")
        .env("GH_NO_UPDATE_NOTIFIER", "1");
    Ok(cmd)
}
fn gh_output(home: &Path, args: &[&str], limit: u64) -> Result<Vec<u8>> {
    let output = tempfile::NamedTempFile::new().map_err(|e| e.to_string())?;
    let mut cmd = command(home)?;
    cmd.args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(output.reopen().map_err(|e| e.to_string())?);
    crate::remote_play::hidden(&mut cmd);
    let mut child = cmd
        .spawn()
        .map_err(|_| "Could not start the GitHub helper.")?;
    let start = Instant::now();
    let result: Result<()> = loop {
        if output
            .as_file()
            .metadata()
            .map(|m| m.len() > limit)
            .unwrap_or(true)
        {
            break Err("GitHub response exceeded its size limit.".into());
        }
        if start.elapsed() > Duration::from_secs(180) {
            break Err("GitHub request timed out. Retry when your connection is ready.".into());
        }
        match child.try_wait() {
            Ok(Some(status)) => {
                break if status.success() {
                    Ok(())
                } else {
                    Err("GitHub could not complete the request. Check sign-in and repository access.".into())
                }
            }
            Err(_) => break Err("The GitHub helper stopped unexpectedly.".into()),
            Ok(None) => std::thread::sleep(Duration::from_millis(40)),
        }
    };
    let _ = child.kill();
    let _ = child.wait();
    result?;
    read_bounded(output.reopen().map_err(|e| e.to_string())?, limit)
}
fn api(home: &Path, endpoint: &str, limit: u64, private: bool, binary: bool) -> Result<Vec<u8>> {
    if private {
        gh_output(
            home,
            &[
                "api",
                "--hostname",
                "github.com",
                "-H",
                if binary {
                    "Accept: application/octet-stream"
                } else {
                    "Accept: application/vnd.github+json"
                },
                endpoint,
            ],
            limit,
        )
    } else {
        public_get(endpoint, limit, binary)
    }
}
fn digest(asset: &Asset) -> Result<&str> {
    asset
        .digest
        .as_deref()
        .and_then(|s| s.strip_prefix("sha256:"))
        .filter(|s| s.len() == 64 && s.bytes().all(|c| c.is_ascii_hexdigit()))
        .ok_or_else(|| {
            format!(
                "The release is missing a SHA-256 digest for {}.",
                asset.name
            )
        })
}
fn asset(release: &Release, name: &str, limit: u64) -> Result<Asset> {
    let mut matches = release.assets.iter().filter(|a| a.name == name);
    let asset = matches
        .next()
        .ok_or("This release needs a full installation. Open Releases for its setup package.")?;
    if matches.next().is_some() || asset.id == 0 || asset.size == 0 || asset.size > limit {
        return Err("The release has invalid or duplicate update files.".into());
    }
    digest(asset)?;
    Ok(asset.clone())
}
fn version(tag: &str) -> Result<semver::Version> {
    semver::Version::parse(tag.strip_prefix('v').unwrap_or(tag))
        .map_err(|_| "Invalid release version.".into())
}
fn choose(releases: Vec<Release>, current: &str, preview: bool) -> Result<Option<Release>> {
    let current = version(current)?;
    Ok(releases
        .into_iter()
        .filter(|r| !r.draft && (preview || !r.prerelease))
        .filter_map(|r| {
            version(&r.tag_name)
                .ok()
                .filter(|v| preview || v.pre.is_empty())
                .map(|v| (v, r))
        })
        .filter(|(v, _)| v > &current)
        .max_by(|a, b| a.0.cmp(&b.0))
        .map(|(_, r)| r))
}
fn verify_bytes(bytes: &[u8], asset: &Asset) -> Result<()> {
    if bytes.len() as u64 != asset.size
        || format!("{:x}", Sha256::digest(bytes)) != digest(asset)?.to_ascii_lowercase()
    {
        return Err(format!(
            "{} did not match its published checksum or size.",
            asset.name
        ));
    }
    Ok(())
}
fn download(home: &Path, repo: &str, asset: &Asset, private: bool) -> Result<Vec<u8>> {
    let bytes = api(
        home,
        &format!("repos/{repo}/releases/assets/{}", asset.id),
        asset.size,
        private,
        true,
    )?;
    verify_bytes(&bytes, asset)?;
    Ok(bytes)
}

/// Fixed console assets use the same private-repository sign-in as app updates.
pub(crate) fn console_asset(home: &Path, tag: &str, name: &str) -> Result<Vec<u8>> {
    let endpoint = format!("repos/{REPOSITORY}/releases/tags/{tag}");
    let private = helper(home).is_some();
    let release: Release = serde_json::from_slice(&api(home, &endpoint, MAX_JSON, private, false)?)
        .map_err(|_| "Could not read the console download release.")?;
    if release.tag_name != tag {
        return Err("Console release does not match this installer.".into());
    }
    let package = asset(&release, name, MAX_EXE)?;
    download(home, REPOSITORY, &package, private)
}
fn verify_spec(bytes: &[u8], tag: &str) -> Result<()> {
    let spec: Spec = serde_json::from_slice(bytes)
        .map_err(|_| "This release has an invalid update manifest.")?;
    if spec.schema != 1 || version(&spec.version)? != version(tag)? {
        return Err("This release has an incompatible update manifest.".into());
    }
    if spec.runtime_sha256 != include_str!("../../../resources/game-only-package.sha256").trim() {
        return Err("This version also updates emulator or multiplayer files. Open Releases and use its full update package.".into());
    }
    Ok(())
}
pub fn check(home: &Path, preview: bool) -> Result<Check> {
    check_from(home, preview, VERSION)
}
fn check_from(home: &Path, preview: bool, current: &str) -> Result<Check> {
    let endpoint = format!("repos/{REPOSITORY}");
    let response = client()?
        .get(format!("https://api.github.com/{endpoint}"))
        .send()
        .map_err(|_| "Could not reach GitHub.")?;
    let private = match response.status().as_u16() {
        200 => false,
        404 => {
            gh_output(
                home,
                &["auth", "status", "--active", "--hostname", "github.com"],
                MAX_JSON,
            )
            .map_err(|e| {
                if helper(home).is_none() {
                    e
                } else {
                    "Sign in with the GitHub helper, then check again.".into()
                }
            })?;
            gh_output(home,&["api","--hostname","github.com",&endpoint],MAX_JSON).map_err(|_|"Your GitHub account cannot access mtrj11/MultiConsole. Ask the owner for an invitation and accept it first.")?;
            true
        }
        status => return Err(format!("GitHub returned {status}. Retry later.")),
    };
    let bytes = api(
        home,
        &format!("{endpoint}/releases?per_page=30"),
        MAX_JSON,
        private,
        false,
    )?;
    let releases: Vec<Release> = serde_json::from_slice(&bytes)
        .map_err(|_| "GitHub returned an unreadable release list.")?;
    if releases.iter().all(|r| {
        r.draft
            || (!preview && (r.prerelease || version(&r.tag_name).is_ok_and(|v| !v.pre.is_empty())))
    }) {
        return Ok(Check::NoRelease);
    }
    let Some(release) = choose(releases, current, preview)? else {
        return Ok(Check::Current);
    };
    let executable = asset(&release, EXE, MAX_EXE)?;
    let spec = asset(&release, SPEC, 16 * 1024)?;
    verify_spec(
        &download(home, REPOSITORY, &spec, private)?,
        &release.tag_name,
    )?;
    let release_version = version(&release.tag_name)?.to_string();
    Ok(Check::Available(Update {
        url: format!("{RELEASES_URL}/tag/{}", release.tag_name),
        version: release_version,
        executable,
        private,
    }))
}
fn hash(path: &Path) -> Result<String> {
    let mut file = fs::File::open(path).map_err(|e| e.to_string())?;
    let mut state = Sha256::new();
    let mut buffer = [0; 64 * 1024];
    loop {
        let count = file.read(&mut buffer).map_err(|e| e.to_string())?;
        if count == 0 {
            break;
        }
        state.update(&buffer[..count]);
    }
    Ok(format!("{:x}", state.finalize()))
}
pub fn install_helper(home: &Path) -> Result<()> {
    if !cfg!(windows) {
        return Err("GitHub sign-in setup supports Windows only.".into());
    }
    let bytes = public_get("repos/cli/cli/releases/latest", MAX_JSON, false)?;
    let release: Release = serde_json::from_slice(&bytes)
        .map_err(|_| "Could not read GitHub CLI release information.")?;
    let v = version(&release.tag_name)?;
    let zipped = asset(
        &release,
        &format!("gh_{v}_windows_amd64.zip"),
        80 * 1024 * 1024,
    )?;
    let bytes = download(home, "cli/cli", &zipped, false)?;
    let parent = home.join("updates");
    crate::archive_import::plain_ancestors(&parent)?;
    fs::create_dir_all(&parent).map_err(|e| e.to_string())?;
    let stage = tempfile::tempdir_in(&parent).map_err(|e| e.to_string())?;
    let archive = stage.path().join("github-cli.zip");
    fs::write(&archive, &bytes).map_err(|e| e.to_string())?;
    crate::archive_import::scan_update(home, &archive)?;
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes))
        .map_err(|_| "Invalid GitHub CLI archive.")?;
    let mut entry = zip
        .by_name("bin/gh.exe")
        .map_err(|_| "GitHub CLI executable missing from archive.")?;
    if entry.size() > 80 * 1024 * 1024 {
        return Err("GitHub CLI executable exceeded its size limit.".into());
    }
    let exe = stage.path().join("gh.exe");
    fs::write(&exe, read_bounded(&mut entry, 80 * 1024 * 1024)?).map_err(|e| e.to_string())?;
    crate::archive_import::scan_update(home, &exe)?;
    fs::write(stage.path().join("gh.sha256"), hash(&exe)?).map_err(|e| e.to_string())?;
    let destination = parent.join("github-cli");
    if destination.exists() {
        return Err("GitHub helper is already installed. Use the existing sign-in button.".into());
    }
    // The archive and extracted executable both passed Defender. Credentials
    // use gh's normal per-user configuration, never this portable directory.
    fs::rename(stage.path(), destination).map_err(|e| e.to_string())?;
    Ok(())
}
pub fn sign_in(home: &Path) -> Result<()> {
    let mut cmd = command(home)?;
    cmd.env_remove("GH_PROMPT_DISABLED").args([
        "auth",
        "login",
        "--hostname",
        "github.com",
        "--git-protocol",
        "https",
        "--web",
        "--skip-ssh-key",
    ]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x00000010);
    }
    cmd.spawn().map_err(|_| "Could not open GitHub sign-in.")?;
    Ok(())
}
pub fn package_root() -> Result<PathBuf> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let root = exe
        .parent()
        .ok_or("Application folder unavailable.")?
        .to_path_buf();
    validate_package(&root)?;
    Ok(root)
}
fn validate_package(root: &Path) -> Result<()> {
    crate::archive_import::plain_ancestors(root)?;
    for name in [
        EXE,
        "installed.json",
        "transfer-manifest.json",
        "Launch.exe",
    ] {
        if !root.join(name).is_file() {
            return Err("Automatic installation requires a portable installation initialized by Setup.exe. This development build can check releases.".into());
        }
        crate::archive_import::plain_ancestors(&root.join(name))?;
    }
    let receipt: serde_json::Value =
        serde_json::from_slice(&fs::read(root.join("installed.json")).map_err(|e| e.to_string())?)
            .map_err(|_| "Installed receipt is unreadable.")?;
    let native = root
        .to_string_lossy()
        .trim_start_matches(r"\\?\")
        .to_string();
    if !receipt["root"]
        .as_str()
        .is_some_and(|p| p.eq_ignore_ascii_case(&native))
        || receipt["manifest_hash"].as_str()
            != Some(hash(&root.join("transfer-manifest.json"))?.as_str())
    {
        return Err(
            "This installation's location or manifest changed. Run Setup before updating.".into(),
        );
    }
    let manifest: serde_json::Value = serde_json::from_slice(
        &fs::read(root.join("transfer-manifest.json")).map_err(|e| e.to_string())?,
    )
    .map_err(|_| "Installed manifest is unreadable.")?;
    let files = manifest["files"]
        .as_array()
        .ok_or("Installed manifest has no files.")?;
    for name in [EXE, "Launch.exe"] {
        let entries: Vec<_> = files
            .iter()
            .filter(|f| f["path"].as_str() == Some(name))
            .collect();
        if entries.len() != 1
            || entries[0]["sha256"].as_str() != Some(hash(&root.join(name))?.as_str())
            || entries[0]["bytes"].as_u64()
                != Some(
                    fs::metadata(root.join(name))
                        .map_err(|e| e.to_string())?
                        .len(),
                )
        {
            return Err(format!("Installed {name} differs from its manifest. Repair the installation before updating."));
        }
    }
    Ok(())
}
pub fn prepare(home: &Path, update: &Update) -> Result<Prepared> {
    let root = package_root()?;
    prepare_at(home, update, root)
}
fn prepare_at(home: &Path, update: &Update, root: PathBuf) -> Result<Prepared> {
    validate_package(&root)?;
    let staging = tempfile::Builder::new()
        .prefix("frontend-download-")
        .tempdir_in(&root)
        .map_err(|e| e.to_string())?;
    let payload = staging.path().join(EXE);
    let bytes = download(home, REPOSITORY, &update.executable, update.private)?;
    fs::write(&payload, &bytes).map_err(|e| e.to_string())?;
    crate::archive_import::scan_update(home, &payload)?;
    if hash(&payload)? != digest(&update.executable)?.to_ascii_lowercase() {
        return Err("Update changed during scanning; installation stopped.".into());
    }
    fs::write(
        staging.path().join(format!("{EXE}.sha256")),
        digest(&update.executable)?,
    )
    .map_err(|e| e.to_string())?;
    fs::write(
        staging.path().join("update-portable-frontend.ps1"),
        include_bytes!("../../../scripts/update-portable-frontend.ps1"),
    )
    .map_err(|e| e.to_string())?;
    fs::write(
        staging.path().join("install-and-restart.ps1"),
        include_bytes!("../../../scripts/install-and-restart.ps1"),
    )
    .map_err(|e| e.to_string())?;
    validate_package(&root)?;
    preflight(&root, staging.path())?;
    Ok(Prepared {
        staging,
        root,
        version: update.version.clone(),
    })
}
fn preflight(root: &Path, staging: &Path) -> Result<()> {
    let shell = std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .ok_or("Windows is required.")?
        .join("System32/WindowsPowerShell/v1.0/powershell.exe");
    let mut cmd = Command::new(shell);
    cmd.env_remove("PSModulePath");
    cmd.args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"])
        .arg(staging.join("update-portable-frontend.ps1"))
        .arg("-PackageRoot")
        .arg(root)
        .arg("-UpdateDirectory")
        .arg(staging)
        .arg("-CheckTarget")
        .arg("-AllowLauncherProcessId")
        .arg(std::process::id().to_string())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    crate::remote_play::hidden(&mut cmd);
    if !cmd.status().map_err(|e| e.to_string())?.success() {
        return Err("Close other MultiConsole windows and emulators before installing. The installation must be on an NTFS or ReFS drive.".into());
    }
    Ok(())
}
pub fn install(prepared: Prepared, home: &Path) -> Result<()> {
    validate_package(&prepared.root)?;
    preflight(&prepared.root, prepared.staging.path())?;
    let shell = std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .ok_or("Windows is required to install updates.")?
        .join("System32/WindowsPowerShell/v1.0/powershell.exe");
    let mut command = Command::new(shell);
    command.env_remove("PSModulePath");
    command
        .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"])
        .arg(prepared.staging.path().join("install-and-restart.ps1"))
        .arg("-PackageRoot")
        .arg(&prepared.root)
        .arg("-LauncherProcessId")
        .arg(std::process::id().to_string())
        .arg("-LibraryHome")
        .arg(home)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    crate::remote_play::hidden(&mut command);
    command
        .spawn()
        .map_err(|e| format!("Could not start updater: {e}"))?;
    let _ = prepared.staging.keep(); // The detached updater needs these files after exit.
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn release(tag: &str) -> Release {
        Release {
            tag_name: tag.into(),
            draft: false,
            prerelease: false,
            assets: vec![],
        }
    }
    #[test]
    fn versions_are_numeric_and_never_downgrade() {
        assert_eq!(
            choose(vec![release("v0.1.9"), release("v0.1.10")], "0.1.8", false)
                .unwrap()
                .unwrap()
                .tag_name,
            "v0.1.10"
        );
        assert!(choose(vec![release("v0.1.1")], "0.1.2", false)
            .unwrap()
            .is_none());
        let mut preview = release("v0.2.0-beta.1");
        preview.prerelease = true;
        assert!(choose(vec![preview], "0.1.1", false).unwrap().is_none());
        let mut draft = release("v9.0.0");
        draft.draft = true;
        assert!(choose(vec![draft], "0.1.1", true).unwrap().is_none());
    }
    #[test]
    fn missing_duplicate_and_changed_assets_fail_closed() {
        let a = Asset {
            id: 1,
            name: EXE.into(),
            size: 3,
            digest: Some(format!("sha256:{:x}", Sha256::digest(b"abc"))),
        };
        verify_bytes(b"abc", &a).unwrap();
        assert!(verify_bytes(b"bad", &a).is_err());
        let mut r = release("v0.1.2");
        r.assets = vec![a.clone(), a.clone()];
        assert!(asset(&r, EXE, MAX_EXE).is_err());
        r.assets[0].digest = None;
        r.assets.pop();
        assert!(asset(&r, EXE, MAX_EXE).is_err());
        assert!(read_bounded(&b"abcd"[..], 3).is_err());
    }
    #[test]
    fn incompatible_runtime_never_offers_install() {
        let valid = serde_json::json!({"schema":1,"version":"0.1.2","runtime_sha256":include_str!("../../../resources/game-only-package.sha256").trim()});
        verify_spec(&serde_json::to_vec(&valid).unwrap(), "v0.1.2").unwrap();
        assert!(verify_spec(&serde_json::to_vec(&valid).unwrap(), "v0.1.3").is_err());
        let mut invalid = valid;
        invalid["runtime_sha256"] = "changed".into();
        assert!(verify_spec(&serde_json::to_vec(&invalid).unwrap(), "v0.1.2").is_err());
    }

    #[test]
    fn installation_preflight_rejects_modified_frontend_and_wrong_location() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        fs::write(root.join(EXE), b"old frontend").unwrap();
        fs::write(root.join("Launch.exe"), b"launcher").unwrap();
        let files: Vec<_>=[EXE,"Launch.exe"].iter().map(|name|serde_json::json!({"path":name,"bytes":fs::metadata(root.join(name)).unwrap().len(),"sha256":hash(&root.join(name)).unwrap()})).collect();
        fs::write(
            root.join("transfer-manifest.json"),
            serde_json::to_vec(&serde_json::json!({"files":files})).unwrap(),
        )
        .unwrap();
        let receipt = serde_json::json!({"root":root.to_string_lossy().trim_start_matches(r"\\?\"),"manifest_hash":hash(&root.join("transfer-manifest.json")).unwrap()});
        fs::write(
            root.join("installed.json"),
            serde_json::to_vec(&receipt).unwrap(),
        )
        .unwrap();
        validate_package(root).unwrap();
        fs::write(root.join(EXE), b"changed").unwrap();
        assert!(validate_package(root).is_err());
        fs::write(root.join(EXE), b"old frontend").unwrap();
        let mut wrong = receipt;
        wrong["root"] = "somewhere else".into();
        fs::write(
            root.join("installed.json"),
            serde_json::to_vec(&wrong).unwrap(),
        )
        .unwrap();
        assert!(validate_package(root).is_err());
    }

    #[test]
    #[ignore = "Downloads and Defender-scans official GitHub CLI; requires MULTICONSOLE_UPDATE_TEST_HOME"]
    fn live_github_helper_install() {
        let home = PathBuf::from(
            std::env::var_os("MULTICONSOLE_UPDATE_TEST_HOME").expect("explicit test home required"),
        );
        install_helper(&home).unwrap();
        assert!(helper(&home).is_some());
        let bytes = gh_output(&home, &["--version"], 4096).unwrap();
        assert!(String::from_utf8_lossy(&bytes).contains("gh version"));
    }

    #[test]
    #[ignore = "Downloads private release into an explicit disposable portable fixture; requires UPDATE_TEST_HOME and UPDATE_TEST_PACKAGE"]
    fn live_private_release_update() {
        let home = PathBuf::from(std::env::var_os("UPDATE_TEST_HOME").expect("explicit auth home"));
        let root = PathBuf::from(
            std::env::var_os("UPDATE_TEST_PACKAGE").expect("explicit disposable portable fixture"),
        );
        let settings = root.join("local/active/settings.json");
        let before = hash(&settings).unwrap();
        let Check::Available(update) = check_from(&home, true, "0.1.0").unwrap() else {
            panic!("expected a newer private release")
        };
        let prepared = prepare_at(&home, &update, root.clone()).unwrap();
        let expected = hash(&prepared.staging.path().join(EXE)).unwrap();
        let shell = PathBuf::from(std::env::var_os("SystemRoot").unwrap())
            .join("System32/WindowsPowerShell/v1.0/powershell.exe");
        let mut cmd = Command::new(shell);
        cmd.env_remove("PSModulePath");
        cmd.args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"])
            .arg(prepared.staging.path().join("install-and-restart.ps1"))
            .arg("-PackageRoot")
            .arg(&root)
            .arg("-LibraryHome")
            .arg(root.join("local/active"))
            .args(["-LauncherProcessId", "2147483647", "-NoRestart"]);
        crate::remote_play::hidden(&mut cmd);
        assert!(cmd.status().unwrap().success());
        validate_package(&root).unwrap();
        assert_eq!(hash(&root.join(EXE)).unwrap(), expected);
        assert_eq!(hash(&settings).unwrap(), before);
        let result: serde_json::Value =
            serde_json::from_slice(&fs::read(root.join("frontend-update-result.json")).unwrap())
                .unwrap();
        assert_eq!(result["ok"], true);
        assert_eq!(result["restart_safe"], true);
    }
}
