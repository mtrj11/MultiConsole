# MultiConsole 1.0.1

- Added mouse pointing alongside a real Wii Remote. Open **Controls → Wii → Wii Remote setup**, turn on **Use mouse for pointing**, choose a player and save. Relaunch the game. The remote keeps buttons, motion and Nunchuk input. Standard Bluetooth is required.
- Online Wii lobbies now offer mouse pointing for one remote per PC. The switch works during play; choose the picture shape to match the game.
- Added **Consoles → Wii → Miis** to create, import, export and back up a shared Mii collection. Online games use the host's Miis. The optional Wii download includes Mii Channel setup.
- Wii module updates install alongside the previous core. Custom emulator paths are preserved; **Use installed Wii module** selects the new one when needed.

Existing users: use **Settings → Check for updates**, then open **Consoles**, select Wii and install its module update to enable local mouse pointing. New users: download **MultiConsole-Windows-v1.0.1.zip**, extract it to a permanent folder and run **Setup.exe**. **MultiConsole-Update-v1.0.1.zip** is the manual frontend update.

The repository is private; friends need repository access and GitHub sign-in for downloads. The starter contains no games, BIOS or console emulators. Optional components keep their respective licenses; Mii Channel is Nintendo software, separate from the open-source emulator.

Validation: 214 Rust tests, strict Clippy, native IR-format tests, scanned install/reinstall checks, UI inspection and a successful Wii Sports startup. Critic findings were fixed. Physical hybrid pointing accuracy and two-PC hybrid gameplay still need hardware testing; Wii online play remains experimental.
