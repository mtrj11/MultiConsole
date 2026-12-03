//! Bounded container identification, not a full game integrity/playability check.
//! Layout references: Dolphin's docs/WiaAndRvz.md, DiscIO/WbfsBlob.{h,cpp},
//! and Exzap/ZArchive's zarchivecommon.h.
use crate::Result;
#[path = "disc_filesystems.rs"]
mod disc_filesystems;
use std::{
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::Path,
};

/// Read a validated Wii/GameCube disc ID without loading or uploading the game.
pub fn artwork_disc_id(path: &Path, expected: &str) -> Result<Option<String>> {
    if !matches!(expected, "wii" | "gamecube") {
        return Ok(None);
    }
    let Some((system, format)) = detect_console(path)? else {
        return Ok(None);
    };
    if system != expected {
        return Ok(None);
    }
    let mut file = File::open(path).map_err(|e| e.to_string())?;
    let offset = match format {
        "iso" => 0,
        "rvz" | "wia" => 0x58,
        "ciso" => 0x8000,
        "tgc" => u64::from(be32(&read_at::<4>(&mut file, 8)?)),
        "wbfs" => 1u64 << read_at::<12>(&mut file, 0)?[8],
        "gcz" => {
            let size = file.metadata().map_err(|e| e.to_string())?.len();
            return Ok(disc_id(&gcz_header(&mut file, size)?[..6]));
        }
        _ => return Ok(None),
    };
    let bytes = read_at::<6>(&mut file, offset)?;
    Ok(disc_id(&bytes))
}

fn disc_id(bytes: &[u8]) -> Option<String> {
    bytes
        .iter()
        .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
        .then(|| String::from_utf8(bytes.to_vec()).expect("ASCII disc ID"))
}

