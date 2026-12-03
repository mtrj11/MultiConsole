//! Wii semantic input over the stream's existing mutually authenticated TLS pairing.
//! Four slots belong to explicit (PC, device) pairs. No OS input injection.
use crate::{remote_play::HostApi, Result};
use serde::{Deserialize, Serialize};
use std::{
    io::{BufRead, BufReader, Read, Write},
    path::Path,
    process::{Child, Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc, Mutex,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Setup {
    pub local: [bool; 4],
    pub nunchuk: [bool; 4],
}
impl Default for Setup {
    fn default() -> Self {
        Self {
            local: [true, false, false, false],
            nunchuk: [false; 4],
        }
    }
}
impl Setup {
    pub fn mask(players: u8) -> u8 {
        if (2..=4).contains(&players) {
            (1 << players) - 1
        } else {
            0
        }
    }
    pub fn local_mask(&self, players: u8) -> u8 {
        Self::mask(players)
            & self
                .local
                .iter()
                .enumerate()
                .fold(0, |m, (i, b)| m | ((*b as u8) << i))
    }
    pub fn nunchuk_mask(&self, players: u8) -> u8 {
        Self::mask(players)
            & self
                .nunchuk
                .iter()
                .enumerate()
                .fold(0, |m, (i, b)| m | ((*b as u8) << i))
    }
    pub fn validate(&self, players: u8) -> Result<()> {
        let mask = Self::mask(players);
        if mask == 0 || self.local_mask(players) == mask {
            return Err("Choose 2–4 players, with at least one slot for a friend.".into());
        }
        Ok(())
    }
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Assignment {
    pub uuid: String,
    pub device: String,
}
#[derive(Clone, Debug, Deserialize)]
pub struct Device {
    pub uuid: String,
    pub device: String,
    pub fresh: bool,
    pub gyro: bool,
    pub nunchuk: bool,
    pub nunchuk_motion: bool,
}
#[derive(Clone, Debug, Deserialize)]
pub struct RoomSlot {
    pub uuid: String,
    pub device: String,
    pub nunchuk: bool,
    pub ready: bool,
}
#[derive(Clone, Debug, Deserialize)]
pub struct Room {
    pub v: u8,
    pub session: String,
    pub revision: u64,
    pub phase: String,
    pub mask: u8,
    pub you: String,
    pub ticket: String,
    pub slots: [RoomSlot; 4],
    pub clients: u8,
}
impl Room {
    pub(crate) fn from_response(value: serde_json::Value) -> Result<Self> {
        crate::remote_compat::Contract::WiiLobby.validate(&value)?;
        let room: Self = serde_json::from_value(value)
            .map_err(|_| "The host returned an incomplete Wii lobby response.")?;
        let mut assigned = std::collections::HashSet::new();
        if !nonce(&room.session)
            || room.revision == 0
            || !matches!(room.phase.as_str(), "waiting" | "starting" | "playing")
            || !matches!(room.mask, 3 | 7 | 15)
            || room.clients > 3
            || !identity(&room.you)
            || (room.you == "@host" && !room.ticket.is_empty())
            || (room.you != "@host" && !nonce(&room.ticket))
            || room.slots.iter().enumerate().any(|(i, slot)| {
                (!slot.uuid.is_empty() && !identity(&slot.uuid))
                    || (!slot.device.is_empty()
                        && (!device_id(&slot.device) || slot.uuid.is_empty()))
                    || (slot.ready && (slot.device.is_empty() || slot.uuid.is_empty()))
                    || (room.mask & (1 << i) == 0
                        && (!slot.uuid.is_empty() || slot.ready || !slot.device.is_empty()))
                    || (!slot.device.is_empty() && !assigned.insert((&slot.uuid, &slot.device)))
            })
        {
            return Err("Invalid Wii lobby assignments. Rejoin the host's lobby.".into());
        }
        Ok(room)
    }

    pub fn request(&self, action: &str) -> serde_json::Value {
        if self.you == "@host" {
            serde_json::json!({"action":action})
        } else {
            serde_json::json!({"action":action,"session":self.session,"ticket":self.ticket})
        }
    }
    pub fn claim(
        &self,
        player: usize,
        device: &str,
        nunchuk: bool,
        release: bool,
    ) -> serde_json::Value {
        let mut body = self.request("claim");
        body["revision"] = self.revision.into();
        body["player"] = (player + 1).into();
        body["device"] = device.into();
        body["nunchuk"] = nunchuk.into();
        body["release"] = release.into();
        body
    }
    pub fn setup(&self) -> Setup {
        Setup {
            local: std::array::from_fn(|i| self.slots[i].uuid == "@host"),
            nunchuk: std::array::from_fn(|i| self.slots[i].nunchuk),
        }
    }
}
#[derive(Clone, Debug, Deserialize)]
pub struct Lobby {
    pub slots: [Assignment; 4],
    pub devices: Vec<Device>,
    pub mask: u8,
}
#[derive(Clone, Debug, Deserialize)]
struct Assigned {
    device: String,
    player: u8,
    nunchuk: bool,
}
#[derive(Clone, Debug, Deserialize)]
struct Lease {
    v: u8,
    session: String,
    epoch: u64,
    assignments: Vec<Assigned>,
}
#[derive(Default)]
struct InputSequence {
    identity: Option<(String, u64)>,
    last: u64,
}
impl InputSequence {
    fn next(&mut self, lease: &Lease) -> Result<u64> {
        // A failed response does not mean the host rejected the last packet.
        // Keep replay protection independent of the cached/refreshed lease.
        let identity = (lease.session.clone(), lease.epoch);
        if self.identity.as_ref() != Some(&identity) {
            self.identity = Some(identity);
            self.last = 0;
        }
        self.last = self
            .last
            .checked_add(1)
            .ok_or("Wii session sequence exhausted")?;
        Ok(self.last)
    }
}
fn nonce(value: &str) -> bool {
    value.len() == 32 && value.bytes().all(|b| b.is_ascii_hexdigit())
}
fn device_id(value: &str) -> bool {
    (16..=64).contains(&value.len())
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
fn identity(value: &str) -> bool {
    !value.is_empty() && value.len() <= 64 && !value.chars().any(char::is_control)
}
impl Lease {
    fn from_response(value: serde_json::Value) -> Result<Self> {
        crate::remote_compat::Contract::WiiInput.validate(&value)?;
        let lease: Self = serde_json::from_value(value)
            .map_err(|_| "The host returned incomplete Wii controller assignments.")?;
        let mut players = std::collections::HashSet::new();
        let mut devices = std::collections::HashSet::new();
        if !nonce(&lease.session)
            || lease.epoch == 0
            || lease.assignments.len() > 4
            || lease.assignments.iter().any(|a| {
                !(1..=4).contains(&a.player)
                    || !device_id(&a.device)
                    || !players.insert(a.player)
                    || !devices.insert(&a.device)
            })
        {
            return Err("Invalid Wii controller assignments. Rejoin the host's lobby.".into());
        }
        Ok(lease)
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sample {
    pub device: String,
    pub sequence: u64,
    pub age_ms: u32,
    pub buttons: u16,
    pub accel_valid: bool,
    pub gyro_valid: bool,
    pub accel: [f32; 3],           // gravity units, remote axes
    pub gyro: [f32; 3],            // radians/sec, remote axes
    pub ir: [Option<[f32; 2]>; 4], // raw sensor view 0..1, absent object = None
    pub stick: [f32; 2],
    pub nunchuk_buttons: u8,
    pub nunchuk_connected: bool,
    pub nunchuk_age_ms: u32,
    pub nunchuk_accel_valid: bool,
    pub nunchuk_accel: [f32; 3], // gravity units, independent of the Remote
}
impl Sample {
    pub fn validate(&self) -> Result<()> {
        if !(16..=64).contains(&self.device.len())
            || !self
                .device
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            || self.age_ms > 60000
            || self.buttons & !0x1f9f != 0
            || self.nunchuk_buttons > 3
            || self.nunchuk_age_ms > 60000
            || (self.nunchuk_accel_valid && !self.nunchuk_connected)
            || !self
                .nunchuk_accel
                .iter()
                .all(|v| v.is_finite() && v.abs() <= 16.0)
            || !self.accel.iter().all(|v| v.is_finite() && v.abs() <= 16.0)
            || !self.gyro.iter().all(|v| v.is_finite() && v.abs() <= 40.0)
            || !self.stick.iter().all(|v| v.is_finite() && v.abs() <= 1.0)
            || !self
                .ir
                .iter()
                .flatten()
                .flatten()
                .all(|v| v.is_finite() && (0.0..=1.0).contains(v))
        {
            return Err("Invalid Wii controller sample; input was not sent.".into());
        }
        Ok(())
    }
}
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Snapshot {
    pub samples: Vec<Sample>,
    pub status: String,
    #[serde(default)]
    pub mouse: Option<MousePosition>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MousePosition {
    pub pid: u32,
    pub position: [f32; 2],
}

#[derive(Default)]
struct MousePointer {
    device: Option<String>,
    pid: u32,
    standard: bool,
    owner: Option<(String, u8)>,
}

impl MousePointer {
    fn apply(&mut self, lease: &Lease, snapshot: &mut Snapshot, elapsed: u32) {
        let Some(device) = self.device.clone() else {
            return;
        };
        let owner = lease
            .assignments
            .iter()
            .find(|a| a.device == device)
            .map(|a| (lease.session.clone(), a.player));
        if self.owner.is_some() && self.owner != owner {
            self.device = None;
            self.owner = None;
        } else if owner.is_some() {
            self.owner = owner;
            let pointer = snapshot
                .mouse
                .as_ref()
                .filter(|p| elapsed < 250 && self.pid != 0 && p.pid == self.pid)
                .map(|p| p.position);
            apply_mouse_pointer(&mut snapshot.samples, pointer, &device);
        }
    }
}

fn apply_mouse_pointer(samples: &mut [Sample], pointer: Option<[f32; 2]>, device: &str) {
    for sample in samples.iter_mut().filter(|s| s.device == device) {
        sample.ir = [None; 4];
        if sample.age_ms < 250 {
            if let Some([x, y]) =
                pointer.filter(|p| p.iter().all(|v| v.is_finite() && (0.0..=1.0).contains(v)))
            {
                // The receiver writes these directly into the remote's camera report.
                let x = (1.0 - x).clamp(48.0 / 1023.0, 975.0 / 1023.0);
                sample.ir[0] = Some([x - 48.0 / 1023.0, y]);
                sample.ir[1] = Some([x + 48.0 / 1023.0, y]);
            }
        }
    }
}
#[derive(Clone)]
pub enum Endpoint {
    Host(HostApi),
    Guest {
        client: reqwest::blocking::Client,
        address: String,
    },
}
impl Endpoint {
    pub fn guest(home: &Path, address: &str) -> Result<Self> {
        let (client, address) = crate::guest_keyboard::paired_client(home, address)?;
        Ok(Self::Guest { client, address })
    }
    pub fn room(&self, body: serde_json::Value) -> Result<Room> {
        let value = self.request_path("room", Some(body))?;
        if value["unsupported"] == true {
            return Err("This host has no pre-game Wii lobby. Use Join running game, or ask the host to open a Wii lobby.".into());
        }
        Room::from_response(value)
    }
    pub fn leave(&self, room: &Room) -> Result<()> {
        self.request_path("room", Some(room.request("leave")))?;
        Ok(())
    }
    fn request(&self, body: Option<serde_json::Value>) -> Result<serde_json::Value> {
        self.request_path("wii", body)
    }
    fn request_path(
        &self,
        path: &str,
        body: Option<serde_json::Value>,
    ) -> Result<serde_json::Value> {
        match self {
            Self::Host(api) => api.request(&format!("multiconsole/{path}"), body),
            Self::Guest { client, address } => {
                // The worker rechecks membership periodically; TLS pins every request.
                let url = format!("https://{address}:47984/multiconsole/{path}");
                let request = if let Some(body) = body {
                    client.post(url).json(&body)
                } else {
                    client.get(url)
                };
                let response = request
                    .timeout(Duration::from_millis(700))
                    .send()
                    .and_then(|r| r.error_for_status())
                    .map_err(|e| format!("Wii link: {e}"))?;
                let mut bytes = Vec::new();
                response
                    .take(4097)
                    .read_to_end(&mut bytes)
                    .map_err(|e| e.to_string())?;
                if bytes.len() > 4096 {
                    return Err("Wii host response exceeds the limit.".into());
                }
                serde_json::from_slice(&bytes).map_err(|e| e.to_string())
            }
        }
    }
}
pub struct Provider {
    child: Child,
    #[cfg(windows)]
    guard: Option<job_limits::Guard>,
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
    diagnostic: Option<JoinHandle<()>>,
    snapshot: Arc<Mutex<(Snapshot, Instant)>>,
    status: Arc<Mutex<String>>,
    endpoint: mpsc::Sender<Endpoint>,
    attached: AtomicBool,
    alive: Arc<AtomicBool>,
    mouse: Arc<Mutex<MousePointer>>,
}
impl Provider {
    pub fn mouse_device(&self) -> Option<String> {
        self.mouse.lock().ok().and_then(|m| m.device.clone())
    }
    pub fn set_mouse_device(&self, device: Option<String>) {
        if let Ok(mut mouse) = self.mouse.lock() {
            mouse.device = device;
            mouse.owner = None;
        }
    }
    pub fn set_mouse_window(&self, pid: u32) {
        if let Ok(mut mouse) = self.mouse.lock() {
            mouse.pid = pid;
        }
    }
    pub fn mouse_standard(&self) -> bool {
        self.mouse.lock().is_ok_and(|m| m.standard)
    }
    pub fn set_mouse_standard(&self, standard: bool) {
        if let Ok(mut mouse) = self.mouse.lock() {
            mouse.standard = standard;
        }
    }
    pub fn start(home: &Path, endpoint: Endpoint) -> Result<Self> {
        Self::start_inner(home, Some(endpoint))
    }
    /// Connect and test physical remotes without a game, host or network session.
    pub fn discover(home: &Path) -> Result<Self> {
        Self::start_inner(home, None)
    }
    pub fn attach(&self, endpoint: Endpoint) -> Result<()> {
        if !self.alive.load(Ordering::Relaxed) {
            return Err("Wii connection stopped. Disconnect and connect again.".into());
        }
        if self.attached.swap(true, Ordering::Relaxed) {
            return Err(
                "These remotes are already connected to a lobby. Leave it before joining another."
                    .into(),
            );
        }
        self.endpoint
            .send(endpoint)
            .map_err(|_| "Wii connection stopped. Disconnect and connect again.".into())
    }
    fn start_inner(home: &Path, mut endpoint: Option<Endpoint>) -> Result<Self> {
        let executable = crate::wii_helper::prepare(home)?;
        let log_path = home.join("wii-connection.log");
        crate::archive_import::plain_ancestors(&log_path)?;
        let mut log = std::fs::File::create(&log_path)
            .map_err(|e| format!("Cannot open Wii connection log: {e}"))?;
        let mut command = Command::new(&executable.path);
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x08000000);
        }
        #[cfg(windows)]
        let (mut child, guard) = job_limits::Limits::new()
            .spawn(&mut command)
            .map_err(|e| format!("Cannot start Wii controller connection: {e}"))?;
        #[cfg(not(windows))]
        let mut child = command
            .spawn()
            .map_err(|e| format!("Cannot start Wii controller connection: {e}"))?;
        let stdout = child.stdout.take().ok_or("Wii helper has no output pipe")?;
        let stderr = child
            .stderr
            .take()
            .ok_or("Wii helper has no diagnostic pipe")?;
        let diagnostic = thread::spawn(move || {
            use std::io::{Seek, Write};
            let mut reader = BufReader::new(stderr);
            let mut size = 0;
            loop {
                let mut line = Vec::new();
                match reader.by_ref().take(2048).read_until(b'\n', &mut line) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {}
                }
                if size + line.len() > 65536 {
                    let _ = log.set_len(0);
                    let _ = log.rewind();
                    size = 0;
                }
                size += line.len();
                let _ = log.write_all(&line);
            }
        });
        let mut stdin = child.stdin.take().ok_or("Wii helper has no control pipe")?;
        let snapshot = Arc::new(Mutex::new((Snapshot::default(), Instant::now())));
        let alive = Arc::new(AtomicBool::new(true));
        let reader_alive = alive.clone();
        let reader_snapshot = snapshot.clone();
        thread::spawn(move || {
            let mut reader = BufReader::new(stdout);
            loop {
                let mut line = String::new();
                let Ok(n) = reader.by_ref().take(16385).read_line(&mut line) else {
                    break;
                };
                if n == 0 || n > 16384 || !line.ends_with('\n') {
                    break;
                }
                let Ok(value) = serde_json::from_str::<Snapshot>(&line) else {
                    break;
                };
                if value.samples.len() > 4
                    || value.status.len() > 512
                    || value.samples.iter().any(|s| s.validate().is_err())
                    || value.mouse.as_ref().is_some_and(|p| {
                        p.position
                            .iter()
                            .any(|v| !v.is_finite() || !(0.0..=1.0).contains(v))
                    })
                {
                    break;
                }
                if let Ok(mut state) = reader_snapshot.lock() {
                    *state = (value, Instant::now());
                }
            }
            if let Ok(mut state) = reader_snapshot.lock() {
                state.0.samples.clear();
                state.0.status =
                    "Controller helper stopped. Reconnect controllers to try again.".into();
            }
            reader_alive.store(false, Ordering::Relaxed);
        });
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let state = snapshot.clone();
        let status = Arc::new(Mutex::new(
            if endpoint.is_some() {
                "Connecting to the Wii lobby…"
            } else {
                "Connect up to four remotes. No game or lobby is needed."
            }
            .into(),
        ));
        let message = status.clone();
        let attached = AtomicBool::new(endpoint.is_some());
        let (endpoint_send, endpoint_receive) = mpsc::channel();
        let mouse = Arc::new(Mutex::new(MousePointer::default()));
        let worker_mouse = mouse.clone();
        let worker = thread::spawn(move || {
            let mut lease: Option<Lease> = None;
            let mut sequence = InputSequence::default();
            let mut refreshed = Instant::now();
            let mut last_leds = String::new();
            let mut peer_checked = Instant::now();
            while !flag.load(Ordering::Relaxed) {
                if let Ok(next) = endpoint_receive.try_recv() {
                    // A new authenticated session must acquire its own lease. Never
                    // carry player assignments or sequence numbers between lobbies.
                    endpoint = Some(next);
                    lease = None;
                    sequence = InputSequence::default();
                    last_leds.clear();
                    peer_checked = Instant::now() - Duration::from_secs(6);
                    let _ = writeln!(stdin, "{{\"leds\":{{}},\"nunchuk\":{{}}}}");
                }
                let Some(endpoint) = endpoint.as_ref() else {
                    thread::sleep(Duration::from_millis(20));
                    continue;
                };
                let result = (|| -> Result<()> {
                    if peer_checked.elapsed() > Duration::from_secs(5) {
                        if let Endpoint::Guest { address, .. } = endpoint {
                            crate::remote_play::peer_address(address)?;
                        }
                        peer_checked = Instant::now();
                    }
                    if lease.is_none() || refreshed.elapsed() > Duration::from_secs(1) {
                        let new = Lease::from_response(endpoint.request(None)?)?;
                        let leds: std::collections::BTreeMap<_, _> = new
                            .assignments
                            .iter()
                            .map(|a| (a.device.clone(), 1u8 << (a.player - 1)))
                            .collect();
                        let nunchuk: std::collections::BTreeMap<_, _> = new
                            .assignments
                            .iter()
                            .map(|a| (a.device.clone(), a.nunchuk))
                            .collect();
                        let mouse = worker_mouse
                            .lock()
                            .map_err(|_| "Mouse settings unavailable")?;
                        let pid = if mouse.device.is_some() { mouse.pid } else { 0 };
                        let line = serde_json::json!({"leds":leds,"nunchuk":nunchuk,"mouse":{"pid":pid,"aspect":if mouse.standard {4.0/3.0} else {16.0/9.0}}}).to_string();
                        if line != last_leds {
                            writeln!(stdin, "{line}").map_err(|_| "Wii helper stopped")?;
                            last_leds = line;
                        }
                        lease = Some(new);
                        refreshed = Instant::now();
                    }
                    let (mut value, at) = state
                        .lock()
                        .map_err(|_| "Wii input state unavailable")?
                        .clone();
                    let elapsed = at.elapsed().as_millis().min(60000) as u32;
                    for s in &mut value.samples {
                        s.age_ms = s.age_ms.saturating_add(elapsed).min(60000);
                        s.nunchuk_age_ms = s.nunchuk_age_ms.saturating_add(elapsed).min(60000);
                    }
                    if elapsed > 250 {
                        value.samples.clear();
                    }
                    let current = lease.as_ref().ok_or("No Wii lease")?;
                    {
                        let mut mouse = worker_mouse
                            .lock()
                            .map_err(|_| "Mouse settings unavailable")?;
                        mouse.apply(current, &mut value, elapsed);
                    }
                    let seq = sequence.next(current)?;
                    endpoint.request(Some(serde_json::json!({"v":current.v,"session":current.session,"epoch":current.epoch,"sequence":seq,"samples":value.samples})))?;
                    Ok(())
                })();
                if let Ok(mut message) = message.lock() {
                    *message = match &result {
                        Ok(()) => {
                            let assigned = lease
                                .as_ref()
                                .map(|l| {
                                    l.assignments
                                        .iter()
                                        .map(|a| {
                                            format!(
                                                "{} → Player {}",
                                                a.device.chars().take(8).collect::<String>(),
                                                a.player
                                            )
                                        })
                                        .collect::<Vec<_>>()
                                        .join(" · ")
                                })
                                .unwrap_or_default();
                            if assigned.is_empty() {
                                "Wii input connected. Choose a free player slot below and assign your remote."
                                    .into()
                            } else {
                                assigned
                            }
                        }
                        Err(e) => e.clone(),
                    };
                }
                if result.is_err() {
                    lease = None;
                }
                for _ in 0..if result.is_ok() { 2 } else { 50 } {
                    if flag.load(Ordering::Relaxed) {
                        break;
                    }
                    thread::sleep(Duration::from_millis(10));
                }
            }
            if let (Some(lease), Some(endpoint)) = (lease, endpoint) {
                if let Ok(seq) = sequence.next(&lease) {
                    let _=endpoint.request(Some(serde_json::json!({"v":2,"session":lease.session,"epoch":lease.epoch,"sequence":seq,"samples":[]})));
                }
            }
        });
        Ok(Self {
            child,
            #[cfg(windows)]
            guard: Some(guard),
            stop,
            worker: Some(worker),
            diagnostic: Some(diagnostic),
            snapshot,
            status,
            endpoint: endpoint_send,
            attached,
            alive,
            mouse,
        })
    }
    pub fn snapshot(&self) -> Snapshot {
        self.snapshot
            .lock()
            .map(|s| {
                let mut value = s.0.clone();
                let age = s.1.elapsed().as_millis().min(60000) as u32;
                for sample in &mut value.samples {
                    sample.age_ms = sample.age_ms.saturating_add(age).min(60000);
                    sample.nunchuk_age_ms = sample.nunchuk_age_ms.saturating_add(age).min(60000);
                }
                value
            })
            .unwrap_or_default()
    }
    pub fn status(&self) -> String {
        self.status.lock().map(|s| s.clone()).unwrap_or_default()
    }
}
impl Drop for Provider {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        #[cfg(windows)]
        self.guard.take();
        let _ = self.child.kill();
        let _ = self.child.wait();
        if let Some(diagnostic) = self.diagnostic.take() {
            let _ = diagnostic.join();
        }
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mouse_changes_only_fresh_selected_remote_ir() {
        let sample = Sample {
            device: "a".repeat(64),
            sequence: 52,
            age_ms: 9,
            buttons: 12,
            accel_valid: true,
            gyro_valid: true,
            accel: [0.1, 0.2, 1.0],
            gyro: [0.3; 3],
            ir: [Some([0.3, 0.4]); 4],
            stick: [0.2, -0.5],
            nunchuk_buttons: 3,
            nunchuk_connected: true,
            nunchuk_age_ms: 11,
            nunchuk_accel_valid: true,
            nunchuk_accel: [0.4, 0.2, 1.1],
        };
        let mut other = sample.clone();
        other.device = "b".repeat(64);
        let mut samples = vec![sample.clone(), other.clone()];
        apply_mouse_pointer(&mut samples, Some([0.8, 0.2]), &sample.device);
        assert_ne!(samples[0].ir, sample.ir);
        let center = (samples[0].ir[0].unwrap()[0] + samples[0].ir[1].unwrap()[0]) / 2.0;
        assert!(
            (center - 0.2).abs() < 0.001,
            "screen right maps to camera left"
        );
        let mut expected = sample.clone();
        expected.ir = samples[0].ir;
        assert_eq!(
            serde_json::to_value(&samples[0]).unwrap(),
            serde_json::to_value(expected).unwrap()
        );
        assert_eq!(
            serde_json::to_value(&samples[1]).unwrap(),
            serde_json::to_value(other).unwrap()
        );
        // Moving the mouse cannot revive a silent/disconnected controller.
        samples[0].age_ms = 250;
        apply_mouse_pointer(&mut samples, Some([0.2, 0.7]), &sample.device);
        assert_eq!(samples[0].ir, [None; 4]);
        assert_eq!(samples[0].age_ms, 250);
        samples[0].age_ms = 0;
        for pointer in [None, Some([f32::NAN, 0.0]), Some([1.1, 0.0])] {
            apply_mouse_pointer(&mut samples, pointer, &sample.device);
            assert_eq!(samples[0].ir, [None; 4]);
        }
        let mut lease = Lease {
            v: 2,
            session: "a".repeat(32),
            epoch: 1,
            assignments: vec![Assigned {
                device: sample.device.clone(),
                player: 2,
                nunchuk: true,
            }],
        };
        let mut mouse = MousePointer {
            device: Some(sample.device.clone()),
            pid: 42,
            ..Default::default()
        };
        let mut snapshot = Snapshot {
            samples: vec![sample.clone()],
            mouse: Some(MousePosition {
                pid: 41,
                position: [0.5, 0.5],
            }),
            ..Default::default()
        };
        mouse.apply(&lease, &mut snapshot, 0);
        assert_eq!(
            snapshot.samples[0].ir, [None; 4],
            "old game window cannot supply pointing"
        );
        snapshot.mouse.as_mut().unwrap().pid = 42;
        mouse.apply(&lease, &mut snapshot, 0);
        assert!(snapshot.samples[0].ir[0].is_some());
        lease.epoch += 1; // Another player joining must not reset our unchanged assignment.
        mouse.apply(&lease, &mut snapshot, 0);
        assert!(mouse.device.is_some());
        mouse.apply(&lease, &mut snapshot, 250);
        assert_eq!(snapshot.samples[0].ir, [None; 4]);
        lease.assignments[0].player = 3;
        snapshot.samples[0] = sample.clone();
        mouse.apply(&lease, &mut snapshot, 0);
        assert!(mouse.device.is_none());
        assert_eq!(
            snapshot.samples[0].ir, sample.ir,
            "disabling restores physical IR"
        );
        mouse.device = Some(sample.device.clone());
        mouse.apply(&lease, &mut snapshot, 0);
        lease.session = "b".repeat(32);
        mouse.apply(&lease, &mut snapshot, 0);
        assert!(mouse.device.is_none(), "new lobby clears the old selection");
    }
    #[test]
    #[cfg(windows)]
    #[ignore = "Runs installed scanned Wii helper and pre-game host. Set MULTICONSOLE_WII_TEST_HOME; no game or remote is required"]
    fn standalone_discovery_attaches_to_lobby_without_restarting_helper() {
        use crate::{multiplayer::LobbyOptions, remote_play};
        let source = std::path::PathBuf::from(
            std::env::var_os("MULTICONSOLE_WII_TEST_HOME").expect("test home"),
        );
        let home = tempfile::tempdir().unwrap();
        // This empty home has no library, network identity, stream host or game runtime.
        assert!(!remote_play::game_only_installed(home.path()));
        let provider = Provider::discover(home.path()).unwrap();
        let pid = provider.child.id();
        let deadline = Instant::now() + Duration::from_secs(10);
        while provider.snapshot().status.is_empty() {
            assert!(Instant::now() < deadline, "helper produced no status");
            thread::sleep(Duration::from_millis(50));
        }
        assert!(
            provider.snapshot().status.contains("SYNC")
                || provider.snapshot().status.contains("connected."),
            "{}",
            provider.snapshot().status
        );
        assert!(provider.status().contains("No game or lobby"));
        let host = remote_play::Host::open_room(
            &source,
            LobbyOptions {
                wii: Some(Setup::default()),
                ..Default::default()
            },
        )
        .unwrap();
        let endpoint = Endpoint::Host(host.api.clone());
        provider.attach(endpoint.clone()).unwrap();
        assert!(
            provider.attach(endpoint).is_err(),
            "must not rebind an active session"
        );
        let deadline = Instant::now() + Duration::from_secs(10);
        while !provider.status().starts_with("Wii input connected.") {
            assert!(Instant::now() < deadline, "{}", provider.status());
            thread::sleep(Duration::from_millis(50));
        }
        assert_eq!(provider.child.id(), pid);
        assert_eq!(host.api.room(None).unwrap().phase, "waiting");
        let stopped = Instant::now();
        drop(provider);
        assert!(stopped.elapsed() < Duration::from_secs(3));
        host.stop();
        // Dropping releases the exclusive device mutex, allowing an immediate new connection.
        let again = Provider::discover(home.path()).unwrap();
        let deadline = Instant::now() + Duration::from_secs(8);
        while again.snapshot().status.is_empty() {
            assert!(Instant::now() < deadline);
            thread::sleep(Duration::from_millis(50));
        }
        assert!(
            again.snapshot().status.contains("SYNC")
                || again.snapshot().status.contains("connected.")
        );
    }
    fn baseline_room() -> serde_json::Value {
        serde_json::json!({"v":1,"session":"a".repeat(32),"revision":1,
            "phase":"waiting","mask":15,"you":"paired-guest","ticket":"b".repeat(32),
            "slots":[
                {"uuid":"@host","device":"c".repeat(16),"nunchuk":false,"ready":true},
                {"uuid":"paired-guest","device":"d".repeat(16),"nunchuk":true,"ready":true},
                {"uuid":"","device":"","nunchuk":false,"ready":false},
                {"uuid":"","device":"","nunchuk":false,"ready":false}],"clients":1})
    }
    fn baseline_lease() -> serde_json::Value {
        serde_json::json!({"v":2,"session":"a".repeat(32),"epoch":1,
            "assignments":[{"device":"d".repeat(16),"player":2,"nunchuk":true}]})
    }
    #[test]
    fn timeout_recovery_preserves_sequence_until_session_or_epoch_changes() {
        let mut sequence = InputSequence::default();
        let lease = Lease::from_response(baseline_lease()).unwrap();
        assert_eq!(sequence.next(&lease).unwrap(), 1);
        assert_eq!(sequence.next(&lease).unwrap(), 2);
        // Packet 3 may have reached the host even when its response was lost.
        let last_accepted = sequence.next(&lease).unwrap();
        drop(lease);
        // Retrying GET returns the same identity, with possibly new assignments.
        let mut refreshed = baseline_lease();
        refreshed["assignments"][0]["player"] = 3.into();
        let lease = Lease::from_response(refreshed.clone()).unwrap();
        assert_eq!(sequence.next(&lease).unwrap(), last_accepted + 1);
        assert_eq!(sequence.next(&lease).unwrap(), last_accepted + 2);
        refreshed["epoch"] = 2.into();
        assert_eq!(
            sequence
                .next(&Lease::from_response(refreshed.clone()).unwrap())
                .unwrap(),
            1
        );
        refreshed["session"] = "b".repeat(32).into();
        let lease = Lease::from_response(refreshed).unwrap();
        assert_eq!(sequence.next(&lease).unwrap(), 1);
        sequence.last = u64::MAX;
        assert!(
            sequence.next(&lease).is_err(),
            "never wrap a replay counter"
        );
    }
    #[test]
    fn baseline_and_newer_responses_keep_player_two_and_wire_requests() {
        for app in [None, Some("0.1.3"), Some("0.1.4"), Some("2.0.0")] {
            let mut lobby = baseline_room();
            let mut input = baseline_lease();
            if let Some(app) = app {
                lobby["app_version"] = app.into();
                lobby["required_features"] = serde_json::json!(["wii-lobby-v1"]);
                input["app_version"] = app.into();
                input["required_features"] = serde_json::json!(["wii-input-v2"]);
                input["assignments"][0]["display_name"] = "Player two".into();
            }
            let room = Room::from_response(lobby).unwrap();
            let lease = Lease::from_response(input).unwrap();
            assert_eq!(lease.assignments[0].player, 2);
            assert_eq!(room.slots[1].uuid, "paired-guest");
            assert_eq!(
                room.claim(1, &"d".repeat(16), true, false),
                serde_json::json!({
                "action":"claim","session":"a".repeat(32),"ticket":"b".repeat(32),
                "revision":1,"player":2,"device":"d".repeat(16),"nunchuk":true,"release":false})
            );
            assert_eq!(
                room.request("poll"),
                serde_json::json!({"action":"poll",
                "session":"a".repeat(32),"ticket":"b".repeat(32)})
            );
        }
    }
    #[test]
    fn incompatible_or_malformed_lobby_is_rejected() {
        for (key, bad) in [
            ("v", serde_json::json!(2)),
            ("mask", serde_json::json!(0)),
            ("phase", serde_json::json!("future")),
            ("ticket", serde_json::json!("")),
            ("clients", serde_json::json!(4)),
            ("session", serde_json::json!(null)),
            ("revision", serde_json::json!(0)),
            ("required_features", serde_json::json!(["future-slots"])),
        ] {
            let mut room = baseline_room();
            room[key] = bad;
            assert!(Room::from_response(room).is_err(), "{key}");
        }
        let mut room = baseline_room();
        room["slots"][2] = room["slots"][1].clone();
        assert!(Room::from_response(room).is_err());
        let mut room = baseline_room();
        room.as_object_mut().unwrap().remove("slots");
        assert!(Room::from_response(room).is_err());
    }
    #[test]
    fn controller_lease_rejects_unknown_protocol_and_conflicting_assignments() {
        for (key, bad) in [
            ("v", serde_json::json!(1)),
            ("v", serde_json::json!(3)),
            ("epoch", serde_json::json!(0)),
            ("session", serde_json::json!(null)),
            ("required_features", serde_json::json!(["future-input"])),
        ] {
            let mut lease = baseline_lease();
            lease[key] = bad;
            assert!(Lease::from_response(lease).is_err(), "{key}");
        }
        for (key, bad) in [
            ("player", serde_json::json!(0)),
            ("player", serde_json::json!(5)),
            ("device", serde_json::json!("")),
            ("device", serde_json::json!("not-a-device-id!!")),
        ] {
            let mut lease = baseline_lease();
            lease["assignments"][0][key] = bad;
            assert!(Lease::from_response(lease).is_err());
        }
        for same_player in [true, false] {
            let mut lease = baseline_lease();
            let mut second = lease["assignments"][0].clone();
            if same_player {
                second["device"] = "e".repeat(16).into();
            } else {
                second["player"] = 3.into();
            }
            lease["assignments"].as_array_mut().unwrap().push(second);
            assert!(Lease::from_response(lease).is_err());
        }
        let mut lease = baseline_lease();
        lease.as_object_mut().unwrap().remove("epoch");
        assert!(Lease::from_response(lease).is_err());
    }
    #[test]
    #[cfg(windows)]
    #[ignore = "Runs scanned host and three separately paired Moonlight clients. Set MULTICONSOLE_WII_TEST_HOME; prepare local/wii-lobby-guest-0..2"]
    fn three_authenticated_guests_join_before_game() {
        use crate::{multiplayer::LobbyOptions, remote_play};
        use std::path::PathBuf;
        let source = PathBuf::from(std::env::var_os("MULTICONSOLE_WII_TEST_HOME").unwrap());
        let options = LobbyOptions {
            players: 4,
            manual_limit: Some(4),
            wii: Some(Setup::default()),
            ..Default::default()
        };
        let host = remote_play::Host::open_room(&source, options).unwrap();
        let address = remote_play::local_address().unwrap().to_string();
        let mut guests = Vec::new();
        for i in 0..3 {
            let home = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join(format!("../../local/wii-lobby-guest-{i}"));
            let cached = Endpoint::guest(&home, &address)
                .and_then(|e| e.room(serde_json::json!({"action":"join"})).map(|r| (e, r)));
            let (endpoint, room) = if let Ok(joined) = cached {
                joined
            } else {
                let pin = remote_play::new_pin().unwrap();
                let viewer = remote_play::client(&home, &address, Some(&pin), false).unwrap();
                let until = Instant::now() + Duration::from_secs(20);
                let pairing = loop {
                    for (endpoint, room) in &mut guests {
                        let e: &Endpoint = endpoint;
                        let r: &mut Room = room;
                        *r = e.room(r.request("poll")).unwrap();
                    }
                    if let Some(p) = host.api.pairings().unwrap().into_iter().next() {
                        break p;
                    }
                    assert!(Instant::now() < until, "No pairing request");
                    thread::sleep(Duration::from_millis(100));
                };
                host.api.approve(&pairing, &pin).unwrap();
                thread::sleep(Duration::from_millis(500));
                drop(viewer);
                let endpoint = Endpoint::guest(&home, &address).unwrap();
                let room = endpoint.room(serde_json::json!({"action":"join"})).unwrap();
                (endpoint, room)
            };
            assert_eq!(room.phase, "waiting");
            assert_eq!(room.clients, i + 1);
            // Both GameStream entry points reject streaming before a game exists.
            if let Endpoint::Guest { client, address } = &endpoint {
                for path in ["launch", "resume"] {
                    assert_eq!(
                        client
                            .get(format!("https://{address}:47984/{path}"))
                            .send()
                            .unwrap()
                            .status()
                            .as_u16(),
                        409
                    );
                }
            }
            guests.push((endpoint, room));
        }
        assert!(!host.api.lobby().unwrap().capture_alive);
        let h = Endpoint::Host(host.api.clone());
        let provider = Provider::start(&source, h.clone()).unwrap();
        let until = Instant::now() + Duration::from_secs(8);
        while !provider.status().starts_with("Wii input connected.") {
            for (e, r) in &mut guests {
                *r = e.room(r.request("poll")).unwrap();
            }
            assert!(Instant::now() < until, "{}", provider.status());
            thread::sleep(Duration::from_millis(50));
        }
        drop(provider);
        for (i, (endpoint, room)) in guests.iter_mut().enumerate() {
            *room = endpoint.room(room.request("poll")).unwrap();
            let device = format!("{:064x}", i + 1);
            let sample = Sample {
                device: device.clone(),
                sequence: 1,
                age_ms: 0,
                buttons: 8,
                accel_valid: true,
                gyro_valid: true,
                accel: [0., 0., 1.],
                gyro: [0.; 3],
                ir: [None; 4],
                stick: [0.; 2],
                nunchuk_buttons: 0,
                nunchuk_connected: false,
                nunchuk_age_ms: 60000,
                nunchuk_accel_valid: false,
                nunchuk_accel: [0., 0., 1.],
            };
            let lease: Lease = serde_json::from_value(endpoint.request(None).unwrap()).unwrap();
            endpoint.request(Some(serde_json::json!({"v":2,"session":lease.session,"epoch":lease.epoch,"sequence":1u64,"samples":[sample]}))).unwrap();
            *room = endpoint
                .room(room.claim(i + 1, &device, true, false))
                .unwrap();
            let assigned: Lease = serde_json::from_value(endpoint.request(None).unwrap()).unwrap();
            assert_eq!(assigned.assignments[0].player, i as u8 + 2);
            assert_eq!(assigned.assignments[0].device, device);
        }
        let room = host.api.room(None).unwrap();
        assert_eq!(room.clients, 3);
        for slot in room.slots.iter().skip(1) {
            assert!(!slot.uuid.is_empty());
        }
        assert!(h
            .room({
                let mut r = room.request("start");
                r["revision"] = room.revision.into();
                r
            })
            .is_err());
        // Start from this real waiting room using synthetic, independently owned
        // controllers. Then bind the real game without restarting the host.
        let mut host_room = host.api.room(None).unwrap();
        host_room = h.room(host_room.claim(0, "", true, false)).unwrap();
        let fake = |i: usize, seq: u64| serde_json::json!({"device":format!("{i:064x}"),"sequence":seq,"age_ms":0u32,"buttons":8u32,"accel_valid":true,"gyro_valid":true,"accel":[0.,0.,1.],"gyro":[0.,0.,0.],"ir":[null,null,null,null],"stick":[0.,0.],"nunchuk_buttons":0u32,"nunchuk_connected":false,"nunchuk_age_ms":60000u32,"nunchuk_accel_valid":false,"nunchuk_accel":[0.,0.,1.]});
        let lease: Lease = serde_json::from_value(h.request(None).unwrap()).unwrap();
        h.request(Some(serde_json::json!({"v":2,"session":lease.session,"epoch":lease.epoch,"sequence":1u64,"samples":[fake(0,1)]}))).unwrap();
        h.room(host_room.claim(0, &format!("{:064x}", 0), true, false))
            .unwrap();
        let endpoints: Vec<_> = std::iter::once(h.clone())
            .chain(guests.iter().map(|(e, _)| e.clone()))
            .collect();
        let memberships: Vec<_> = guests.iter().map(|(_, r)| r.clone()).collect();
        struct Feed {
            stop: Arc<AtomicBool>,
            worker: Option<JoinHandle<()>>,
        }
        impl Drop for Feed {
            fn drop(&mut self) {
                self.stop.store(true, Ordering::Relaxed);
                if let Some(w) = self.worker.take() {
                    w.join().unwrap();
                }
            }
        }
        let flag = Arc::new(AtomicBool::new(false));
        let worker_flag = flag.clone();
        let feed = Feed {
            stop: flag,
            worker: Some(thread::spawn(move || {
                let mut seq = 1u64;
                let mut heartbeat = Instant::now();
                while !worker_flag.load(Ordering::Relaxed) {
                    for (i, e) in endpoints.iter().enumerate() {
                        if let Ok(value) = e.request(None) {
                            if let Ok(lease) = serde_json::from_value::<Lease>(value) {
                                let _=e.request(Some(serde_json::json!({"v":2,"session":lease.session,"epoch":lease.epoch,"sequence":seq,"samples":[fake(i,seq)]})));
                            }
                        }
                        if i > 0 && heartbeat.elapsed() > Duration::from_secs(1) {
                            let _ = e.room(memberships[i - 1].request("poll"));
                        }
                    }
                    if heartbeat.elapsed() > Duration::from_secs(1) {
                        heartbeat = Instant::now();
                    }
                    seq += 1;
                    thread::sleep(Duration::from_millis(20));
                }
            })),
        };
        let until = Instant::now() + Duration::from_secs(5);
        let ready = loop {
            let r = host.api.room(None).unwrap();
            if r.slots.iter().all(|s| s.ready) {
                break r;
            }
            assert!(Instant::now() < until);
            thread::sleep(Duration::from_millis(50));
        };
        let starting = h
            .room({
                let mut r = ready.request("start");
                r["revision"] = ready.revision.into();
                r
            })
            .unwrap();
        let settings: crate::Settings = crate::load_json(&source.join("settings.json")).unwrap();
        let library: crate::Library = crate::load_json(&source.join("library.json")).unwrap();
        let game = library
            .games
            .iter()
            .find(|g| g.title.starts_with("Wii Sports ("))
            .unwrap();
        let profile = settings
            .profiles
            .iter()
            .find(|p| p.id == game.profile_id)
            .unwrap();
        let home =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../local/wii-lobby-core-test");
        let runtime = home.join("remote-play/GameOnly");
        std::fs::create_dir_all(&runtime).unwrap();
        for name in [
            "retroarch.exe",
            "dolphin_libretro.dll",
            "liblzma-5.dll",
            "libwinpthread-1.dll",
            "libstdc++-6.dll",
            "libgcc_s_seh-1.dll",
        ] {
            std::fs::copy(
                source.join("remote-play/GameOnly").join(name),
                runtime.join(name),
            )
            .unwrap();
        }
        let options = LobbyOptions {
            players: 4,
            manual_limit: Some(4),
            wii: Some(starting.setup()),
            ..Default::default()
        };
        let mut plan = remote_play::prepare_game_for_lobby(
            &home,
            &settings,
            profile,
            game,
            Some(720),
            &options,
        )
        .unwrap();
        plan.game_input_token = Some(host.input_token.clone());
        let log = std::fs::File::create(&plan.log_path).unwrap();
        struct TestGame(Child);
        impl Drop for TestGame {
            fn drop(&mut self) {
                let _ = self.0.kill();
                let _ = self.0.wait();
            }
        }
        let mut game = TestGame(
            plan.command()
                .args(["--max-frames", "3600"])
                .stdin(Stdio::null())
                .stdout(log.try_clone().unwrap())
                .stderr(log)
                .spawn()
                .unwrap(),
        );
        let created = remote_play::game_creation_time(game.0.id()).unwrap();
        let playing=h.room(serde_json::json!({"action":"bind","pid":game.0.id().to_string(),"created":created,"revision":starting.revision})).unwrap();
        assert_eq!(playing.phase, "playing");
        assert!(host.api.lobby().unwrap().capture_alive);
        let mut viewers = Vec::new();
        for i in 0..3 {
            let guest_home = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join(format!("../../local/wii-lobby-guest-{i}"));
            viewers.push(remote_play::client(&guest_home, &address, None, false).unwrap());
            thread::sleep(Duration::from_millis(500));
        }
        let until = Instant::now() + Duration::from_secs(25);
        loop {
            let all_delivering = (0..3).all(|i| {
                let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!(
                    "../../local/wii-lobby-guest-{i}/remote-play/join.log"
                ));
                let log = std::fs::read_to_string(path).unwrap_or_default();
                log.contains("Received first video packet")
                    && log.contains("Received first audio packet")
            });
            if all_delivering {
                break;
            }
            assert!(
                Instant::now() < until,
                "Not all three viewers received video and audio; inspect guest join logs"
            );
            thread::sleep(Duration::from_millis(100));
        }
        thread::sleep(Duration::from_secs(3));
        for viewer in &mut viewers {
            assert!(
                viewer.poll().unwrap().is_none(),
                "Viewer exited unexpectedly"
            );
        }
        // Both members and paired nonmembers must be unable to cancel everyone else's game.
        for (e, _) in &guests {
            if let Endpoint::Guest { client, address } = e {
                assert_eq!(
                    client
                        .get(format!("https://{address}:47984/cancel"))
                        .send()
                        .unwrap()
                        .status()
                        .as_u16(),
                    403
                );
            }
        }
        let (leaving, membership) = guests.pop().unwrap();
        leaving.leave(&membership).unwrap();
        if let Endpoint::Guest { client, address } = &leaving {
            assert_eq!(
                client
                    .get(format!("https://{address}:47984/cancel"))
                    .send()
                    .unwrap()
                    .status()
                    .as_u16(),
                403
            );
        }
        assert!(host.api.lobby().unwrap().capture_alive);
        assert!(game.0.try_wait().unwrap().is_none());
        thread::sleep(Duration::from_secs(2));
        drop(viewers);
        for (e, r) in &guests {
            assert_eq!(e.room(r.request("poll")).unwrap().phase, "playing");
            assert!(!serde_json::from_value::<Lease>(e.request(None).unwrap())
                .unwrap()
                .assignments
                .is_empty());
        }
        let until = Instant::now() + Duration::from_secs(90);
        loop {
            if let Some(status) = game.0.try_wait().unwrap() {
                assert!(status.success());
                break;
            }
            assert!(Instant::now() < until);
            thread::sleep(Duration::from_millis(100));
        }
        drop(feed);
        for (endpoint, room) in guests {
            endpoint.leave(&room).unwrap();
        }
        assert_eq!(host.api.room(None).unwrap().clients, 0);
        host.stop();
        println!("PASS: three real paired TLS clients claim P2/P3/P4 before game; capture blocked while waiting; one-time bind to Wii Sports; three concurrent viewers receiving video/audio; closing viewers preserves controls; 3600 frames and clean leave. Local synthetic controllers, not physical/two-PC validation.");
    }
    #[test]
    fn mixed_local_remote_masks_preserve_four_distinct_slots() {
        let setup = Setup {
            local: [true, true, false, false],
            nunchuk: [false, true, false, true],
        };
        assert_eq!(setup.local_mask(4), 3);
        assert_eq!(setup.nunchuk_mask(4), 10);
        assert_eq!(Setup::mask(3), 7);
        assert!(setup.validate(3).is_ok());
        assert!(setup.validate(2).is_err());
    }
    #[test]
    fn malformed_motion_cannot_cross_the_network() {
        let mut s = Sample {
            device: "0123456789abcdef".into(),
            sequence: 1,
            age_ms: 0,
            buttons: 8,
            accel_valid: true,
            gyro_valid: true,
            accel: [0., 0., 1.],
            gyro: [0.; 3],
            ir: [Some([0.1, 0.9]), None, None, None],
            stick: [0.; 2],
            nunchuk_buttons: 0,
            nunchuk_connected: true,
            nunchuk_age_ms: 0,
            nunchuk_accel_valid: true,
            nunchuk_accel: [0.0, 0.0, 1.0],
        };
        assert!(s.validate().is_ok());
        s.gyro[0] = f32::NAN;
        assert!(s.validate().is_err());
        s.gyro[0] = 41.;
        assert!(s.validate().is_err());
        s.gyro[0] = 0.;
        s.ir[1] = Some([-0.1, 0.5]);
        assert!(s.validate().is_err());
    }

    #[test]
    #[cfg(windows)]
    #[ignore = "Runs scanned installed Wii Sports, streaming host and active helper. Set MULTICONSOLE_WII_TEST_HOME"]
    fn active_helper_reaches_authenticated_host_and_stops() {
        use crate::{load_json, multiplayer::LobbyOptions, remote_play, Library, Settings};
        use std::{fs, path::PathBuf};
        struct TestGame(Child);
        impl Drop for TestGame {
            fn drop(&mut self) {
                let _ = self.0.kill();
                let _ = self.0.wait();
            }
        }
        let source = PathBuf::from(std::env::var_os("MULTICONSOLE_WII_TEST_HOME").unwrap());
        let settings: Settings = load_json(&source.join("settings.json")).unwrap();
        let library: Library = load_json(&source.join("library.json")).unwrap();
        let game = library
            .games
            .iter()
            .find(|g| g.title.starts_with("Wii Sports ("))
            .unwrap();
        let profile = settings
            .profiles
            .iter()
            .find(|p| p.id == game.profile_id)
            .unwrap();
        let home =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../local/wii-online-provider-test");
        let runtime = home.join("remote-play/GameOnly");
        fs::create_dir_all(&runtime).unwrap();
        for name in [
            "retroarch.exe",
            "dolphin_libretro.dll",
            "liblzma-5.dll",
            "libwinpthread-1.dll",
            "libstdc++-6.dll",
            "libgcc_s_seh-1.dll",
        ] {
            fs::copy(
                source.join("remote-play/GameOnly").join(name),
                runtime.join(name),
            )
            .unwrap();
        }
        let options = LobbyOptions {
            players: 4,
            manual_limit: Some(4),
            wii: Some(Setup {
                local: [true, true, false, false],
                nunchuk: [false; 4],
            }),
            ..Default::default()
        };
        let plan = remote_play::prepare_game_for_lobby(
            &home,
            &settings,
            profile,
            game,
            Some(720),
            &options,
        )
        .unwrap();
        let log = fs::File::create(&plan.log_path).unwrap();
        let mut game = TestGame(
            plan.command()
                .args(["--max-frames", "1200"])
                .stdin(Stdio::null())
                .stdout(log.try_clone().unwrap())
                .stderr(log)
                .spawn()
                .unwrap(),
        );
        let created = remote_play::game_creation_time(game.0.id()).unwrap();
        let host = remote_play::Host::start(
            &source,
            game.0.id(),
            created,
            plan.game_input_token.unwrap(),
            options,
        )
        .unwrap();
        let provider = Provider::start(&source, Endpoint::Host(host.api.clone())).unwrap();
        let deadline = Instant::now() + Duration::from_secs(8);
        loop {
            if provider.status().starts_with("Wii input connected.")
                && provider.snapshot().status.starts_with("Press red SYNC")
            {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "{} / {}",
                provider.status(),
                provider.snapshot().status
            );
            thread::sleep(Duration::from_millis(50));
        }
        thread::sleep(Duration::from_secs(1));
        assert!(provider.status().starts_with("Wii input connected."));
        let stopped = Instant::now();
        drop(provider);
        assert!(stopped.elapsed() < Duration::from_secs(3));
        host.stop();
        let deadline = Instant::now() + Duration::from_secs(40);
        loop {
            if let Some(status) = game.0.try_wait().unwrap() {
                assert!(status.success());
                break;
            }
            assert!(Instant::now() < deadline);
            thread::sleep(Duration::from_millis(100));
        }
        println!("PASS active helper JSON → Rust provider → authenticated host endpoint, normal helper/host cleanup and clean Wii Sports exit");
    }
}
