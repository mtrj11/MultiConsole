//! Lossless Mii collection sharing. Only FaceLib's database is shared, never NAND saves.
use crate::{
    archive_import::{locked_read, plain_ancestors, scan_update},
    settings::atomic_write,
    Game, Result,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs::{self, File, OpenOptions},
    io::Read,
    path::{Path, PathBuf},
    process::Command,
};

const DB_SIZE: usize = 779_968;
const CRC_OFFSET: usize = 127_454;
const DB_REL: &str = "User/Wii/shared2/menu/FaceLib/RFL_DB.dat";
const MAX_WAD: usize = 32 * 1024 * 1024;
const CHANNEL_ID: u64 = 0x0001_0002_4841_4341;

fn root(home: &Path) -> PathBuf {
    home.join("wii-miis")
}
fn master(home: &Path) -> PathBuf {
    root(home).join("RFL_DB.dat")
}
pub fn channel_path(home: &Path) -> PathBuf {
    root(home).join("Mii Channel.wad")
}
pub fn backups_dir(home: &Path) -> PathBuf {
    root(home).join("backups")
}
pub fn game_database(home: &Path, game: &Game) -> PathBuf {
    home.join("saves").join(&game.id).join(DB_REL)
}

fn read(path: &Path, limit: usize) -> Result<Vec<u8>> {
    plain_ancestors(path)?;
    let file = locked_read(path)?;
    let mut bytes = Vec::new();
    file.take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() > limit {
        return Err("Mii file is too large.".into());
    }
    Ok(bytes)
}
fn optional(path: &Path) -> Result<Option<Vec<u8>>> {
    match fs::symlink_metadata(path) {
        Ok(_) => read(path, DB_SIZE).map(Some),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}
fn write(path: &Path, bytes: &[u8]) -> Result<()> {
    plain_ancestors(path)?;
    atomic_write(path, bytes)
}
fn hash(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
fn db_hash(bytes: &Option<Vec<u8>>) -> Option<String> {
    bytes.as_ref().map(|b| hash(b))
}
fn crc16(bytes: &[u8]) -> u16 {
    let mut crc = 0_u16;
    for byte in bytes {
        crc ^= u16::from(*byte) << 8;
        for _ in 0..8 {
            crc = if crc & 0x8000 != 0 {
                (crc << 1) ^ 0x1021
            } else {
                crc << 1
            };
        }
    }
    crc
}

/// Validate before using any imported bytes. Keep all IDs and parade data unchanged.
pub fn names(bytes: &[u8]) -> Result<Vec<String>> {
    if bytes.len() != DB_SIZE || &bytes[..4] != b"RNOD" || &bytes[7424..7428] != b"RNHD" {
        return Err("This isn't a supported Wii Mii collection. Select RFL_DB.dat from a Wii or Dolphin NAND folder.".into());
    }
    if crc16(&bytes[..CRC_OFFSET + 2]) != 0 {
        return Err(
            "The Mii collection's checksum is invalid. The original file has been kept.".into(),
        );
    }
    Ok(bytes[4..7404]
        .as_chunks::<74>()
        .0
        .iter()
        .filter(|m| m.iter().any(|b| *b != 0))
        .map(|m| {
            let utf16: Vec<_> = m[2..22]
                .as_chunks::<2>()
                .0
                .iter()
                .map(|c| u16::from_be_bytes([c[0], c[1]]))
                .take_while(|c| *c != 0)
                .collect();
            let name: String = String::from_utf16_lossy(&utf16)
                .chars()
                .filter(|c| !c.is_control())
                .collect();
            if name.is_empty() {
                "Unnamed Mii".into()
            } else {
                name
            }
        })
        .collect())
}

#[derive(Default, Serialize, Deserialize)]
struct State {
    tracked: BTreeMap<String, String>,
}
#[derive(Serialize, Deserialize)]
struct Journal {
    game_id: String,
    base: Option<String>,
    // An uncommitted launch is deliberately not auto-recovered: a crash may occur
    // between CreateProcess and persisting the child's identity.
    child: Option<(u32, String)>,
    #[serde(default)]
    emulator_name: String,
}

struct Guard {
    home: PathBuf,
    _lock: File,
}
impl Guard {
    fn acquire(home: &Path) -> Result<Self> {
        let dir = root(home);
        plain_ancestors(&dir)?;
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let path = dir.join("collection.lock");
        plain_ancestors(&path)?;
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)
            .map_err(|e| e.to_string())?;
        lock.try_lock()
            .map_err(|_| "Miis are in use. Close the Wii game or Mii Channel first.".to_string())?;
        Ok(Self {
            home: home.to_owned(),
            _lock: lock,
        })
    }
    fn state(&self) -> Result<State> {
        let path = root(&self.home).join("state.json");
        if !path.exists() {
            return Ok(State::default());
        }
        serde_json::from_slice(&read(&path, 1024 * 1024)?)
            .map_err(|e| format!("Cannot read Mii history: {e}"))
    }
    fn save_state(&self, state: &State) -> Result<()> {
        write(
            &root(&self.home).join("state.json"),
            &serde_json::to_vec(state).map_err(|e| e.to_string())?,
        )
    }
    fn journal_path(&self) -> PathBuf {
        root(&self.home).join("session.json")
    }
    fn journal(&self) -> Result<Option<Journal>> {
        if !self.journal_path().exists() {
            return Ok(None);
        }
        let value: Journal = serde_json::from_slice(&read(&self.journal_path(), 4096)?)
            .map_err(|e| format!("Cannot read Mii recovery record: {e}"))?;
        if value.game_id.len() != 16 || !value.game_id.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("Invalid Mii recovery location.".into());
        }
        Ok(Some(value))
    }
    fn save_journal(&self, journal: &Journal) -> Result<()> {
        write(
            &self.journal_path(),
            &serde_json::to_vec(journal).map_err(|e| e.to_string())?,
        )
    }
    fn clear(&self) -> Result<()> {
        fs::remove_file(self.journal_path()).map_err(|e| e.to_string())
    }
    fn recover(&self) -> Result<()> {
        let Some(journal) = self.journal()? else {
            return Ok(());
        };
        let Some((pid, created)) = &journal.child else {
            return Err("A Wii launch was interrupted before its process could be recorded. Your Miis are safe. Close all emulators, then contact support with wii-miis/session.json before retrying.".into());
        };
        if process_active(*pid, created)? {
            return Err("Miis are in use. Close the Wii game or Mii Channel first.".into());
        }
        self.finish(&journal)
    }
    fn finish(&self, journal: &Journal) -> Result<()> {
        let target = self.home.join("saves").join(&journal.game_id).join(DB_REL);
        let game = optional(&target)?;
        let shared = optional(&master(&self.home))?;
        if let Some(bytes) = &game {
            names(bytes)?;
        }
        // Retrying after a successful master write but failed journal deletion is safe.
        if db_hash(&shared) != journal.base && db_hash(&shared) != db_hash(&game) {
            if let Some(bytes) = &game {
                backup(&self.home, bytes)?;
            }
            return Err("The shared Miis changed during this session. Both collections were kept. Import the collection you want from Consoles → Wii → Miis.".into());
        }
        if let Some(bytes) = &game {
            if db_hash(&shared) != db_hash(&game) {
                if let Some(old) = &shared {
                    backup(&self.home, old)?;
                }
                write(&master(&self.home), bytes)?;
            }
            let mut state = self.state()?;
            state.tracked.insert(journal.game_id.clone(), hash(bytes));
            self.save_state(&state)?;
        }
        self.clear()
    }
}

