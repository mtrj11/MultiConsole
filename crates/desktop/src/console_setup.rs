use eframe::egui::{self, RichText};
use frontend_core::{console_install, ImportControl, Store};
use std::{
    collections::BTreeSet,
    sync::{mpsc, Arc, Mutex},
};

#[derive(Default)]
pub struct Setup {
    pub open_miis: bool,
    pub use_wii_module: bool,
    selected: BTreeSet<String>,
    pub filter: String,
    receiver: Option<mpsc::Receiver<frontend_core::Result<Vec<String>>>>,
    progress: Arc<Mutex<String>>,
    control: ImportControl,
    message: Option<(String, bool)>,
    disk_download: Option<mpsc::Receiver<frontend_core::Result<std::path::PathBuf>>>,
    downloaded_disk: Option<std::path::PathBuf>,
}
impl Setup {
    pub fn cancel(&self) {
        self.control.cancel();
    }
    pub fn busy(&self) -> bool {
        self.receiver.is_some() || self.disk_download.is_some()
    }
    pub fn poll(&mut self, store: &mut Store) {
        if let Some(receiver) = &self.disk_download {
            match receiver.try_recv() {
                Ok(Ok(path)) => {
                    self.message = Some(("Starter disk ready. In xemu, select this file under System → Settings → Hard Disk.".into(), false));
                    self.downloaded_disk = Some(path);
                    self.disk_download = None;
                }
                Ok(Err(error)) => {
                    self.message = Some((error, true));
                    self.disk_download = None;
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.message = Some(("Disk download stopped. Retry to continue.".into(), true));
                    self.disk_download = None;
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        let Some(receiver) = &self.receiver else {
            return;
        };
        let result = match receiver.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => {
                Err("Console installation stopped. Retry to continue.".into())
            }
        };
        self.receiver = None;
        let result = result.and_then(|systems| {
            let settings = console_install::configured(&store.home, &store.settings, &systems)?;
            store.commit_settings(settings)?;
            for system in systems {
                self.selected.remove(&system);
            }
            Ok(())
        });
        self.message = Some(match result {
            Ok(()) => (
                "Emulators installed. Check any remaining BIOS or firmware steps below.".into(),
                false,
            ),
            Err(error) => (error, true),
        });
    }
    pub fn show(&mut self, ui: &mut egui::Ui, store: &Store, blocked: bool) {
        ui.label("Install only the consoles you want to play on this PC. You can add more later.");
        ui.small("To join a friend, open Multiplayer and choose Join game.");
        ui.horizontal_wrapped(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.filter)
                    .hint_text("Find a console…")
                    .desired_width(210.0),
            );
            if !self.filter.is_empty() && ui.small_button("Clear").clicked() {
                self.filter.clear();
            }
            if ui
                .add_enabled(
                    !self.busy() && !blocked && !self.selected.is_empty(),
                    egui::Button::new(format!(
                        "Install / update selected ({})",
                        self.selected.len()
                    )),
                )
                .clicked()
            {
                let systems: Vec<_> = self.selected.iter().cloned().collect();
                let home = store.home.clone();
                let firmware = store.settings.firmware_dir.clone();
                let (sender, receiver) = mpsc::channel();
                self.receiver = Some(receiver);
                self.control = ImportControl::default();
                self.message = None;
                let control = self.control.clone();
                let progress = Arc::clone(&self.progress);
                let ctx = ui.ctx().clone();
                std::thread::spawn(move || {
                    let result =
                        console_install::install(&home, &firmware, &systems, &control, |message| {
                            if let Ok(mut text) = progress.lock() {
                                *text = message.into();
                            }
                            ctx.request_repaint();
                        })
                        .map(|_| systems);
                    let _ = sender.send(result);
                    ctx.request_repaint();
                });
            }
            if self.busy() {
                ui.spinner();
                if ui.button("Cancel").clicked() {
                    self.control.cancel();
                    self.message = Some((
                        "Cancelling after the current verification or Windows setup step finishes…"
                            .into(),
                        false,
                    ));
                }
            }
        });
        if self.busy() {
            ui.label(self.progress.lock().map(|p| p.clone()).unwrap_or_default());
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(200));
        }
        if let Some((message, error)) = &self.message {
            ui.colored_label(
                if *error {
                    egui::Color32::LIGHT_YELLOW
                } else {
                    egui::Color32::LIGHT_GREEN
                },
                message,
            );
        }
        if let Some(path) = &self.downloaded_disk {
            ui.horizontal_wrapped(|ui| {
                ui.label(path.display().to_string());
                if ui.small_button("Copy path").clicked() {
                    ui.ctx().copy_text(path.display().to_string());
                }
            });
        }
        if blocked {
            ui.small("Close the game or multiplayer session before installing consoles.");
        }
        let search = self.filter.trim().to_lowercase();
        let width = ui.available_width();
        let columns = if width >= 560.0 { 2 } else { 1 };
        let card_width =
            (width - (columns - 1) as f32 * ui.spacing().item_spacing.x) / columns as f32 - 18.0;
        let consoles: Vec<_> = console_install::catalog()
            .consoles
            .iter()
            .filter(|console| {
                search.is_empty()
                    || frontend_core::system_name(&console.system)
                        .to_lowercase()
                        .contains(&search)
            })
            .collect();
        if consoles.is_empty() {
            ui.label("No matching consoles.");
        }
        egui::ScrollArea::vertical().id_salt("console_install_cards").auto_shrink([false, false]).show(ui, |ui| {
        egui::Grid::new("console_install_grid").num_columns(columns).spacing([8.0, 8.0]).show(ui, |ui| {
        for (index, console) in consoles.iter().enumerate() {
            let title = frontend_core::system_name(&console.system);
            if !search.is_empty() && !title.to_lowercase().contains(&search) {
                continue;
            }
            ui.push_id(&console.system, |ui| {
                egui::Frame::group(ui.style()).show(ui, |ui| {
                  ui.vertical(|ui| {
                    ui.set_width(card_width);
                    let profile = store.settings.profiles.iter().find(|p| p.system == console.system);
                    let ready = profile.is_some_and(|p| store.settings.readiness(p).is_ok());
                    let current = console_install::current(&store.home, &console.system);
                    ui.horizontal_wrapped(|ui| {
                        let mut checked = self.selected.contains(&console.system);
                        if ui.add_enabled((!ready || !current) && !self.busy(), egui::Checkbox::new(&mut checked, RichText::new(title).strong())).changed() {
                            if checked { self.selected.insert(console.system.clone()); } else { self.selected.remove(&console.system); }
                        }
                        ui.label(if ready && current { "Installed" } else if ready { "Module update available" } else { "Not installed" });
                    });
                    ui.small(&console.requirement);
                    if let Some(preset) = frontend_core::core_presets().iter().find(|p| p.system == console.system) {
                        ui.hyperlink_to("Setup guide", &preset.docs);
                    }
                    if console.system == "ps3" {
                        ui.hyperlink_to("Official PS3 firmware", "https://www.playstation.com/en-us/support/hardware/ps3/system-software/");
                    }
                    if console.system == "wii" && ui.button("Miis…").clicked() { self.open_miis = true; }
                    if console.system == "wii" && console_install::use_installed_wii(&store.home, &store.settings)
                        .is_ok_and(|s| s.profiles != store.settings.profiles)
                        && ui.add_enabled(!blocked && !self.busy(), egui::Button::new("Use installed Wii module")).clicked() {
                        self.use_wii_module = true;
                    }
                    if console.system == "xbox" && ui.add_enabled(!self.busy() && !blocked, egui::Button::new("Download starter disk")).clicked() {
                            let home = store.home.clone();
                            let (sender, receiver) = mpsc::channel();
                            self.disk_download = Some(receiver);
                            self.control = ImportControl::default();
                            let control = self.control.clone();
                            if let Ok(mut text) = self.progress.lock() { *text = "Downloading Xbox starter disk…".into(); }
                            let ctx = ui.ctx().clone();
                            std::thread::spawn(move || {
                                let _ = sender.send(console_install::xbox_starter_disk(&home, &control));
                                ctx.request_repaint();
                            });
                    }
                  });
                });
            });
            if (index + 1) % columns == 0 { ui.end_row(); }
        }
        });
        });
    }
}
