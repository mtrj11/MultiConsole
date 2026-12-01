//! Content-bound Defender approvals, authenticated by Windows for the local user.
//! Cache failures are misses, never permission to skip a required scan.
use crate::{
    archive_import::plain_ancestors, now_seconds, scan_thumbnail_bytes, ImportControl, Result,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
};

const PURPOSE: &str = "MultiConsole thumbnail Defender approval";
const POLICY: u32 = 1;
const MAX_AGE: u64 = 7 * 24 * 60 * 60;
const MAX_ENTRIES: usize = 4096;
const MAX_CACHE_BYTES: usize = 2 * 1024 * 1024;

#[derive(Serialize, Deserialize)]
struct Receipt {
    sha256: [u8; 32],
    scanned_at: u64,
}
#[derive(Serialize, Deserialize)]
struct Records {
    purpose: String,
    policy: u32,
    entries: Vec<Receipt>,
}

pub struct ThumbnailScanCache {
    home: PathBuf,
    approved: HashMap<[u8; 32], u64>,
}
impl ThumbnailScanCache {
    /// Call on the thumbnail worker, never the UI thread. Invalid, foreign-user,
    /// oversized or corrupt caches are ignored and replaced after a real scan.
    pub fn new(home: &Path) -> Self {
        Self::open_with(home, |bytes| protect(bytes, false))
    }
    fn open_with(home: &Path, unseal: impl FnOnce(&[u8]) -> Result<Vec<u8>>) -> Self {
        let path = cache_path(home);
        let approved = (|| {
            plain_ancestors(&path)?;
            let file = fs::File::open(&path).map_err(|e| e.to_string())?;
            let meta = file.metadata().map_err(|e| e.to_string())?;
            if !meta.is_file() || meta.len() > MAX_CACHE_BYTES as u64 {
                return Err("Invalid scan cache size".into());
            }
            let mut encrypted = Vec::new();
            file.take(MAX_CACHE_BYTES as u64 + 1)
                .read_to_end(&mut encrypted)
                .map_err(|e| e.to_string())?;
            if encrypted.len() > MAX_CACHE_BYTES {
                return Err("Scan cache too large".into());
            }
            let data = unseal(&encrypted)?;
            parse_records(&data, now_seconds())
        })()
        .unwrap_or_default();
        Self {
            home: home.into(),
            approved,
        }
    }
    /// Hash the exact bytes the decoder will consume. Only successful scans are
    /// remembered; new downloads still use the uncached scan API before install.
    pub fn scan(&mut self, bytes: &[u8], control: &ImportControl) -> Result<()> {
        let home = self.home.clone();
        self.scan_with(
            bytes,
            control,
            now_seconds(),
            || scan_thumbnail_bytes(&home, bytes, control),
            |data| protect(data, true),
        )
    }
    fn scan_with(
        &mut self,
        bytes: &[u8],
        control: &ImportControl,
        now: u64,
        scan: impl FnOnce() -> Result<()>,
        seal: impl FnOnce(&[u8]) -> Result<Vec<u8>>,
    ) -> Result<()> {
        control.check()?;
        if bytes.is_empty() || bytes.len() > 16 * 1024 * 1024 {
            return Err("Thumbnail has an invalid size.".into());
        }
        let hash: [u8; 32] = Sha256::digest(bytes).into();
        if self
            .approved
            .get(&hash)
            .is_some_and(|&time| current(time, now))
        {
            return Ok(());
        }
        // An expired approval must not remain usable after a failed retry.
        self.approved.remove(&hash);
        scan()?;
        control.check()?;
        self.approved.retain(|_, time| current(*time, now));
        if self.approved.len() >= MAX_ENTRIES {
            if let Some(oldest) = self
                .approved
                .iter()
                .min_by_key(|(_, time)| **time)
                .map(|(hash, _)| *hash)
            {
                self.approved.remove(&oldest);
            }
        }
        self.approved.insert(hash, now);
        // Persistence is an optimization. A scan that just passed remains valid
        // if the cache cannot be saved; the next launch will scan again.
        let _ = self.save_with(seal);
        control.check()
    }
    fn save_with(&self, seal: impl FnOnce(&[u8]) -> Result<Vec<u8>>) -> Result<()> {
        let records = Records {
            purpose: PURPOSE.into(),
            policy: POLICY,
            entries: self
                .approved
                .iter()
                .map(|(&sha256, &scanned_at)| Receipt { sha256, scanned_at })
                .collect(),
        };
        let data = serde_json::to_vec(&records).map_err(|e| e.to_string())?;
        if data.len() > MAX_CACHE_BYTES {
            return Err("Scan cache too large".into());
        }
        let encrypted = seal(&data)?;
        if encrypted.len() > MAX_CACHE_BYTES {
            return Err("Protected scan cache too large".into());
        }
        let path = cache_path(&self.home);
        plain_ancestors(&path)?;
        let folder = path.parent().unwrap();
        fs::create_dir_all(folder).map_err(|e| e.to_string())?;
        let mut file = tempfile::NamedTempFile::new_in(folder).map_err(|e| e.to_string())?;
        file.write_all(&encrypted).map_err(|e| e.to_string())?;
        file.as_file().sync_all().map_err(|e| e.to_string())?;
        file.persist(path).map_err(|e| e.to_string())?;
        Ok(())
    }
}
fn cache_path(home: &Path) -> PathBuf {
    home.join("thumbnails/scan-cache.dat")
}
fn current(scanned_at: u64, now: u64) -> bool {
    scanned_at <= now && now - scanned_at < MAX_AGE
}
fn parse_records(data: &[u8], now: u64) -> Result<HashMap<[u8; 32], u64>> {
    if data.len() > MAX_CACHE_BYTES {
        return Err("Decrypted scan cache too large".into());
    }
    let records: Records = serde_json::from_slice(data).map_err(|e| e.to_string())?;
    if records.purpose != PURPOSE || records.policy != POLICY || records.entries.len() > MAX_ENTRIES
    {
        return Err("Unrecognized scan cache".into());
    }
    Ok(records
        .entries
        .into_iter()
        .filter(|r| current(r.scanned_at, now))
        .map(|r| (r.sha256, r.scanned_at))
        .collect())
}

