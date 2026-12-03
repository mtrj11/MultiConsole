//! Game-window LAN streaming with one host and up to three independently assigned guests.
//! Owned runtimes/configurations are deliberately separate from installed services.
use crate::{
    Backend, CoreProfile, Game, KeyboardControls, LaunchPlan, Result, Settings, KEY_BUTTONS,
    STICK_BUTTONS,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    fs,
    net::{Ipv4Addr, TcpListener, UdpSocket},
    path::{Path, PathBuf},
    process::{Child, Command, ExitStatus, Stdio},
    time::{Duration, Instant},
};

pub const APP_NAME: &str = "MultiConsole LAN";
pub const SUNSHINE_VERSION: &str = "2026.914.233613";
pub const MOONLIGHT_VERSION: &str = "6.2.0";
pub const SETUP_SCRIPT: &str = include_str!("../../../scripts/setup-remote-play.ps1");

/// Process-only audio capture needs Windows build 20348 or newer.
/// Check before launching the game, as well as before opening a waiting lobby.
pub fn validate_host_os() -> Result<()> {
    #[cfg(windows)]
    {
        static HOST_OS: std::sync::OnceLock<Result<()>> = std::sync::OnceLock::new();
        HOST_OS
            .get_or_init(|| {
                let root = std::env::var_os("SystemRoot").ok_or("Windows folder is unavailable.")?;
                let mut command = Command::new(PathBuf::from(root).join(
                    "System32/WindowsPowerShell/v1.0/powershell.exe",
                ));
                hidden(&mut command);
                let output = command
                    .args(["-NoProfile", "-NonInteractive", "-Command", "[Environment]::OSVersion.Version.Build"])
                    .output()
                    .map_err(|e| format!("Could not check Windows hosting support: {e}"))?;
                if !output.status.success() {
                    return Err("Could not check Windows hosting support. Restart the launcher and try again.".into());
                }
                let build = String::from_utf8_lossy(&output.stdout)
                    .trim()
                    .parse::<u32>()
                    .map_err(|_| "Could not read the Windows build number.".to_owned())?;
                validate_host_build(build)
            })
            .clone()
    }
    #[cfg(not(windows))]
    Ok(())
}

#[cfg(any(windows, test))]
fn validate_host_build(build: u32) -> Result<()> {
    if build < 20348 {
        Err("Hosting with game-only audio requires Windows 11 or Windows build 20348+. You can still join a friend's game or play locally.".into())
    } else {
        Ok(())
    }
}

// Same familiar guest layout, translated by Sunshine only. These host keys are
// disjoint from the fixed LAN P1 layout, including its F12 hotkey modifier.
const PLAYER2: [(&str, u16); 24] = [
    ("b", 0x42),
    ("c", 0x43),
    ("d", 0x44),
    ("f", 0x46),
    ("g", 0x47),
    ("h", 0x48),
    ("m", 0x4d),
    ("n", 0x4e),
    ("o", 0x4f),
    ("p", 0x50),
    ("u", 0x55),
    ("v", 0x56),
    ("0", 0x30),
    ("1", 0x31),
    ("2", 0x32),
    ("3", 0x33),
    ("f2", 0x71),
    ("f3", 0x72),
    ("f4", 0x73),
    ("f5", 0x74),
    ("f6", 0x75),
    ("f7", 0x76),
    ("f8", 0x77),
    ("f9", 0x78),
];

fn virtual_key(key: &str) -> u16 {
    match key {
        "enter" => 0x0d,
        "rshift" => 0xa1,
        "up" => 0x26,
        "down" => 0x28,
        "left" => 0x25,
        "right" => 0x27,
        _ => key.as_bytes()[0].to_ascii_uppercase().into(),
    }
}

pub fn keybindings() -> String {
    let keys = KeyboardControls::default();
    let pairs = keys
        .keys
        .iter()
        .chain(&keys.stick_keys)
        .zip(PLAYER2)
        .flat_map(|(key, (_, target))| [virtual_key(key).to_string(), target.to_string()])
        .collect::<Vec<_>>();
    format!("[{}]", pairs.join(", "))
}

pub fn supported(profile: &CoreProfile) -> bool {
    matches!((&*profile.system, &profile.backend),
        ("n64", Backend::Libretro {core_path}) if core_path.file_name().is_some_and(|n| n.to_string_lossy().starts_with("mupen64plus_next_libretro.")))
        || matches!((&*profile.system, &profile.backend),
        ("gamecube" | "wii", Backend::Libretro {core_path}) if core_path.file_name().is_some_and(|n| n.to_string_lossy().starts_with("dolphin_libretro.")))
}

/// Only the launch's disposable session config is modified. Never save these
/// multiplayer bindings to the user's normal keyboard settings or base config.
pub fn prepare_game(
    home: &Path,
    settings: &Settings,
    profile: &CoreProfile,
    game: &Game,
    display: Option<u32>,
) -> Result<LaunchPlan> {
    prepare_game_for_lobby(
        home,
        settings,
        profile,
        game,
        display,
        &crate::multiplayer::LobbyOptions::default(),
    )
}

