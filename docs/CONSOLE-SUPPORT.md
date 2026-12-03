# Console support

Choose **Controls → Console** for mappings. Saved launcher profiles work with keyboards, Xbox controllers and PlayStation controllers. They are separate for each console. **Multiplayer → Local play** launches a game's own shared-screen or split-screen mode; it cannot add multiplayer to a single-player game.

| Console | Emulator | Controller setup | Local multiplayer | Launcher online lobby |
| --- | --- | --- | --- | --- |
| Game Boy / Color / Advance | mGBA | Named launcher profiles and guided mapping | One controller; link cable not integrated | No |
| Nintendo 64 / GameCube | Mupen64Plus-Next / Dolphin | Named launcher profiles and guided mapping | Up to four, game dependent | N64 / GameCube game streaming |
| Wii | Dolphin | Wii Remote setup | Up to four players | Motion/pointing streaming; hardware validation still pending |
| Wii U | Cemu | Native Input settings and named profiles | Game dependent; choose the required emulated controller | No |
| PlayStation | Beetle PSX HW | Named launcher profiles; Digital or DualShock | Two by default; up to four with Port 1 Multitap in supported games | No |
| PSP | PPSSPP | Named launcher profiles and guided mapping | One controller; ad-hoc not integrated | No |
| PlayStation 2 | PCSX2 | Native named profiles through Settings → Controllers | Two by default; supported games can use Multitap | No |
| Original Xbox | xemu | Native Input settings, keyboard or gamepads | Up to four, game dependent | No |
| Xbox 360 | Xenia Canary | Native input backend/configuration; build dependent | Game and emulator dependent | No |
| PlayStation 3 | RPCS3 | Native Pads setup and profiles | Game dependent | No |

The native setup panels open the configured emulator without a game and use the same working directory as normal launches. Close the setup window before playing. The launcher tracks windows it opens and blocks duplicate setup processes and game launches while one is still running. It does not overwrite native emulator controller profiles.

## Game Boy import and controls

Drop an archive into the library. Defender scans the archive and extracted files; cartridge headers identify GB, GBC and GBA. Color-compatible cartridges sort under Game Boy Color even if their filename ends in `.gb`. Invalid or unusual homebrew headers may need manual import with the correct console selected. Automatic PlayStation/Xbox disc detection is not implemented; use manual import and keep disc tracks beside their CUE/playlist.

In Controls, select the console, enable saved profiles, assign Player 1 and save. Choose **Edit profile** or **New profile** for guided mapping. Game Boy/Color show A, B, Start, Select and the D-pad; Advance also has L/R. Reconnect a controller and check its selected device number before playing.

## PlayStation local play

Use Digital for older games. Enable DualShock when the game supports analog sticks. The core's analog-mode toggle is Start + Select + L1 + L2 + R1 + R2 held for one second. For Players 3–4, enable Multitap on Port 1; launcher Players 1–4 then correspond to that Multitap's A–D slots. Port 2's Multitap remains disabled. Games that expect a different accessory arrangement need native emulator configuration instead.

The launcher does not yet have a PS1 per-game player-count database. Choose the limit for the game's multiplayer mode in Local play. Four controller assignments do not imply every game supports four players. Native emulators manage their own assignments and limits.

## Installation and required files

Open **Consoles**, select the consoles you want, then choose **Install selected**. Downloads are checksum-verified and Defender-scanned before extraction. Extracted files are scanned before they become available. Shared components are installed once. Nothing downloads just by opening this page.

- N64, Game Boy/Color/Advance, GameCube and Wii include their emulator support files.
- PlayStation and PlayStation 2 require a BIOS from your console. xemu requires your MCPX and flash BIOS; **Download starter disk** supplies the official free dashboard/HDD image without replacing an existing disk.
- PlayStation 3 needs Sony's official system software. Use the firmware link in Consoles, then install it through RPCS3.
- Wii U encrypted images require your matching keys. PSP includes the support assets for the pinned core.
- No games, console BIOS or decryption keys are downloaded.

The table lists available launch integrations, not a claim that every game works. PS2, PS3, Wii U, Xbox and Xbox 360 use the emulator's own controller setup; launcher mapping profiles do not apply to those integrations yet.

Unsupported placeholder consoles are no longer offered in setup or controller menus. Older custom emulator profiles remain readable and existing games remain in the library, under **Custom games** when filtering by console.

Joining a friend installs only the streaming client. Guests do not need the console emulator, games, firmware or BIOS. Hosting installs the game-streaming runtime separately.

Remote play can connect different app releases when their streaming features match. See [Remote compatibility](REMOTE-COMPATIBILITY.md). Online support remains N64, GameCube and Wii.

## Validation

Automated Rust tests cover mappings, settings migration, player limits, PS1 device IDs and four-to-two-player transitions, native command arguments, and scanned archive sorting. `scripts/test-handheld-cores.py` runs original diagnostic ROMs in the installed mGBA DLL and checks emulated input registers for GB/GBC/GBA. It requires a previously scanned core and does not test host keyboard events or physical controllers.

Real-game testing remains necessary for PS1/PSP and the native emulators. No new commercial game compatibility or four-controller hardware result is claimed.

References: [mGBA](https://docs.libretro.com/library/mgba/), [Beetle PSX HW](https://docs.libretro.com/library/beetle_psx_hw/), [PPSSPP assets](https://docs.libretro.com/library/ppsspp/), [PCSX2 controllers](https://pcsx2.net/docs/configuration/controllers/), [xemu controllers](https://xemu.app/docs/controller/).
