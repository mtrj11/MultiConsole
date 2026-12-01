param([string]$Destination)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
if (-not $Destination) { $Destination = Join-Path $root 'local\frontend\remote-play\GameOnly' }
$Destination = [IO.Path]::GetFullPath($Destination)
if (-not $Destination.StartsWith($root + '\', [StringComparison]::OrdinalIgnoreCase)) { throw 'Build packages inside the workspace.' }
New-Item -ItemType Directory -Force -Path "$Destination\Sunshine", "$Destination\licenses" | Out-Null
Copy-Item -LiteralPath "$root\local\sunshine-game-only-source\cmake-build-game-only\sunshine.exe" -Destination "$Destination\Sunshine\sunshine.exe" -Force
Copy-Item -LiteralPath "$root\local\frontend\remote-play\Sunshine\Sunshine\assets" -Destination "$Destination\Sunshine" -Recurse -Force
Copy-Item -LiteralPath "$root\local\retroarch-game-only-source\retroarch.exe" -Destination "$Destination\retroarch.exe" -Force
$support = [ordered]@{}
Copy-Item -LiteralPath "$root\local\dolphin-nunchuk-source\build-clang\Binaries\dolphin_libretro.dll" -Destination "$Destination\dolphin_libretro.dll" -Force
$support['dolphin_libretro.dll'] = (Get-FileHash -LiteralPath "$Destination\dolphin_libretro.dll" -Algorithm SHA256).Hash.ToLowerInvariant()
Copy-Item -LiteralPath "$root\local\dolphin-nunchuk-source\COPYING" -Destination "$Destination\licenses\Dolphin-COPYING" -Force
Copy-Item -LiteralPath "$root\local\dolphin-nunchuk-source\LICENSES" -Destination "$Destination\licenses\Dolphin" -Recurse -Force
Copy-Item -LiteralPath "$root\.tools\llvm-mingw-20261117-ucrt-x86_64\LICENSE.TXT" -Destination "$Destination\licenses\LLVM-MinGW-LICENSE.txt" -Force
Copy-Item -LiteralPath "$root\local\wii-input-build\wii-input.exe" -Destination "$Destination\wii-input.exe" -Force
$support['wii-input.exe'] = (Get-FileHash -LiteralPath "$Destination\wii-input.exe" -Algorithm SHA256).Hash.ToLowerInvariant()
Copy-Item -LiteralPath "$root\native\wii-input\wiiuse\LICENSE" -Destination "$Destination\licenses\WiiUse-LICENSE" -Force
foreach ($name in @('liblzma-5.dll','libwinpthread-1.dll','libstdc++-6.dll','libgcc_s_seh-1.dll')) {
    Copy-Item -LiteralPath "$root\.tools\msys64\ucrt64\bin\$name" -Destination "$Destination\$name" -Force
    $support[$name] = (Get-FileHash -LiteralPath "$Destination\$name" -Algorithm SHA256).Hash.ToLowerInvariant()
}
foreach ($name in @('gcc','libgcc','libwinpthread','winpthreads','xz')) {
    Copy-Item -LiteralPath "$root\.tools\msys64\ucrt64\share\licenses\$name" -Destination "$Destination\licenses" -Recurse -Force
}
Copy-Item -LiteralPath "$root\local\sunshine-game-only-source\LICENSE" -Destination "$Destination\licenses\Sunshine-LICENSE" -Force
Copy-Item -LiteralPath "$root\local\retroarch-game-only-source\COPYING" -Destination "$Destination\licenses\RetroArch-COPYING" -Force
$manifest = [ordered]@{
    feature = 'window-process-audio-wii-lobby-hotplug-v4'
    dolphin_commit = 'e0f0bfec5003270c6252a51d1eae6e6bbec6c3ed'
    sunshine_commit = '63d35f702ee9e362e43263742981836ec0710384'
    retroarch_commit = '69a4f0ea1e8aaf442ae4858f2e7f2b31a1776576'
    sunshine_sha256 = (Get-FileHash -LiteralPath "$Destination\Sunshine\sunshine.exe" -Algorithm SHA256).Hash.ToLowerInvariant()
    retroarch_sha256 = (Get-FileHash -LiteralPath "$Destination\retroarch.exe" -Algorithm SHA256).Hash.ToLowerInvariant()
    support_files = $support
}
$json = $manifest | ConvertTo-Json -Depth 4
$utf8 = New-Object Text.UTF8Encoding($false)
[IO.File]::WriteAllText("$Destination\manifest.json", $json, $utf8)
[IO.File]::WriteAllText("$root\resources\game-only-runtime.json", $json, $utf8)
$archive = "$root\local\game-only-runtime.zip"
Compress-Archive -LiteralPath $Destination -DestinationPath $archive -Force
$archiveHash = (Get-FileHash -LiteralPath $archive -Algorithm SHA256).Hash.ToLowerInvariant()
[IO.File]::WriteAllText("$root\resources\game-only-package.sha256", $archiveHash, $utf8)
New-Item -ItemType Directory -Force -Path "$root\target\release" | Out-Null
Copy-Item -LiteralPath $archive -Destination "$root\target\release\game-only-runtime.zip" -Force
Write-Output "Packaged game-only runtime: $Destination. Scan before executing. Rebuild the Rust frontend to embed its manifest."
