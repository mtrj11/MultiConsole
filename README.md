# MultiConsole

A Nintendo-first native Rust frontend for existing emulators.
Rust manages the game library and launches Libretro cores through RetroArch or
standalone emulators such as Cemu.
Games run in a separate emulator window. This build does not embed Libretro
directly into the Rust process. The original CPU prototype remains separate.

**Updates:** use **Settings → Check for updates**. Private testing requires
your own GitHub sign-in and repository invitation. Downloads are verified and
Defender-scanned; **Install & restart** keeps games, saves and profiles.
See [update and release instructions](docs/GITHUB-UPDATES.md).

Game Boy/Color/Advance, PS1 and PSP have per-console keyboard/gamepad profiles.
PS2, original Xbox, PS3 and Xbox 360 use their native emulator controller setup.
See [console support and limitations](docs/CONSOLE-SUPPORT.md) for installation,
Multitap, required firmware and the distinction between local and online play.

## Multiplayer

Open **Multiplayer** and choose **Local play**, **LAN · same network**, or
**Online · Tailscale**.

### Playing on one PC

In **Local play**, choose a supported console game from the cover grid.
Assign each active player, then choose **Save & play**. For N64 and GameCube,
select a saved control profile and its connected controller. **Map or edit
profiles** opens the mapper; **Back to local multiplayer** returns to the setup.
The launcher checks occupied slots, duplicate controllers and overlapping keys.
Known game limits apply automatically; otherwise choose the limit for the mode
you plan to play. **Save player setup** also works with controllers unplugged.

For Wii, enable the remote slots you need, launch, then sync remotes in player
order and check their lights in-game. Dolphin manages the physical assignments;
use the game's HOME menu reconnect option to reorder them. Pass-and-play modes
can share a remote. Nunchuks may be attached or removed during play. Keyboard
setup supports Player 1; other emulated devices use advanced Wii controls.
Physical multi-remote assignment still needs hardware testing.

### Saved controller layouts

Open **Controls** and choose N64, GameCube, Game Boy/Color/Advance, PS1 or PSP. Use **New profile**
to create a named keyboard, Xbox or PlayStation layout, or **Duplicate profile**
to make another player's version. **Edit profile** edits a separate draft;
**Cancel** preserves the saved layout. Guided mapping captures each button or
stick direction after the controller returns to neutral. The control guide
switches to a rear view for underside triggers. Special keyboard keys are
available under **Edit individual controls**.

**Save profile**, then select it in a local player slot and **Save player setup**.
Profiles persist per console in `settings.json`. Reconnecting does not erase
bindings. Select the connected controller beside the profile if its device
number changed; automatic unique-device reassociation is not implemented.
Windows combines physical keyboards, so same-PC keyboard players need separate
keys. Handheld cores accept one local player; supported home-console setups
accept up to four. Online hosting can use Player
1's saved profile; N64/GameCube guests still supply one player per joining PC.
Wii's experimental online mode supports multiple local and remote players on
the same PC, with up to four explicit (PC, physical remote) assignments.

The read-only controller tester runs in an isolated SDL helper process. It
reports disconnected/stale devices and offers Retry without changing layouts.
Currently it captures SDL-recognized Xbox/PlayStation-style gamepads. Raw USB
adapter mapping and pre-game real Wii Remote connection still need additional
backend work. No physical controller was connected for this implementation's
tests. Wii titles appear in multiplayer selection with an experimental Remote
Plus motion and pointing bridge, described below.

The guides use downloaded CC BY controller meshes supplied by the user, including
their chosen low-poly N64 model. Models, renders, credits and modification notes
are in `resources/controller-guides`. Original proportions are preserved; branding
is removed. **Controls → Wii → Button mapping → Wii Remote button guide** also
offers a front/rear button reference (it does not remap real remotes).
Blender 4.3 can rebuild renders using `scripts/build-controller-guides.py` after
staging the original inputs as described in `REFERENCES.md`. SDL is statically
linked, so users do not need Blender, Rust or a separate SDL DLL installed.

