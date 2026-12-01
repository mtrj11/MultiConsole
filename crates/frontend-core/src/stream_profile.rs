//! Internet Moonlight state never contains a discoverable LAN fallback.
use crate::{tailscale::Target, Result};
use rustls::pki_types::{pem::PemObject, CertificateDer, PrivateKeyDer};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    io::Read,
    path::{Path, PathBuf},
    sync::Arc,
};

const INI: &str = "Moonlight Game Streaming Project/Moonlight.ini";
const MAX_INI: usize = 4 * 1024 * 1024;
type Sections = BTreeMap<String, BTreeMap<String, String>>;

/// Resolving a live session's state must not rewrite files Moonlight has open.
pub(crate) fn resolve(home: &Path, target: &Target) -> PathBuf {
    // Hash both identifiers so even an invalid caller cannot escape the root.
    home.join("remote-play/client-tailscale")
        .join(format!("{:x}", Sha256::digest(target.account.as_bytes())))
        .join(format!("{:x}", Sha256::digest(target.peer_id.as_bytes())))
}

/// Called only before starting the owned Moonlight process, after fresh Target
/// validation. Existing Internet pairing wins over the LAN migration source.
pub(crate) fn prepare(home: &Path, target: &Target) -> Result<PathBuf> {
    if target.account.len() != 64
        || !target.account.bytes().all(|c| c.is_ascii_hexdigit())
        || target.peer_id.is_empty()
        || !crate::tailscale::is_address(target.ip)
    {
        return Err(
            "Invalid Internet streaming identity. Refresh and select the host again.".into(),
        );
    }
    let root = resolve(home, target);
    let destination = root.join(INI);
    let source = match read_bounded(&destination)? {
        Some(bytes) => Some(bytes),
        None => read_bounded(&home.join("remote-play/client").join(INI))?,
    };
    let sections = match source {
        Some(bytes) => parse(&bytes)?,
        None => Sections::new(),
    };
    let prepared = isolate(sections, &target.ip.to_string())?;
    validate_credentials(&prepared)?;
    let serialized = serialize(&prepared);
    crate::settings::atomic_write(&destination, serialized.as_bytes())?;
    crate::settings::atomic_write(&root.join("portable.dat"), b"")?;
    Ok(root)
}

fn read_bounded(path: &Path) -> Result<Option<Vec<u8>>> {
    let file = match fs::File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => {
            return Err(
                "Could not read Moonlight settings. Existing pairings were preserved.".into(),
            )
        }
    };
    let mut bytes = Vec::new();
    file.take((MAX_INI + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|_| "Could not read Moonlight settings. Existing pairings were preserved.")?;
    if bytes.len() > MAX_INI {
        return Err(
            "Moonlight settings exceed the size limit. Existing pairings were preserved.".into(),
        );
    }
    Ok(Some(bytes))
}

fn parse(bytes: &[u8]) -> Result<Sections> {
    let text = std::str::from_utf8(bytes)
        .map_err(|_| "Moonlight settings are not valid UTF-8. Existing pairings were preserved.")?;
    let mut sections = Sections::new();
    let mut current = None;
    for raw in text.trim_start_matches('\u{feff}').lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with(';') || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            let name = &line[1..line.len() - 1];
            if name.is_empty() || sections.contains_key(name) {
                return Err("Duplicated or invalid Moonlight settings section. Existing pairings were preserved.".into());
            }
            sections.insert(name.into(), BTreeMap::new());
            current = Some(name.to_owned());
        } else {
            let (key, value) = line
                .split_once('=')
                .ok_or("Malformed Moonlight setting. Existing pairings were preserved.")?;
            let section = current
                .as_ref()
                .ok_or("Moonlight settings have no section. Existing pairings were preserved.")?;
            if key.is_empty()
                || key.chars().any(char::is_control)
                || value.contains('\0')
                || sections
                    .get_mut(section)
                    .unwrap()
                    .insert(key.into(), value.into())
                    .is_some()
            {
                return Err(
                    "Duplicated or invalid Moonlight setting. Existing pairings were preserved."
                        .into(),
                );
            }
        }
    }
    if sections.is_empty() {
        return Err(
            "Moonlight settings are empty or malformed. Existing pairings were preserved.".into(),
        );
    }
    Ok(sections)
}

