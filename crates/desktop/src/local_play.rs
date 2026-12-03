use crate::gamepad_input::{Monitor, Snapshot};
use eframe::egui;
use frontend_core::{
    control_profiles::{Controls, Device},
    multiplayer::{self, PlayerLimit},
    Game, Result, Settings, Store, WiiControls, WiiDevice,
};
use std::{
    collections::HashMap,
    sync::mpsc,
    time::{Duration, SystemTime},
};

type GameStamp = Option<(u64, SystemTime)>;
type LimitResult = (String, GameStamp, Result<Option<PlayerLimit>>);

fn game_stamp(game: &Game) -> GameStamp {
    let metadata = game.path.metadata().ok()?;
    Some((metadata.len(), metadata.modified().ok()?))
}

#[derive(Clone, Copy, Default, PartialEq)]
pub enum Mode {
    #[default]
    Local,
    Lan,
    Online,
}

#[cfg(test)]
mod tests {
    use super::*;
    use frontend_core::{Backend, CoreProfile};

    fn fixture(system: &str) -> (tempfile::TempDir, Store, Game, LocalPlay) {
        let temp = tempfile::tempdir().unwrap();
        let mut store = Store::open(temp.path()).unwrap();
        let core = temp.path().join(if system == "n64" {
            "mupen64plus_next_libretro.dll"
        } else {
            "dolphin_libretro.dll"
        });
        std::fs::write(&core, "test core").unwrap();
        store.settings.retroarch = temp.path().join("retroarch.exe");
        std::fs::write(&store.settings.retroarch, "test executable").unwrap();
        let game = Game {
            id: frontend_core::path_id(system, &temp.path().join("game.z64")),
            title: "Local fixture".into(),
            system: system.into(),
            profile_id: "fixture".into(),
            path: temp.path().join("game.z64"),
            favorite: false,
            added_at: 0,
            last_played: None,
        };
        std::fs::write(&game.path, [0u8; 128]).unwrap();
        store.settings.profiles = vec![CoreProfile {
            id: "fixture".into(),
            name: "Fixture".into(),
            system: system.into(),
            extensions: vec!["z64".into()],
            backend: Backend::Libretro { core_path: core },
        }];
        let mut page = LocalPlay {
            manual_limit: Some(4),
            ..Default::default()
        };
        page.metadata.insert(game.id.clone(), Ok(None));
        page.stamps.insert(game.id.clone(), game_stamp(&game));
        (temp, store, game, page)
    }

    #[test]
    fn local_setup_enables_selected_console_and_uses_normal_launch() {
        let (_temp, store, game, page) = fixture("n64");
        let before = serde_json::to_value(&store.settings).unwrap();
        let mut controls = store.settings.console_controls.clone();
        controls
            .n64
            .initialize("n64", &store.settings.keyboard_controls);
        controls.n64.players[1].profile = Some("xbox".into());
        controls.n64.players[1].controller = 1;
        controls.gamecube.enabled = !store.settings.console_controls.gamecube.enabled;
        let wii = WiiControls::keyboard_preset();
        let candidate = page.candidate(&store, &game, &controls, &wii).unwrap();
        assert!(candidate.console_controls.n64.enabled);
        assert_eq!(
            candidate.console_controls.gamecube,
            store.settings.console_controls.gamecube
        );
        assert_eq!(candidate.wii_controls, store.settings.wii_controls);
        assert_eq!(serde_json::to_value(&store.settings).unwrap(), before);
        let plan = frontend_core::LaunchPlan::prepare(
            &store.home,
            &candidate,
            &candidate.profiles[0],
            &game,
        )
        .unwrap();
        // Windows temporary paths can use an 8.3 alias such as RUNNER~1.
        assert_eq!(
            std::fs::canonicalize(&plan.executable).unwrap(),
            std::fs::canonicalize(&candidate.retroarch).unwrap()
        );
        assert!(plan.game_input_token.is_none());
        let index = plan
            .args
            .iter()
            .position(|a| a == "--appendconfig")
            .unwrap()
            + 1;
        let config = std::fs::read_to_string(std::path::PathBuf::from(&plan.args[index])).unwrap();
        assert!(config.contains("input_joypad_driver = \"sdl2\""));
        assert!(config.contains("input_player2_joypad_index = \"1\""));
        assert!(page.ready_devices(&candidate, &game, None).is_err());
    }