pub fn prepare_game_for_lobby(
    home: &Path,
    settings: &Settings,
    profile: &CoreProfile,
    game: &Game,
    display: Option<u32>,
    lobby: &crate::multiplayer::LobbyOptions,
) -> Result<LaunchPlan> {
    validate_host_os()?;
    if !supported(profile) {
        return Err("Online play supports the bundled N64, GameCube and Wii cores.".into());
    }
    if game.system == "wii" {
        lobby
            .wii
            .as_ref()
            .ok_or("Set up the Wii player slots first.")?
            .validate(lobby.players)?;
    } else if lobby.wii.is_some() {
        return Err("Wii player slots cannot be used with another console.".into());
    }
    let limit = crate::multiplayer::player_limit(game)?;
    crate::multiplayer::validate_player_count(lobby.players, limit.as_ref(), lobby.manual_limit)?;
    if lobby.host_controller.is_some_and(|index| index > 3) {
        return Err("Choose a controller from 1 to 4.".into());
    }
    let host_controls = settings.console_controls.console(&game.system).cloned();
    let mut settings = settings.clone();
    if game.system == "wii" {
        settings.wii_controls.enabled = true;
        settings.wii_controls.bluetooth_passthrough = false;
        settings.wii_controls.continuous_scan = false;
        settings.wii_controls.keyboard_enabled = false;
        settings.wii_controls.keyboard_motion = false;
        settings.wii_controls.mouse_pointer_player = None;
        settings.wii_controls.ports = [crate::WiiDevice::Disconnected; 4];
    }
    // Online sessions still reserve one local host slot. Do not import the
    // separate same-PC P2–P4 assignments into remote guests' slots.
    settings.console_controls = crate::control_profiles::Controls::default();
    if lobby.use_console_profile {
        let mut host = host_controls
            .clone()
            .ok_or("No controls saved for this console.")?;
        host.enabled = true;
        for player in &mut host.players[1..] {
            player.profile = None;
        }
        // Also prepare the core's standard input options for named profiles.
        // The streaming driver's P1 bindings are applied below; guest slots
        // remain controlled exclusively by the lobby.
        *settings
            .console_controls
            .console_mut(&game.system)
            .ok_or("Unsupported console.")? = host;
    }
    let game_runtime = runtime_root(home).join("GameOnly/retroarch.exe");
    if !game_runtime.is_file() {
        return Err(
            "The game-only streaming runtime is not installed. Desktop sharing is disabled.".into(),
        );
    }
    settings.retroarch = game_runtime;
    settings.keyboard_controls = KeyboardControls {
        enabled: true,
        ..Default::default()
    };
    let mut online_profile = profile.clone();
    if game.system == "wii" {
        let core_path = runtime_root(home).join("GameOnly/dolphin_libretro.dll");
        if !core_path.is_file() {
            return Err("Install the updated Wii streaming tools before hosting.".into());
        }
        online_profile.backend = Backend::Libretro { core_path };
    }
    let mut plan =
        LaunchPlan::prepare_with_display(home, &settings, &online_profile, game, display)?;
    let index = plan
        .args
        .iter()
        .position(|arg| arg == "--appendconfig")
        .ok_or("Session configuration missing")?;
    let path = PathBuf::from(&plan.args[index + 1]);
    let mut text = fs::read_to_string(&path).map_err(|e| e.to_string())?;
    for player in 2..=4 {
        for button in KEY_BUTTONS.iter().chain(STICK_BUTTONS.iter()) {
            crate::graphics::set_option(
                &mut text,
                &format!("input_player{player}_{button}"),
                "nul",
            );
        }
    }
    // Invalid joypad indices are unsafe, and RetroArch's null driver falls back
    // to a real one. Keep valid indices, disable autodetection and clear binds.
    for player in 1..=4 {
        for button in KEY_BUTTONS.iter().chain(STICK_BUTTONS.iter()) {
            for suffix in ["btn", "axis", "mbtn"] {
                crate::graphics::set_option(
                    &mut text,
                    &format!("input_player{player}_{button}_{suffix}"),
                    "nul",
                );
            }
        }
    }
    for (key, value) in [
        ("input_driver", "dinput"),
        ("input_autodetect_enable", "false"),
        ("input_max_users", "4"),
        ("input_player1_joypad_index", "0"),
        ("input_player2_joypad_index", "1"),
        ("input_player3_joypad_index", "2"),
        ("input_player4_joypad_index", "3"),
        ("input_player1_analog_dpad_mode", "0"),
        ("input_player2_analog_dpad_mode", "0"),
        ("input_enable_hotkey", "f12"),
        ("config_save_on_exit", "false"),
        ("pause_nonactive", "false"),
        ("menu_pause_libretro", "false"),
        ("video_driver", "glcore"),
        ("video_fullscreen", "false"),
        ("video_windowed_fullscreen", "false"),
        ("video_window_width", "1280"),
        ("video_window_height", "720"),
        ("input_reset", "nul"),
        ("auto_overrides_enable", "false"),
    ] {
        crate::graphics::set_option(&mut text, key, value);
    }
    if lobby.use_console_profile {
        host_controls
            .as_ref()
            .ok_or("No controls saved for this console.")?
            .apply_host(&mut text, lobby.host_controller.unwrap_or(0), &game.system)?;
    } else if let Some(index) = lobby.host_controller {
        crate::graphics::set_option(&mut text, "input_joypad_driver", "xinput");
        crate::graphics::set_option(&mut text, "input_player1_joypad_index", &index.to_string());
        for button in KEY_BUTTONS.iter().chain(STICK_BUTTONS.iter()) {
            crate::graphics::set_option(&mut text, &format!("input_player1_{button}"), "nul");
        }
        for (button, value) in [
            ("a", "0"),
            ("b", "1"),
            ("x", "2"),
            ("y", "3"),
            ("select", "7"),
            ("start", "6"),
            ("up", "h0up"),
            ("down", "h0down"),
            ("left", "h0left"),
            ("right", "h0right"),
            ("l", "4"),
            ("r", "5"),
            ("l3", "8"),
            ("r3", "9"),
        ] {
            crate::graphics::set_option(&mut text, &format!("input_player1_{button}_btn"), value);
        }
        for (button, axis) in STICK_BUTTONS
            .iter()
            .zip(["-0", "+0", "-1", "+1", "-2", "+2", "-3", "+3"])
        {
            crate::graphics::set_option(&mut text, &format!("input_player1_{button}_axis"), axis);
        }
        crate::graphics::set_option(&mut text, "input_player1_l2_axis", "+4");
        crate::graphics::set_option(&mut text, "input_player1_r2_axis", "+5");
    }
    if let Some(wii) = &lobby.wii {
        let current = crate::graphics::option_value(&text, "core_options_path")
            .ok_or("Wii core options are missing")?;
        let mut options = fs::read_to_string(current).map_err(|e| e.to_string())?;
        crate::graphics::set_option(&mut options, "dolphin_ir_passthrough", "enabled");
        crate::graphics::set_option(&mut options, "dolphin_wiimote_default_device", "frontend");
        let online_options = path.with_extension("wii-online.opt");
        fs::write(&online_options, options).map_err(|e| e.to_string())?;
        crate::graphics::set_option(
            &mut text,
            "core_options_path",
            &online_options.to_string_lossy().replace('\\', "/"),
        );
        crate::graphics::set_option(&mut text, "input_sensors_enable", "true");
        plan.wii_input_mask = crate::wii_stream::Setup::mask(lobby.players);
        wii.validate(lobby.players)?;
    }
    fs::write(path, text).map_err(|e| e.to_string())?;
    // These IDs must be CLI arguments, not ordinary RetroArch configuration keys.
    // Replace local-profile port overrides; later duplicate --device arguments
    // would otherwise disconnect the remote guests again.
    while let Some(index) = plan.args.iter().position(|arg| arg == "--device") {
        if index + 1 >= plan.args.len() {
            return Err("Incomplete controller override in launch arguments.".into());
        }
        plan.args.drain(index..index + 2);
    }
    for index in 0..4 {
        let device = if lobby.wii.is_some() {
            if index >= lobby.players as usize {
                0
            } else {
                2305 // NC-capable mapping; physical attachment follows live input.
            }
        } else {
            1
        };
        plan.args.splice(
            0..0,
            ["--device".into(), format!("{}:{device}", index + 1).into()],
        );
    }
    plan.game_input_token = Some(secret()?);
    Ok(plan)
}

