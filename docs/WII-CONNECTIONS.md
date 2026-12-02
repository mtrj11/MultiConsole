# Connecting Wii Remotes

Open **Controls → Wii → Wii Remote setup → Connect remotes**. The same screen is available from **Connect Wii Remotes** in Local, LAN and Online game selection. No game, lobby or Tailscale sign-in is required to connect on this PC.

1. Close other Wii emulators or input tools.
2. Choose **Connect remotes**. Press **1 + 2** to reconnect a paired remote, or the red **SYNC** button inside the battery cover for first pairing.
3. Hold A to identify each remote. The screen shows buttons, motion, pointing and any attached Nunchuk. Pointing requires a powered sensor bar.

All four lights stay on while a connected remote is unassigned. A single light identifies its assigned lobby player. The cards distinguish configuration from live controller input.

For a DolphinBar, use Mode 4 and sync on both the bar and remote. The launcher includes the connection helper and verifies and Defender-scans it before use. Multiplayer streaming still needs the multiplayer tools.

If a saved remote will not reconnect using 1 + 2, remove only that Nintendo remote from Windows Bluetooth settings, then pair again with red SYNC. Connection diagnostics are saved to `wii-connection.log` in the app data folder. No adapter driver changes are needed for this step.

## Local games

Save the desired Real Wii Remote slots, then launch the game. The launcher releases its input helper before the emulator takes over. Check the player lights in the game and press SYNC again if needed. Test device identities are not saved game-player assignments.

## LAN and online games

Remotes connected before opening or joining a Wii lobby stay with the same helper. Pairing the PCs does not disconnect them. In the lobby, assign each remote to an available player slot, then start the game. Each PC can supply several remotes, with up to four players total. Nunchuks can be attached and removed during play.

If the game viewer closes unexpectedly, your lobby slot stays assigned. Allow a few seconds for the host to detect the disconnect, then choose **Open game view**. The host's game keeps running.

## Limits and validation

Pre-game connection uses Standard Bluetooth. USB Bluetooth passthrough connects inside a running game. No Bluetooth drivers are changed by this feature.

Automated tests cover discovery without a library or host, attachment to an authenticated waiting lobby without restarting the helper, pairing cleanup, exclusive-device release, blocking runtime repair while connected, and failed/partial calibration replies. A physical Nintendo RVL-CNT-01 paired and produced acceleration reports after its stale Windows pairing was removed; A and B were confirmed in the launcher and a read-only HID trace. Pointing, Remote Plus, DolphinBar, extensions and local emulator handoff still need hardware validation. Online Wii input remains experimental. Connecting a new remote can briefly interrupt input while its handshake completes; connect players before starting the game.

A two-PC Tailscale check passed with a physical host remote assigned to Player 1 and simulated guest input assigned to Player 2. It checked occupied-slot protection, accepted button/motion/pointing/Nunchuk messages, video and audio, viewer reconnection, and leaving without stopping the host game. Both PCs were on the same home network; this does not measure latency between different homes or verify a physical guest remote. Three authenticated simulated clients and four-player routing were checked separately. A regression test covers packet sequencing after a lost response. The diagnostic allows a longer startup timeout than the normal controller sender, so it is not a physical-controller timeout-recovery test.

Developers can repeat the opt-in two-PC check with `cargo run -p frontend-core --example wii_online_check -- host|guest HOME HOST_TAILSCALE_ADDRESS`. Both processes require an ephemeral `MC_CHECK_PIN`; the host also requires `MC_CHECK_PEER`. Scan the existing runtime, helper and Wii Sports image first. The host uses a separate test save directory. Success requires the guest's PASS message and zero exit code as well as the host's retained-game observation; a disconnected client alone is not a pass.
