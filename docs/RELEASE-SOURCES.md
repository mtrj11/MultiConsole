# MultiConsole: sources and builds

The app is MIT licensed. The emulators and streaming programs retain their own
licenses. Keep this directory with the binaries when sharing the package.
`PACKAGE-INPUTS.json` records the publisher archive checksums; the transfer
manifest records every distributed file. No game images, console keys, private
pairing state or user library are part of this release.

## Starter package and optional components

The starter contains MultiConsole, the Wii input helper, and the portable 7-Zip utility. Their sources and licenses are under `Source`. Emulators and game streaming tools are optional downloads; they are not included in the starter ZIP. `package-components.json` identifies whether a package is a starter or includes console bundles.

The inventory below identifies matching sources for optional binary components as well. Source ZIPs for those components are supplied with their release downloads or a full bundle, rather than embedded in every starter. Keep the matching source archives and notices when redistributing those binaries.

## Source inventory

| Program | Matching source |
| --- | --- |
| MultiConsole | `crates`, `resources`, `scripts`, Cargo.lock; MIT |
| Mupen64Plus-Next 3.0-Vulkan | `mupen-source.zip`; libretro/mupen64plus-libretro-nx `15bada85906593376e8fd697f1b0b3af3a20f512`; LICENSE inside |
| mGBA 0.11-212 | `mgba-source.zip`; libretro/mgba `7a12d6d4b9acb14c0ae62c9166b6a2f3d08007f6`; LICENSE inside |
| Beetle PSX HW 0.9.44.1 | `beetle-source.zip`; libretro/beetle-psx-libretro `fb70b69a1aef1f60d9fc139ab7df34a5742ccdfd`; licenses and submodules included |
| PPSSPP libretro | `ppsspp-source.zip`; libretro/ppsspp `cdf563b85c42c275ec2835a0883f48d63a9c9406`; licenses and submodules included |
| Cemu 2.6 | `cemu-source.zip`; cemu-project/Cemu `a6fb0a48eb437a8a41c13b782ac8ae0433bf8f98`; submodules included |
| Moonlight 6.2.0 | `moonlight-source.zip`; moonlight-stream/moonlight-qt `de2467e433821664cdd2224aad8c89a625be1ad9`; submodules included |
| RetroArch 1.22.2 | `retroarch-game-only-source.zip`; libretro/RetroArch `69a4f0ea1e8aaf442ae4858f2e7f2b31a1776576`, with retained modifications |
| Sunshine 2026.914.233613 | `sunshine-game-only-source.zip`; SunshineStream/Sunshine `63d35f702ee9e362e43263742981836ec0710384`, with retained modifications and submodules |
| Dolphin libretro | `dolphin-nunchuk-source.zip`; libretro/dolphin `e0f0bfec5003270c6252a51d1eae6e6bbec6c3ed`, with online input, local mouse pointing, explicit overlay headers and submodules |
| Wii input helper | `native/wii-input`, including nlohmann/json 3.11.3 under `third-party` (MIT); WiiUse `e769bd73860a4f941bd110ebae5a790f968b71e3`, with retained modifications |
| 7-Zip 26.06 | `7z2606-src.tar.xz`; official ip7z/7zip release; SHA256 `a4e374c8f864f51df48c2cfd0e1413ec3b2ea030deae852d6a655402ebb61ac4` |

The short Mupen and mGBA revisions above are also embedded in the shipped DLLs.
Mupen's upstream tree contains a gnulib gitlink without a `.gitmodules` URL;
the source ZIP includes coreutils/gnulib `e54b645fc6b8422562327443bda575c65d931fbd`
at `mupen64plus-rsp-paraLLEl/lightning/gnulib`.

The source ZIPs contain tracked working-tree files and the matching project
overlays, without `.git` folders or build caches. Full licenses and notices are retained in those trees. The custom runtime
also includes a `licenses` directory. Controller model credits and per-model
Creative Commons licenses (including BY-NC and BY-SA) are in
`resources/controller-guides/REFERENCES.md` and the package's `CONTROLLER CREDITS.md`.
The cartridge app icon is original and uses the app's MIT license.

Dolphin's source archive omits the upstream prebuilt Qt and FFmpeg bundles;
neither is used by the supplied libretro build. Its pinned source dependencies
are included. Rebuild with the libretro flags in `build-wii-dolphin.ps1`.

