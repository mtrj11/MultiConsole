use eframe::egui;
use frontend_core::{
    updates::{self, Check, Prepared, Update},
    Result,
};
use std::{path::Path, sync::mpsc, time::Duration};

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
    pub fn show(&mut self, ui: &mut egui::Ui, home: &Path, safe_to_restart: bool) -> bool {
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
                    match result {
                        Ok(Event::Checked(Check::Current))=>self.status="You're up to date.".into(),
                        Ok(Event::Checked(Check::NoRelease))=>self.status="No published release is available yet.".into(),
                        Ok(Event::Checked(Check::Available(update)))=> {self.status=format!("Version {} is available.",update.version);self.available=Some(update);}
                        Ok(Event::HelperReady)=>self.status="GitHub helper installed. Choose Sign in to GitHub, then check for updates.".into(),
                        Ok(Event::Downloaded(prepared))=> {self.status=format!("Version {} passed verification and Defender. Ready to install.",prepared.version);self.prepared=Some(prepared);}
                        Err(error)=>{self.error=true;self.status=error;}
                    }
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.worker = None;
                    self.error = true;
                    self.status = "Update task stopped. Please retry.".into();
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        ui.heading("App updates");
        ui.visuals_mut().widgets.inactive.bg_stroke =
            egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(137, 155, 173));
        ui.label(format!("Installed version {}", updates::VERSION));
        let busy = self.worker.is_some();
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(!busy, egui::Button::new("Check for updates"))
                .clicked()
            {
                self.available = None;
                self.prepared = None;
                self.status = "Checking GitHub…".into();
                let home = home.to_owned();
                let preview = self.preview;
                self.work(ui.ctx(), move || {
                    updates::check(&home, preview).map(Event::Checked)
                });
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
            let portable = std::env::current_exe()
                .ok()
                .and_then(|p| p.parent().map(|p| p.join("installed.json").is_file()))
                .unwrap_or(false);
            if !portable {
                ui.small("Development build: use a portable Setup.exe installation for automatic updates.");
            }
            if self.prepared.is_none()
                && ui
                    .add_enabled(!busy && portable, egui::Button::new("Download update"))
                    .clicked()
            {
                self.status = "Downloading, verifying and scanning the update…".into();
                let home = home.to_owned();
                self.work(ui.ctx(), move || {
                    updates::prepare(&home, &update).map(Event::Downloaded)
                });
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
                    if let Some(prepared) = self.prepared.take() {
                        match updates::install(prepared, home) {
                            Ok(()) => restart = true,
                            Err(error) => {
                                self.error = true;
                                self.status = error;
                            }
                        }
                    }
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
            ui.label("While testing, updates require your own GitHub account and an accepted invitation to this repository.");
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
