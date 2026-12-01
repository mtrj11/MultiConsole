//! A separate, read-only SDL process keeps device driver failures out of the UI.
use serde::{Deserialize, Serialize};
use std::{
    io::{BufRead, BufReader, Read},
    process::{Child, Command, Stdio},
    sync::mpsc,
    time::{Duration, Instant},
};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Pad {
    pub index: u8,
    pub instance: u32,
    pub name: String,
    pub guid: String,
    pub mapped: bool,
    /// Binding numbers used by frontend_core::control_profiles, excluding zero.
    pub active: Vec<u8>,
    pub neutral: bool,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Snapshot {
    pub pads: Vec<Pad>,
    pub error: Option<String>,
}

#[derive(Default)]
pub struct Monitor {
    child: Option<Child>,
    receiver: Option<mpsc::Receiver<(Snapshot, Instant)>>,
    snapshot: Snapshot,
    updated: Option<Instant>,
    started: Option<Instant>,
}
impl Drop for Monitor {
    fn drop(&mut self) {
        self.stop();
    }
}
impl Monitor {
    pub fn start(&mut self) -> Result<(), String> {
        if self.child.is_some() {
            return Ok(());
        }
        let mut command = Command::new(std::env::current_exe().map_err(|e| e.to_string())?);
        command
            .arg("--gamepad-input-monitor")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x08000000);
        }
        let mut child = command
            .spawn()
            .map_err(|e| format!("Cannot start controller test: {e}"))?;
        let Some(stdout) = child.stdout.take() else {
            let _ = child.kill();
            let _ = child.wait();
            return Err("Controller test has no output pipe.".into());
        };
        let (sender, receiver) = mpsc::sync_channel(1);
        std::thread::spawn(move || {
            let mut reader = BufReader::new(stdout);
            loop {
                let mut line = String::new();
                let Ok(size) = reader.by_ref().take(65537).read_line(&mut line) else {
                    break;
                };
                if size == 0 || size > 65536 || !line.ends_with('\n') {
                    break;
                }
                let Ok(snapshot) = serde_json::from_str::<Snapshot>(&line) else {
                    break;
                };
                if matches!(
                    sender.try_send((snapshot, Instant::now())),
                    Err(mpsc::TrySendError::Disconnected(_))
                ) {
                    break;
                }
            }
        });
        self.child = Some(child);
        self.receiver = Some(receiver);
        self.updated = None;
        self.started = Some(Instant::now());
        self.snapshot = Snapshot::default();
        Ok(())
    }
    pub fn stop(&mut self) {
        self.receiver = None;
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        self.updated = None;
        self.started = None;
    }
    pub fn poll(&mut self) -> Option<&Snapshot> {
        if let Some(receiver) = &self.receiver {
            while let Ok((snapshot, time)) = receiver.try_recv() {
                self.snapshot = snapshot;
                self.updated = Some(time);
            }
        }
        let ended = self
            .child
            .as_mut()
            .and_then(|c| c.try_wait().ok())
            .flatten();
        if ended.is_some() {
            self.child = None;
            self.receiver = None;
            self.snapshot.pads.clear();
            self.snapshot.error.get_or_insert_with(|| "Controller detection stopped. Retry to reconnect; your saved mappings are unchanged.".into());
        }
        if self
            .started
            .is_some_and(|t| t.elapsed() > Duration::from_secs(3))
            && self
                .updated
                .is_none_or(|t| t.elapsed() > Duration::from_secs(2))
        {
            self.snapshot.pads.clear();
            self.snapshot.error.get_or_insert_with(|| {
                "Controller detection is not responding. Retry to refresh connected devices.".into()
            });
        }
        if self.snapshot.error.is_some() {
            return Some(&self.snapshot);
        }
        self.updated
            .filter(|t| t.elapsed() < Duration::from_secs(2))
            .map(|_| &self.snapshot)
    }
}

/// Each binding needs a fresh, stable neutral period. Device replacement resets
/// the gate even when SDL reuses the same controller ordinal.
#[derive(Default)]
pub struct Capture {
    instance: Option<u32>,
    neutral_since: Option<Duration>,
    armed: bool,
}
impl Capture {
    pub fn is_armed(&self) -> bool {
        self.armed
    }
    pub fn reset(&mut self) {
        *self = Self::default();
    }
    pub fn feed(&mut self, pad: Option<&Pad>, now: Duration) -> Option<u8> {
        let Some(pad) = pad.filter(|p| p.mapped) else {
            self.reset();
            return None;
        };
        if self.instance != Some(pad.instance) {
            self.reset();
            self.instance = Some(pad.instance);
        }
        if pad.neutral {
            let since = *self.neutral_since.get_or_insert(now);
            if now.saturating_sub(since) >= Duration::from_millis(180) {
                self.armed = true;
            }
        } else if self.armed && pad.active.len() == 1 {
            let binding = pad.active[0];
            self.reset();
            return Some(binding);
        } else if !self.armed {
            self.neutral_since = None;
        }
        None
    }
}

