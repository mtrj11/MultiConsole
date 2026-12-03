# Wii Miis and mouse pointing — development checkpoint

## Using mouse pointing

In **Controls → Wii → Wii Remote setup**, choose Standard Bluetooth and assign a Real Wii Remote. Turn on **Use mouse for pointing (no sensor bar)**, choose its player, and save. Relaunch the game. Move the mouse over the game to point; buttons, motion and Nunchuk input still come from the remote. Turn the option off and relaunch to use the remote's camera again. USB Bluetooth passthrough does not support this option.

In an online Wii lobby, connect and assign the remotes on each PC. Each remote has a **Use mouse for pointing** switch. One mouse can point for one remote on that PC. Choose 16:9 or 4:3 to match the game picture. The switch applies during play; other players keep their own inputs. Guests use an absolute mouse cursor within their owned Moonlight window. Windows mouse injection on the host remains disabled.

Local pointing requires the new Dolphin module. Old cores are rejected with an update instruction when the option is enabled. The new module installs beside the old one. Updating a managed installation selects the new core; a custom core stays selected until the user chooses **Use installed Wii module**.

## Miis

**Consoles → Wii → Miis** opens the Mii manager. Create/edit through Mii Channel, import an existing RFL_DB.dat, export, or restore a backup. Keyboard & mouse mode is available separately from saved Wii controls. Shared collections copy into each managed Wii game's NAND before launch and return after normal exit. Conflicting collections require a choice; backups preserve replaced data and Mii identities. Online games use the host's collection.

Mii Channel is Nintendo software supplied by the user, not covered by this project's MIT license. Its ZIP is staged locally as a separate optional Wii-module release asset; no Nintendo software is in the source tree. The Wii module's Mii Channel setup preserves an existing collection on repeat installation.

## Validation on 2026-12-02

- Full Rust suite: **214 passed**, with hardware/network integration tests separately ignored. Strict workspace Clippy passed.
- Native camera test: basic, extended and interleaved IR formats, mirrored X, screen edges and invisible-pointer payloads passed.
- Rust regression checks cover opt-in migration, persisted selected player, older-core rejection, native-core marker crossing a read boundary, slot changes, passthrough, local settings during online hosting, fresh/stale inputs, player isolation, window PID changes, session changes and restoring physical IR.
- Defender found no threats in the rebuilt core and input helper. The revised helper is embedded with its matching SHA-256 receipt.
- The new core's real scanned install/reinstall test passed and preserved the previous module. Mii Channel's scanned install/reinstall test preserved the user's Mii collection.
- UI inspected at a compact window size: Wii pointer toggle/player selector/save and Mii manager. Saved pointer setting was verified on disk.
- Wii Sports reached its title screen with the new core, real-remote slot and mouse option enabled, and closed normally. This is a startup test, not a physical-pointer gameplay test.
- A user-created Mii was preserved; the shared database and the Wii Sports copy have identical hashes.
- Critic reviewed the controller and Mii paths. Identified orientation and slot-normalization issues were fixed; no remaining functional blocker was found in the reviewed pointer paths.

Physical remote pointing accuracy, focus/fullscreen behavior with hardware, and two-PC hybrid gameplay still need hands-on acceptance testing. A startup screen and synthetic routing tests do not establish those results.

## Isolation and release state

Production remains `target/release/multiconsole-desktop.exe` with home `local/frontend`. Its executable hash is unchanged: `291fa701063fd2a24391bcdeeaf5be08f341674b7ea3be1b51c79c3a246be598`. The other PC's normal installation was not changed.

The development app uses `local/development-v1/target/debug/multiconsole-desktop.exe`. The tested Mii home is **local/development-v1/mii-live-4**; preserve it because it contains the user's new Mii. Its scanned local core is under `cores/mouse-v1`. Do not launch the development executable against the normal home.

This update is version **1.0.1**. Its catalog uses release assets `dolphin-mouse-v1.zip` and `mii-channel-v6.zip`. Publish those dependencies with the frontend and the matching modified Dolphin and Wii helper sources. The existing game-streaming runtime stays unchanged. Do not use the old game-only packaging script's default destination: it points at the working installation.
