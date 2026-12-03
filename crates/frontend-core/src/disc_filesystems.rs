//! Identify shared .iso files by their boot entries. All offsets are relative
//! to the image. No filename supplied by a disc is opened on the host.
use super::{read_at, File, Read, Result, Seek, SeekFrom};

const SECTOR: u64 = 2048;

fn le32(bytes: &[u8]) -> u64 {
    u64::from(u32::from_le_bytes(bytes[..4].try_into().unwrap()))
}

pub(super) fn identify(file: &mut File, size: u64) -> Result<Option<&'static str>> {
    if size >= 17 * SECTOR {
        let volume = read_at::<2048>(file, 16 * SECTOR)?;
        if volume.starts_with(b"\x01CD001\x01") {
            if volume[8..40].starts_with(b"PSP GAME") || volume[8..40].starts_with(b"\"PSP GAME\"")
            {
                return Ok(Some("psp"));
            }
            if let Some(system) = playstation(file, size, &volume[156..190])? {
                return Ok(Some(system));
            }
        }
    }
    // Xenia's DiscImageDevice checks these game-partition offsets. Root-level
    // default.xbe is directly bootable by xemu in a standalone XISO.
    for base in [0, 0xfb20, 0x20600, 0x0208_0000, 0x0fd9_0000] {
        let offset = base + 32 * SECTOR;
        if offset + SECTOR > size {
            continue;
        }
        let volume = read_at::<28>(file, offset)?;
        if volume.starts_with(b"MICROSOFT*XBOX*MEDIA") {
            return xbox(file, size, base, &volume);
        }
    }
    Ok(None)
}

fn playstation(file: &mut File, size: u64, root: &[u8]) -> Result<Option<&'static str>> {
    let offset = le32(&root[2..]) * SECTOR;
    let length = le32(&root[10..]);
    if root[0] < 34 || root[25] & 2 == 0 || length > 1024 * 1024 || offset + length > size {
        return Ok(None);
    }
    for sector in 0..length.div_ceil(SECTOR) {
        if offset + (sector + 1) * SECTOR > size {
            break;
        }
        let data = read_at::<2048>(file, offset + sector * SECTOR)?;
        let mut entries = &data[..(length - sector * SECTOR).min(SECTOR) as usize];
        while let Some(&record_len) = entries.first() {
            let len = usize::from(record_len);
            if len == 0 {
                break;
            }
            if len < 34 || len > entries.len() {
                return Ok(None);
            }
            let (record, next) = entries.split_at(len);
            entries = next;
            let Some(name) = record.get(33..33 + usize::from(record[32])) else {
                return Ok(None);
            };
            if record[25] & 2 != 0
                || !name
                    .split(|b| *b == b';')
                    .next()
                    .unwrap_or_default()
                    .eq_ignore_ascii_case(b"SYSTEM.CNF")
            {
                continue;
            }
            let start = le32(&record[2..]) * SECTOR;
            let len = le32(&record[10..]);
            if !(1..=64 * 1024).contains(&len) || start + len > size {
                return Ok(None);
            }
            let mut config = vec![0; len as usize];
            file.seek(SeekFrom::Start(start))
                .and_then(|_| file.read_exact(&mut config))
                .map_err(|e| e.to_string())?;
            for line in String::from_utf8_lossy(&config).lines() {
                if let Some((key, value)) = line.split_once('=') {
                    let value = value.trim().to_ascii_lowercase();
                    if key.trim().eq_ignore_ascii_case("BOOT2")
                        && (value.starts_with("cdrom0:") || value.starts_with("cdrom:"))
                    {
                        return Ok(Some("ps2"));
                    }
                    if key.trim().eq_ignore_ascii_case("BOOT") && value.starts_with("cdrom:") {
                        return Ok(Some("ps1"));
                    }
                }
            }
        }
    }
    Ok(None)
}

fn xbox(file: &mut File, size: u64, base: u64, volume: &[u8]) -> Result<Option<&'static str>> {
    let offset = base + le32(&volume[20..]) * SECTOR;
    let len = le32(&volume[24..]);
    if !(14..=1024 * 1024).contains(&len) || offset + len > size {
        return Ok(None);
    }
    let mut directory = vec![0; len as usize];
    file.seek(SeekFrom::Start(offset))
        .and_then(|_| file.read_exact(&mut directory))
        .map_err(|e| e.to_string())?;
    let mut pending = vec![0usize];
    let mut visited = std::collections::HashSet::new();
    while let Some(pos) = pending.pop() {
        if visited.len() >= 4096 || !visited.insert(pos) {
            return Ok(None);
        }
        let Some(entry) = directory.get(pos..).filter(|e| e.len() >= 14) else {
            return Ok(None);
        };
        let Some(name) = entry.get(14..14 + usize::from(entry[13])) else {
            return Ok(None);
        };
        if entry[12] & 0x10 == 0 {
            let start = base + le32(&entry[4..]) * SECTOR;
            let bytes = le32(&entry[8..]);
            if bytes >= 4 && start + bytes <= size {
                if name.eq_ignore_ascii_case(b"default.xex")
                    && matches!(&read_at::<4>(file, start)?, b"XEX2" | b"XEX1")
                {
                    return Ok(Some("xbox360"));
                }
                if base == 0
                    && name.eq_ignore_ascii_case(b"default.xbe")
                    && &read_at::<4>(file, start)? == b"XBEH"
                {
                    return Ok(Some("xbox"));
                }
            }
        }
        for p in [0, 2] {
            let child = u16::from_le_bytes([entry[p], entry[p + 1]]);
            if child != 0 {
                pending.push(usize::from(child) * 4);
            }
        }
    }
    Ok(None)
}