    #[test]
    fn wii_local_setup_keeps_other_profiles_and_checks_keyboard_slots() {
        let (_temp, store, game, page) = fixture("wii");
        let controls = store.settings.console_controls.clone();
        let mut wii = WiiControls::keyboard_preset();
        let candidate = page.candidate(&store, &game, &controls, &wii).unwrap();
        assert_eq!(candidate.console_controls, store.settings.console_controls);
        assert_eq!(
            candidate.keyboard_controls,
            store.settings.keyboard_controls
        );
        wii.ports[1] = WiiDevice::Nunchuk;
        assert!(page.candidate(&store, &game, &controls, &wii).is_err());
        wii.ports[1] = WiiDevice::RealRemote;
        assert!(page.candidate(&store, &game, &controls, &wii).is_ok());
        wii.enable_bluetooth_passthrough();
        assert!(page.candidate(&store, &game, &controls, &wii).is_err());
    }

    #[test]
    fn selecting_keyboard_normalizes_existing_emulated_remote() {
        let mut wii = WiiControls::default();
        wii.ports[0] = WiiDevice::Upright;
        wii.keyboard_enabled = false;
        LocalPlay::update_wii_port(&mut wii, 0);
        assert!(wii.enabled && wii.keyboard_enabled && wii.keyboard_motion);
        wii.ports[0] = WiiDevice::RealRemote;
        LocalPlay::update_wii_port(&mut wii, 0);
        assert!(!wii.keyboard_enabled && !wii.keyboard_motion);
    }

    #[test]
    fn changed_game_requires_new_limit_check() {
        let (_temp, store, game, page) = fixture("wii");
        std::fs::write(&game.path, [0u8; 256]).unwrap();
        assert!(page
            .candidate(
                &store,
                &game,
                &store.settings.console_controls,
                &WiiControls::keyboard_preset()
            )
            .unwrap_err()
            .contains("Checking"));
    }

    #[test]
    fn removed_game_reopens_selection() {
        let mut page = LocalPlay {
            game_id: "removed".into(),
            manual_limit: Some(4),
            ..Default::default()
        };
        page.repair_selection(&[]);
        assert!(page.choosing && page.game_id.is_empty());
        assert!(page.manual_limit.is_none());
    }
    #[test]
    fn selection_grid_uses_available_height_without_horizontal_overflow() {
        let (_temp, mut store, game, mut page) = fixture("n64");
        store.library.games = (0..40)
            .map(|i| {
                let mut game = game.clone();
                game.id = format!("fixture-{i}");
                game.title = format!("A long game title number {i}");
                game
            })
            .collect();
        let mut thumbnails = crate::thumbnails::Thumbnails::default();
        for size in [
            egui::vec2(900., 640.),
            egui::vec2(1180., 780.),
            egui::vec2(1920., 1080.),
        ] {
            let ctx = egui::Context::default();
            let mut measured = None;
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                    ..Default::default()
                },
                |ctx| {
                    egui::SidePanel::left("sidebar")
                        .exact_width(245.)
                        .show(ctx, |_| {});
                    egui::CentralPanel::default().show(ctx, |ui| {
                        ui.add_space(150.);
                        let viewport = ui.available_rect_before_wrap();
                        page.game_picker(ui, &store, &mut thumbnails);
                        measured = Some((viewport, ui.min_rect()));
                    });
                },
            );
            let (viewport, used) = measured.unwrap();
            assert!(
                (viewport.bottom() - used.bottom()).abs() < 2.,
                "picker left unused height at {size:?}: {used:?}"
            );
            assert!(
                used.right() <= viewport.right() + 1.,
                "cards overflowed at {size:?}"
            );
        }
    }
}