fn count(section: &BTreeMap<String, String>) -> Result<usize> {
    let count: usize = section
        .get("size")
        .ok_or("Moonlight host list has no size.")?
        .parse()
        .map_err(|_| "Moonlight host list size is invalid.")?;
    if count > 1000 {
        return Err("Moonlight host list is unexpectedly large.".into());
    }
    for key in section.keys().filter(|k| k.as_str() != "size") {
        let (index, _) = key
            .split_once('\\')
            .ok_or("Malformed Moonlight host entry.")?;
        let index: usize = index
            .parse()
            .map_err(|_| "Invalid Moonlight host entry index.")?;
        if index == 0 || index > count {
            return Err("Moonlight host list and entries disagree.".into());
        }
    }
    for index in 1..=count {
        if section
            .get(&format!("{index}\\uuid"))
            .is_none_or(|value| value.is_empty())
        {
            return Err(
                "Moonlight host list has an incomplete identity. Existing pairings were preserved."
                    .into(),
            );
        }
    }
    Ok(count)
}

fn isolate(mut sections: Sections, ip: &str) -> Result<Sections> {
    // Moonlight restores nonempty hostsbackup before hosts. Read that same
    // authoritative snapshot, then drop the backup from the isolated profile.
    let backup = sections.remove("hostsbackup");
    let hosts = sections.remove("hosts");
    let backup_count = backup.as_ref().map(count).transpose()?.unwrap_or(0);
    let host_count = hosts.as_ref().map(count).transpose()?.unwrap_or(0);
    let (source, size) = if backup_count > 0 {
        (backup, backup_count)
    } else {
        (hosts, host_count)
    };
    let mut selected = None;
    if let Some(source) = source {
        for index in 1..=size {
            let prefix = format!("{index}\\");
            let matches = ["localaddress", "manualaddress"].iter().any(|key| {
                source
                    .get(&format!("{prefix}{key}"))
                    .is_some_and(|v| v.trim_matches('"') == ip)
            });
            if matches {
                if selected.is_some() {
                    return Err("Multiple Moonlight hosts match this Internet address. Existing pairings were preserved; resolve the duplicate before connecting.".into());
                }
                let mut record: BTreeMap<String, String> = source
                    .iter()
                    .filter_map(|(k, v)| {
                        k.strip_prefix(&prefix)
                            .map(|key| (key.to_owned(), v.clone()))
                    })
                    .collect();
                if record.get("uuid").is_none_or(|v| v.is_empty()) {
                    return Err("Selected Moonlight host has no identity. Existing pairings were preserved.".into());
                }
                for key in ["localaddress", "manualaddress", "remoteaddress"] {
                    record.insert(key.into(), ip.into());
                }
                for key in ["localport", "manualport", "remoteport", "ipv6port"] {
                    record.insert(key.into(), "47989".into());
                }
                record.insert("ipv6address".into(), String::new());
                selected = Some(record);
            }
        }
    }
    let mut output = Sections::new();
    let mut general = sections.remove("General").unwrap_or_default();
    general.insert("mdns".into(), "false".into());
    output.insert("General".into(), general);
    let mut hosts = BTreeMap::new();
    hosts.insert(
        "size".into(),
        if selected.is_some() { "1" } else { "0" }.into(),
    );
    if let Some(record) = selected {
        for (k, v) in record {
            hosts.insert(format!("1\\{k}"), v);
        }
    }
    output.insert("hosts".into(), hosts);
    Ok(output)
}

fn byte_array(text: &str) -> Result<Vec<u8>> {
    let text = text.trim_matches('"');
    let inner = text
        .strip_prefix("@ByteArray(")
        .and_then(|s| s.strip_suffix(')'))
        .ok_or("Unreadable Moonlight pairing data. Existing pairings were preserved.")?;
    let mut result = Vec::new();
    let mut chars = inner.bytes();
    while let Some(c) = chars.next() {
        result.push(if c == b'\\' {
            match chars.next() {
                Some(b'n') => b'\n',
                Some(b'r') => b'\r',
                Some(b't') => b'\t',
                Some(b'\\') => b'\\',
                Some(b'"') => b'"',
                Some(b')') => b')',
                _ => {
                    return Err(
                        "Unsupported Moonlight pairing encoding. Existing pairings were preserved."
                            .into(),
                    )
                }
            }
        } else {
            c
        });
    }
    Ok(result)
}

