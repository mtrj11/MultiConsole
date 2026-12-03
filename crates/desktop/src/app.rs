use eframe::egui::{self, Color32, RichText, Stroke, Vec2};
use frontend_core::{
    Backend, Collection, CoreProfile, Game, ImportResult, LaunchPlan, Session, Store,
};
use std::{
    path::PathBuf,
    sync::{mpsc, Arc, Mutex},
    time::Duration,
};

enum ImportWork {
    Manual(ImportResult),
    Zip(frontend_core::PreparedArchiveImport),
}

const BG: Color32 = Color32::from_rgb(16, 20, 27);
const PANEL: Color32 = Color32::from_rgb(23, 29, 38);
const CARD: Color32 = Color32::from_rgb(29, 37, 48);
const MUTED: Color32 = Color32::from_rgb(150, 164, 182);
const ACCENT: Color32 = Color32::from_rgb(117, 226, 182);
const TEXT: Color32 = Color32::from_rgb(235, 241, 248);

#[derive(Clone, Copy, PartialEq)]
enum Page {
    Library,
    Profiles,
    Settings,
    Controllers,
    LanPlay,
    Miis,
}

struct ProfileEditor {
    original_id: Option<String>,
    id: String,
    system: String,
    name: String,
    extensions: String,
    standalone: bool,
    path: String,
    args: String,
}
impl ProfileEditor {
    fn new(profile: Option<&CoreProfile>) -> Self {
        match profile {
            Some(profile) => {
                let (standalone, path, args) = match &profile.backend {
                    Backend::Libretro { core_path } => {
                        (false, core_path.display().to_string(), String::new())
                    }
                    Backend::Standalone { executable, args } => {
                        (true, executable.display().to_string(), args.join("\n"))
                    }
                };
                Self {
                    original_id: Some(profile.id.clone()),
                    id: profile.id.clone(),
                    system: profile.system.clone(),
                    name: profile.name.clone(),
                    extensions: profile.extensions.join(", "),
                    standalone,
                    path,
                    args,
                }
            }
            None => Self {
                original_id: None,
                id: String::new(),
                system: "gba".into(),
                name: String::new(),
                extensions: "gba".into(),
                standalone: false,
                path: String::new(),
                args: "{rom}".into(),
            },
        }
    }
    fn profile(&self) -> CoreProfile {
        CoreProfile {
            id: self.id.trim().into(),
            system: self.system.clone(),
            name: self.name.trim().into(),
            extensions: self
                .extensions
                .split(',')
                .map(|s| s.trim().to_lowercase())
                .collect(),
            backend: if self.standalone {
                Backend::Standalone {
                    executable: self.path.trim().into(),
                    args: self
                        .args
                        .lines()
                        .filter(|s| !s.is_empty())
                        .map(String::from)
                        .collect(),
                }
            } else {
                Backend::Libretro {
                    core_path: self.path.trim().into(),
                }
            },
        }
    }
}

pub struct App {
    store: Option<Store>,
    startup_error: Option<String>,
    page: Page,
    collection: Collection,
    system_filter: Option<String>,
    search: String,
    selected: Option<String>,
    import_profile: String,
    archive_profile: Option<String>,
    import_open: bool,
    importing: Option<mpsc::Receiver<frontend_core::Result<ImportWork>>>,
    import_progress: Arc<Mutex<String>>,
    import_control: frontend_core::ImportControl,
    import_is_archive: bool,
    close_after_import: bool,
    session: Option<Session>,
    session_system: Option<String>,
    session_passthrough: bool,
    notice: Option<(String, bool)>,
    editor: Option<ProfileEditor>,
    runtime_path: String,
    firmware_path: String,
    fullscreen: bool,
    graphics: frontend_core::GraphicsSettings,
    display_height: Option<u32>,
    wii_controls: frontend_core::WiiControls,
    keyboard_controls: frontend_core::KeyboardControls,
    console_controls: frontend_core::control_profiles::Controls,
    controls_console: String,
    controls_editor: crate::control_profiles::Editor,
    wii_guide: crate::controller_guide::Guide,
    remote_test_page: bool,
    remote_tools: crate::remote_tools::RemoteTools,
    lan_play: crate::lan_play::LanPlay,
    multiplayer_mode: crate::local_play::Mode,
    local_play: crate::local_play::LocalPlay,
    native_controls: crate::native_controls::Manager,
    return_to_multiplayer: bool,
    return_to_library: bool,
    updates: crate::updates::Updates,
    console_setup: crate::console_setup::Setup,
    miis: crate::miis::Miis,
    log: Option<(String, String)>,
    last_log: Option<PathBuf>,
    thumbnails: crate::thumbnails::Thumbnails,
    artwork: crate::artwork::Artwork,
}

