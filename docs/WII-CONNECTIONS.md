# Connecting Wii Remotes

Open **Controls → Wii → Wii Remote setup → Connect remotes**. The same screen is available from **Connect Wii Remotes** in Local, LAN and Online game selection. No game, lobby or Tailscale sign-in is required to connect on this PC.

1. Close other Wii emulators or input tools.
2. Choose **Connect remotes**, then press the red SYNC button inside each remote's battery cover.
3. Hold A to identify each remote. The screen shows buttons, motion, pointing and any attached Nunchuk. Pointing requires a powered sensor bar.

For a DolphinBar, use Mode 4 and sync on both the bar and remote. If tools are missing, expand **Connection tools** and choose **Install / repair connection tools**. Disconnect remotes before repairing.

## Local games

Save the desired Real Wii Remote slots, then launch the game. The launcher releases its input helper before the emulator takes over. Check the player lights in the game and press SYNC again if needed. Test device identities are not saved game-player assignments.

## LAN and online games

Remotes connected before opening or joining a Wii lobby stay with the same helper. Pairing the PCs does not disconnect them. In the lobby, assign each remote to an available player slot, then start the game. Each PC can supply several remotes, with up to four players total. Nunchuks can be attached and removed during play.

## Limits and validation

Pre-game connection uses Standard Bluetooth. USB Bluetooth passthrough connects inside a running game. No Bluetooth drivers are changed by this feature.

Automated tests cover discovery without a library or host, attachment to an authenticated waiting lobby without restarting the helper, pairing cleanup, exclusive-device release and blocking runtime repair while connected. Physical Remote Plus, DolphinBar, motion/pointing and the local emulator handoff still need hardware validation. Online Wii input remains experimental.
