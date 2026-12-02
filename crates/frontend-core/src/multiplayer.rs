//! Local-player metadata and lobby constraints. No title guessing or AI inference.
use crate::{detect_console, Game, Result};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    fs::File,
    io::{Read, Seek, SeekFrom},
    sync::OnceLock,
};

#[derive(Deserialize)]
struct Catalog {
    n64: HashMap<String, u8>,
    gamecube: HashMap<String, u8>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlayerLimit {
    pub players: u8,
    pub matched_id: String,
    pub source: &'static str,
    pub note: Option<&'static str>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LobbyOptions {
    #[serde(default)]
    pub wii: Option<crate::wii_stream::Setup>,
    pub players: u8,
    pub manual_limit: Option<u8>,
    /// None selects keyboard; 0–3 select a Windows XInput controller.
    pub host_controller: Option<u8>,
    pub guest_controllers: [i8; 3],
    #[serde(default)]
    pub use_console_profile: bool,
}
impl Default for LobbyOptions {
    fn default() -> Self {
        Self {
            wii: None,
            players: 2,
            manual_limit: None,
            host_controller: None,
            guest_controllers: [-1; 3],
            use_console_profile: false,
        }
    }
}

/// Run on a worker: N64 identification reads the cartridge once, normalizing byte order.
pub fn player_limit(game: &Game) -> Result<Option<PlayerLimit>> {
    if matches!(game.system.as_str(), "gb" | "gbc" | "gba" | "psp") {
        return Ok(Some(PlayerLimit { players: 1, matched_id: game.system.clone(), source: "Emulator capability", note: Some("One controller per game. Link-cable and handheld wireless play are separate from split-screen and are not supported here.") }));
    }
    static CATALOG: OnceLock<Catalog> = OnceLock::new();
    let catalog = CATALOG.get_or_init(|| {
        serde_json::from_str(include_str!("../../../resources/player-metadata.json"))
            .expect("bundled player metadata")
    });
    let Some((system, format)) = detect_console(&game.path)? else {
        return Ok(None);
    };
    if system != game.system {
        return Ok(None);
    }
    let mut file = File::open(&game.path).map_err(|e| e.to_string())?;
    let (key, map, source) = if system == "n64" {
        let length = file.metadata().map_err(|e| e.to_string())?.len();
        if length > 128 * 1024 * 1024 || length % 4 != 0 {
            return Ok(None);
        }
        let mut hash = crc32fast::Hasher::new();
        let mut buffer = [0u8; 65536];
        let mut remaining = length;
        while remaining > 0 {
            let count = remaining.min(buffer.len() as u64) as usize;
            file.read_exact(&mut buffer[..count])
                .map_err(|e| e.to_string())?;
            match format {
                "v64" => {
                    for word in buffer[..count].as_chunks_mut::<2>().0 {
                        word.swap(0, 1);
                    }
                }
                "n64" => {
                    for word in buffer[..count].as_chunks_mut::<4>().0 {
                        word.reverse();
                    }
                }
                "z64" => {}
                _ => return Ok(None),
            }
            hash.update(&buffer[..count]);
            remaining -= count as u64;
        }
        (
            format!("{:08X}", hash.finalize()),
            &catalog.n64,
            "Libretro local-player database · cartridge CRC",
        )
    } else if system == "gamecube" {
        let offset = match format {
            "iso" => 0,
            "rvz" => 0x58,
            _ => return Ok(None),
        };
        file.seek(SeekFrom::Start(offset))
            .map_err(|e| e.to_string())?;
        let mut id = [0u8; 6];
        file.read_exact(&mut id).map_err(|e| e.to_string())?;
        if !id
            .iter()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
        {
            return Ok(None);
        }
        (
            String::from_utf8(id.to_vec()).unwrap(),
            &catalog.gamecube,
            "GameTDB via Libretro · disc ID",
        )
    } else {
        return Ok(None);
    };
    Ok(map.get(&key).map(|&players| {
        let accessory = system == "gamecube" && matches!(&key[..3], "GZL" | "G4S" | "GCC");
        PlayerLimit {
            players: if accessory { 1 } else { players },
            matched_id: key,
            source,
            note: accessory.then_some("Multiplayer requires linked Game Boy Advance hardware. This launcher currently supports one standard GameCube player for this game."),
        }
    }))
}

/// Verified metadata is authoritative; unknown games require a deliberate manual limit.
pub fn validate_player_count(
    count: u8,
    metadata: Option<&PlayerLimit>,
    manual: Option<u8>,
) -> Result<()> {
    if !(2..=4).contains(&count) {
        return Err("LAN play needs 2–4 players, including the host.".into());
    }
    let limit = metadata
        .map(|m| m.players)
        .or(manual)
        .ok_or("Player limit unknown. Set the game's local player limit before hosting.")?;
    if !(1..=4).contains(&limit) {
        return Err("Choose a local player limit between 1 and 4.".into());
    }
    if count > limit {
        return Err(format!(
            "This game supports up to {limit} local player(s); {count} are selected."
        ));
    }
    Ok(())
}

/// Local slots describe controllers, not people in pass-and-play game modes.
pub fn validate_local_slots(
    slots: [bool; 4],
    metadata: Option<&PlayerLimit>,
    manual: Option<u8>,
) -> Result<()> {
    if !slots[0] {
        return Err("Assign a controller to Player 1.".into());
    }
    let last = slots.iter().rposition(|active| *active).unwrap();
    if slots[..=last].contains(&false) {
        return Err("Assign players in order, without an empty slot between them.".into());
    }
    let limit = metadata
        .map(|m| m.players)
        .or(manual)
        .ok_or("Choose how many controllers this game mode supports.")?;
    if !(1..=4).contains(&limit) {
        return Err("Choose a controller limit from 1 to 4.".into());
    }
    if last + 1 > usize::from(limit) {
        return Err(format!(
            "This game supports {limit} controller slot(s). Set the extra players to Not playing."
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn local_slots_allow_shared_remote_but_reject_gaps_and_excess_ports() {
        let two = PlayerLimit {
            players: 2,
            matched_id: "test".into(),
            source: "test",
            note: None,
        };
        assert!(validate_local_slots([true, false, false, false], None, Some(4)).is_ok());
        assert!(validate_local_slots([true, true, false, false], Some(&two), None).is_ok());
        assert!(validate_local_slots([true, false, false, true], Some(&two), Some(4)).is_err());
        assert!(validate_local_slots([true, true, true, false], Some(&two), Some(4)).is_err());
        assert!(validate_local_slots([false, true, false, false], None, Some(4)).is_err());
        assert!(validate_local_slots([true, false, false, false], None, None).is_err());
        assert!(validate_local_slots([true, false, false, false], None, Some(5)).is_err());
    }
    #[test]
    fn disc_identity_limits_survive_renaming_and_accessory_counts_are_capped() {
        let temp = tempfile::tempdir().unwrap();
        for (id, players, accessory) in [
            ("GM4E01", 4, false),
            ("GMSE01", 1, false),
            ("GZLE01", 1, true),
            ("G4SE01", 1, true),
            ("GCCE01", 1, true),
        ] {
            for rvz in [false, true] {
                let mut bytes = if rvz {
                    crate::console_detection::tests::rvz_fixture("gamecube")
                } else {
                    vec![0; 4096]
                };
                let offset = if rvz { 0x58 } else { 0 };
                bytes[offset..offset + 6].copy_from_slice(id.as_bytes());
                bytes[offset + 28..offset + 32].copy_from_slice(&0xc233_9f3du32.to_be_bytes());
                let path = temp.path().join(if rvz {
                    "misleading-name.rvz"
                } else {
                    "renamed.nkit.iso"
                });
                std::fs::write(&path, bytes).unwrap();
                let game = Game {
                    id: "fixture".into(),
                    title: "Unrelated title".into(),
                    system: "gamecube".into(),
                    profile_id: "test".into(),
                    path,
                    favorite: false,
                    added_at: 0,
                    last_played: None,
                };
                let limit = player_limit(&game).unwrap().unwrap();
                assert_eq!(limit.matched_id, id);
                assert_eq!(limit.players, players);
                assert_eq!(limit.note.is_some(), accessory);
                assert_eq!(
                    validate_player_count(4, Some(&limit), Some(4)).is_ok(),
                    players == 4
                );
            }
        }
    }
    #[test]
    fn known_limits_cannot_be_overridden_and_unknown_is_explicit() {
        let two = PlayerLimit {
            players: 2,
            matched_id: "test".into(),
            source: "test",
            note: None,
        };
        assert!(validate_player_count(3, Some(&two), Some(4)).is_err());
        assert!(validate_player_count(2, Some(&two), None).is_ok());
        assert!(validate_player_count(4, None, None).is_err());
        assert!(validate_player_count(4, None, Some(4)).is_ok());
        assert!(validate_player_count(5, None, Some(4)).is_err());
    }
}
