#!/usr/bin/env bash
set -euo pipefail
g++ -std=c++23 -O0 -g -static -Ilocal/sunshine-game-only-source/cmake-build-game-only/_deps/json-src/include \
  native/game-only/tests/input_channel.cpp -o local/game-input-test.exe -ladvapi32 -luser32
