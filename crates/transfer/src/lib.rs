use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Read, Write},
    path::{Component, Path, PathBuf},
};

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

#[derive(Serialize, Deserialize)]
pub struct FileEntry {
    pub path: String,
    pub bytes: u64,
    pub sha256: String,
}
#[derive(Serialize, Deserialize)]
pub struct Manifest {
    pub source_root: String,
    pub created: String,
    pub games: usize,
    pub files: Vec<FileEntry>,
}
#[derive(Serialize, Deserialize)]
pub struct Receipt {
    pub root: String,
    pub manifest_hash: String,
    pub games: usize,
}

pub fn hash(path: &Path) -> Result<String> {
    let mut file = fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0; 1024 * 1024];
    loop {
        let n = file.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        hasher.update(&buffer[..n]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

pub fn plain(path: &Path) -> String {
    path.to_string_lossy()
        .trim_start_matches(r"\\?\")
        .to_owned()
}

pub fn safe_join(root: &Path, relative: &str) -> Result<PathBuf> {
    if relative.is_empty()
        || relative.contains(':')
        || relative.contains('\\')
        || relative
            .split('/')
            .any(|p| p.is_empty() || p == "." || p == "..")
    {
        return Err(format!("Unsafe package path: {relative}").into());
    }
    let path = Path::new(relative);
    if path
        .components()
        .any(|c| !matches!(c, Component::Normal(_)))
    {
        return Err("Package path must be relative".into());
    }
    let mut target = root.to_path_buf();
    for component in path.components() {
        target.push(component);
        if target.exists() {
            reject_link(&target)?;
        }
    }
    Ok(target)
}

fn reject_link(path: &Path) -> Result<()> {
    let meta = fs::symlink_metadata(path)?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return Err("Reparse points are not supported in a transfer package".into());
        }
    }
    if meta.file_type().is_symlink() {
        return Err("Links are not supported in a transfer package".into());
    }
    Ok(())
}

pub fn manifest(root: &Path) -> Result<Manifest> {
    Ok(serde_json::from_slice(&fs::read(
        root.join("transfer-manifest.json"),
    )?)?)
}

pub fn verify(root: &Path, manifest: &Manifest) -> Result<()> {
    let total: u64 = manifest.files.iter().map(|f| f.bytes).sum();
    println!(
        "Verifying {} files ({:.1} GB). Please keep the drive connected.",
        manifest.files.len(),
        total as f64 / 1e9
    );
    let mut done = 0;
    let mut next = 0;
    for entry in &manifest.files {
        let path = safe_join(root, &entry.path)?;
        if fs::metadata(&path)?.len() != entry.bytes || hash(&path)? != entry.sha256.to_lowercase()
        {
            return Err(format!("Damaged or changed package file: {}", entry.path).into());
        }
        done += entry.bytes;
        if done >= next {
            println!(
                "Verified {:.1} / {:.1} GB",
                done as f64 / 1e9,
                total as f64 / 1e9
            );
            next = done + 1024 * 1024 * 1024;
        }
    }
    Ok(())
}

fn replace_root(text: &str, old: &str, new: &str) -> String {
    // JSON strings are decoded before this function; both native and emulator
    // forward-slash paths occur in the exported settings.
    text.replace(&old.replace('\\', "/"), &new.replace('\\', "/"))
        .replace(old, new)
}

fn rebase(text: &str, old: &str, new: &str) -> String {
    replace_root(
        &replace_root(
            text,
            &format!("{old}\\local\\frontend"),
            &format!("{new}\\local\\active"),
        ),
        old,
        new,
    )
}

fn json_strings(value: &mut serde_json::Value, old: &str, new: &str) {
    match value {
        serde_json::Value::String(s) => *s = rebase(s, old, new),
        serde_json::Value::Array(values) => {
            for v in values {
                json_strings(v, old, new);
            }
        }
        serde_json::Value::Object(values) => {
            for v in values.values_mut() {
                json_strings(v, old, new);
            }
        }
        _ => (),
    }
}

fn path_id(system: &str, path: &str) -> String {
    let text = format!("{system}:{path}").to_lowercase();
    let hash = text.bytes().fold(0xcbf29ce484222325u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x100000001b3)
    });
    format!("{hash:016x}")
}

