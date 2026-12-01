//! Passive Wii Remote diagnostics. Dolphin owns pairing and output reports.
//! No device writes, feature reports, LED changes or Bluetooth service changes.
use serde::{Deserialize, Serialize};
#[cfg(any(windows, test))]
use std::time::Duration;
use std::time::Instant;

pub const BUTTONS: [(&str, u16); 11] = [
    ("A", 0x0800),
    ("B", 0x0400),
    ("1", 0x0200),
    ("2", 0x0100),
    ("+", 0x0010),
    ("−", 0x1000),
    ("Home", 0x8000),
    ("↑", 0x0008),
    ("↓", 0x0004),
    ("←", 0x0001),
    ("→", 0x0002),
];
pub const FRESH_MS: u64 = 2_000;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct IrPoint {
    pub x: u16,
    pub y: u16,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RemoteStatus {
    pub leds: u8,
    pub battery_low: bool,
    pub extension: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report {
    pub id: u8,
    pub buttons: Option<u16>,
    pub acceleration: Option<[u16; 3]>,
    pub ir: Option<Vec<IrPoint>>,
    pub status: Option<RemoteStatus>,
}

/// Windows HID input begins with report ID (no Bluetooth 0xa1 prefix).
/// Layouts match Dolphin e0f0bfec50 WiimoteCommon reports. Acceleration is raw,
/// uncalibrated 10-bit data; extension/gyro and interleaved motion aren't decoded.
pub fn decode(bytes: &[u8]) -> Option<Report> {
    let id = *bytes.first()?;
    let minimum = match id {
        0x20 => 7,
        0x21 => 22,
        0x22 => 5,
        0x30 => 3,
        0x31 => 6,
        0x32 => 11,
        0x33 => 18,
        0x34..=0x37 | 0x3d..=0x3f => 22,
        _ => return None,
    };
    if bytes.len() < minimum {
        return None;
    }
    let mut report = Report {
        id,
        ..Default::default()
    };
    if id != 0x3d {
        report.buttons = Some(u16::from_le_bytes([bytes[1], bytes[2]]) & 0x9f1f);
    }
    if matches!(id, 0x31 | 0x33 | 0x35 | 0x37) {
        let expand9 = |v: u16| (v << 1) | (v >> 8);
        report.acceleration = Some([
            (u16::from(bytes[3]) << 2) | u16::from((bytes[1] >> 5) & 3),
            expand9((u16::from(bytes[4]) << 1) | u16::from((bytes[2] >> 5) & 1)),
            expand9((u16::from(bytes[5]) << 1) | u16::from((bytes[2] >> 6) & 1)),
        ]);
    }
    if id == 0x20 {
        report.status = Some(RemoteStatus {
            leds: bytes[3] >> 4,
            battery_low: bytes[3] & 1 != 0,
            extension: bytes[3] & 2 != 0,
        });
    }
    let point = |x: u16, y: u16| (y < 768).then_some(IrPoint { x, y });
    if id == 0x33 {
        report.ir = Some(
            bytes[6..18]
                .as_chunks::<3>()
                .0
                .iter()
                .filter_map(|p| {
                    point(
                        u16::from(p[0]) | (u16::from(p[2] & 0x30) << 4),
                        u16::from(p[1]) | (u16::from(p[2] & 0xc0) << 2),
                    )
                })
                .collect(),
        );
    } else if matches!(id, 0x36 | 0x37) {
        let offset = if id == 0x36 { 3 } else { 6 };
        let mut points = Vec::new();
        for p in bytes[offset..offset + 10].as_chunks::<5>().0 {
            points.extend(point(
                u16::from(p[0]) | (u16::from(p[2] & 0x30) << 4),
                u16::from(p[1]) | (u16::from(p[2] & 0xc0) << 2),
            ));
            points.extend(point(
                u16::from(p[3]) | (u16::from(p[2] & 3) << 8),
                u16::from(p[4]) | (u16::from(p[2] & 0x0c) << 6),
            ));
        }
        report.ir = Some(points);
    }
    Some(report)
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct RemoteView {
    /// Stable within one monitoring run, not a Dolphin player assignment.
    pub number: usize,
    /// Hashed HID interface identity; never a Dolphin player assignment.
    #[serde(default)]
    pub device_id: String,
    /// Increments when this monitor reopens the HID handle. Helps detect a
    /// reconnect even if the parent did not receive its disconnect snapshot.
    #[serde(default)]
    pub connection_generation: u64,
    pub name: String,
    pub present: bool,
    pub error: Option<String>,
    pub report_age_ms: Option<u64>,
    pub button_age_ms: Option<u64>,
    pub motion_age_ms: Option<u64>,
    pub ir_age_ms: Option<u64>,
    #[serde(default)]
    pub status_age_ms: Option<u64>,
    pub report_id: Option<u8>,
    pub report_count: u64,
    pub buttons: u16,
    pub seen_buttons: u16,
    pub acceleration: Option<[u16; 3]>,
    pub motion_min: Option<[u16; 3]>,
    pub motion_max: Option<[u16; 3]>,
    pub ir: Option<Vec<IrPoint>>,
    /// Last observed status; may not arrive again after the observer attaches.
    pub status: Option<RemoteStatus>,
}

impl RemoteView {
    pub fn age_by(&self, elapsed_ms: u64) -> Self {
        let mut view = self.clone();
        for age in [
            &mut view.report_age_ms,
            &mut view.button_age_ms,
            &mut view.motion_age_ms,
            &mut view.ir_age_ms,
            &mut view.status_age_ms,
        ] {
            *age = age.map(|ms| ms.saturating_add(elapsed_ms));
        }
        view
    }
}

pub fn fresh(age: Option<u64>) -> bool {
    age.is_some_and(|ms| ms <= FRESH_MS)
}

#[derive(Default)]
pub struct RemoteTracker {
    pub view: RemoteView,
    report_at: Option<Instant>,
    buttons_at: Option<Instant>,
    motion_at: Option<Instant>,
    ir_at: Option<Instant>,
    status_at: Option<Instant>,
}
impl RemoteTracker {
    #[cfg(any(windows, test))]
    fn clear_live(&mut self) {
        self.report_at = None;
        self.buttons_at = None;
        self.motion_at = None;
        self.ir_at = None;
        self.status_at = None;
        self.view.status = None;
        self.view.buttons = 0;
    }
    pub fn receive(&mut self, bytes: &[u8], now: Instant) -> bool {
        let Some(report) = decode(bytes) else {
            return false;
        };
        self.report_at = Some(now);
        self.view.report_count = self.view.report_count.saturating_add(1);
        self.view.report_id = Some(report.id);
        self.view.error = None;
        if let Some(buttons) = report.buttons {
            self.buttons_at = Some(now);
            self.view.buttons = buttons;
            self.view.seen_buttons |= buttons;
        }
        if let Some(accel) = report.acceleration {
            self.motion_at = Some(now);
            self.view.acceleration = Some(accel);
            let min = self.view.motion_min.get_or_insert(accel);
            let max = self.view.motion_max.get_or_insert(accel);
            for axis in 0..3 {
                min[axis] = min[axis].min(accel[axis]);
                max[axis] = max[axis].max(accel[axis]);
            }
        }
        if let Some(ir) = report.ir {
            self.ir_at = Some(now);
            self.view.ir = Some(ir);
        }
        if let Some(status) = report.status {
            self.status_at = Some(now);
            self.view.status = Some(status);
        }
        true
    }
    pub fn snapshot(&self, now: Instant) -> RemoteView {
        let age = |at: Option<Instant>| {
            at.map(|at| {
                now.saturating_duration_since(at)
                    .as_millis()
                    .min(u128::from(u64::MAX)) as u64
            })
        };
        let mut view = self.view.clone();
        view.report_age_ms = age(self.report_at);
        view.button_age_ms = age(self.buttons_at);
        view.motion_age_ms = age(self.motion_at);
        view.ir_age_ms = age(self.ir_at);
        view.status_age_ms = age(self.status_at);
        view
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Snapshot {
    pub remotes: Vec<RemoteView>,
    pub adapter_status: String,
    pub error: Option<String>,
    pub candidate_count: usize,
    pub unmonitored_count: usize,
    pub scan_complete: bool,
}

/// Ghost HID interfaces must not crowd actual input out of the four test cards.
pub fn visible_remotes(mut remotes: Vec<RemoteView>) -> Vec<RemoteView> {
    remotes.sort_by_key(|r| {
        (
            !(r.present && r.error.is_none() && fresh(r.report_age_ms)),
            r.report_count == 0,
            !r.present,
            r.number,
        )
    });
    remotes.truncate(4);
    remotes
}

/// Child process entry point. Parent owns its lifetime and stdout pipe. HID calls
/// never execute on the GUI thread; stopping this process closes only its handles.
pub fn run_monitor() -> crate::Result<()> {
    #[cfg(windows)]
    {
        windows_monitor::run()
    }
    #[cfg(not(windows))]
    {
        Err("Live Wii Remote observation currently supports Windows only.".into())
    }
}

#[cfg(windows)]
mod windows_monitor {
    use super::*;
    use hidapi::{HidApi, HidDevice};
    use std::{
        ffi::CString,
        io::Write,
        os::windows::process::CommandExt,
        process::{Command, Stdio},
    };

    struct Device {
        path: CString,
        handle: Option<HidDevice>,
        tracker: RemoteTracker,
        retry_at: Instant,
    }

    fn adapter_status() -> String {
        // Fixed read-only inventory. No pairing, drivers, or device settings change.
        let script = "$ErrorActionPreference='Stop'; try { $r=@(Get-CimInstance Win32_PnPEntity -Filter \"PNPClass='Bluetooth'\" | Where-Object { $_.Service -eq 'BTHUSB' -or $_.Service -eq 'BthMini' }); if($r.Count -eq 0){'No Bluetooth radio reported; check Bluetooth settings or adapter connection.'}else{$r | ForEach-Object { $_.Name + ' (status: ' + $_.Status + ')' }} } catch { 'Bluetooth inventory unavailable: ' + $_.Exception.Message; exit 1 }";
        let shell = std::env::var_os("SystemRoot")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| "C:\\Windows".into())
            .join("System32/WindowsPowerShell/v1.0/powershell.exe");
        let child = Command::new(shell)
            .args(["-NoProfile", "-NonInteractive", "-Command", script])
            .creation_flags(0x08000000)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn();
        let Ok(mut child) = child else {
            return "Bluetooth inventory unavailable.".into();
        };
        let start = Instant::now();
        loop {
            match child.try_wait() {
                Ok(Some(_)) => {
                    return child
                        .wait_with_output()
                        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
                        .unwrap_or_else(|e| format!("Bluetooth inventory: {e}"))
                }
                Ok(None) if start.elapsed() < Duration::from_secs(8) => {
                    std::thread::sleep(Duration::from_millis(50))
                }
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return "Bluetooth inventory timed out; check Windows Bluetooth settings."
                        .into();
                }
            }
        }
    }

    fn emit(out: &mut impl Write, snapshot: &Snapshot) -> crate::Result<()> {
        serde_json::to_writer(&mut *out, snapshot).map_err(|e| e.to_string())?;
        out.write_all(b"\n")
            .and_then(|()| out.flush())
            .map_err(|e| e.to_string())
    }

    pub fn run() -> crate::Result<()> {
        let mut out = std::io::stdout().lock();
        let mut snapshot = Snapshot {
            adapter_status: "Checking Bluetooth adapter…".into(),
            ..Default::default()
        };
        emit(&mut out, &snapshot)?;
        // Inventory is bounded and happens before HID observation. The app shows
        // 'checking' rather than interpreting an incomplete inventory as no radio.
        snapshot.adapter_status = adapter_status();
        let mut api = HidApi::new().map_err(|e| e.to_string())?;
        let mut devices: Vec<Device> = Vec::new();
        let mut scan_at = Instant::now();
        loop {
            let now = Instant::now();
            if now >= scan_at {
                snapshot.error = api
                    .refresh_devices()
                    .err()
                    .map(|e| format!("HID scan failed: {e}"));
                if snapshot.error.is_none() {
                    snapshot.scan_complete = true;
                    let candidates: Vec<_> = api
                        .device_list()
                        .filter(|info| {
                            let name = info.product_string().unwrap_or("");
                            !name.contains("RVL-WBC")
                                && ((info.vendor_id() == 0x057e
                                    && matches!(info.product_id(), 0x0306 | 0x0330))
                                    || name.starts_with("Nintendo RVL-CNT"))
                        })
                        .collect();
                    snapshot.candidate_count = candidates.len();
                    snapshot.unmonitored_count = candidates.len().saturating_sub(16);
                    for device in &mut devices {
                        device.tracker.view.present = candidates
                            .iter()
                            .any(|c| c.path() == device.path.as_c_str());
                        if !device.tracker.view.present {
                            device.handle = None;
                            device.tracker.clear_live();
                        }
                    }
                    for info in candidates {
                        if devices.iter().any(|d| d.path.as_c_str() == info.path()) {
                            continue;
                        }
                        // Reuse a disappeared slot so reconnects can't exhaust the
                        // bounded candidate pool during a long setup session.
                        let index = devices
                            .iter()
                            .position(|d| !d.tracker.view.present)
                            .unwrap_or(devices.len());
                        if index >= 16 {
                            continue;
                        }
                        let mut tracker = RemoteTracker::default();
                        tracker.view.number = index + 1;
                        {
                            use sha2::{Digest, Sha256};
                            tracker.view.device_id = format!(
                                "{:x}",
                                Sha256::digest(info.path().to_bytes().to_ascii_lowercase())
                            );
                        }
                        tracker.view.name = info
                            .product_string()
                            .unwrap_or("Nintendo controller")
                            .to_owned();
                        tracker.view.present = true;
                        let device = Device {
                            path: info.path().to_owned(),
                            handle: None,
                            tracker,
                            retry_at: now,
                        };
                        if index == devices.len() {
                            devices.push(device);
                        } else {
                            devices[index] = device;
                        }
                    }
                }
                scan_at = now + Duration::from_secs(2);
            }
            for device in &mut devices {
                if !device.tracker.view.present {
                    continue;
                }
                if device.handle.is_none() && now >= device.retry_at {
                    match api.open_path(&device.path) {
                        Ok(handle) => {
                            device.handle = Some(handle);
                            device.tracker.view.connection_generation =
                                device.tracker.view.connection_generation.saturating_add(1);
                            device.tracker.view.error = None;
                            device.tracker.clear_live();
                        }
                        Err(error) => {
                            device.tracker.view.error =
                                Some(format!("Cannot observe input: {error}"))
                        }
                    }
                    device.retry_at = now + Duration::from_secs(3);
                }
                if let Some(handle) = &device.handle {
                    let mut buffer = [0u8; 64];
                    // Bound work even if a device produces reports continuously.
                    for _ in 0..64 {
                        match handle.read_timeout(&mut buffer, 0) {
                            Ok(0) => break,
                            Ok(n) => {
                                device.tracker.receive(&buffer[..n], Instant::now());
                            }
                            Err(error) => {
                                device.tracker.view.error =
                                    Some(format!("Input read failed: {error}"));
                                device.tracker.clear_live();
                                device.handle = None;
                                device.retry_at = Instant::now() + Duration::from_secs(3);
                                break;
                            }
                        }
                    }
                }
            }
            snapshot.remotes = visible_remotes(
                devices
                    .iter()
                    .map(|d| d.tracker.snapshot(Instant::now()))
                    .collect(),
            );
            emit(&mut out, &snapshot)?;
            std::thread::sleep(Duration::from_millis(40));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ghost_interfaces_do_not_hide_a_reporting_remote() {
        let mut devices: Vec<_> = (1..=5)
            .map(|number| RemoteView {
                number,
                present: true,
                ..Default::default()
            })
            .collect();
        devices[4].report_age_ms = Some(10);
        devices[4].report_count = 1;
        let visible = visible_remotes(devices.clone());
        assert_eq!(visible.len(), 4);
        assert_eq!(visible[0].number, 5);
        devices[4].report_age_ms = Some(3000);
        assert_eq!(visible_remotes(devices)[0].number, 5);
    }
    #[test]
    fn delayed_snapshot_cannot_make_old_input_live_again() {
        let view = RemoteView {
            report_age_ms: Some(0),
            button_age_ms: Some(5),
            motion_age_ms: Some(u64::MAX),
            status_age_ms: Some(10),
            ..Default::default()
        };
        let aged = view.age_by(2500);
        assert!(!fresh(aged.report_age_ms));
        assert!(!fresh(aged.button_age_ms));
        assert_eq!(aged.motion_age_ms, Some(u64::MAX));
        assert_eq!(aged.ir_age_ms, None);
        assert_eq!(aged.status_age_ms, Some(2510));
    }
    #[test]
    fn reconnect_does_not_inherit_previous_player_lights_or_status() {
        let now = Instant::now();
        let mut tracker = RemoteTracker::default();
        tracker.receive(&[0x20, 0, 8, 0x42, 0, 0, 100], now);
        let before = tracker.snapshot(now + Duration::from_secs(5));
        assert_eq!(before.status.as_ref().unwrap().leds, 4);
        assert_eq!(before.status_age_ms, Some(5000));
        tracker.clear_live();
        tracker.receive(&[0x30, 0, 8], now + Duration::from_secs(6));
        let reconnected = tracker.snapshot(now + Duration::from_secs(6));
        assert!(reconnected.status.is_none());
        assert_eq!(reconnected.status_age_ms, None);
        assert!(fresh(reconnected.button_age_ms));
        tracker.receive(&[0x20, 0, 8, 0x20, 0, 0, 100], now + Duration::from_secs(7));
        assert_eq!(
            tracker
                .snapshot(now + Duration::from_secs(7))
                .status
                .unwrap()
                .leds,
            2
        );
    }
    #[test]
    fn buttons_ignore_accelerometer_bits() {
        let report = decode(&[0x31, 0x69, 0xec, 0x80, 0x40, 0xff]).unwrap();
        assert_eq!(report.buttons, Some(0x8c09));
        assert_eq!(report.acceleration, Some([515, 258, 1023]));
    }
    #[test]
    fn truncated_and_unrecognized_reports_are_rejected() {
        for id in 0..=255 {
            for size in 0..23 {
                let mut bytes = vec![0; size];
                if size > 0 {
                    bytes[0] = id;
                }
                let _ = decode(&bytes); // All inputs are bounded and panic-free.
            }
        }
        assert!(decode(&[0x33; 17]).is_none());
        assert!(decode(&[0xa1; 22]).is_none());
        assert!(decode(&[0x11; 22]).is_none());
    }
    #[test]
    fn status_and_ir_are_separate_from_motion() {
        let report = decode(&[0x20, 0, 8, 0x43, 0, 0, 100]).unwrap();
        assert_eq!(
            report.status,
            Some(RemoteStatus {
                leds: 4,
                battery_low: true,
                extension: true
            })
        );
        assert!(report.acceleration.is_none());
        let mut bytes = [0xff; 18];
        bytes[0] = 0x33;
        bytes[6..9].copy_from_slice(&[10, 20, 0]);
        assert_eq!(
            decode(&bytes).unwrap().ir,
            Some(vec![IrPoint { x: 10, y: 20 }])
        );
    }
    #[test]
    fn idle_reports_do_not_refresh_old_motion_or_buttons() {
        let now = Instant::now();
        let mut tracker = RemoteTracker::default();
        tracker.receive(&[0x31, 0, 8, 128, 128, 128], now);
        let mut extension = [0; 22];
        extension[0] = 0x3d;
        tracker.receive(&extension, now + Duration::from_secs(3));
        let view = tracker.snapshot(now + Duration::from_secs(3));
        assert!(fresh(view.report_age_ms));
        assert!(!fresh(view.button_age_ms));
        assert!(!fresh(view.motion_age_ms));
        assert_eq!(view.seen_buttons, 0x0800);
        assert!(!tracker.receive(&[0xff], now));
        assert_eq!(tracker.view.report_count, 2);
        tracker.clear_live();
        assert!(!fresh(tracker.snapshot(now).report_age_ms));
        assert_eq!(tracker.view.seen_buttons, 0x0800);
    }
    #[test]
    fn basic_ir_decodes_both_packed_points_and_screen_edge() {
        let mut bytes = [0xff; 22];
        bytes[0] = 0x36;
        bytes[3..8].copy_from_slice(&[255, 255, 0xb8, 17, 33]);
        assert_eq!(
            decode(&bytes).unwrap().ir,
            Some(vec![IrPoint { x: 1023, y: 767 }, IrPoint { x: 17, y: 545 }])
        );
        bytes[0] = 0x3e;
        let report = decode(&bytes).unwrap();
        assert!(report.acceleration.is_none());
        assert!(report.ir.is_none());
    }
    #[test]
    fn four_trackers_keep_inputs_and_motion_history_independent() {
        let mut remotes: [RemoteTracker; 4] = std::array::from_fn(|_| RemoteTracker::default());
        let now = Instant::now();
        for (i, remote) in remotes.iter_mut().enumerate() {
            remote.receive(&[0x31, 1 << i, 0, 100 + i as u8, 128, 128], now);
        }
        for (i, remote) in remotes.iter().enumerate() {
            assert_eq!(remote.view.seen_buttons, 1 << i);
            assert_eq!(remote.view.acceleration.unwrap()[0], 400 + i as u16 * 4);
        }
    }
}