fn surface() -> egui::Frame {
    egui::Frame::new()
        .fill(CARD)
        .corner_radius(12)
        .inner_margin(18)
        .stroke(Stroke::new(1.0_f32, Color32::from_rgb(42, 52, 66)))
}
fn primary(label: &str) -> egui::Button<'_> {
    egui::Button::new(RichText::new(label).color(BG).strong())
        .fill(ACCENT)
        .min_size(Vec2::new(110.0, 36.0))
        .corner_radius(7)
}
fn section(ui: &mut egui::Ui, title: &str, subtitle: &str) {
    ui.label(RichText::new(title).size(30.0).strong().color(TEXT));
    ui.add_space(5.0);
    ui.label(RichText::new(subtitle).color(MUTED));
    ui.add_space(24.0);
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let mut style = (*cc.egui_ctx.style()).clone();
        style.visuals = egui::Visuals::dark();
        style.visuals.panel_fill = BG;
        style.visuals.window_fill = PANEL;
        style.visuals.extreme_bg_color = Color32::from_rgb(12, 16, 23);
        style.visuals.override_text_color = Some(TEXT);
        style.visuals.selection.bg_fill = Color32::from_rgb(38, 85, 72);
        style.visuals.widgets.inactive.bg_fill = CARD;
        style.visuals.widgets.hovered.bg_fill = Color32::from_rgb(46, 59, 74);
        style.spacing.item_spacing = Vec2::new(10.0, 10.0);
        style.spacing.button_padding = Vec2::new(12.0, 8.0);
        style
            .text_styles
            .insert(egui::TextStyle::Body, egui::FontId::proportional(15.0));
        style
            .text_styles
            .insert(egui::TextStyle::Button, egui::FontId::proportional(14.0));
        style
            .text_styles
            .insert(egui::TextStyle::Small, egui::FontId::proportional(12.0));
        cc.egui_ctx.set_style(style);
        let (store, startup_error) = match Store::open(&frontend_core::default_home()) {
            Ok(store) => (Some(store), None),
            Err(error) => (None, Some(error)),
        };
        let runtime_path = store
            .as_ref()
            .map(|s| s.settings.retroarch.display().to_string())
            .unwrap_or_default();
        let firmware_path = store
            .as_ref()
            .map(|s| s.settings.firmware_dir.display().to_string())
            .unwrap_or_default();
        let fullscreen = store.as_ref().is_some_and(|s| s.settings.fullscreen);
        let import_profile = store
            .as_ref()
            .and_then(|s| {
                s.settings
                    .profiles
                    .iter()
                    .find(|p| frontend_core::supported_system(&p.system))
            })
            .map(|p| p.id.clone())
            .unwrap_or_default();
        Self {
            miis: crate::miis::Miis::default(),
            console_controls: store
                .as_ref()
                .map(|s| s.settings.console_controls.clone())
                .unwrap_or_default(),
            controls_console: "n64".into(),
            controls_editor: crate::control_profiles::Editor::default(),
            wii_guide: crate::controller_guide::Guide::default(),
            graphics: store
                .as_ref()
                .map(|s| s.settings.graphics.clone())
                .unwrap_or_default(),
            display_height: None,
            keyboard_controls: store
                .as_ref()
                .map(|s| s.settings.keyboard_controls.clone())
                .unwrap_or_default(),
            wii_controls: store
                .as_ref()
                .map(|s| s.settings.wii_controls.clone())
                .unwrap_or_default(),
            store,
            startup_error,
            page: Page::Library,
            collection: Collection::All,
            system_filter: None,
            search: String::new(),
            selected: None,
            import_profile,
            archive_profile: None,
            import_open: false,
            importing: None,
            import_progress: Arc::new(Mutex::new(String::new())),
            import_control: frontend_core::ImportControl::default(),
            import_is_archive: false,
            close_after_import: false,
            session: None,
            session_system: None,
            session_passthrough: false,
            notice: None,
            editor: None,
            runtime_path,
            firmware_path,
            fullscreen,
            log: None,
            last_log: None,
            thumbnails: crate::thumbnails::Thumbnails::default(),
            artwork: crate::artwork::Artwork::default(),
            remote_test_page: false,
            remote_tools: crate::remote_tools::RemoteTools::default(),
            lan_play: crate::lan_play::LanPlay::default(),
            multiplayer_mode: crate::local_play::Mode::Local,
            local_play: crate::local_play::LocalPlay::default(),
            native_controls: crate::native_controls::Manager::default(),
            return_to_multiplayer: false,
            return_to_library: false,
            updates: crate::updates::Updates::default(),
            console_setup: crate::console_setup::Setup::default(),
        }
    }

    fn notify(&mut self, result: frontend_core::Result<()>, success: &str) {
        self.notice = Some(match result {
            Ok(()) => (success.into(), false),
            Err(error) => (error, true),
        });
    }

    fn poll(&mut self, ctx: &egui::Context) {
        self.miis.poll();
        if let Some(store) = &mut self.store {
            let old_runtime = store.settings.retroarch.clone();
            self.console_setup.poll(store);
            self.updates
                .poll(ctx, &store.home, store.settings.check_updates_on_startup);
            // Preserve a user's draft, but don't let the old path undo an install.
            if std::path::Path::new(self.runtime_path.trim()) == old_runtime {
                self.runtime_path = store.settings.retroarch.display().to_string();
            }
        }
        self.remote_tools.poll();
        if let Some(receiver) = &self.importing {
            match receiver.try_recv() {
                Ok(result) => {
                    self.importing = None;
                    match result {
                        Ok(result) => {
                            if let Some(store) = &mut self.store {
                                let automatic = matches!(&result, ImportWork::Zip(_));
                                let previous_ids: std::collections::HashSet<_> =
                                    store.library.games.iter().map(|g| g.id.clone()).collect();
                                let saved = match result {
                                    ImportWork::Zip(prepared) => prepared.commit(store),
                                    ImportWork::Manual(result) => store.commit_import(result),
                                };
                                self.notice = Some(match saved {
                                    Ok((count, warnings)) => {
                                        if count > 0 && store.settings.artwork_after_import {
                                            let added = store.library.games.iter().filter(|g| !previous_ids.contains(&g.id)).cloned().collect();
                                            self.artwork.enqueue(&store.home, added, ctx);
                                        }
                                        if automatic {
                                            self.page = Page::Library;
                                            self.system_filter = None;
                                            self.collection = Collection::All;
                                            self.search.clear();
                                        }
                                        let outcome = if count == 0 { "No new games added.".to_string() } else { format!("Added {count} games.") };
                                        let scan = if automatic { " Defender scans passed; originals were kept." } else { "" };
                                        (format!("{outcome}{scan}\n{}", warnings.join("\n")), false)
                                    },
                                    Err(error) => (format!("Import could not be saved: {error}. Your existing library is unchanged."), true),
                                });
                            }
                        }
                        Err(error) => self.notice = Some((error, true)),
                    }
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.importing = None;
                    self.notice = Some(("The import worker stopped unexpectedly. Your existing library is unchanged.".into(), true));
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        if let Some(session) = &mut self.session {
            match session.poll() {
                Ok(Some(status)) => {
                    self.miis.refresh();
                    let message = if status.success() {
                        format!(
                            "{} closed. Your session log is available below.",
                            session.title
                        )
                    } else {
                        format!(
                            "{} exited with {status}. Open the session log for details.",
                            session.title
                        )
                    };
                    self.last_log = Some(session.log_path.clone());
                    self.notice = Some((message, !status.success()));
                    self.session = None;
                    self.session_system = None;
                    self.session_passthrough = false;
                }
                Err(error) => {
                    self.miis.refresh();
                    self.last_log = Some(session.log_path.clone());
                    self.notice = Some((error, true));
                    self.session = None;
                    self.session_system = None;
                    self.session_passthrough = false;
                }
                Ok(None) => {}
            }
        }
    }

    fn import(&mut self, paths: Vec<PathBuf>, ctx: &egui::Context) {
        if self.importing.is_some() {
            return;
        }
        let Some(profile) = self
            .store
            .as_ref()
            .and_then(|s| {
                s.settings
                    .profiles
                    .iter()
                    .find(|p| p.id == self.import_profile)
            })
            .cloned()
        else {
            self.notice = Some((
                "Add or choose an emulator before importing games.".into(),
                true,
            ));
            return;
        };
        let (sender, receiver) = mpsc::channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ =
                sender.send(frontend_core::import_paths(&paths, &profile).map(ImportWork::Manual));
            ctx.request_repaint();
        });
        self.importing = Some(receiver);
        self.import_is_archive = false;
        if let Ok(mut progress) = self.import_progress.lock() {
            *progress = "Scanning your game files…".into();
        }
        self.import_open = false;
    }

    fn import_archives(&mut self, paths: Vec<PathBuf>, ctx: &egui::Context) {
        if self.importing.is_some() {
            self.notice = Some((
                "An import is already running. Drop these files again when it finishes.".into(),
                true,
            ));
            return;
        }
        let Some(store) = &self.store else {
            return;
        };
        let home = store.home.clone();
        let profiles = store.settings.profiles.clone();
        let selected = self
            .archive_profile
            .as_ref()
            .and_then(|id| profiles.iter().find(|p| &p.id == id))
            .cloned();
        let progress = Arc::clone(&self.import_progress);
        self.import_control = frontend_core::ImportControl::default();
        let control = self.import_control.clone();
        if let Ok(mut text) = progress.lock() {
            *text = "Preparing game import…".into();
        }
        let (sender, receiver) = mpsc::channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let result = frontend_core::prepare_game_files(
                &paths,
                &home,
                &profiles,
                selected.as_ref(),
                |message| {
                    if let Ok(mut text) = progress.lock() {
                        *text = message.into();
                    }
                    ctx.request_repaint();
                },
                control,
            );
            let _ = sender.send(result.map(ImportWork::Zip));
            ctx.request_repaint();
        });
        self.importing = Some(receiver);
        self.import_is_archive = true;
        self.import_open = false;
        self.notice = None;
    }

    fn launch(&mut self, game: Game) {
        self.launch_mode(game, false);
    }

    fn launch_mode(&mut self, game: Game, lan: bool) {
        self.launch_config(game, lan, None);
    }

    fn launch_config(
        &mut self,
        game: Game,
        lan: bool,
        settings_override: Option<frontend_core::Settings>,
    ) {
        if self.console_setup.busy() || self.miis.busy() {
            self.notice = Some((
                "Wait for console setup to finish, or cancel it, before playing.".into(),
                true,
            ));
            return;
        }
        if !lan && self.lan_play.busy() {
            self.notice = Some((
                "Leave or close the multiplayer session before starting another game.".into(),
                true,
            ));
            return;
        }
        self.native_controls.poll();
        if self.native_controls.is_running() {
            self.notice = Some((
                "Close the emulator setup window before starting a game.".into(),
                true,
            ));
            return;
        }
        if self.session.is_some() {
            return;
        }
        self.controls_editor.stop_test();
        self.local_play.stop_test();
        let Some(store) = &mut self.store else {
            return;
        };
        let effective_settings = settings_override.unwrap_or_else(|| store.settings.clone());
        let settings = &effective_settings;
        let passthrough = game.system == "wii"
            && settings.wii_controls.enabled
            && settings.wii_controls.bluetooth_passthrough
            && settings.profiles.iter().any(|profile| profile.id == game.profile_id &&
                matches!(&profile.backend, Backend::Libretro { core_path } if core_path.file_name().is_some_and(|name| name.to_string_lossy().starts_with("dolphin_libretro."))));
        let active_wii = (game.system == "wii" && settings.profiles.iter().any(|profile| profile.id == game.profile_id &&
            matches!(&profile.backend, Backend::Libretro { core_path } if core_path.file_name().is_some_and(|name| name.to_string_lossy().starts_with("dolphin_libretro.")))))
            .then(|| settings.wii_controls.clone());
        if game.system == "wii" {
            self.remote_tools.stop();
            if !lan {
                self.lan_play.release_wii_for_local_game();
            }
        }
        let result = (|| {
            let profile = settings
                .profiles
                .iter()
                .find(|p| p.id == game.profile_id)
                .ok_or(
                    "This game's emulator is missing. Choose another emulator in the game details.",
                )?;
            let mut plan = if lan {
                frontend_core::remote_play::prepare_game_for_lobby(
                    &store.home,
                    settings,
                    profile,
                    &game,
                    self.display_height,
                    &self.lan_play.options,
                )?
            } else {
                LaunchPlan::prepare_with_display(
                    &store.home,
                    settings,
                    profile,
                    &game,
                    self.display_height,
                )?
            };
            if lan {
                if let Some(token) = self.lan_play.room_token() {
                    plan.game_input_token = Some(token);
                }
            }
            let session = plan.spawn(game.title.clone())?;
            if let Some(entry) = store.library.games.iter_mut().find(|g| g.id == game.id) {
                entry.last_played = Some(frontend_core::now_seconds());
            }
            let saved = store.save_library();
            Ok((session, saved, plan.graphics_note))
        })();
        match result {
            Ok((session, saved, graphics_note)) => {
                let mii_warning = session.warning.clone();
                self.session = Some(session);
                self.session_system = Some(game.system.clone());
                self.session_passthrough = passthrough;
                self.remote_tools.set_active_setup(active_wii);
                let mut message =
                    "Game opened. Close its window normally to save and return.".to_owned();
                if passthrough {
                    message.push_str(" Bluetooth passthrough: focus the game, tap F12, then press the remote's red SYNC button. F11 + F1 opens the emulator menu.");
                }
                if let Some(note) = graphics_note {
                    message.push_str(&format!(" {note}"));
                }
                self.notify(saved, &message);
                if let Some(warning) = mii_warning {
                    self.notice = Some((format!("Game opened. Mii recovery needs attention: {warning}. Keep the launcher open until the game closes."), true));
                }
            }
            Err(error) => self.notice = Some((error, true)),
        }
    }

    fn open_log(&mut self, path: PathBuf) {
        use std::io::{Read, Seek, SeekFrom};
        let result = (|| -> std::io::Result<String> {
            let mut file = std::fs::File::open(&path)?;
            let size = file.metadata()?.len();
            file.seek(SeekFrom::Start(size.saturating_sub(128 * 1024)))?;
            let mut bytes = Vec::new();
            file.read_to_end(&mut bytes)?;
            Ok(String::from_utf8_lossy(&bytes).into_owned())
        })();
        match result {
            Ok(contents) => self.log = Some((path.display().to_string(), contents)),
            Err(error) => self.notice = Some((format!("Cannot open log: {error}"), true)),
        }
    }

    fn sidebar(&mut self, ctx: &egui::Context) {
        egui::SidePanel::left("navigation")
            .exact_width(245.0)
            .resizable(false)
            .frame(egui::Frame::new().fill(PANEL).inner_margin(22))
            .show(ctx, |ui| {
                ui.add_space(10.0);
                ui.label(RichText::new("M / C").size(25.0).strong().color(ACCENT));
                ui.label(RichText::new("MULTICONSOLE").size(12.0).strong());
                ui.add_space(20.0);
                ui.label(RichText::new("COLLECTION").size(10.0).color(MUTED));
                for (label, collection) in [
                    ("All games", Collection::All),
                    ("Favorites", Collection::Favorites),
                    ("Recently played", Collection::Recent),
                ] {
                    if ui
                        .add_sized(
                            [170.0, 35.0],
                            egui::Button::new(label).selected(
                                self.page == Page::Library && self.collection == collection,
                            ),
                        )
                        .clicked()
                    {
                        self.page = Page::Library;
                        self.collection = collection;
                        if collection == Collection::All {
                            self.system_filter = None;
                            self.search.clear();
                        }
                    }
                }
                ui.add_space(16.0);
                ui.label(RichText::new("CONSOLES").size(10.0).color(MUTED));
                let mut systems: Vec<String> = self
                    .store
                    .as_ref()
                    .map(|s| {
                        s.settings
                            .profiles
                            .iter()
                            .filter(|p| frontend_core::supported_system(&p.system))
                            .filter(|p| s.settings.readiness(p).is_ok())
                            .map(|p| p.system.clone())
                            .collect()
                    })
                    .unwrap_or_default();
                if let Some(store) = &self.store {
                    systems.extend(
                        store
                            .library
                            .games
                            .iter()
                            .filter(|g| frontend_core::supported_system(&g.system))
                            .map(|g| g.system.clone()),
                    );
                }
                systems.sort();
                systems.dedup();
                systems.sort_by_key(|s| frontend_core::system_name(s).to_lowercase());
                egui::ScrollArea::vertical()
                    .id_salt("console_filters")
                    .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
                    .max_height((ui.available_height() - 208.0).max(60.0))
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 4.0;
                        ui.spacing_mut().button_padding.y = 4.0;
                        self.console_button(ui, None);
                        if systems.iter().any(|s| {
                            emulator_core::system(s).is_some_and(|s| s.family == "Nintendo")
                        }) {
                            ui.label(RichText::new("NINTENDO").size(10.0).color(MUTED));
                        }
                        for system in systems.iter().filter(|s| {
                            emulator_core::system(s).is_some_and(|s| s.family == "Nintendo")
                        }) {
                            self.console_button(ui, Some(system.clone()));
                        }
                        if systems.iter().any(|s| {
                            emulator_core::system(s).is_some_and(|s| s.family != "Nintendo")
                        }) {
                            egui::CollapsingHeader::new("Other consoles").show(ui, |ui| {
                                for system in systems.iter().filter(|s| {
                                    emulator_core::system(s).is_none_or(|s| s.family != "Nintendo")
                                }) {
                                    self.console_button(ui, Some(system.clone()));
                                }
                            });
                        }
                        let mut legacy: Vec<_> = self
                            .store
                            .as_ref()
                            .into_iter()
                            .flat_map(|store| &store.library.games)
                            .filter(|game| !frontend_core::supported_system(&game.system))
                            .map(|game| game.system.clone())
                            .collect();
                        legacy.sort();
                        legacy.dedup();
                        if !legacy.is_empty() {
                            ui.collapsing("Custom games", |ui| {
                                for system in legacy {
                                    self.console_button(ui, Some(system));
                                }
                            });
                        }
                    });
                ui.add_space(22.0);
                if ui
                    .add_sized(
                        [170.0, 35.0],
                        egui::Button::new("Multiplayer").selected(self.page == Page::LanPlay),
                    )
                    .clicked()
                {
                    self.page = Page::LanPlay;
                }
                if ui
                    .add_sized(
                        [170.0, 35.0],
                        egui::Button::new("Controls").selected(self.page == Page::Controllers),
                    )
                    .clicked()
                {
                    self.page = Page::Controllers;
                }
                if ui
                    .add_sized(
                        [170.0, 35.0],
                        egui::Button::new("Consoles").selected(self.page == Page::Profiles),
                    )
                    .clicked()
                {
                    self.page = Page::Profiles;
                }
                if ui
                    .add_sized(
                        [170.0, 35.0],
                        egui::Button::new("Settings").selected(self.page == Page::Settings),
                    )
                    .clicked()
                {
                    self.page = Page::Settings;
                }
            });
    }

    fn console_button(&mut self, ui: &mut egui::Ui, system: Option<String>) {
        let count = self.store.as_ref().map_or(0, |s| {
            s.library
                .games
                .iter()
                .filter(|g| system.as_ref().is_none_or(|id| id == &g.system))
                .count()
        });
        let name = system
            .as_deref()
            .map(frontend_core::system_name)
            .unwrap_or("All consoles");
        if ui
            .add_sized(
                [ui.available_width(), 27.0],
                egui::Button::new(format!("{name}  ({count})"))
                    .selected(self.system_filter == system && self.page == Page::Library),
            )
            .clicked()
        {
            self.system_filter = system;
            self.selected = None;
            self.page = Page::Library;
        }
    }

    fn begin_import(&mut self) {
        if let Some(store) = &self.store {
            let matching = store
                .settings
                .profiles
                .iter()
                .filter(|p| frontend_core::supported_system(&p.system))
                .filter(|p| self.system_filter.as_ref().is_none_or(|s| s == &p.system));
            let profile = matching
                .clone()
                .find(|p| p.id == self.import_profile)
                .or_else(|| {
                    matching
                        .clone()
                        .find(|p| store.settings.readiness(p).is_ok())
                })
                .or_else(|| matching.into_iter().next());
            self.import_profile = profile.map(|p| p.id.clone()).unwrap_or_default();
            self.archive_profile = profile
                .filter(|_| self.system_filter.is_some())
                .map(|p| p.id.clone());
        }
        self.import_open = true;
    }

    fn library_page(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                let collection = match self.collection {
                    Collection::All => "Library",
                    Collection::Favorites => "Favorites",
                    Collection::Recent => "Recently played",
                };
                let title = self.system_filter.as_deref().map_or_else(
                    || collection.to_owned(),
                    |system| format!("{collection} · {}", frontend_core::system_name(system)),
                );
                ui.label(RichText::new(title).size(30.0).strong());
                let count = self.store.as_ref().map_or(0, |s| {
                    s.library
                        .visible_indices(
                            self.system_filter.as_deref(),
                            self.collection,
                            &self.search,
                        )
                        .len()
                });
                ui.label(RichText::new(format!("{count} games")).color(MUTED));
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add_enabled(self.importing.is_none(), primary("+ Add games"))
                    .clicked()
                {
                    self.begin_import();
                }
            });
        });
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(
                    !self.artwork.busy()
                        && self
                            .store
                            .as_ref()
                            .is_some_and(|s| !s.library.games.is_empty()),
                    egui::Button::new("Download missing covers"),
                )
                .on_hover_text("Download missing covers. Existing covers are kept.")
                .clicked()
            {
                if let Some(store) = &self.store {
                    self.artwork
                        .enqueue(&store.home, store.library.games.clone(), ui.ctx());
                }
            }
            if let Some(store) = &mut self.store {
                let mut enabled = store.settings.artwork_after_import;
                if ui
                    .checkbox(&mut enabled, "Download covers after import")
                    .changed()
                {
                    let mut settings = store.settings.clone();
                    settings.artwork_after_import = enabled;
                    match frontend_core::save_json(&store.home.join("settings.json"), &settings) {
                        Ok(()) => store.settings = settings,
                        Err(error) => self.notice = Some((error, true)),
                    }
                }
            }
        });

        self.artwork.status(ui);
        ui.add_space(22.0);
        ui.add(
            egui::TextEdit::singleline(&mut self.search)
                .hint_text("Search your games...")
                .desired_width(f32::INFINITY)
                .margin(Vec2::new(12.0, 10.0)),
        );
        ui.add_space(20.0);
        let Some(store) = &self.store else {
            return;
        };
        let indices = store.library.visible_indices(
            self.system_filter.as_deref(),
            self.collection,
            &self.search,
        );
        if !indices
            .iter()
            .any(|i| self.selected.as_ref() == Some(&store.library.games[*i].id))
        {
            self.selected = None;
        }
        if indices.is_empty() {
            let name = self
                .system_filter
                .as_deref()
                .map(frontend_core::system_name)
                .unwrap_or("your library");
            let filtered = !self.search.trim().is_empty() || self.collection != Collection::All;
            let heading = if filtered {
                "No games match these filters.".to_owned()
            } else {
                format!("Add games to {name}")
            };
            surface().show(ui, |ui| {
                ui.add_space(16.0);
                ui.label(RichText::new(heading).size(24.0).strong());
                ui.label("Drop game files or archives here, or choose Add games.");
                ui.label(
                    RichText::new("Choose consoles to install, or join a friend from Multiplayer.")
                        .color(MUTED),
                );
                ui.add_space(16.0);
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(self.importing.is_none(), primary("Add games"))
                        .clicked()
                    {
                        self.begin_import();
                    }
                    if filtered && ui.button("Clear search & collection").clicked() {
                        self.search.clear();
                        self.collection = Collection::All;
                    }
                    if ui.button("Choose consoles").clicked() {
                        self.page = Page::Profiles;
                    }
                });
            });
            return;
        }
        let mut play = None;
        let gap = 16.0;
        let available = (ui.available_width() - 12.0).max(1.0);
        let columns = ((available + gap) / (180.0 + gap)).floor().max(1.0) as usize;
        let width = ((available - gap * (columns - 1) as f32) / columns as f32).min(280.0);
        let row_height = width * 0.62 + 88.0;
        let details_height = if self.selected.is_some() {
            (ui.available_height() * 0.40).clamp(110.0, 190.0)
        } else {
            28.0
        };
        let grid_height = (ui.available_height() - details_height - 16.0).max(120.0);
        egui::ScrollArea::vertical().id_salt("cartridge-grid")
            .max_height(grid_height)
            .show_rows(ui, row_height, indices.len().div_ceil(columns), |ui, range| {
                let first = range.start * columns;
                let last = (range.end * columns).min(indices.len());
                self.thumbnails.visible_games(indices[first..last].iter().map(|index| store.library.games[*index].id.clone()));
                for row in range {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = gap;
                        for index in (row * columns)..((row + 1) * columns).min(indices.len()) {
                            let game = &store.library.games[indices[index]];
                            let unavailable = if !game.path.is_file() {
                                Some("Game file is missing. Reimport it from its current location.".to_owned())
                            } else {
                                store.settings.profiles.iter().find(|p| p.id == game.profile_id)
                                    .map_or_else(|| Some("Choose an emulator for this game.".to_owned()), |p| store.settings.readiness(p).err())
                            };
                            let texture = self.thumbnails.get(&game.id, &game.path, &store.home, ui.ctx());
                            ui.push_id(&game.id, |ui| {
                                ui.allocate_ui_with_layout(Vec2::new(width, row_height), egui::Layout::top_down(egui::Align::Min), |ui| {
                                    ui.spacing_mut().item_spacing.y = 4.0;
                                    let response = crate::cartridges::body(ui, game, width, self.selected.as_ref() == Some(&game.id), texture.as_ref())
                                        .on_hover_text(format!("{}\n{}\nDouble-click to play", game.title, frontend_core::system_name(&game.system)));
                                    let keyboard = response.has_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter) || input.key_pressed(egui::Key::Space));
                                    if response.clicked() || keyboard { self.selected = Some(game.id.clone()); }
                                    let launch_busy = self.session.is_some() || self.native_controls.is_running() || self.lan_play.busy() || self.console_setup.busy();
                                    if response.double_clicked() && unavailable.is_none() && !launch_busy { play = Some(game.clone()); }
                                    ui.horizontal(|ui| {
                                        if ui.add_enabled(!launch_busy,
                                            egui::Button::new(if unavailable.is_some() { "Fix setup" } else { "▶  Play" }).min_size(Vec2::new(width - 35.0, 28.0)))
                                            .on_disabled_hover_text(unavailable.as_deref().unwrap_or("Close the game or emulator setup, or leave the multiplayer session, before playing another game.")).clicked() {
                                            self.selected = Some(game.id.clone());
                                            if let Some(reason) = &unavailable {
                                                self.notice = Some((reason.clone(), true));
                                                if game.path.is_file() {
                                                    self.console_setup.filter = frontend_core::system_name(&game.system).into();
                                                    self.page = Page::Profiles;
                                                }
                                            } else { play = Some(game.clone()); }
                                        }
                                        if game.favorite { ui.label(RichText::new("★").color(ACCENT)).on_hover_text("Favorite"); }
                                    });
                                });
                            });
                        }
                    });
                }
            });
        if let Some(game) = play {
            self.launch(game);
        }
        ui.add_space(12.0);
        egui::ScrollArea::vertical()
            .id_salt("selected-game-details")
            .max_height(details_height)
            .show(ui, |ui| self.game_details(ui));
    }

    fn game_details(&mut self, ui: &mut egui::Ui) {
        let Some(store) = &mut self.store else {
            return;
        };
        let mut library = store.library.clone();
        let Some(game) = library
            .games
            .iter_mut()
            .find(|g| Some(&g.id) == self.selected.as_ref())
        else {
            ui.label(RichText::new("Select a game for details.").color(MUTED));
            return;
        };
        let mut dirty = false;
        let mut remove = None;
        let mut thumbnail = None;
        let mut refresh_art = false;
        let mut find_art = false;
        let mut redownload_art = false;
        surface().show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(&game.title).size(19.0).strong());
                dirty |= ui.checkbox(&mut game.favorite, "Favorite").changed();
            });
            ui.label(
                RichText::new(game.path.display().to_string())
                    .size(12.0)
                    .color(MUTED),
            );
            ui.horizontal_wrapped(|ui| {
                ui.label("Emulator");
                let previous = game.profile_id.clone();
                egui::ComboBox::from_id_salt("game-profile")
                    .selected_text(
                        store
                            .settings
                            .profiles
                            .iter()
                            .find(|p| p.id == game.profile_id)
                            .map_or("Missing profile", |p| p.name.as_str()),
                    )
                    .show_ui(ui, |ui| {
                        for profile in store
                            .settings
                            .profiles
                            .iter()
                            .filter(|p| p.system == game.system)
                        {
                            ui.selectable_value(
                                &mut game.profile_id,
                                profile.id.clone(),
                                &profile.name,
                            );
                        }
                    });
                dirty |= previous != game.profile_id;
                if ui.button("Controls").clicked() {
                    self.controls_console = game.system.clone();
                    self.controls_editor.reset();
                    self.return_to_library = true;
                    self.return_to_multiplayer = false;
                    self.page = Page::Controllers;
                }
                if ui.button("Console setup").clicked() {
                    self.console_setup.filter = frontend_core::system_name(&game.system).into();
                    self.page = Page::Profiles;
                }
                if ui
                    .button("Remove from library")
                    .on_hover_text("Keeps the game file and all saves on disk.")
                    .clicked()
                {
                    remove = Some(game.id.clone());
                }
            });
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(
                        !self.artwork.busy(),
                        egui::Button::new("Find missing cover"),
                    )
                    .clicked()
                {
                    find_art = true;
                }
                if crate::artwork::has_downloaded_cover(&store.home, game)
                    && ui
                        .add_enabled(!self.artwork.busy(), egui::Button::new("Redownload cover"))
                        .on_hover_text("Download a new cover. Custom images are kept.")
                        .clicked()
                {
                    redownload_art = true;
                }
                if ui
                    .button("Choose thumbnail…")
                    .on_hover_text(
                        "Use a local PNG or JPEG. A resized copy is saved with your library.",
                    )
                    .clicked()
                {
                    thumbnail = rfd::FileDialog::new()
                        .add_filter("Thumbnail image", &["png", "jpg", "jpeg"])
                        .pick_file();
                }
                if ui
                    .button("Refresh covers")
                    .on_hover_text("Reload local cover images.")
                    .clicked()
                {
                    refresh_art = true;
                }
            });
            let libretro = store
                .settings
                .profiles
                .iter()
                .find(|p| p.id == game.profile_id)
                .is_some_and(|p| matches!(p.backend, Backend::Libretro { .. }));
            if libretro {
                ui.label(
                    RichText::new(format!(
                        "Saves: {}",
                        store.home.join("saves").join(&game.id).display()
                    ))
                    .size(11.0)
                    .color(MUTED),
                );
            } else {
                ui.label(
                    RichText::new("Saves are managed by the standalone emulator.")
                        .size(11.0)
                        .color(MUTED),
                );
            }
        });
        if refresh_art {
            self.thumbnails.refresh();
        }
        if find_art {
            self.artwork
                .enqueue(&store.home, vec![game.clone()], ui.ctx());
        }
        if redownload_art {
            self.artwork.redownload(&store.home, game.clone(), ui.ctx());
        }
        if let Some(path) = thumbnail {
            if let Err(error) =
                self.thumbnails
                    .choose(&game.id, &game.path, &store.home, path, ui.ctx())
            {
                self.notice = Some((error, true));
            }
        }
        let removed = remove.is_some();
        if let Some(id) = remove {
            library.games.retain(|g| g.id != id);
            dirty = true;
        }
        if dirty {
            let result = store.commit_library(library);
            if result.is_ok() && removed {
                self.selected = None;
            }
            self.notify(result, "Library updated.");
        }
    }

    fn profiles_page(&mut self, ui: &mut egui::Ui) {
        section(ui, "Consoles", "Choose what to install on this PC.");
        let Some(store) = &self.store else {
            return;
        };
        ui.menu_button("Emulator settings", |ui| {
            if ui.button("Add custom emulator").clicked() {
                self.editor = Some(ProfileEditor::new(None));
                ui.close_menu();
            }
            ui.separator();
            egui::ScrollArea::vertical()
                .max_height(320.0)
                .show(ui, |ui| {
                    for profile in store.settings.profiles.iter().filter(|p| {
                        frontend_core::supported_system(&p.system)
                            || store.library.games.iter().any(|g| g.profile_id == p.id)
                    }) {
                        if ui
                            .button(format!(
                                "{} · {}",
                                frontend_core::system_name(&profile.system),
                                profile.name
                            ))
                            .clicked()
                        {
                            self.editor = Some(ProfileEditor::new(Some(profile)));
                            ui.close_menu();
                        }
                    }
                });
        });
        ui.add_space(12.0);
        self.console_setup.show(
            ui,
            store,
            self.session.is_some() || self.lan_play.busy() || self.native_controls.is_running(),
        );
        if std::mem::take(&mut self.console_setup.open_miis) {
            self.miis.refresh();
            self.page = Page::Miis;
        }
        if std::mem::take(&mut self.console_setup.use_wii_module) {
            if let Some(store) = self.store.as_mut() {
                let result =
                    frontend_core::console_install::use_installed_wii(&store.home, &store.settings)
                        .and_then(|settings| store.commit_settings(settings));
                self.notice = Some(match result {
                    Ok(()) => ("Wii module selected.".into(), false),
                    Err(error) => (error, true),
                });
            }
        }
    }

    fn miis_page(&mut self, ui: &mut egui::Ui) {
        if ui.button("← Consoles").clicked() {
            self.page = Page::Profiles;
        }
        let Some(store) = &self.store else {
            return;
        };
        let game = self.miis.show(
            ui,
            store,
            self.session.is_some()
                || self.lan_play.busy()
                || self.native_controls.is_running()
                || self.console_setup.busy(),
        );
        if let Some((game, keyboard)) = game {
            let settings = frontend_core::miis::channel_settings(&store.settings, keyboard);
            self.launch_config(game, false, Some(settings));
        }
    }

    fn safe_to_update(&self) -> bool {
        let Some(store) = &self.store else {
            return false;
        };
        !self.console_setup.busy()
            && !self.miis.editing()
            && !self.artwork.busy()
            && self.session.is_none()
            && !self.native_controls.is_running()
            && !self.lan_play.busy()
            && !self.lan_play.wii_connected()
            && !self.lan_play.has_unsaved_edits()
            && self.importing.is_none()
            && !self.controls_editor.editing()
            && self.editor.is_none()
            && self.console_controls == store.settings.console_controls
            && self.wii_controls == store.settings.wii_controls
            && self.keyboard_controls == store.settings.keyboard_controls
            && self.graphics == store.settings.graphics
            && self.fullscreen == store.settings.fullscreen
            && std::path::Path::new(self.runtime_path.trim()) == store.settings.retroarch
            && std::path::Path::new(self.firmware_path.trim()) == store.settings.firmware_dir
    }

    fn settings_page(&mut self, ui: &mut egui::Ui) {
        egui::ScrollArea::vertical()
            .id_salt("settings_page")
            .show(ui, |ui| self.settings_content(ui));
    }

    fn settings_content(&mut self, ui: &mut egui::Ui) {
        section(ui, "Settings", "Updates, graphics and shortcuts.");
        if let Some(store) = &self.store {
            let clean = self.safe_to_update();
            let mut startup_enabled = store.settings.check_updates_on_startup;
            let mut restart = false;
            surface().show(ui, |ui| {
                restart = self
                    .updates
                    .show(ui, &store.home, clean, &mut startup_enabled);
            });
            if restart {
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
            }
            if startup_enabled != store.settings.check_updates_on_startup {
                if let Some(store) = &mut self.store {
                    let mut candidate = store.settings.clone();
                    candidate.check_updates_on_startup = startup_enabled;
                    if let Err(error) = store.commit_settings(candidate) {
                        self.notice = Some((error, true));
                    }
                }
            }
            ui.add_space(20.0);
        }
        surface().show(ui, |ui| {
            ui.label(RichText::new("Graphics").size(19.0).strong());
            ui.label("Set rendering quality for each console.");
            let display = self.display_height.map_or("Display not detected. Auto will use 720p.".to_owned(), |height| format!("Display: {height}p"));
            ui.label(display);
            for (system, preset, fsr) in [("n64", &mut self.graphics.n64, &mut self.graphics.fsr_n64), ("gamecube", &mut self.graphics.gamecube, &mut self.graphics.fsr_gamecube), ("wii", &mut self.graphics.wii, &mut self.graphics.fsr_wii)] {
                ui.horizontal_wrapped(|ui| {
                    ui.label(frontend_core::system_name(system));
                    egui::ComboBox::from_id_salt(("resolution", system)).height(320.0).selected_text(preset.label()).show_ui(ui, |ui| {
                        for choice in frontend_core::ResolutionPreset::ALL {
                            ui.selectable_value(preset, choice, choice.label());
                        }
                    });
                    let fsr_available = preset.allows_fsr();
                    let mut effective_fsr = *fsr && fsr_available;
                    ui.scope(|ui| {
                        // Keep unchecked boxes visible on the dark settings surface.
                        ui.visuals_mut().widgets.inactive.bg_stroke = egui::Stroke::new(1.0_f32, MUTED);
                        if ui.add_enabled(fsr_available, egui::Checkbox::new(&mut effective_fsr, "FSR 1")).on_hover_text("Clean and Ultra use native rendering; FSR is inactive with those presets.").changed() {
                            *fsr = effective_fsr;
                        }
                    });
                    if let Some(detail) = preset.enhancement_detail(system) {
                        ui.label(RichText::new(detail).color(ACCENT));
                    } else if effective_fsr {
                        ui.label(RichText::new("Upscaling enabled").color(ACCENT));
                    } else if let Some(height) = preset.target_height(self.display_height) {
                        let detail = if system == "n64" { format!("{height}p target") }
                            else { format!("{}x native / {height}p target", match height { 720 => 2, 1080 => 3, 2160 => 6, _ => 4 }) };
                        ui.label(RichText::new(detail).color(ACCENT));
                    }
                });
            }
            ui.label(RichText::new("Clean targets 1440p. Ultra targets 4K. Use a lower preset if a game runs slowly.").color(MUTED));
            ui.label("Applies to all games on each console.");
            let dirty = self.store.as_ref().is_some_and(|s| s.settings.graphics != self.graphics);
            ui.horizontal_wrapped(|ui| {
                if ui.add_enabled(dirty, primary("Save graphics")).clicked() {
                    if let Some(store) = &mut self.store {
                        let mut settings = store.settings.clone();
                        settings.graphics = self.graphics.clone();
                        let result = frontend_core::save_json(&store.home.join("settings.json"), &settings);
                        if result.is_ok() { store.settings = settings; }
                        self.notify(result, "Graphics saved. Restart the game to apply.");
                    }
                }
                if dirty { ui.label("Unsaved changes"); }
                else { ui.label("Applies next launch"); }
            });
            ui.collapsing("Graphics help", |ui| {
                ui.label("Auto matches your display up to 1440p. It stays fixed during play.");
                ui.label("Clean and Ultra add anti-aliasing and texture filtering. They disable FSR and other post-processing shaders.");
                ui.label("FSR 1 renders at a lower resolution, then upscales and sharpens. It works on AMD and NVIDIA GPUs. It does not use AI or generate frames.");
                ui.label("Presets apply to the included N64, GameCube and Wii emulators. Select Use emulator settings to manage graphics in the emulator.");
                ui.collapsing("FSR requirements", |ui| {
                    ui.label("Requires RetroArch's Slang shaders and glcore renderer. If unavailable, the resolution preset still applies.");
                });
            });
        });
        ui.add_space(20.0);
        surface().show(ui, |ui| {
            ui.label(RichText::new("Cover art").size(19.0).strong());
            ui.label("Downloaded covers are stored locally. New or changed images are scanned with Microsoft Defender.");
            ui.collapsing("Scan settings", |ui| {
                ui.label("Successful scans are cached for 7 days. Changed files are always scanned again.");
            });
        });
        ui.add_space(20.0);
        surface().show(ui, |ui| {
            ui.label(RichText::new("Display").size(19.0).strong());
            ui.checkbox(&mut self.fullscreen, "Launch RetroArch games in fullscreen");
            ui.collapsing("Emulator files · advanced", |ui| {
                ui.label(
                    RichText::new(
                        "Change these paths only if you moved or installed RetroArch yourself.",
                    )
                    .color(MUTED),
                );
                path_field(ui, "Executable", &mut self.runtime_path, false);
                path_field(ui, "Firmware folder", &mut self.firmware_path, true);
            });
            if ui.add(primary("Save settings")).clicked() {
                if let Some(store) = &mut self.store {
                    let mut settings = store.settings.clone();
                    settings.retroarch = self.runtime_path.trim().into();
                    settings.firmware_dir = self.firmware_path.trim().into();
                    settings.fullscreen = self.fullscreen;
                    let result = store.commit_settings(settings);
                    self.notify(result, "Settings saved.");
                }
            }
        });
        ui.add_space(20.0);
        surface().show(ui, |ui| {
            ui.label(RichText::new("While playing").size(19.0).strong());
            ui.label("RetroArch keyboard shortcuts");
            egui::Grid::new("shortcut_reference").striped(true).show(ui, |ui| {
                for (action, normal, keyboard, passthrough) in [
                    ("", "Default", "Custom keybinds", "Wii passthrough"),
                    ("Menu", "F1", "F12 + F1", "F11 + F1"),
                    ("Pause", "P", "F12 + P", "F11 + P"),
                    ("Save state", "F2", "F12 + F2", "Use in-game saves"),
                    ("Load state", "F4", "F12 + F4", "Use in-game saves"),
                ] {
                    ui.label(action); ui.label(normal); ui.label(keyboard); ui.label(passthrough); ui.end_row();
                }
            });
            ui.small("In Wii passthrough mode, F12 starts remote sync.");
            ui.label("Close the game normally to finish saving your progress.");
            ui.label(
                RichText::new("Closing the launcher leaves your game running. Multiplayer hosting ends when you close the launcher.").color(MUTED),
            );
        });
        ui.add_space(18.0);
        if let Some(store) = &self.store {
            ui.label(
                RichText::new(format!("Library and settings: {}", store.home.display()))
                    .size(12.0)
                    .color(MUTED),
            );
        }
    }

    fn controllers_page(&mut self, ui: &mut egui::Ui) {
        if self.return_to_library
            && ui
                .add_enabled(
                    !self.controls_editor.editing(),
                    egui::Button::new("← Back to game"),
                )
                .clicked()
        {
            self.controls_editor.stop_test();
            self.remote_tools.stop();
            self.page = Page::Library;
            self.return_to_library = false;
            return;
        }
        if self.return_to_multiplayer
            && ui
                .add_enabled(
                    !self.controls_editor.editing(),
                    egui::Button::new("← Back to multiplayer"),
                )
                .on_disabled_hover_text("Save or cancel the profile edit first.")
                .clicked()
        {
            self.controls_editor.stop_test();
            self.remote_tools.stop();
            self.page = Page::LanPlay;
            self.return_to_multiplayer = false;
            return;
        }
        section(
            ui,
            "Controls",
            "Choose a console, then set up each player's controls.",
        );
        ui.horizontal_wrapped(|ui| {
            ui.label("Console");
            let previous = self.controls_console.clone();
            ui.add_enabled_ui(!self.controls_editor.editing(), |ui| {
                egui::ComboBox::from_id_salt("controls_console")
                    .width(240.0)
                    .height(440.0)
                    .selected_text(frontend_core::system_name(&self.controls_console))
                    .show_ui(ui, |ui| {
                        for console in &frontend_core::console_install::catalog().consoles {
                            ui.selectable_value(
                                &mut self.controls_console,
                                console.system.clone(),
                                frontend_core::system_name(&console.system),
                            );
                        }
                    });
            });
            if self.controls_console != previous {
                self.controls_editor.reset();
            }
        });
        if self.controls_editor.editing() {
            ui.small("Save or cancel before switching consoles.");
        }
        ui.separator();
        if crate::native_controls::has_setup(&self.controls_console) {
            self.controls_editor.stop_test();
            self.local_play.stop_test();
            if let Some(store) = &self.store {
                egui::ScrollArea::vertical()
                    .id_salt(("native_controls", &self.controls_console))
                    .show(ui, |ui| {
                        crate::native_controls::show(
                            ui,
                            &self.controls_console,
                            &store.settings.profiles,
                            self.session.is_some()
                                || self.lan_play.busy()
                                || self.console_setup.busy(),
                            &mut self.native_controls,
                        );
                    });
            }
            return;
        }
        if let Some(console) = self.console_controls.console_mut(&self.controls_console) {
            if let Some(saved) = self
                .store
                .as_ref()
                .and_then(|s| s.settings.console_controls.console(&self.controls_console))
            {
                if saved.enabled {
                    ui.label(format!(
                        "Player 1 profile: {}",
                        saved
                            .profile(0)
                            .map(|p| p.name.as_str())
                            .unwrap_or("Not playing")
                    ));
                } else {
                    ui.colored_label(
                        egui::Color32::LIGHT_YELLOW,
                        "Using emulator defaults. Enable saved profiles to customize controls.",
                    );
                }
                if saved.enabled != console.enabled
                    || saved.players != console.players
                    || saved.ps1_dualshock != console.ps1_dualshock
                    || saved.ps1_multitap != console.ps1_multitap
                {
                    ui.colored_label(
                        egui::Color32::LIGHT_YELLOW,
                        "Player setup has unsaved changes.",
                    );
                }
            }
            let profile_save = self.controls_editor.profile_actions(ui, console);
            let save = egui::ScrollArea::vertical()
                .id_salt(("console_controls", &self.controls_console))
                .show(ui, |ui| {
                    self.controls_editor.show(
                        ui,
                        &self.controls_console,
                        console,
                        &self.keyboard_controls,
                    )
                })
                .inner
                .or(profile_save);
            if let Some(save) = save {
                let mut candidate = console.clone();
                let saved_profile = if let crate::control_profiles::Save::Profile(profile) = save {
                    let id = profile.id.clone();
                    crate::control_profiles::commit_profile(&mut candidate, *profile);
                    Some(id)
                } else {
                    None
                };
                if let Some(store) = &mut self.store {
                    let result = frontend_core::control_profiles::save_console(
                        &store.home,
                        &mut store.settings,
                        &self.controls_console,
                        &candidate,
                        saved_profile.is_some(),
                    );
                    if result.is_ok() {
                        *console = candidate;
                        if let Some(id) = &saved_profile {
                            self.controls_editor.profile_saved(id.clone());
                        }
                    }
                    let message = if let Some(id) = &saved_profile {
                        let active = store
                            .settings
                            .console_controls
                            .console(&self.controls_console)
                            .is_some_and(|c| {
                                c.enabled
                                    && c.players.iter().any(|p| p.profile.as_ref() == Some(id))
                            });
                        if active {
                            "Profile saved. Changes apply next launch."
                        } else {
                            "Profile saved. Assign it to a player and save the player setup to use it."
                        }
                    } else if console.enabled {
                        "Player setup saved. Changes apply next launch."
                    } else {
                        "Using emulator defaults. Saved profiles are kept."
                    };
                    self.notify(result, message);
                }
            }
            return;
        }
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.remote_test_page, false, "Button mapping");
            ui.selectable_value(&mut self.remote_test_page, true, "Wii Remote setup");
        });
        ui.separator();
        if self.remote_test_page {
            let games: Vec<Game> = self.store.as_ref().map(|store| {
                store.library.games.iter().filter(|game| game.system == "wii" &&
                    store.settings.profiles.iter().any(|profile| profile.id == game.profile_id &&
                        matches!(&profile.backend, Backend::Libretro { core_path } if core_path.file_name().is_some_and(|name| name.to_string_lossy().starts_with("dolphin_libretro.")))))
                    .cloned().collect()
            }).unwrap_or_default();
            let saved = self
                .store
                .as_ref()
                .map(|s| s.settings.wii_controls.clone())
                .unwrap_or_default();
            let action = self.remote_tools.show(
                ui,
                &games,
                crate::remote_tools::GameSession {
                    running: self.session.is_some()
                        || self.native_controls.is_running()
                        || self.console_setup.busy(),
                    wii: self.session_system.as_deref() == Some("wii"),
                    passthrough: self.session_passthrough,
                },
                &mut self.wii_controls,
                &saved,
                &mut self.lan_play,
            );
            if let Some(action) = action {
                if matches!(
                    action,
                    crate::remote_tools::Action::Connect
                        | crate::remote_tools::Action::InstallTools
                ) {
                    if self.session.is_none()
                        && !self.native_controls.is_running()
                        && !self.console_setup.busy()
                    {
                        if let Some(store) = &self.store {
                            self.remote_tools.stop();
                            if matches!(action, crate::remote_tools::Action::Connect) {
                                self.lan_play.connect_wii(&store.home, ui.ctx());
                            } else {
                                self.lan_play.install_wii_tools(&store.home, ui.ctx());
                            }
                        }
                    }
                    return;
                }
                let result = (|| -> frontend_core::Result<()> {
                    let store = self.store.as_mut().ok_or("Library unavailable")?;
                    if let crate::remote_tools::Action::SaveAndLaunch(game) = &action {
                        let profile = store
                            .settings
                            .profiles
                            .iter()
                            .find(|p| p.id == game.profile_id)
                            .ok_or("Emulator missing")?;
                        store.settings.readiness(profile)?;
                        if !game.path.is_file() {
                            return Err(
                                "Game file is missing. Restore it or import another Wii game."
                                    .into(),
                            );
                        }
                    }
                    store.save_wii_controls(&self.wii_controls)?;
                    Ok(())
                })();
                match result {
                    Ok(()) => match action {
                        crate::remote_tools::Action::Save => {
                            self.notice =
                                Some(("Wii setup saved. Changes apply next launch.".into(), false))
                        }
                        crate::remote_tools::Action::SaveAndLaunch(game) => self.launch(game),
                        crate::remote_tools::Action::Connect
                        | crate::remote_tools::Action::InstallTools => unreachable!(),
                    },
                    Err(error) => self.notice = Some((error, true)),
                }
            }
            return;
        }
        let wii_dirty = self.store.as_ref().is_some_and(|store| {
            store.settings.wii_controls != self.wii_controls
                || store.settings.keyboard_controls != self.keyboard_controls
        });
        if crate::controllers::show(
            ui,
            &mut self.wii_controls,
            &mut self.keyboard_controls,
            &mut self.wii_guide,
            wii_dirty,
        ) {
            if let Some(store) = &mut self.store {
                let mut settings = store.settings.clone();
                settings.wii_controls = self.wii_controls.clone();
                settings.keyboard_controls = self.keyboard_controls.clone();
                let result = settings.validate().and_then(|()| {
                    frontend_core::save_json(&store.home.join("settings.json"), &settings)
                });
                if result.is_ok() {
                    store.settings = settings;
                }
                self.notify(result, "Controls saved. Changes apply next launch.");
            }
        }
    }

    fn local_multiplayer(&mut self, ui: &mut egui::Ui) {
        let Some(store) = &self.store else {
            return;
        };
        let action = self.local_play.show(
            ui,
            store,
            &mut self.console_controls,
            &mut self.wii_controls,
            &mut self.thumbnails,
            self.session.is_some()
                || self.native_controls.is_running()
                || self.console_setup.busy(),
        );
        match action {
            Some(crate::local_play::Action::Controls(system)) => {
                self.controls_editor.stop_test();
                if self.controls_editor.editing() && self.controls_console != system {
                    self.notice = Some((
                        "Save or cancel the current profile edit before changing consoles.".into(),
                        true,
                    ));
                } else {
                    self.controls_console = system;
                    self.remote_test_page = false;
                }
                self.return_to_multiplayer = true;
                self.page = Page::Controllers;
            }
            Some(crate::local_play::Action::WiiRemotes) => {
                if self.controls_editor.editing() {
                    self.notice = Some((
                        "Save or cancel the current profile edit before opening Wii Remote setup."
                            .into(),
                        true,
                    ));
                } else {
                    self.controls_console = "wii".into();
                    self.remote_test_page = true;
                }
                self.return_to_multiplayer = true;
                self.page = Page::Controllers;
            }
            Some(
                action @ (crate::local_play::Action::Save(_) | crate::local_play::Action::Play(_)),
            ) => {
                let play = matches!(action, crate::local_play::Action::Play(_));
                let game = match action {
                    crate::local_play::Action::Save(g) | crate::local_play::Action::Play(g) => g,
                    _ => unreachable!(),
                };
                let result = (|| -> frontend_core::Result<()> {
                    let store = self.store.as_mut().ok_or("Library unavailable")?;
                    let candidate = self.local_play.candidate(
                        store,
                        &game,
                        &self.console_controls,
                        &self.wii_controls,
                    )?;
                    frontend_core::save_json(&store.home.join("settings.json"), &candidate)?;
                    store.settings = candidate;
                    if let Some(console) = self.console_controls.console_mut(&game.system) {
                        console.enabled = true;
                    }
                    if game.system == "wii" {
                        self.wii_controls.enabled = true;
                    }
                    Ok(())
                })();
                if result.is_ok() && play {
                    self.launch(game);
                } else {
                    self.notify(result, "Local player setup saved.");
                }
            }
            None => {}
        }
    }

    fn dialogs(&mut self, ctx: &egui::Context) {
        if self.import_open {
            let mut open = true;
            let mut paths = None;
            let mut archive_paths = None;
            egui::Window::new("Add games")
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .default_width(470.0)
                .max_height((ctx.screen_rect().height() - 120.0).max(200.0))
                .vscroll(true)
                .show(ctx, |ui| {
                    ui.label("Choose a game file or a ZIP, 7z or RAR archive. Microsoft Defender scans it before MultiConsole saves a copy in your library.");
                    if let Some(store) = &self.store {
                        let selected = self.archive_profile.as_ref()
                            .and_then(|id| store.settings.profiles.iter().find(|p| &p.id == id))
                            .map_or("Auto-detect console", |p| frontend_core::system_name(&p.system));
                        egui::ComboBox::from_id_salt("archive-console").selected_text(selected).show_ui(ui, |ui| {
                            ui.selectable_value(&mut self.archive_profile, None, "Auto-detect console");
                            for p in store.settings.profiles.iter().filter(|p| frontend_core::supported_system(&p.system)) {
                                let label = format!("{} · {}", frontend_core::system_name(&p.system), p.name);
                                ui.selectable_value(&mut self.archive_profile, Some(p.id.clone()), label);
                            }
                        });
                    }
                    ui.small("For a disc set or a game folder, choose its console and import the complete archive.");
                    ui.collapsing("Supported formats", |ui| {
                        if let Some(store) = &self.store {
                            for p in store.settings.profiles.iter().filter(|p| {
                                frontend_core::supported_system(&p.system)
                                    && self.archive_profile.as_ref().is_none_or(|id| id == &p.id)
                            }) {
                                ui.label(format!("{} · {}", frontend_core::system_name(&p.system), p.extensions.join(", ")));
                            }
                        }
                    });
                    if ui.add(primary("Choose games or archives")).clicked() {
                        archive_paths = rfd::FileDialog::new().pick_files();
                    }
                    ui.add_space(8.0);
                    ui.collapsing("Use files in their current folder", |ui| {
                    ui.label("Choose an emulator, then add files or a folder. Files stay in place and are not scanned with Defender.");
                    if let Some(store) = &self.store {
                        egui::ComboBox::from_id_salt("import-profile")
                            .width(360.0)
                            .selected_text(
                                store
                                    .settings
                                    .profiles
                                    .iter()
                                    .find(|p| p.id == self.import_profile)
                                    .map_or_else(
                                        || "Select an emulator".to_owned(),
                                        |p| {
                                            format!(
                                                "{} / {}",
                                                frontend_core::system_name(&p.system),
                                                p.name
                                            )
                                        },
                                    ),
                            )
                            .show_ui(ui, |ui| {
                                for profile in store.settings.profiles.iter().filter(|p| frontend_core::supported_system(&p.system)) {
                                    ui.selectable_value(
                                        &mut self.import_profile,
                                        profile.id.clone(),
                                        format!(
                                            "{} / {}",
                                            frontend_core::system_name(&profile.system),
                                            profile.name
                                        ),
                                    );
                                }
                            });
                        if let Some(profile) = store
                            .settings
                            .profiles
                            .iter()
                            .find(|p| p.id == self.import_profile)
                        {
                            ui.label(
                                RichText::new(format!(
                                    "Supported extensions: {}",
                                    profile.extensions.join(", ")
                                ))
                                .color(MUTED),
                            );
                            ui.horizontal(|ui| {
                                if ui.add(primary("Choose files")).clicked() {
                                    paths = rfd::FileDialog::new()
                                        .add_filter("Game files", &profile.extensions)
                                        .pick_files();
                                }
                                if ui.button("Scan folder").clicked() {
                                    paths = rfd::FileDialog::new().pick_folder().map(|p| vec![p]);
                                }
                            });
                        }
                    }
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new("Files stay where they are. Duplicate imports are skipped.")
                            .size(12.0)
                            .color(MUTED),
                    );
                    });
                });
            self.import_open = open;
            if let Some(paths) = paths {
                self.import(paths, ctx);
            }
            if let Some(paths) = archive_paths {
                self.import_archives(paths, ctx);
            }
        }
        if let Some(editor) = &mut self.editor {
            let mut open = true;
            let mut save = false;
            egui::Window::new("Emulator")
                .open(&mut open)
                .collapsible(false)
                .default_width(550.0)
                .max_height((ctx.screen_rect().height() - 80.0).max(200.0))
                .show(ctx, |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt("emulator_editor")
                        .max_height((ui.available_height() - 55.0).max(100.0))
                        .show(ui, |ui| {
                            ui.label("Profile ID");
                            ui.add_enabled(
                                editor.original_id.is_none(),
                                egui::TextEdit::singleline(&mut editor.id).hint_text("gba-mgba"),
                            );
                            ui.label("Console");
                            ui.add_enabled_ui(editor.original_id.is_none(), |ui| {
                                egui::ComboBox::from_id_salt("profile-system")
                                    .selected_text(frontend_core::system_name(&editor.system))
                                    .show_ui(ui, |ui| {
                                        for system in emulator_core::SYSTEMS
                                            .iter()
                                            .filter(|s| frontend_core::supported_system(s.id))
                                        {
                                            ui.selectable_value(
                                                &mut editor.system,
                                                system.id.into(),
                                                system.name,
                                            );
                                        }
                                    });
                            });
                            ui.label("Display name");
                            ui.text_edit_singleline(&mut editor.name);
                            ui.label("File extensions (comma-separated, without dots)");
                            ui.text_edit_singleline(&mut editor.extensions);
                            ui.horizontal(|ui| {
                                ui.selectable_value(&mut editor.standalone, false, "Libretro core");
                                ui.selectable_value(
                                    &mut editor.standalone,
                                    true,
                                    "Standalone emulator",
                                );
                            });
                            path_field(
                                ui,
                                if editor.standalone {
                                    "Executable"
                                } else {
                                    "Core library"
                                },
                                &mut editor.path,
                                false,
                            );
                            if editor.standalone {
                                ui.label("Arguments: one per line. Use {rom} for the game path.");
                                ui.add(
                                    egui::TextEdit::multiline(&mut editor.args)
                                        .desired_rows(3)
                                        .desired_width(f32::INFINITY),
                                );
                            }
                        });
                    ui.separator();
                    if ui.add(primary("Save emulator")).clicked() {
                        save = true;
                    }
                });
            if save {
                let profile = editor.profile();
                let original = editor.original_id.clone();
                let result = (|| {
                    profile.validate()?;
                    let store = self.store.as_mut().ok_or("Library unavailable")?;
                    let mut settings = store.settings.clone();
                    if let Some(original) = original {
                        let target = settings
                            .profiles
                            .iter_mut()
                            .find(|p| p.id == original)
                            .ok_or("Profile no longer exists")?;
                        *target = profile;
                    } else {
                        settings.profiles.push(profile);
                    }
                    settings.validate()?;
                    frontend_core::save_json(&store.home.join("settings.json"), &settings)?;
                    store.settings = settings;
                    Ok(())
                })();
                if result.is_ok() {
                    open = false;
                }
                self.notify(result, "Emulator saved.");
            }
            if !open {
                self.editor = None;
            }
        }
        if let Some((path, contents)) = &mut self.log {
            let mut open = true;
            egui::Window::new("Game log")
                .open(&mut open)
                .default_size([850.0, 520.0])
                .show(ctx, |ui| {
                    ui.label(RichText::new(path.as_str()).size(11.0).color(MUTED));
                    ui.label("Last 128 KiB of the log (snapshot)");
                    egui::ScrollArea::both().show(ui, |ui| {
                        ui.add(
                            egui::TextEdit::multiline(contents)
                                .font(egui::TextStyle::Monospace)
                                .desired_width(f32::INFINITY)
                                .interactive(false),
                        );
                    });
                });
            if !open {
                self.log = None;
            }
        }
    }
}

