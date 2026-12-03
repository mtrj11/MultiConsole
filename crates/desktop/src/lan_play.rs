use eframe::egui;
use frontend_core::{
    guest_keyboard::{self, Layout},
    multiplayer::{self, LobbyOptions, PlayerLimit},
    remote_play::{self, Host, LobbyStatus, Pairing, Process},
    tailscale, Game, Result, Store,
};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::mpsc,
    time::{Duration, Instant},
};

enum Event {
    Room(frontend_core::wii_stream::Room),
    RoomJoined(
        frontend_core::wii_stream::Room,
        frontend_core::wii_stream::Endpoint,
        Option<tailscale::Target>,
    ),
    RoomPrepared(frontend_core::wii_stream::Room),
    RoomLeft,
    WiiConnected(frontend_core::wii_stream::Provider),
    WiiToolsReady,
    Hosted(Host),
    Requests(Vec<Pairing>),
    Approved,
    Stopped,
    Metadata(String, Result<Option<PlayerLimit>>),
    Lobby(LobbyStatus),
    LobbySaved(LobbyStatus),
    Joined(Process, Option<tailscale::Target>),
    KeyboardApplied,
    Network(tailscale::Status),
    Connection(tailscale::Connection),
    Setup(Process),
    Paired(Process, String, Option<tailscale::Target>),
}

pub enum Action {
    Host(Game),
    StartRoomGame(Game),
    Log(PathBuf),
    Library(String),
    WiiControls,
    ConnectWii,
}