fn backup(home: &Path, bytes: &[u8]) -> Result<PathBuf> {
    let path = backups_dir(home).join(format!("{}.dat", hash(bytes)));
    if path.exists() {
        if read(&path, DB_SIZE)? != bytes {
            return Err("A Mii backup failed verification.".into());
        }
    } else {
        write(&path, bytes)?;
    }
    Ok(path)
}

#[cfg(windows)]
fn process_identity(pid: u32) -> Result<Option<String>> {
    let script = format!("$ErrorActionPreference='Stop'; $p=Get-Process -Id {pid} -ErrorAction SilentlyContinue; if($null -eq $p) {{ 'exited' }} else {{ $p.StartTime.ToUniversalTime().ToFileTimeUtc() }}");
    let text = process_query(&script, "")?;
    if text == "exited" {
        return Ok(None);
    }
    if text.parse::<u64>().is_err() {
        return Err("Cannot check the previous Wii process. Miis were left unchanged.".into());
    }
    Ok(Some(text))
}
#[cfg(windows)]
fn process_query(script: &str, name: &str) -> Result<String> {
    use std::os::windows::process::CommandExt;
    use std::{
        process::Stdio,
        time::{Duration, Instant},
    };
    let powershell =
        PathBuf::from(std::env::var_os("SystemRoot").ok_or("Windows system folder is missing")?)
            .join("System32/WindowsPowerShell/v1.0/powershell.exe");
    let output = tempfile::tempfile().map_err(|e| e.to_string())?;
    let mut child = Command::new(powershell)
        .creation_flags(0x08000000)
        .env_remove("PSModulePath")
        .env("MULTICONSOLE_MII_PROCESS", name)
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .stdin(Stdio::null())
        .stdout(output.try_clone().map_err(|e| e.to_string())?)
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| e.to_string())?;
    let deadline = Instant::now() + Duration::from_secs(10);
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(20)),
            other => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!(
                    "Couldn't check the Wii process ({other:?}). Miis were left unchanged."
                ));
            }
        }
    };
    use std::io::{Seek, SeekFrom};
    let mut output = output;
    output.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;
    let mut bytes = Vec::new();
    output
        .take(4096)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if !status.success() {
        return Err("Cannot check the previous Wii process. Miis were left unchanged.".into());
    }
    Ok(String::from_utf8_lossy(&bytes).trim().to_owned())
}
#[cfg(not(windows))]
fn process_identity(_pid: u32) -> Result<Option<String>> {
    Err("Shared Mii sessions currently require Windows.".into())
}
fn process_active(pid: u32, created: &str) -> Result<bool> {
    Ok(process_identity(pid)?.is_some_and(|actual| created == "unknown" || actual == created))
}

