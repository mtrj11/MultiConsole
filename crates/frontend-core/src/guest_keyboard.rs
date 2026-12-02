//! Per-guest keyboard layouts, using the existing Moonlight pairing as mutual TLS identity.
use crate::Result;
use rustls::{
    client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
    pki_types::{pem::PemObject, CertificateDer, PrivateKeyDer, ServerName, UnixTime},
    DigitallySignedStruct, SignatureScheme,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    path::Path,
    sync::Arc,
    time::Duration,
};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Layout {
    pub keys: [u16; 24],
}
impl Default for Layout {
    fn default() -> Self {
        Self {
            keys: [
                0x58, 0x5a, 0x53, 0x41, 0xa1, 0x0d, 0x26, 0x28, 0x25, 0x27, 0x51, 0x57, 0x45, 0x52,
                0x54, 0x59, 0x4a, 0x4c, 0x49, 0x4b, 0x34, 0x36, 0x38, 0x35,
            ],
        }
    }
}
impl Layout {
    pub fn validate(&self) -> Result<()> {
        let mut used = HashSet::new();
        for &key in &self.keys {
            if !matches!(key, 0 | 8 | 9 | 13 | 32 | 0xa1 | 0x25..=0x28 | 0x30..=0x39 | 0x41..=0x5a)
            {
                return Err("Use a letter, number, arrow, Enter, Space, Tab or Backspace.".into());
            }
            if key != 0 && !used.insert(key) {
                return Err(format!(
                    "{} is assigned more than once. Clear the other binding first.",
                    key_name(key)
                ));
            }
        }
        if self.keys[5] == 0 {
            return Err("Assign a Start key before joining.".into());
        }
        Ok(())
    }
    pub fn load(home: &Path) -> Result<Self> {
        let path = home.join("remote-play/guest-keyboard.json");
        if !path.exists() {
            return Ok(Self::default());
        }
        let layout: Self = serde_json::from_slice(&std::fs::read(path).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
        layout.validate()?;
        Ok(layout)
    }
    pub fn save(&self, home: &Path) -> Result<()> {
        self.validate()?;
        std::fs::create_dir_all(home.join("remote-play")).map_err(|e| e.to_string())?;
        crate::save_json(&home.join("remote-play/guest-keyboard.json"), self)
    }
}

pub fn key_name(key: u16) -> String {
    match key {
        0 => "Unbound".into(),
        8 => "Backspace".into(),
        9 => "Tab".into(),
        13 => "Enter".into(),
        32 => "Space".into(),
        0x25 => "Left".into(),
        0x26 => "Up".into(),
        0x27 => "Right".into(),
        0x28 => "Down".into(),
        0xa1 => "Right Shift".into(),
        _ => char::from_u32(u32::from(key)).unwrap_or('?').to_string(),
    }
}

/// Decode QSettings' escaped ASCII byte-array representation; never log its private-key values.
fn qt_bytes(value: &str) -> Result<Vec<u8>> {
    let value = value.trim().trim_matches('"');
    let inner = value
        .strip_prefix("@ByteArray(")
        .and_then(|s| s.strip_suffix(')'))
        .ok_or("Unrecognized Moonlight pairing format. Pair this PC again.")?;
    let mut out = Vec::new();
    let mut chars = inner.bytes();
    while let Some(c) = chars.next() {
        if c != b'\\' {
            out.push(c);
            continue;
        }
        out.push(match chars.next() {
            Some(b'n') => b'\n',
            Some(b'r') => b'\r',
            Some(b't') => b'\t',
            Some(b'\\') => b'\\',
            Some(b'"') => b'"',
            Some(b')') => b')',
            _ => return Err("Unsupported escaped pairing data.".into()),
        });
    }
    Ok(out)
}

#[derive(Debug)]
struct PairedHost {
    certificate: CertificateDer<'static>,
}
impl ServerCertVerifier for PairedHost {
    fn verify_server_cert(
        &self,
        end: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> std::result::Result<ServerCertVerified, rustls::Error> {
        if end.as_ref() == self.certificate.as_ref() {
            Ok(ServerCertVerified::assertion())
        } else {
            Err(rustls::Error::General(
                "The host certificate differs from this PC's approved pairing.".into(),
            ))
        }
    }
    fn verify_tls12_signature(
        &self,
        m: &[u8],
        c: &CertificateDer<'_>,
        d: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(
            m,
            c,
            d,
            &rustls::crypto::ring::default_provider().signature_verification_algorithms,
        )
    }
    fn verify_tls13_signature(
        &self,
        m: &[u8],
        c: &CertificateDer<'_>,
        d: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(
            m,
            c,
            d,
            &rustls::crypto::ring::default_provider().signature_verification_algorithms,
        )
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        rustls::crypto::ring::default_provider()
            .signature_verification_algorithms
            .supported_schemes()
    }
}

pub fn apply(home: &Path, address: &str, layout: &Layout) -> Result<()> {
    layout.validate()?;
    let (client, ip) = paired_client(home, address)?;
    apply_with_client(client, ip, layout)
}

pub(crate) fn paired_client(
    home: &Path,
    address: &str,
) -> Result<(reqwest::blocking::Client, String)> {
    let peer_ip = crate::remote_play::peer_address(address)?;
    let ip = peer_ip.to_string();
    let ini = std::fs::read_to_string(
        crate::remote_play::client_state(home, peer_ip, false)?
            .join("Moonlight Game Streaming Project/Moonlight.ini"),
    )
    .map_err(|_| "Pair this PC with the host before applying keyboard controls.")?;
    if ini.len() > 4 * 1024 * 1024 {
        return Err("Pairing settings are unexpectedly large.".into());
    }
    let mut values = HashMap::new();
    let mut section = "";
    for line in ini.lines() {
        if line.starts_with('[') && line.ends_with(']') {
            section = &line[1..line.len() - 1];
        } else if let Some((key, value)) = line.split_once('=') {
            values.insert(format!("{section}/{key}"), value);
        }
    }
    let get = |key: &str| {
        values
            .get(key)
            .copied()
            .ok_or_else(|| "Missing approved Moonlight pairing. Pair this PC again.".to_owned())
    };
    let cert = CertificateDer::from_pem_slice(&qt_bytes(get("General/certificate")?)?)
        .map_err(|_| "Unreadable guest certificate")?;
    let key = PrivateKeyDer::from_pem_slice(&qt_bytes(get("General/key")?)?)
        .map_err(|_| "Unreadable guest identity")?;
    let mut pins = Vec::new();
    for (name, value) in &values {
        if name.starts_with("hosts/")
            && (name.ends_with("\\localaddress") || name.ends_with("\\manualaddress"))
            && value.trim_matches('"') == ip
        {
            let prefix = name.rsplit_once('\\').unwrap().0;
            let certificate =
                CertificateDer::from_pem_slice(&qt_bytes(get(&format!("{prefix}\\srvcert"))?)?)
                    .map_err(|_| "Unreadable paired host certificate")?;
            if !pins.contains(&certificate) {
                pins.push(certificate);
            }
        }
    }
    if pins.len() != 1 {
        return Err(
            "This address has no unique approved host pairing. Pair this PC with the host again."
                .into(),
        );
    }
    let tls = rustls::ClientConfig::builder_with_provider(Arc::new(
        rustls::crypto::ring::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .map_err(|e| e.to_string())?
    .dangerous()
    .with_custom_certificate_verifier(Arc::new(PairedHost {
        certificate: pins.remove(0),
    }))
    .with_client_auth_cert(vec![cert], key)
    .map_err(|_| "Guest certificate and key do not match")?;
    let client = reqwest::blocking::Client::builder()
        .use_preconfigured_tls(tls)
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(5))
        .build()
        .map_err(|e| e.to_string())?;
    Ok((client, ip))
}

fn apply_with_client(client: reqwest::blocking::Client, ip: String, layout: &Layout) -> Result<()> {
    let response = client
        .post(format!("https://{ip}:47984/multiconsole/keyboard"))
        .json(layout)
        .send()
        .map_err(|e| format!("Could not apply keyboard controls to the paired host: {e}"))?;
    if !response.status().is_success() {
        return Err(format!(
            "Host rejected keyboard settings ({}). Update the host and check pairing.",
            response.status()
        ));
    }
    let mut body = String::new();
    use std::io::Read;
    response
        .take(1025)
        .read_to_string(&mut body)
        .map_err(|_| "Invalid host response")?;
    if body.len() > 1024 {
        return Err("Keyboard host response exceeds the limit.".into());
    }
    validate_ack(&body)
}

fn validate_ack(body: &str) -> Result<()> {
    let value: serde_json::Value =
        serde_json::from_str(body).map_err(|_| "Invalid keyboard host response.")?;
    crate::remote_compat::Contract::Keyboard.validate(&value)?;
    if value.get("status") != Some(&serde_json::Value::Bool(true)) {
        return Err(
            "The host did not accept these controls. Check this PC's pairing and update the host."
                .into(),
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn keyboard_ack_allows_additive_metadata_but_requires_acceptance() {
        assert!(validate_ack(r#"{"status":true}"#).is_ok());
        assert!(
            validate_ack(r#"{"status":true,"v":1,"app_version":"0.1.4","note":"ready"}"#).is_ok()
        );
        for body in [
            r#"{"status":false}"#,
            r#"{"status":"true"}"#,
            "{}",
            r#"{"status":true,"v":2}"#,
            r#"{"status":true,"required_features":["future-layout"]}"#,
        ] {
            assert!(validate_ack(body).is_err());
        }
    }
    #[test]
    fn validates_and_round_trips_layout() {
        let home = tempfile::tempdir().unwrap();
        let layout = Layout::default();
        layout.save(home.path()).unwrap();
        assert_eq!(Layout::load(home.path()).unwrap(), layout);
        let mut duplicate = layout.clone();
        duplicate.keys[0] = duplicate.keys[1];
        assert!(duplicate.validate().is_err());
        duplicate.keys[0] = 0x7b;
        assert!(duplicate.validate().is_err());
        duplicate.keys[0] = 0;
        duplicate.keys[5] = 0;
        assert!(duplicate.validate().is_err());
    }
    #[test]
    fn pairing_decoding_is_strict() {
        assert_eq!(
            qt_bytes("@ByteArray(test\\nvalue\\r\\n)").unwrap(),
            b"test\nvalue\r\n"
        );
        assert!(qt_bytes("@ByteArray(a\\q)").is_err());
    }
}