pub struct LanPlay {
    room: Option<frontend_core::wii_stream::Room>,
    room_endpoint: Option<frontend_core::wii_stream::Endpoint>,
    room_seen: Instant,
    room_start: bool,
    viewer_attempted: bool,
    wii_provider: Option<frontend_core::wii_stream::Provider>,
    pointer_game_pid: u32,
    pub options: LobbyOptions,
    metadata: HashMap<String, Result<Option<PlayerLimit>>>,
    lobby: Option<LobbyStatus>,
    lobby_dirty: bool,
    lobby_refreshed: Instant,
    host: Option<Host>,
    stopping: bool,
    guest: Option<(Process, bool, Instant)>,
    setup: Option<Process>,
    worker: Option<mpsc::Receiver<Result<Event>>>,
    requests: Vec<Pairing>,
    request_index: usize,
    approve_pin: String,
    guest_pin: String,
    address: String,
    game_id: String,
    game_search: String,
    game_console: String,
    choosing_game: bool,
    join_tab: bool,
    hd: bool,
    status: String,
    error: bool,
    keyboard: Layout,
    keyboard_loaded: bool,
    keyboard_load_failed: bool,
    capturing: Option<usize>,
    keyboard_dirty: bool,
    keyboard_needs_apply: bool,
    internet: bool,
    network_loaded: bool,
    network: Option<tailscale::Status>,
    network_refreshed: Instant,
    allowed_peers: Vec<std::net::Ipv4Addr>,
    connection: Option<(tailscale::Connection, Instant)>,
    profiles: Option<tailscale::Profiles>,
    profiles_loaded: bool,
    profile_account: String,
    profile_name: String,
    active_target: Option<tailscale::Target>,
}
impl Default for LanPlay {
    fn default() -> Self {
        Self {
            room: None,
            room_endpoint: None,
            room_seen: Instant::now(),
            room_start: false,
            viewer_attempted: false,
            wii_provider: None,
            pointer_game_pid: 0,
            options: LobbyOptions::default(),
            metadata: HashMap::new(),
            lobby: None,
            lobby_dirty: false,
            lobby_refreshed: Instant::now(),
            host: None,
            stopping: false,
            guest: None,
            setup: None,
            worker: None,
            requests: Vec::new(),
            request_index: 0,
            approve_pin: String::new(),
            guest_pin: String::new(),
            address: String::new(),
            game_id: String::new(),
            game_search: String::new(),
            game_console: String::new(),
            choosing_game: true,
            join_tab: false,
            hd: true,
            status: "".into(),
            error: false,
            keyboard: Layout::default(),
            keyboard_loaded: false,
            keyboard_load_failed: false,
            capturing: None,
            keyboard_dirty: false,
            keyboard_needs_apply: false,
            internet: false,
            network_loaded: false,
            network: None,
            network_refreshed: Instant::now(),
            allowed_peers: Vec::new(),
            connection: None,
            profiles: None,
            profiles_loaded: false,
            profile_account: String::new(),
            profile_name: String::new(),
            active_target: None,
        }
    }
}
impl LanPlay {
    pub fn set_pointer_game(&mut self, pid: u32) {
        self.pointer_game_pid = pid;
    }
    pub fn has_unsaved_edits(&self) -> bool {
        self.keyboard_dirty
            || self.lobby_dirty
            || self.profiles.as_ref().is_some_and(|p| {
                p.get(&self.profile_account)
                    .map(|a| a.nickname.as_str())
                    .unwrap_or("")
                    != self.profile_name.trim()
            })
    }
    pub fn busy(&self) -> bool {
        self.host.is_some()
            || self.guest.is_some()
            || self.room_endpoint.is_some()
            || self.setup.is_some()
            || self.worker.is_some()
    }
    pub fn hosting(&self) -> bool {
        self.host.is_some()
    }
    pub fn waiting_in_lobby(&self) -> bool {
        self.host.as_ref().is_some_and(|h| h.waiting_room)
            && self.room.as_ref().is_none_or(|r| r.phase != "playing")
    }
    pub fn sharing(&self) -> bool {
        self.host.is_some() || self.stopping
    }
    fn clear_pairing_requests(&mut self) {
        self.requests.clear();
        self.request_index = 0;
        self.approve_pin.clear();
    }
    pub fn shutdown(&mut self) {
        if let (Some(endpoint), Some(room)) = (&self.room_endpoint, &self.room) {
            let _ = endpoint.leave(room);
        }
        self.wii_provider = None;
        if let Some(host) = self.host.take() {
            host.stop();
        }
        // Stop may already own the host on its worker. Allow its bounded graceful
        // cleanup to finish rather than ending the process with keys still held.
        if let Some(worker) = self.worker.take() {
            if let Ok(Ok(Event::Hosted(host))) = worker.recv_timeout(Duration::from_secs(4)) {
                host.stop();
            }
        }
    }
    fn feedback(&mut self, result: Result<()>, success: &str) {
        self.error = result.is_err();
        self.status = result.err().unwrap_or_else(|| success.into());
    }
    fn work(&mut self, ctx: &egui::Context, job: impl FnOnce() -> Result<Event> + Send + 'static) {
        let (send, recv) = mpsc::channel();
        self.worker = Some(recv);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            if let Err(mpsc::SendError(Ok(Event::Hosted(host)))) = send.send(job()) {
                host.stop();
            }
            ctx.request_repaint();
        });
    }
    pub fn open_wii_room(&mut self, home: &Path, ctx: &egui::Context) {
        let home = home.to_owned();
        let options = self.options.clone();
        let account = self
            .internet
            .then(|| self.network.as_ref().map(|s| s.account.clone()))
            .flatten();
        self.room = None;
        self.clear_pairing_requests();
        self.status = "Opening lobby…".into();
        self.work(ctx, move || {
            if let Some(account) = account {
                let state = tailscale::status()?;
                if !state.ready() || state.account != account {
                    return Err("Refresh your Tailscale connection before hosting.".into());
                }
            }
            Host::open_room(&home, options).map(Event::Hosted)
        });
    }
    pub fn room_token(&self) -> Option<String> {
        self.host
            .as_ref()
            .filter(|h| h.waiting_room)
            .map(|h| h.input_token.clone())
    }
    pub fn bind_room_game(&mut self, pid: u32, created: String, ctx: &egui::Context) {
        let Some(host) = &self.host else { return };
        let Some(room) = &self.room else { return };
        let api = host.api.clone();
        let revision = room.revision;
        self.work(ctx,move || {
            match api.room(Some(serde_json::json!({"action":"bind","pid":pid.to_string(),"created":created,"revision":revision}))) {
                Ok(room)=>Ok(Event::Room(room)),
                Err(error)=>{
                    if let Ok(room)=api.room(None) {
                        if room.phase=="playing" {return Ok(Event::Room(room));}
                        let _=api.room(Some(serde_json::json!({"action":"abort","revision":room.revision})));
                    }
                    Err(format!("Game sharing did not start: {error}. Close the game window, check player assignments, then Start game again."))
                }
            }
        });
    }
    pub fn abort_room_start(&mut self, ctx: &egui::Context) {
        let Some(host) = &self.host else { return };
        let api = host.api.clone();
        self.work(ctx, move || {
            let room = api.room(None)?;
            api.room(Some(
                serde_json::json!({"action":"abort","revision":room.revision}),
            ))
            .map(Event::Room)
        });
    }
    pub fn start_host(
        &mut self,
        home: &Path,
        game_pid: u32,
        creation: String,
        token: String,
        ctx: &egui::Context,
    ) {
        self.clear_pairing_requests();
        let home = home.to_owned();
        let options = self.options.clone();
        let internet = self.internet;
        let account = self.network.as_ref().map(|s| s.account.clone());
        self.lobby = None;
        self.lobby_dirty = false;
        self.status = "Starting your lobby…".into();
        self.error = false;
        self.work(ctx, move || {
            if internet {
                let current = tailscale::status()?;
                if !current.ready() || Some(&current.account) != account.as_ref() {
                    return Err(
                        "Tailscale account changed or disconnected. Refresh before hosting.".into(),
                    );
                }
            }
            Host::start(&home, game_pid, creation, token, options).map(Event::Hosted)
        });
    }
    pub fn stop(&mut self, ctx: &egui::Context) {
        self.wii_provider = None;
        self.room = None;
        self.room_start = false;
        self.clear_pairing_requests();
        if let Some(host) = self.host.take() {
            self.stopping = true;
            self.status = "Stopping game sharing…".into();
            self.work(ctx, move || {
                host.stop();
                Ok(Event::Stopped)
            });
        }
    }
    pub fn poll(&mut self, game_running: bool, ctx: &egui::Context) {
        if let Some(receiver) = &self.worker {
            match receiver.try_recv() {
                Ok(result) => {
                    self.worker = None;
                    match result {
                        Ok(Event::Room(room)) => {
                            self.room_seen = Instant::now();
                            self.room = Some(room);
                        }
                        Ok(Event::RoomPrepared(room)) => {
                            self.options.wii = Some(room.setup());
                            self.room = Some(room);
                            self.room_start = true;
                            self.room_seen = Instant::now();
                        }
                        Ok(Event::RoomJoined(room, endpoint, target)) => {
                            if let Some(provider) = &self.wii_provider {
                                if let Err(error) = provider.attach(endpoint.clone()) {
                                    self.feedback(Err(error), "");
                                }
                            }
                            self.room_seen = Instant::now();
                            self.room = Some(room);
                            self.room_endpoint = Some(endpoint);
                            self.active_target = target;
                            self.viewer_attempted = false;
                            self.status="In lobby. Connect your remotes, choose free player slots, then wait for the host.".into();
                            self.error = false;
                        }
                        Ok(Event::RoomLeft) => {
                            self.status =
                                "You left the lobby. Your player slots are available again.".into();
                            self.error = false;
                        }
                        Ok(Event::WiiToolsReady) => {
                            self.status = "Wii connection tools verified.".into();
                            self.error = false;
                        }
                        Ok(Event::WiiConnected(provider)) => {
                            self.wii_provider = Some(provider);
                            self.status = "Wii Remote connection started.".into();
                        }
                        Ok(Event::Network(status)) => {
                            self.network_refreshed = Instant::now();
                            let changed = self
                                .network
                                .as_ref()
                                .is_some_and(|s| s.account != status.account);
                            if changed {
                                self.wii_provider = None;
                                self.allowed_peers.clear();
                                self.connection = None;
                                self.address.clear();
                                self.guest = None;
                                self.wii_provider = None;
                                self.active_target = None;
                                self.room_endpoint = None;
                                self.room = None;
                                self.guest_pin.clear();
                                self.stop(ctx);
                            }
                            let same_peer = |ip| {
                                status.peer(ip).ok().is_some_and(|peer| {
                                    self.network
                                        .as_ref()
                                        .and_then(|old| old.peer(ip).ok())
                                        .is_some_and(|old| old.id == peer.id)
                                })
                            };
                            self.allowed_peers.retain(|ip| same_peer(*ip));
                            if self.network.is_some()
                                && remote_play::address_syntax(&self.address)
                                    .ok()
                                    .is_some_and(|ip| !same_peer(ip))
                            {
                                self.address.clear();
                                self.connection = None;
                            }
                            if self.host.is_none() && self.guest.is_none() {
                                self.status = if status.ready() {
                                    "Tailscale is connected. Select your friend or host below."
                                        .into()
                                } else {
                                    format!("Tailscale: {}. Open Tailscale to connect or sign in, then refresh.",status.state)
                                };
                            }
                            self.error = false;
                            if changed {
                                self.status="Tailscale identity changed. Sharing stopped; select your friend and reconnect.".into();
                            }
                            self.network = Some(status);
                        }
                        Ok(Event::Connection(check)) => {
                            self.status = if check.reachable.len()==3 { "Tunnel replied and streaming TCP ports are reachable. Pairing and gameplay still need testing." } else { "Tunnel replied, but some streaming ports are closed. Start hosting and check the host's permissions and Tailscale access policy." }.into();
                            self.error = false;
                            self.connection = Some((check, Instant::now()));
                        }
                        Ok(Event::Setup(process)) => {
                            self.setup = Some(process);
                        }
                        Ok(Event::Paired(process, pin, target)) => {
                            self.active_target = target;
                            self.guest_pin = pin;
                            self.guest = Some((process, true, Instant::now()));
                            self.status =
                                "Pairing started. Approve this PC's PIN on the host.".into();
                            self.error = false;
                        }
                        Ok(Event::Joined(process, target)) => {
                            self.active_target = target;
                            self.guest = Some((process, false, Instant::now()));
                            self.status = "Joined. Click the stream for keyboard/gamepad play, or open Wii Remotes below for motion controls. Ctrl+Alt+Shift+Q disconnects.".into();
                            self.error = false;
                            self.keyboard_dirty = false;
                            self.keyboard_needs_apply = false;
                        }
                        Ok(Event::KeyboardApplied) => {
                            self.status = "Your keyboard controls are saved and applied. Return to the stream to play.".into();
                            self.keyboard_dirty = false;
                            self.keyboard_needs_apply = false;
                            self.error = false;
                        }
                        Ok(Event::Hosted(host)) => {
                            if self.options.wii.is_some() {
                                if let Some(provider) = &self.wii_provider {
                                    if let Err(error) = provider.attach(
                                        frontend_core::wii_stream::Endpoint::Host(host.api.clone()),
                                    ) {
                                        self.feedback(Err(error), "");
                                    }
                                }
                            }
                            self.host = Some(host);
                            self.status = if self.waiting_in_lobby() { "Lobby open. Friends can join and assign their remotes before you start the game." } else { "Hosting. Give friends your selected network address; approve their pairing PIN below." }.into();
                            if !game_running && !self.host.as_ref().is_some_and(|h| h.waiting_room)
                            {
                                self.stop(ctx);
                            }
                        }
                        Ok(Event::Metadata(id, result)) => {
                            self.metadata.insert(id, result);
                        }
                        Ok(Event::LobbySaved(status)) => {
                            self.lobby = Some(status);
                            self.lobby_dirty = false;
                            self.status = "Player assignments saved.".into();
                        }
                        Ok(Event::Lobby(status)) => {
                            if !status.capture_alive
                                && !self.host.as_ref().is_some_and(|h| h.waiting_room)
                            {
                                self.stop(ctx);
                            } else if self.lobby_dirty {
                                if let Some(lobby) = &mut self.lobby {
                                    if let (Some(draft), Some(live)) = (&mut lobby.wii, &status.wii)
                                    {
                                        draft.devices = live.devices.clone();
                                    }
                                    for player in &mut lobby.players {
                                        player.connected = status.players.iter().any(|live| {
                                            !player.uuid.is_empty()
                                                && live.uuid == player.uuid
                                                && live.connected
                                        });
                                    }
                                    lobby.clients = status.clients;
                                }
                            } else {
                                self.lobby = Some(status);
                            }
                            self.lobby_refreshed = Instant::now();
                        }
                        Ok(Event::Requests(requests)) => {
                            self.clear_pairing_requests();
                            self.requests = requests;
                            self.status = if self.requests.is_empty() { "No pending requests. On the guest PC, click Pair with host, then refresh here." } else { "Check the requesting PC, then enter the PIN shown on that PC." }.into();
                        }
                        Ok(Event::Approved) => {
                            self.clear_pairing_requests();
                            self.status =
                                "Paired. The guest can now join the lobby or running game.".into();
                        }
                        Ok(Event::Stopped) => {
                            self.clear_pairing_requests();
                            self.stopping = false;
                            self.status = if !game_running {
                                "Lobby closed. You can open another lobby or play from Library."
                            } else if self.options.wii.is_some() {
                                "Sharing and online Wii controls stopped. Close the game and launch it from Library to use your local controller setup."
                            } else {
                                "Game sharing stopped. The host game can continue locally."
                            }.into()
                        }
                        Err(error) => self.feedback(Err(error), ""),
                    }
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.worker = None;
                    self.stopping = false;
                    self.feedback(
                        Err("Streaming worker stopped unexpectedly. Check the host log.".into()),
                        "",
                    );
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        if let Some(host) = &mut self.host {
            match host.process.poll() {
                Ok(Some(status)) => {
                    self.host = None;
                    self.wii_provider = None;
                    self.worker = None;
                    self.clear_pairing_requests();
                    self.feedback(
                        Err(format!("Streaming host exited ({status}). Open host log.")),
                        "",
                    );
                }
                Err(error) => {
                    self.host = None;
                    self.wii_provider = None;
                    self.worker = None;
                    self.clear_pairing_requests();
                    self.feedback(Err(error), "");
                }
                Ok(None) => {
                    if !game_running
                        && (!host.waiting_room
                            || self.room.as_ref().is_some_and(|r| r.phase == "playing"))
                    {
                        self.stop(ctx);
                    }
                }
            }
        }
        if let Some(process) = &mut self.setup {
            match process.poll() {
                Ok(Some(status)) => {
                    self.setup = None;
                    self.feedback(
                        if status.success() {
                            Ok(())
                        } else {
                            Err("Setup did not finish. Open setup log for the reason.".into())
                        },
                        "Setup finished. For Tailscale, open its client to sign in if needed, then Refresh PCs. Details are in the setup log.",
                    );
                }
                Err(error) => {
                    self.setup = None;
                    self.feedback(Err(error), "");
                }
                Ok(None) => {}
            }
        }
        if let Some((process, pairing, started)) = &mut self.guest {
            let pairing = *pairing;
            let timed_out = pairing && started.elapsed() > Duration::from_secs(120);
            match process.poll() {
                Ok(Some(status)) => {
                    self.finish_guest_view(pairing);
                    self.feedback(if status.success() { Ok(()) } else { Err(format!("Guest connection ended ({status}). Open guest log; check pairing, host address and Private-network firewall permission.")) },
                        if pairing { "Pairing window closed. If the host confirmed pairing, click Join game." } else { "Disconnected. The game is still running on the host." });
                }
                Err(error) => {
                    self.finish_guest_view(pairing);
                    self.feedback(Err(error), "");
                }
                Ok(None) if timed_out => {
                    self.finish_guest_view(pairing);
                    self.feedback(Err("Pairing timed out. Start pairing again on the guest and refresh requests on the host.".into()), "");
                }
                Ok(None) => {}
            }
        }
        self.poll_guest_room(ctx);
        if let Some(provider) = &self.wii_provider {
            let pid = self
                .guest
                .as_ref()
                .filter(|(_, pair, _)| !pair)
                .map(|(p, _, _)| p.id())
                .unwrap_or(if self.host.is_some() && game_running {
                    self.pointer_game_pid
                } else {
                    0
                });
            provider.set_mouse_window(pid);
        }
        if self.busy() {
            ctx.request_repaint_after(Duration::from_millis(200));
        }
        if self.internet
            && (self.host.is_some() || self.guest.is_some() || self.room_endpoint.is_some())
            && self.worker.is_none()
            && self.setup.is_none()
            && self.network_refreshed.elapsed() > Duration::from_secs(15)
        {
            self.network_refreshed = Instant::now();
            self.work(ctx, || tailscale::status().map(Event::Network));
        }
        if self.worker.is_none() && self.lobby_refreshed.elapsed() > Duration::from_secs(2) {
            if let Some(host) = &self.host {
                let api = host.api.clone();
                self.lobby_refreshed = Instant::now();
                if host.waiting_room {
                    self.work(ctx, move || api.room(None).map(Event::Room));
                } else {
                    self.work(ctx, move || api.lobby().map(Event::Lobby));
                }
            }
        }
    }

    fn finish_guest_view(&mut self, pairing: bool) {
        self.guest = None;
        if !pairing && self.room_endpoint.is_none() {
            self.wii_provider = None;
        }
    }

    fn poll_guest_room(&mut self, ctx: &egui::Context) {
        if self.worker.is_none()
            && self.room_endpoint.is_some()
            && self.lobby_refreshed.elapsed() > Duration::from_secs(2)
        {
            if let (Some(endpoint), Some(room)) = (&self.room_endpoint, &self.room) {
                let endpoint = endpoint.clone();
                let body = room.request("poll");
                self.lobby_refreshed = Instant::now();
                self.work(ctx, move || endpoint.room(body).map(Event::Room));
            }
        }
        if self.room_endpoint.is_some() && self.room_seen.elapsed() > Duration::from_secs(12) {
            self.wii_provider = None;
            self.guest = None;
            self.room_endpoint = None;
            self.room = None;
            self.active_target = None;
            self.feedback(
                Err("Lobby connection expired. Rejoin and choose your player slots again.".into()),
                "",
            );
        }
    }
    fn lobby_editor(&mut self, ui: &mut egui::Ui) {
        let Some(lobby) = &mut self.lobby else {
            return;
        };
        let clients = lobby.clients.clone();
        if let Some(wii) = &mut lobby.wii {
            ui.strong("Wii player assignments");
            ui.label("Choose a PC, then its remote for each player. One PC can supply several players. Player lights update when you apply assignments.");
            for (index, slot) in wii.slots.iter_mut().enumerate() {
                ui.add_enabled_ui(wii.mask & (1 << index) != 0, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.strong(format!("Player {}", index + 1));
                        let previous = slot.uuid.clone();
                        let name = if slot.uuid == "@host" {
                            "This PC"
                        } else {
                            clients
                                .iter()
                                .find(|c| c.uuid == slot.uuid)
                                .map(|c| c.name.as_str())
                                .unwrap_or("Choose PC")
                        };
                        egui::ComboBox::from_id_salt(("wii_owner", index))
                            .selected_text(name)
                            .show_ui(ui, |ui| {
                                ui.selectable_value(&mut slot.uuid, String::new(), "Unassigned");
                                ui.selectable_value(&mut slot.uuid, "@host".into(), "This PC");
                                for client in clients.iter().filter(|c| c.enabled) {
                                    ui.selectable_value(
                                        &mut slot.uuid,
                                        client.uuid.clone(),
                                        &client.name,
                                    );
                                }
                            });
                        if previous != slot.uuid {
                            slot.device.clear();
                            self.lobby_dirty = true;
                        }
                        let old = slot.device.clone();
                        let label = if slot.device.is_empty() {
                            "Choose remote".into()
                        } else {
                            format!("Remote {}", slot.device.chars().take(8).collect::<String>())
                        };
                        egui::ComboBox::from_id_salt(("wii_device", index))
                            .selected_text(label)
                            .show_ui(ui, |ui| {
                                ui.selectable_value(&mut slot.device, String::new(), "Unassigned");
                                for device in wii.devices.iter().filter(|d| d.uuid == slot.uuid) {
                                    ui.selectable_value(
                                        &mut slot.device,
                                        device.device.clone(),
                                        format!(
                                            "{} · {}",
                                            device.device.chars().take(8).collect::<String>(),
                                            if device.fresh {
                                                "Ready"
                                            } else {
                                                "No fresh input"
                                            }
                                        ),
                                    );
                                }
                            });
                        if old != slot.device {
                            self.lobby_dirty = true;
                        }
                        if wii
                            .devices
                            .iter()
                            .any(|d| d.uuid == slot.uuid && d.device == slot.device && d.fresh)
                        {
                            ui.colored_label(egui::Color32::LIGHT_GREEN, "Receiving input");
                            if let Some(device) = wii
                                .devices
                                .iter()
                                .find(|d| d.uuid == slot.uuid && d.device == slot.device)
                            {
                                if self.options.wii.as_ref().is_some_and(|s| s.nunchuk[index]) {
                                    if device.nunchuk_motion {
                                        ui.label("Nunchuk ready");
                                    } else {
                                        ui.colored_label(
                                            egui::Color32::LIGHT_YELLOW,
                                            if device.nunchuk {
                                                "Nunchuk: waiting for motion"
                                            } else {
                                                "Plug in Nunchuk"
                                            },
                                        );
                                    }
                                }
                            }
                        } else {
                            ui.label("Waiting for remote");
                        }
                    });
                });
            }
            let duplicate = wii
                .slots
                .iter()
                .enumerate()
                .any(|(i, s)| !s.device.is_empty() && wii.slots[..i].iter().any(|o| o == s));
            if duplicate {
                ui.colored_label(egui::Color32::LIGHT_RED,"A remote can control only one player. Choose a different remote for the duplicate slot.");
            }
            if ui
                .add_enabled(
                    self.lobby_dirty && !duplicate && self.worker.is_none(),
                    egui::Button::new("Apply Wii player assignments"),
                )
                .clicked()
            {
                if let Some(host) = &self.host {
                    let api = host.api.clone();
                    let slots = wii.slots.clone();
                    self.work(ui.ctx(), move || {
                        api.set_wii_slots(&slots).map(Event::LobbySaved)
                    });
                }
            }
            ui.small("Reconnections keep the assigned device identity. Missing devices release buttons, motion and pointing; they never take another player's slot.");
            return;
        }
        let mut changed = false;
        ui.group(|ui| {
            ui.strong("Guest assignments");
            ui.small("New guests take the next open slot. Reconnecting guests keep their slot. Choose names to rearrange players, then save.");
            for player in &mut lobby.players {
                ui.add_enabled_ui(player.enabled, |ui| { ui.horizontal(|ui| {
                    ui.label(format!("Player {}", player.player));
                    let name = clients.iter().find(|c| c.uuid == player.uuid).map(|c| c.name.as_str()).unwrap_or("Next guest to join");
                    egui::ComboBox::from_id_salt(("lobby_person", player.player)).selected_text(name).show_ui(ui, |ui| {
                        changed |= ui.selectable_value(&mut player.uuid, String::new(), "Next guest to join").changed();
                        for client in &clients { if client.enabled { changed |= ui.selectable_value(&mut player.uuid, client.uuid.clone(), &client.name).changed(); } }
                    });
                    let before = player.controller;
                    input_choice(ui, ("lobby_device", player.player), &mut player.controller);
                    changed |= before != player.controller;
                    ui.label(if !player.enabled { "Closed" } else if player.connected { "Connected" } else { "Waiting" });
                }); });
            }
        });
        self.lobby_dirty |= changed;
        let mut seen = std::collections::HashSet::new();
        let unique = lobby
            .players
            .iter()
            .all(|p| p.uuid.is_empty() || seen.insert(p.uuid.clone()));
        if !unique {
            ui.colored_label(
                egui::Color32::YELLOW,
                "Assign each guest to one player slot.",
            );
        }
        if ui
            .add_enabled(
                self.lobby_dirty && unique && self.worker.is_none(),
                egui::Button::new("Save player assignments"),
            )
            .clicked()
        {
            if let Some(host) = &self.host {
                let api = host.api.clone();
                let players = lobby.players.clone();
                self.work(ui.ctx(), move || {
                    api.set_lobby(&players).map(Event::LobbySaved)
                });
            }
        }
    }

    pub fn header(&mut self, ui: &mut egui::Ui) {
        if self.error {
            ui.colored_label(egui::Color32::LIGHT_RED, &self.status);
        } else if !self.status.is_empty() {
            ui.label(&self.status);
        }
        if self.worker.is_some() || self.setup.is_some() {
            ui.spinner();
        }
    }

    pub fn select_network(&mut self, home: &Path, internet: bool) {
        if !self.network_loaded {
            let prefs = tailscale::Preferences::load(home);
            self.internet = prefs.internet;
            self.address = prefs.address;
            self.hd = !self.internet;
            self.network_loaded = true;
        }
        if self.internet != internet && !self.busy() {
            self.internet = internet;
            self.address.clear();
            self.connection = None;
            self.hd = !internet;
            if let Err(error) = (tailscale::Preferences {
                internet,
                address: self.address.clone(),
            })
            .save(home)
            {
                self.feedback(Err(error), "");
            }
        }
    }

    pub fn show_page(
        &mut self,
        ui: &mut egui::Ui,
        store: &Store,
        game_running: bool,
        thumbnails: &mut crate::thumbnails::Thumbnails,
    ) -> Option<Action> {
        if !store.library.games.iter().any(|g| g.id == self.game_id) {
            self.choosing_game = true;
        }
        if self.choosing_game && !self.join_tab && !self.hosting() && self.room_endpoint.is_none() {
            let mut action = None;
            ui.horizontal_wrapped(|ui| {
                ui.selectable_value(&mut self.join_tab, false, "Host game");
                ui.selectable_value(&mut self.join_tab, true, "Join game");
                if ui.button("Connect Wii Remotes").clicked() {
                    action = Some(Action::WiiControls);
                }
                if !self.game_id.is_empty() && ui.button("Back to player setup").clicked() {
                    self.choosing_game = false;
                }
            });
            ui.strong("Choose a game");
            ui.add_enabled_ui(!self.busy() && !game_running, |ui| {
                self.game_picker(ui, store, thumbnails);
            });
            action
        } else {
            egui::ScrollArea::vertical()
                .id_salt(("remote_multiplayer", self.internet))
                .auto_shrink([false, false])
                .show(ui, |ui| self.show(ui, store, game_running))
                .inner
        }
    }

    fn show(&mut self, ui: &mut egui::Ui, store: &Store, game_running: bool) -> Option<Action> {
        if self.room_start {
            self.room_start = false;
            if let Some(game) = store.library.games.iter().find(|g| g.id == self.game_id) {
                return Some(Action::StartRoomGame(game.clone()));
            }
            self.abort_room_start(ui.ctx());
        }
        if self.room_endpoint.is_some()
            && self.room.as_ref().is_some_and(|r| r.phase == "playing")
            && !self.viewer_attempted
            && self.guest.is_none()
            && self.worker.is_none()
        {
            self.viewer_attempted = true;
            self.begin_join(ui.ctx(), &store.home);
        }
        if self.room_endpoint.is_none() {
            self.load_keyboard(&store.home);
        }
        if !self.network_loaded {
            let prefs = tailscale::Preferences::load(&store.home);
            self.internet = prefs.internet;
            self.hd = !self.internet;
            self.address = prefs.address;
            self.network_loaded = true;
        }
        let previous_network = (self.internet, self.address.clone());
        let mut action = None;
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.join_tab, false, "Host game");
            ui.selectable_value(&mut self.join_tab, true, "Join game");
        });
        let installed = remote_play::client_installed(&store.home);
        let tools_ready = if self.join_tab {
            installed
        } else {
            remote_play::installed(&store.home)
        };
        egui::CollapsingHeader::new(if tools_ready {
            "Setup and troubleshooting"
        } else {
            if self.join_tab { "Install join tools" } else { "Install hosting tools" }
        })
        .id_salt(("multiplayer_setup", self.join_tab))
        .default_open(!tools_ready)
        .show(ui, |ui| {
            ui.label("Joining needs only join tools. Hosting also needs the selected console and hosting tools.");
            if self.wii_connected() {
                ui.small("Disconnect Wii Remotes before repairing tools.");
            }
            if self.join_tab && ui
                .add_enabled(
                    !self.busy() && !game_running && !self.wii_connected(),
                    egui::Button::new(if installed {
                        "Repair join tools"
                    } else {
                        "Install join tools"
                    }),
                )
                .clicked()
            {
                match remote_play::setup_client(&store.home) {
                    Ok(p) => {
                        self.setup = Some(p);
                        self.status = "Installing join tools…".into();
                        self.error = false;
                    }
                    Err(e) => self.feedback(Err(e), ""),
                }
            }
            if !self.join_tab && ui.add_enabled(!self.busy() && !game_running && !self.wii_connected(),
                egui::Button::new(if remote_play::game_only_installed(&store.home) { "Repair hosting tools" } else { "Install hosting tools" })).clicked() {
                match remote_play::setup(&store.home, false) {
                    Ok(p) => { self.setup = Some(p); self.status = "Installing hosting tools…".into(); self.error = false; }
                    Err(e) => self.feedback(Err(e), ""),
                }
            }
            if !self.join_tab && !self.internet
                && ui
                    .add_enabled(
                        remote_play::installed(&store.home) && !self.busy() && !game_running,
                        egui::Button::new("Enable LAN hosting…"),
                    )
                    .clicked()
            {
                match remote_play::setup(&store.home, true) {
                    Ok(p) => {
                        self.setup = Some(p);
                        self.status =
                            "Approve the Windows prompt to allow hosting on Private networks only."
                                .into();
                        self.error = false;
                    }
                    Err(e) => self.feedback(Err(e), ""),
                }
            }
            if !self.join_tab && !self.internet {
                ui.label(
                    "Set your home network to Private in Windows before enabling LAN hosting.",
                );
            }
            ui.horizontal_wrapped(|ui| {
                for (name, path) in [
                    ("Setup log", "setup.log"),
                    ("Firewall log", "firewall.log"),
                    ("Host log", "host/sunshine.log"),
                    ("Pairing log", "pair.log"),
                    ("Guest log", "join.log"),
                ] {
                    if ui.small_button(name).clicked() {
                        action = Some(Action::Log(
                            remote_play::runtime_root(&store.home).join(path),
                        ));
                    }
                }
            });
        });
        ui.separator();

        ui.label(if self.join_tab {
            "Enter the host's address, pair once, then join. Only the host needs the console and game."
        } else {
            "Choose a game and player slots, then start hosting. Friends join from their own PCs."
        });
        ui.add_space(8.0);
        if self.internet {
            self.internet_setup(ui, store, game_running, &mut action);
            ui.separator();
        }
        if !self.join_tab {
            if let Some(ip) = if self.internet {
                self.network
                    .as_ref()
                    .filter(|s| s.ready())
                    .and_then(|s| s.ip)
            } else {
                remote_play::local_address()
            } {
                ui.horizontal(|ui| {
                    ui.label(format!(
                        "Your {} address: {ip}",
                        if self.internet { "Tailscale" } else { "LAN" }
                    ));
                    if ui.small_button("Copy address").clicked() {
                        ui.ctx().copy_text(ip.to_string());
                    }
                });
                if !self.internet {
                    ui.small("Share this address with friends on your home network.");
                }
            }
            if self.hosting() {
                let game_title = store
                    .library
                    .games
                    .iter()
                    .find(|g| g.id == self.game_id)
                    .map(|g| g.title.as_str())
                    .unwrap_or("Current game");
                ui.strong(format!("{game_title} · {} players", self.options.players));
                if self.options.wii.is_none() {
                    ui.label(format!(
                        "Player 1 · You (host) · {}",
                        if self.options.use_console_profile {
                            "Saved console profile".into()
                        } else {
                            self.options
                                .host_controller
                                .map_or("Keyboard".into(), |i| format!("Controller {}", i + 1))
                        }
                    ));
                }
                if self.options.wii.is_some() && self.wii_connection_panel(ui, true) {
                    action = Some(Action::ConnectWii);
                }
                if self.host.as_ref().is_some_and(|h| h.waiting_room) {
                    self.room_editor(ui, game_running);
                } else {
                    self.lobby_editor(ui);
                }
                ui.separator();
            }
            if !self.hosting() {
                let previous_game = self.game_id.clone();
                let games: Vec<_> = store.library.games.iter().collect();
                if !games.iter().any(|g| g.id == self.game_id) {
                    self.game_id = games
                        .iter()
                        .find(|g| multiplayer_unavailable(g, store).is_none())
                        .or(games.first())
                        .map(|g| g.id.clone())
                        .unwrap_or_default();
                }
                ui.strong("1. Choose a game");
                if ui
                    .add_enabled(
                        !self.busy() && !game_running,
                        egui::Button::new("Change game"),
                    )
                    .clicked()
                {
                    self.choosing_game = true;
                }
                let selected = games.iter().find(|g| g.id == self.game_id);
                if selected.is_some_and(|g| g.system == "wii") {
                    self.options.wii.get_or_insert_with(Default::default);
                    self.options.use_console_profile = false;
                } else {
                    self.options.wii = None;
                }
                let unavailable = selected.and_then(|g| multiplayer_unavailable(g, store));
                let hostable = selected.is_some() && unavailable.is_none();
                if let Some(game) = selected {
                    ui.strong(format!("Selected: {}", game.title));
                }
                if let Some(reason) = unavailable {
                    ui.colored_label(egui::Color32::LIGHT_YELLOW, reason);
                    ui.horizontal_wrapped(|ui| {
                        if let Some(game) = selected {
                            if ui.button("Show in Library").clicked() {
                                action = Some(Action::Library(game.id.clone()));
                            }
                            if game.system == "wii" && ui.button("Connect Wii Remotes").clicked() {
                                action = Some(Action::WiiControls);
                            }
                        }
                    });
                }
                if previous_game != self.game_id {
                    self.options.manual_limit = None;
                }
                if !self.busy() && hostable {
                    if let Some(game) = games.iter().find(|g| g.id == self.game_id) {
                        if !self.metadata.contains_key(&game.id) {
                            let game = (*game).clone();
                            self.work(ui.ctx(), move || {
                                Ok(Event::Metadata(
                                    game.id.clone(),
                                    multiplayer::player_limit(&game),
                                ))
                            });
                        }
                    }
                }
                let limit = self
                    .metadata
                    .get(&self.game_id)
                    .and_then(|value| value.as_ref().ok())
                    .and_then(|value| value.as_ref())
                    .cloned();
                if !hostable {
                    ui.small("You can play this game locally from Library.");
                } else if let Some(limit) = &limit {
                    ui.label(format!(
                        "Supports {} player{} on one console",
                        limit.players,
                        if limit.players == 1 { "" } else { "s" }
                    ));
                    ui.collapsing("Player count details", |ui| {
                        ui.small(format!("{} · {}", limit.source, limit.matched_id));
                    });
                    if let Some(note) = limit.note {
                        ui.colored_label(egui::Color32::YELLOW, note);
                    }
                } else if !self.metadata.contains_key(&self.game_id) {
                    ui.label("Checking this game's player limit…");
                } else {
                    ui.label("Choose the player limit supported by this game's multiplayer mode.");
                    ui.add_enabled_ui(!self.busy(), |ui| {
                        egui::ComboBox::from_id_salt("manual_player_limit")
                            .selected_text(self.options.manual_limit.map_or(
                                "Select player limit".into(),
                                |n| {
                                    if n == 1 {
                                        "1 player".into()
                                    } else {
                                        format!("Up to {n} players")
                                    }
                                },
                            ))
                            .show_ui(ui, |ui| {
                                for n in 1..=4 {
                                    ui.selectable_value(
                                        &mut self.options.manual_limit,
                                        Some(n),
                                        format!("Up to {n} players"),
                                    );
                                }
                            });
                    });
                }
                ui.add_space(8.0);
                ui.strong("2. Player slots");
                ui.add_enabled_ui(hostable && !self.busy() && !game_running, |ui| {
                    ui.horizontal(|ui| {
                        ui.label("Total players:");
                        for count in 2..=4 {
                            let allowed = limit
                                .as_ref()
                                .map(|m| m.players)
                                .or(self.options.manual_limit)
                                .is_some_and(|n| count <= n);
                            ui.add_enabled_ui(allowed, |ui| {
                                ui.selectable_value(
                                    &mut self.options.players,
                                    count,
                                    count.to_string(),
                                );
                            });
                        }
                    });
                    if let Some(wii)=&mut self.options.wii {
                        crate::wii_cards::grid(ui, "host_wii_cards", |ui, index| {
                            let active = index < self.options.players as usize;
                            crate::wii_cards::remote(ui, active, false);
                            if !active { ui.label("Not playing"); return; }
                            let local = &mut wii.local[index];
                            ui.horizontal_wrapped(|ui|{
                                ui.selectable_value(local,true,"This PC");
                                ui.selectable_value(local,false,"Friend's PC");
                            });
                            ui.small("Choose a remote in the lobby");
                        });
                        ui.small("Assign Wii Remotes after opening the lobby.");
                        ui.label("Nunchuks are optional. Plug or unplug them during play as the game requires.");
                        ui.small("Online Wii is experimental; physical controller testing is pending.");
                        if let Err(error)=wii.validate(self.options.players){ui.colored_label(egui::Color32::LIGHT_YELLOW,error);}
                    } else { ui.horizontal(|ui| {
                        ui.label("Player 1 · You (host)");
                        ui.checkbox(
                            &mut self.options.use_console_profile,
                            "Use saved console profile",
                        );
                    });
                    if self.options.use_console_profile {
                        let saved = selected
                            .and_then(|game| store.settings.console_controls.console(&game.system))
                            .and_then(|c| c.profile(0));
                        ui.label(
                            saved
                                .map(|p| format!("{} · {}", p.name, p.device.label()))
                                .unwrap_or(
                                    "Choose and save a Player 1 profile in Controls first.".into(),
                                ),
                        );
                        if saved.is_some_and(|p| p.device != frontend_core::control_profiles::Device::Keyboard) {
                            let controller = self.options.host_controller.get_or_insert(0);
                            egui::ComboBox::from_id_salt("saved_profile_host_controller")
                                .selected_text(format!("Host controller {}", *controller + 1)).show_ui(ui, |ui| {
                                    for index in 0..4 { ui.selectable_value(controller, index, format!("Host controller {}", index + 1)); }
                                });
                            ui.small("Select the controller you will use while hosting.");
                        }
                        ui.small(
                            "Uses Player 1 only. Online play currently supports one player per PC.",
                        );
                    } else {
                        ui.horizontal(|ui| {
                            let mut controller =
                                self.options.host_controller.map_or(-1, |i| i as i8);
                            input_choice(ui, "host_input", &mut controller);
                            self.options.host_controller =
                                (controller >= 0).then_some(controller as u8);
                        });
                    }
                    for index in 0..3 {
                        ui.add_enabled_ui(index + 2 <= self.options.players as usize, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(format!("Player {} · Friend", index + 2));
                                input_choice(
                                    ui,
                                    ("guest_input", index),
                                    &mut self.options.guest_controllers[index],
                                );
                                if index + 2 > self.options.players as usize {
                                    ui.small("Slot closed");
                                }
                            });
                        });
                    }
                    }
                });
                if self.options.wii.is_none() {
                    ui.small(
                        "N64 and GameCube: one player per PC. Wii: up to four players across PCs.",
                    );
                }
                ui.collapsing("Controller help", |ui| {
                if self.options.wii.is_some() {
                    ui.label("Connect and assign remotes in the lobby. Each display used for pointing needs a powered sensor bar.");
                } else {
                ui.label("Connect controllers before joining. Each player selects their controller on their own PC.");
                ui.small("Controller numbers are selected manually. Hardware testing is pending.");
                }
            });
                let count_valid = multiplayer::validate_player_count(
                    self.options.players,
                    limit.as_ref(),
                    self.options.manual_limit,
                )
                .and_then(|()| {
                    self.options
                        .wii
                        .as_ref()
                        .map_or(Ok(()), |w| w.validate(self.options.players))
                });
                if hostable {
                    if let Err(message) = &count_valid {
                        ui.colored_label(egui::Color32::YELLOW, message);
                    }
                }
                ui.add_space(8.0);
                ui.strong(if self.options.wii.is_some() {
                    "3. Open lobby"
                } else {
                    "3. Start hosting"
                });
                if self.options.wii.is_some() {
                    ui.label("Friends can join before the game starts. Up to 3 guest PCs, 4 players total.");
                }
                ui.label("Only game video and audio are shared. Play continues while minimized.");
                ui.collapsing("How remote play works", |ui| {
                ui.label("The host runs the game. Everyone shares its screen. Select multiplayer or split-screen in the game.");
                ui.label("Closing the game or launcher ends the session. Stop hosting disconnects guests but leaves the game running.");
                ui.small("Video is captured at 720p; 1080p output is upscaled.");
            });
                if ui
                    .add_enabled(
                        hostable
                            && installed
                            && (!self.internet || self.network.as_ref().is_some_and(|s| s.ready()))
                            && remote_play::game_only_installed(&store.home)
                            && count_valid.is_ok()
                            && self.metadata.contains_key(&self.game_id)
                            && !self.busy()
                            && !game_running
                            && !games.is_empty(),
                        egui::Button::new(if self.options.wii.is_some() {
                            "Open lobby"
                        } else {
                            "Start hosting"
                        }),
                    )
                    .clicked()
                {
                    if let Some(game) = games.iter().find(|g| g.id == self.game_id) {
                        action = Some(Action::Host((*game).clone()));
                    }
                }
                if !remote_play::game_only_installed(&store.home) {
                    ui.colored_label(
                        egui::Color32::YELLOW,
                        "Install hosting tools above to host a game.",
                    );
                }
                if game_running && !self.hosting() && self.worker.is_none() {
                    ui.small("Close the running game before starting a new hosted session.");
                }
            }
            if self.hosting() {
                if ui.button("Stop hosting").clicked() {
                    self.stop(ui.ctx());
                }
                if ui
                    .add_enabled(
                        self.worker.is_none(),
                        egui::Button::new("Refresh pairing requests"),
                    )
                    .clicked()
                {
                    let api = self.host.as_ref().unwrap().api.clone();
                    self.work(ui.ctx(), move || api.pairings().map(Event::Requests));
                }
                if !self.requests.is_empty() {
                    let selected = &self.requests[self.request_index];
                    let previous_index = self.request_index;
                    egui::ComboBox::from_id_salt("lan_pairing")
                        .selected_text(format!("{} ({})", selected.name, selected.address))
                        .show_ui(ui, |ui| {
                            for (i, request) in self.requests.iter().enumerate() {
                                ui.selectable_value(
                                    &mut self.request_index,
                                    i,
                                    format!("{} ({})", request.name, request.address),
                                );
                            }
                        });
                    if self.request_index != previous_index {
                        self.approve_pin.clear();
                    }
                    ui.horizontal(|ui| {
                        ui.label("PIN shown on guest PC:");
                        ui.add(
                            egui::TextEdit::singleline(&mut self.approve_pin)
                                .char_limit(4)
                                .desired_width(90.0),
                        );
                    });
                    if ui
                        .add_enabled(
                            self.worker.is_none()
                                && remote_play::validate_pin(&self.approve_pin).is_ok(),
                            egui::Button::new("Approve connection"),
                        )
                        .clicked()
                    {
                        let api = self.host.as_ref().unwrap().api.clone();
                        let pairing = self.requests[self.request_index].clone();
                        let pin = self.approve_pin.clone();
                        self.work(ui.ctx(), move || {
                            api.approve(&pairing, &pin).map(|_| Event::Approved)
                        });
                    }
                }
            }
        } else {
            ui.horizontal(|ui| {
                ui.label(if self.internet {
                    "Host's Tailscale address:"
                } else {
                    "Host's LAN address:"
                });
                ui.add_enabled(
                    !self.busy(),
                    egui::TextEdit::singleline(&mut self.address)
                        .hint_text(if self.internet {
                            "100.x.x.x"
                        } else {
                            "192.168.1.20"
                        })
                        .desired_width(180.0),
                );
            });
            ui.label("First connection: pair with the host and ask them to approve your PIN.");
            ui.checkbox(&mut self.hd, "1080p output (upscaled)");
            let ready = installed && !self.busy() && !game_running && self.selected_address_ready();
            if !installed {
                ui.colored_label(
                    egui::Color32::YELLOW,
                    "Install join tools above. No console or game download is needed.",
                );
            } else if game_running && !self.busy() {
                ui.small("Close your running game before joining.");
            } else if !self.busy() && !self.selected_address_ready() {
                ui.small(if self.internet {
                    "Select an online friend or enter their Tailscale address."
                } else {
                    "Enter the host’s LAN address to continue."
                });
            }
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(ready, egui::Button::new("Pair with host"))
                    .clicked()
                {
                    let home = store.home.clone();
                    let address = self.address.clone();
                    let hd = self.hd;
                    let target = self.selected_target();
                    self.work(ui.ctx(), move || {
                        let target = target?;
                        if let Some(target) = &target {
                            target.validate()?;
                        }
                        let pin = remote_play::new_pin()?;
                        let child = remote_play::client(&home, &address, Some(&pin), hd)?;
                        Ok(Event::Paired(child, pin, target))
                    });
                }
                if ui
                    .add_enabled(ready, egui::Button::new("Join Wii lobby"))
                    .clicked()
                {
                    let home = store.home.clone();
                    let address = self.address.clone();
                    let target = self.selected_target();
                    self.work(ui.ctx(), move || {
                        let target = target?;
                        if let Some(t) = &target {
                            t.validate()?;
                        }
                        let endpoint = frontend_core::wii_stream::Endpoint::guest(&home, &address)?;
                        let room = endpoint.room(serde_json::json!({"action":"join"}))?;
                        Ok(Event::RoomJoined(room, endpoint, target))
                    });
                }
                if ui
                    .add_enabled(ready, egui::Button::new("Join N64 / GameCube"))
                    .clicked()
                {
                    self.begin_join(ui.ctx(), &store.home);
                }
            });
            if self.guest.as_ref().is_some_and(|(_, pair, _)| *pair) {
                ui.heading(format!("Pairing PIN: {}", self.guest_pin));
            }
            let leave_label = if self.guest.as_ref().is_some_and(|(_, pairing, _)| *pairing) {
                "Cancel pairing"
            } else if self.room_endpoint.is_some() {
                "Close game view"
            } else {
                "Leave game"
            };
            if self.guest.is_some() && ui.button(leave_label).clicked() {
                let pairing = self.guest.as_ref().is_some_and(|(_, pairing, _)| *pairing);
                self.finish_guest_view(pairing);
                if self.room_endpoint.is_none() {
                    self.active_target = None;
                }
                self.status = if self.room_endpoint.is_some() {
                    "Game view closed; your controllers remain connected."
                } else {
                    "You left the session. The host can keep playing."
                }
                .into();
            }
            ui.small("Click inside the game view to use keyboard controls.");
            if self.room_endpoint.is_some() {
                self.room_editor(ui, game_running);
                if self.room.as_ref().is_some_and(|r| r.phase == "playing")
                    && self.guest.is_none()
                    && ui
                        .add_enabled(self.worker.is_none(), egui::Button::new("Open game view"))
                        .clicked()
                {
                    self.begin_join(ui.ctx(), &store.home);
                }
                if ui
                    .add_enabled(self.worker.is_none(), egui::Button::new("Leave lobby"))
                    .clicked()
                {
                    self.wii_provider = None;
                    self.guest = None;
                    self.active_target = None;
                    if let (Some(endpoint), Some(room)) =
                        (self.room_endpoint.take(), self.room.take())
                    {
                        self.work(ui.ctx(), move || {
                            endpoint.leave(&room).map(|_| Event::RoomLeft)
                        });
                    }
                }
            } else {
                self.keyboard_editor(ui, &store.home);
            }
        }
        ui.separator();
        if self.options.wii.is_none() {
            ui.collapsing("Host keyboard controls · N64 / GameCube", |ui| {
                ui.label("Keyboard controls for this hosted game.");
                egui::Grid::new("lan_key_help")
                    .striped(true)
                    .show(ui, |ui| {
                        for row in [
                            ("Action", "N64", "GameCube"),
                            ("Start", "Enter", "Enter"),
                            ("Main stick", "I / J / K / L", "I / J / K / L"),
                            ("A / B", "Z / X", "X / Z"),
                            (
                                "C buttons / C stick",
                                "Top-row 8 / 4 / 5 / 6",
                                "Top-row 8 / 4 / 5 / 6",
                            ),
                            ("Triggers", "Q / W · Z trigger E", "E / R · Z button W"),
                            ("Other buttons", "", "X: S · Y: A · soft triggers: T / Y"),
                            ("D-pad", "Arrow keys", "Arrow keys"),
                        ] {
                            ui.label(row.0);
                            ui.label(row.1);
                            ui.label(row.2);
                            ui.end_row();
                        }
                    });
                ui.label("Select multiplayer in the game. Keep the host PC unlocked.");
            });
        }
        if previous_network != (self.internet, self.address.clone()) {
            if let Err(error) = (tailscale::Preferences {
                internet: self.internet,
                address: self.address.clone(),
            })
            .save(&store.home)
            {
                self.feedback(Err(error), "");
            }
        }
        if self.join_tab || (!self.hosting() && self.options.wii.is_some()) {
            ui.separator();
            if self.wii_connection_panel(
                ui,
                !game_running || self.hosting() || self.room_endpoint.is_some(),
            ) {
                action = Some(Action::ConnectWii);
            }
        }
        action
    }

    pub fn connect_wii(&mut self, home: &Path, ctx: &egui::Context) {
        if self.worker.is_some() || self.wii_provider.is_some() {
            return;
        }
        let home = home.to_owned();
        let host = self.host.as_ref().map(|h| h.api.clone());
        let address = self.address.clone();
        let room_endpoint = self.room_endpoint.clone();
        let joined = self.guest.as_ref().is_some_and(|(_, pairing, _)| !pairing);
        self.work(ctx, move || {
            let endpoint = if let Some(api) = host {
                Some(frontend_core::wii_stream::Endpoint::Host(api))
            } else if let Some(endpoint) = room_endpoint {
                Some(endpoint)
            } else if joined {
                Some(frontend_core::wii_stream::Endpoint::guest(&home, &address)?)
            } else {
                None
            };
            match endpoint {
                Some(endpoint) => frontend_core::wii_stream::Provider::start(&home, endpoint),
                None => frontend_core::wii_stream::Provider::discover(&home),
            }
            .map(Event::WiiConnected)
        });
    }

    pub fn wii_connected(&self) -> bool {
        self.wii_provider.is_some()
    }

    pub fn wii_in_lobby(&self) -> bool {
        self.host.is_some() || self.room_endpoint.is_some()
    }

    pub fn release_wii_for_local_game(&mut self) {
        // Drop waits for the helper to exit before Dolphin opens the same devices.
        self.wii_provider = None;
    }

    pub fn install_wii_tools(&mut self, home: &Path, ctx: &egui::Context) {
        if self.busy() || self.wii_connected() {
            return;
        }
        let home = home.to_owned();
        self.work(ctx, move || {
            remote_play::prepare_wii_connection_tools(&home).map(|_| Event::WiiToolsReady)
        });
    }

    fn room_editor(&mut self, ui: &mut egui::Ui, game_running: bool) {
        let Some(room) = self.room.clone() else {
            ui.label("Opening lobby…");
            return;
        };
        let endpoint = if let Some(host) = &self.host {
            frontend_core::wii_stream::Endpoint::Host(host.api.clone())
        } else if let Some(endpoint) = &self.room_endpoint {
            endpoint.clone()
        } else {
            return;
        };
        ui.heading(match room.phase.as_str() {
            "playing" => "Now playing",
            "starting" => "Starting game…",
            _ => "Game lobby",
        });
        ui.label(format!(
            "{} / 3 guest PCs · up to {} players",
            room.clients,
            room.mask.count_ones()
        ));
        ui.small("Choose a free slot for each local player, then select their remote. Hold A to identify it.");
        let samples = self
            .wii_provider
            .as_ref()
            .map(|p| p.snapshot().samples)
            .unwrap_or_default();
        let mut request = None;
        let editable = self.worker.is_none() && room.phase != "starting";
        crate::wii_cards::grid(ui, "wii_lobby_cards", |ui, i| {
            let slot = &room.slots[i];
            let active = room.mask & (1 << i) != 0;
            let sample = samples
                .iter()
                .find(|s| slot.uuid == room.you && s.device == slot.device && s.age_ms < 250);
            crate::wii_cards::remote(ui, active, sample.is_some_and(|s| s.nunchuk_connected));
            if !active {
                ui.label("Not playing");
                return;
            }
            let mine = slot.uuid == room.you;
            let owner = if slot.uuid.is_empty() {
                "Available".into()
            } else if mine {
                "This PC".into()
            } else if slot.uuid == "@host" {
                "Host PC".into()
            } else {
                format!("Friend {}", slot.uuid.chars().take(8).collect::<String>())
            };
            ui.label(owner);
            if slot.uuid.is_empty() {
                if ui
                    .add_enabled(editable, egui::Button::new("Claim slot"))
                    .clicked()
                {
                    request = Some(room.claim(i, "", true, false));
                }
            } else if mine {
                let mut device = slot.device.clone();
                ui.add_enabled_ui(editable, |ui| {
                    egui::ComboBox::from_id_salt(("room_device", i))
                        .width(ui.available_width().min(230.0))
                        .selected_text(if device.is_empty() {
                            "Choose remote".into()
                        } else {
                            format!("Remote {}", device.chars().take(8).collect::<String>())
                        })
                        .show_ui(ui, |ui| {
                            for sample in &samples {
                                let used = room.slots.iter().enumerate().any(|(j, s)| {
                                    j != i && s.uuid == room.you && s.device == sample.device
                                });
                                ui.add_enabled_ui(!used && sample.age_ms < 250, |ui| {
                                    ui.selectable_value(
                                        &mut device,
                                        sample.device.clone(),
                                        format!(
                                            "Remote {}{}",
                                            sample.device.chars().take(8).collect::<String>(),
                                            if sample.buttons & 8 != 0 {
                                                " · A pressed"
                                            } else {
                                                ""
                                            }
                                        ),
                                    );
                                });
                            }
                        });
                    if ui.small_button("Release slot").clicked() {
                        request = Some(room.claim(i, "", true, true));
                    }
                });
                if device != slot.device {
                    request = Some(room.claim(i, &device, true, false));
                }
                if samples.is_empty() {
                    ui.small("Connect a Wii Remote to select it here.");
                }
            }
            if !slot.uuid.is_empty() {
                crate::wii_cards::status(
                    ui,
                    slot.ready,
                    if slot.ready {
                        "Controller ready"
                    } else if slot.device.is_empty() {
                        "Select a controller"
                    } else {
                        "Waiting for controller input"
                    },
                );
            }
        });
        if let Some(body) = request {
            self.work(ui.ctx(), move || endpoint.room(body).map(Event::Room));
            return;
        }
        if self.host.is_some() && room.phase == "waiting" {
            let ready = room
                .slots
                .iter()
                .enumerate()
                .filter(|(i, _)| room.mask & (1 << i) != 0)
                .all(|(_, s)| s.ready);
            if ui
                .add_enabled(
                    ready && !game_running && self.worker.is_none(),
                    egui::Button::new("Start game"),
                )
                .clicked()
            {
                let mut body = room.request("start");
                body["revision"] = room.revision.into();
                self.work(ui.ctx(), move || {
                    endpoint.room(body).map(Event::RoomPrepared)
                });
            }
            if !ready {
                ui.small("Assign a connected controller to every player to start.");
            }
        } else if room.phase == "waiting" {
            ui.label("Waiting for the host to start the game.");
        }
    }

    pub fn wii_connection_panel(&mut self, ui: &mut egui::Ui, can_connect: bool) -> bool {
        let mut connect = false;
        egui::CollapsingHeader::new("Wii Remotes").default_open(true).show(ui,|ui|{
            ui.label("Connect and test up to four remotes before starting a game.");
            ui.label("Press 1 + 2 to reconnect. For first pairing, press the red SYNC button inside the battery cover.");
            if self.error { ui.colored_label(egui::Color32::LIGHT_RED, &self.status); }
            if self.worker.is_some() || self.setup.is_some() { ui.spinner(); }
            ui.collapsing("Connection help", |ui| {
                ui.label("Close other Wii emulators before connecting. All four lights mean connected and unassigned; one light marks the assigned player.");
                ui.label("If a previously paired remote will not reconnect with 1 + 2, remove only that Nintendo remote in Windows Bluetooth settings, then use red SYNC to pair again.");
                ui.label("DolphinBar: select Mode 4 and press SYNC on the bar and remote. Otherwise use Windows Bluetooth with a powered sensor bar.");
                ui.label("Use a sensor bar or mouse pointing on each PC. Different PCs can use different adapters.");
                ui.small("Online Wii is experimental. Physical Remote Plus and DolphinBar testing is pending.");
            });
            let mut stop=false;
            if let Some(provider)=&self.wii_provider {
                ui.ctx().request_repaint_after(Duration::from_millis(50));
                ui.label(provider.status());
                let snapshot=provider.snapshot();ui.label(snapshot.status);
                for sample in snapshot.samples {
                    if provider.mouse_device().as_deref() == Some(&sample.device) && sample.age_ms >= 250 {
                        ui.small("Mouse pointing is waiting for this remote to reconnect.");
                    }
                    ui.horizontal_wrapped(|ui|{
                        ui.strong(format!("Remote {}",sample.device.chars().take(8).collect::<String>()));
                        if sample.age_ms>=250 {ui.label("Waiting for input");}
                        else {
                            if sample.buttons&8!=0 {ui.colored_label(egui::Color32::LIGHT_GREEN,"A pressed");}
                            ui.label(format!("{} IR points",sample.ir.iter().flatten().count()));
                            if sample.gyro_valid { ui.label("MotionPlus active"); }
                            ui.label(format!("Buttons: {}", wii_buttons(sample.buttons)));
                            if sample.accel_valid { ui.label(format!("Motion: {:.2}, {:.2}, {:.2} g", sample.accel[0], sample.accel[1], sample.accel[2])); }
                        }
                    });
                    if self.room_endpoint.is_some() || self.host.is_some() {
                        let mut mouse = provider.mouse_device().as_deref() == Some(&sample.device);
                        if ui.checkbox(&mut mouse, "Use mouse for pointing").changed() {
                            provider.set_mouse_device(if mouse {Some(sample.device.clone())} else {None});
                        }
                        if mouse {
                            ui.small("Move the mouse over the game. Buttons and motion stay on this remote. One mouse can point for one player.");
                            let mut standard = provider.mouse_standard();
                            ui.horizontal(|ui| {
                                ui.label("Game picture:");
                                ui.selectable_value(&mut standard, false, "Widescreen (16:9)");
                                ui.selectable_value(&mut standard, true, "Standard (4:3)");
                            });
                            provider.set_mouse_standard(standard);
                        }
                    }
                    ui.indent((&sample.device,"nunchuk"),|ui|{
                        if sample.age_ms>=250 {ui.label("Nunchuk: waiting for controller input");}
                        else if !sample.nunchuk_connected {ui.label("Nunchuk: not attached");}
                        else if !sample.nunchuk_accel_valid || sample.nunchuk_age_ms>=250 {
                            ui.colored_label(egui::Color32::LIGHT_YELLOW,"Nunchuk: waiting for input");
                            ui.small("If input does not resume, reconnect the Nunchuk.");
                        } else {
                            ui.colored_label(egui::Color32::LIGHT_GREEN,"Nunchuk: ready");
                            ui.label(format!("C: {}   Z: {}   Stick: {:.0}% / {:.0}%",if sample.nunchuk_buttons&2!=0{"pressed"}else{"released"},if sample.nunchuk_buttons&1!=0{"pressed"}else{"released"},sample.stick[0]*100.0,sample.stick[1]*100.0));
                            ui.label(format!("Nunchuk motion: {:.2}, {:.2}, {:.2} g",sample.nunchuk_accel[0],sample.nunchuk_accel[1],sample.nunchuk_accel[2]));
                        }
                    });
                    ui.separator();
                }
                ui.small("Hold A to identify a remote. Player slots are assigned in the lobby or game.");
                stop=ui.button("Disconnect remotes").clicked();
            } else {
                let ready=can_connect && self.worker.is_none() && self.setup.is_none();
                if ui.add_enabled(ready,egui::Button::new("Connect remotes")).clicked() {
                    connect = true;
                }
                ui.small(if can_connect { "No game, lobby or Tailscale sign-in is needed to connect." } else { "Close the local game before connecting here. The running game manages its remotes." });
            }
            if stop {self.wii_provider=None;}
        });
        connect
    }

    fn game_picker(
        &mut self,
        ui: &mut egui::Ui,
        store: &Store,
        thumbnails: &mut crate::thumbnails::Thumbnails,
    ) {
        ui.small("N64, GameCube and Wii");
        ui.horizontal_wrapped(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.game_search)
                    .hint_text("Search games…")
                    .desired_width(220.0),
            );
            egui::ComboBox::from_id_salt("multiplayer_console")
                .selected_text(if self.game_console.is_empty() {
                    "All consoles"
                } else {
                    frontend_core::system_name(&self.game_console)
                })
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.game_console, String::new(), "All consoles");
                    let mut systems: Vec<_> = store
                        .library
                        .games
                        .iter()
                        .map(|g| g.system.as_str())
                        .collect();
                    systems.sort_unstable();
                    systems.dedup();
                    for system in systems {
                        ui.selectable_value(
                            &mut self.game_console,
                            system.to_owned(),
                            frontend_core::system_name(system),
                        );
                    }
                });
            if (!self.game_search.is_empty() || !self.game_console.is_empty())
                && ui.small_button("Clear filters").clicked()
            {
                self.game_search.clear();
                self.game_console.clear();
            }
        });
        let query = self.game_search.trim().to_lowercase();
        let mut games: Vec<_> = store
            .library
            .games
            .iter()
            .filter(|g| {
                (self.game_console.is_empty() || g.system == self.game_console)
                    && g.title.to_lowercase().contains(&query)
            })
            .collect();
        games.sort_by_cached_key(|g| g.title.to_lowercase());
        if games.is_empty() {
            ui.label(if store.library.games.is_empty() {
                "Your library is empty. Add games from Library to get started."
            } else {
                "No games match. Clear the filters or try another title."
            });
            return;
        }
        let gap = 12.0;
        let available = (ui.available_width() - 12.0).max(1.0);
        let columns = ((available + gap) / (160.0 + gap)).floor().max(1.0) as usize;
        let width = ((available - gap * (columns - 1) as f32) / columns as f32).min(230.0);
        let row_height = width * 0.62 + 80.0;
        egui::ScrollArea::vertical()
            .id_salt("multiplayer_game_cards")
            .auto_shrink([false, false])
            .max_height(ui.available_height())
            .show_rows(ui, row_height, games.len().div_ceil(columns), |ui, rows| {
                let first = rows.start * columns;
                let last = (rows.end * columns).min(games.len());
                thumbnails.visible_games(games[first..last].iter().map(|g| g.id.clone()));
                for row in rows {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = gap;
                        for game in &games[row * columns..((row + 1) * columns).min(games.len())] {
                            let texture =
                                thumbnails.get(&game.id, &game.path, &store.home, ui.ctx());
                            let reason = multiplayer_unavailable(game, store);
                            ui.push_id(&game.id, |ui| {
                                ui.allocate_ui_with_layout(
                                    egui::vec2(width, row_height),
                                    egui::Layout::top_down(egui::Align::Min),
                                    |ui| {
                                        let response = crate::cartridges::body(
                                            ui,
                                            game,
                                            width,
                                            self.game_id == game.id,
                                            texture.as_ref(),
                                        )
                                        .on_hover_text(format!(
                                            "{}\n{}",
                                            game.title,
                                            reason.unwrap_or(
                                                "Select this game to set up your lobby."
                                            )
                                        ));
                                        let keyboard = response.has_focus()
                                            && ui.input(|i| {
                                                i.key_pressed(egui::Key::Enter)
                                                    || i.key_pressed(egui::Key::Space)
                                            });
                                        if response.clicked() || keyboard {
                                            if self.game_id != game.id {
                                                self.options.manual_limit = None;
                                            }
                                            self.game_id = game.id.clone();
                                            self.choosing_game = false;
                                        }
                                        ui.small(if reason.is_some() {
                                            "Remote play unavailable"
                                        } else if self.game_id == game.id {
                                            "Selected"
                                        } else {
                                            "Select game"
                                        });
                                    },
                                );
                            });
                        }
                    });
                }
            });
    }

    fn selected_target(&self) -> Result<Option<tailscale::Target>> {
        if !self.internet {
            remote_play::lan_address(&self.address)?;
            return Ok(None);
        }
        let status = self
            .network
            .as_ref()
            .ok_or("Refresh your Tailscale connection first.")?;
        tailscale::Target::from_status(status, remote_play::address_syntax(&self.address)?)
            .map(Some)
    }

    fn begin_join(&mut self, ctx: &egui::Context, home: &Path) {
        if self.room_endpoint.is_some() {
            let target = self.selected_target();
            let home = home.to_owned();
            let address = self.address.clone();
            let hd = self.hd;
            self.status = "Opening the game view. Your Wii controls stay connected.".into();
            self.work(ctx, move || {
                let target = target?;
                if let Some(t) = &target {
                    t.validate()?;
                }
                remote_play::client_with_mouse(&home, &address, None, hd, true)
                    .map(|child| Event::Joined(child, target))
            });
            return;
        }
        self.wii_provider = None;
        self.load_keyboard(home);
        if self.keyboard_load_failed {
            self.feedback(Err("Saved keyboard controls could not be loaded. Review and explicitly save controls before joining; your file was preserved.".into()),"");
            return;
        }
        if let Err(error) = self.save_keyboard(home) {
            self.feedback(Err(error), "");
            return;
        }
        let target = self.selected_target();
        let home = home.to_owned();
        let address = self.address.clone();
        let hd = self.hd;
        let layout = self.keyboard.clone();
        self.status = "Checking the host identity and applying your keyboard controls…".into();
        self.work(ctx, move || {
            let target = target?;
            if let Some(target) = &target {
                target.validate()?;
            }
            remote_play::prepare_client(&home, &address)?;
            guest_keyboard::apply(&home, &address, &layout)?;
            if let Some(target) = &target {
                target.validate()?;
            }
            remote_play::client(&home, &address, None, hd).map(|child| Event::Joined(child, target))
        });
    }

    fn selected_address_ready(&self) -> bool {
        if self.internet {
            remote_play::address_syntax(&self.address)
                .ok()
                .is_some_and(|ip| {
                    tailscale::is_address(ip)
                        && self.network.as_ref().is_some_and(|s| s.peer(ip).is_ok())
                })
        } else {
            remote_play::lan_address(&self.address).is_ok()
        }
    }

    fn internet_setup(
        &mut self,
        ui: &mut egui::Ui,
        store: &Store,
        game_running: bool,
        action: &mut Option<Action>,
    ) {
        let connected = self.network.as_ref().is_some_and(|s| s.ready());
        egui::CollapsingHeader::new(if connected { "Online setup · Tailscale connected" } else { "Online setup · connect Tailscale" })
            .id_salt("online_setup").default_open(!connected).show(ui, |ui| {
        ui.strong("1. Connect each PC");
        ui.label("Install Tailscale on each PC and sign in. Friends can use separate accounts.");
        ui.small("On Windows, Tailscale runs beside the clock. Click the ^ arrow, then right-click its dotted icon to sign in or connect. A separate window may not open.");
        let installed = tailscale::executable().is_some();
        ui.horizontal_wrapped(|ui| {
            if ui.add_enabled(!installed && !self.busy() && !game_running,egui::Button::new("Install Tailscale")).clicked() {
                let home=store.home.clone();
                self.status="Preparing the Tailscale installer. Approve the Windows installation prompt.".into(); self.error=false;
                self.work(ui.ctx(),move || tailscale::setup(&home,None).map(Event::Setup));
            }
            if ui.add_enabled(installed,egui::Button::new("Start Tailscale tray app")).clicked() {
                self.feedback(tailscale::open_client(),"Tailscale runs beside the Windows clock. Click ^, then right-click its dotted icon. Refresh PCs after connecting.");
            }
            if ui.add_enabled(installed && self.worker.is_none() && self.setup.is_none(),egui::Button::new("Refresh PCs")).clicked() {
                self.connection=None;
                self.work(ui.ctx(),||tailscale::status().map(Event::Network));
            }
            if ui.small_button("Tailscale setup log").clicked() { *action=Some(Action::Log(store.home.join("remote-play/tailscale-setup.log"))); }
            if ui.add_enabled(!self.busy() && !game_running,egui::Button::new("Remove online hosting access…")).on_hover_text("Removes this app's online hosting firewall rules. Tailscale device sharing remains active until you revoke it in Tailscale.").clicked() {
                let home=store.home.clone();
                self.status="Removing online hosting access. Windows may request approval.".into();
                self.work(ui.ctx(),move || tailscale::setup(&home,Some(&[])).map(Event::Setup));
            }
        });
        if let Some(status) = &self.network {
            ui.label(if status.ready() { "Connected · ready to find friends" } else { "Not connected · use Tailscale's tray menu, then Refresh PCs" });
            if !status.tun {
                ui.small("The Windows Tailscale network adapter must be active. Userspace-only mode is unsupported.");
            }
        } else if installed {
            ui.label("Refresh PCs to discover this PC and available friends.");
        }
        ui.strong("2. Link your PCs once");
        ui.label("Same account? Connect both PCs and click Refresh PCs.");
        ui.label("Different accounts: the host opens Tailscale devices below, selects this PC and chooses Share. The friend accepts that invitation with their own account, then both click Refresh PCs.");
        ui.hyperlink_to("Tailscale devices · open in browser","https://console.tailscale.com/admin/machines");
        ui.small("Sign in with the account used in the tray app. This page lists your PCs and their online status.");
        ui.strong("3. Host or join");
        ui.label(if self.join_tab { "Choose the host PC below. Pair with host once, give them the PIN, then join." } else { "Select which friends can connect below and allow hosting. Choose your game, then approve each friend's pairing PIN." });
        ui.collapsing("Connection help and permissions",|ui| {
            ui.hyperlink_to("Sharing instructions","https://tailscale.com/docs/features/sharing");
            ui.label("Share this PC only. The app does not enable subnet routing, an exit node, or public port forwarding. Tailscale account policies and any existing firewall rules still apply; this setup does not remove broader access you previously granted.");
            ui.hyperlink_to("Restrict your Tailscale access policy","https://tailscale.com/docs/features/access-control");
            ui.small("Game ports: TCP 47984, 47989, 48010; UDP 47998–48000. Do not grant remote access to administration port 47990.");
        });
        });
        if let Some(status) = self.network.clone().filter(|s| s.ready()) {
            self.friends_ui(ui, store, &status, game_running);
            if status.peers.is_empty() {
                ui.label("No PCs found. Share a PC in Tailscale or accept an invitation, then refresh. IPv6-only connections are not supported yet.");
            }
            if self.join_tab {
                ui.add_enabled_ui(self.guest.is_none() && self.worker.is_none(), |ui| {
                    egui::ComboBox::from_id_salt("tailscale_host")
                        .selected_text(
                            status
                                .peers
                                .iter()
                                .find(|p| p.ip.to_string() == self.address)
                                .map(|p| format!("{} · {}", p.name, p.ip))
                                .unwrap_or("Choose the host PC".into()),
                        )
                        .show_ui(ui, |ui| {
                            for peer in &status.peers {
                                ui.add_enabled_ui(peer.online, |ui| {
                                    if ui
                                        .selectable_value(
                                            &mut self.address,
                                            peer.ip.to_string(),
                                            format!(
                                                "{} · {}{}",
                                                peer.name,
                                                peer.ip,
                                                if peer.online { "" } else { " · offline" }
                                            ),
                                        )
                                        .changed()
                                    {
                                        self.connection = None;
                                    }
                                });
                            }
                        });
                });
                if ui
                    .add_enabled(
                        self.worker.is_none()
                            && self.setup.is_none()
                            && self.selected_address_ready(),
                        egui::Button::new("Test connection"),
                    )
                    .clicked()
                {
                    let ip =
                        remote_play::address_syntax(&self.address).expect("validated selection");
                    self.connection = None;
                    self.status = "Checking the tunnel route and host streaming ports…".into();
                    self.error = false;
                    self.work(ui.ctx(), move || {
                        tailscale::check(ip).map(Event::Connection)
                    });
                }
                if let Some((check, at)) = &self.connection {
                    if check.ip.to_string() == self.address {
                        ui.label(format!(
                            "{} · round-trip {} · checked {}s ago",
                            check.route,
                            check.latency,
                            at.elapsed().as_secs()
                        ));
                        ui.label(format!(
                            "Streaming TCP ports: {}/3 reachable",
                            check.reachable.len()
                        ));
                        ui.small("Join a game to test video and latency.");
                        if check.route.starts_with("Relayed") {
                            ui.colored_label(
                                egui::Color32::YELLOW,
                                "Relay connection: try 720p if you notice lag or stuttering.",
                            );
                        }
                    }
                }
            } else {
                egui::CollapsingHeader::new("Manage who can join · host permissions").default_open(self.allowed_peers.is_empty()).show(ui, |ui| {
                ui.small("Select up to three PCs, then apply access. This replaces the previous selection. Removing a friend does not revoke access.");
                ui.add_enabled_ui(!self.busy() && !game_running, |ui| {
                    for peer in &status.peers {
                        let mut checked = self.allowed_peers.contains(&peer.ip);
                        if ui
                            .add_enabled(
                                peer.online && (checked || self.allowed_peers.len() < 3),
                                egui::Checkbox::new(
                                    &mut checked,
                                    format!(
                                        "{} · {}{}",
                                        peer.name,
                                        peer.ip,
                                        if peer.online { "" } else { " · offline" }
                                    ),
                                ),
                            )
                            .changed()
                        {
                            if checked {
                                self.allowed_peers.push(peer.ip);
                            } else {
                                self.allowed_peers.retain(|ip| *ip != peer.ip);
                            }
                        }
                    }
                });
                if ui
                    .add_enabled(
                        !self.busy()
                            && !game_running
                            && !self.allowed_peers.is_empty()
                            && remote_play::game_only_installed(&store.home),
                        egui::Button::new("Allow selected friends…"),
                    )
                    .clicked()
                {
                    let home = store.home.clone();
                    let peers: Result<Vec<_>> = self
                        .allowed_peers
                        .iter()
                        .map(|ip| tailscale::Target::from_status(&status, *ip))
                        .collect();
                    self.status="Approve the Windows prompt for the selected friends' streaming access. No router settings are changed.".into();
                    self.error = false;
                    self.work(ui.ctx(), move || {
                        tailscale::setup(&home, Some(&peers?)).map(Event::Setup)
                    });
                }
                });
            }
        }
    }

    fn friends_ui(
        &mut self,
        ui: &mut egui::Ui,
        store: &Store,
        status: &tailscale::Status,
        game_running: bool,
    ) {
        if !self.profiles_loaded {
            self.profiles_loaded = true;
            match tailscale::Profiles::load(&store.home) {
                Ok(profiles) => self.profiles = Some(profiles),
                Err(error) => self.feedback(Err(error), ""),
            }
        }
        if self.profile_account != status.account {
            self.profile_account = status.account.clone();
            self.profile_name = self
                .profiles
                .as_ref()
                .and_then(|p| p.get(&status.account))
                .map(|p| p.nickname.clone())
                .unwrap_or_default();
        }
        ui.separator();
        ui.strong("Friends");
        if self.profiles.is_none() {
            ui.colored_label(
                egui::Color32::YELLOW,
                "Could not load saved friends. Editing is disabled to protect the existing list.",
            );
            return;
        }
        egui::CollapsingHeader::new("My player profile")
            .default_open(self.profile_name.is_empty())
            .show(ui, |ui| {
                ui.small(format!("Tailscale account: {}", status.account_label));
                ui.small("Your name and friends are saved on this PC. No extra account needed.");
                ui.horizontal_wrapped(|ui| {
                    ui.label("Display name:");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.profile_name)
                            .char_limit(64)
                            .desired_width(180.0),
                    );
                    if ui
                        .add_enabled(!self.busy(), egui::Button::new("Save profile"))
                        .clicked()
                    {
                        let result = self.profiles.as_mut().unwrap().save_profile(
                            &store.home,
                            &status.account,
                            &self.profile_name,
                        );
                        self.feedback(result, "Local profile saved.");
                    }
                });
            });
        let saved = self
            .profiles
            .as_ref()
            .unwrap()
            .get(&status.account)
            .is_some();
        let friends = self
            .profiles
            .as_ref()
            .unwrap()
            .get(&status.account)
            .map(|p| p.friends.clone())
            .unwrap_or_default();
        if !saved {
            ui.small("Save a display name to add friends.");
        }
        egui::ScrollArea::vertical().id_salt("local_friends").max_height(180.0).show(ui,|ui| {
            if friends.is_empty() {ui.label("No saved friends yet.");}
            for friend in &friends {
                let peer=status.peers.iter().find(|p|p.id==friend.peer_id && p.online);
                ui.horizontal_wrapped(|ui| {
                    ui.label(format!("{} · {}",friend.name,if peer.is_some(){"Online"}else{"Offline or no longer shared"}));
                    let available=peer.is_some() && !self.busy() && !game_running;
                    if ui.add_enabled(available,egui::Button::new("Select host")).clicked() {
                        self.join_tab=true; self.address=peer.unwrap().ip.to_string(); self.connection=None;
                    }
                    if ui.add_enabled(available && remote_play::client_installed(&store.home),egui::Button::new("Join N64 / GameCube")).on_hover_text("For Wii, select this host and choose Join Wii lobby. Pair with a new host first.").clicked() {
                        self.join_tab=true; self.address=peer.unwrap().ip.to_string(); self.connection=None;
                        self.begin_join(ui.ctx(),&store.home);
                    }
                    if ui.add_enabled(!self.busy(),egui::Button::new("Remove friend")).clicked() {
                        let result=self.profiles.as_mut().unwrap().remove(&store.home,&status.account,&friend.peer_id);
                        self.feedback(result,"Friend removed from this list. Tailscale sharing and hosting permissions are unchanged.");
                    }
                });
            }
        });
        ui.collapsing("Add friends from available PCs",|ui| {
            egui::ScrollArea::vertical().id_salt("available_friends").max_height(160.0).show(ui,|ui| {
                for peer in &status.peers {
                    let added=friends.iter().any(|f|f.peer_id==peer.id);
                    ui.horizontal_wrapped(|ui| {
                        ui.label(format!("{} · {}{}",peer.name,peer.ip,if peer.online{""}else{" · offline"}));
                        if ui.add_enabled(saved && peer.online && !added && !self.busy(),egui::Button::new(if added{"Saved"}else{"Add friend"})).clicked() {
                            let result=self.profiles.as_mut().unwrap().add(&store.home,status,peer);
                            self.feedback(result,"Friend saved by device identity. Host approval is still required before playing.");
                        }
                    });
                }
            });
        });
        ui.small("Manage connection permissions in Tailscale. Removing a saved friend does not revoke access.");
        ui.separator();
    }

    fn load_keyboard(&mut self, home: &Path) {
        if !self.keyboard_loaded {
            self.keyboard_loaded = true;
            match Layout::load(home) {
                Ok(layout) => self.keyboard = layout,
                Err(error) => {
                    self.keyboard_load_failed = true;
                    self.status = error;
                    self.error = true;
                }
            }
        }
    }

    fn save_keyboard(&mut self, home: &Path) -> Result<()> {
        self.keyboard.save(home)?;
        self.keyboard_load_failed = false;
        self.keyboard_dirty = false;
        self.capturing = None;
        Ok(())
    }
    fn keyboard_editor(&mut self, ui: &mut egui::Ui, home: &Path) {
        self.load_keyboard(home);
        ui.separator();
        ui.heading("My keybinds");
        ui.label(
            "Select a button and press a key. Esc cancels. These keybinds affect only your player.",
        );
        ui.small("Keybinds use US keyboard positions. Click the game view to play.");
        if let Some(index) = self.capturing {
            let events = ui.input(|i| i.events.clone());
            ui.input_mut(|i| {
                i.events.retain(|event| {
                    !matches!(event, egui::Event::Key { .. } | egui::Event::Text(_))
                })
            });
            for event in events {
                if let egui::Event::Key {
                    key,
                    physical_key,
                    pressed: true,
                    repeat: false,
                    modifiers,
                    ..
                } = event
                {
                    if key == egui::Key::Escape {
                        self.capturing = None;
                        break;
                    }
                    if modifiers.ctrl || modifiers.alt || modifiers.command {
                        continue;
                    }
                    if let Some(value) = capture_key(physical_key.unwrap_or(key)) {
                        if self
                            .keyboard
                            .keys
                            .iter()
                            .enumerate()
                            .any(|(other, &v)| other != index && v == value)
                        {
                            self.status = format!(
                                "{} is already assigned. Clear that binding first.",
                                guest_keyboard::key_name(value)
                            );
                            self.error = true;
                        } else {
                            self.keyboard.keys[index] = value;
                            self.keyboard_dirty = true;
                            self.keyboard_needs_apply = true;
                            self.capturing = None;
                        }
                        break;
                    }
                }
            }
        }
        let editing = self.worker.is_none();
        ui.add_enabled_ui(editing, |ui| {
            egui::Grid::new("guest_keybinds").striped(true).show(ui, |ui| {
                ui.strong("N64"); ui.strong("GameCube"); ui.strong("My key"); ui.label(""); ui.end_row();
                let labels = [
                    ("B", "A"), ("A", "B"), ("—", "X"), ("—", "Y"), ("—", "Select"), ("Start", "Start"),
                    ("D-pad Up", "D-pad Up"), ("D-pad Down", "D-pad Down"), ("D-pad Left", "D-pad Left"), ("D-pad Right", "D-pad Right"),
                    ("L", "—"), ("R", "Z"), ("Z trigger", "L trigger"), ("—", "R trigger"), ("—", "Soft L"), ("—", "Soft R"),
                    ("Stick Left", "Stick Left"), ("Stick Right", "Stick Right"), ("Stick Up", "Stick Up"), ("Stick Down", "Stick Down"),
                    ("C Left", "C stick Left"), ("C Right", "C stick Right"), ("C Up", "C stick Up"), ("C Down", "C stick Down"),
                ];
                for (index, (n64, gc)) in labels.into_iter().enumerate() {
                    ui.label(n64); ui.label(gc);
                    let key = self.keyboard.keys[index];
                    let held = ui.input(|i| i.keys_down.iter().any(|&k| capture_key(k) == Some(key)));
                    let name = if self.capturing == Some(index) { "Press a key…".into() } else { guest_keyboard::key_name(key) };
                    let mut button = egui::Button::new(name).min_size(egui::vec2(110.0, 24.0));
                    if held { button = button.fill(egui::Color32::from_rgb(36,100,76)); }
                    if ui.add(button).clicked() { self.capturing = Some(index); }
                    if ui.small_button("Clear").clicked() { self.keyboard.keys[index] = 0; self.keyboard_dirty = true; self.keyboard_needs_apply = true; self.capturing = None; }
                    ui.end_row();
                }
            });
            ui.horizontal_wrapped(|ui| {
                if ui.button("Restore defaults").clicked() { self.keyboard = Layout::default(); self.keyboard_dirty = true; self.keyboard_needs_apply = true; self.capturing = None; }
                let valid = self.keyboard.validate();
                if ui.add_enabled(valid.is_ok(), egui::Button::new("Save on this PC")).clicked() {
                    let result=self.save_keyboard(home);
                    self.feedback(result, "Keyboard controls saved. Join again or click Apply to current session to use them.");
                }
                if ui.add_enabled(valid.is_ok() && self.guest.as_ref().is_some_and(|(_, pair, _)| !pair), egui::Button::new("Apply to current session")).clicked() {
                    self.capturing = None;
                    let layout = self.keyboard.clone(); let home = home.to_owned(); let address = self.address.clone();
                    let target=self.active_target.clone();
                    let address=target.as_ref().map(|t|t.ip.to_string()).unwrap_or(address);
                    self.work(ui.ctx(), move || { if let Some(target)=target {target.validate()?;} guest_keyboard::apply(&home, &address, &layout)?; layout.save(&home)?; Ok(Event::KeyboardApplied) });
                }
            });
        });
        if let Err(error) = self.keyboard.validate() {
            ui.colored_label(egui::Color32::YELLOW, error);
        }
        if self.keyboard_dirty {
            ui.small("Unsaved keybinds. Save and apply to use them in the game.");
        } else if self.keyboard_needs_apply
            && self.guest.as_ref().is_some_and(|(_, pairing, _)| !pairing)
        {
            ui.small("Saved on this PC. Apply to current session to use these controls now.");
        }
    }
}

