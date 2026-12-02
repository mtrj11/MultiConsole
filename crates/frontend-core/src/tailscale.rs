//! Optional installed-client integration. Never stores account credentials or changes routes.
use crate::{remote_play::Process, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    fs,
    net::{Ipv4Addr, SocketAddr, TcpStream},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Peer {
    pub id: String,
    pub name: String,
    pub ip: Ipv4Addr,
    pub online: bool,
}
#[derive(Clone, Debug)]
pub struct Status {
    pub account: String,
    pub account_label: String,
    pub state: String,
    pub ip: Option<Ipv4Addr>,
    pub peers: Vec<Peer>,
    pub tun: bool,
}
impl Status {
    pub fn ready(&self) -> bool {
        self.state == "Running" && self.tun && self.ip.is_some() && !self.account.is_empty()
    }
    pub fn peer(&self, ip: Ipv4Addr) -> Result<&Peer> {
        if !self.ready() {
            return Err("Connect and sign in to Tailscale, then refresh.".into());
        }
        if self.ip == Some(ip) {
            return Err("Choose another PC, not this PC's address.".into());
        }
        self.peers.iter().find(|p| p.ip == ip && p.online)
            .ok_or_else(|| "That PC is not an online peer in your current Tailscale network. Ask the host to share its PC, accept the invitation, then refresh.".into())
    }
}
pub fn is_address(ip: Ipv4Addr) -> bool {
    let b = ip.octets();
    b[0] == 100 && (64..=127).contains(&b[1])
}
fn address(value: &Value) -> Option<Ipv4Addr> {
    value
        .as_array()?
        .iter()
        .filter_map(|v| v.as_str()?.parse::<Ipv4Addr>().ok())
        .find(|ip| is_address(*ip))
}
fn parse_status(bytes: &[u8]) -> Result<Status> {
    let v: Value = serde_json::from_slice(bytes)
        .map_err(|_| "Tailscale returned an unreadable status. Update or restart its client.")?;
    let state = v["BackendState"]
        .as_str()
        .ok_or("Tailscale status has no connection state.")?
        .to_owned();
    let ip = address(&v["TailscaleIPs"]);
    let self_id = v["Self"]["ID"].as_str().unwrap_or_default();
    let user_id = v["Self"]["UserID"].as_u64().unwrap_or_default();
    let tailnet = v["CurrentTailnet"]["StableID"]
        .as_str()
        .filter(|s| !s.is_empty())
        .or(v["CurrentTailnet"]["MagicDNSSuffix"].as_str())
        .unwrap_or_default();
    let account = if self_id.is_empty()
        || tailnet.is_empty()
        || user_id == 0
        || v["Self"]["Expired"].as_bool() == Some(true)
    {
        String::new()
    } else {
        use sha2::{Digest, Sha256};
        format!(
            "{:x}",
            Sha256::digest(format!("{tailnet}\n{user_id}\n{self_id}"))
        )
    };
    let account_label = v["User"][user_id.to_string()]["LoginName"]
        .as_str()
        .unwrap_or("Tailscale user")
        .chars()
        .filter(|c| !c.is_control())
        .take(160)
        .collect();
    let mut peers = Vec::new();
    if let Some(map) = v["Peer"].as_object() {
        for p in map.values() {
            if let Some(peer_ip) = address(&p["TailscaleIPs"]) {
                if Some(peer_ip) == ip {
                    continue;
                }
                let name = p["HostName"]
                    .as_str()
                    .or(p["DNSName"].as_str())
                    .unwrap_or("Unnamed PC");
                peers.push(Peer {
                    id: p["ID"].as_str().unwrap_or_default().to_owned(),
                    name: name.chars().filter(|c| !c.is_control()).take(100).collect(),
                    ip: peer_ip,
                    online: p["Online"].as_bool() == Some(true)
                        && p["InNetworkMap"].as_bool() == Some(true)
                        && p["Expired"].as_bool() != Some(true)
                        && p["ID"].as_str().is_some_and(|s| !s.is_empty()),
                });
            }
        }
    }
    peers.sort_by(|a, b| a.name.cmp(&b.name).then(a.ip.cmp(&b.ip)));
    peers.dedup_by_key(|p| p.ip);
    Ok(Status {
        account,
        account_label,
        state,
        ip,
        peers,
        tun: v["TUN"].as_bool() == Some(true),
    })
}
pub fn executable() -> Option<PathBuf> {
    // Never search PATH or the current directory for a privileged networking tool.
    ["ProgramW6432", "ProgramFiles"]
        .iter()
        .filter_map(std::env::var_os)
        .map(|root| PathBuf::from(root).join("Tailscale/tailscale.exe"))
        .find(|p| p.is_file())
}
fn output(args: &[&str], timeout: Duration) -> Result<Vec<u8>> {
    let exe = executable().ok_or("Install Tailscale on this PC first.")?;
    let out = tempfile::NamedTempFile::new().map_err(|e| e.to_string())?;
    let mut cmd = Command::new(exe);
    cmd.args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(out.reopen().map_err(|e| e.to_string())?);
    crate::remote_play::hidden(&mut cmd);
    let mut child = cmd
        .spawn()
        .map_err(|_| "Could not start Tailscale. Repair its installation.")?;
    let start = Instant::now();
    let result = loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                break if status.success() {
                    Ok(())
                } else {
                    Err("Tailscale could not complete the request. Check that its service is running and you are signed in.".to_owned())
                }
            }
            Err(_) => break Err("Could not read Tailscale process status.".into()),
            Ok(None) => {}
        }
        if start.elapsed() > timeout {
            break Err("Tailscale timed out. Check the connection and try again.".into());
        }
        if out
            .as_file()
            .metadata()
            .map(|m| m.len() > 4 * 1024 * 1024)
            .unwrap_or(true)
        {
            break Err("Tailscale output exceeded the safety limit.".into());
        }
        std::thread::sleep(Duration::from_millis(40));
    };
    let _ = child.kill();
    let _ = child.wait();
    result?;
    if out.as_file().metadata().map_err(|e| e.to_string())?.len() > 4 * 1024 * 1024 {
        return Err("Tailscale output exceeded the safety limit.".into());
    }
    fs::read(out.path()).map_err(|e| e.to_string())
}
pub fn status() -> Result<Status> {
    parse_status(&output(&["status", "--json"], Duration::from_secs(8))?)
}
pub fn validate_peer(ip: Ipv4Addr) -> Result<()> {
    status()?.peer(ip).map(|_| ())
}