/// Held for the whole emulator session; the on-disk journal survives launcher exit.
pub(crate) struct Lease {
    guard: Guard,
}
impl Lease {
    pub(crate) fn begin(home: &Path, save_dir: &Path, executable: &Path) -> Result<Option<Self>> {
        if !root(home).join("enabled").exists() {
            return Ok(None);
        }
        let guard = Guard::acquire(home)?;
        guard.recover()?;
        let id = save_dir
            .file_name()
            .and_then(|s| s.to_str())
            .ok_or("Invalid Mii save directory")?;
        if id.len() != 16
            || !id.bytes().all(|b| b.is_ascii_hexdigit())
            || save_dir != home.join("saves").join(id)
        {
            return Err("Invalid Mii save directory.".into());
        }
        let shared = optional(&master(home))?;
        let target = save_dir.join(DB_REL);
        let old = optional(&target)?;
        if let Some(bytes) = &shared {
            names(bytes)?;
        }
        let mut state = guard.state()?;
        if db_hash(&old) != db_hash(&shared)
            && old.is_some()
            && state.tracked.get(id) != db_hash(&old).as_ref()
        {
            return Err("This game has its own Mii collection. Open Consoles → Wii → Miis to choose which collection to use. Nothing was replaced.".into());
        }
        if let Some(bytes) = &shared {
            if db_hash(&old) != db_hash(&shared) {
                if let Some(bytes) = &old {
                    backup(home, bytes)?;
                }
                write(&target, bytes)?;
            }
            state.tracked.insert(id.to_owned(), hash(bytes));
            guard.save_state(&state)?;
        }
        guard.save_journal(&Journal {
            game_id: id.to_owned(),
            base: db_hash(&shared),
            child: None,
            emulator_name: executable
                .file_stem()
                .and_then(|v| v.to_str())
                .ok_or("Missing emulator name")?
                .into(),
        })?;
        Ok(Some(Self { guard }))
    }
    pub(crate) fn started(&self, pid: u32) -> Result<()> {
        let mut journal = self.guard.journal()?.ok_or("Missing Mii session record")?;
        journal.child = Some((pid, "unknown".into()));
        self.guard.save_journal(&journal)?;
        // Record PID before querying; on failure, any live process at that PID blocks recovery.
        journal.child = Some((
            pid,
            process_identity(pid)?.unwrap_or_else(|| "exited".into()),
        ));
        self.guard.save_journal(&journal)
    }
    pub(crate) fn abort(self) -> Result<()> {
        self.guard.clear()
    }
    pub(crate) fn finish(&self) -> Result<()> {
        if let Some(journal) = self.guard.journal()? {
            self.guard.finish(&journal)?;
        }
        Ok(())
    }
}

