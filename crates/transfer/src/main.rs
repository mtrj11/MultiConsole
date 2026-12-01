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
    let shell = std::env::var_os("SystemRoot")
        .map(std::path::PathBuf::from)
        .ok_or("Windows SystemRoot is missing")?
        .join("System32/WindowsPowerShell/v1.0/powershell.exe");
    let mut cmd = Command::new(shell);
    cmd.args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"])
        .arg(script_path.as_os_str())
        .arg("-PackageRoot")
        .arg(plain(root));
    if scan {
        cmd.arg("-ScanPackage");
    }
    if !cmd.status()?.success() {
        return Err("Dependency/security check failed. Read the message above; your games have been preserved.".into());
    }
    Ok(())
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
