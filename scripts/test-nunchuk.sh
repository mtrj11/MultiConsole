#!/usr/bin/env bash
set -euo pipefail
g++ -std=c++23 -O0 -g -static -DWIIUSE_STATIC -Inative/wii-input native/wii-input/test_nunchuk.cpp local/wii-input-build/*.o -o local/nunchuk-decoder-test.exe -lhid -lsetupapi -lws2_32 -lbthprops
