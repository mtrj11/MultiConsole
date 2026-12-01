#!/usr/bin/env bash
set -euo pipefail
g++ -std=c++23 -O0 -g -static native/game-only/tests/frame_channel.cpp -o local/game-frame-test.exe -ld3d11 -luser32