## Rebuilding the modified programs

These are developer instructions; users do not need a compiler.

1. Use `Source` as the workspace root. Extract the three modified source ZIPs
   into `local/sunshine-game-only-source`, `local/retroarch-game-only-source` and
   `local/dolphin-nunchuk-source`. Copy the matching `native/game-only/Sunshine`,
   `RetroArch` and `Dolphin` file overlays over those directories. Do not apply
   `changes.patch` a second time: tracked modifications are already included.
   The overlays also provide new headers absent from upstream Git indexes.
2. Use MSYS2 UCRT64 with GCC 16.2.0, CMake, Ninja, make, pkg-config, curl and the
   upstream Sunshine prerequisites. Run `scripts/configure-game-only.sh` and
   build `local/sunshine-game-only-source/cmake-build-game-only` with CMake.
   The script fetches pinned FFmpeg libraries if the local build cache is absent.
   Node/npm is required to build Sunshine's web assets; set
   `MULTICONSOLE_REUSE_WEB_ASSETS=ON` only when reusing the identical release's
   already built assets.
3. Run `scripts/build-game-retroarch.sh` and `scripts/build-wii-input.sh` in
   UCRT64. The Wii helper uses its included nlohmann/json header and can be built
   independently of Sunshine. It does not require a downloaded emulator source tree.
4. For the online Dolphin DLL, use LLVM-MinGW
   `20261117-ucrt-x86_64` under `.tools`, and `scripts/build-wii-dolphin.ps1`.
   The original pinned Git revision can be fetched from libretro/dolphin if a
   Git checkout is needed by that script's revision guard. Apply the included
   Source overlays after checking out the pinned revision.
5. Build the launcher with Rust/MSVC using `scripts/build-transfer.ps1`.
   This builds the bootstrap with a static CRT. PNG/ICO/RES icon assets are
   included; `scripts/build-app-icon.ps1` regenerates them with the Windows SDK.
   Scan rebuilt binaries before running or packaging them.

For the stock RetroArch/Dolphin binaries, the pinned upstream tree can be
recovered by reversing its `native/game-only/.../changes.patch` on the tracked
modified source (new overlay-only headers are unused by the upstream build).
Mupen, mGBA, Cemu and Moonlight include their own build instructions.

## Native dependency pins

- Boost 1.89.0: the Sunshine CMake file pins the official CMake source archive
  to SHA256 `67acec02d0d118b5de9eb441f5fb707b3a1cdd884be00ca24b9a73c995511f74`.
  It is fetched automatically when the optional local cache is absent.
- FFmpeg/codec build dependencies: LizardByte/build-deps
  `a1fe2841cbc0d8c4501a1006d2d1cb88f219cc8c`, release `v2026.910.121303`.
  The pinned build recipes and initialized source submodules are included in
  Sunshine's `third-party/build-deps`. The Windows AMD64 library archive is
  SHA256 `ee79a7a295e8fbd24305a3f4ec94a06f550e0b52f49cb1c4535f649e2dd8b234`;
  its download URL and check are in `configure-game-only.sh`.
- Shipped UCRT support DLLs use MSYS2 GCC 16.2.0-7, winpthreads
  14.0.0.r598.ge3d18511f-1, and xz 5.8.4-1. Their license notices are in the
  custom runtime. Source/build recipes are published by MSYS2 MINGW-packages
  (`mingw-w64-gcc`, `mingw-w64-headers-git`, `mingw-w64-xz`) and the corresponding
  GNU GCC, mingw-w64 and Tukaani xz versioned source releases.
- Cargo.lock pins Rust dependencies. SDL 2 is statically linked by sdl2-sys
  0.38.0; its vendored upstream source and license are available in that crate.
  Moonlight's Qt/SDL/FFmpeg dependency retrieval and build instructions are in
  its source tree. Cemu's vcpkg baseline and dependency submodules are included.

Sources: https://github.com/libretro/mupen64plus-libretro-nx,
https://github.com/libretro/mgba, https://github.com/cemu-project/Cemu,
https://github.com/moonlight-stream/moonlight-qt,
https://github.com/SunshineStream/Sunshine, https://github.com/libretro/RetroArch,
https://github.com/libretro/dolphin, https://github.com/LizardByte/build-deps,
https://github.com/ip7z/7zip, https://github.com/msys2/MINGW-packages.