#[derive(Clone, Debug)]
pub struct Connection {
    pub ip: Ipv4Addr,
    pub route: String,
    pub latency: String,
    pub reachable: Vec<u16>,
}
fn ping_result(text: &str) -> Result<(String, String)> {
    let line = text
        .lines()
        .rev()
        .find(|l| l.starts_with("pong from ") && l.contains(" via "))
        .ok_or("No Tailscale ping reply. Check sharing and that the other PC is awake.")?;
    let (_, via) = line
        .rsplit_once(" via ")
        .ok_or("Unrecognized Tailscale ping response")?;
    let (route, time) = via
        .rsplit_once(" in ")
        .ok_or("Unrecognized Tailscale ping response")?;
    let route = if route.starts_with("DERP(") {
        "Relayed (DERP)"
    } else if route.starts_with("peer-relay(") {
        "Relayed (peer relay)"
    } else if route.parse::<SocketAddr>().is_ok() {
        "Direct"
    } else {
        "Unknown route"
    };
    Ok((
        route.into(),
        time.chars().filter(|c| !c.is_control()).take(32).collect(),
    ))
}
pub fn check(ip: Ipv4Addr) -> Result<Connection> {
    validate_peer(ip)?;
    let ping = output(
        &[
            "ping",
            "--c=3",
            "--until-direct=false",
            "--timeout=2s",
            &ip.to_string(),
        ],
        Duration::from_secs(12),
    )?;
    let (route, latency) = ping_result(&String::from_utf8_lossy(&ping))?;
    validate_peer(ip)?;
    let reachable = [47984, 47989, 48010]
        .into_iter()
        .filter(|port| {
            TcpStream::connect_timeout(&SocketAddr::from((ip, *port)), Duration::from_secs(2))
                .is_ok()
        })
        .collect();
    Ok(Connection {
        ip,
        route,
        latency,
        reachable,
    })
}
pub fn open_client() -> Result<()> {
    let exe = executable()
        .ok_or("Install Tailscale first.")?
        .with_file_name("tailscale-ipn.exe");
    if !exe.is_file() {
        return Err("Open Tailscale from the Windows Start menu to sign in.".into());
    }
    let mut cmd = Command::new(exe);
    crate::remote_play::hidden(&mut cmd);
    cmd.spawn().map(|_| ()).map_err(|e| e.to_string())
}
// Values cross a Windows elevation boundary. Keep the arguments constrained to
// literal identifiers, and preserve the selected identity rather than just IPs.
fn firewall_request(status: &Status, peers: &[Target]) -> Result<(String, String, String)> {
    if peers.is_empty() || peers.len() > 3 {
        return Err("Select one to three friends to allow hosting.".into());
    }
    if status.account.len() != 64
        || !status
            .account
            .bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
    {
        return Err("Refresh the current Tailscale account before allowing friends.".into());
    }
    let mut ips = std::collections::HashSet::new();
    let mut ids = std::collections::HashSet::new();
    for peer in peers {
        peer.validate_in(status)?;
        if peer.peer_id.is_empty()
            || peer.peer_id.len() > 128
            || !peer
                .peer_id
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
            || !ips.insert(peer.ip)
            || !ids.insert(&peer.peer_id)
        {
            return Err(
                "Invalid or duplicated Tailscale friend identity. Refresh and select again.".into(),
            );
        }
    }
    Ok((
        status.account.clone(),
        peers
            .iter()
            .map(|p| p.ip.to_string())
            .collect::<Vec<_>>()
            .join(","),
        peers
            .iter()
            .map(|p| p.peer_id.as_str())
            .collect::<Vec<_>>()
            .join(","),
    ))
}