fn write_new_json(path: &Path, value: &impl Serialize) -> Result<()> {
    let mut file = tempfile::NamedTempFile::new_in(path.parent().ok_or("Missing parent")?)?;
    file.write_all(&serde_json::to_vec_pretty(value)?)?;
    file.as_file().sync_all()?;
    file.persist_noclobber(path)?;
    Ok(())
}

fn state_files(root: &Path, paths: &mut Vec<PathBuf>) -> Result<()> {
    for item in fs::read_dir(root)? {
        let path = item?.path();
        reject_link(&path)?;
        if path.is_dir() {
            state_files(&path, paths)?;
        }
        paths.push(path);
    }
    Ok(())
}

pub fn validate_active(root: &Path, active: &Path) -> Result<usize> {
    let library: serde_json::Value =
        serde_json::from_slice(&fs::read(active.join("library.json"))?)?;
    let games = library["games"].as_array().ok_or("Missing game library")?;
    let mut ids = std::collections::HashSet::new();
    for game in games {
        let path = game["path"].as_str().ok_or("Missing game path")?;
        let id = game["id"].as_str().ok_or("Missing game ID")?;
        if id != path_id(game["system"].as_str().ok_or("Missing system")?, path) || !ids.insert(id)
        {
            return Err("Invalid or duplicate relocated game ID".into());
        }
        if !Path::new(path).is_file() {
            return Err(format!("Missing game: {path}").into());
        }
        if !fs::canonicalize(path)?.starts_with(fs::canonicalize(root)?) {
            return Err("Game is outside this package".into());
        }
    }
    Ok(games.len())
}