pub fn detect_console(path: &Path) -> Result<Option<(&'static str, &'static str)>> {
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if !matches!(
        ext.as_str(),
        "" | "stfs"
            | "con"
            | "live"
            | "pirs"
            | "pbp"
            | "exe"
            | "wad"
            | "gb"
            | "gbc"
            | "sgb"
            | "u1"
            | "ciso"
            | "gcz"
            | "wia"
            | "tgc"
            | "wud"
            | "wux"
            | "wuhb"
            | "gba"
            | "z64"
            | "v64"
            | "n64"
            | "bin"
            | "iso"
            | "gcm"
            | "wbfs"
            | "rvz"
            | "wua"
    ) {
        return Ok(None);
    }
    let mut file = File::open(path).map_err(|e| e.to_string())?;
    let size = file.metadata().map_err(|e| e.to_string())?.len();
    if matches!(ext.as_str(), "gb" | "gbc" | "sgb" | "gba" | "bin") {
        if let Some(system) = handheld(&mut file, size)? {
            return Ok(Some((system, system)));
        }
        if ext != "bin" {
            return Ok(None);
        }
    }
    if ext == "wua" {
        return wua(&mut file, size).map(|()| Some(("wiiu", "wua")));
    }
    if size < 32
        || (size < 4096 && !matches!(ext.as_str(), "gcz" | "pbp" | "tgc" | "wuhb" | "wia" | "rvz"))
    {
        return Ok(None);
    }
    let header = read_at::<32>(&mut file, 0)?;
    if ext == "wad" {
        let invalid = "This WAD is incomplete or is not a bootable Wii channel.";
        let len = |pos| u64::from(be32(&header[pos..]));
        let ticket = len(0).next_multiple_of(64)
            + len(8).next_multiple_of(64)
            + len(12).next_multiple_of(64);
        let tmd = ticket + len(16).next_multiple_of(64);
        if len(0) != 32
            || header[4..6] != *b"Is"
            || len(16) < 0x1e4
            || len(20) < 0x1e4
            || len(24) == 0
            || tmd + len(20).next_multiple_of(64) + len(24) > size
        {
            return Err(invalid.into());
        }
        let title = read_at::<8>(&mut file, tmd + 0x18c)?;
        if !matches!(be32(&title), 0x0001_0001 | 0x0001_0002 | 0x0001_0004)
            || read_at::<8>(&mut file, ticket + 0x1dc)? != title
        {
            return Err(invalid.into());
        }
        return Ok(Some(("wii", "wad")));
    }
    if matches!(ext.as_str(), "" | "stfs" | "con" | "live" | "pirs") {
        // XContent metadata includes the title type and the number of SVOD fragments.
        if size >= 0xa000 && matches!(&header[..4], b"CON " | b"LIVE" | b"PIRS") {
            let meta = read_at::<12>(&mut file, 0x340)?;
            if (0x971a..=size).contains(&u64::from(be32(&meta)))
                && matches!(be32(&meta[8..]), 1 | 2)
            {
                let volume = read_at::<16>(&mut file, 0x39d)?;
                let count = be32(&volume);
                match (be32(&meta[4..]), be32(&volume[12..])) {
                    (0x000d_0000, 0) if count == 0 => return Ok(Some(("xbox360", "stfs"))),
                    (0x4000 | 0x7000, 1) if count >= 1 => {
                        if count > 1 {
                            validate_xbox_fragments(path, count)?;
                        }
                        return Ok(Some(("xbox360", "stfs")));
                    }
                    _ => {}
                }
            }
        }
        return Ok(None);
    }
    if ext == "exe" {
        let bytes = u64::from(u32::from_le_bytes(header[28..32].try_into().unwrap()));
        return Ok(
            (&header[..8] == b"PS-X EXE" && bytes > 0 && bytes + 2048 <= size)
                .then_some(("ps1", "exe")),
        );
    }
    if ext == "pbp" {
        if &header[..4] != b"\0PBP" {
            return Err("Invalid PBP header.".into());
        }
        let table = read_at::<32>(&mut file, 8)?;
        let offsets: [u64; 8] = std::array::from_fn(|i| {
            u64::from(u32::from_le_bytes(
                table[4 * i..4 * i + 4].try_into().unwrap(),
            ))
        });
        if offsets[0] < 40 || offsets.windows(2).any(|v| v[0] > v[1]) || offsets[7] > size {
            return Err("Invalid PBP section offsets.".into());
        }
        if offsets[7] + 12 <= size {
            let tag = read_at::<12>(&mut file, offsets[7])?;
            if matches!(&tag, b"PSISOIMG0000" | b"PSTITLEIMG00") {
                return Ok(Some(("ps1", "pbp")));
            }
            if &tag[..8] == b"NPUMDIMG" {
                return Ok(Some(("psp", "pbp")));
            }
        }
        if offsets[6] + 4 <= offsets[7]
            && matches!(&read_at::<4>(&mut file, offsets[6])?, b"\x7fELF" | b"~PSP")
        {
            return Ok(Some(("psp", "pbp")));
        }
        return Ok(None);
    }
    match ext.as_str() {
        "ciso" => return ciso(&mut file, size),
        "gcz" => {
            let system = disc_system(&gcz_header(&mut file, size)?)
                .ok_or("GCZ contains no GameCube or Wii disc header.")?;
            return Ok(Some((system, "gcz")));
        }
        "tgc" => {
            let offset = u64::from(be32(&header[8..]));
            let fst = u64::from(be32(&header[16..]));
            let fst_size = u64::from(be32(&header[20..]));
            if be32(&header) != 0xae0f_38a2
                || offset < 56
                || offset + 32 > size
                || fst < offset
                || fst_size < 12
                || fst + fst_size > size
                || disc_system(&read_at::<32>(&mut file, offset)?) != Some("gamecube")
            {
                return Err("Invalid GameCube TGC header.".into());
            }
            return Ok(Some(("gamecube", "tgc")));
        }
        "wud" | "iso"
            if &header[..4] == b"WUP-"
                && size >= 0x10004
                && read_at::<4>(&mut file, 0x10000)? == [0xcc, 0x54, 0x9e, 0xb9] =>
        {
            return Ok(Some(("wiiu", "wud")))
        }
        "wux" => return wux(&mut file, size, &header).map(|()| Some(("wiiu", "wux"))),
        "wuhb" => return wuhb(&mut file, size).map(|()| Some(("wiiu", "wuhb"))),
        "wud" => return Err("Invalid Wii U disc header.".into()),
        _ => {}
    }
    if &header[..4] == b"WBFS" {
        return wbfs(&mut file, size, &header).map(|()| Some(("wii", "wbfs")));
    }
    if matches!(&header[..4], b"RVZ\x01" | b"WIA\x01") {
        return wia_rvz(&mut file, size, &header[..4] == b"RVZ\x01");
    }
    // A named container must not silently fall through to raw-disc detection.
    if matches!(ext.as_str(), "wbfs" | "rvz" | "wia") {
        return Err(format!("Invalid {} signature.", ext.to_uppercase()));
    }
    let n64 = match &header[..4] {
        [0x80, 0x37, 0x12, 0x40] => Some("z64"),
        [0x37, 0x80, 0x40, 0x12] if size % 2 == 0 => Some("v64"),
        [0x40, 0x12, 0x37, 0x80] if size % 4 == 0 => Some("n64"),
        _ => None,
    };
    if let Some(ext) = n64 {
        return Ok(Some(("n64", ext)));
    }
    if let Some(system) = disc_system(&header) {
        return Ok(Some((system, "iso")));
    }
    if ext == "iso" {
        return disc_filesystems::identify(&mut file, size)
            .map(|system| system.map(|s| (s, "iso")));
    }
    Ok(None)
}

// Cartridge identity only, not a ROM integrity check. Offsets/signatures follow
// mGBA src/{gb,gba}/gb{,a}.c; checksums reject renamed data and broken headers.
fn handheld(file: &mut File, size: u64) -> Result<Option<&'static str>> {
    if !(0x150..=32 * 1024 * 1024).contains(&size) {
        return Ok(None);
    }
    let h = read_at::<0x150>(file, 0)?;
    if size >= 16384 && h[0x104..0x108] == [0xce, 0xed, 0x66, 0x66] {
        let checksum = h[0x134..0x14d]
            .iter()
            .fold(0u8, |sum, b| sum.wrapping_sub(*b).wrapping_sub(1));
        if checksum == h[0x14d] {
            return Ok(Some(if h[0x143] & 0x80 != 0 { "gbc" } else { "gb" }));
        }
    }
    if h[3] == 0xea && h[0xb2] == 0x96 {
        let checksum = h[0xa0..0xbd]
            .iter()
            .fold(0u8, |sum, b| sum.wrapping_sub(*b))
            .wrapping_sub(0x19);
        if checksum == h[0xbd] {
            return Ok(Some("gba"));
        }
    }
    Ok(None)
}