pub fn setup(home: &Path, peers: Option<&[Target]>) -> Result<Process> {
    let root = crate::remote_play::runtime_root(home);
    fs::create_dir_all(&root).map_err(|e| e.to_string())?;
    let script = root.join("setup-tailscale.ps1");
    fs::write(
        &script,
        include_str!("../../../scripts/setup-tailscale.ps1"),
    )
    .map_err(|e| e.to_string())?;
    let mut cmd = Command::new("powershell.exe");
    cmd.args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"])
        .arg(crate::launch::native_path(&script))
        .arg("-RuntimeRoot")
        .arg(crate::launch::native_path(&root));
    if let Some(peers) = peers {
        if peers.is_empty() {
            cmd.args(["-Action", "Revoke"]);
            return Process::spawn(cmd, root.join("tailscale-setup.log"));
        }
        let (account, addresses, ids) = firewall_request(&status()?, peers)?;
        crate::remote_play::verify_game_only(home)?;
        cmd.args([
            "-Action",
            "Firewall",
            "-Peers",
            &addresses,
            "-PeerIds",
            &ids,
            "-ExpectedAccount",
            &account,
        ]);
    } else {
        cmd.args(["-Action", "Install"]);
    }
    Process::spawn(cmd, root.join("tailscale-setup.log"))
}

