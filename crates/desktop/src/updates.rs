use eframe::egui;
use frontend_core::{
    updates::{self, Check, Prepared, Update},
    Result,
};
use std::{
    path::Path,
    sync::mpsc,
    time::{Duration, Instant},
};

enum Event {
    Checked(Check),
    HelperReady,
    Downloaded(Prepared),
}
#[derive(Default)]
pub struct Updates {
    worker: Option<mpsc::Receiver<Result<Event>>>,
    status: String,
    error: bool,
    preview: bool,
    available: Option<Update>,
    prepared: Option<Prepared>,
    loaded_result: bool,
    startup_started: bool,
    startup_wait: Option<Instant>,
    startup_check: bool,
    prompt_open: bool,
    downloading: bool,
}
impl Updates {
    fn work(&mut self, ctx: &egui::Context, task: impl FnOnce() -> Result<Event> + Send + 'static) {
        let (tx, rx) = mpsc::channel();
        self.worker = Some(rx);
        self.error = false;
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(task());
            ctx.request_repaint();
        });
    }
    pub fn poll(&mut self, ctx: &egui::Context, home: &Path, startup_enabled: bool) {
        if !self.loaded_result {
            self.loaded_result = true;
            if let Some(path) = std::env::current_exe()
                .ok()
                .and_then(|p| p.parent().map(|p| p.join("frontend-update-result.json")))
            {
                if let Ok(bytes) = std::fs::read(path) {
                    if let Ok(result) = serde_json::from_slice::<serde_json::Value>(&bytes) {
                        self.error = result["ok"].as_bool() != Some(true);
                        self.status = result["message"]
                            .as_str()
                            .unwrap_or("Update status unavailable.")
                            .chars()
                            .take(1500)
                            .collect();
                    }
                }
            }
        }
        if let Some(worker) = &self.worker {
            match worker.try_recv() {
                Ok(result) => {
                    self.worker = None;
                    self.downloading = false;
                    match result {
                        Ok(Event::Checked(Check::Current))=>self.status="You're up to date.".into(),
                        Ok(Event::Checked(Check::NoRelease))=>self.status="No published release is available yet.".into(),
                        Ok(Event::Checked(Check::Available(update)))=> {self.status=format!("Version {} is available.",update.version);self.available=Some(update); self.prompt_open = self.startup_check;}
                        Ok(Event::HelperReady)=>self.status="GitHub helper installed. Choose Sign in to GitHub, then check for updates.".into(),
                        Ok(Event::Downloaded(prepared))=> {self.status=format!("Version {} passed verification and Defender. Ready to install.",prepared.version);self.prepared=Some(prepared);}
                        Err(error)=>{self.error=true;self.status=error;}
                    }
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.worker = None;
                    self.downloading = false;
                    self.error = true;
                    self.status = "Update task stopped. Please retry.".into();
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        if self.worker.is_some() {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
        if self.startup_due(startup_enabled, Instant::now()) {
            self.begin_check(ctx, home, true);
        } else if !self.startup_started {
            ctx.request_repaint_after(Duration::from_secs(2));
        }
    }

    fn startup_due(&mut self, enabled: bool, now: Instant) -> bool {
        if self.startup_started {
            return false;
        }
        if !enabled || self.worker.is_some() {
            self.startup_started = true;
            return false;
        }
        let since = *self.startup_wait.get_or_insert(now);
        if now.duration_since(since) < Duration::from_secs(2) {
            return false;
        }
        self.startup_started = true;
        true
    }

    fn begin_check(&mut self, ctx: &egui::Context, home: &Path, startup: bool) {
        self.startup_started = true;
        self.downloading = false;
        self.startup_check = startup;
        self.available = None;
        self.prepared = None;
        self.prompt_open = false;
        self.status = "Checking GitHub…".into();
        let home = home.to_owned();
        // Automatic checks offer stable releases only.
        let preview = !startup && self.preview;
        self.work(ctx, move || {
            updates::check(&home, preview).map(Event::Checked)
        });
    }

    fn begin_download(&mut self, ctx: &egui::Context, home: &Path, update: Update) {
        self.downloading = true;
        self.status = "Downloading, verifying and scanning the update…".into();
        let home = home.to_owned();
        self.work(ctx, move || {
            updates::prepare(&home, &update).map(Event::Downloaded)
        });
    }

    pub fn downloading(&self) -> bool {
        self.downloading && self.worker.is_some()
    }

    /// Open Settings on consent. That page releases owned input monitors before
    /// its explicit Download action invokes the existing update preflight.
    pub fn prompt(&mut self, ctx: &egui::Context, safe_to_prompt: bool) -> bool {
        if !self.prompt_open || !safe_to_prompt {
            return false;
        }
        let Some(update) = &self.available else {
            return false;
        };
        match update_prompt(ctx, &update.version, &update.url) {
            PromptAction::OpenSettings => {
                self.prompt_open = false;
                true
            }
            PromptAction::Dismiss => {
                self.prompt_open = false;
                false
            }
            PromptAction::None => false,
        }
    }

    fn install_prepared(&mut self, home: &Path) -> bool {
        let Some(prepared) = self.prepared.take() else {
            return false;
        };
        match updates::install(prepared, home) {
            Ok(()) => true,
            Err(error) => {
                self.error = true;
                self.status = error;
                false
            }
        }
    }

    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        home: &Path,
        safe_to_restart: bool,
        startup_enabled: &mut bool,
    ) -> bool {
        ui.heading("App updates");
        ui.visuals_mut().widgets.inactive.bg_stroke =
            egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(137, 155, 173));
        ui.label(format!("Installed version {}", updates::VERSION));
        ui.checkbox(
            startup_enabled,
            "Check for updates when MultiConsole starts",
        );
        let busy = self.worker.is_some();
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(!busy, egui::Button::new("Check for updates"))
                .clicked()
            {
                self.begin_check(ui.ctx(), home, false);
            }
            ui.add_enabled(
                !busy && self.available.is_none(),
                egui::Checkbox::new(&mut self.preview, "Include preview releases"),
            );
            ui.hyperlink_to("Releases", updates::RELEASES_URL);
        });
        if busy {
            ui.spinner();
            ui.ctx().request_repaint_after(Duration::from_millis(100));
        }
        if !self.status.is_empty() {
            ui.colored_label(
                if self.error {
                    egui::Color32::LIGHT_RED
                } else {
                    ui.visuals().text_color()
                },
                &self.status,
            );
        }
        if let Some(update) = self.available.clone() {
            ui.hyperlink_to("Release notes", &update.url);
            let portable = portable_install();
            if !portable {
                ui.small("Development build: use a portable Setup.exe installation for automatic updates.");
            }
            if !safe_to_restart {
                ui.small("Close games, leave lobbies, disconnect Wii Remotes and save edits before updating.");
            }
            if self.prepared.is_none()
                && ui
                    .add_enabled(
                        !busy && portable && safe_to_restart,
                        egui::Button::new("Download update"),
                    )
                    .clicked()
            {
                self.begin_download(ui.ctx(), home, update);
            }
        }
        if self.prepared.is_some() {
            ui.label("Installing restarts MultiConsole. Your games, saves and profiles are kept; the old version is backed up.");
            if !safe_to_restart {
                ui.small("Save your edits and close games, lobbies and imports before installing.");
            }
            let mut restart = false;
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(
                        safe_to_restart && !busy,
                        egui::Button::new("Install & restart"),
                    )
                    .clicked()
                {
                    restart = self.install_prepared(home);
                }
                if ui.button("Discard download").clicked() {
                    self.prepared = None;
                    self.status = "Download discarded. Your installation is unchanged.".into();
                }
            });
            if restart {
                return true;
            }
        }
        ui.collapsing("Private repository sign-in",|ui| {
            ui.label("Private releases require your own GitHub account and an accepted repository invitation.");
            ui.label("Install the official GitHub helper once, then sign in in the window it opens. Press Enter there if asked to open your browser.");
            ui.horizontal_wrapped(|ui| {
                if ui.add_enabled(!busy,egui::Button::new("Install GitHub helper")).clicked() {
                    self.status="Downloading and scanning GitHub's sign-in helper…".into();let home=home.to_owned();
                    self.work(ui.ctx(),move ||updates::install_helper(&home).map(|()|Event::HelperReady));
                }
                if ui.add_enabled(!busy,egui::Button::new("Sign in to GitHub")).clicked() {
                    match updates::sign_in(home) {Ok(())=>{self.error=false;self.status="Complete GitHub sign-in in the new window, then Check for updates.".into();},Err(error)=>{self.error=true;self.status=error;}}
                }
            });
            ui.small("GitHub CLI manages sign-in for your Windows account. Credentials are not included in your portable game folder.");
        });
        false
    }
}

