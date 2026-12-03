param([Parameter(Mandatory=$true)][string]$PackageRoot)
$ErrorActionPreference='Stop'
$project=Split-Path -Parent $PSScriptRoot
$source=[IO.Path]::GetFullPath($PackageRoot)
$fixture=Join-Path $project ('local\friend-install-tests\Fresh install with spaces '+[Guid]::NewGuid().ToString('N'))
function Assert-True($Condition,[string]$Message){if(-not $Condition){throw $Message}}
$manifest=Get-Content -LiteralPath (Join-Path $source 'transfer-manifest.json') -Raw | ConvertFrom-Json
$components=Get-Content -LiteralPath (Join-Path $source 'package-components.json') -Raw | ConvertFrom-Json
$starter=[bool]$components.starter
Assert-True ($manifest.games -eq 0 -and $manifest.source_root -eq 'C:\MultiConsole') 'Package is not an empty, anonymous template.'
$listed=@($manifest.files.path | Sort-Object)
$actual=@(Get-ChildItem -LiteralPath $source -File -Recurse -Force | ForEach-Object {
    Assert-True (-not ($_.Attributes -band [IO.FileAttributes]::ReparsePoint)) 'Package contains a linked file.'
    $_.FullName.Substring($source.Length+1).Replace('\','/')
} | Where-Object { $_ -ne 'transfer-manifest.json' } | Sort-Object)
Assert-True ($listed.Count -eq $actual.Count -and -not @(Compare-Object $listed $actual).Count) 'Package inventory does not match its manifest.'
foreach($entry in $manifest.files){
    Assert-True ($entry.path -notmatch '(^|/)(\.git|saves|sessions|logs|client|client-tailscale|host-state)(/|$)') "Unexpected private-state path: $($entry.path)"
}
$library=Get-Content -LiteralPath (Join-Path $source 'local/frontend/library.json') -Raw | ConvertFrom-Json
Assert-True (@($library.games).Count -eq 0) 'Personal games entered the package.'
Add-Type -AssemblyName System.IO.Compression.FileSystem
foreach($name in $(if ($starter) { @() } else { @('mupen-source.zip','mgba-source.zip','cemu-source.zip','moonlight-source.zip','sunshine-game-only-source.zip','retroarch-game-only-source.zip','dolphin-nunchuk-source.zip') })){
    $archive=[IO.Compression.ZipFile]::OpenRead((Join-Path $source ('Source/'+$name)))
    try { $entries=@($archive.Entries | ForEach-Object FullName) } finally { $archive.Dispose() }
    Assert-True ($entries.Count -gt 50 -and -not @($entries | Where-Object { [string]::IsNullOrWhiteSpace($_) }).Count) "Incomplete source archive: $name"
    Assert-True (-not @($entries | Where-Object {$_ -match '(^|/)\.git(/|$)'}).Count) "Git metadata in $name"
    Assert-True (@($entries | Where-Object {$_ -match '(?i)(license|copying)'}).Count -gt 0) "License missing from $name"
}
$settings=Get-Content -LiteralPath (Join-Path $source 'local/frontend/settings.json') -Raw
Assert-True (-not $settings.Contains($project) -and -not $settings.Contains('C:\\Users\\')) 'Template contains a developer path.'
New-Item -ItemType Directory -Path $fixture -Force | Out-Null
Get-ChildItem -LiteralPath $source -Force | ForEach-Object { Copy-Item -LiteralPath $_.FullName -Destination $fixture -Recurse }
& (Join-Path $fixture 'Setup.exe') --initialize --no-launch
Assert-True ($LASTEXITCODE -eq 0) 'First-run Setup failed.'
$active=Join-Path $fixture 'local/active'
Assert-True (Test-Path -LiteralPath (Join-Path $fixture 'installed.json')) 'Setup did not commit its receipt.'
$settings=Get-Content -LiteralPath (Join-Path $active 'settings.json') -Raw | ConvertFrom-Json
Assert-True ($settings.retroarch -eq (Join-Path $fixture 'local/runtime/RetroArch-Win64/retroarch.exe').Replace('/','\')) 'Runtime path was not rebased.'
Assert-True ($settings.firmware_dir -eq (Join-Path $fixture 'local/active/firmware').Replace('/','\')) 'Firmware path was not rebased.'
foreach($id in @('n64-mupen64plus-next','gamecube-dolphin','wii-dolphin','wiiu-cemu','gbc-mgba','gba-mgba')) {
    $profile=@($settings.profiles | Where-Object id -eq $id)
    Assert-True ($profile.Count -eq 1) "Missing emulator profile: $id"
    $path=if($profile[0].backend.type -eq 'libretro'){$profile[0].backend.core_path}else{$profile[0].backend.executable}
    if ($starter) { Assert-True (-not (Test-Path -LiteralPath $path)) "Starter unexpectedly includes emulator: $id" }
    else { Assert-True (Test-Path -LiteralPath $path -PathType Leaf) "Missing emulator: $id" }
}
if ($starter) {
    Assert-True (-not (Test-Path -LiteralPath (Join-Path $active 'remote-play/GameOnly'))) 'Starter includes hosting tools.'
    Assert-True (-not (Test-Path -LiteralPath (Join-Path $active 'remote-play/Moonlight'))) 'Starter includes join tools.'
    foreach($name in @('CONTROLLER CREDITS.md','Source/RELEASE-SOURCES.md','Source/native/wii-input/third-party/nlohmann/json.hpp','Source/7z2606-src.tar.xz')) {
        Assert-True (Test-Path -LiteralPath (Join-Path $fixture $name)) "Source or notice missing: $name"
    }
} else {
$runtime=Join-Path $active 'remote-play/GameOnly'
$runtimeManifest=Get-Content -LiteralPath (Join-Path $runtime 'manifest.json') -Raw | ConvertFrom-Json
foreach($name in $runtimeManifest.support_files.PSObject.Properties.Name) {
    Assert-True ((Get-FileHash (Join-Path $runtime $name)).Hash -ieq $runtimeManifest.support_files.$name) "Runtime support hash mismatch: $name"
}
Assert-True ((Get-FileHash (Join-Path $runtime 'retroarch.exe')).Hash -ieq $runtimeManifest.retroarch_sha256) 'Custom RetroArch hash mismatch.'
Assert-True ((Get-FileHash (Join-Path $runtime 'Sunshine/sunshine.exe')).Hash -ieq $runtimeManifest.sunshine_sha256) 'Custom host hash mismatch.'
Assert-True (Test-Path -LiteralPath (Join-Path $active 'remote-play/Moonlight/Moonlight.exe')) 'Moonlight missing.'
}
# Start the shipped SDL helper from this copy, with no build-tree DLL search path.
$helperInfo=New-Object Diagnostics.ProcessStartInfo
$helperInfo.FileName=Join-Path $fixture 'multiconsole-desktop.exe'
$helperInfo.Arguments='--gamepad-input-monitor'
$helperInfo.WorkingDirectory=$fixture
$helperInfo.UseShellExecute=$false
$helperInfo.CreateNoWindow=$true
$helperInfo.RedirectStandardOutput=$true
$helperInfo.RedirectStandardError=$true
$helper=[Diagnostics.Process]::Start($helperInfo)
try {
    $read=$helper.StandardOutput.ReadLineAsync()
    Assert-True ($read.Wait(10000)) 'Controller helper did not report within 10 seconds.'
    Assert-True (-not [string]::IsNullOrWhiteSpace($read.Result)) 'Controller helper exited without a report.'
    $report=$read.Result | ConvertFrom-Json
    Assert-True (-not $report.error) "Controller helper failed: $($report.error)"
} finally {
    if(-not $helper.HasExited){$helper.Kill()}
    $helper.WaitForExit()
    $helper.Dispose()
}
# A repeated setup must not reset the recipient's changed settings.
$settings.fullscreen=$true
[IO.File]::WriteAllText((Join-Path $active 'settings.json'),($settings | ConvertTo-Json -Depth 20),(New-Object Text.UTF8Encoding($false)))
$before=(Get-FileHash (Join-Path $active 'settings.json')).Hash
& (Join-Path $fixture 'Setup.exe') --no-launch
Assert-True ($LASTEXITCODE -eq 0) 'Repeat Setup failed.'
& (Join-Path $fixture 'Launch.exe') --validate-active
Assert-True ($LASTEXITCODE -eq 0) 'Installed library validation failed.'
Assert-True ((Get-FileHash (Join-Path $active 'settings.json')).Hash -eq $before) 'Repeat setup replaced saved settings.'
[IO.File]::WriteAllText((Join-Path $project 'local/friends-tested-install.txt'),$fixture)
Write-Output "PASS: clean inventory, sources, initialization, rebased paths, optional components (starter=$starter), controller helper, repeat setup and preserved settings. Fixture: $fixture"