/// Import replaces the shared collection after a backup; it never merges identities.
pub fn import_collection(home: &Path, source: &Path) -> Result<()> {
    let guard = Guard::acquire(home)?;
    guard.recover()?;
    let bytes = read(source, DB_SIZE)?;
    names(&bytes)?;
    let staged = root(home).join("import.dat");
    write(&staged, &bytes)?;
    let result = (|| {
        scan_update(home, &staged)?;
        if read(&staged, DB_SIZE)? != bytes {
            return Err("Mii import changed during scanning.".into());
        }
        if let Some(old) = optional(&master(home))? {
            backup(home, &old)?;
        }
        write(&master(home), &bytes)?;
        write(&root(home).join("enabled"), b"1")
    })();
    let _ = fs::remove_file(staged);
    result
}

pub fn export_collection(home: &Path, destination: &Path) -> Result<()> {
    let guard = Guard::acquire(home)?;
    guard.recover()?;
    let bytes = read(&master(home), DB_SIZE)?;
    names(&bytes)?;
    // Exports must not overwrite game data or any existing user file.
    plain_ancestors(destination)?;
    use std::io::Write;
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(destination)
        .map_err(|e| format!("Choose a new filename for the export: {e}"))?;
    file.write_all(&bytes)
        .and_then(|_| file.sync_all())
        .map_err(|e| e.to_string())
}

/// Explicit conflict resolution, used only after the user selects the shared collection.
pub fn use_shared_for_game(home: &Path, game: &Game) -> Result<()> {
    if game.system != "wii" || game.id != crate::path_id("wii", &game.path) {
        return Err("Invalid Wii game.".into());
    }
    let guard = Guard::acquire(home)?;
    guard.recover()?;
    let shared = read(&master(home), DB_SIZE)?;
    names(&shared)?;
    let target = game_database(home, game);
    if let Some(old) = optional(&target)? {
        backup(home, &old)?;
    }
    write(&target, &shared)?;
    let mut state = guard.state()?;
    state.tracked.insert(game.id.clone(), hash(&shared));
    guard.save_state(&state)
}

pub struct CollectionInfo {
    pub names: Vec<String>,
    pub channel: bool,
    pub backups: Vec<PathBuf>,
}
pub fn inspect(home: &Path) -> Result<CollectionInfo> {
    let guard = Guard::acquire(home)?;
    guard.recover()?;
    let names = optional(&master(home))?
        .map(|b| names(&b))
        .transpose()?
        .unwrap_or_default();
    let mut backups = Vec::new();
    let dir = backups_dir(home);
    plain_ancestors(&dir)?;
    if dir.is_dir() {
        for item in fs::read_dir(&dir).map_err(|e| e.to_string())? {
            let item = item.map_err(|e| e.to_string())?;
            if item.path().extension().is_some_and(|e| e == "dat") {
                backups.push(item.path());
            }
        }
    }
    backups.sort_by_key(|p| std::cmp::Reverse(fs::metadata(p).and_then(|m| m.modified()).ok()));
    Ok(CollectionInfo {
        names,
        channel: channel_path(home).is_file(),
        backups,
    })
}