#[derive(Debug, PartialEq, Eq)]
enum PromptAction {
    None,
    OpenSettings,
    Dismiss,
}

fn update_prompt(ctx: &egui::Context, version: &str, url: &str) -> PromptAction {
    let mut action = PromptAction::None;
    let modal = egui::Modal::new(egui::Id::new("startup_update_prompt")).show(ctx, |ui| {
        ui.set_width(400.0);
        ui.heading("Update available");
        ui.label(format!(
            "MultiConsole {version} is available. You're using {}.",
            updates::VERSION
        ));
        ui.hyperlink_to("What's new", url);
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if ui.button("Update…").clicked() {
                action = PromptAction::OpenSettings;
            }
            if ui.button("Not now").clicked() {
                action = PromptAction::Dismiss;
            }
        });
    });
    if modal.should_close() {
        action = PromptAction::Dismiss;
    }
    action
}

fn portable_install() -> bool {
    !cfg!(debug_assertions)
        && std::env::var_os("MULTICONSOLE_DEVELOPMENT").is_none()
        && std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|p| p.join("installed.json").is_file()))
            .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn update_prompt_requires_a_click_and_escape_dismisses() {
        let ctx = egui::Context::default();
        let mut action = PromptAction::None;
        let mut frame = |events| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(900.0, 640.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    action = update_prompt(ctx, "1.2.3", updates::RELEASES_URL);
                },
            )
        };
        let _ = frame(vec![]);
        let visible = frame(vec![]);
        let button = visible
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                egui::Shape::Text(text) if text.galley.job.text == "Update…" => {
                    Some(text.pos + text.galley.size() / 2.0)
                }
                _ => None,
            })
            .expect("update action visible");
        // A press alone does not accept; the release must still be over the action.
        let _ = frame(vec![
            egui::Event::PointerMoved(button),
            egui::Event::PointerButton {
                pos: button,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ]);
        let _ = frame(vec![egui::Event::PointerButton {
            pos: button,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        }]);
        assert_eq!(action, PromptAction::OpenSettings);
        let _ = ctx.run(
            egui::RawInput {
                events: vec![egui::Event::Key {
                    key: egui::Key::Escape,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }],
                ..Default::default()
            },
            |ctx| {
                action = update_prompt(ctx, "1.2.3", updates::RELEASES_URL);
            },
        );
        assert_eq!(action, PromptAction::Dismiss);
    }
    #[test]
    fn startup_check_waits_for_first_render_and_runs_only_once() {
        let mut state = Updates::default();
        let start = Instant::now();
        assert!(!state.startup_due(true, start));
        assert!(!state.startup_due(true, start + Duration::from_millis(500)));
        assert!(state.startup_due(true, start + Duration::from_secs(2)));
        assert!(!state.startup_due(true, start + Duration::from_secs(120)));
    }
    #[test]
    fn disabled_startup_and_manual_checks_do_not_start_a_second_worker() {
        let start = Instant::now();
        let mut disabled = Updates::default();
        assert!(!disabled.startup_due(false, start));
        assert!(!disabled.startup_due(true, start + Duration::from_secs(5)));
        let (tx, rx) = mpsc::channel();
        let mut checking = Updates {
            worker: Some(rx),
            ..Default::default()
        };
        assert!(!checking.startup_due(true, start));
        tx.send(Ok(Event::Checked(Check::Current))).unwrap();
        let home = tempfile::tempdir().unwrap();
        checking.poll(&egui::Context::default(), home.path(), true);
        assert!(checking.worker.is_none());
        assert!(!checking.prompt_open);
        assert!(!checking.startup_due(true, start + Duration::from_secs(10)));
    }
    #[test]
    fn offline_and_no_update_results_never_prompt_or_download() {
        let home = tempfile::tempdir().unwrap();
        for result in [
            Err("Offline".into()),
            Ok(Event::Checked(Check::Current)),
            Ok(Event::Checked(Check::NoRelease)),
        ] {
            let (tx, rx) = mpsc::channel();
            tx.send(result).unwrap();
            let mut state = Updates {
                worker: Some(rx),
                startup_started: true,
                startup_check: true,
                ..Default::default()
            };
            state.poll(&egui::Context::default(), home.path(), true);
            assert!(!state.prompt_open);
            assert!(state.available.is_none() && state.prepared.is_none());
            assert_eq!(std::fs::read_dir(home.path()).unwrap().count(), 0);
        }
    }
}
