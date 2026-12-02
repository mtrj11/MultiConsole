#!/usr/bin/env bash
set -euo pipefail
g++ -std=c++23 -O0 -g -static -DWIIUSE_STATIC -Inative/wii-input native/wii-input/test_handshake.cpp local/wii-input-build/*.o -o local/wii-handshake-test.exe -Wl,--wrap=wiiuse_os_ticks,--wrap=wiiuse_millisleep,--wrap=wiiuse_os_read,--wrap=wiiuse_os_write -lhid -lsetupapi -lws2_32 -lbthprops
