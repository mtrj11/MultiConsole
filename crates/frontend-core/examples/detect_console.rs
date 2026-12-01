//! Read-only container identification for already-scanned extracted files.
fn main() -> Result<(), String> {
    for path in std::env::args_os().skip(1).map(std::path::PathBuf::from) {
        println!(
            "{}: {:?}",
            path.display(),
            frontend_core::detect_console(&path)?
        );
    }
    Ok(())
}
