# Wii controller helper

`wii-input.exe` is a statically linked Windows x64 build of `native/wii-input/`.
It is embedded in the launcher so connection fixes reach users through normal
frontend updates without changing the compatible game-streaming runtime.

The launcher verifies the embedded and extracted SHA-256, scans the executable
with Microsoft Defender, and holds a read lock through process startup. The
helper is extracted under the app's `controller-tools/<sha256>/` directory.

Rebuild with `scripts/build-wii-input.sh` in the project's UCRT64 environment.
Run `scripts/test-wii-handshake.sh` and `scripts/test-nunchuk.sh`, scan the test
executables and helper with Defender, then run the tests. Copy the helper here
and update `wii-input.sha256` before building a release.

Source: `native/wii-input/main.cpp` and `native/wii-input/wiiuse/`.
License: GPL-3.0-or-later; retain the upstream notices in that source directory.
The bundled build uses GCC 16.2.0 (MinGW-w64/UCRT64).
