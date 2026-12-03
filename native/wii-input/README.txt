MultiConsole active Wii Remote helper (GPL-3.0-or-later)

Vendored WiiUse: https://github.com/wiiuse/wiiuse
Commit: e769bd73860a4f941bd110ebae5a790f968b71e3
License: wiiuse/LICENSE. Preserve source and license when distributing the helper.
Build: scripts/build-wii-input.sh using the project's MSYS2 UCRT64 toolchain.

Local modifications: stable HID-path identity, actual data-report timestamps,
duplicate-interface exclusion, completed/cancelled overlapped I/O before buffer reuse,
and corrected disconnected handle cleanup. The Rust frontend remains a separate process.

Only exact Nintendo Wii Remote names are discovered by the optional active helper.
SYNC-button authentication uses the host Bluetooth address, then enables the device's
HID service. It does not replace drivers, remove pairings or send OS keyboard input.
The helper owns real remotes while hosting/joining; the emulator receives emulated
Remote Plus input over the private game-only pipe. Stop other Dolphin/input tools first.

Data units: acceleration in g; gyro in radians/sec about Wii axes; IR is raw camera
coordinates (undo WiiUse's display mirroring), four independently visible objects.
Player lights follow host-approved assignments returned over the authenticated link.
Before assignment, all four player lights stay on. The helper exits when its parent closes stdin.

Hardware validation is pending: physical Remote Plus axes/calibration, extension
hotplug, Bluetooth reconnect timing, and simultaneous pointing on different PCs.
Each pointing PC needs a powered sensor bar at that PC's display. Online calibration
and motion never derive from the monitor card's enumeration number.

Nunchuk update: separate acceleration and freshness, validated calibration, MotionPlus passthrough decoding and mirrored calibration read. Tests: scripts/test-nunchuk.sh, native/wii-input/test_nunchuk.cpp. Builds retain eight-bit acceleration sampling (original WiiUse behavior); physical calibration/axis and Boxing gameplay validation remains pending.