#[cfg(windows)]
fn protect(bytes: &[u8], encrypt: bool) -> Result<Vec<u8>> {
    use std::time::{Duration, Instant};
    use windows::{
        core::Array,
        Foundation::AsyncStatus,
        Security::Cryptography::{CryptographicBuffer, DataProtection::DataProtectionProvider},
    };
    if bytes.len() > MAX_CACHE_BYTES {
        return Err("Scan cache too large".into());
    }
    let operation = (|| -> windows::core::Result<_> {
        let buffer = CryptographicBuffer::CreateFromByteArray(bytes)?;
        if encrypt {
            DataProtectionProvider::CreateOverloadExplicit(&"LOCAL=user".into())?
                .ProtectAsync(&buffer)
        } else {
            DataProtectionProvider::new()?.UnprotectAsync(&buffer)
        }
    })()
    .map_err(|e| e.to_string())?;
    let start = Instant::now();
    while operation.Status().map_err(|e| e.to_string())? == AsyncStatus::Started {
        if start.elapsed() > Duration::from_secs(2) {
            let _ = operation.Cancel();
            return Err("Windows scan-cache protection timed out".into());
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    let buffer = operation.GetResults().map_err(|e| e.to_string())?;
    if buffer.Length().map_err(|e| e.to_string())? as usize > MAX_CACHE_BYTES {
        return Err("Windows scan cache result too large".into());
    }
    let mut output = Array::new();
    CryptographicBuffer::CopyToByteArray(&buffer, &mut output).map_err(|e| e.to_string())?;
    Ok(output.to_vec())
}
#[cfg(not(windows))]
fn protect(_: &[u8], _: bool) -> Result<Vec<u8>> {
    Err("Protected scan cache requires Windows".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    // Plaintext sealing exists only in deterministic unit tests. Production uses Windows.
    fn copy(bytes: &[u8]) -> Result<Vec<u8>> {
        Ok(bytes.to_vec())
    }
    #[test]
    fn restart_reuses_only_identical_successful_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let mut cache = ThumbnailScanCache::open_with(dir.path(), copy);
        let now = now_seconds();
        let mut scans = 0;
        cache
            .scan_with(
                b"cover A",
                &Default::default(),
                now,
                || {
                    scans += 1;
                    Ok(())
                },
                copy,
            )
            .unwrap();
        drop(cache);
        let mut reopened = ThumbnailScanCache::open_with(dir.path(), copy);
        reopened
            .scan_with(
                b"cover A",
                &Default::default(),
                now,
                || {
                    scans += 1;
                    Ok(())
                },
                copy,
            )
            .unwrap();
        reopened
            .scan_with(
                b"cover B",
                &Default::default(),
                now,
                || {
                    scans += 1;
                    Err("Defender rejected".into())
                },
                copy,
            )
            .unwrap_err();
        drop(reopened);
        let mut reopened = ThumbnailScanCache::open_with(dir.path(), copy);
        reopened
            .scan_with(
                b"cover B",
                &Default::default(),
                now,
                || {
                    scans += 1;
                    Ok(())
                },
                copy,
            )
            .unwrap();
        assert_eq!(scans, 3);
    }
    #[test]
    fn expiry_future_time_and_policy_changes_require_scans() {
        let dir = tempfile::tempdir().unwrap();
        let mut cache = ThumbnailScanCache::open_with(dir.path(), copy);
        let now = now_seconds();
        cache
            .scan_with(b"image", &Default::default(), now, || Ok(()), copy)
            .unwrap();
        let mut scans = 0;
        for later in [now + MAX_AGE, now - 1] {
            let mut reopened = ThumbnailScanCache::open_with(dir.path(), copy);
            reopened
                .scan_with(
                    b"image",
                    &Default::default(),
                    later,
                    || {
                        scans += 1;
                        Err("denied".into())
                    },
                    copy,
                )
                .unwrap_err();
        }
        assert_eq!(scans, 2);
        let mut records: Records =
            serde_json::from_slice(&fs::read(cache_path(dir.path())).unwrap()).unwrap();
        records.policy += 1;
        assert!(parse_records(&serde_json::to_vec(&records).unwrap(), now).is_err());
        records.policy = POLICY;
        records.purpose = "different purpose".into();
        assert!(parse_records(&serde_json::to_vec(&records).unwrap(), now).is_err());
    }
    #[test]
    fn broken_cache_and_save_failure_fall_back_without_caching_failures() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("thumbnails")).unwrap();
        fs::write(cache_path(dir.path()), b"tampered ciphertext").unwrap();
        let mut cache =
            ThumbnailScanCache::open_with(dir.path(), |_| Err("cannot unprotect".into()));
        let mut scans = 0;
        cache
            .scan_with(
                b"image",
                &Default::default(),
                now_seconds(),
                || {
                    scans += 1;
                    Ok(())
                },
                |_| Err("cannot protect".into()),
            )
            .unwrap();
        assert_eq!(
            fs::read(cache_path(dir.path())).unwrap(),
            b"tampered ciphertext"
        );
        let mut reopened = ThumbnailScanCache::open_with(dir.path(), copy);
        reopened
            .scan_with(
                b"image",
                &Default::default(),
                now_seconds(),
                || {
                    scans += 1;
                    Err("no Defender".into())
                },
                copy,
            )
            .unwrap_err();
        assert_eq!(scans, 2);
        assert!(reopened.approved.is_empty());
    }
    #[test]
    fn cancelled_scan_does_not_publish_an_approval() {
        let dir = tempfile::tempdir().unwrap();
        let mut cache = ThumbnailScanCache::open_with(dir.path(), copy);
        let control = ImportControl::default();
        cache
            .scan_with(
                b"image",
                &control,
                now_seconds(),
                || {
                    control.cancel();
                    Ok(())
                },
                copy,
            )
            .unwrap_err();
        assert!(cache.approved.is_empty());
        assert!(!cache_path(dir.path()).exists());
    }
    #[test]
    fn oversized_receipts_and_input_are_never_accepted() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("thumbnails")).unwrap();
        fs::File::create(cache_path(dir.path()))
            .unwrap()
            .set_len(MAX_CACHE_BYTES as u64 + 1)
            .unwrap();
        let mut cache = ThumbnailScanCache::open_with(dir.path(), |_| {
            panic!("oversized ciphertext must not reach Windows")
        });
        assert!(cache.approved.is_empty());
        assert!(cache
            .scan_with(
                &[],
                &Default::default(),
                now_seconds(),
                || panic!("invalid image"),
                copy
            )
            .is_err());
        let records = Records {
            purpose: PURPOSE.into(),
            policy: POLICY,
            entries: (0..=MAX_ENTRIES)
                .map(|_| Receipt {
                    sha256: [0; 32],
                    scanned_at: now_seconds(),
                })
                .collect(),
        };
        assert!(parse_records(&serde_json::to_vec(&records).unwrap(), now_seconds()).is_err());
    }
    #[test]
    #[cfg(windows)]
    #[ignore = "Explicit Defender/Windows cross-process probe; set MULTICONSOLE_SCAN_TEST_HOME, IMAGE and EXPECT_SCANS"]
    fn real_scan_cache_process_probe() {
        let home = PathBuf::from(std::env::var_os("MULTICONSOLE_SCAN_TEST_HOME").unwrap());
        let image = PathBuf::from(std::env::var_os("MULTICONSOLE_SCAN_TEST_IMAGE").unwrap());
        let expected: usize = std::env::var("MULTICONSOLE_SCAN_TEST_EXPECT_SCANS")
            .unwrap()
            .parse()
            .unwrap();
        let count = || {
            fs::read_dir(home.join("artwork-scan-logs"))
                .map(|files| files.count())
                .unwrap_or(0)
        };
        let before = count();
        let started = std::time::Instant::now();
        let mut cache = ThumbnailScanCache::new(&home);
        cache
            .scan(&fs::read(image).unwrap(), &Default::default())
            .unwrap();
        assert_eq!(count() - before, expected);
        assert!(cache_path(&home).is_file());
        println!(
            "Successful image check: {} ms; new Defender scans: {}",
            started.elapsed().as_millis(),
            count() - before
        );
    }
    #[test]
    #[cfg(windows)]
    #[ignore = "Requires Windows local-user data protection and normal user permissions"]
    fn windows_protection_roundtrip_and_tamper_on_worker() {
        std::thread::spawn(|| {
            let data = b"MultiConsole scan cache test";
            let mut sealed = protect(data, true).unwrap();
            assert_ne!(&sealed, data);
            assert_eq!(protect(&sealed, false).unwrap(), data);
            let index = sealed.len() / 2;
            sealed[index] ^= 0x80;
            assert!(protect(&sealed, false).is_err());
        })
        .join()
        .unwrap();
    }
}