fn path_field(ui: &mut egui::Ui, label: &str, value: &mut String, directory: bool) {
    ui.label(label);
    ui.horizontal(|ui| {
        ui.add(
            egui::TextEdit::singleline(value)
                .desired_width((ui.available_width() - 95.0).max(160.0)),
        );
        if ui.button("Browse...").clicked() {
            let path = if directory {
                rfd::FileDialog::new().pick_folder()
            } else {
                rfd::FileDialog::new().pick_file()
            };
            if let Some(path) = path {
                *value = path.display().to_string();
            }
        }
    });
}

impl eframe::App for App {
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.lan_play.shutdown();
    }
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.miis.busy() && ctx.input(|input| input.viewport().close_requested()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.notice = Some((
                "Wait for the Mii file check to finish before closing.".into(),
                false,
            ));
        }
        self.native_controls.poll();
        if self.native_controls.is_running() {
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
        }
        let pixels_per_point = ctx.pixels_per_point();
        self.display_height = ctx.input(|input| {
            let viewport = input.viewport();
            let pixels = viewport.monitor_size?.y * pixels_per_point;
            (pixels.is_finite() && pixels > 0.0).then_some(pixels.round() as u32)
        });
        if self.console_setup.busy() && ctx.input(|input| input.viewport().close_requested()) {
            self.console_setup.cancel();
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.notice = Some((
                "Finishing console setup cancellation. Close the window again when it has stopped."
                    .into(),
                false,
            ));
        }
        if self.importing.is_some()
            && self.import_is_archive
            && ctx.input(|input| input.viewport().close_requested())
        {
            self.import_control.cancel();
            self.close_after_import = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        }
        if let Some(result) = self.thumbnails.poll(ctx) {
            self.notify(result, "Cover saved.");
        }
        if self.artwork.poll(ctx) {
            self.thumbnails.refresh();
        }
        self.poll(ctx);
        if let Some(store) = &self.store {
            self.artwork.window(ctx, &store.home, &store.library.games);
        }
        if self.close_after_import && self.importing.is_none() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        let dropped: Vec<_> = ctx.input(|input| {
            input
                .raw
                .dropped_files
                .iter()
                .filter_map(|file| file.path.clone())
                .collect()
        });
        if !dropped.is_empty() {
            if !self.import_open {
                self.archive_profile = None;
            }
            self.import_archives(dropped, ctx);
        }
        if self.remote_tools.running() {
            ctx.request_repaint_after(Duration::from_millis(50));
        } else if self.session.is_some() || self.importing.is_some() || self.console_setup.busy() {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
        if let Some(error) = &self.startup_error {
            egui::CentralPanel::default().show(ctx, |ui| {
                section(
                    ui,
                    "Your library needs attention",
                    "The existing files have been preserved.",
                );
                ui.colored_label(Color32::LIGHT_RED, error);
                ui.label(
                    "Correct the settings or library file shown above, then reopen MultiConsole.",
                );
            });
            return;
        }
        self.sidebar(ctx);
        if self.page != Page::LanPlay || self.multiplayer_mode != crate::local_play::Mode::Local {
            self.local_play.stop_test();
        }
        if self.page == Page::Settings || self.updates.downloading() {
            self.controls_editor.stop_test();
            self.remote_tools.stop();
        }
        self.lan_play
            .set_pointer_game(self.session.as_ref().map(|s| s.id()).unwrap_or(0));
        self.lan_play.poll(self.session.is_some(), ctx);
        egui::TopBottomPanel::bottom("status")
            .frame(egui::Frame::new().fill(PANEL).inner_margin(12))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if self.lan_play.sharing() {
                        ui.colored_label(
                            ACCENT,
                            if self.lan_play.waiting_in_lobby() {
                                "LOBBY OPEN"
                            } else {
                                "SHARING GAME"
                            },
                        );
                        if ui
                            .add_enabled(self.lan_play.hosting(), egui::Button::new("Stop hosting"))
                            .clicked()
                        {
                            self.lan_play.stop(ctx);
                        }
                    }
                    if self.importing.is_some() {
                        ui.spinner();
                        if self.import_is_archive && ui.button("Cancel import").clicked() {
                            self.import_control.cancel();
                            if let Ok(mut text) = self.import_progress.lock() {
                                *text = "Cancelling import…".into();
                            }
                        }
                        ui.add(
                            egui::Label::new(
                                self.import_progress
                                    .lock()
                                    .map(|s| s.clone())
                                    .unwrap_or_else(|_| "Importing…".into()),
                            )
                            .truncate(),
                        );
                    } else if let Some(session) = &self.session {
                        ui.spinner();
                        ui.label(format!("Playing: {}", session.title));
                        let path = session.log_path.clone();
                        if ui.button("Game log").clicked() {
                            self.open_log(path);
                        }
                    } else {
                        ui.label(RichText::new("READY").size(11.0).color(ACCENT));
                        if self.page == Page::Library {
                            ui.label(
                                RichText::new("Drop games or archives to import")
                                    .size(12.0)
                                    .color(MUTED),
                            );
                        }
                        if let Some(path) = self.last_log.clone() {
                            if ui.button("Last game log").clicked() {
                                self.open_log(path);
                            }
                        }
                    }
                });
            });
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(BG).inner_margin(30))
            .show(ctx, |ui| {
                if let Some((message, error)) = &self.notice {
                    let mut dismiss = false;
                    egui::Frame::new()
                        .fill(if *error {
                            Color32::from_rgb(66, 31, 37)
                        } else {
                            Color32::from_rgb(27, 54, 48)
                        })
                        .corner_radius(7)
                        .inner_margin(10)
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                if ui.small_button("Dismiss").clicked() {
                                    dismiss = true;
                                }
                                if *error {
                                    ui.label("Unable to complete");
                                }
                            });
                            let (summary, details) =
                                message.split_once('\n').unwrap_or(("", message));
                            if !summary.is_empty() {
                                ui.label(summary);
                            }
                            egui::ScrollArea::vertical()
                                .id_salt(("notice-text", message))
                                .max_height(80.0)
                                .show(ui, |ui| {
                                    ui.label(details);
                                });
                        });
                    if dismiss {
                        self.notice = None;
                    }
                    ui.add_space(12.0);
                }
                match self.page {
                    Page::Library => self.library_page(ui),
                    Page::Profiles => self.profiles_page(ui),
                    Page::Miis => self.miis_page(ui),
                    Page::Settings => self.settings_page(ui),
                    Page::Controllers if self.updates.downloading() => { ui.label("Downloading update. Controller setup will be available when it finishes."); },
                    Page::Controllers => self.controllers_page(ui),
                    Page::LanPlay if self.updates.downloading() => { ui.label("Downloading update. Multiplayer will be available when it finishes."); },
                    Page::LanPlay => {
                        ui.heading("Multiplayer");
                        ui.add_enabled_ui(!self.lan_play.busy() && self.session.is_none(), |ui| {
                            ui.horizontal_wrapped(|ui| {
                                ui.selectable_value(&mut self.multiplayer_mode, crate::local_play::Mode::Local, "Local play");
                                ui.selectable_value(&mut self.multiplayer_mode, crate::local_play::Mode::Lan, "LAN · same network");
                                ui.selectable_value(&mut self.multiplayer_mode, crate::local_play::Mode::Online, "Online · Tailscale");
                            });
                        });
                        ui.label(match self.multiplayer_mode {
                            crate::local_play::Mode::Local => "Play together on this PC. Choose a game and assign your controllers.",
                            crate::local_play::Mode::Lan => "Play from separate PCs on the same home network. Only the host needs the game.",
                            crate::local_play::Mode::Online => "Play from separate PCs over the internet. Only the host needs the game.",
                        });
                        ui.separator();
                        if self.multiplayer_mode == crate::local_play::Mode::Local {
                            self.local_multiplayer(ui);
                        } else {
                        if let Some(store) = &self.store {
                            self.lan_play.select_network(&store.home, self.multiplayer_mode == crate::local_play::Mode::Online);
                            self.lan_play.header(ui);
                            let action = self.lan_play.show_page(
                                ui, store,
                                self.session.is_some() || self.native_controls.is_running() || self.console_setup.busy(),
                                &mut self.thumbnails,
                            );
                            match action {
                                Some(crate::lan_play::Action::ConnectWii) => {
                                    self.remote_tools.stop();
                                    self.lan_play.connect_wii(&store.home, ctx);
                                }
                                Some(crate::lan_play::Action::Library(id)) => {
                                    self.page = Page::Library;
                                    self.collection = Collection::All;
                                    self.system_filter = None;
                                    self.search.clear();
                                    self.selected = Some(id);
                                }
                                Some(crate::lan_play::Action::WiiControls) => {
                                    self.page = Page::Controllers;
                                    if self.controls_editor.editing() {
                                        self.notice = Some(("Save or cancel the current profile edit before opening Wii Remote setup.".into(), true));
                                    } else {
                                        self.controls_console = "wii".into();
                                        self.remote_test_page = true;
                                    }
                                    self.return_to_multiplayer = true;
                                }
                                Some(crate::lan_play::Action::Log(path)) => self.open_log(path),
                                Some(crate::lan_play::Action::StartRoomGame(game)) => {
                                    self.launch_mode(game, true);
                                    if let Some(session) = &self.session {
                                        self.lan_play.bind_room_game(
                                            session.id(),
                                            session.game_creation_time.clone().unwrap_or_default(),
                                            ctx,
                                        );
                                    } else {
                                        self.lan_play.abort_room_start(ctx);
                                    }
                                }
                                Some(crate::lan_play::Action::Host(game)) => {
                                    if self.lan_play.options.wii.is_some() {
                                        self.lan_play
                                            .open_wii_room(&self.store.as_ref().unwrap().home, ctx);
                                    } else {
                                        self.launch_mode(game, true);
                                        if let Some(session) = &self.session {
                                            self.lan_play.start_host(
                                                &self.store.as_ref().unwrap().home,
                                                session.id(),
                                                session
                                                    .game_creation_time
                                                    .clone()
                                                    .unwrap_or_default(),
                                                session
                                                    .game_input_token
                                                    .clone()
                                                    .unwrap_or_default(),
                                                ctx,
                                            );
                                        }
                                    }
                                }
                                None => {}
                            }
                        }
                        }
                    }
                }
            });
        if !matches!(self.page, Page::Controllers)
            || self.controls_console != "wii"
            || self.remote_test_page
        {
            self.wii_guide.cancel_capture();
        }
        self.dialogs(ctx);
        let safe_to_update = self.safe_to_update();
        if self.store.is_some() && self.updates.prompt(ctx, safe_to_update) {
            self.controls_editor.stop_test();
            self.local_play.stop_test();
            self.remote_tools.stop();
            self.page = Page::Settings;
        }
    }
}