pub fn lan_address(text: &str) -> Result<Ipv4Addr> {
    let ip: Ipv4Addr = text
        .trim()
        .parse()
        .map_err(|_| "Enter the host's IPv4 address, for example 192.168.1.20.")?;
    if !ip.is_private() {
        return Err("Use a private home-network IPv4 address (10.x, 172.16–31.x or 192.168.x). Internet hosting is not enabled.".into());
    }
    Ok(ip)
}

/// Syntax only for UI. Actual connections always revalidate Tailscale membership.
pub fn address_syntax(text: &str) -> Result<Ipv4Addr> {
    let ip: Ipv4Addr = text
        .trim()
        .parse()
        .map_err(|_| "Enter the host's LAN or Tailscale IPv4 address.")?;
    if ip.is_private() || crate::tailscale::is_address(ip) {
        Ok(ip)
    } else {
        Err(
            "Use a LAN address or a verified Tailscale peer. Public addresses are not enabled."
                .into(),
        )
    }
}
pub fn peer_address(text: &str) -> Result<Ipv4Addr> {
    let ip = address_syntax(text)?;
    if crate::tailscale::is_address(ip) {
        crate::tailscale::validate_peer(ip)?;
    }
    Ok(ip)
}

pub fn local_address() -> Option<Ipv4Addr> {
    let socket = UdpSocket::bind("0.0.0.0:0").ok()?;
    // UDP connect selects a route; no packet is sent.
    socket.connect("10.255.255.255:9").ok()?;
    match socket.local_addr().ok()?.ip() {
        std::net::IpAddr::V4(ip) if ip.is_private() => Some(ip),
        _ => None,
    }
}