#[cfg(test)]
mod firewall_identity_tests {
    use super::*;
    #[test]
    fn firewall_request_binds_account_and_device_not_reused_ip() {
        let peer = Peer {
            id: "nFriend_123".into(),
            name: "Friend".into(),
            ip: "100.64.0.2".parse().unwrap(),
            online: true,
        };
        let status = Status {
            account: "a".repeat(64),
            account_label: "Owner".into(),
            state: "Running".into(),
            ip: Some("100.64.0.1".parse().unwrap()),
            peers: vec![peer.clone()],
            tun: true,
        };
        let target = Target::from_status(&status, peer.ip).unwrap();
        assert_eq!(
            firewall_request(&status, std::slice::from_ref(&target)).unwrap(),
            (status.account.clone(), peer.ip.to_string(), peer.id.clone())
        );
        let mut switched = status.clone();
        switched.account = "b".repeat(64);
        assert!(firewall_request(&switched, std::slice::from_ref(&target)).is_err());
        let mut reused = status.clone();
        reused.peers[0].id = "nReplacement".into();
        assert!(firewall_request(&reused, std::slice::from_ref(&target)).is_err());
        let mut expired = status.clone();
        expired.peers[0].online = false;
        assert!(firewall_request(&expired, std::slice::from_ref(&target)).is_err());
        assert!(firewall_request(&status, &[target.clone(), target]).is_err());
        assert!(firewall_request(&status, &[]).is_err());
        let mut invalid = status;
        invalid.peers[0].id = "friend\" -Action Revoke".into();
        let unsafe_target = Target::from_status(&invalid, peer.ip).unwrap();
        assert!(firewall_request(&invalid, &[unsafe_target]).is_err());
    }
}

