# Version 1.0 development

Development builds use `scripts/dev-isolated.ps1`. This sets a separate Cargo target directory and `MULTICONSOLE_HOME` under `local/development-v1`. The window is titled **MultiConsole · Development**. Do not copy development executables into the working installation or launch them with the working home.

The working setup is `local/frontend` with `target/release/multiconsole-desktop.exe`. Preserve its settings, library, profiles, saves and emulator directories. Remote tests must use a separate folder from `D:\MultiConsole`; do not run its updater or change its normal configuration.

## Release work

- Optional console installation, with no consoles selected by default.
- Separate guest tools from hosting tools. Guests need no game, BIOS or emulator.
- Automatic downloads from official publishers, or fixed release assets for upstream builds without stable downloads. Verify hashes and scan downloads and extracted files.
- PS3 firmware from Sony and xemu's free starter HDD can be offered separately. PS1/PS2 BIOS and Xbox boot files remain user imports.
- Console → player → saved layout → Map buttons. Keep diagnostics and advanced details secondary.
- Add supplied controller models after scan, license/provenance checks and cleanup; remove the PS1 console/disc.
- Add native console setup and mapping adapters where verified. Clearly identify remaining native setup steps and unsupported online modes.
- Critic review, compact-window usability checks, isolated installer tests and two-PC remote-play checks before release.

The original checkpoint below predates promotion. The release scope and remaining gameplay limits are in `RELEASE-1.0.0.md`. Existing PS/Xbox games and BIOS are unavailable for gameplay validation; diagnostic/configuration tests do not establish commercial game compatibility.

## Checkpoint — 2026-12-02

Completed in the isolated development build:

- Console picker limited to 13 maintained integrations: GB/GBC/GBA, N64, GameCube, Wii, Wii U, PS1/PSP/PS2/PS3, Xbox and Xbox 360. Unsupported preset entries are no longer added or advertised. Existing custom profiles and games remain readable; old games remain reachable under Custom games.
- Optional per-console installation with shared components, checksum checks, Defender scans before and after extraction, cancellation and preservation of custom emulator paths/arguments. The PSP source download extracts only its assets. Xbox's optional starter disk never replaces an existing disk.
- Guest-only streaming installer. It does not download console emulators, games, BIOS or hosting tools. The standalone Wii connection tool check no longer installs Moonlight unnecessarily.
- Compact console cards, a fixed install/search toolbar, direct Edit layout actions beside player profiles, and game-detail shortcuts to Controls and Console setup.
- Background stable-release check once per launch, enabled by default. New-version prompt offers Update or Not now; Update opens Settings and stops passive input testers. Download and installation remain explicit. Games, lobbies, connected Wii Remotes and unsaved edits defer updates. Opt-out persists in Settings. Offline/current/no-release results do not interrupt startup.
- Isolated build wrapper and development window title. Direct workspace debug builds default to development data. `build-transfer.ps1` also builds into the isolated target; package-friends uses that output by default.
- Starter source inventory corrected. Wii helper's nlohmann/json 3.11.3 single header and MIT license are included so its build no longer depends on a Sunshine build tree.
- Added supplied GB, GBA SP, PS1, PS2, PS3, Xbox and Xbox 360 model guides. PS1's console/disc/cable were removed. GB/GBA/PS1 guides highlight the current mapper step; native emulator pages provide a separate Button locations reference. The PS1 digital model switches to the supplied DualShock layout for analog-stick actions. Credits retain the distinct BY-NC and BY-SA licenses, including a package-level notice.

Validation:

- `cargo test --workspace --locked`: **198 passed, 18 ignored**, no failures. Ignored tests need hardware, explicit runtime fixtures or live release installation; they are not counted as validated gameplay.
- Strict workspace Clippy and formatting passed. Regression coverage includes legacy profile preservation, optional-install cancellation and archive boundaries, PowerShell long-path normalization, update preference migration, startup scheduling, offline handling and modal click/Escape behavior.
- All 13 console installations completed in `local/development-v1/installer-tests/console-s6Pws1` with real archives, checksums, Defender scans, extraction and settings checks. Log: `local/development-v1/console-install-check-5.log`. This confirms installation, not PS/Xbox gameplay.
- Guest-only installation and scans passed locally and on the RX 6800 PC at `D:\MultiConsole-Development\guest-install-check`. Log: `local/development-v1/remote-guest-check.log`. Both normal installations remained unchanged.
- Actual startup GitHub check verified in the development UI using a separately copied/scanned GitHub helper and the user's existing sign-in. Settings showed "You're up to date" without clicking Check for updates. The new-version consent UI was tested in memory with click/Escape events.
- Compact 900x640 Library, Consoles, Controls and Settings inspected. Normal local executable, settings and library hashes still match `local/development-v1/protected-before.json`.
- Critic reviewed installers, source packaging, support filtering and startup update lifecycle; reported issues were fixed, with no remaining blocker in the revised startup flow.
- Subsequent model changes: all seven archives and their extracted/nested files passed Defender; final rendered guide assets also passed. The critic caught the PS2 scan's translucent material and incorrect camera orientation; both were fixed, anchors were updated, and the follow-up review found no blocker. The Game Boy wizard's A highlight and Escape cancellation were checked in the development UI. After these changes, desktop tests passed (38 passed, 2 ignored) and strict workspace Clippy passed. The working executable, settings and library hashes remain unchanged.

Release checklist recorded before promotion:

1. Native PS2/PS3/Xbox controller mappings still use the emulator's own UI; the new guides are button-location references. Do not claim integrated launcher mappings for these backends. Decide whether native setup is the documented 1.0 scope or add verified adapters before promising that capability.
2. Publish the exact pinned core archives and game-only runtime referenced by `resources/console-downloads.json`, with matching sources/licenses. Its v1.0.0 component assets do not exist yet. The install smoke used verified cached core archives and official publisher downloads.
3. Build and validate a new minimal starter ZIP and its updater assets from release-mode development output. No 1.0.0 ZIP, tag, or release has been published in this iteration.
4. Repeat an actual isolated two-PC video/audio/gameplay test. The second PC is reachable, and guest installation passed. Current host firewall rules are scoped to the working Sunshine executable; the isolated host needs its own narrowly scoped rule and Windows administrator approval. Do not rewrite the working rules or reuse its host state.
5. Commercial PS/Xbox gameplay still needs user-supplied games and required BIOS/firmware. No such compatibility test has been performed. Physical Remote Plus/Nunchuk/IR and four-player hardware tests remain separate from protocol tests.

## Production promotion — 2026-12-02

The user requested promotion to production after inspecting the development build. Version 1.0.0 uses native emulator controller settings for the new standalone backends, with button-location references in MultiConsole. Online modes remain N64, GameCube and Wii. The release notes retain the untested gameplay and hardware limits above.

- Release-mode desktop and static-CRT Setup built successfully in the isolated target.
- All 198 automated tests passed (18 hardware/live tests ignored), and strict workspace Clippy passed. The sandbox denied four file-link fixtures; the same suite passed with normal Windows filesystem permissions.
- A minimal starter passed Defender, fresh Setup, repeat Setup, rebased paths, absence of optional emulators/streaming tools, controller helper startup and saved-settings preservation.
- Starter and updater executables have identical SHA-256 hashes. A real 0.1.5 executable was replaced by 1.0.0 in a disposable initialized installation; settings remained byte-for-byte unchanged and Launch validated the resulting package.
- The critic reviewed release packaging, source/licensing inventory, update preservation and the starter checks; no code blocker remained. Private optional downloads and final uploaded assets must be verified before the draft is made the latest release.

Production results:

- Published v1.0.0 as a normal latest GitHub release from `294cb28`. All 23 assets matched their local size and SHA-256 after upload; all binaries, source archives and notices passed Defender. The source archives include the exact Beetle/PPSSPP revisions embedded in the shipped cores.
- Fresh Host tools downloaded from the release and passed archive/extracted scans. The published private-console path then installed GB, PS1 and PSP successfully in an isolated empty library, without installing multiplayer tools. Its test helper now includes the GitHub helper integrity receipt; an earlier missing receipt made that fixture use the public API and receive HTTP 404.
- The live updater found the published update but correctly blocked installation after the user reopened the normal app and Wii Sports. No game was stopped for this check. The earlier real 0.1.5-to-1.0.0 disposable update test passed; a second live installation was not performed during gameplay.
- Promoted the verified release executable to the normal `target/release` path. The previous executable and root JSON/CFG files are backed up under `local/production-backups/v1.0.0`. All 30 original library entries remain present. The normal app is running; development data remains separate.
- The development-only download-helper receipt fix and these verification notes follow the release commit; the tagged executable and published asset hashes are unchanged.
