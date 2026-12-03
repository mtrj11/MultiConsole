use eframe::egui::{self, Color32, RichText};
use frontend_core::{
    wii_input::{fresh, RemoteView, Snapshot, BUTTONS},
    Game, WiiControls, WiiDevice,
};
use std::{
    io::{BufRead, BufReader, Read},
    process::{Child, Command, Stdio},
    sync::mpsc,
    time::{Duration, Instant},
};

#[derive(Default)]
pub struct RemoteTools {
    child: Option<Child>,
    receiver: Option<mpsc::Receiver<(Snapshot, Instant)>>,
    snapshot: Snapshot,
    updated: Option<Instant>,
    pub game_id: String,
    active_setup: Option<WiiControls>,
    checked_players: [bool; 4],
    error: Option<String>,
}
pub enum Action {
    Save,
    SaveAndLaunch(Game),
    Connect,
    InstallTools,
}
pub struct GameSession {
    pub running: bool,
    pub wii: bool,
    pub passthrough: bool,
}
impl Drop for RemoteTools {
    fn drop(&mut self) {
        self.stop();
    }
}

impl RemoteTools {
    pub fn set_active_setup(&mut self, setup: Option<WiiControls>) {
        self.active_setup = setup;
        self.checked_players = [false; 4];
    }
    pub fn running(&self) -> bool {
        self.child.is_some()
    }
    pub fn start(&mut self) -> frontend_core::Result<()> {
        if self.running() {
            return Ok(());
        }
        let mut command = Command::new(std::env::current_exe().map_err(|e| e.to_string())?);
        command
            .arg("--wii-input-monitor")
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
            .map_err(|e| format!("Cannot start input monitor: {e}"))?;
        let Some(stdout) = child.stdout.take() else {
            let _ = child.kill();
            let _ = child.wait();
            return Err("Input monitor has no output pipe.".into());
        };
        let (sender, receiver) = mpsc::sync_channel(1);
        std::thread::spawn(move || {
            let mut reader = BufReader::new(stdout);
            loop {
                let mut line = String::new();
                let Ok(size) = reader.by_ref().take(64 * 1024 + 1).read_line(&mut line) else {
                    break;
                };
                if size == 0 || size > 64 * 1024 || !line.ends_with('\n') {
                    break;
                }
                let Ok(snapshot) = serde_json::from_str::<Snapshot>(&line) else {
                    break;
                };
                match sender.try_send((snapshot, Instant::now())) {
                    Err(mpsc::TrySendError::Disconnected(_)) => break,
                    _ => continue,
                }
            }
        });
        self.child = Some(child);
        self.receiver = Some(receiver);
        self.snapshot = Snapshot::default();
        self.checked_players = [false; 4];
        self.updated = None;
        self.error = None;
        Ok(())
    }
    pub fn stop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        self.receiver = None;
        self.updated = None;
        self.snapshot = Snapshot::default();
        self.checked_players = [false; 4];
    }
    pub fn poll(&mut self) {
        if let Some(receiver) = &self.receiver {
            if let Ok((snapshot, received_at)) = receiver.try_recv() {
                self.error = snapshot.error.clone();
                let changed =
                    self.snapshot
                        .remotes
                        .iter()
                        .filter(|old| old.present && old.report_count > 0)
                        .any(|old| {
                            let next = snapshot.remotes.iter().find(|new| {
                                new.device_id == old.device_id && new.number == old.number
                            });
                            next.is_none_or(|new| {
                                !new.present
                                    || new.error.is_some()
                                    || old.connection_generation != new.connection_generation
                                    || old
                                        .status
                                        .as_ref()
                                        .zip(new.status.as_ref())
                                        .is_some_and(|(a, b)| a.leds != b.leds)
                            })
                        });
                if changed {
                    self.checked_players = [false; 4];
                }
                self.snapshot = snapshot;
                self.updated = Some(received_at);
            }
        }
        if let Some(child) = &mut self.child {
            match child.try_wait() {
                Ok(Some(status)) => {
                    self.error.get_or_insert_with(|| format!("Input monitor stopped ({status}). You can restart it; the game is unaffected."));
                    self.child = None;
                    self.receiver = None;
                    self.updated = None;
                    self.snapshot = Snapshot::default();
                    self.checked_players = [false; 4];
                }
                Err(error) => {
                    self.error = Some(format!("Cannot check input monitor: {error}"));
                    self.stop();
                }
                Ok(None) => {}
            }
        }
    }
    /// All edits use the same Wii draft as Button mapping; there is no second
    /// player-count value that can silently replace saved slots on launch.
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        games: &[Game],
        session: GameSession,
        draft: &mut WiiControls,
        saved: &WiiControls,
        connections: &mut crate::lan_play::LanPlay,
    ) -> Option<Action> {
        let session_running = session.running;
        let wii_running = session.wii;
        let running_passthrough = session.passthrough;
        let mut launch = None;
        ui.horizontal(|ui| {
            if ui
                .add_enabled(draft != saved, egui::Button::new("Save Wii setup"))
                .clicked()
            {
                launch = Some(Action::Save);
            }
            ui.label(if draft != saved {
                "Unsaved changes"
            } else {
                "Saved"
            });
            ui.small("Applies next launch.");
        });
        ui.separator();
        egui::ScrollArea::vertical().id_salt("wii_remote_test").show(ui, |ui| {
            let passthrough = if session_running { session.passthrough } else { draft.bluetooth_passthrough };
            if !passthrough || connections.wii_in_lobby() {
                if connections.wii_connected() { self.stop(); }
                if connections.wii_connection_panel(ui, !session_running) { launch = Some(Action::Connect); }
                ui.small("For local games, the emulator takes over when you launch. Check the player lights; press SYNC again if needed. Online lobbies keep these connections.");
                ui.collapsing("Connection tools", |ui| {
                    if ui.add_enabled(!session_running && !connections.busy() && !connections.wii_connected(), egui::Button::new("Check connection tools")).clicked() { launch = Some(Action::InstallTools); }
                });
                ui.separator();
            } else {
                ui.label("USB Bluetooth passthrough connects inside a running game. Use Standard Bluetooth to connect and test remotes here before launch.");
                connections.release_wii_for_local_game();
            }
            ui.heading("Local Wii Remotes");
            ui.label("Set up local Wii controllers and test their input.");
            if draft != saved {
                ui.colored_label(Color32::LIGHT_YELLOW, "Unsaved changes. Save and restart the game to apply.");
                if ui.small_button("Restore saved setup").clicked() { *draft = saved.clone(); }
            }
            ui.checkbox(&mut draft.enabled, "Use this Wii player setup");
            ui.add_enabled_ui(!session_running && !connections.busy(), |ui| {
                let was_passthrough = draft.bluetooth_passthrough;
                ui.horizontal_wrapped(|ui| {
                    ui.selectable_value(&mut draft.bluetooth_passthrough, false, "Standard Bluetooth");
                    ui.selectable_value(&mut draft.bluetooth_passthrough, true, "USB Bluetooth passthrough");
                });
                if was_passthrough != draft.bluetooth_passthrough {
                    if draft.bluetooth_passthrough { draft.enable_bluetooth_passthrough(); }
                    else { let _ = draft.enable_real_remotes(4); }
                }
            });
            if !draft.bluetooth_passthrough {
                ui.horizontal_wrapped(|ui| {
                    ui.label("Quick setup:");
                    for count in 1..=4 {
                        if ui.button(format!("{count} remote{}", if count == 1 { "" } else { "s" })).clicked() {
                            let _ = draft.enable_real_remotes(count);
                        }
                    }
                });
                ui.small("Quick setup replaces all four slots. Select the player count in the game.");
                crate::wii_cards::grid(ui, "remote_setup_cards", |ui, index| {
                        let port = &mut draft.ports[index];
                        crate::wii_cards::remote(ui, *port != WiiDevice::Disconnected, false);
                        ui.label("This PC");
                        egui::ComboBox::from_id_salt(("remote_setup_slot", index)).width(ui.available_width().min(260.0)).selected_text(port.label()).show_ui(ui, |ui| {
                            for device in WiiDevice::ALL { ui.selectable_value(port, device, device.label()); }
                        });
                        ui.small(if *port == WiiDevice::RealRemote { "Configured · confirm player lights in game" } else if *port == WiiDevice::Disconnected { "Not playing" } else { "Emulated controls" });
                });
                if !draft.ports[0].supports_motion() { draft.keyboard_motion = false; }
                if draft.ports[0] == WiiDevice::Disconnected {
                    ui.colored_label(Color32::LIGHT_YELLOW, "Assign a controller to Player 1 to use game menus.");
                }
                ui.checkbox(&mut draft.continuous_scan, "Keep looking for disconnected Wii Remotes");
            } else {
                ui.label("Passthrough connects up to four remotes. Check player order in the game.");
            }
            if !draft.bluetooth_passthrough {
                let real_players: Vec<u8> = draft.ports.iter().enumerate()
                    .filter(|(_, p)| **p == WiiDevice::RealRemote).map(|(i, _)| i as u8 + 1).collect();
                if draft.mouse_pointer_player.is_some_and(|p| !real_players.contains(&p)) {
                    draft.mouse_pointer_player = None;
                }
                let mut mouse = draft.mouse_pointer_player.is_some();
                if ui.add_enabled(!real_players.is_empty(), egui::Checkbox::new(&mut mouse, "Use mouse for pointing (no sensor bar)")).changed() {
                    draft.mouse_pointer_player = if mouse { real_players.first().copied() } else { None };
                }
                if let Some(player) = &mut draft.mouse_pointer_player {
                    egui::ComboBox::from_id_salt("mouse_remote_player").selected_text(format!("Player {player}"))
                        .show_ui(ui, |ui| { for p in &real_players { ui.selectable_value(player, *p, format!("Player {p}")); } });
                    ui.small("Move the mouse over the game to point. Use the Wii Remote for buttons and motion. Save and relaunch to apply.");
                }
            } else {
                ui.small("Mouse pointing is available with Standard Bluetooth.");
            }
            ui.checkbox(&mut draft.sensor_bar_top, "Sensor bar is above the screen");
            if !draft.enabled { ui.colored_label(Color32::LIGHT_YELLOW, "Using emulator defaults."); }
            ui.label("For a physical Wii Remote or Remote Plus, select Real Wii Remote.");

            let monitor_passthrough = if session_running { running_passthrough } else { draft.bluetooth_passthrough };
            if wii_running {
                ui.label(if running_passthrough { "Running game: USB Bluetooth passthrough." } else { "Running game: standard Bluetooth / emulated controls." });
                if draft.bluetooth_passthrough != running_passthrough {
                    ui.colored_label(Color32::LIGHT_YELLOW, "Connection mode changed. Save and restart the game to apply.");
                }
            }
            if monitor_passthrough {
                self.stop();
                crate::controllers::passthrough_help(ui);
            } else if !connections.wii_connected() && session_running {
            ui.label("The input test checks connected remotes; it does not pair them.");
            ui.horizontal_wrapped(|ui| {
                if self.running() {
                    if ui.button("Stop input test").clicked() { self.stop(); }
                    if ui.button("Restart input test").clicked() { self.stop(); if let Err(e) = self.start() { self.error = Some(e); } }
                } else if ui.button("Start input test").clicked() {
                    if let Err(e) = self.start() { self.error = Some(e); }
                }
            });
            if !self.snapshot.adapter_status.is_empty() { ui.label(format!("Bluetooth: {}", self.snapshot.adapter_status)); }
            if let Some(error) = &self.error { ui.colored_label(Color32::LIGHT_RED, error); }
            let current = self.running() && self.updated.is_some_and(|t| t.elapsed() < Duration::from_secs(2));
            if self.running() && !current { ui.label("Waiting for input test…"); }
            else if self.running() && !self.snapshot.scan_complete { ui.label("Checking controllers…"); }
            if !self.running() { ui.label("Input test stopped."); }
            if current && self.snapshot.scan_complete && self.snapshot.remotes.is_empty() {
                ui.label(if wii_running { "No Wii Remote detected. Enable a Real Wii Remote slot, then press SYNC." } else { "No Wii Remote detected. Launch a Wii game, then press SYNC." });
            }

            }
            let current = !monitor_passthrough && self.running() && self.updated.is_some_and(|t| t.elapsed() < Duration::from_secs(2));
            ui.separator();
            egui::CollapsingHeader::new("Launch a game").show(ui, |ui| {
            if !games.iter().any(|g| g.id == self.game_id) { self.game_id = games.first().map(|g| g.id.clone()).unwrap_or_default(); }
            egui::ComboBox::from_id_salt("remote_test_game")
                .selected_text(games.iter().find(|g| g.id == self.game_id).map(|g| g.title.as_str()).unwrap_or("Import a Wii game first"))
                .width(340.0).show_ui(ui, |ui| {
                    for game in games { ui.selectable_value(&mut self.game_id, game.id.clone(), &game.title); }
                });
            ui.label("Launch using the player setup above.");
            if ui.add_enabled(!session_running && !games.is_empty(), egui::Button::new("Save & launch game")).clicked() {
                launch = games.iter().find(|g| g.id == self.game_id).cloned().map(Action::SaveAndLaunch);
            }
            if session_running {
                ui.label(if wii_running { "Restart the game to apply saved changes." } else { "Close the current game before launching a Wii game." });
            }
            if !monitor_passthrough {
                ui.collapsing("Connection steps", |ui| {
                ui.label("1. Close other Wii emulators and launch a game.");
                ui.label("2. Press SYNC on Player 1’s remote first, then on the others in order.");
                ui.label("3. Check the player lights. To reorder, use HOME → Wii Remote Settings → Reconnect, or turn off the remotes and reconnect in order.");
                ui.label("4. Test buttons, motion and pointing. Use a powered sensor bar, or turn on mouse pointing above.");
                });
            }
            if wii_running {
                if let Some(active) = &self.active_setup {
                    if active.enabled && !active.bluetooth_passthrough {
                        ui.strong("Controller slots used by the running game");
                        for (index, port) in active.ports.iter().enumerate() {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(format!("Player {}: {}", index + 1, port.label()));
                                ui.add_enabled(*port != WiiDevice::Disconnected, egui::Checkbox::new(&mut self.checked_players[index], "I checked this player in game"));
                            });
                        }
                        if active != draft { ui.colored_label(Color32::LIGHT_YELLOW, "Edited setup differs from this game. Save and relaunch to apply it."); }
                        ui.small("Check player order again after reconnecting a remote.");
                    } else { ui.label("The running game manages physical remote assignments; confirm player lights and controls in game."); }
                }
            }
            ui.small("Local player slots save controller types. Check physical remote assignments in the game.");
            ui.small("For online play, open Multiplayer. Each PC connects its remotes and claims player slots in the lobby.");
            });
            ui.separator();
            if !monitor_passthrough && self.snapshot.candidate_count > 4 {
                ui.label(format!("{} candidate interfaces detected; showing up to four, prioritizing actual input. Some interfaces may be inactive remembered devices.", self.snapshot.candidate_count));
            }
            if !monitor_passthrough && self.snapshot.unmonitored_count > 0 {
                ui.colored_label(Color32::LIGHT_YELLOW, format!("{} interfaces exceed this monitor's 16-interface limit. A missing remote may be outside the pool; disconnect unused adapters and restart monitoring.", self.snapshot.unmonitored_count));
            }
            for remote in self.snapshot.remotes.iter().filter(|_| !monitor_passthrough) {
                let elapsed = self.updated.map_or(0, |at| at.elapsed().as_millis().min(u128::from(u64::MAX)) as u64);
                let remote = remote.age_by(elapsed);
                egui::Frame::group(ui.style()).show(ui, |ui| { remote_card(ui, &remote, current); });
            }
            ui.collapsing("Connection help and hardware", |ui| {
                ui.label("Nintendo Wii Remotes and Remote Plus are supported. Third-party compatibility varies.");
                ui.label("Choose Connect remotes above, then press SYNC. Turn nearby Wii consoles off and check the batteries.");
                ui.label("If Windows already paired the remote, follow Dolphin’s connection guide before changing pairing.");
                ui.label("Pointing needs a powered sensor bar. Bluetooth handles the remote connection.");
                ui.hyperlink_to("Dolphin connection guide", "https://dolphin-emu.org/docs/guides/configuring-controllers/");
                ui.label("This tester supports recognized Wii Remotes on Windows. Passthrough and some third-party remotes cannot be tested here.");
                ui.label("Connect remotes above to test motion, pointing and optional Nunchuk input without a game.");
            });
        });
        launch
    }
}