Open **Multiplayer → Online · Tailscale** on each PC. Install Tailscale from
the launcher, sign in through Tailscale, and refresh the connection. Your own
PCs can use the same account; friends use their own accounts. Share only the
hosting PC using [Tailscale device sharing](https://tailscale.com/docs/features/sharing).
The recipient accepts that invitation before the PC becomes available here.
On Windows, Tailscale runs in the tray beside the clock, often under the **^**
arrow; it may not open a window. The launcher's **Tailscale devices** link opens
the browser page for managing and sharing PCs.
A single-use invitation is not a single-session permission: revoke the share
in Tailscale when its network access should end.

Save a local profile name, then add available PCs to your friends list. Profiles
and friends stay in `remote-play/profiles.json` on this PC, partitioned by the
signed-in Tailscale identity. No passwords, authentication keys, account service,
or cloud friends database are created. Entries use stable device IDs, not just
IP addresses. They are shortcuts, not access grants or proof of a person's identity.
Anyone with access to your Windows account can read/edit these local profiles.
Internet viewer settings are isolated by account and host device under
`remote-play/client-tailscale/`. Local discovery is disabled there, and cached
LAN/WAN/IPv6 routes are removed before launching. Existing LAN viewer settings
remain separate. Approved client identity and the selected host's pinned
certificate can migrate from the app's LAN profile; unrecognized hosts still
require pairing. The app never trusts a new certificate just because it appears
at a saved address.

Host: select up to three online guest PCs and apply hosting permission, then
choose a game and player assignments. Guests select the host, pair once with
host PIN approval, then use **Join**. Previously paired friends can quick-join;
each guest keeps their own keyboard bindings. The app checks the current account
and peer identity again before joining, applying controls, or allowing hosting.
During Internet sessions it refreshes identity every 15 seconds; a confirmed
account change stops owned sharing/viewer processes without closing the game.
Temporary status-query errors do not disconnect a working stream.

The Windows hosting rules restrict this installation's streaming executable to
the Tailscale interface, local Tailscale address and selected guest addresses:
TCP 47984/47989/48010, UDP 47998–48000. Administrator port 47990 stays closed by
these rules. Existing firewall permissions and Tailscale policies are unchanged;
review broader permissions separately. **Remove this app's internet hosting
permissions** removes only these rules. Removing a friend does not revoke them
or remove the underlying Tailscale share. Stopping sharing ends the game stream.

Connection checks show direct/relayed route, tunnel round-trip latency and TCP
reachability; these are not proof of UDP video or smooth gameplay. Start with
720p for relayed connections. No public port forwarding is enabled. Tailscale
IPv4 peers and the normal Windows adapter are required; IPv6-only/userspace-only
configurations are not supported. Four-player support remains limited by the
game and available upload bandwidth; four simultaneous humans/controllers still
need testing. No automated Tailscale share creation or revocation is implemented.

## Start the launcher

```powershell
.\scripts\start-desktop.ps1
```

The script prefers the release desktop executable and falls back to debug.
Drop a game file or a ZIP, 7z or RAR archive onto the window, or use **Add games →
Choose games or archives**. Defender scans a private copy before import and scans
the contents of archives after extraction. Games appear under their console in the
library. Re-importing the same file skips the duplicate. Different encodings of
the same disc, such as ISO and RVZ, count as separate files.

#### Game formats

| Console | Game files |
| --- | --- |
| Game Boy / Color / Advance | GB, SGB, GBC, GBA |
| Nintendo 64 | Z64, V64, N64, BIN, U1 cartridges |
| GameCube | ISO, GCM, CISO, GCZ, RVZ, WIA, TGC, DOL, ELF, M3U |
| Wii | ISO, GCM, CISO, GCZ, RVZ, WIA, WBFS, bootable channel WAD, DOL, ELF, M3U |
| Wii U | WUA, WUD, WUX, Wii U disc ISO, RPX, ELF, WUHB, title.tmd with its title files |
| PlayStation | CUE, TOC, CCD, M3U, PBP, CHD, PS-X EXE, BIN, IMG, ISO |
| PlayStation 2 | ISO, BIN, IMG, MDF, GZ, CSO, ZSO, CHD, ELF |
| PSP | ISO, CSO, CHD, PBP, ELF, PRX |
| PlayStation 3 | Extracted PS3_GAME/USRDIR/EBOOT.BIN, SELF, ELF. Install PKG titles in RPCS3 first. |
| Xbox | XISO disc images with the .iso extension |
| Xbox 360 | ISO, extracted XEX games, Xbox Live Arcade and Games on Demand packages (including extensionless headers). Include the .data folder for split titles. |

**Auto-detect console** reads identifying headers, including the disc inside
GameCube and Wii CISO, GCZ, WIA and RVZ containers. NKit ISO and CISO can stay
in their original formats. For shared formats such as CHD, select the console
under **Add games**. Expand **Supported formats** there to see the extensions
enabled in your own emulator profiles.

For a multi-disc or multi-file game, select its console and import the complete
archive. Keep playlists, track descriptors, disc tracks and optional subchannel
files in their original folders. Split Wii discs need the .wbfs file and its
numbered .wbf1, .wbf2, … parts together. A WUA must contain one base game and
may include its updates and DLC. Encrypted games still require the keys or
firmware used by their emulator.

Import results report actual duplicate counts, ignored text/artwork, and skipped
game filenames/formats with reasons. Long results scroll with Dismiss always
visible. A zero-game import no longer claims duplicates were skipped by default.

Scanning runs in the background with progress and **Cancel import**. Closing the
window during import cancels and waits for cleanup. Scan logs are under
`local/frontend/import-logs/`. Defender must be available; there is no bypass.
Managed storage must support same-volume hard links (NTFS on this PC). A forced
process kill or power loss can leave a `imports/pending-*` folder; these are never
loaded as games, and can be removed with the app closed.

Archive contents determine the format, so the supplied Wind Waker `.zip` (actually
7z) and Wii Sports `.7z` work directly. Standard ZIP Store/Deflate uses Rust;
7z, RAR4/RAR5 and other ZIP compression methods use a pinned 7-Zip 26.06 runtime.
Deflate64, BZip2, LZMA and PPMd ZIPs were verified, along with solid 7z and stored
RAR4/RAR5 fixtures. This is broad common-format support, not every archive variant.

On another PC, run `scripts/setup-archive-tools.ps1` to download, verify and scan
the portable decoder. It does not replace installed 7-Zip. The app verifies and
scans the decoder before use, forces the detected format, and streams approved
members into Rust-created files instead of letting 7-Zip choose output paths.
Decoder processes have a 2 GiB Windows commit-memory cap, format-specific memory
options, bounded output, cancellation and a 30-minute batch decoding deadline.
Limits remain 16 archives per batch, 4,096 entries per archive, 32 GiB per file,
and 64 GiB total extraction. Unsafe paths, links, encrypted/split archives,
malformed metadata and overlapping entries are rejected. Unpack nested and
multi-volume archives before choosing the game to import.

To use an existing game folder without copying it, open **Add games → Use files
in their current folder** and select the emulator. This option references the
original files and skips the import scan. Search, favorites,
recent launches, and console filters are implemented. DS, DSi, and 3DS-family
consoles are excluded.

Nintendo stays visible first; expand **Other consoles** for secondary systems.
Console filters combine with search, Favorites, and Recently played. Counts beside
consoles show their full library totals; the heading counts the current results.
Missing runtime/game files disable Play and explain what needs setup.

N64 Hello World and an original GBA framebuffer smoke ROM have rendered successfully.
The user confirmed keyboard gameplay in BattleTanx (movement and firing) and
Wind Waker (movement and actions). Automated virtual-controller replays verified
Wii Sports menus, pointer selection of Tennis Single Game, and on-court motion
responses with ball tosses and score progression through 30–30. Physical Wii
keyboard input remains unverified. Audio listening and save/load round trips remain unverified.
Other consoles have launch-plan tests only.

## Cartridge library

Games appear as rectangular cartridge cards, with the title underneath. The grid
adapts to the window width and keeps search, console filters, favorites and Play.
Click a card for its details; double-click it or use **Play** to launch.

Select a game and choose **Choose thumbnail…** to save a PNG or JPEG thumbnail.
The app also discovers images beside a game with the same filename stem, such as
`BattleTanx.z64` and `BattleTanx.png`. For `Wind Waker.nkit.iso`, use
`Wind Waker.nkit.png`. Missing or unreadable artwork displays a placeholder.
**Refresh thumbnails** reloads images after external changes.

Chosen artwork is stored under `local/frontend/thumbnails/` by game ID; originals
and ROMs are untouched. Images load in the background with bounded decoding and
a capped cache.

**Download missing artwork** fills gaps across the library. **Download covers
after import** is enabled by default and can be turned off in the library.
Downloads run in the background with progress, cancellation, and **Artwork
results** for missing covers or ambiguous releases. Wii/GameCube use validated
disc IDs where available; other supported systems use console and title matching.
Different regions/editions that cannot be matched confidently require your choice.
No game files are uploaded. Public artwork comes from
[GameTDB](https://www.gametdb.com/Wii/downloads) and
[Libretro's thumbnail catalog](https://github.com/libretro-thumbnails/libretro-thumbnails).

Every downloaded thumbnail is scanned by Windows Defender **before image decoding
or installation**. Local/custom images are also scanned before decoding/display;
successful scans of the exact image contents are remembered across launches for
seven days. Covers are already stored locally; opening the library does not
download them again. The first launch after this update builds the approval cache;
later launches load unchanged images without starting a Defender scan for each one.

Approvals are kept in `<home>/thumbnails/scan-cache.dat`, protected by
[Windows DataProtectionProvider](https://learn.microsoft.com/en-us/uwp/api/windows.security.cryptography.dataprotection.dataprotectionprovider)
for the local user. Content changes, expired approvals, corrupt/foreign-user cache
files or a changed cache policy require a new scan. Hashing uses the exact bytes
passed to the decoder, so changing a file while keeping its name/date does not
bypass checks. Cache writes are atomic and bounded; a cache-write failure keeps
the just-approved image usable but may require a scan on the next launch. Copying
the library to another Windows user/PC normally requires fresh approvals.

If a required scan cannot run, times out, or does not report success, the image is
blocked and the app reports the error. Scans reduce risk; they cannot guarantee
that every threat will be detected. HTTPS hosts, download sizes, image dimensions,
and decoder allocations are restricted. Scan logs are in
`<home>/artwork-scan-logs/`.

Automatic covers and source attribution are stored in
`<home>/thumbnails/downloaded/`; custom and adjacent images take priority.
**Find missing cover** works on one game; **Redownload cover** repairs an automatic
cover only after its replacement passes scanning and decoding. Existing custom
artwork is kept. Catalog indexes are cached for seven days in `<home>/artwork-cache/`;
an older cached index can be used if the provider is offline. Offline downloads,
missing titles, and rate limits leave the game playable with its current thumbnail
or placeholder.

## Resolution presets

Open **Settings → Game graphics**. N64, GameCube and Wii each have Auto,
Performance (720p target), Balanced (1080p), Quality (1440p), and Use emulator
settings. Save the presets, then launch a game. Auto is the default and selects
720p below a 1080-pixel display height, 1080p below 1440, and 1440p above that.
Unknown displays and CLI launches use 720p. Display detection accounts for DPI
and UI zoom. Auto chooses once at launch; it does not benchmark the GPU or adapt
to frame rate. Performance is the first fallback for slow games.
Managed windowed launches use a separate window size capped at1280×720, with a
smaller size on short displays; fullscreen is unchanged. Window sizing currently
uses display height, so narrow/portrait displays may need manual resizing.

This is internal 3D rendering resolution, not DLSS. N64 uses Mupen64Plus-Next's
GLideN64 viewport sizes; Dolphin uses 2x/3x/4x native rendering. These are target
categories, not exact output sizes, and original textures/menus may remain soft.
Custom cores, software renderers, and unsupported N64 widescreen ratios keep
their existing settings. Other consoles and standalone emulators are unchanged.

**Clean** and **Ultra** add native rendering quality presets:

| Preset | N64 (GLideN64) | GameCube / Wii (Dolphin hardware) |
|---|---|---|
| Clean | 1440p target, 2× MSAA | 4× native / 1440p target, 2× MSAA, 16× anisotropic filtering |
| Ultra | 2160p target, 4× MSAA | 6× native / 2160p target, 4× MSAA, 16× anisotropic filtering |

Ultra renders more detail before scaling to the visible window, including on a
1440p display, and needs more GPU power. Clean is the recommended starting point.
Neither changes the game's aspect ratio or downloads texture packs. N64's
installed core exposes no anisotropic-filtering option; its enhancement is
resolution plus MSAA. Hardware may limit available AA sample counts.

Clean/Ultra disable FSR and other post-processing shaders **for that session**,
enable smooth final scaling and disable N64 FXAA to avoid its blur. FSR's saved
preference is remembered but cannot lower these presets' resolution, even if an
older settings file has FSR enabled. Selecting another preset restores its normal
shader behavior and original AA/filtering options. Source config files, controller
settings, compatibility options and custom texture-pack preferences are preserved.
GameCube/Wii internal buffers are2560×2112 or3840×3168;1440p/2160p are target
categories, not the raw buffer height. N64 uses1920×1440/2880×2160 in4:3 and
2560×1440/3840×2160 in16:9. Fine texture and menu detail still depends on the
original assets; higher resolution cannot recreate missing artwork.

Graphics options are regenerated in `sessions/<game-id>.opt` at launch. The
winning game/folder/core/global option file is copied without changing it;
managed Wii controls retain the existing dedicated-file precedence. Changes to
core options made inside a managed session are temporary. Choose **Use emulator
settings** to maintain options in the emulator instead. Custom RetroArch
`#include` files and automatic `.cfg` overrides are not resolved by the preset
importer; use emulator settings for those advanced configurations.

### Optional FSR 1

In **Settings → Game graphics**, enable **FSR 1** independently for N64,
GameCube or Wii, then **Save graphics settings**. It is off by default, including
when loading older settings. FSR 1 is a spatial upscaler with sharpening, not AI,
DLSS or frame generation. It works on AMD and NVIDIA GPUs; this integration has
been exercised on an RTX 3080. The RX 6800 still needs hardware validation.

FSR lowers the internal resolution before upscaling to the actual game viewport.
For the usual 720p window it uses N64 640×480 (960×540 for widescreen), or Dolphin
1× native. At a fullscreen target of at least 1080p it uses N64 720p or Dolphin
2× native. The source is selected at launch, not continuously adjusted; shrinking
the window afterward can turn upscaling into downsampling. Output below720p skips
FSR. Preset labels remain the non-FSR targets. **Use emulator settings** disables
managed FSR. Clean and Ultra also disable FSR and all post-processing shaders for
the session. Higher internal resolution generally preserves finer geometry if the
GPU can sustain it; try FSR when that becomes too expensive.

Requires the `glcore` video driver and RetroArch's installed Slang shader pack:
`shaders/shaders_slang/edge-smoothing/fsr/shaders/{fsr-pass0.slang,fsr-pass1.slang,ffx_a.h,ffx_fsr1.h}`.
The generated `sessions/fsr1.slangp` uses EASU and RCAS, sharpening0.3, and disables
the upstream preset's optional film grain. Launch uses `--set-shader` to override
automatic presets for this session. Turning FSR off restores normal emulator
shader selection with presets other than Clean/Ultra; it does not delete saved presets. Missing assets or an
unsupported driver/core leave the existing resolution behavior and show a reason
in the launch notice. A runtime shader compilation failure can still make
RetroArch fall back to its stock shader; check the game log if the result looks wrong.

The shader files are supplied by [Libretro's Slang shaders](https://github.com/libretro/slang-shaders/tree/master/edge-smoothing/fsr),
with their existing Unlicense/MIT notices retained in the installed sources.
See [AMD's FSR 1 documentation](https://gpuopen.com/fidelityfx-superresolution/).
No emulator renderer fork or new Rust graphics dependency is required.

`scripts/compare-graphics.ps1` and the `frontend-core` example `graphics_probe`
prepare isolated high/low/FSR comparisons from copied settings and saves. Build
the example with `scripts/dev.ps1 build -p frontend-core --example graphics_probe --release --locked --offline`.
The script assumes this machine's1440p display and installed runtime, requires a
new trial name, captures a native screenshot at a fixed frame count and records
normal exit plus elapsed process time. Unthrottled elapsed times include startup
and shutdown; they are not measured gameplay FPS. Results live in
`local/fsr-review`; see its report for scenes, settings, measurements and limits.

## Build and verify

Requires Rust 1.89 or newer for OS file locking. This workspace uses project-local Rust MSVC and the existing Visual Studio C++
tools. On a new Windows machine, install Visual Studio's Desktop development
with C++ workload before running the Rust setup script.

```powershell
.\scripts\setup-rust.ps1
.\scripts\setup-consoles.ps1
.\scripts\dev.ps1 build --workspace --release --locked
.\scripts\dev.ps1 test --workspace --locked
.\scripts\dev.ps1 fmt --all '--' --check
.\scripts\dev.ps1 clippy --workspace --all-targets '--' -D warnings
```

Quote `'--'` when using the PowerShell wrapper. Ordinary native Cargo commands
do not require this workaround. The wrapper keeps temporary build/test files
under `.tools/tmp` and restores the caller's environment.

Only Windows x64 has been exercised. Other platforms require their own installed
RetroArch and core libraries; the Windows setup script is not portable.

## Console integrations

Open **Consoles** to install only the emulators you want. No consoles are selected by default. Downloads are verified and Defender-scanned; each console lists any remaining BIOS, firmware or controller steps.

| Consoles | Emulator | Controller setup |
|---|---|---|
| Game Boy, Game Boy Color, Game Boy Advance | mGBA | Named launcher layouts and guided mapping |
| Nintendo 64 | Mupen64Plus-Next | Named launcher layouts and guided mapping |
| GameCube, Wii | Dolphin | GameCube layouts and Wii Remote setup |
| Wii U | Cemu | Cemu Input settings |
| PlayStation | Beetle PSX HW | Named launcher layouts; BIOS required |
| PSP | PPSSPP | Named launcher layouts |
| PlayStation 2 | PCSX2 | PCSX2 controller profiles; BIOS required |
| PlayStation 3 | RPCS3 | RPCS3 Pads; Sony firmware required |
| Xbox | xemu | xemu Input settings; console boot files required |
| Xbox 360 | Xenia Canary | Xenia input backend; game compatibility varies |

Installation support does not mean every game is compatible. Native-emulator controller mapping remains in those emulators. Commercial PS/Xbox gameplay has not yet been validated in this project. See [Console support](docs/CONSOLE-SUPPORT.md) for multiplayer limits and requirements.

Guests can join N64, GameCube and Wii streams with only Join tools installed. Only the host needs the emulator, game and required console files. Other consoles do not yet have launcher online support.

Unsupported placeholder consoles are no longer offered. Existing custom profiles and games are preserved when updating. **Consoles → Emulator settings** opens a configured profile or adds a custom emulator for a supported console. Standalone arguments use one argument per line, with `{rom}` for the game path, and are passed directly without a shell.

## Controller configuration

Open **Controls** for console-specific profiles, player assignments, and mapping
across RetroArch consoles. Defaults: left stick I/J/K/L, right stick 8/4/5/6,
RetroPad A/B = X/Z, Start = Enter. Keys produce full analog deflection. These
bindings are session-only; disabling the profile restores the existing base config.
The Controllers page includes a guide showing each console's buttons using your
current key assignments. N64 A is **Z** with the default Mupen64Plus mapping;
GameCube A is **X**. Focus the game window before using the keyboard.
Physical button/axis bindings remain intact, but saved core/game remaps are
bypassed while managed keyboard controls are enabled. Standalone emulators keep
their own controls. A separately enabled Wii keyboard override takes priority.

The Wii configuration screen supports four
real/emulated controller slots, real-remote scanning, sensor-bar position, emulated
pointer range/offset, gamepad dead zones and Player 1 keyboard bindings. Save the
draft and enable it to apply on the next Wii launch with the Dolphin Libretro core.
It is off by default and does not change other consoles or standalone Dolphin.
With keyboard overrides enabled, **hold F12 for RetroArch hotkeys**, such as
F12+F1 for the menu, so gameplay keys cannot also reset/pause the emulator.

For keyboard-only Wii testing, select **Keyboard + motion preset** and save.
With defaults, **X+Z** presses Wii A+B, **Enter** is Plus, **R** shakes the remote,
and **I/J/K/L** tilts it. Hold **T** with top-row **8/4/5/6** to move the pointer;
release T and use those same direction keys to swing. This uses the core's
relative stick-pointer mode because its mouse-pointer mode does not wire swing.
Switching pointer mode or disabling Wii keyboard bindings turns this motion mode
off. Tennis has an automated gameplay check; the other Wii Sports activities
still require validation and may work better with a real remote. After resuming
a paused game, release direction keys briefly before moving the pointer: this
core's relative pointer can jump on its first update after a long pause.
Managed Wii launches explicitly select the dedicated options file. Existing
graphics/audio values missing from it are copied from the standard Dolphin
per-core options file; explicit dedicated values win. Custom RetroArch config
directories/includes are not resolved by this migration.

Open **Controls → Wii → Connect Wii Remotes** for local player setup and diagnostics.
Use a **1–4 remotes** quick setup, or choose each Player 1–4 controller type
individually. **Save Wii setup** works without a game running. It shares the same
saved setup as Button mapping, preserves custom bindings/calibration and leaves
other consoles' settings alone. **Save & launch game** uses those exact four slots;
it does not replace a saved multiplayer setup with a separate default count.
Quick setup intentionally replaces the four slots. The number of remotes is not
always the number of people: choose the people/mode inside the game, since some
turn-based games share remotes.

For an official **Wii Remote Plus**, choose **Real Wii Remote**. Dolphin handles
its built-in MotionPlus and attached extensions; the emulated MotionPlus option
is for simulated controllers. Use **Standard Bluetooth** with the normal Windows
Bluetooth driver. Press each remote's red SYNC button after launching. Dolphin
owns Bluetooth connection/report configuration; the optional Windows input test
only observes shared HID input. Connect and check game input before enabling it.

The running game's configured slots are displayed separately from edits for the
next launch. Each has a manual **I checked this player in game** checkbox. These
checks reset on each launch and on reconnect/LED changes observed by the monitor.
They are not automatic proof of assignment. Dolphin chooses physical remotes from
its connection pool; persistent Bluetooth-identity-to-player locking is not
implemented. Sync one remote at a time, check its physical player light and game
response, and recheck after battery changes/reconnections. Already-connected
remotes can retain a different order. Use the game's HOME → Wii Remote Settings →
Reconnect where available, or turn remotes off and reconnect in the intended order.

The panel distinguishes detected interfaces, fresh reports, idle input and errors.
It shows pressed buttons, buttons tested during this run, raw accelerometer bars,
infrared reference points and the last reported player LEDs/low-battery flag.
Idle reports do not prove disconnection. Cards say **Observed device**, not Player;
their short device references identify the Windows interface, not a permanent
player assignment. The last LED status includes its age and is cleared when the
interface reconnects. Monitor device numbers and reported LEDs are not a verified
mapping to Dolphin's game slots. The observer sends no device
commands and changes no pairing, drivers, output reports or Bluetooth services.
Stop monitoring closes only its own helper; it leaves the game running.

The helper scans up to 16 candidate interfaces to tolerate remembered/disconnected
devices, prioritizes reporting or previously tested devices for four cards, and
reports overflow. Start/restart performs a bounded Bluetooth inventory check.
Buttons and accelerometer/basic or extended IR reports are decoded; MotionPlus
gyro, extension controls, interleaved motion and calibrated orientation are not.
The running game determines which reports are available. This Windows tester
cannot observe Bluetooth passthrough, unrecognized clone interfaces or other
operating systems.

**USB Bluetooth passthrough** is an optional connection mode in the same panel.
It uses the bundled Dolphin core directly; no standalone Dolphin installation or
core update is required. Close any game, select this mode and a Wii game, then
choose **Save & launch game**. Focus the game, tap **F12**, and
press each remote's red SYNC button one at a time. **F11 + F1** opens the RetroArch
menu in this mode. Up to four remotes can be used, subject to adapter and game
support. Wii keyboard simulation is disabled, and buttons/motion must be tested
in the game because the Windows input monitor cannot observe passthrough.

Use a dedicated compatible USB adapter configured manually with **libusbK**.
Verify its hardware IDs before replacing its driver; the app does not change
drivers. Keep built-in Intel Bluetooth for ordinary devices. Some Intel hardware
may support passthrough, but changing its driver removes normal Bluetooth use;
the Intel name alone does not establish compatibility. A DolphinBar is not a
passthrough adapter. A separately powered sensor bar is still needed for pointing.

For hardware choices and the exact Windows setup steps, see
[the passthrough guide](docs/BLUETOOTH-PASSTHROUGH.txt). It covers an original Wii
Bluetooth module in a USB adapter and the ASUS USB-BT500 supported by Dolphin's
Realtek firmware loader. Some Realtek adapters require Internet access on first
use: the core automatically downloads missing firmware, and our Defender game
import scan does **not** cover that download. Pairing is stored per game and
saved on normal exit, so another game's first launch may require another SYNC.
Use the game's own saves; passthrough save states are unsupported/unverified and
states cannot be transferred between standard Bluetooth and passthrough modes.

The PC's Intel Bluetooth adapter was detected. No physical Wii Remote was connected:
report decoding is tested with synthetic fixtures; real-device coexistence with
Dolphin, reconnection and four-player hardware behavior still require validation.
Passthrough adapter/remote compatibility also requires a physical test; support
for a particular aftermarket remote is not guaranteed.
Use an existing Nintendo remote first; an aftermarket remote is not required.
Original GameCube and N64 controllers need compatible USB adapters; controller
mapping and any required adapter drivers depend on the adapter.

**Remote Plus hardware test checklist:**

1. Save two or four Real Wii Remote slots, restart the launcher and verify all four
   slot choices remain. Only enabled slots should appear as usable game controllers.
2. Launch Wii Sports and sync one remote at a time. Check physical lights and press
   A separately on each remote to verify who controls each in-game player. Mark a
   player checked only after its game response is confirmed.
3. Test buttons, pointing and motion per player. Wii Sports exercises basic motion;
   use a MotionPlus game such as Wii Play: Motion for gyro behavior. The input test
   does not decode MotionPlus gyro or Nunchuk controls, so test those in-game.
4. Disconnect one remote, reconnect it, and verify both players again without
   restarting the game. Repeat after changing batteries and after relaunching.
5. Change a slot while the game runs and save. The displayed running setup must
   stay unchanged until the next launch; the next game must use the newly saved slots.

Automated tests cover persistence, save failure, mixed/empty slots, reconnect
status invalidation and the actual Dolphin core's one-to-four slot configuration.
They do not establish physical pairing order, multiplayer gameplay or Remote Plus
hardware compatibility. The separate online bridge now carries Wii buttons,
accelerometer, MotionPlus gyro and raw IR observations. Physical Remote Plus
testing and the two-PC Wii gameplay check are still pending.

### Online Wii — experimental

All PCs need WiiLobbyUpdate10 and its matching GameOnly runtime. Select
**Multiplayer → Host → Wii**, select a game, confirm its player limit and choose
2–4 players. Open the lobby first; the game starts only when the host presses
**Start game** after the enabled player slots have fresh controller input.

Up to three guest PCs can join the waiting lobby through the existing paired
home-network or Tailscale connection. Each PC claims available player slots and
assigns its own connected remotes. Multiple players can share a guest PC; the
combined total is four. Nobody can overwrite another PC's occupied slot.
Disconnected guests' claims expire; they can rejoin and claim available slots.
Closing the game view keeps the room and controllers connected. **Leave lobby**
releases that PC's slots. Only the host can end the shared game.

On every PC, use **Connect my Wii Remotes**, then press each remote's red SYNC
button. Keep them still while MotionPlus initializes. Hold A to identify a
remote before assigning it. Player LEDs are requested to match the assigned
slot; physical LED/order verification is still pending.

A Nunchuk is optional and detected live: plug it into the assigned Remote or
remove it during play, without changing the slot or relaunching. Independent
motion, calibrated stick and C/Z are carried to the host. The game decides
whether an attachment is required, optional or unsupported. The connection
panel shows attachment/calibration status. There is no pre-launch attachment
choice. Classic Controller, Balance Board and rumble feedback are not carried.

Each pointing display needs a powered sensor bar. A friend's Mayflash DolphinBar
should use **Mode 4** and its SYNC button, then sync the remotes. Another PC can
use ordinary Windows Bluetooth plus a powered IR bar; adapter types need not
match. DolphinBar hardware has not been tested here. This input path uses
normal drivers, not USB Bluetooth passthrough. Close other Wii input apps first.

Wii Controls includes an optional Nunchuk guide with original unbranded Blender
renders and C/Z/stick highlights. For an emulated Player 1 Remote + Nunchuk with
custom keyboard controls enabled, **Map this control** captures a key; **Save
controls** persists it. Physical attachments need no remapping. Opening the
guide does not attach a Nunchuk or alter your active controller setup.

Inputs use mutually authenticated, host-certificate-pinned TLS. Session tickets,
claim revisions and ownership epochs reject stale/conflicting updates; duplicate
local devices are blocked. Stale motion/buttons release independently. The
emulator receives input through a current-user/SYSTEM-only local pipe. Streaming
is blocked before the host binds the selected game process; no desktop fallback
is allowed. Guest cancel requests cannot stop other viewers. RTSP handshakes
wait asynchronously so admission does not block Wii input requests.

Physical Remote Plus/Nunchuk calibration, hotplug, pointing, player LEDs and
multiplayer gameplay across real PCs remain unverified until hardware testing.
Game modes may require fewer remotes than players or assign their own turn
order. Unknown game limits require manual confirmation.
