//! The controller helper travels with frontend updates; the stream runtime stays compatible.
use crate::{archive_import, Result};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

const BYTES: &[u8] = include_bytes!("../../../resources/wii-input/wii-input.exe");
const HASH: &str = include_str!("../../../resources/wii-input/wii-input.sha256");

pub(crate) struct Executable {
    pub path: PathBuf,
    // Deny writes/deletion between verification and process startup on Windows.
    pub _lock: fs::File,
}

pub(crate) fn prepare(home: &Path) -> Result<Executable> {
    prepare_with_scan(home, |path| archive_import::scan_update(home, path))
}

fn prepare_with_scan(home: &Path, scan: impl FnOnce(&Path) -> Result<()>) -> Result<Executable> {
    if format!("{:x}", Sha256::digest(BYTES)) != HASH.trim() {
        return Err("Bundled Wii connection tool failed verification.".into());
    }
    let folder = home.join("controller-tools").join(HASH.trim());
    let path = folder.join("wii-input.exe");
    archive_import::plain_ancestors(&path)?;
    fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
    if !path.exists() {
        let mut staged = tempfile::NamedTempFile::new_in(&folder).map_err(|e| e.to_string())?;
        staged.write_all(BYTES).map_err(|e| e.to_string())?;
        staged.as_file().sync_all().map_err(|e| e.to_string())?;
        if let Err(error) = staged.persist_noclobber(&path) {
            if !path.is_file() {
                return Err(error.to_string());
            }
        }
    }
    archive_import::plain_ancestors(&path)?;
    let mut file = archive_import::locked_read(&path)?;
    let mut hash = Sha256::new();
    std::io::copy(&mut file, &mut hash).map_err(|e| e.to_string())?;
    if format!("{:x}", hash.finalize()) != HASH.trim() {
        return Err(format!(
            "Wii connection tool failed verification. Remove {} and reconnect.",
            path.display()
        ));
    }
    scan(&path)?;
    Ok(Executable { path, _lock: file })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bundled_helper_is_verified_and_scan_failure_blocks_launch() {
        let home = tempfile::tempdir().unwrap();
        let executable = prepare_with_scan(home.path(), |_| Ok(())).unwrap();
        assert!(executable.path.is_file());
        let path = executable.path.clone();
        drop(executable);
        assert!(
            prepare_with_scan(home.path(), |_| Err("Scan failed".into()))
                .err()
                .unwrap()
                .contains("Scan failed")
        );
        fs::write(path, b"changed").unwrap();
        assert!(prepare_with_scan(home.path(), |_| panic!(
            "must reject changed bytes before scanning"
        ))
        .err()
        .unwrap()
        .contains("verification"));
    }
}