#[cfg(test)]
mod handheld_tests {
    use super::*;
    #[test]
    fn header_detection_does_not_trust_filename_and_rejects_damage() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("misnamed.gba");
        let mut data = vec![0; 32768];
        data[0x104..0x108].copy_from_slice(&[0xce, 0xed, 0x66, 0x66]);
        for (flag, system) in [(0, "gb"), (0x80, "gbc"), (0xc0, "gbc")] {
            data[0x143] = flag;
            data[0x14d] = data[0x134..0x14d]
                .iter()
                .fold(0u8, |sum, b| sum.wrapping_sub(*b).wrapping_sub(1));
            std::fs::write(&path, &data).unwrap();
            assert_eq!(detect_console(&path).unwrap(), Some((system, system)));
        }
        data[0x14d] ^= 1;
        std::fs::write(&path, &data).unwrap();
        assert_eq!(detect_console(&path).unwrap(), None);
        data.fill(0);
        data[3] = 0xea;
        data[0xb2] = 0x96;
        data[0xbd] = data[0xa0..0xbd]
            .iter()
            .fold(0u8, |sum, b| sum.wrapping_sub(*b))
            .wrapping_sub(0x19);
        std::fs::write(&path, &data).unwrap();
        assert_eq!(detect_console(&path).unwrap(), Some(("gba", "gba")));
        data[0xbd] ^= 1;
        std::fs::write(&path, &data).unwrap();
        assert_eq!(detect_console(&path).unwrap(), None);
        std::fs::write(&path, [0; 12]).unwrap();
        assert_eq!(detect_console(&path).unwrap(), None);
    }
}

fn read_at<const N: usize>(file: &mut File, offset: u64) -> Result<[u8; N]> {
    let mut bytes = [0; N];
    file.seek(SeekFrom::Start(offset))
        .and_then(|_| file.read_exact(&mut bytes))
        .map_err(|e| format!("Cannot read game metadata: {e}"))?;
    Ok(bytes)
}
fn be32(bytes: &[u8]) -> u32 {
    u32::from_be_bytes(bytes[..4].try_into().unwrap())
}
fn be64(bytes: &[u8]) -> u64 {
    u64::from_be_bytes(bytes[..8].try_into().unwrap())
}

pub(crate) fn xbox_data_dir(header: &Path) -> std::path::PathBuf {
    let mut name = header.as_os_str().to_owned();
    name.push(".data");
    name.into()
}

fn validate_xbox_fragments(header: &Path, count: u32) -> Result<()> {
    let invalid =
        "Incomplete Xbox 360 game. Import the package header and its .data folder in one archive.";
    if count > 4096 {
        return Err(invalid.into());
    }
    let directory = xbox_data_dir(header);
    let parts = std::fs::read_dir(directory).map_err(|_| invalid.to_owned())?;
    let mut found = 0;
    for part in parts {
        let part = part.map_err(|_| invalid.to_owned())?;
        let name = part.file_name().to_string_lossy().to_ascii_lowercase();
        if !part.file_type().is_ok_and(|f| f.is_file())
            || part.metadata().map_err(|_| invalid.to_owned())?.len() == 0
            || !name
                .strip_prefix("data")
                .is_some_and(|s| s.len() == 4 && s.bytes().all(|b| b.is_ascii_hexdigit()))
        {
            return Err(invalid.into());
        }
        found += 1;
        if found > count {
            return Err(invalid.into());
        }
    }
    if found != count {
        return Err(invalid.into());
    }
    Ok(())
}
fn disc_system(header: &[u8]) -> Option<&'static str> {
    match (
        header[24..28] == [0x5d, 0x1c, 0x9e, 0xa3],
        header[28..32] == [0xc2, 0x33, 0x9f, 0x3d],
    ) {
        (true, false) => Some("wii"),
        (false, true) => Some("gamecube"),
        _ => None,
    }
}

// Dolphin CISO stores only occupied logical blocks, in order after the map.
// PSP CSO starts with the same four bytes but has a different index.
fn ciso(file: &mut File, size: u64) -> Result<Option<(&'static str, &'static str)>> {
    let invalid = "Invalid GameCube/Wii CISO block map or incomplete disc image.";
    let h = read_at::<0x8000>(file, 0)?;
    let block = u64::from(u32::from_le_bytes(h[4..8].try_into().unwrap()));
    let map = &h[8..];
    if &h[..4] != b"CISO" || block < 32 || map[0] != 1 || map.iter().any(|&b| b > 1) {
        return Err(invalid.into());
    }
    let used = map.iter().filter(|&&b| b == 1).count() as u64;
    let payload_end = 0x8000 + used * block;
    // NKit appends recovery metadata after the last mapped block. Dolphin
    // reads only the mapped blocks; keep the trailer in the imported copy.
    if size < payload_end
        || (size != payload_end
            && (size - payload_end < 8
                || !read_at::<8>(file, payload_end)?.starts_with(b"NKIT  v")))
    {
        return Err(invalid.into());
    }
    let system = disc_system(&read_at::<32>(file, 0x8000)?).ok_or(invalid)?;
    Ok(Some((system, "ciso")))
}

