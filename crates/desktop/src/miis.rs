use eframe::egui::{self, RichText};
use frontend_core::{miis, Game, Store};
use std::{path::PathBuf, sync::mpsc};

#[derive(Default)]
pub struct Miis {
    saved_controls: bool,
    loaded: bool,
    info: Option<miis::CollectionInfo>,
    separate: Vec<(Game, usize)>,
    receiver: Option<mpsc::Receiver<Work>>,
    message: Option<(String, bool)>,
    error: Option<String>,
    pending: Option<Action>,
    selected_backup: Option<PathBuf>,
}
struct Work {
    result: frontend_core::Result<()>,
    info: frontend_core::Result<miis::CollectionInfo>,
    separate: frontend_core::Result<Vec<(Game, usize)>>,
    success: &'static str,
}
#[derive(Clone)]
enum Action {
    Refresh,
    Download,
    Channel(PathBuf),
    Import(PathBuf),
    Export(PathBuf),
    Shared(Game),
    Recover(bool),
}
impl Miis {
    pub fn busy(&self) -> bool {
        self.receiver.is_some()
    }
    pub fn refresh(&mut self) {
        self.loaded = false;
    }
    pub fn editing(&self) -> bool {
        self.busy() || self.pending.is_some()
    }
    fn start(&mut self, action: Action, store: &Store, ctx: &egui::Context) {
        let home = store.home.clone();
        let games = store.library.games.clone();
        let ctx = ctx.clone();
        let (tx, rx) = mpsc::channel();
        self.receiver = Some(rx);
        self.message = None;
        std::thread::spawn(move || {
            let (result, success) = match action {
                Action::Refresh => (Ok(()), ""),
                Action::Download => (
                    frontend_core::console_install::install_mii_channel(
                        &home,
                        &frontend_core::ImportControl::default(),
                        |_| {},
                    ),
                    "Mii Channel installed.",
                ),
                Action::Channel(path) => (
                    miis::install_channel(&home, &path),
                    "Mii Channel installed.",
                ),
                Action::Import(path) => (
                    miis::import_collection(&home, &path),
                    "Mii collection imported. Your previous collection was backed up.",
                ),
                Action::Export(path) => (
                    miis::export_collection(&home, &path),
                    "Mii collection exported.",
                ),
                Action::Shared(game) => (
                    miis::use_shared_for_game(&home, &game),
                    "This game now uses your shared Miis. Its previous collection was backed up.",
                ),
                Action::Recover(use_game) => (
                    miis::resolve_session(&home, use_game),
                    "Mii collection recovered. Both previous files were backed up.",
                ),
            };
            let info = miis::inspect(&home);
            let separate = if info.is_ok() {
                miis::separate_collections(&home, &games)
            } else {
                Ok(Vec::new())
            };
            let _ = tx.send(Work {
                result,
                info,
                separate,
                success,
            });
            ctx.request_repaint();
        });
    }
    pub fn poll(&mut self) {
        let Some(receiver) = &self.receiver else {
            return;
        };
        let work = match receiver.try_recv() {
            Ok(work) => work,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => {
                self.receiver = None;
                self.message = Some(("Mii setup stopped. Try again.".into(), true));
                return;
            }
        };
        self.receiver = None;
        self.loaded = true;
        self.message = match work.result {
            Ok(()) if work.success.is_empty() => None,
            Ok(()) => Some((work.success.into(), false)),
            Err(e) => Some((e, true)),
        };
        self.error = None;
        match work.info {
            Ok(info) => self.info = Some(info),
            Err(e) => {
                self.info = None;
                self.error = Some(e);
            }
        }
        match work.separate {
            Ok(list) => self.separate = list,
            Err(e) => self.error = Some(e),
        }
    }
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        store: &Store,
        blocked: bool,
    ) -> Option<(Game, bool)> {
        if !self.loaded && !self.busy() && !blocked {
            self.start(Action::Refresh, store, ui.ctx());
        }
        let enabled = !blocked && !self.busy();
        let mut launch = None;
        ui.heading("Wii · Miis");
        ui.label("Create a Mii or bring over your existing collection.");
        ui.small("Your Miis are shared across Wii games on this PC. Online games use the host's collection.");
        ui.add_space(10.0);
        if blocked {
            ui.label("Close the game or multiplayer session to manage Miis.");
        }
        if self.busy() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Checking files and saving changes…");
            });
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(200));
        }
        if let Some((text, error)) = &self.message {
            ui.colored_label(
                if *error {
                    egui::Color32::LIGHT_YELLOW
                } else {
                    egui::Color32::LIGHT_GREEN
                },
                text,
            );
        }
        if let Some(error) = &self.error {
            ui.colored_label(egui::Color32::LIGHT_YELLOW, error);
        }
        let channel = self.info.as_ref().is_some_and(|i| i.channel);
        let profile = store.settings.profiles.iter().find(|p| p.system == "wii" && matches!(&p.backend, frontend_core::Backend::Libretro { core_path } if core_path.file_name().is_some_and(|n| n.to_string_lossy().starts_with("dolphin_libretro."))) && store.settings.readiness(p).is_ok());
        ui.horizontal_wrapped(|ui| {
            ui.label("Controls:");
            ui.selectable_value(&mut self.saved_controls, false, "Keyboard & mouse");
            ui.selectable_value(&mut self.saved_controls, true, "My Wii controls");
        });
        ui.small(if self.saved_controls {
            "Uses Player 1 from Controls → Wii."
        } else {
            "Point with the mouse. Click or press X to select; Z goes back."
        });
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(
                    enabled && channel && profile.is_some(),
                    egui::Button::new("Create or edit Miis"),
                )
                .clicked()
            {
                match miis::channel_game(&store.home, &profile.unwrap().id) {
                    Ok(game) => launch = Some((game, !self.saved_controls)),
                    Err(e) => self.message = Some((e, true)),
                }
            }
            if ui
                .add_enabled(enabled, egui::Button::new("Import collection…"))
                .clicked()
            {
                if let Some(path) = rfd::FileDialog::new()
                    .set_title("Import Wii Miis — RFL_DB.dat")
                    .add_filter("Wii Mii collection", &["dat"])
                    .pick_file()
                {
                    self.pending = Some(Action::Import(path));
                }
            }
            if ui
                .add_enabled(enabled, egui::Button::new("Refresh"))
                .clicked()
            {
                self.start(Action::Refresh, store, ui.ctx());
            }
        });
        if profile.is_none() {
            ui.small("Install Wii from Consoles to open the Mii Channel.");
        }
        egui::ScrollArea::vertical().id_salt("miis_content").show(ui, |ui| {
            if !channel {
                egui::Frame::group(ui.style()).show(ui, |ui| {
                    ui.strong("Set up Mii Channel");
                    ui.label("Mii Channel is included with the Wii module. Add it here if Wii is already installed.");
                    if ui.add_enabled(enabled && profile.is_some(), egui::Button::new("Install Mii Channel")).clicked() { self.start(Action::Download, store, ui.ctx()); }
                    if ui.add_enabled(enabled, egui::Button::new("Import Mii Channel…")).clicked() {
                        if let Some(path) = rfd::FileDialog::new().add_filter("Mii Channel WAD", &["wad"]).pick_file() { self.start(Action::Channel(path), store, ui.ctx()); }
                    }
                    ui.small("Files are verified and scanned with Windows Defender before installation.");
                    ui.hyperlink_to("Mii Channel setup guide", "https://wiki.dolphin-emu.org/index.php?title=Mii_Channel");
                });
            }
            ui.separator();
            if let Some(info) = &self.info {
                ui.strong(format!("Your collection · {} {}", info.names.len(), if info.names.len() == 1 {"Mii"} else {"Miis"}));
                if info.names.is_empty() { ui.label("No Miis yet. Create one in the Mii Channel or import RFL_DB.dat."); }
                ui.horizontal_wrapped(|ui| {
                    for name in &info.names { egui::Frame::group(ui.style()).show(ui, |ui| { ui.label(name); }); }
                });
            }
            if !self.separate.is_empty() {
                ui.add_space(10.0); ui.strong("Collections found in games");
                ui.small("Choose a collection to share. Replaced collections are backed up; game progress stays separate.");
                for (game, count) in self.separate.clone() {
                    egui::Frame::group(ui.style()).show(ui, |ui| {
                        ui.label(format!("{} · {count} Miis", game.title));
                        ui.horizontal_wrapped(|ui| {
                            if ui.add_enabled(enabled, egui::Button::new("Use this collection")).clicked() { self.pending = Some(Action::Import(miis::game_database(&store.home, &game))); }
                            if ui.add_enabled(enabled && self.info.as_ref().is_some_and(|i| !i.names.is_empty()), egui::Button::new("Use shared Miis for this game")).clicked() { self.pending = Some(Action::Shared(game)); }
                        });
                    });
                }
            }
            ui.add_space(10.0);
            ui.collapsing("Import, export and backups", |ui| {
                ui.label("A Wii or Dolphin Mii collection is named RFL_DB.dat, inside Wii/shared2/menu/FaceLib.");
                ui.small("Imports replace the collection and preserve Mii identities. Some imported Miis may only be editable on their original Wii.");
                if ui.add_enabled(enabled && self.info.as_ref().is_some_and(|i| !i.names.is_empty()), egui::Button::new("Export collection…")).clicked() {
                    if let Some(path) = rfd::FileDialog::new().set_file_name("RFL_DB.dat").add_filter("Wii Mii collection", &["dat"]).save_file() { self.start(Action::Export(path), store, ui.ctx()); }
                }
                if channel && ui.add_enabled(enabled, egui::Button::new("Replace Mii Channel…")).clicked() {
                    if let Some(path) = rfd::FileDialog::new().add_filter("Mii Channel WAD", &["wad"]).pick_file() { self.start(Action::Channel(path), store, ui.ctx()); }
                }
                let backups = self.info.as_ref().map(|i| i.backups.clone()).unwrap_or_default();
                if backups.is_empty() { ui.small("Backups appear here when a collection is replaced."); }
                else {
                    egui::ComboBox::from_id_salt("mii_backup").selected_text(self.selected_backup.as_ref().and_then(|p| backups.iter().position(|b| b == p)).map(|i| format!("Backup {}{}", i + 1, if i == 0 { " · newest" } else { "" })).unwrap_or("Choose a backup".into())).show_ui(ui, |ui| {
                        for (i, path) in backups.iter().enumerate() { ui.selectable_value(&mut self.selected_backup, Some(path.clone()), format!("Backup {}{}", i + 1, if i == 0 { " · newest" } else { "" })); }
                    });
                    if ui.add_enabled(enabled && self.selected_backup.is_some(), egui::Button::new("Restore backup…")).clicked() { self.pending = self.selected_backup.clone().map(Action::Import); }
                }
                if self.error.is_some() {
                    ui.separator(); ui.label("If a finished session couldn't sync, choose which collection to keep. Both files will be backed up.");
                    ui.horizontal_wrapped(|ui| {
                        for (use_game, label) in [(true, "Keep last game's Miis…"), (false, "Keep shared Miis…")] {
                            if ui.add_enabled(enabled, egui::Button::new(label)).clicked() { self.pending = Some(Action::Recover(use_game)); }
                        }
                    });
                }
            });
        });
        if let Some(action) = self.pending.clone() {
            egui::Window::new("Change Mii collection?")
                .collapsible(false)
                .resizable(false)
                .show(ui.ctx(), |ui| {
                    ui.label("The current collection will be backed up before it is replaced.");
                    if let Action::Shared(game) = &action {
                        ui.label(format!("Applies to: {}", game.title));
                    }
                    if let Action::Import(path) = &action {
                        ui.label(path.file_name().unwrap_or_default().to_string_lossy());
                    }
                    ui.horizontal(|ui| {
                        if ui
                            .add_enabled(
                                enabled,
                                egui::Button::new(RichText::new("Continue").strong()),
                            )
                            .clicked()
                        {
                            self.pending = None;
                            self.start(action, store, ui.ctx());
                        }
                        if ui.button("Cancel").clicked() {
                            self.pending = None;
                        }
                    });
                });
        }
        launch
    }
}