fn validate_credentials(sections: &Sections) -> Result<()> {
    let general = &sections["General"];
    let identity = ["certificate", "key", "uniqueid"];
    if identity.iter().any(|k| general.contains_key(*k)) {
        if !identity
            .iter()
            .all(|k| general.get(*k).is_some_and(|v| !v.is_empty()))
        {
            return Err(
                "Incomplete Moonlight client identity. Existing pairings were preserved.".into(),
            );
        }
        let cert = CertificateDer::from_pem_slice(&byte_array(&general["certificate"])?).map_err(
            |_| "Unreadable Moonlight client certificate. Existing pairings were preserved.",
        )?;
        let key = PrivateKeyDer::from_pem_slice(&byte_array(&general["key"])?)
            .map_err(|_| "Unreadable Moonlight client key. Existing pairings were preserved.")?;
        rustls::ClientConfig::builder_with_provider(Arc::new(
            rustls::crypto::ring::default_provider(),
        ))
        .with_safe_default_protocol_versions()
        .map_err(|_| "Could not validate the Moonlight identity.")?
        .with_root_certificates(rustls::RootCertStore::empty())
        .with_client_auth_cert(vec![cert], key)
        .map_err(|_| {
            "Moonlight client certificate and key do not match. Existing pairings were preserved."
        })?;
    }
    let hosts = &sections["hosts"];
    if hosts["size"] == "1" {
        if !identity.iter().all(|key| general.contains_key(*key)) {
            return Err("Selected Moonlight pairing has no client identity. Existing pairings were preserved.".into());
        }
        let pin = hosts.get("1\\srvcert").ok_or(
            "Selected Moonlight host has no certificate entry. Existing pairings were preserved.",
        )?;
        if !pin.is_empty() && pin != "@ByteArray()" {
            let pem = byte_array(pin)?;
            CertificateDer::from_pem_slice(&pem).map_err(|_| {
                "Unreadable Moonlight host certificate. Existing pairings were preserved."
            })?;
        }
    }
    Ok(())
}
fn serialize(sections: &Sections) -> String {
    let mut result = String::new();
    for (section, values) in sections {
        result.push_str(&format!("[{section}]\n"));
        for (key, value) in values {
            result.push_str(&format!("{key}={value}\n"));
        }
        result.push('\n');
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    fn target() -> Target {
        Target {
            account: "a".repeat(64),
            peer_id: "node123".into(),
            ip: "100.70.158.97".parse().unwrap(),
        }
    }
    #[test]
    fn isolate_removes_lan_routes_discovery_and_other_hosts() {
        let text = b"[General]\nmdns=true\nbitrate=10000\n[hosts]\nsize=2\n1\\uuid=chosen\n1\\localaddress=192.168.1.160\n1\\manualaddress=100.70.158.97\n1\\remoteaddress=8.8.8.8\n1\\ipv6address=2001:db8::1\n1\\srvcert=kept-verbatim\n1\\apps\\size=1\n1\\apps\\1\\name=Game\n2\\uuid=other\n2\\localaddress=192.168.1.2\n";
        let sections = isolate(parse(text).unwrap(), &target().ip.to_string()).unwrap();
        let serialized = serialize(&sections);
        assert_eq!(sections["General"]["mdns"], "false");
        assert_eq!(sections["General"]["bitrate"], "10000");
        assert_eq!(sections["hosts"]["1\\srvcert"], "kept-verbatim");
        assert_eq!(sections["hosts"]["1\\apps\\1\\name"], "Game");
        assert_eq!(sections["hosts"]["size"], "1");
        assert!(
            !serialized.contains("192.168")
                && !serialized.contains("8.8.8.8")
                && !serialized.contains("2001:db8")
                && !serialized.contains("uuid=other")
        );
        assert_eq!(
            isolate(
                parse(serialized.as_bytes()).unwrap(),
                &target().ip.to_string()
            )
            .unwrap(),
            sections
        );
    }
    #[test]
    fn backup_is_authoritative_but_not_carried_forward() {
        let source=b"[General]\nmdns=true\n[hosts]\nsize=1\n1\\uuid=old\n1\\manualaddress=100.70.158.97\n[hostsbackup]\nsize=1\n1\\uuid=approved\n1\\manualaddress=100.70.158.97\n";
        let isolated = isolate(parse(source).unwrap(), &target().ip.to_string()).unwrap();
        assert_eq!(isolated["hosts"]["1\\uuid"], "approved");
        assert!(!isolated.contains_key("hostsbackup"));
    }
    #[test]
    fn ambiguous_and_malformed_state_is_rejected() {
        assert!(parse(b"[General]\nkey=a\nkey=b\n").is_err());
        assert!(parse(b"garbage").is_err());
        assert!(parse(b"").is_err());
        let duplicate=b"[hosts]\nsize=2\n1\\uuid=a\n1\\manualaddress=100.70.158.97\n2\\uuid=b\n2\\localaddress=100.70.158.97\n";
        assert!(isolate(parse(duplicate).unwrap(), &target().ip.to_string()).is_err());
        assert!(isolate(
            parse(b"[hosts]\nsize=0\n1\\uuid=orphan\n").unwrap(),
            &target().ip.to_string()
        )
        .is_err());
    }
    #[test]
    fn prepare_preserves_corrupt_existing_file_and_resolve_does_not_write() {
        let dir = tempfile::tempdir().unwrap();
        let target = target();
        let root = resolve(dir.path(), &target);
        assert!(!root.exists());
        fs::create_dir_all(root.join("Moonlight Game Streaming Project")).unwrap();
        let path = root.join(INI);
        fs::write(
            &path,
            b"[General]\ncertificate=broken\nkey=broken\nuniqueid=x\n",
        )
        .unwrap();
        let before = fs::read(&path).unwrap();
        assert!(prepare(dir.path(), &target).is_err());
        assert_eq!(fs::read(&path).unwrap(), before);
        fs::write(&path, vec![b'x'; MAX_INI + 1]).unwrap();
        assert!(prepare(dir.path(), &target).is_err());
    }
    #[test]
    fn fresh_profile_and_identity_scoping() {
        let dir = tempfile::tempdir().unwrap();
        let target = target();
        let root = prepare(dir.path(), &target).unwrap();
        let sections = parse(&fs::read(root.join(INI)).unwrap()).unwrap();
        assert_eq!(sections["hosts"]["size"], "0");
        assert_eq!(sections["General"]["mdns"], "false");
        let mut other = target.clone();
        other.account = "b".repeat(64);
        assert_ne!(root, resolve(dir.path(), &other));
        other = target;
        other.peer_id = "../unsafe".into();
        assert!(resolve(dir.path(), &other)
            .starts_with(dir.path().join("remote-play/client-tailscale")));
    }
    #[test]
    #[ignore = "Uses an explicitly selected local Moonlight INI; writes only to a temporary fixture"]
    fn installed_moonlight_identity_migrates_without_reencoding() {
        let source = std::env::var_os("MULTICONSOLE_PROFILE_FIXTURE")
            .expect("set MULTICONSOLE_PROFILE_FIXTURE to a Moonlight.ini");
        let bytes = read_bounded(Path::new(&source)).unwrap().unwrap();
        let original = parse(&bytes).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("remote-play/client").join(INI);
        crate::settings::atomic_write(&path, &bytes).unwrap();
        let root = prepare(dir.path(), &target()).unwrap();
        let migrated = parse(&fs::read(root.join(INI)).unwrap()).unwrap();
        for field in ["certificate", "key", "uniqueid"] {
            assert_eq!(original["General"][field], migrated["General"][field]);
        }
        assert_eq!(fs::read(path).unwrap(), bytes);
    }
}