pub fn separate_collections(home: &Path, games: &[Game]) -> Result<Vec<(Game, usize)>> {
    let guard = Guard::acquire(home)?;
    guard.recover()?;
    let shared = optional(&master(home))?;
    let state = guard.state()?;
    let mut collections = Vec::new();
    for game in games.iter().filter(|g| g.system == "wii") {
        if game.id != crate::path_id("wii", &game.path) {
            continue;
        }
        if let Some(bytes) = optional(&game_database(home, game))? {
            let digest = hash(&bytes);
            if Some(&digest) != db_hash(&shared).as_ref()
                && state.tracked.get(&game.id) != Some(&digest)
            {
                collections.push((game.clone(), names(&bytes)?.len()));
            }
        }
    }
    Ok(collections)
}

/// Resolve a failed final sync explicitly. The process must be known to have exited.
pub fn resolve_session(home: &Path, use_game: bool) -> Result<()> {
    let guard = Guard::acquire(home)?;
    let journal = guard.journal()?.ok_or("No Mii session needs recovery.")?;
    if let Some((pid, created)) = &journal.child {
        if process_active(*pid, created)? {
            return Err("Close the Wii game or Mii Channel first.".into());
        }
    } else {
        if journal.emulator_name.is_empty() {
            return Err("The interrupted session has no emulator identity. Contact support before replacing its Miis.".into());
        }
        #[cfg(windows)]
        if process_query("$ErrorActionPreference='Stop'; @(Get-Process | Where-Object { $_.ProcessName -eq $env:MULTICONSOLE_MII_PROCESS }).Count", &journal.emulator_name)? != "0" { return Err("Close all Wii emulator windows before recovering this collection.".into()); }
        #[cfg(not(windows))]
        return Err("Recovery requires Windows.".into());
    }
    let game_path = home.join("saves").join(&journal.game_id).join(DB_REL);
    let game = optional(&game_path)?;
    let shared = optional(&master(home))?;
    let chosen = if use_game { &game } else { &shared }.as_ref();
    if let Some(chosen) = chosen {
        names(chosen)?;
    } else if use_game {
        return Err(
            "The game didn't save a Mii collection. Choose Keep shared Miis to retry.".into(),
        );
    }
    if let Some(bytes) = &game {
        backup(home, bytes)?;
    }
    if let Some(bytes) = &shared {
        backup(home, bytes)?;
    }
    let mut state = guard.state()?;
    if let Some(chosen) = chosen {
        write(&master(home), chosen)?;
        write(&game_path, chosen)?;
        state.tracked.insert(journal.game_id, hash(chosen));
    } else {
        // Explicitly restore absence after backing up corrupt first-session output.
        if game.is_some() {
            plain_ancestors(&game_path)?;
            fs::remove_file(&game_path).map_err(|e| e.to_string())?;
        }
        state.tracked.remove(&journal.game_id);
    }
    guard.save_state(&state)?;
    guard.clear()
}