fn wii_buttons(bits: u16) -> String {
    let names: Vec<_> = [
        ("A", 8),
        ("B", 4),
        ("1", 2),
        ("2", 1),
        ("+", 0x1000),
        ("−", 0x10),
        ("Home", 0x80),
        ("Up", 0x800),
        ("Down", 0x400),
        ("Left", 0x100),
        ("Right", 0x200),
    ]
    .into_iter()
    .filter_map(|(name, bit)| (bits & bit != 0).then_some(name))
    .collect();
    if names.is_empty() {
        "None pressed".into()
    } else {
        names.join(" · ")
    }
}

fn multiplayer_unavailable<'a>(game: &Game, store: &'a Store) -> Option<&'a str> {
    if store
        .settings
        .profiles
        .iter()
        .any(|p| p.id == game.profile_id && p.system == game.system && remote_play::supported(p))
    {
        None
    } else {
        Some("This emulator is not supported for remote play. Use the bundled N64, GameCube or Wii emulator, or play this game from Library.")
    }
}

fn capture_key(key: egui::Key) -> Option<u16> {
    use egui::Key;
    match key {
        Key::Backspace => Some(8),
        Key::Tab => Some(9),
        Key::Enter => Some(13),
        Key::Space => Some(32),
        Key::ArrowLeft => Some(0x25),
        Key::ArrowUp => Some(0x26),
        Key::ArrowRight => Some(0x27),
        Key::ArrowDown => Some(0x28),
        _ => {
            let name = key.name();
            (name.len() == 1 && name.as_bytes()[0].is_ascii_alphanumeric())
                .then(|| u16::from(name.as_bytes()[0].to_ascii_uppercase()))
        }
    }
}