pub enum Action {
    Save(Game),
    Play(Game),
    Controls(String),
    WiiRemotes,
}

#[derive(Default)]
pub struct LocalPlay {
    game_id: String,
    console: String,
    search: String,
    choosing: bool,
    manual_limit: Option<u8>,
    metadata: HashMap<String, Result<Option<PlayerLimit>>>,
    stamps: HashMap<String, GameStamp>,
    worker: Option<mpsc::Receiver<LimitResult>>,
    monitor: Monitor,
    monitor_started: bool,
    monitor_error: Option<String>,
}

impl LocalPlay {
    fn repair_selection(&mut self, games: &[Game]) {
        if !games.iter().any(|g| g.id == self.game_id) {
            self.game_id.clear();
            self.manual_limit = None;
            self.choosing = true;
        }
    }
    pub fn stop_test(&mut self) {
        self.monitor.stop();
        self.monitor_started = false;
    }

    pub fn candidate(
        &self,
        store: &Store,
        game: &Game,
        controls: &Controls,
        wii: &WiiControls,
    ) -> Result<Settings> {
        if self.stamps.get(&game.id) != Some(&game_stamp(game)) {
            return Err("Checking this game's controller limit…".into());
        }
        let profile = store
            .settings
            .profiles
            .iter()
            .find(|p| p.id == game.profile_id)
            .ok_or("This game's emulator is missing.")?;
        if profile.system != game.system {
            return Err("The selected emulator belongs to a different console.".into());
        }
        if crate::native_controls::local_multiplayer(profile) {
            return Ok(store.settings.clone());
        }
        if !(frontend_core::control_profiles::supported(profile)
            || (game.system == "wii" && frontend_core::remote_play::supported(profile)))
        {
            return Err(
                "This emulator uses its own controller settings. Open Controls to set it up."
                    .into(),
            );
        }
        let mut settings = store.settings.clone();
        let slots = if game.system == "wii" {
            if wii.bluetooth_passthrough {
                return Err("Bluetooth passthrough manages its own player slots. Use Controls → Wii Remote setup for this mode.".into());
            }
            settings.wii_controls = wii.clone();
            settings.wii_controls.enabled = true;
            for (index, port) in wii.ports.iter().enumerate() {
                if !matches!(port, WiiDevice::RealRemote | WiiDevice::Disconnected)
                    && (index != 0 || !wii.keyboard_enabled)
                {
                    return Err("Use Real Wii Remote for physical remotes. Emulated gamepads need advanced Wii setup under Controls.".into());
                }
            }
            wii.ports.map(|port| port != WiiDevice::Disconnected)
        } else {
            let mut console = controls
                .console(&game.system)
                .ok_or("Unsupported console.")?
                .clone();
            console.enabled = true;
            console.validate_for_system(&game.system)?;
            let slots = std::array::from_fn(|i| console.profile(i).is_some());
            *settings.console_controls.console_mut(&game.system).unwrap() = console;
            slots
        };
        let metadata = self
            .metadata
            .get(&game.id)
            .ok_or("Checking this game's controller limit…")?;
        // Failed identification is shown in the UI; the user may supply an explicit limit.
        let limit = metadata.as_ref().ok().and_then(|m| m.as_ref());
        multiplayer::validate_local_slots(slots, limit, self.manual_limit)?;
        settings.validate()?;
        Ok(settings)
    }