fn be32(bytes: &[u8], offset: usize) -> Result<usize> {
    Ok(u32::from_be_bytes(
        bytes
            .get(offset..offset + 4)
            .ok_or("Incomplete Mii Channel WAD")?
            .try_into()
            .map_err(|_| "Incomplete WAD")?,
    ) as usize)
}
fn align(n: usize) -> Result<usize> {
    n.checked_add(63)
        .map(|v| v & !63)
        .ok_or("Invalid WAD size".into())
}
fn validate_wad(bytes: &[u8]) -> Result<()> {
    if bytes.len() > MAX_WAD || bytes.len() < 32 || be32(bytes, 0)? != 32 || bytes[4..6] != *b"Is" {
        return Err("Select an original Wii Mii Channel WAD.".into());
    }
    let cert = be32(bytes, 8)?;
    let ticket = be32(bytes, 16)?;
    let tmd = be32(bytes, 20)?;
    let data = be32(bytes, 24)?;
    if ticket != 0x2a4
        || !(0x1e4..=64 * 1024).contains(&tmd)
        || data == 0
        || [cert, data, be32(bytes, 28)?].iter().any(|s| *s > MAX_WAD)
    {
        return Err("Invalid Mii Channel WAD sections.".into());
    }
    let ticket_start = 64 + align(cert)?;
    let tmd_start = ticket_start + align(ticket)?;
    let data_start = tmd_start + align(tmd)?;
    if data_start + align(data)? + be32(bytes, 28)? > bytes.len() {
        return Err("The Mii Channel WAD is incomplete.".into());
    }
    for (start, id_offset) in [(ticket_start, 0x1dc), (tmd_start, 0x18c)] {
        if be32(bytes, start)? != 0x0001_0001
            || bytes.get(start + id_offset..start + id_offset + 8)
                != Some(CHANNEL_ID.to_be_bytes().as_slice())
        {
            return Err(
                "This WAD isn't the Wii Mii Channel (HACA). Other channels aren't supported here."
                    .into(),
            );
        }
    }
    let count = u16::from_be_bytes(
        bytes[tmd_start + 0x1de..tmd_start + 0x1e0]
            .try_into()
            .map_err(|_| "Invalid TMD")?,
    ) as usize;
    let boot = &bytes[tmd_start + 0x1e0..tmd_start + 0x1e2];
    if count == 0 || 0x1e4 + count * 36 > tmd {
        return Err("Invalid Mii Channel content list.".into());
    }
    let mut total = 0usize;
    let mut found_boot = false;
    for record in bytes[tmd_start + 0x1e4..tmd_start + 0x1e4 + count * 36]
        .as_chunks::<36>()
        .0
    {
        found_boot |= &record[4..6] == boot;
        let size = u64::from_be_bytes(record[8..16].try_into().map_err(|_| "Invalid content")?);
        if size > MAX_WAD as u64 {
            return Err("Mii Channel content is too large.".into());
        }
        total = total
            .checked_add(align(size as usize)?)
            .ok_or("Invalid content sizes")?;
    }
    if !found_boot || total > align(data)? || total == 0 {
        return Err("Invalid Mii Channel content sizes or boot index.".into());
    }
    Ok(())
}
pub fn install_channel(home: &Path, source: &Path) -> Result<()> {
    let guard = Guard::acquire(home)?;
    guard.recover()?;
    let bytes = read(source, MAX_WAD)?;
    validate_wad(&bytes)?;
    let staged = root(home).join("channel-import.wad");
    write(&staged, &bytes)?;
    let result = (|| {
        scan_update(home, &staged)?;
        if read(&staged, MAX_WAD)? != bytes {
            return Err("Mii Channel changed during scanning.".into());
        }
        write(&channel_path(home), &bytes)?;
        write(&root(home).join("channel.sha256"), hash(&bytes).as_bytes())?;
        write(&root(home).join("enabled"), b"1")
    })();
    let _ = fs::remove_file(staged);
    result
}
pub fn channel_game(home: &Path, profile_id: &str) -> Result<Game> {
    let path = channel_path(home);
    let bytes = read(&path, MAX_WAD)?;
    validate_wad(&bytes)?;
    if read(&root(home).join("channel.sha256"), 64)? != hash(&bytes).as_bytes() {
        return Err("Mii Channel changed since its scan. Import it again before opening.".into());
    }
    Ok(Game {
        id: crate::path_id("wii", &path),
        title: "Mii Channel".into(),
        system: "wii".into(),
        profile_id: profile_id.into(),
        path,
        favorite: false,
        added_at: crate::now_seconds(),
        last_played: None,
    })
}

/// The channel can be operated without a real remote; game controls remain unchanged.
pub fn channel_settings(settings: &crate::Settings, keyboard: bool) -> crate::Settings {
    let mut settings = settings.clone();
    if keyboard {
        settings.wii_controls = crate::WiiControls::keyboard_preset();
        settings.wii_controls.keyboard_motion = false;
        settings.wii_controls.pointer_mode = 2;
        settings.wii_controls.continuous_scan = false;
    }
    settings
}

#[cfg(test)]
mod tests;