fn gcz_header(file: &mut File, size: u64) -> Result<[u8; 32]> {
    let invalid = "Invalid GCZ block header or incomplete disc image.";
    let h = read_at::<32>(file, 0)?;
    let packed = u64::from_le_bytes(h[8..16].try_into().unwrap());
    let logical = u64::from_le_bytes(h[16..24].try_into().unwrap());
    let block = u64::from(u32::from_le_bytes(h[24..28].try_into().unwrap()));
    let count = u64::from(u32::from_le_bytes(h[28..32].try_into().unwrap()));
    let data = 32 + count * 12;
    if h[..4] != [1, 0xc0, 0x0b, 0xb1]
        || !(32..=16 * 1024 * 1024).contains(&block)
        || logical < 32
        || count != logical.div_ceil(block)
        || data.checked_add(packed) != Some(size)
    {
        return Err(invalid.into());
    }
    let first = u64::from_le_bytes(read_at::<8>(file, 32)?);
    let raw = 1_u64 << 63;
    let end = if count == 1 {
        packed
    } else {
        u64::from_le_bytes(read_at::<8>(file, 40)?) & !raw
    };
    if first & !raw != 0 || end == 0 || end > block || end > packed {
        return Err(invalid.into());
    }
    if first & raw != 0 {
        if end != block {
            return Err(invalid.into());
        }
        return read_at::<32>(file, data);
    }
    file.seek(SeekFrom::Start(data))
        .map_err(|e| e.to_string())?;
    let mut header = [0; 32];
    flate2::read::ZlibDecoder::new(file.take(end))
        .read_exact(&mut header)
        .map_err(|_| invalid.to_owned())?;
    Ok(header)
}

fn wux(file: &mut File, size: u64, h: &[u8]) -> Result<()> {
    let invalid = "Invalid Wii U WUX sector table.";
    let sector = u64::from(u32::from_le_bytes(h[8..12].try_into().unwrap()));
    let logical = u64::from_le_bytes(h[16..24].try_into().unwrap());
    if h[..8] != *b"WUX0\x2e\xd0\x99\x10"
        || !sector.is_power_of_two()
        || !(256..0x1000_0000).contains(&sector)
        || !(0x10004..=32 * 1024 * 1024 * 1024).contains(&logical)
    {
        return Err(invalid.into());
    }
    let data = (32 + 4 * logical.div_ceil(sector)).next_multiple_of(sector);
    for (offset, magic) in [(0u64, *b"WUP-"), (0x10000, [0xcc, 0x54, 0x9e, 0xb9])] {
        let index = u64::from(u32::from_le_bytes(read_at::<4>(
            file,
            32 + 4 * (offset / sector),
        )?));
        let physical = data + index * sector + offset % sector;
        if physical + 4 > size || read_at::<4>(file, physical)? != magic {
            return Err(invalid.into());
        }
    }
    Ok(())
}

fn wuhb(file: &mut File, size: u64) -> Result<()> {
    let invalid = "Invalid Wii U homebrew bundle header.";
    let h = read_at::<80>(file, 0)?;
    let len = u64::from(be32(&h[4..]));
    if &h[..4] != b"WUHB" || !(80..=size).contains(&len) || !(len..size).contains(&be64(&h[72..])) {
        return Err(invalid.into());
    }
    for table in h[8..72].as_chunks::<16>().0 {
        let offset = be64(table);
        let bytes = be64(&table[8..]);
        if offset < len || offset > size || bytes == 0 || bytes > size - offset {
            return Err(invalid.into());
        }
    }
    Ok(())
}

fn wbfs(file: &mut File, size: u64, header: &[u8]) -> Result<()> {
    let invalid = "Invalid or incomplete WBFS disc. For a split game, import the .wbfs and all numbered parts together in one archive.";
    let hd_shift = header[8];
    let wbfs_shift = header[9];
    if !(9..=16).contains(&hd_shift) || !(15..=31).contains(&wbfs_shift) || hd_shift > wbfs_shift {
        return Err(invalid.into());
    }
    let sector = 1_u64 << hd_shift;
    let block = 1_u64 << wbfs_shift;
    if u64::from(be32(&header[4..])) * sector != size || size < block * 2 {
        return Err(invalid.into());
    }
    let mut slots = vec![0; sector as usize - 12];
    file.seek(SeekFrom::Start(12))
        .and_then(|_| file.read_exact(&mut slots))
        .map_err(|e| e.to_string())?;
    if slots[0] == 0 || slots[1..].iter().any(|&s| s != 0) {
        return Err(invalid.into());
    }
    let disc = read_at::<256>(file, sector)?;
    if disc_system(&disc) != Some("wii") {
        return Err(invalid.into());
    }
    let blocks = (286_864_u64 * 0x8000).div_ceil(block);
    let mut mapping = vec![0; blocks as usize * 2];
    if sector + 256 + mapping.len() as u64 > block {
        return Err(invalid.into());
    }
    file.read_exact(&mut mapping).map_err(|e| e.to_string())?;
    for entry in mapping.as_chunks::<2>().0 {
        let physical = u64::from(u16::from_be_bytes([entry[0], entry[1]]));
        if physical != 0 && (physical + 1) * block > size {
            return Err(invalid.into());
        }
    }
    let first = u64::from(u16::from_be_bytes([mapping[0], mapping[1]]));
    if first == 0 || read_at::<32>(file, first * block)? != disc[..32] {
        return Err(invalid.into());
    }
    Ok(())
}

