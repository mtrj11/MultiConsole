#!/usr/bin/env bash
set -euo pipefail
cd local/retroarch-game-only-source
if [ ! -f config.mk ]; then
  ./configure --disable-qt --disable-ffmpeg --disable-sdl --disable-sdl2 --disable-vulkan --disable-discord --disable-update_cores
fi
make -j6 WINDRES='windres --preprocessor=gcc --preprocessor-arg=-E --preprocessor-arg=-xc --preprocessor-arg=-DRC_INVOKED'
