#!/usr/bin/env bash
set -euo pipefail
g++ -std=c++23 -O0 -g -static -Ilocal/sunshine-game-only-source/cmake-build-game-only/_deps/json-src/include native/game-only/tests/wii_channel.cpp -o local/wii-channel-test.exe
g++ -std=c++23 -O0 -g -static -Ilocal/sunshine-game-only-source/cmake-build-game-only/_deps/json-src/include native/game-only/tests/wii_pipe.cpp -o local/wii-pipe-test.exe -ladvapi32 -luser32
g++ -std=c++23 -O0 -g -static -Ilocal/sunshine-game-only-source/cmake-build-game-only/_deps/json-src/include native/game-only/tests/wii_room.cpp -o local/wii-room-test.exe
g++ -std=c++23 -O0 -g -static native/game-only/tests/lobby_capture.cpp -o local/lobby-capture-test.exe -luser32
