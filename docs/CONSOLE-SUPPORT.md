# Console support

Choose **Controls → Console** for mappings. Saved launcher profiles work with keyboards, Xbox controllers and PlayStation controllers. They are separate for each console. **Multiplayer → Local play** launches a game's own shared-screen or split-screen mode; it cannot add multiplayer to a single-player game.

| Console | Emulator | Controller setup | Local multiplayer | Launcher online lobby |
| --- | --- | --- | --- | --- |
| Game Boy / Color / Advance | mGBA | Named launcher profiles and guided mapping | One controller; link cable not integrated | No |
| Nintendo 64 / GameCube | Existing bundled cores | Named launcher profiles and guided mapping | Up to four, game dependent | Existing support |
| Wii | Existing Dolphin core | Existing Wii setup | Existing four-slot setup | Existing motion/pointing support; hardware validation still pending |
| Wii U | Cemu | Native Input settings and named profiles | Game dependent; choose the required emulated controller | No |
| PlayStation | Beetle PSX HW | Named launcher profiles; Digital or DualShock | Two by default; up to four with Port 1 Multitap in supported games | No |
| PSP | PPSSPP | Named launcher profiles and guided mapping | One controller; ad-hoc not integrated | No |
| PlayStation 2 | PCSX2 | Native named profiles through Settings → Controllers | Two by default; supported games can use Multitap | No |
| Original Xbox | xemu | Native Input settings, keyboard or gamepads | Up to four, game dependent | No |
| Xbox 360 | Xenia Canary | Native input backend/configuration; build dependent | Game and emulator dependent | No |
| PlayStation 3 | RPCS3 | Native Pads setup and profiles | Game dependent | No |
| PlayStation 4 / 5 | Existing experimental manual integrations | Emulator configuration | Not verified here | No |
| PS Vita / Xbox One / Xbox Series | Not integrated | Unavailable in the launcher | Unavailable in the launcher | No |

The native setup panels open the configured emulator without a game and use the same working directory as normal launches. Close the setup window before playing. The launcher tracks windows it opens and blocks duplicate setup processes and game launches while one is still running. It does not overwrite native emulator controller profiles.

## Game Boy import and controls

Drop an archive into the library. Defender scans the archive and extracted files; cartridge headers identify GB, GBC and GBA. Color-compatible cartridges sort under Game Boy Color even if their filename ends in `.gb`. Invalid or unusual homebrew headers may need manual import with the correct console selected. Automatic PlayStation/Xbox disc detection is not implemented; use manual import and keep disc tracks beside their CUE/playlist.

In Controls, select the console, enable saved profiles, assign Player 1 and save. Choose **Edit profile** or **New profile** for guided mapping. Game Boy/Color show A, B, Start, Select and the D-pad; Advance also has L/R. Reconnect a controller and check its selected device number before playing.

## PlayStation local play

Use Digital for older games. Enable DualShock when the game supports analog sticks. The core's analog-mode toggle is Start + Select + L1 + L2 + R1 + R2 held for one second. For Players 3–4, enable Multitap on Port 1; launcher Players 1–4 then correspond to that Multitap's A–D slots. Port 2's Multitap remains disabled. Games that expect a different accessory arrangement need native emulator configuration instead.

The launcher does not yet have a PS1 per-game player-count database. Choose the limit for the game's multiplayer mode in Local play. Four controller assignments do not imply every game supports four players. Native emulators manage their own assignments and limits.

## Installation and required files

- The development checkout already contains mGBA, Beetle PSX HW and PPSSPP cores. PS1's installed build needs the appropriate user-supplied BIOS described in Emulators → Setup guide. PS2 needs a user-supplied BIOS. xemu needs MCPX, flash BIOS and an Xbox HDD image; games must be compatible XISO images.
- `scripts/setup-expanded-consoles.ps1` installs pinned portable xemu 0.8.139 and PCSX2 2.8.2. Downloads are SHA256 checked and Defender scanned before extraction; extracted files are scanned again. Existing installations are preserved. Native controller setup remains in those emulators for this iteration.
- `scripts/setup-psp-assets.ps1` installs assets from source revision `cdf563b85c42c275ec2835a0883f48d63a9c9406`, matching the pinned installed PPSSPP core. It refuses a different core hash or an existing asset directory. The launcher reports missing PSP support files before launching.
- No games, console BIOS, keys or HDD images are downloaded. The v0.1.4 release updates the launcher; it does not bundle the optional PS1, PSP, PS2 or Xbox runtimes. The v0.1.3 Windows ZIP supplies the base installation and mGBA. A future expanded distribution must include pinned binaries, matching sources/licenses, package validation and installer checks before publication.

Remote play can connect different app releases when their streaming features match. See [Remote compatibility](REMOTE-COMPATIBILITY.md). Online support remains N64, GameCube and Wii.

## Validation

Automated Rust tests cover mappings, settings migration, player limits, PS1 device IDs and four-to-two-player transitions, native command arguments, and scanned archive sorting. `scripts/test-handheld-cores.py` runs original diagnostic ROMs in the installed mGBA DLL and checks emulated input registers for GB/GBC/GBA. It requires a previously scanned core and does not test host keyboard events or physical controllers.

Real-game testing remains necessary for PS1/PSP and the native emulators. No new commercial game compatibility or four-controller hardware result is claimed.

References: [mGBA](https://docs.libretro.com/library/mgba/), [Beetle PSX HW](https://docs.libretro.com/library/beetle_psx_hw/), [PPSSPP assets](https://docs.libretro.com/library/ppsspp/), [PCSX2 controllers](https://pcsx2.net/docs/configuration/controllers/), [xemu controllers](https://xemu.app/docs/controller/).
