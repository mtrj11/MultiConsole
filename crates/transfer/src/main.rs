use multiconsole_setup::{manifest, plain, Receipt, Result};
use std::{fs, io, path::Path, process::Command};

fn bootstrap(root: &Path, scan: bool) -> Result<()> {
    let mut script = tempfile::Builder::new()
        .prefix("multiconsole-dependencies-")
        .suffix(".ps1")
        .tempfile()?;
    use std::io::Write;
    script.write_all(include_bytes!("../../../scripts/portable-dependencies.ps1"))?;
    script.as_file().sync_all()?;
    // Windows PowerShell opens scripts without sharing delete access. Close the
    // NamedTempFile handle before it reads; TempPath still owns cleanup.
    let script_path = script.into_temp_path();
    let mut cmd = bootstrap_command(&script_path, root, scan)?;
    if !cmd.status()?.success() {
        return Err("Dependency/security check failed. Read the message above; your games have been preserved.".into());
    }
    Ok(())
}

fn bootstrap_command(script_path: &Path, root: &Path, scan: bool) -> Result<Command> {
    let shell = std::env::var_os("SystemRoot")
        .map(std::path::PathBuf::from)
        .ok_or("Windows SystemRoot is missing")?
        .join("System32/WindowsPowerShell/v1.0/powershell.exe");
    let mut cmd = Command::new(shell);
    // PowerShell 7 module paths can hide the Windows PowerShell signature tools.
    cmd.env_remove("PSModulePath");
    cmd.args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"])
        .arg(script_path.as_os_str())
        .arg("-PackageRoot")
        .arg(plain(root));
    if scan {
        cmd.arg("-ScanPackage");
    }
    Ok(cmd)
}

fn run() -> Result<()> {
    let exe = std::env::current_exe()?;
    let root = fs::canonicalize(exe.parent().ok_or("Missing package directory")?)?;
    let args: Vec<_> = std::env::args().skip(1).collect();
    let lock = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(root.join("setup.lock"))?;
    lock.try_lock()
        .map_err(|_| "Another Setup or Launch window is already running")?;
    if args.first().is_some_and(|a| a == "--verify") {
        return multiconsole_setup::verify(&root, &manifest(&root)?);
    }
    let installed = root.join("installed.json");
    let launch_only = exe
        .file_stem()
        .is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case("Launch"));
    if installed.exists() {
        if root.join("frontend-update.pending.json").exists() {
            return Err("An interrupted update needs recovery. Keep frontend-backup folders and rerun the updater in the frontend-download folder before launching.".into());
        }
        let receipt: Receipt = serde_json::from_slice(&fs::read(installed)?)?;
        if receipt.root != plain(&root) {
            return Err(format!("This library was initialized at {}. Restore that drive letter/location before launching. Saves were not changed.", receipt.root).into());
        }
        if args.first().is_some_and(|a| a == "--validate-active") {
            println!(
                "Validated {} games",
                multiconsole_setup::validate_active(&root, &root.join("local/active"))?
            );
            return Ok(());
        }
        if !launch_only {
            bootstrap(&root, false)?;
        }
    } else {
        let manifest = manifest(&root)?;
        println!("MultiConsole setup — initialize this drive in place\nLocation: {}\nSnapshot: {}\nGames: {}\nNo games will be downloaded or copied to another drive.", plain(&root), manifest.created, manifest.games);
        println!("Keep this drive letter after setup. Close any running emulators before continuing.\nPress Enter to scan, verify, and initialize (or close this window to cancel).");
        if !args.iter().any(|a| a == "--initialize") {
            io::stdin().read_line(&mut String::new())?;
        }
        bootstrap(&root, true)?;
        multiconsole_setup::verify(&root, &manifest)?;
        let receipt = multiconsole_setup::initialize(&root, &manifest)?;
        println!(
            "Ready: {} games. Use Launch.exe from this folder next time.",
            receipt.games
        );
    }
    if args.iter().any(|a| a == "--no-launch") {
        return Ok(());
    }
    let app = root.join("multiconsole-desktop.exe");
    if !app.is_file() {
        return Err(
            "The frontend executable is missing. Restore it from the original transfer package."
                .into(),
        );
    }
    Command::new(app)
        .current_dir(&root)
        .env("MULTICONSOLE_HOME", root.join("local/active"))
        .spawn()?;
    Ok(())
}

fn main() {
    if let Err(error) = run() {
        eprintln!("\nSetup could not finish: {error}\nYour original exported games and saves were not removed.\nPress Enter to close.");
        if !std::env::args().any(|a| a.starts_with("--")) {
            let _ = io::stdin().read_line(&mut String::new());
        }
        std::process::exit(1);
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    #[ignore = "Runs Windows PowerShell system hash/signature tools; run with a PowerShell 7-only PSModulePath to check the bootstrap boundary"]
    fn bootstrap_loads_windows_security_tools() {
        let dir = tempfile::tempdir().unwrap();
        let script = dir.path().join("probe.ps1");
        fs::write(
            &script,
            r#"param([string]$PackageRoot, [switch]$ScanPackage)
$ErrorActionPreference = 'Stop'
$hash = Get-FileHash -LiteralPath $PSCommandPath
if ($hash.Hash.Length -ne 64) { throw 'Hash tools unavailable.' }
$signature = Get-AuthenticodeSignature -LiteralPath "$env:SystemRoot\System32\cmd.exe"
if ($signature.Status -ne 'Valid') { throw 'Windows signature verification failed.' }
Write-Output 'bootstrap-security-tools-ready'
"#,
        )
        .unwrap();
        let output = bootstrap_command(&script, dir.path(), false)
            .unwrap()
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(String::from_utf8_lossy(&output.stdout).contains("bootstrap-security-tools-ready"));
    }
}