/// Only the frozen export is copied on FIRST setup. An existing receipt always
/// takes the launch-only path; newer saves are never replaced from this snapshot.
pub fn initialize(root: &Path, manifest: &Manifest) -> Result<Receipt> {
    let root_text = plain(root);
    let manifest_hash = hash(&root.join("transfer-manifest.json"))?;
    let active = root.join("local/active");
    if active.exists() {
        let receipt: Receipt = serde_json::from_slice(&fs::read(active.join("prepared.json"))?)?;
        if receipt.root != root_text || receipt.manifest_hash != manifest_hash {
            return Err(
                "Existing active folder belongs to another setup. It has been preserved.".into(),
            );
        }
        validate_active(root, &active)?;
        write_new_json(&root.join("installed.json"), &receipt)?;
        return Ok(receipt);
    }
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_nanos();
    let stage = root.join(format!("local/setup-state-{stamp}"));
    fs::create_dir(&stage)?;
    println!("Preparing saves and settings in {}", stage.display());
    for entry in &manifest.files {
        let Some(relative) = entry.path.strip_prefix("local/frontend/") else {
            continue;
        };
        if relative.starts_with("games/") {
            continue;
        }
        let source = safe_join(root, &entry.path)?;
        let target = safe_join(&stage, relative)?;
        fs::create_dir_all(target.parent().ok_or("Missing parent")?)?;
        fs::copy(source, target)?;
    }
    let mut library: serde_json::Value =
        serde_json::from_slice(&fs::read(stage.join("library.json"))?)?;
    let mut remaps = Vec::new();
    for game in library["games"].as_array_mut().ok_or("Missing games")? {
        let old_id = game["id"].as_str().ok_or("Missing ID")?.to_owned();
        let old_path = game["path"].as_str().ok_or("Missing path")?;
        // ROMs stay in their exported location, not in the new writable state.
        let new_path = replace_root(old_path, &manifest.source_root, &root_text);
        let id = path_id(game["system"].as_str().ok_or("Missing system")?, &new_path);
        game["path"] = new_path.into();
        game["id"] = id.clone().into();
        remaps.push((old_id, id));
    }
    let mut files = vec![];
    state_files(&stage, &mut files)?;
    for path in &files {
        if !path.is_file()
            || path.starts_with(stage.join("firmware"))
            || path.file_name().is_some_and(|n| n == "library.json")
        {
            continue;
        }
        let ext = path.extension().and_then(|s| s.to_str()).unwrap_or("");
        if !["json", "cfg", "ini", "opt", "rmp", "xml"].contains(&ext) {
            continue;
        }
        // Wii NAND includes binary .cfg files, and support INIs may use legacy
        // encodings. Preserve these bytes rather than treating extensions as text.
        let bytes = fs::read(path)?;
        let Ok(original) = String::from_utf8(bytes) else {
            continue;
        };
        if original.contains('\0') {
            continue;
        }
        let mut text = if ext == "json" {
            let mut value: serde_json::Value = serde_json::from_str(&original)?;
            json_strings(&mut value, &manifest.source_root, &root_text);
            serde_json::to_string_pretty(&value)?
        } else {
            rebase(&original, &manifest.source_root, &root_text)
        };
        for (old, new) in &remaps {
            text = text.replace(old, new);
        }
        if path.file_name().is_some_and(|n| n == "retroarch.cfg") {
            // The Windows temporary directory is machine-specific.
            text = text
                .lines()
                .filter(|line| !line.trim_start().starts_with("cache_directory ="))
                .collect::<Vec<_>>()
                .join("\n");
            text.push_str(&format!(
                "\ncache_directory = \"{}/local/active/cache\"\n",
                root_text.replace('\\', "/")
            ));
        }
        fs::write(path, text)?;
    }
    // state_files is postorder: child file names are migrated before parents.
    for path in files {
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let mut new_name = name.to_owned();
        for (old, new) in &remaps {
            new_name = new_name.replace(old, new);
        }
        if new_name != name {
            let target = path.with_file_name(new_name);
            if target.exists() {
                return Err("Save migration would overwrite an existing file".into());
            }
            fs::rename(path, target)?;
        }
    }
    fs::write(
        stage.join("library.json"),
        serde_json::to_vec_pretty(&library)?,
    )?;
    fs::create_dir_all(stage.join("cache"))?;
    if validate_active(root, &stage)? != manifest.games {
        return Err("Game count changed during setup".into());
    }
    let receipt = Receipt {
        root: root_text,
        manifest_hash,
        games: manifest.games,
    };
    write_new_json(&stage.join("prepared.json"), &receipt)?;
    fs::rename(stage, &active)?;
    write_new_json(&root.join("installed.json"), &receipt)?;
    Ok(receipt)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn package_paths_cannot_escape() {
        for path in ["../escape", "/root", "C:/outside", "a\\b", "a/../b", "a//b"] {
            assert!(safe_join(Path::new("."), path).is_err(), "{path}");
        }
        assert!(safe_join(Path::new("."), "local/games/normal file.iso").is_ok());
    }
    #[test]
    fn rebase_handles_both_windows_spellings() {
        assert_eq!(
            rebase(r"\\?\E:\Old\local\frontend\saves", r"E:\Old", r"G:\New PC"),
            r"\\?\G:\New PC\local\active\saves"
        );
        assert_eq!(
            rebase("E:/Old/local/frontend/firmware", r"E:\Old", r"G:\New PC"),
            "G:/New PC/local/active/firmware"
        );
        assert_eq!(
            path_id(
                "n64",
                r"\\?\E:\Testing\Rust test\local\games\n64\BattleTanx (USA).z64"
            ),
            "f200e52e688e188c"
        );
    }
    #[test]
    fn verification_detects_modified_payload() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("game.z64");
        fs::write(&p, b"rom").unwrap();
        let manifest = Manifest {
            source_root: "source".into(),
            created: "now".into(),
            games: 1,
            files: vec![FileEntry {
                path: "game.z64".into(),
                bytes: 3,
                sha256: hash(&p).unwrap(),
            }],
        };
        verify(dir.path(), &manifest).unwrap();
        fs::write(p, b"bad").unwrap();
        assert!(verify(dir.path(), &manifest).is_err());
    }

    #[test]
    #[cfg(windows)]
    fn relocation_preserves_saves_covers_and_recovers_receipt_without_resetting() {
        let dir = tempfile::Builder::new()
            .prefix("new pc with spaces ")
            .tempdir()
            .unwrap();
        let root = fs::canonicalize(dir.path()).unwrap();
        let original = r"E:\Old Computer";
        let old_rom = r"\\?\E:\Old Computer\local\frontend\games\n64\game.z64";
        let old_id = path_id("n64", old_rom);
        let files = vec![
            ("local/frontend/games/n64/game.z64".to_owned(), b"test game".to_vec()),
            (format!("local/frontend/saves/{old_id}/game.srm"), b"precious save data".to_vec()),
            (format!("local/frontend/saves/{old_id}/User/Wii/shared2/wc24/nwc24msg.cfg"), vec![0, 255, 128, 0, 42]),
            (format!("local/frontend/saves/{old_id}/nul-data.cfg"), b"\0E:\\Old Computer".to_vec()),
            ("local/frontend/firmware/dolphin-emu/Sys/GameSettings/legacy.ini".into(), vec![b'#', 233]),
            (format!("local/frontend/thumbnails/{old_id}.png"), b"cover bytes".to_vec()),
            ("local/frontend/library.json".into(), serde_json::to_vec(&serde_json::json!({"version":1,"games":[{"id":old_id,"system":"n64","path":old_rom}]})).unwrap()),
            ("local/frontend/settings.json".into(), serde_json::to_vec(&serde_json::json!({"firmware_dir":r"\\?\E:\Old Computer\local\frontend\firmware","retroarch":r"E:\Old Computer\local\runtime\retroarch.exe"})).unwrap()),
            ("local/frontend/retroarch.cfg".into(), format!("cache_directory = \"C:/Users/Old/Temp\"\nsavefile_directory = \"E:/Old Computer/local/frontend/saves/{old_id}\"\n").into_bytes()),
        ];
        let mut manifest = Manifest {
            source_root: original.into(),
            created: "test".into(),
            games: 1,
            files: vec![],
        };
        for (relative, bytes) in files {
            let path = root.join(&relative);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, &bytes).unwrap();
            manifest.files.push(FileEntry {
                path: relative,
                bytes: bytes.len() as u64,
                sha256: hash(&path).unwrap(),
            });
        }
        write_new_json(&root.join("transfer-manifest.json"), &manifest).unwrap();
        initialize(&root, &manifest).unwrap();
        let library: serde_json::Value =
            serde_json::from_slice(&fs::read(root.join("local/active/library.json")).unwrap())
                .unwrap();
        let new_id = library["games"][0]["id"].as_str().unwrap();
        assert_ne!(old_id, new_id);
        let save = root.join(format!("local/active/saves/{new_id}/game.srm"));
        assert_eq!(fs::read(&save).unwrap(), b"precious save data");
        assert_eq!(
            fs::read(root.join(format!("local/active/saves/{new_id}/nul-data.cfg"))).unwrap(),
            b"\0E:\\Old Computer"
        );
        assert_eq!(
            fs::read(root.join(format!(
                "local/active/saves/{new_id}/User/Wii/shared2/wc24/nwc24msg.cfg"
            )))
            .unwrap(),
            vec![0, 255, 128, 0, 42]
        );
        assert_eq!(
            fs::read(root.join("local/active/firmware/dolphin-emu/Sys/GameSettings/legacy.ini"))
                .unwrap(),
            vec![b'#', 233]
        );
        assert_eq!(
            fs::read(root.join(format!("local/active/thumbnails/{new_id}.png"))).unwrap(),
            b"cover bytes"
        );
        let cfg = fs::read_to_string(root.join("local/active/retroarch.cfg")).unwrap();
        assert!(
            !cfg.contains("Old Computer") && !cfg.contains("Users/Old") && cfg.contains(new_id)
        );
        let settings = fs::read_to_string(root.join("local/active/settings.json")).unwrap();
        assert!(!settings.contains("Old Computer"));
        assert_eq!(
            validate_active(&root, &root.join("local/active")).unwrap(),
            1
        );
        // A repeat must never replay the original saves. Receipt publication can
        // also be retried after an interruption without recopying state.
        fs::write(&save, b"new progress").unwrap();
        assert!(initialize(&root, &manifest).is_err());
        assert_eq!(fs::read(&save).unwrap(), b"new progress");
        fs::remove_file(root.join("installed.json")).unwrap();
        initialize(&root, &manifest).unwrap();
        assert_eq!(fs::read(save).unwrap(), b"new progress");
        assert_eq!(
            fs::read(root.join(format!("local/frontend/saves/{old_id}/game.srm"))).unwrap(),
            b"precious save data"
        );
    }
}