#[cfg(windows)]
pub fn run() -> Result<(), String> {
    use sdl2::controller::{Axis, Button};
    use std::io::Write;
    sdl2::hint::set("SDL_JOYSTICK_ALLOW_BACKGROUND_EVENTS", "1");
    let sdl = sdl2::init()?;
    // Windows RawInput and controller hotplug arrive as window messages. SDL's
    // event pump only dispatches those messages with its video subsystem alive.
    // No visible window is needed; keep this guard for the helper's lifetime.
    let _video = sdl.video()?;
    let js = sdl.joystick()?;
    let controllers = sdl.game_controller()?;
    let mut events = sdl.event_pump()?;
    let mut opened: Vec<(u32, sdl2::controller::GameController)> = Vec::new();
    let buttons = [
        Button::A,
        Button::B,
        Button::X,
        Button::Y,
        Button::Back,
        Button::Start,
        Button::DPadUp,
        Button::DPadDown,
        Button::DPadLeft,
        Button::DPadRight,
        Button::LeftShoulder,
        Button::RightShoulder,
        Button::LeftStick,
        Button::RightStick,
        Button::Guide,
    ];
    let axes = [
        Axis::LeftX,
        Axis::LeftY,
        Axis::RightX,
        Axis::RightY,
        Axis::TriggerLeft,
        Axis::TriggerRight,
    ];
    loop {
        for _ in events.poll_iter() {}
        opened.retain(|(_, c)| c.attached());
        let mut snapshot = Snapshot::default();
        for index in 0..js.num_joysticks()?.min(16) {
            // Devices can disappear between enumeration and open during hotplug.
            let Ok(joystick) = js.open(index) else {
                continue;
            };
            let instance = joystick.instance_id();
            if controllers.is_game_controller(index)
                && !opened.iter().any(|(id, _)| *id == instance)
            {
                if let Ok(c) = controllers.open(index) {
                    opened.push((instance, c));
                }
            }
            let mut pad = Pad {
                index: index as u8,
                instance,
                name: joystick.name().chars().take(128).collect(),
                guid: joystick.guid().to_string(),
                ..Default::default()
            };
            if let Some((_, c)) = opened.iter().find(|(id, _)| *id == instance) {
                pad.mapped = true;
                for (i, b) in buttons.iter().enumerate() {
                    if c.button(*b) {
                        pad.active.push(i as u8 + 1);
                    }
                }
                pad.neutral = pad.active.is_empty();
                for (i, axis) in axes.iter().enumerate() {
                    let value = i32::from(c.axis(*axis));
                    if i < 4 {
                        pad.neutral &= value.abs() < 6500;
                        if value < -19000 {
                            pad.active.push(16 + i as u8 * 2);
                        }
                        if value > 19000 {
                            pad.active.push(17 + i as u8 * 2);
                        }
                    } else {
                        pad.neutral &= value < 6500;
                        if value > 19000 {
                            pad.active.push(24 + (i - 4) as u8);
                        }
                    }
                }
            }
            snapshot.pads.push(pad);
        }
        println!(
            "{}",
            serde_json::to_string(&snapshot).map_err(|e| e.to_string())?
        );
        std::io::stdout().flush().map_err(|e| e.to_string())?;
        std::thread::sleep(Duration::from_millis(25));
    }
}
#[cfg(not(windows))]
pub fn run() -> Result<(), String> {
    Err("Controller testing currently requires Windows.".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stalled_monitor_reports_retry_and_discards_stale_inputs() {
        let mut monitor = Monitor {
            child: None,
            receiver: None,
            started: Some(Instant::now() - Duration::from_secs(4)),
            updated: Some(Instant::now() - Duration::from_secs(3)),
            snapshot: Snapshot {
                pads: vec![Pad {
                    active: vec![1],
                    ..Default::default()
                }],
                error: None,
            },
        };
        let state = monitor.poll().unwrap();
        assert!(state.pads.is_empty());
        assert!(state.error.is_some());
        monitor.stop();
        assert!(monitor.started.is_none());
    }
    #[test]
    fn held_input_cannot_fill_the_next_binding_and_disconnect_disarms() {
        let mut gate = Capture::default();
        let mut pad = Pad {
            instance: 1,
            mapped: true,
            active: vec![1],
            ..Default::default()
        };
        let t = Duration::from_millis;
        assert_eq!(gate.feed(Some(&pad), t(0)), None);
        pad.active.clear();
        pad.neutral = true;
        assert_eq!(gate.feed(Some(&pad), t(100)), None);
        assert_eq!(gate.feed(Some(&pad), t(300)), None);
        pad.active.push(1);
        pad.neutral = false;
        assert_eq!(gate.feed(Some(&pad), t(350)), Some(1));
        assert_eq!(gate.feed(Some(&pad), t(400)), None);
        pad.active.clear();
        pad.neutral = true;
        gate.feed(Some(&pad), t(500));
        gate.feed(Some(&pad), t(700));
        gate.feed(None, t(710));
        pad.instance = 2;
        pad.active.push(1);
        pad.neutral = false;
        assert_eq!(gate.feed(Some(&pad), t(750)), None);
    }
}