pub(crate) fn validate_split_wbfs(first: &Path, total: u64) -> Result<()> {
    let mut file = File::open(first).map_err(|e| e.to_string())?;
    let header = read_at::<32>(&mut file, 0)?;
    if &header[..4] != b"WBFS" {
        return Err("Invalid WBFS header.".into());
    }
    wbfs(&mut file, total, &header)
}

fn wia_rvz(file: &mut File, size: u64, rvz: bool) -> Result<Option<(&'static str, &'static str)>> {
    let invalid = "Invalid or unsupported WIA/RVZ header or conflicting console metadata.";
    let header = read_at::<0x48>(file, 0)?;
    let disc_size = u64::from(be32(&header[12..]));
    let version = be32(&header[4..]);
    let compatible = be32(&header[8..]);
    if compatible > 0x0100_0000
        || version < if rvz { 0x0003_0000 } else { 0x0008_0000 }
        || version < compatible
        || disc_size < 0xd5
        || disc_size > size - 0x48
        || be64(&header[44..]) != size
        || be64(&header[36..]) < 4096
    {
        return Err(invalid.into());
    }
    let disc = read_at::<0xd5>(file, 0x48)?;
    let kind = match be32(&disc) {
        1 => "gamecube",
        2 => "wii",
        _ => return Err(invalid.into()),
    };
    let compression = be32(&disc[4..]);
    let chunk = be32(&disc[12..]);
    if !(if rvz {
        matches!(compression, 0 | 2..=5)
    } else {
        compression <= 4 && chunk.is_multiple_of(0x20_0000)
    }) || disc[0xd4] > 7
        || disc_size < 0xd5 + u64::from(disc[0xd4])
        || chunk < 32768
        || (chunk < 0x20_0000 && !chunk.is_power_of_two())
        || (chunk >= 0x20_0000 && !chunk.is_multiple_of(0x20_0000))
        || disc_system(&disc[16..]) != Some(kind)
    {
        return Err(invalid.into());
    }
    Ok(Some((kind, if rvz { "rvz" } else { "wia" })))
}