/// A selected host is bound to the signed-in local account and stable peer ID.
#[derive(Clone, Debug)]
pub struct Target {
    pub account: String,
    pub peer_id: String,
    pub ip: Ipv4Addr,
}
impl Target {
    pub fn from_status(status: &Status, ip: Ipv4Addr) -> Result<Self> {
        let peer = status.peer(ip)?;
        Ok(Self {
            account: status.account.clone(),
            peer_id: peer.id.clone(),
            ip,
        })
    }
    pub fn validate_in(&self, status: &Status) -> Result<()> {
        if status.account != self.account || status.peer(self.ip)?.id != self.peer_id {
            return Err("The signed-in account or selected host identity changed. Refresh and select your friend again.".into());
        }
        Ok(())
    }
    pub fn validate(&self) -> Result<()> {
        self.validate_in(&status()?)
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Friend {
    pub peer_id: String,
    pub name: String,
}
#[derive(Default, Serialize, Deserialize)]
pub struct Profile {
    pub nickname: String,
    pub friends: Vec<Friend>,
}
#[derive(Default, Serialize, Deserialize)]
pub struct Profiles {
    accounts: std::collections::BTreeMap<String, Profile>,
}
impl Profiles {
    pub fn load(home: &Path) -> Result<Self> {
        let path = home.join("remote-play/profiles.json");
        let file = match fs::File::open(&path) {
            Ok(f) => f,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(e.to_string()),
        };
        use std::io::Read;
        let mut bytes = Vec::new();
        file.take(256 * 1024 + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| e.to_string())?;
        if bytes.len() > 256 * 1024 {
            return Err("Local profiles file is too large. It was not changed.".into());
        }
        let value:Self=serde_json::from_slice(&bytes).map_err(|_|"Local profiles could not be read. The file was preserved; repair it before saving friends.")?;
        value.validate()?;
        Ok(value)
    }
    fn validate(&self) -> Result<()> {
        if self.accounts.len() > 32 {
            return Err("Too many local profiles.".into());
        }
        for (id, p) in &self.accounts {
            if id.len() != 64
                || !id.bytes().all(|c| c.is_ascii_hexdigit())
                || !valid_label(&p.nickname)
                || p.friends.len() > 100
            {
                return Err("Invalid local profile data.".into());
            }
            let mut seen = std::collections::HashSet::new();
            for f in &p.friends {
                if f.peer_id.is_empty()
                    || f.peer_id.len() > 128
                    || f.peer_id.chars().any(char::is_control)
                    || !valid_label(&f.name)
                    || !seen.insert(&f.peer_id)
                {
                    return Err("Invalid or duplicated friend identity.".into());
                }
            }
        }
        Ok(())
    }
    pub fn get(&self, account: &str) -> Option<&Profile> {
        self.accounts.get(account)
    }
    pub fn save_profile(&mut self, home: &Path, account: &str, nickname: &str) -> Result<()> {
        if !valid_label(nickname) || nickname.trim().is_empty() {
            return Err("Choose a profile name of 1–64 visible characters.".into());
        }
        let old = self.accounts.get(account).map(|p| p.nickname.clone());
        self.accounts.entry(account.into()).or_default().nickname = nickname.trim().into();
        if let Err(e) = self.save(home) {
            if let Some(old) = old {
                self.accounts.get_mut(account).unwrap().nickname = old;
            } else {
                self.accounts.remove(account);
            }
            return Err(e);
        }
        Ok(())
    }
    pub fn add(&mut self, home: &Path, status: &Status, peer: &Peer) -> Result<()> {
        if status.peer(peer.ip)?.id != peer.id {
            return Err(
                "The selected friend's device identity changed. Refresh before saving.".into(),
            );
        }
        if !self.accounts.contains_key(&status.account) {
            return Err("Save your local profile name first.".into());
        }
        let profile = self.accounts.get_mut(&status.account).unwrap();
        if profile.friends.iter().any(|f| f.peer_id == peer.id) {
            return Ok(());
        }
        if profile.friends.len() >= 100 {
            return Err("This profile already has 100 saved friends.".into());
        }
        profile.friends.push(Friend {
            peer_id: peer.id.clone(),
            name: peer
                .name
                .chars()
                .filter(|c| !c.is_control())
                .take(64)
                .collect(),
        });
        if let Err(e) = self.save(home) {
            self.accounts
                .get_mut(&status.account)
                .unwrap()
                .friends
                .pop();
            return Err(e);
        }
        Ok(())
    }
    pub fn remove(&mut self, home: &Path, account: &str, peer_id: &str) -> Result<()> {
        let Some(profile) = self.accounts.get_mut(account) else {
            return Ok(());
        };
        let old = profile.friends.clone();
        profile.friends.retain(|f| f.peer_id != peer_id);
        if let Err(e) = self.save(home) {
            self.accounts.get_mut(account).unwrap().friends = old;
            return Err(e);
        }
        Ok(())
    }
    fn save(&self, home: &Path) -> Result<()> {
        self.validate()?;
        crate::save_json(&home.join("remote-play/profiles.json"), self)
    }
}
fn valid_label(text: &str) -> bool {
    text.chars().count() <= 64 && !text.chars().any(char::is_control)
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    pub internet: bool,
    pub address: String,
}
impl Preferences {
    pub fn load(home: &Path) -> Self {
        crate::load_json(&home.join("remote-play/network.json")).unwrap_or_default()
    }
    pub fn save(&self, home: &Path) -> Result<()> {
        crate::save_json(&home.join("remote-play/network.json"), self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn verified_peer_required() {
        let raw=br#"{"BackendState":"Running","TUN":true,"Self":{"ID":"self","UserID":1},"CurrentTailnet":{"StableID":"network"},"TailscaleIPs":["100.64.0.1"],"Peer":{"a":{"ID":"friend","HostName":"Friend","Online":true,"InNetworkMap":true,"TailscaleIPs":["100.64.0.2"]},"b":{"Online":false,"TailscaleIPs":["100.64.0.3"]},"v6":{"Online":true,"TailscaleIPs":["fd7a:115c:a1e0::1"]}}}"#;
        let s = parse_status(raw).unwrap();
        assert!(s.peer("100.64.0.2".parse().unwrap()).is_ok());
        for ip in ["100.64.0.1", "100.64.0.3", "100.64.0.4", "8.8.8.8"] {
            assert!(s.peer(ip.parse().unwrap()).is_err());
        }
        let mut stopped = s.clone();
        stopped.state = "Stopped".into();
        assert!(!stopped.ready());
        stopped.state = "Running".into();
        stopped.tun = false;
        assert!(!stopped.ready());
        assert!(parse_status(b"null").is_err());
        assert!(parse_status(b"{}").is_err());
        assert!(
            !parse_status(br#"{"BackendState":"NeedsLogin","Peer":null}"#)
                .unwrap()
                .ready()
        );
    }
    #[test]
    fn range_and_route_parsing() {
        for ip in ["100.64.0.1", "100.127.255.254"] {
            assert!(is_address(ip.parse().unwrap()));
        }
        for ip in ["100.63.255.255", "100.128.0.1", "192.168.1.2"] {
            assert!(!is_address(ip.parse().unwrap()));
        }
        let p=ping_result("pong from pc (100.64.0.2) via DERP(lax) in 40ms\npong from pc (100.64.0.2) via 1.2.3.4:4567 in 12ms").unwrap();
        assert_eq!(p, ("Direct".into(), "12ms".into()));
        assert_eq!(
            ping_result("pong from pc (100.64.0.2) via peer-relay(peer) in 5ms")
                .unwrap()
                .0,
            "Relayed (peer relay)"
        );
        assert!(ping_result("ping timed out").is_err());
        assert_eq!(
            ping_result("pong from pc (100.64.0.2) via DERP(lax) in 40ms")
                .unwrap()
                .0,
            "Relayed (DERP)"
        );
    }

    fn fixture() -> Status {
        parse_status(br#"{"BackendState":"Running","TUN":true,"Self":{"ID":"self","UserID":1},"CurrentTailnet":{"StableID":"network"},"TailscaleIPs":["100.64.0.1"],"Peer":{"a":{"ID":"friend","HostName":"Friend","Online":true,"InNetworkMap":true,"TailscaleIPs":["100.64.0.2"]}}}"#).unwrap()
    }
    #[test]
    fn targets_reject_account_changes_and_address_reuse() {
        let status = fixture();
        let target = Target::from_status(&status, status.peers[0].ip).unwrap();
        assert!(target.validate_in(&status).is_ok());
        let mut changed = status.clone();
        changed.account = "b".repeat(64);
        assert!(target.validate_in(&changed).is_err());
        changed = status.clone();
        changed.peers[0].id = "replacement".into();
        assert!(target.validate_in(&changed).is_err());
        changed = status;
        changed.peers[0].online = false;
        assert!(target.validate_in(&changed).is_err());
    }
    #[test]
    fn local_friends_isolate_accounts_and_preserve_corruption() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let status = fixture();
        let mut profiles = Profiles::load(home).unwrap();
        profiles
            .save_profile(home, &status.account, "Player one")
            .unwrap();
        profiles.add(home, &status, &status.peers[0]).unwrap();
        profiles.add(home, &status, &status.peers[0]).unwrap();
        assert_eq!(
            Profiles::load(home)
                .unwrap()
                .get(&status.account)
                .unwrap()
                .friends
                .len(),
            1
        );
        assert!(profiles.get(&"b".repeat(64)).is_none());
        let mut stale = status.peers[0].clone();
        stale.id = "different".into();
        assert!(profiles.add(home, &status, &stale).is_err());
        profiles.remove(home, &status.account, "friend").unwrap();
        assert!(Profiles::load(home)
            .unwrap()
            .get(&status.account)
            .unwrap()
            .friends
            .is_empty());
        let file = home.join("remote-play/profiles.json");
        fs::write(&file, b"broken original").unwrap();
        assert!(Profiles::load(home).is_err());
        assert_eq!(fs::read(file).unwrap(), b"broken original");
    }
}