fn plain_path(path: &Path) -> Result<String> {
    let s = path
        .to_str()
        .ok_or("A streaming path is not valid Unicode")?;
    let s = s.strip_prefix(r"\\?\").unwrap_or(s).replace('\\', "/");
    if s.contains(['\n', '\r', '"', '#']) {
        return Err("Streaming paths cannot contain quotes, # or line breaks.".into());
    }
    Ok(s)
}

pub fn runtime_root(home: &Path) -> PathBuf {
    home.join("remote-play")
}
const GAME_ONLY_MANIFEST: &str = include_str!("../../../resources/game-only-runtime.json");
pub fn game_only_installed(home: &Path) -> bool {
    let root = runtime_root(home).join("GameOnly");
    !GAME_ONLY_MANIFEST.contains("pending-build")
        && fs::read_to_string(root.join("manifest.json"))
            .ok()
            .as_deref()
            == Some(GAME_ONLY_MANIFEST)
        && root.join("retroarch.exe").is_file()
        && root.join("Sunshine/sunshine.exe").is_file()
}
pub fn verify_game_only(home: &Path) -> Result<()> {
    use sha2::{Digest, Sha256};
    if !game_only_installed(home) {
        return Err("Install the matching game-only streaming runtime.".into());
    }
    let manifest: Value = serde_json::from_str(GAME_ONLY_MANIFEST).map_err(|e| e.to_string())?;
    let mut files = vec![
        (
            "Sunshine/sunshine.exe",
            manifest["sunshine_sha256"].as_str().unwrap_or_default(),
        ),
        (
            "retroarch.exe",
            manifest["retroarch_sha256"].as_str().unwrap_or_default(),
        ),
    ];
    if let Some(support) = manifest["support_files"].as_object() {
        files.extend(
            support
                .iter()
                .map(|(path, hash)| (path.as_str(), hash.as_str().unwrap_or_default())),
        );
    }
    for (path, expected) in files {
        let mut file = fs::File::open(runtime_root(home).join("GameOnly").join(path))
            .map_err(|e| e.to_string())?;
        let mut hash = Sha256::new();
        std::io::copy(&mut file, &mut hash).map_err(|e| e.to_string())?;
        if format!("{:x}", hash.finalize()) != expected {
            return Err(format!(
                "Game-only runtime checksum mismatch: {path}. Repair it before hosting."
            ));
        }
    }
    Ok(())
}
/// The controller helper is statically linked and can run without Sunshine or a game.
pub fn verify_wii_input(home: &Path) -> Result<()> {
    use sha2::{Digest, Sha256};
    let manifest: Value = serde_json::from_str(GAME_ONLY_MANIFEST).map_err(|e| e.to_string())?;
    let expected = manifest["support_files"]["wii-input.exe"]
        .as_str()
        .ok_or("Wii connection tools are unavailable in this release.")?;
    let mut file = fs::File::open(runtime_root(home).join("GameOnly/wii-input.exe"))
        .map_err(|_| "Install multiplayer tools to enable Wii Remote connections.".to_string())?;
    let mut hash = Sha256::new();
    std::io::copy(&mut file, &mut hash).map_err(|e| e.to_string())?;
    if format!("{:x}", hash.finalize()) != expected {
        return Err(
            "Wii connection tool failed verification. Repair multiplayer tools before connecting."
                .into(),
        );
    }
    Ok(())
}
pub fn installed(home: &Path) -> bool {
    client_installed(home) && game_only_installed(home)
}

/// Joining receives video/audio and sends input; it never loads a console core.
pub fn client_installed(home: &Path) -> bool {
    let root = runtime_root(home);
    let current = fs::read_to_string(root.join("client-installed.txt"))
        .ok()
        .as_deref()
        == Some("6.2.0");
    let legacy = fs::read_to_string(root.join("installed.txt"))
        .ok()
        .as_deref()
        == Some("2026.914.233613/6.2.0");
    (current || legacy) && root.join("Moonlight/Moonlight.exe").is_file()
}

pub(crate) fn hidden(command: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    #[cfg(not(windows))]
    let _ = command;
}

/// Job ownership prevents a streaming server surviving a launcher crash. It does
/// not include the emulator: force-killing games would endanger save files.
pub struct Process {
    child: Child,
    #[cfg(windows)]
    guard: Option<job_limits::Guard>,
    pub log: PathBuf,
}
impl Process {
    pub fn id(&self) -> u32 {
        self.child.id()
    }
    pub(crate) fn spawn(mut command: Command, log: PathBuf) -> Result<Self> {
        let file = fs::File::create(&log).map_err(|e| e.to_string())?;
        command
            .stdin(Stdio::null())
            .stderr(file.try_clone().map_err(|e| e.to_string())?)
            .stdout(file);
        hidden(&mut command);
        #[cfg(windows)]
        let (child, guard) = job_limits::Limits::new()
            .spawn(&mut command)
            .map_err(|e| e.to_string())?;
        #[cfg(not(windows))]
        let child = command.spawn().map_err(|e| e.to_string())?;
        Ok(Self {
            child,
            #[cfg(windows)]
            guard: Some(guard),
            log,
        })
    }
    pub fn poll(&mut self) -> Result<Option<ExitStatus>> {
        self.child.try_wait().map_err(|e| e.to_string())
    }
}
impl Drop for Process {
    fn drop(&mut self) {
        #[cfg(windows)]
        {
            self.guard.take();
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub fn setup(home: &Path, firewall: bool) -> Result<Process> {
    setup_components(home, firewall, false)
}

pub fn setup_client(home: &Path) -> Result<Process> {
    setup_components(home, false, true)
}

pub fn prepare_wii_connection_tools(home: &Path) -> Result<()> {
    crate::wii_helper::prepare(home).map(|_| ())
}

fn setup_components(home: &Path, firewall: bool, guest_only: bool) -> Result<Process> {
    let root = runtime_root(home);
    fs::create_dir_all(&root).map_err(|e| e.to_string())?;
    let script = root.join("setup-remote-play.ps1");
    fs::write(&script, SETUP_SCRIPT).map_err(|e| e.to_string())?;
    let mut cmd = Command::new("powershell.exe");
    cmd.env_remove("PSModulePath");
    cmd.args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"])
        .arg(crate::launch::native_path(&script))
        .arg("-RuntimeRoot")
        .arg(crate::launch::native_path(&root));
    if firewall {
        cmd.arg("-Firewall");
    } else if guest_only {
        cmd.arg("-GuestOnly");
    } else if let Ok(executable) = std::env::current_exe() {
        if let Some(parent) = executable.parent() {
            cmd.arg("-GameOnlyArchive")
                .arg(crate::launch::native_path(
                    &parent.join("game-only-runtime.zip"),
                ))
                .arg("-GameOnlyHash")
                .arg(include_str!("../../../resources/game-only-package.sha256").trim());
        }
        if let Some(helper) = crate::updates::helper(home) {
            cmd.arg("-GithubHelper")
                .arg(crate::launch::native_path(&helper));
        }
    }
    Process::spawn(
        cmd,
        root.join(if firewall {
            "firewall.log"
        } else {
            "setup.log"
        }),
    )
}

fn secret() -> Result<String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|e| e.to_string())?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

#[derive(Clone)]
pub struct HostApi {
    password: String,
    client: reqwest::blocking::Client,
}
#[derive(Clone, Deserialize)]
pub struct Pairing {
    pub id: String,
    pub name: String,
    pub address: String,
}
#[derive(Clone, Debug, Deserialize, serde::Serialize)]
pub struct LobbyPlayer {
    pub player: u8,
    pub enabled: bool,
    pub uuid: String,
    pub connected: bool,
    pub controller: i8,
}
#[derive(Clone, Debug, Deserialize)]
pub struct LobbyClient {
    pub uuid: String,
    pub name: String,
    pub enabled: bool,
}
#[derive(Clone, Debug, Deserialize)]
pub struct LobbyStatus {
    #[serde(default)]
    pub wii: Option<crate::wii_stream::Lobby>,
    pub players: Vec<LobbyPlayer>,
    pub clients: Vec<LobbyClient>,
    pub capture_alive: bool,
}
impl HostApi {
    pub fn room(&self, body: Option<Value>) -> Result<crate::wii_stream::Room> {
        crate::wii_stream::Room::from_response(self.request("multiconsole/room", body)?)
    }
    pub fn lobby(&self) -> Result<LobbyStatus> {
        serde_json::from_value(self.request("multiconsole/lobby", None)?).map_err(|e| e.to_string())
    }
    pub fn set_lobby(&self, players: &[LobbyPlayer]) -> Result<LobbyStatus> {
        let value = self.request("multiconsole/lobby", Some(json!({"players": players})))?;
        if value["status"] != true {
            return Err(value["error"]
                .as_str()
                .unwrap_or("Could not save player assignments.")
                .into());
        }
        serde_json::from_value(value).map_err(|e| e.to_string())
    }
    pub fn set_wii_slots(&self, slots: &[crate::wii_stream::Assignment; 4]) -> Result<LobbyStatus> {
        self.request("multiconsole/wii", Some(json!({"slots":slots})))?;
        self.lobby()
    }
    pub(crate) fn request(&self, path: &str, body: Option<Value>) -> Result<Value> {
        // This client is intentionally restricted to this literal loopback URL,
        // no proxy and no redirects. Sunshine uses its own self-signed certificate.
        let url = format!("https://127.0.0.1:47990/api/{path}");
        let request = match body {
            Some(body) => self.client.post(url).json(&body),
            None => self.client.get(url),
        };
        request
            .timeout(if path == "multiconsole/wii" {
                Duration::from_millis(700)
            } else {
                Duration::from_secs(if path == "restart" || path == "apps/close" {
                    1
                } else {
                    15
                })
            })
            .basic_auth("multiconsole", Some(&self.password))
            .send()
            .and_then(|r| r.error_for_status())
            .and_then(|r| r.json())
            .map_err(|e| format!("Streaming host API: {e}"))
    }
    pub fn pairings(&self) -> Result<Vec<Pairing>> {
        serde_json::from_value(self.request("pin", None)?["pairings"].clone())
            .map_err(|e| e.to_string())
    }
    pub fn approve(&self, pairing: &Pairing, pin: &str) -> Result<()> {
        validate_pin(pin)?;
        if pairing.id.len() != 32 || !pairing.id.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("Invalid pairing request. Refresh and retry.".into());
        }
        let result = self.request(
            "pin",
            Some(json!({"pairing_id":pairing.id,"pin":pin,"name":pairing.name})),
        )?;
        if result["status"] != true {
            return Err("Pairing failed. Check the guest PIN and start pairing again.".into());
        }
        Ok(())
    }
    pub fn disconnect(&self) -> Result<()> {
        self.request("apps/close", Some(json!({})))?;
        Ok(())
    }
}

pub struct Host {
    pub process: Process,
    pub api: HostApi,
    pub input_token: String,
    pub waiting_room: bool,
}
/// Read creation time while the caller still owns and checks the emulator child.
pub fn game_creation_time(game_pid: u32) -> Result<String> {
    let mut query = Command::new("powershell.exe");
    hidden(&mut query);
    query.args(["-NoProfile", "-NonInteractive", "-Command", &format!("$ErrorActionPreference='Stop'; (Get-Process -Id {game_pid}).StartTime.ToUniversalTime().ToFileTimeUtc()")]);
    let identity = query.output().map_err(|e| e.to_string())?;
    let creation = String::from_utf8_lossy(&identity.stdout).trim().to_owned();
    if !identity.status.success() || creation.parse::<u64>().is_err() {
        return Err("The game exited before capture could start.".into());
    }
    Ok(creation)
}
impl Host {
    pub fn open_room(home: &Path, lobby: crate::multiplayer::LobbyOptions) -> Result<Self> {
        if lobby.wii.is_none() {
            return Err("Pre-game controller lobbies currently require Wii.".into());
        }
        Self::start(home, 0, "0".into(), secret()?, lobby)
    }
    /// Call from a worker. Probing encoders and starting HTTPS can take seconds.
    pub fn start(
        home: &Path,
        game_pid: u32,
        creation: String,
        input_token: String,
        lobby: crate::multiplayer::LobbyOptions,
    ) -> Result<Self> {
        validate_host_os()?;
        if !installed(home) {
            return Err("Install the streaming tools first.".into());
        }
        verify_game_only(home)?;
        if !(2..=4).contains(&lobby.players)
            || !lobby.guest_controllers.iter().all(|i| (-1..=3).contains(i))
        {
            return Err("Invalid lobby player or controller selection.".into());
        }
        if input_token.len() != 64 || !input_token.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("Missing game-only input channel.".into());
        }
        if creation.parse::<u64>().is_err() {
            return Err("The game exited before capture could start.".into());
        }
        // Do not send credentials to or terminate an existing Sunshine service.
        // Probe only loopback: a wildcard listener makes Windows request inbound
        // firewall permission for the launcher, which never serves LAN traffic.
        let mut listeners = Vec::new();
        for port in [47984, 47989, 47990, 48010] {
            listeners.push(TcpListener::bind((Ipv4Addr::LOCALHOST, port)).map_err(|_| {
                format!(
                    "Port {port} is in use. Close the existing streaming host before hosting here."
                )
            })?);
        }
        let root = runtime_root(home);
        let state = root.join("host");
        fs::create_dir_all(&state).map_err(|e| e.to_string())?;
        let apps = state.join("apps.json");
        fs::write(
            &apps,
            serde_json::to_vec(
                &json!({"env":{},"apps":[{"name":APP_NAME,"image-path":"desktop.png"}]}),
            )
            .unwrap(),
        )
        .map_err(|e| e.to_string())?;
        let config_path = state.join("sunshine.conf");
        let mut config = format!("sunshine_name = MultiConsole\nupnp = disabled\norigin_web_ui_allowed = pc\naddress_family = ipv4\nlan_encryption_mode = 2\nkeyboard = enabled\nmouse = disabled\ncontroller = disabled\ninstall_steam_audio_drivers = disabled\nkeybindings = {}\nmin_log_level = 2\n", keybindings());
        for (key, path) in [
            ("file_apps", apps),
            ("file_state", state.join("state.json")),
            ("credentials_file", state.join("credentials.json")),
            ("pkey", state.join("key.pem")),
            ("cert", state.join("cert.pem")),
            ("log_path", state.join("sunshine.log")),
        ] {
            config += &format!("{key} = {}\n", plain_path(&path)?);
        }
        config += "gamepad_driver = vigembus\n";
        fs::write(&config_path, &config).map_err(|e| e.to_string())?;
        let executable = root.join("GameOnly/Sunshine/sunshine.exe");
        if !executable.is_file() {
            return Err(
                "Install the verified game-only backend. Desktop sharing is disabled.".into(),
            );
        }
        let password = secret()?;
        let mut creds = Command::new(&executable);
        creds
            .current_dir(executable.parent().unwrap())
            .arg(&config_path)
            .args(["--creds", "multiconsole", &password]);
        let mut init = Process::spawn(creds, state.join("credentials-init.log"))?;
        let started = Instant::now();
        loop {
            if let Some(status) = init.poll()? {
                if !status.success() {
                    return Err(
                        "Could not initialize streaming credentials. See credentials-init.log."
                            .into(),
                    );
                }
                break;
            }
            if started.elapsed() > Duration::from_secs(15) {
                return Err("Streaming credential initialization timed out.".into());
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        drop(init);
        drop(listeners);
        let mut command = Command::new(&executable);
        command
            .current_dir(executable.parent().unwrap())
            .env("MULTICONSOLE_GAME_PID", game_pid.to_string())
            .env("MULTICONSOLE_GAME_CREATED", &creation)
            .env("MULTICONSOLE_GAME_INPUT_PIPE", &input_token)
            .env("MULTICONSOLE_PLAYER_LIMIT", lobby.players.to_string())
            .env(
                "MULTICONSOLE_GUEST_DEVICES",
                lobby
                    .guest_controllers
                    .iter()
                    .map(i8::to_string)
                    .collect::<Vec<_>>()
                    .join(","),
            )
            .arg(&config_path);
        if game_pid == 0 {
            command.env("MULTICONSOLE_LOBBY", "1");
        } else {
            command.env_remove("MULTICONSOLE_LOBBY");
        }
        if let Some(wii) = &lobby.wii {
            wii.validate(lobby.players)?;
            command
                .env(
                    "MULTICONSOLE_WII_MASK",
                    crate::wii_stream::Setup::mask(lobby.players).to_string(),
                )
                .env(
                    "MULTICONSOLE_WII_LOCAL_MASK",
                    wii.local_mask(lobby.players).to_string(),
                )
                .env(
                    "MULTICONSOLE_WII_NUNCHUK_MASK",
                    wii.nunchuk_mask(lobby.players).to_string(),
                );
        } else {
            command
                .env_remove("MULTICONSOLE_WII_MASK")
                .env_remove("MULTICONSOLE_WII_LOCAL_MASK")
                .env_remove("MULTICONSOLE_WII_NUNCHUK_MASK");
        }
        let process = Process::spawn(command, state.join("host-process.log"))?;
        let client = reqwest::blocking::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .danger_accept_invalid_certs(true)
            .connect_timeout(Duration::from_secs(2))
            .timeout(Duration::from_secs(15))
            .build()
            .map_err(|e| e.to_string())?;
        let mut host = Self {
            process,
            api: HostApi { password, client },
            input_token,
            waiting_room: game_pid == 0,
        };
        let started = Instant::now();
        loop {
            if let Some(status) = host.process.poll()? {
                return Err(format!(
                    "Streaming host exited ({status}). Open the host log."
                ));
            }
            if host.api.pairings().is_ok() {
                return Ok(host);
            }
            if started.elapsed() > Duration::from_secs(30) {
                return Err("Streaming host did not become ready. Open the host log.".into());
            }
            std::thread::sleep(Duration::from_millis(250));
        }
    }
    pub fn stop(mut self) {
        let _ = self.api.disconnect();
        // Pinned Windows Sunshine exits without respawning for /restart when
        // CREATE_NO_WINDOW was used. It intentionally sends no HTTP response.
        let _ = self.api.request("restart", Some(json!({})));
        let deadline = Instant::now() + Duration::from_secs(1);
        while Instant::now() < deadline {
            if self.process.poll().is_ok_and(|status| status.is_some()) {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        // Drop kills only the owned job if graceful shutdown failed.
    }
}

pub fn validate_pin(pin: &str) -> Result<()> {
    if pin.len() == 4 && pin.bytes().all(|b| b.is_ascii_digit()) {
        Ok(())
    } else {
        Err("The pairing PIN must contain exactly four digits.".into())
    }
}
pub fn new_pin() -> Result<String> {
    let mut bytes = [0u8; 2];
    getrandom::fill(&mut bytes).map_err(|e| e.to_string())?;
    Ok(format!("{:04}", u16::from_le_bytes(bytes) % 10000))
}

pub(crate) fn client_state(home: &Path, ip: Ipv4Addr, prepare: bool) -> Result<PathBuf> {
    if crate::tailscale::is_address(ip) {
        let target = crate::tailscale::Target::from_status(&crate::tailscale::status()?, ip)?;
        if prepare {
            crate::stream_profile::prepare(home, &target)
        } else {
            Ok(crate::stream_profile::resolve(home, &target))
        }
    } else {
        Ok(runtime_root(home).join("client"))
    }
}

pub fn prepare_client(home: &Path, address: &str) -> Result<()> {
    client_state(home, peer_address(address)?, true).map(|_| ())
}

pub fn client(home: &Path, address: &str, pin: Option<&str>, hd: bool) -> Result<Process> {
    client_with_mouse(home, address, pin, hd, false)
}

pub fn client_with_mouse(
    home: &Path,
    address: &str,
    pin: Option<&str>,
    hd: bool,
    mouse: bool,
) -> Result<Process> {
    let ip = peer_address(address)?;
    if !client_installed(home) {
        return Err("Install join tools first. No console download is needed.".into());
    }
    let root = runtime_root(home);
    // Portable settings (certificates/pairings) belong to this library, not a
    // pre-existing Moonlight installation. Moonlight selects this from cwd.
    let state = client_state(home, ip, true)?;
    fs::create_dir_all(&state).map_err(|e| e.to_string())?;
    fs::write(state.join("portable.dat"), "").map_err(|e| e.to_string())?;
    let mut command = Command::new(root.join("Moonlight/Moonlight.exe"));
    command.current_dir(state);
    if let Some(pin) = pin {
        validate_pin(pin)?;
        command.args(["pair", &ip.to_string(), "--pin", pin]);
    } else {
        if mouse {
            command.arg("--absolute-mouse");
        }
        command.args([
            "stream",
            &ip.to_string(),
            APP_NAME,
            "--resolution",
            if hd { "1920x1080" } else { "1280x720" },
            "--fps",
            "60",
            "--bitrate",
            if hd { "20000" } else { "10000" },
            "--display-mode",
            "windowed",
            "--video-codec",
            "H.264",
            "--audio-config",
            "stereo",
            "--no-hdr",
            "--multi-controller",
            "--no-swap-gamepad-buttons",
            "--audio-on-host",
            "--no-quit-after",
            "--no-background-gamepad",
        ]);
    }
    Process::spawn(
        command,
        root.join(if pin.is_some() {
            "pair.log"
        } else {
            "join.log"
        }),
    )
}

#[cfg(test)]
mod tests {
    #[cfg(windows)]
    #[test]
    fn setup_accepts_canonical_windows_paths_before_firewall_preflight() {
        // Use the actual embedded script and Windows PowerShell 5.1. The missing
        // runtime stops setup before downloads, elevation or firewall changes.
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path().join("Player's library [QC] with spaces");
        fs::create_dir_all(&home).unwrap();
        let home = fs::canonicalize(home).unwrap();
        let mut process = setup(&home, true).unwrap();
        let deadline = Instant::now() + Duration::from_secs(20);
        let status = loop {
            if let Some(status) = process.poll().unwrap() {
                break status;
            }
            assert!(Instant::now() < deadline, "setup preflight timed out");
            std::thread::sleep(Duration::from_millis(50));
        };
        let log = fs::read_to_string(&process.log).unwrap();
        assert!(!status.success(), "missing runtime must not allow hosting");
        assert!(
            log.contains("Install streaming tools before allowing LAN hosting."),
            "unexpected setup failure: {log}"
        );
        assert!(!home.join("remote-play/installed.txt").exists());
    }

    #[test]
    fn hosting_rejects_windows_builds_without_process_audio() {
        assert!(super::validate_host_build(19045).is_err());
        assert!(super::validate_host_build(20347).is_err());
        assert!(super::validate_host_build(20348).is_ok());
        assert!(super::validate_host_build(22631).is_ok());
    }
    use super::*;
    #[test]
    fn guest_requires_no_emulator_library_firmware_or_host() {
        let home = tempfile::tempdir().unwrap();
        let root = runtime_root(home.path());
        fs::create_dir_all(root.join("Moonlight")).unwrap();
        fs::write(root.join("Moonlight/Moonlight.exe"), b"fixture").unwrap();
        assert!(!client_installed(home.path()));
        fs::write(root.join("client-installed.txt"), "6.2.0").unwrap();
        assert!(client_installed(home.path()));
        assert!(!installed(home.path()));
        assert!(verify_game_only(home.path()).is_err());
        assert!(!home.path().join("library.json").exists());
        assert!(!home.path().join("firmware").exists());
        assert!(!root.join("GameOnly").exists());
        fs::remove_file(root.join("client-installed.txt")).unwrap();
        fs::write(root.join("installed.txt"), "2026.914.233613/6.2.0").unwrap();
        assert!(
            client_installed(home.path()),
            "existing installs still join"
        );
        fs::remove_file(root.join("Moonlight/Moonlight.exe")).unwrap();
        assert!(
            !client_installed(home.path()),
            "receipt alone is insufficient"
        );
    }
    #[test]
    fn keyboard_players_are_disjoint_and_complete() {
        let defaults = KeyboardControls::default();
        let p1: std::collections::HashSet<_> = defaults
            .keys
            .iter()
            .chain(&defaults.stick_keys)
            .map(String::as_str)
            .collect();
        let p2: std::collections::HashSet<_> = PLAYER2.iter().map(|(k, _)| *k).collect();
        assert_eq!(p1.len(), 24);
        assert_eq!(p2.len(), 24);
        assert!(p1.is_disjoint(&p2));
        assert!(!p2.contains("f12"));
        let pairs: Vec<u16> = serde_json::from_str(&keybindings()).unwrap();
        assert_eq!(pairs.len(), 48);
        for (i, key) in defaults.keys.iter().chain(&defaults.stick_keys).enumerate() {
            assert_eq!(pairs[i * 2], virtual_key(key));
            assert_eq!(pairs[i * 2 + 1], PLAYER2[i].1);
        }
    }
    #[test]
    fn only_private_addresses_and_four_digit_pins() {
        for ip in ["192.168.1.20", "10.0.0.1", "172.31.2.3"] {
            assert!(lan_address(ip).is_ok());
        }
        for ip in [
            "8.8.8.8",
            "127.0.0.1",
            "0.0.0.0",
            "::1",
            "host;cmd",
            "192.168.1.1:47989",
            "172.32.0.1",
        ] {
            assert!(lan_address(ip).is_err());
        }
        assert!(validate_pin("0012").is_ok());
        assert!(validate_pin("12345").is_err());
        assert!(validate_pin("１２３４").is_err());
    }
}
