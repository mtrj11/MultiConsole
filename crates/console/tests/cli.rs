use std::{
    fs,
    process::{Command, Output},
    sync::atomic::{AtomicUsize, Ordering},
};

fn cli(args: &[&str]) -> Output {
    let dir = TempDir::new();
    Command::new(env!("CARGO_BIN_EXE_multiconsole"))
        .env("MULTICONSOLE_HOME", &dir.0)
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn demo_passes_and_trace_shows_guest_execution() {
    let output = cli(&["demo", "--trace"]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("45 instructions"));
    assert!(stdout.contains("PASS:"));
    assert!(stdout.contains("ffffffff80000400  2408000a"));
}

#[test]
fn budget_exhaustion_is_distinct_from_success_or_error() {
    let output = cli(&["demo", "--steps", "2"]);
    assert_eq!(output.status.code(), Some(2));
    assert!(!String::from_utf8_lossy(&output.stdout).contains("PASS"));
}

#[test]
fn rejects_bad_options_and_unimplemented_systems() {
    for args in [
        vec!["demo", "--steps"],
        vec!["demo", "--steps", "0"],
        vec!["demo", "--steps", "10000001"],
        vec!["demo", "--steps", "oops"],
        vec!["demo", "--trace", "--trace"],
        vec!["demo", "--unknown"],
        vec!["run", "switch2", "game.xci"],
        vec!["run", "ds", "game.nds"],
        vec!["run", "n64", "game.z64"],
    ] {
        let output = cli(&args);
        assert_eq!(output.status.code(), Some(1), "{args:?}");
        assert!(String::from_utf8_lossy(&output.stderr).contains("Error:"));
    }
}

static NEXT: AtomicUsize = AtomicUsize::new(0);
struct TempDir(std::path::PathBuf);
impl TempDir {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "multiconsole-test-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::SeqCst)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn exported_demo_runs_and_export_refuses_to_overwrite() {
    let dir = TempDir::new();
    let path = dir.0.join("diagnostic.bin");
    let path = path.to_str().unwrap();
    assert!(cli(&["write-demo", path]).status.success());
    assert_eq!(fs::read(path).unwrap(), n64::demo_program());
    assert!(!cli(&["write-demo", path]).status.success());
    let output = cli(&["run-program", "n64", path]);
    assert!(output.status.success());
    assert!(String::from_utf8_lossy(&output.stdout).contains("45 instructions"));
}

#[test]
fn inspects_synthetic_cartridge_without_trying_to_boot_it() {
    let dir = TempDir::new();
    let path = dir.0.join("synthetic.z64");
    let path = path.to_str().unwrap();
    let mut bytes = vec![0; 64];
    bytes[..4].copy_from_slice(&[0x80, 0x37, 0x12, 0x40]);
    bytes[0x20..0x24].copy_from_slice(b"TEST");
    fs::write(path, bytes).unwrap();
    let output = cli(&["inspect", "n64", path]);
    assert!(output.status.success());
    assert!(String::from_utf8_lossy(&output.stdout).contains("TEST"));
    let output = cli(&["run-program", "n64", path]);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("not a raw diagnostic"));
}