    fn ready_devices(
        &self,
        settings: &Settings,
        game: &Game,
        snapshot: Option<&Snapshot>,
    ) -> Result<()> {
        if let Some(console) = settings.console_controls.console(&game.system) {
            for i in 0..4 {
                if console
                    .profile(i)
                    .is_some_and(|p| p.device != Device::Keyboard)
                {
                    let index = console.players[i].controller;
                    if !snapshot.is_some_and(|s| {
                        s.error.is_none() && s.pads.iter().any(|p| p.mapped && p.index == index)
                    }) {
                        return Err(format!("Connect the controller assigned to Player {}, or select another controller.", i + 1));
                    }
                }
            }
        }
        Ok(())
    }

    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        store: &Store,
        controls: &mut Controls,
        wii: &mut WiiControls,
        thumbnails: &mut crate::thumbnails::Thumbnails,
        running: bool,
    ) -> Option<Action> {
        if let Some(worker) = &self.worker {
            match worker.try_recv() {
                Ok((id, stamp, result)) => {
                    self.stamps.insert(id.clone(), stamp);
                    self.metadata.insert(id, result);
                    self.worker = None;
                }
                Err(mpsc::TryRecvError::Disconnected) => self.worker = None,
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        self.repair_selection(&store.library.games);
        let previous = self.game_id.clone();
        let mut action = None;
        // Choosing a game is its own step. A fixed-height inner picker inside
        // a stretched outer scroll area left most of a large window empty.
        if self.choosing {
            self.stop_test();
            ui.add_enabled_ui(!running, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.strong("1. Choose a game");
                    if ui.button("Connect Wii Remotes").clicked() {
                        action = Some(Action::WiiRemotes);
                    }
                    if !self.game_id.is_empty() && ui.button("Back to player setup").clicked() {
                        self.choosing = false;
                    }
                });
                self.game_picker(ui, store, thumbnails);
            });
            if previous != self.game_id {
                self.manual_limit = None;
            }
            return action;
        }
        let mut snapshot = None;
        if !running {
            if !self.monitor_started {
                self.monitor_error = self.monitor.start().err();
                self.monitor_started = true;
            }
            snapshot = self.monitor.poll().cloned();
            ui.ctx().request_repaint_after(Duration::from_millis(100));
        } else {
            self.stop_test();
        }
        // The launch toolbar is outside the scroll area and uses this frame's edits.
        egui::ScrollArea::vertical().id_salt("local_setup").auto_shrink([false, true])
            .max_height((ui.available_height() - 105.0).max(80.0)).show(ui, |ui| {
            ui.add_enabled_ui(!running, |ui| {
                ui.strong("1. Choose a game");
                if let Some(game) = store.library.games.iter().find(|g| g.id == self.game_id) {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(&game.title);
                        if ui.button("Change game").clicked() { self.choosing = true; }
                    });
                }
                let Some(game) = store.library.games.iter().find(|g| g.id == self.game_id) else { return; };
                if self.stamps.get(&game.id) != Some(&game_stamp(game)) { self.metadata.remove(&game.id); }
                if !self.metadata.contains_key(&game.id) && self.worker.is_none() {
                    let game = game.clone();
                    let stamp = game_stamp(&game);
                    let (tx, rx) = mpsc::channel();
                    let ctx = ui.ctx().clone();
                    std::thread::spawn(move || { let result = multiplayer::player_limit(&game); let _ = tx.send((game.id, stamp, result)); ctx.request_repaint(); });
                    self.worker = Some(rx);
                }
                ui.add_space(12.0);
                if crate::native_controls::has_setup(&game.system) {
                    ui.small("Local player limit depends on the game. Set up players in the emulator below.");
                } else if let Some(Ok(Some(limit))) = self.metadata.get(&game.id) {
                    ui.label(format!("Up to {} controllers.", limit.players));
                    if let Some(note) = limit.note { ui.small(note); }
                } else if self.metadata.contains_key(&game.id) {
                    ui.label("Choose the controller limit for the mode you want to play.");
                    if self.metadata.get(&game.id).is_some_and(|m| m.is_err()) { ui.small("Game identification was unavailable. Check the game's multiplayer options."); }
                    egui::ComboBox::from_id_salt("local_limit").selected_text(self.manual_limit.map_or("Select limit".into(), |n| format!("Up to {n} controllers"))).show_ui(ui, |ui| {
                        for n in 1..=4 { ui.selectable_value(&mut self.manual_limit, Some(n), format!("Up to {n} controllers")); }
                    });
                } else { ui.label("Checking controller limit…"); }
                ui.add_space(12.0);
                ui.strong("2. Assign controllers");
                if crate::native_controls::has_setup(&game.system) {
                    if ui.button("Configure controllers").clicked() { action = Some(Action::Controls(game.system.clone())); }
                    ui.small("Player assignments and game limits are managed in the emulator. Choose a multiplayer mode after launching.");
                }
                if game.system == "wii" {
                    Self::wii_players(ui, wii);
                    ui.horizontal_wrapped(|ui| {
                        if ui.button("Connect & test Wii Remotes").clicked() { action = Some(Action::WiiRemotes); }
                        if ui.button("Advanced Wii controls").clicked() { action = Some(Action::Controls("wii".into())); }
                    });
                } else if let Some(console) = controls.console_mut(&game.system) {
                    console.initialize(&game.system, &store.settings.keyboard_controls);
                    crate::control_profiles::console_options(ui, &game.system, console);
                    for i in 0..frontend_core::control_profiles::max_players(&game.system) {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(format!("Player {}", i + 1));
                            let label = console.profile(i).map(|p| p.name.clone()).unwrap_or("Not playing".into());
                            egui::ComboBox::from_id_salt(("local_profile", i)).width(180.0).selected_text(label).show_ui(ui, |ui| {
                                ui.selectable_value(&mut console.players[i].profile, None, "Not playing");
                                for profile in &console.profiles { ui.selectable_value(&mut console.players[i].profile, Some(profile.id.clone()), &profile.name); }
                            });
                            if console.profile(i).is_some_and(|p| p.device != Device::Keyboard) {
                                let index = console.players[i].controller;
                                let label = snapshot.as_ref().and_then(|s| s.pads.iter().find(|p| p.index == index)).map(|p| format!("{} · {}", p.index + 1, p.name)).unwrap_or_else(||format!("Controller {} · not connected", index+1));
                                egui::ComboBox::from_id_salt(("local_device", i)).width(230.0).selected_text(label).show_ui(ui, |ui| {
                                    for number in 0..4 {
                                        let pad = snapshot.as_ref().and_then(|s| s.pads.iter().find(|p| p.index == number && p.mapped));
                                        ui.selectable_value(&mut console.players[i].controller, number, pad.map(|p|format!("{} · {}", number+1, p.name)).unwrap_or_else(||format!("Controller {} · not connected", number+1)));
                                    }
                                });
                            }
                        });
                    }
                    if console.profiles.iter().any(|p| p.device == Device::Keyboard && console.players.iter().any(|slot| slot.profile.as_ref() == Some(&p.id))) {
                        ui.small("Same-PC keyboards share one input device. Each keyboard player needs different keys; two physical keyboards are not independent.");
                    }
                    if ui.button("Map or edit profiles").clicked() { action = Some(Action::Controls(game.system.clone())); }
                    ui.small("Reconnect a controller? Check its assigned number before starting.");
                    if let Some(error) = self.monitor_error.as_ref().or_else(|| snapshot.as_ref().and_then(|s|s.error.as_ref())) {
                        ui.colored_label(egui::Color32::LIGHT_YELLOW, error);
                        if ui.button("Retry controller detection").clicked() { self.stop_test(); }
                    }
                }
                ui.add_space(8.0);
                ui.small("3. Start the game, then choose its multiplayer mode.");
            });
        });
        ui.separator();
        if running {
            ui.label("Close the game or emulator setup window before changing the local setup.");
            return action;
        }
        if let Some(game) = store.library.games.iter().find(|g| g.id == self.game_id) {
            let candidate = self.candidate(store, game, controls, wii);
            let ready = candidate.as_ref().map_err(Clone::clone).and_then(|s| {
                let profile = s
                    .profiles
                    .iter()
                    .find(|p| p.id == game.profile_id)
                    .ok_or("Emulator missing")?;
                s.readiness(profile)?;
                if !game.path.is_file() {
                    return Err("Game file is missing. Locate it in Library.".into());
                }
                self.ready_devices(s, game, snapshot.as_ref())
            });
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(
                        ready.is_ok(),
                        egui::Button::new(if crate::native_controls::has_setup(&game.system) {
                            "Play"
                        } else {
                            "Save & play"
                        }),
                    )
                    .clicked()
                {
                    action = Some(Action::Play(game.clone()));
                }
                if ui
                    .add_enabled(
                        candidate.is_ok() && !crate::native_controls::has_setup(&game.system),
                        egui::Button::new("Save player setup"),
                    )
                    .clicked()
                {
                    action = Some(Action::Save(game.clone()));
                }
                let dirty = if game.system == "wii" {
                    *wii != store.settings.wii_controls
                } else {
                    controls.console(&game.system)
                        != store.settings.console_controls.console(&game.system)
                };
                ui.small(if crate::native_controls::has_setup(&game.system) {
                    "Uses emulator controller settings"
                } else if dirty {
                    "Unsaved changes"
                } else {
                    "Uses saved profiles"
                });
            });
            if let Err(error) = ready {
                ui.colored_label(egui::Color32::LIGHT_YELLOW, error);
            }
        }
        action
    }

    fn wii_players(ui: &mut egui::Ui, wii: &mut WiiControls) {
        if wii.bluetooth_passthrough {
            ui.label(
                "USB Bluetooth passthrough is selected. Manage its remotes in Wii Remote setup.",
            );
            return;
        }
        crate::wii_cards::grid(ui, "local_wii_cards", |ui, i| {
            crate::wii_cards::remote(ui, wii.ports[i] != WiiDevice::Disconnected, false);
            ui.label("This PC");
            let before = wii.ports[i];
            let mut keyboard_selected = false;
            egui::ComboBox::from_id_salt(("local_wii", i))
                .width(ui.available_width().min(230.0))
                .selected_text(if before == WiiDevice::Disconnected {
                    "Not playing"
                } else if before == WiiDevice::RealRemote {
                    "Wii Remote / Remote Plus"
                } else if i == 0 && wii.keyboard_enabled {
                    "Keyboard · see Controls for bindings"
                } else {
                    "Emulated controller (see Controls)"
                })
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut wii.ports[i], WiiDevice::Disconnected, "Not playing");
                    ui.selectable_value(
                        &mut wii.ports[i],
                        WiiDevice::RealRemote,
                        "Wii Remote / Remote Plus",
                    );
                    if i == 0 {
                        keyboard_selected = ui
                            .selectable_value(
                                &mut wii.ports[i],
                                WiiDevice::Upright,
                                "Keyboard (Player 1)",
                            )
                            .clicked();
                    }
                });
            if before != wii.ports[i] || keyboard_selected {
                Self::update_wii_port(wii, i);
            }
            ui.small(if wii.ports[i] == WiiDevice::RealRemote {
                "Configured · confirm player lights in game"
            } else if wii.ports[i] == WiiDevice::Disconnected {
                "Not playing"
            } else {
                "Emulated controls"
            });
        });
        ui.label("Launch the game, then press SYNC on Player 1's remote, followed by the others in order. Check each remote's player lights in-game.");
        ui.small("Dolphin assigns physical remotes. To reorder, use the game's HOME menu → Wii Remote Settings → Reconnect.");
        ui.small("Attach or remove a Nunchuk when needed. Pointing needs a powered sensor bar; set a DolphinBar to Mode 4.");
        ui.small("Pass-and-play modes can share one remote. Choose the number of people in the game; these slots are controllers.");
    }

    fn update_wii_port(wii: &mut WiiControls, index: usize) {
        wii.normalize_mouse_pointer();
        wii.enabled = true;
        wii.continuous_scan = true;
        if index == 0 {
            let keyboard = wii.ports[0] == WiiDevice::Upright;
            wii.keyboard_enabled = keyboard;
            wii.keyboard_motion = keyboard;
            if keyboard {
                wii.pointer_mode = 0;
            }
        }
    }

    fn game_picker(
        &mut self,
        ui: &mut egui::Ui,
        store: &Store,
        thumbnails: &mut crate::thumbnails::Thumbnails,
    ) {
        ui.horizontal_wrapped(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.search)
                    .hint_text("Search games…")
                    .desired_width(220.0),
            );
            egui::ComboBox::from_id_salt("local_console")
                .selected_text(if self.console.is_empty() {
                    "All consoles"
                } else {
                    frontend_core::system_name(&self.console)
                })
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.console, String::new(), "All consoles");
                    for id in [
                        "n64", "gamecube", "wii", "wiiu", "ps1", "ps2", "ps3", "xbox", "xbox360",
                    ] {
                        ui.selectable_value(
                            &mut self.console,
                            id.into(),
                            frontend_core::system_name(id),
                        );
                    }
                });
            if (!self.search.is_empty() || !self.console.is_empty())
                && ui.small_button("Clear filters").clicked()
            {
                self.search.clear();
                self.console.clear();
            }
        });
        let query = self.search.trim().to_lowercase();
        let mut games: Vec<_> = store
            .library
            .games
            .iter()
            .filter(|g| {
                matches!(
                    g.system.as_str(),
                    "n64"
                        | "gamecube"
                        | "wii"
                        | "wiiu"
                        | "ps1"
                        | "ps2"
                        | "ps3"
                        | "xbox"
                        | "xbox360"
                ) && (self.console.is_empty() || g.system == self.console)
                    && g.title.to_lowercase().contains(&query)
            })
            .collect();
        games.sort_by_cached_key(|g| g.title.to_lowercase());
        if games.is_empty() {
            ui.label(if !query.is_empty() || !self.console.is_empty() {
                "No games match. Clear the filters or try another title."
            } else {
                "No supported local multiplayer games. Add a game from Library."
            });
            return;
        }
        let available = (ui.available_width() - 12.0).max(1.0);
        let columns = ((available + 12.0) / 172.0).floor().max(1.0) as usize;
        let width =
            ((available - 12.0 * columns.saturating_sub(1) as f32) / columns as f32).min(230.0);
        let height = width * 0.62 + 65.0;
        egui::ScrollArea::vertical()
            .id_salt("local_games")
            .auto_shrink([false, false])
            .max_height(ui.available_height())
            .show_rows(ui, height, games.len().div_ceil(columns), |ui, rows| {
                let first = rows.start * columns;
                let last = (rows.end * columns).min(games.len());
                thumbnails.visible_games(games[first..last].iter().map(|g| g.id.clone()));
                for row in rows {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 12.0;
                        for game in &games[row * columns..((row + 1) * columns).min(games.len())] {
                            ui.push_id(&game.id, |ui| {
                                ui.allocate_ui_with_layout(
                                    egui::vec2(width, height),
                                    egui::Layout::top_down(egui::Align::Min),
                                    |ui| {
                                        let texture = thumbnails.get(
                                            &game.id,
                                            &game.path,
                                            &store.home,
                                            ui.ctx(),
                                        );
                                        let response = crate::cartridges::body(
                                            ui,
                                            game,
                                            width,
                                            self.game_id == game.id,
                                            texture.as_ref(),
                                        )
                                        .on_hover_text(&game.title);
                                        if response.clicked()
                                            || (response.has_focus()
                                                && ui.input(|i| {
                                                    i.key_pressed(egui::Key::Enter)
                                                        || i.key_pressed(egui::Key::Space)
                                                }))
                                        {
                                            self.game_id = game.id.clone();
                                            self.choosing = false;
                                        }
                                    },
                                );
                            });
                        }
                    });
                }
            });
    }
}