fn input_choice(ui: &mut egui::Ui, id: impl std::hash::Hash, controller: &mut i8) {
    let label = if *controller < 0 {
        "Keyboard".into()
    } else {
        format!("Controller {}", *controller + 1)
    };
    egui::ComboBox::from_id_salt(id)
        .selected_text(label)
        .show_ui(ui, |ui| {
            ui.selectable_value(controller, -1, "Keyboard");
            for index in 0..4 {
                ui.selectable_value(controller, index, format!("Controller {}", index + 1));
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[cfg(windows)]
    #[ignore = "Runs installed verified Wii helper; set MULTICONSOLE_WII_TEST_HOME"]
    fn preconnected_remotes_survive_pairing_and_block_runtime_repair() {
        let home =
            PathBuf::from(std::env::var_os("MULTICONSOLE_WII_TEST_HOME").expect("test home"));
        let ctx = egui::Context::default();
        let mut page = LanPlay::default();
        page.connect_wii(&home, &ctx);
        assert!(
            page.busy(),
            "pending connection must block local game launch"
        );
        let deadline = Instant::now() + Duration::from_secs(10);
        while page.worker.is_some() {
            page.poll(false, &ctx);
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(page.wii_connected(), "{}", page.status);
        page.finish_guest_view(true);
        assert!(page.wii_connected(), "pairing must not disconnect remotes");
        page.install_wii_tools(&home, &ctx);
        assert!(
            page.setup.is_none(),
            "repair must not overwrite active helper"
        );
        page.connect_wii(&home, &ctx);
        assert!(page.worker.is_none(), "do not start a duplicate helper");
        page.release_wii_for_local_game();
        assert!(!page.wii_connected());
    }

    #[test]
    fn remote_picker_uses_full_viewport_on_lan_and_online() {
        let home = tempfile::tempdir().unwrap();
        let mut store = Store::open(home.path()).unwrap();
        store.library.games = (0..40)
            .map(|i| Game {
                id: format!("fixture-{i}"),
                title: format!("Game {i:02}"),
                system: "n64".into(),
                profile_id: "n64".into(),
                path: home.path().join(format!("{i}.z64")),
                favorite: false,
                added_at: 0,
                last_played: None,
            })
            .collect();
        for internet in [false, true] {
            for size in [
                egui::vec2(900., 640.),
                egui::vec2(1180., 780.),
                egui::vec2(1920., 1080.),
            ] {
                let mut page = LanPlay {
                    internet,
                    ..Default::default()
                };
                let mut thumbnails = crate::thumbnails::Thumbnails::default();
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
                            ui.add_space(110.);
                            let viewport = ui.available_rect_before_wrap();
                            page.show_page(ui, &store, false, &mut thumbnails);
                            measured = Some((viewport, ui.min_rect()));
                        });
                    },
                );
                let (viewport, used) = measured.unwrap();
                assert!(
                    (viewport.bottom() - used.bottom()).abs() < 2.,
                    "picker collapsed: {size:?} {used:?}"
                );
                assert!(
                    used.right() <= viewport.right() + 1.,
                    "horizontal overflow at {size:?}"
                );
                assert!(
                    used.bottom() <= viewport.bottom() + 1.,
                    "vertical overflow at {size:?}"
                );
            }
        }
    }

    #[test]
    fn saving_guest_bindings_clears_only_persisted_edits() {
        let home = tempfile::tempdir().unwrap();
        let mut page = LanPlay {
            keyboard_dirty: true,
            keyboard_needs_apply: true,
            ..Default::default()
        };
        page.save_keyboard(home.path()).unwrap();
        assert!(!page.has_unsaved_edits());
        assert!(page.keyboard_needs_apply);
        assert_eq!(Layout::load(home.path()).unwrap(), page.keyboard);
        page.keyboard.keys[0] = 0x43;
        page.keyboard_dirty = true;
        let path = home.path().join("remote-play/guest-keyboard.json");
        let before = std::fs::read(&path).unwrap();
        std::fs::rename(&path, path.with_extension("backup")).unwrap();
        std::fs::create_dir(&path).unwrap();
        assert!(page.save_keyboard(home.path()).is_err());
        assert!(page.has_unsaved_edits());
        assert_eq!(
            std::fs::read(path.with_extension("backup")).unwrap(),
            before
        );
    }

    fn pending_request(id: &str) -> Pairing {
        Pairing {
            id: id.into(),
            name: "Guest".into(),
            address: "192.168.1.20".into(),
        }
    }

    fn deliver(lan: &mut LanPlay, event: Event) {
        let (send, receive) = mpsc::channel();
        send.send(Ok(event)).ok().unwrap();
        lan.worker = Some(receive);
        lan.poll(true, &egui::Context::default());
    }

    #[test]
    fn refreshed_request_cannot_reuse_another_guests_pin() {
        let mut lan = LanPlay {
            requests: vec![pending_request("old-a"), pending_request("old-b")],
            request_index: 1,
            approve_pin: "1234".into(),
            ..Default::default()
        };
        deliver(&mut lan, Event::Requests(vec![pending_request("new")]));
        assert_eq!(lan.requests.len(), 1);
        assert_eq!(lan.requests[lan.request_index].id, "new");
        assert!(lan.approve_pin.is_empty());
    }

    #[test]
    fn stopped_session_forgets_requests_and_pin() {
        let mut lan = LanPlay {
            stopping: true,
            requests: vec![pending_request("old")],
            approve_pin: "1234".into(),
            ..Default::default()
        };
        deliver(&mut lan, Event::Stopped);
        assert!(!lan.sharing());
        assert!(!lan.busy());
        assert!(lan.requests.is_empty());
        assert!(lan.approve_pin.is_empty());
        assert_eq!(lan.request_index, 0);
    }

    fn network() -> tailscale::Status {
        tailscale::Status {
            account: "a".repeat(64),
            account_label: "Player".into(),
            state: "Running".into(),
            ip: Some("100.64.0.1".parse().unwrap()),
            tun: true,
            peers: vec![tailscale::Peer {
                id: "friend".into(),
                name: "Friend".into(),
                ip: "100.64.0.2".parse().unwrap(),
                online: true,
            }],
        }
    }
    #[test]
    fn refresh_preserves_identity_but_clears_reused_address() {
        let original = network();
        let ip = original.peers[0].ip;
        let mut lan = LanPlay {
            network: Some(original.clone()),
            allowed_peers: vec![ip],
            address: ip.to_string(),
            ..Default::default()
        };
        deliver(&mut lan, Event::Network(original.clone()));
        assert_eq!(lan.allowed_peers, vec![ip]);
        assert_eq!(lan.address, ip.to_string());
        let mut replaced = original;
        replaced.peers[0].id = "replacement".into();
        deliver(&mut lan, Event::Network(replaced));
        assert!(lan.allowed_peers.is_empty());
        assert!(lan.address.is_empty());
    }
    #[test]
    fn account_change_clears_session_identity() {
        let original = network();
        let ip = original.peers[0].ip;
        let mut lan = LanPlay {
            network: Some(original.clone()),
            active_target: Some(tailscale::Target::from_status(&original, ip).unwrap()),
            guest_pin: "1234".into(),
            address: ip.to_string(),
            ..Default::default()
        };
        let mut switched = original;
        switched.account = "b".repeat(64);
        deliver(&mut lan, Event::Network(switched));
        assert!(lan.active_target.is_none());
        assert!(lan.guest_pin.is_empty());
        assert!(lan.address.is_empty());
    }
    #[test]
    fn quick_join_loads_saved_controls_before_connecting() {
        let dir = tempfile::tempdir().unwrap();
        let mut saved = Layout::default();
        saved.keys[5] = 32;
        saved.save(dir.path()).unwrap();
        let mut lan = LanPlay::default();
        lan.begin_join(&egui::Context::default(), dir.path());
        assert_eq!(lan.keyboard.keys[5], 32);
        assert_eq!(Layout::load(dir.path()).unwrap(), saved);
        std::fs::write(
            dir.path().join("remote-play/guest-keyboard.json"),
            b"broken",
        )
        .unwrap();
        let mut broken = LanPlay::default();
        broken.begin_join(&egui::Context::default(), dir.path());
        assert!(broken.worker.is_none());
        assert!(broken.keyboard_load_failed);
        assert_eq!(
            std::fs::read(dir.path().join("remote-play/guest-keyboard.json")).unwrap(),
            b"broken"
        );
    }
    #[test]
    fn wii_room_viewer_does_not_require_or_rewrite_keyboard_profiles() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("remote-play")).unwrap();
        let path = dir.path().join("remote-play/guest-keyboard.json");
        std::fs::write(&path, b"broken").unwrap();
        let mut lan = LanPlay {
            room_endpoint: Some(frontend_core::wii_stream::Endpoint::Guest {
                client: reqwest::blocking::Client::new(),
                address: "127.0.0.1".into(),
            }),
            ..Default::default()
        };
        lan.begin_join(&egui::Context::default(), dir.path());
        assert!(!lan.keyboard_loaded);
        assert!(!lan.keyboard_load_failed);
        assert!(lan.worker.is_some());
        assert!(lan.room_endpoint.is_some());
        assert_eq!(std::fs::read(path).unwrap(), b"broken");
    }
}
