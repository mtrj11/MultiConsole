#!/usr/bin/env bash
set -euo pipefail
task_root="$PWD"
ffmpeg="$task_root/.tools/sunshine-deps/ffmpeg"
if [ ! -f "$ffmpeg/lib/libavcodec.a" ]; then
  mkdir -p "$task_root/.tools/sunshine-deps"
  archive="$task_root/.tools/sunshine-deps/Windows-AMD64-ffmpeg.tar.gz"
  curl --fail --location --output "$archive" https://github.com/LizardByte/build-deps/releases/download/v2026.910.121303/Windows-AMD64-ffmpeg.tar.gz
  echo "ee79a7a295e8fbd24305a3f4ec94a06f550e0b52f49cb1c4535f649e2dd8b234  $archive" | sha256sum --check
  tar -xzf "$archive" -C "$task_root/.tools/sunshine-deps"
fi
cd local/sunshine-game-only-source
boost_args=()
if [ -f cmake-build-multiconsole/_deps/boost-src/CMakeLists.txt ]; then
  boost_args+=("-DFETCHCONTENT_SOURCE_DIR_BOOST=$(cygpath -m "$PWD/cmake-build-multiconsole/_deps/boost-src")")
fi
export BRANCH=multiconsole-game-only BUILD_VERSION=2026.914.233613
cmake -S . -B cmake-build-game-only -G Ninja \
  -DSUNSHINE_ENABLE_TRAY=OFF -DBUILD_DOCS=OFF -DBUILD_TESTS=ON \
  "-DMULTICONSOLE_REUSE_WEB_ASSETS=${MULTICONSOLE_REUSE_WEB_ASSETS:-OFF}" \
  -DCMAKE_RC_FLAGS=--preprocessor=gcc -DBOOST_LOG_WITHOUT_EVENT_LOG=ON \
  "${boost_args[@]}" \
  "-DFFMPEG_PREPARED_BINARIES=$(cygpath -m "$task_root/.tools/sunshine-deps/ffmpeg")"