fn wua(file: &mut File, size: u64) -> Result<()> {
    const INVALID: &str = "Invalid or unsupported WUA metadata. Expected a Wii U archive with one base game; update-only, DLC-only and multi-game archives need manual setup.";
    if size <= 144 {
        return Err(INVALID.into());
    }
    let footer = read_at::<144>(file, size - 144)?;
    if be32(&footer[140..]) != 0x169f_52d6
        || be32(&footer[136..]) != 0x61bf_3a01
        || be64(&footer[128..]) != size
    {
        return Err(INVALID.into());
    }
    let mut sections = Vec::new();
    for field in footer[..96].as_chunks::<16>().0 {
        let offset = be64(field);
        let length = be64(&field[8..]);
        if offset > size - 144 || length > size - 144 - offset {
            return Err(INVALID.into());
        }
        if length > 0
            && sections
                .iter()
                .any(|&(a, n)| offset < a + n && a < offset + length)
        {
            return Err(INVALID.into());
        }
        sections.push((offset, length));
    }
    if sections[0].1 == 0
        || sections[1].1 == 0
        || sections[1].1 % 40 != 0
        || sections[3].1 < 16
        || sections[3].1 % 16 != 0
    {
        return Err(INVALID.into());
    }
    // At most 32 MiB of metadata, with no game-payload decompression.
    let mut read_section = |index: usize| -> Result<Vec<u8>> {
        let (offset, length) = sections[index];
        if length > 16 * 1024 * 1024 {
            return Err(
                "WUA metadata exceeds the automatic detection limit. Use manual import.".into(),
            );
        }
        let mut bytes = vec![0; length as usize];
        file.seek(SeekFrom::Start(offset))
            .and_then(|_| file.read_exact(&mut bytes))
            .map_err(|e| e.to_string())?;
        Ok(bytes)
    };
    let names = read_section(2)?;
    let tree = read_section(3)?;
    let record = |index: usize| -> &[u8] { &tree[index * 16..(index + 1) * 16] };
    let name = |index: usize| -> Result<&[u8]> {
        let offset = (be32(record(index)) & 0x7fff_ffff) as usize;
        if offset == 0x7fff_ffff {
            return Ok(&[]);
        }
        let first = *names.get(offset).ok_or(INVALID)?;
        let (length, start) = if first & 0x80 != 0 {
            (
                usize::from(first & 0x7f)
                    | (usize::from(*names.get(offset + 1).ok_or(INVALID)?) << 7),
                offset + 2,
            )
        } else {
            (usize::from(first), offset + 1)
        };
        names
            .get(start..start + length)
            .ok_or_else(|| INVALID.into())
    };
    let children = |index: usize| -> Result<std::ops::Range<usize>> {
        let entry = record(index);
        if be32(entry) & 0x8000_0000 != 0 {
            return Err(INVALID.into());
        }
        let start = be32(&entry[4..]) as usize;
        let count = be32(&entry[8..]) as usize;
        let end = start.checked_add(count).ok_or(INVALID)?;
        if end > tree.len() / 16 || (count > 0 && start <= index) {
            return Err(INVALID.into());
        }
        Ok(start..end)
    };
    if !name(0)?.is_empty() {
        return Err(INVALID.into());
    }
    let root = children(0)?;
    if root.len() > 4096 {
        return Err(INVALID.into());
    }
    let mut seen = std::collections::HashSet::new();
    let mut base = None;
    let mut placeholder_title_id = false;
    for index in root.clone() {
        let entry_name = name(index)?;
        if entry_name.is_empty() || !seen.insert(entry_name.to_ascii_lowercase()) {
            return Err(INVALID.into());
        }
        if be32(record(index)) & 0x8000_0000 != 0 {
            continue;
        }
        let Ok(text) = std::str::from_utf8(entry_name) else {
            continue;
        };
        let Some((id, version)) = text.split_once("_v") else {
            continue;
        };
        if id.len() != 16
            || !id.bytes().all(|b| b.is_ascii_hexdigit())
            || version.parse::<u16>().is_err()
            || version.is_empty()
            || !version.bytes().all(|b| b.is_ascii_digit())
            || (version.len() > 1 && version.starts_with('0'))
        {
            continue;
        }
        let id = u64::from_str_radix(id, 16).map_err(|_| INVALID)?;
        let kind = (id >> 32) & 255;
        if id != 0 && id >> 48 != 5 && matches!(kind, 0 | 2 | 0x10 | 0x30) {
            return Err(INVALID.into());
        }
        if id != 0 && id >> 48 != 5 {
            continue;
        }
        // Some WUA writers use a zero-ID root; Cemu selects it as a base and
        // reads the actual title metadata from XML. Require extra layout evidence.
        if id == 0 && version != "0" {
            return Err(INVALID.into());
        }
        if matches!(kind, 0x10 | 0x30) {
            return Err(INVALID.into());
        }
        if matches!(kind, 0 | 2) && base.replace(index).is_some() {
            return Err(INVALID.into());
        }
        if id == 0 {
            placeholder_title_id = true;
        }
    }
    let title = children(base.ok_or(INVALID)?)?;
    if title.len() > 4096 || (!title.is_empty() && title.start < root.end) {
        return Err(INVALID.into());
    }
    let mut found = [false; 3];
    let mut directories = [0; 3];
    seen.clear();
    for index in title {
        let entry_name = name(index)?;
        if entry_name.is_empty() || !seen.insert(entry_name.to_ascii_lowercase()) {
            return Err(INVALID.into());
        }
        for (slot, required) in [b"code".as_slice(), b"content", b"meta"].iter().enumerate() {
            if entry_name.eq_ignore_ascii_case(required) {
                children(index)?;
                found[slot] = true;
                directories[slot] = index;
            }
        }
    }
    if !found.iter().all(|&v| v) {
        return Err(INVALID.into());
    }
    if placeholder_title_id {
        let mut files = [None; 4];
        for (directory, is_code) in [(directories[0], true), (directories[2], false)] {
            let entries = children(directory)?;
            if entries.len() > 4096 {
                return Err(INVALID.into());
            }
            for index in entries {
                let entry = record(index);
                let valid_file = be32(entry) & 0x8000_0000 != 0
                    && (be32(&entry[8..]) != 0 || be32(&entry[12..]) & 0xffff_0000 != 0);
                let filename = name(index)?;
                if is_code {
                    if filename.eq_ignore_ascii_case(b"app.xml") {
                        files[0].get_or_insert(valid_file);
                    }
                    if filename.eq_ignore_ascii_case(b"cos.xml") {
                        files[1].get_or_insert(valid_file);
                    }
                    if valid_file && filename.to_ascii_lowercase().ends_with(b".rpx") {
                        files[2] = Some(true);
                    }
                } else if filename.eq_ignore_ascii_case(b"meta.xml") {
                    files[3].get_or_insert(valid_file);
                }
            }
        }
        if !files.iter().all(|&v| v == Some(true)) {
            return Err(INVALID.into());
        }
    }
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::fs;

    fn put32(bytes: &mut [u8], offset: usize, value: u32) {
        bytes[offset..offset + 4].copy_from_slice(&value.to_be_bytes());
    }
    fn put64(bytes: &mut [u8], offset: usize, value: u64) {
        bytes[offset..offset + 8].copy_from_slice(&value.to_be_bytes());
    }

    #[test]
    fn artwork_ids_require_valid_container_console_and_safe_id() {
        let dir = tempfile::tempdir().unwrap();
        for system in ["wii", "gamecube"] {
            for format in ["iso", "rvz"] {
                let mut bytes = if format == "rvz" {
                    rvz_fixture(system)
                } else {
                    vec![0; 4096]
                };
                let offset = if format == "rvz" { 0x58 } else { 0 };
                let id = if system == "wii" {
                    b"RSPE01"
                } else {
                    b"GZLE01"
                };
                bytes[offset..offset + 6].copy_from_slice(id);
                put32(
                    &mut bytes,
                    offset + if system == "wii" { 24 } else { 28 },
                    if system == "wii" {
                        0x5d1c_9ea3
                    } else {
                        0xc233_9f3d
                    },
                );
                let path = dir.path().join(format!("game.{format}"));
                fs::write(&path, &bytes).unwrap();
                assert_eq!(
                    artwork_disc_id(&path, system).unwrap().as_deref(),
                    Some(std::str::from_utf8(id).unwrap())
                );
                let other = if system == "wii" { "gamecube" } else { "wii" };
                assert_eq!(artwork_disc_id(&path, other).unwrap(), None);
                bytes[offset] = b'/';
                fs::write(&path, bytes).unwrap();
                assert_eq!(artwork_disc_id(&path, system).unwrap(), None);
            }
        }
        let mut bytes = wbfs_fixture();
        bytes[512..518].copy_from_slice(b"RSPE01");
        bytes[0x20_0000..0x20_0006].copy_from_slice(b"RSPE01");
        let path = dir.path().join("game.wbfs");
        fs::write(&path, &bytes).unwrap();
        assert_eq!(
            artwork_disc_id(&path, "wii").unwrap().as_deref(),
            Some("RSPE01")
        );
        assert_eq!(artwork_disc_id(&path, "gamecube").unwrap(), None);
        bytes[8] = 63;
        fs::write(&path, bytes).unwrap();
        assert!(artwork_disc_id(&path, "wii").is_err());
    }

    pub(crate) fn wbfs_fixture() -> Vec<u8> {
        let mut bytes = vec![0; 4 * 1024 * 1024];
        bytes[..4].copy_from_slice(b"WBFS");
        let count = bytes.len() as u32 / 512;
        put32(&mut bytes, 4, count);
        bytes[8] = 9;
        bytes[9] = 21;
        bytes[12] = 1;
        bytes[536..540].copy_from_slice(&[0x5d, 0x1c, 0x9e, 0xa3]);
        bytes[769] = 1;
        let disc = bytes[512..544].to_vec();
        bytes[0x20_0000..0x20_0020].copy_from_slice(&disc);
        bytes
    }
    pub(crate) fn rvz_fixture(system: &str) -> Vec<u8> {
        let mut bytes = vec![0; 4096];
        bytes[..4].copy_from_slice(b"RVZ\x01");
        put32(&mut bytes, 4, 0x0100_0000);
        put32(&mut bytes, 8, 0x0100_0000);
        put32(&mut bytes, 12, 0xdc);
        put64(&mut bytes, 36, 0x1000_0000);
        put64(&mut bytes, 44, 4096);
        put32(&mut bytes, 0x48, if system == "wii" { 2 } else { 1 });
        put32(&mut bytes, 0x4c, 5);
        put32(&mut bytes, 0x54, 0x20_0000);
        if system == "wii" {
            put32(&mut bytes, 0x58 + 24, 0x5d1c_9ea3);
        } else {
            put32(&mut bytes, 0x58 + 28, 0xc233_9f3d);
        }
        bytes
    }
    pub(crate) fn wua_fixture(titles: &[&str]) -> Vec<u8> {
        let mut bytes = vec![0; 4096];
        let mut names = vec![0];
        let mut offsets = Vec::new();
        for text in titles.iter().copied().chain(["code", "content", "meta"]) {
            offsets.push(names.len() as u32);
            names.push(text.len() as u8);
            names.extend_from_slice(text.as_bytes());
        }
        bytes[1100..1100 + names.len()].copy_from_slice(&names);
        let tree = 2048;
        put32(&mut bytes, tree + 4, 1);
        put32(&mut bytes, tree + 8, titles.len() as u32);
        for index in 0..titles.len() {
            let start = 1 + titles.len() + index * 3;
            let base = tree + (index + 1) * 16;
            put32(&mut bytes, base, offsets[index]);
            put32(&mut bytes, base + 4, start as u32);
            put32(&mut bytes, base + 8, 3);
            for slot in 0..3 {
                put32(
                    &mut bytes,
                    tree + (start + slot) * 16,
                    offsets[titles.len() + slot],
                );
            }
        }
        let footer = 4096 - 144;
        for (slot, (offset, len)) in [
            (0, 1024),
            (1024, 40),
            (1100, names.len() as u64),
            (tree as u64, ((1 + titles.len() * 4) * 16) as u64),
        ]
        .into_iter()
        .enumerate()
        {
            put64(&mut bytes, footer + slot * 16, offset);
            put64(&mut bytes, footer + slot * 16 + 8, len);
        }
        put64(&mut bytes, footer + 128, 4096);
        put32(&mut bytes, footer + 136, 0x61bf_3a01);
        put32(&mut bytes, footer + 140, 0x169f_52d6);
        bytes
    }

    fn zero_id_wua_fixture() -> Vec<u8> {
        let mut bytes = wua_fixture(&["0000000000000000_v0"]);
        let footer = 3952;
        let mut length = be64(&bytes[footer + 40..]) as usize;
        let mut offsets = Vec::new();
        for text in ["app.xml", "cos.xml", "Zelda.rpx", "meta.xml"] {
            offsets.push(length as u32);
            bytes[1100 + length] = text.len() as u8;
            bytes[1101 + length..1101 + length + text.len()].copy_from_slice(text.as_bytes());
            length += 1 + text.len();
        }
        put64(&mut bytes, footer + 40, length as u64);
        put64(&mut bytes, footer + 56, 10 * 16);
        put32(&mut bytes, 2048 + 2 * 16 + 4, 5);
        put32(&mut bytes, 2048 + 2 * 16 + 8, 4);
        put32(&mut bytes, 2048 + 4 * 16 + 4, 9);
        put32(&mut bytes, 2048 + 4 * 16 + 8, 1);
        // Duplicate app.xml as in the supplied WUA; Cemu resolves the first.
        for (index, name) in [(5, 0), (6, 1), (7, 2), (8, 0), (9, 3)] {
            put32(&mut bytes, 2048 + index * 16, 0x8000_0000 | offsets[name]);
            put32(&mut bytes, 2048 + index * 16 + 8, 1);
        }
        bytes
    }

    #[test]
    fn zero_id_wua_requires_typed_nonempty_files_and_first_match_xml() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("placeholder.wua");
        fs::write(&path, zero_id_wua_fixture()).unwrap();
        assert_eq!(detect_console(&path).unwrap(), Some(("wiiu", "wua")));
        fs::write(&path, wua_fixture(&["0000000000000000_v0"])).unwrap();
        assert!(detect_console(&path).is_err());
        fs::write(
            &path,
            wua_fixture(&["0000000000000000_v0", "000500001019e500_v0"]),
        )
        .unwrap();
        assert!(detect_console(&path).is_err());
        for variant in 0..4 {
            let mut bytes = zero_id_wua_fixture();
            match variant {
                0 => put32(&mut bytes, 2048 + 5 * 16 + 8, 0), // Later good app.xml must not mask this.
                1 => {
                    let name = be32(&bytes[2048 + 5 * 16..]) & 0x7fff_ffff;
                    put32(&mut bytes, 2048 + 5 * 16, name);
                }
                2 => put32(&mut bytes, 2048 + 7 * 16 + 8, 0),
                _ => put32(&mut bytes, 2048 + 9 * 16 + 8, 0),
            }
            fs::write(&path, bytes).unwrap();
            assert!(detect_console(&path).is_err());
        }
    }

    #[test]
    fn identifies_containers_without_filename_console_guesses() {
        let temp = tempfile::tempdir().unwrap();
        for (bytes, name, expected) in [
            (wbfs_fixture(), "Not-a-Wii-title.WBFS", ("wii", "wbfs")),
            (
                rvz_fixture("gamecube"),
                "Wii-labelled.rvz",
                ("gamecube", "rvz"),
            ),
            (rvz_fixture("wii"), "GameCube-labelled.RVZ", ("wii", "rvz")),
            (
                wua_fixture(&[
                    "000500001019e500_v0",
                    "0005000e1019e500_v2",
                    "0005000c1019e500_v0",
                ]),
                "Game.WUA",
                ("wiiu", "wua"),
            ),
        ] {
            let path = temp.path().join(name);
            fs::write(&path, bytes).unwrap();
            assert_eq!(detect_console(&path).unwrap(), Some(expected));
        }
    }

    #[test]
    fn wbfs_rejects_split_multi_game_and_out_of_bounds_mappings() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("game.wbfs");
        for variant in 0..6 {
            let mut bytes = wbfs_fixture();
            match variant {
                0 => {
                    bytes.pop();
                }
                1 => bytes[13] = 1,
                2 => bytes[8] = 255,
                3 => bytes[769] = 3,
                4 => bytes[0x20_0018] = 0,
                _ => bytes[12] = 0,
            }
            fs::write(&path, bytes).unwrap();
            assert!(detect_console(&path).is_err(), "variant {variant}");
        }
    }

    #[test]
    fn rvz_rejects_truncation_conflicting_metadata_and_invalid_shifts() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("game.rvz");
        for variant in 0..8 {
            let mut bytes = rvz_fixture("wii");
            match variant {
                0 => put32(&mut bytes, 0x48, 1),
                1 => put64(&mut bytes, 44, 8192),
                2 => put32(&mut bytes, 12, u32::MAX),
                3 => put32(&mut bytes, 0x54, 32769),
                4 => put32(&mut bytes, 8, 0x0200_0000),
                5 => {
                    put32(&mut bytes, 4, 0);
                    put32(&mut bytes, 8, 0);
                }
                6 => bytes[0x48 + 0xd4] = 255,
                _ => {
                    bytes[0x48 + 0xd4] = 7;
                    put32(&mut bytes, 12, 0xd5);
                }
            }
            fs::write(&path, bytes).unwrap();
            assert!(detect_console(&path).is_err());
        }
    }

    #[test]
    fn wua_rejects_generic_archives_updates_and_ambiguous_or_unsafe_trees() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("game.wua");
        for titles in [
            vec!["unrelated"],
            vec!["0005000e1019e500_v1"],
            vec!["0005000c1019e500_v0"],
            vec!["000500001019e500_v0", "000500001019e600_v0"],
            vec!["000400001019e500_v0", "000500001019e600_v0"],
        ] {
            fs::write(&path, wua_fixture(&titles)).unwrap();
            assert!(detect_console(&path).is_err());
        }
        for variant in 0..7 {
            let mut bytes = wua_fixture(&["000500001019e500_v0"]);
            match variant {
                0 => put64(&mut bytes, 3952 + 32, u64::MAX),
                1 => put64(&mut bytes, 3952 + 56, u64::MAX),
                2 => put32(&mut bytes, 2048 + 4, 0),
                3 => put32(&mut bytes, 2064 + 4, 0),
                4 => put32(&mut bytes, 2080, 0x8000_0000),
                5 => put32(&mut bytes, 2064, 0x7fff_fffe),
                _ => put32(&mut bytes, 3952 + 140, 0),
            }
            fs::write(&path, bytes).unwrap();
            assert!(detect_console(&path).is_err(), "variant {variant}");
        }
    }
}