fn remote_card(ui: &mut egui::Ui, remote: &RemoteView, current: bool) {
    ui.label(RichText::new(format!("Remote {} · {}", remote.number, remote.name)).strong());
    if !remote.device_id.is_empty() {
        ui.small(format!(
            "Device ID: {}",
            remote.device_id.chars().take(8).collect::<String>()
        ));
    }
    let live = current && remote.present && remote.error.is_none();
    let status = if !current {
        "Input test not active"
    } else if !remote.present {
        "Remote not detected"
    } else if remote.error.is_some() {
        "Remote detected. Input unavailable."
    } else if fresh(remote.report_age_ms) {
        "Receiving input"
    } else if remote.report_age_ms.is_some() {
        "No recent input. Press a button to check."
    } else {
        "Remote detected. Press a button to test."
    };
    ui.colored_label(
        if live && fresh(remote.report_age_ms) {
            Color32::LIGHT_GREEN
        } else {
            Color32::LIGHT_YELLOW
        },
        status,
    );
    if let Some(error) = &remote.error {
        ui.label(error);
    }
    if let Some(status) = remote.status.as_ref().filter(|_| live) {
        let leds: Vec<_> = (0..4)
            .filter(|bit| status.leds & (1 << bit) != 0)
            .map(|bit| (bit + 1).to_string())
            .collect();
        ui.label(format!(
            "Player lights: {} · Battery: {} · Attachment: {}",
            if leds.is_empty() {
                "none".into()
            } else {
                leds.join(", ")
            },
            if status.battery_low {
                "low battery"
            } else {
                "not low"
            },
            if status.extension {
                "attached"
            } else {
                "none reported"
            }
        ));
        ui.small(
            remote
                .status_age_ms
                .map_or("Check the remote’s player lights.".into(), |age| {
                    format!(
                        "Reported {} seconds ago. Confirm the player in-game.",
                        age / 1000
                    )
                }),
        );
    } else {
        ui.label("Player lights / battery: no status from this connection. Check the lights on the physical remote.");
    }
    ui.small("Remote numbers identify devices, not player slots. Press A to identify one.");
    let buttons_live = live && fresh(remote.button_age_ms);
    ui.horizontal_wrapped(|ui| {
        for (name, mask) in BUTTONS {
            let pressed = buttons_live && remote.buttons & mask != 0;
            let tested = remote.seen_buttons & mask != 0;
            ui.label(
                RichText::new(format!("{name}{}", if tested { " ✓" } else { "" }))
                    .color(if pressed {
                        Color32::BLACK
                    } else {
                        ui.visuals().text_color()
                    })
                    .background_color(if pressed {
                        Color32::LIGHT_GREEN
                    } else {
                        Color32::TRANSPARENT
                    }),
            );
        }
    });
    ui.small("Green: pressed. ✓: tested.");
    if !buttons_live {
        ui.small("No live button input. Checkmarks show earlier presses.");
    }
    if live && fresh(remote.motion_age_ms) {
        if let Some(accel) = remote.acceleration {
            ui.label("Accelerometer — raw sensor values (not calibrated g or rotation)");
            for axis in 0..3 {
                let span = remote
                    .motion_min
                    .zip(remote.motion_max)
                    .map_or(0, |(min, max)| max[axis] - min[axis]);
                ui.add(
                    egui::ProgressBar::new(f32::from(accel[axis]) / 1023.0).text(format!(
                        "{}: {}  · observed range {}",
                        ["X", "Y", "Z"][axis],
                        accel[axis],
                        span
                    )),
                );
            }
        }
    } else {
        ui.label("Motion: waiting for input. Tilt the remote during play.");
    }
    if live && fresh(remote.ir_age_ms) {
        if let Some(points) = &remote.ir {
            ui.label(format!(
                "Infrared: {} visible reference point(s)",
                points.len()
            ));
            let (rect, _) = ui.allocate_exact_size(egui::vec2(240.0, 140.0), egui::Sense::hover());
            ui.painter().rect_filled(rect, 4.0, Color32::from_gray(12));
            for point in points {
                let pos = egui::pos2(
                    rect.left() + f32::from(point.x) / 1023.0 * rect.width(),
                    rect.top() + f32::from(point.y) / 767.0 * rect.height(),
                );
                ui.painter().circle_filled(pos, 4.0, Color32::LIGHT_GREEN);
            }
            ui.small(
                "Sensor view. If no points appear, check the sensor bar’s power and position.",
            );
        }
    } else {
        ui.label("Pointer: waiting for input.");
    }
    if let Some(id) = remote.report_id {
        ui.small(format!(
            "{} reports received · last format 0x{id:02X}",
            remote.report_count
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn current_session_keeps_its_slots_when_next_launch_draft_changes() {
        let mut setup = WiiControls::default();
        setup.enable_real_remotes(4).unwrap();
        let mut tools = RemoteTools::default();
        tools.set_active_setup(Some(setup.clone()));
        tools.checked_players = [true; 4];
        setup.enable_real_remotes(1).unwrap();
        assert_eq!(
            tools.active_setup.as_ref().unwrap().ports,
            [WiiDevice::RealRemote; 4]
        );
        tools.set_active_setup(Some(setup));
        assert_eq!(tools.checked_players, [false; 4]);
        assert_eq!(
            tools.active_setup.as_ref().unwrap().ports[1],
            WiiDevice::Disconnected
        );
    }
    #[test]
    fn stopping_monitor_clears_old_status_and_manual_checks() {
        let mut tools = RemoteTools::default();
        tools.snapshot.remotes.push(RemoteView {
            number: 2,
            present: true,
            ..Default::default()
        });
        tools.checked_players = [true; 4];
        tools.stop();
        assert!(tools.snapshot.remotes.is_empty());
        assert_eq!(tools.checked_players, [false; 4]);
        assert!(tools.updated.is_none());
    }
    #[test]
    fn reconnect_generation_invalidates_checks_even_without_disconnect_snapshot() {
        let mut tools = RemoteTools::default();
        let old = RemoteView {
            number: 1,
            device_id: "same-device".into(),
            present: true,
            report_count: 3,
            connection_generation: 1,
            ..Default::default()
        };
        tools.snapshot.remotes.push(old.clone());
        tools.checked_players = [true; 4];
        let (sender, receiver) = mpsc::sync_channel(1);
        tools.receiver = Some(receiver);
        sender
            .send((
                Snapshot {
                    remotes: vec![RemoteView {
                        connection_generation: 2,
                        ..old
                    }],
                    ..Default::default()
                },
                Instant::now(),
            ))
            .unwrap();
        tools.poll();
        assert_eq!(tools.checked_players, [false; 4]);
    }
    #[test]
    fn setup_screen_clears_incompatible_motion_without_losing_bindings() {
        let ctx = egui::Context::default();
        for device in [
            WiiDevice::RealRemote,
            WiiDevice::Classic,
            WiiDevice::Disconnected,
        ] {
            let saved = WiiControls::keyboard_preset();
            let mut draft = saved.clone();
            draft.ports[0] = device;
            let mut tools = RemoteTools::default();
            let _ = ctx.run(Default::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    tools.show(
                        ui,
                        &[],
                        GameSession {
                            running: false,
                            wii: false,
                            passthrough: false,
                        },
                        &mut draft,
                        &saved,
                        &mut crate::lan_play::LanPlay::default(),
                    );
                });
            });
            assert!(!draft.keyboard_motion);
            assert_eq!(draft.keys, saved.keys);
            draft.validate().unwrap();
        }
    }
}
