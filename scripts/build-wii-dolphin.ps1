# Build the pinned online-only libretro core. Scan the output before execution.
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$source = Join-Path $root 'local/dolphin-nunchuk-source'
$expected = 'e0f0bfec5003270c6252a51d1eae6e6bbec6c3ed'
if ((git -C $source rev-parse HEAD) -ne $expected) { throw 'Wrong Dolphin source revision.' }
$overlay = Join-Path $root 'native/game-only/Dolphin/Source'
Get-ChildItem -LiteralPath $overlay -File -Recurse | ForEach-Object {
    $relative = $_.FullName.Substring($overlay.Length + 1)
    $destination = Join-Path (Join-Path $source 'Source') $relative
    Copy-Item -LiteralPath $_.FullName -Destination $destination -Force
}
$compiler = (Join-Path $root '.tools/llvm-mingw-20261117-ucrt-x86_64/bin').Replace('\','/')
$cmake = Join-Path $root '.tools/msys64/ucrt64/bin/cmake.exe'
$ninja = Join-Path $root '.tools/msys64/ucrt64/bin/ninja.exe'
$oldPath=$env:PATH
try {
    $env:PATH="$compiler;$oldPath"
    & $cmake -S $source -B "$source/build-clang" -G Ninja -DCMAKE_BUILD_TYPE=Release "-DCMAKE_C_COMPILER=$compiler/clang.exe" "-DCMAKE_CXX_COMPILER=$compiler/clang++.exe" "-DCMAKE_RC_COMPILER=$compiler/windres.exe" "-DCMAKE_MAKE_PROGRAM=$ninja" -DLIBRETRO=ON -DUSE_MGBA=OFF -DENABLE_VULKAN=OFF -DUSE_SYSTEM_LIBS=OFF
    if($LASTEXITCODE -ne 0){throw 'Dolphin configuration failed.'}
    & $cmake --build "$source/build-clang" --target dolphin_libretro --parallel 8
    if($LASTEXITCODE -ne 0){throw 'Dolphin build failed.'}
} finally { $env:PATH=$oldPath }
