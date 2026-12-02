#!/usr/bin/env bash
set -euo pipefail
mkdir -p local/wii-input-build
for source in classic dynamics events guitar_hero_3 io ir nunchuk wiiuse wiiboard motion_plus tatacon util os_win; do
  gcc -std=gnu11 -O2 -DWIIUSE_STATIC -DWIIUSE_COMPILE_LIB -Inative/wii-input/wiiuse -c "native/wii-input/wiiuse/$source.c" -o "local/wii-input-build/$source.o"
done
g++ -std=c++23 -O2 -static -DWIIUSE_STATIC -Inative/wii-input -Ilocal/sunshine-game-only-source/cmake-build-game-only/_deps/json-src/include native/wii-input/main.cpp local/wii-input-build/*.o -o local/wii-input-build/wii-input.exe -lhid -lsetupapi -lws2_32 -lbthprops -lbcrypt -luuid
