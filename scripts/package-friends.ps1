param([Parameter(Mandatory=$true)][string]$Destination, [string]$BuildDirectory, [switch]$IncludeConsoleBundles)
# A clean distribution, deliberately separate from the personal drive exporter.
$ErrorActionPreference = 'Stop'
$project = [IO.Path]::GetFullPath((Split-Path -Parent $PSScriptRoot)).TrimEnd('\')
$destination = [IO.Path]::GetFullPath($Destination).TrimEnd('\')
if (-not $destination.StartsWith($project + '\local\', [StringComparison]::OrdinalIgnoreCase)) { throw 'Stage friend packages under workspace/local.' }
if (Test-Path -LiteralPath $destination) { throw 'Use a new, empty destination. Existing files were preserved.' }
$cursor = [IO.Path]::GetDirectoryName($destination)
while ($cursor) {
    $item = Get-Item -LiteralPath $cursor -Force -ErrorAction SilentlyContinue
    if ($item -and ($item.Attributes -band [IO.FileAttributes]::ReparsePoint)) { throw 'Linked package paths are not supported.' }
    $cursor = [IO.Path]::GetDirectoryName($cursor)
}
if (-not $BuildDirectory) { $BuildDirectory = Join-Path $project 'local/development-v1/target/release' }
$BuildDirectory = [IO.Path]::GetFullPath($BuildDirectory)
$utf8 = New-Object Text.UTF8Encoding($false)
$platform = Get-ChildItem "$env:ProgramData\Microsoft\Windows Defender\Platform" -Directory -ErrorAction SilentlyContinue |
    Where-Object Name -Match '^\d' | Sort-Object { [version]($_.Name.Split('-')[0]) } -Descending | Select-Object -First 1
$scanner = if ($platform) { Join-Path $platform.FullName 'MpCmdRun.exe' } else { Join-Path $env:ProgramFiles 'Windows Defender\MpCmdRun.exe' }
function Assert-Clean([string]$Path) {
    & $scanner -Scan -ScanType 3 -File ([IO.Path]::GetFullPath($Path)) -DisableRemediation | Out-Host
    if ($LASTEXITCODE -ne 0) { throw "Defender scan failed: $Path" }
}
function New-Folder([string]$Path) { New-Item -ItemType Directory -Path $Path -Force | Out-Null }
function Write-Json([string]$Path, $Value) { [IO.File]::WriteAllText($Path, ($Value | ConvertTo-Json -Depth 20), $utf8) }
function Expand-PinnedZip([string]$Archive,[string]$Destination) {
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $base=[IO.Path]::GetFullPath($Destination).TrimEnd('\')+'\'
    $zip=[IO.Compression.ZipFile]::OpenRead($Archive)
    try {
        foreach($entry in $zip.Entries) {
            # Some publisher ZIPs include an empty root directory record.
            if(-not $entry.FullName -or $entry.FullName.EndsWith('/')) {
                if($entry.Length -ne 0){throw 'Invalid ZIP directory entry.'}
                continue
            }
            $target=[IO.Path]::GetFullPath((Join-Path $base $entry.FullName))
            if(-not $target.StartsWith($base,[StringComparison]::OrdinalIgnoreCase)){throw 'ZIP path escaped package.'}
            New-Folder ([IO.Path]::GetDirectoryName($target))
            [IO.Compression.ZipFileExtensions]::ExtractToFile($entry,$target,$false)
        }
    } finally { $zip.Dispose() }
}
function Copy-CleanTree([string]$Source, [string]$Target) {
    New-Folder $Target
    foreach ($item in Get-ChildItem -LiteralPath $Source -Force) {
        if ($item.Attributes -band [IO.FileAttributes]::ReparsePoint) { throw "Linked source rejected: $($item.FullName)" }
        if ($item.PSIsContainer) { Copy-CleanTree $item.FullName (Join-Path $Target $item.Name) }
        else { Copy-Item -LiteralPath $item.FullName -Destination (Join-Path $Target $item.Name) }
    }
}
$inputs = @(
    @('local/downloads/RetroArch-1.22.2.7z', 'b2139b1d0f9d4526dc6b5ce23cbb3efdc766096fa6f2c3df016818b486ac6372', 'runtime'),
    @('local/downloads/cemu-2.6-windows-x64.zip', 'a6bcc2bc42a362d10213819948f3152fae7d47f70067f25939b51d3ddcfb0896', 'cemu'),
    @('local/downloads/Dolphin.zip', '04211bd6f8600b8e3c29711d72fcdb57bbcbb53e86343ad4198dcf6b3b274180', 'firmware'),
    @('local/downloads/mupen64plus_next_libretro.dll.zip', '67b00c046563a6942a832299474b7632f74d8fbcfa0fbbcc5a683625a1c4320d', 'core'),
    @('local/downloads/dolphin_libretro.dll.zip', '9a69fe13d0a9c14fa953860ad5a6a1a14975dd6e532a1c41f763b2608aa5bf24', 'core'),
    @('local/downloads/mgba_libretro.dll.zip', '540aa202bb1fa6e422551a86415e0f5d8f8cc75386612e7276972f53e9461e2b', 'core'),
    @('local/frontend/remote-play/downloads/Sunshine.zip', '233008e46f4c0e501a586cbfd6c4fd4a4c0d414a0b5fc7f13c070eb92ec3824b', 'Sunshine'),
    @('local/frontend/remote-play/downloads/Moonlight.zip', '6f91d268b41ed5ca8066d9d7578dc403b8db190991ff48f00b1700465f8f7ebf', 'Moonlight'),
    @('local/game-only-runtime.zip', '3f6331d6209edf277ecfc30393089c3c39273efd40a5e467e366c656a86627e7', 'GameOnly')
)
# Starter packages contain no console or multiplayer runtime.
if (-not $IncludeConsoleBundles) { $inputs = @() }
# Verify every cached publisher archive before using it. Never copy installed
# emulator directories, personal frontend data, games or network identities.
foreach ($input in $inputs) {
    $path = Join-Path $project $input[0]
    if ((Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash -ine $input[1]) { throw "Input checksum mismatch: $path" }
    Assert-Clean $path
}
New-Folder $destination
foreach ($folder in @('local/runtime', 'local/cores', 'local/frontend/firmware', 'local/frontend/remote-play', 'Source')) { New-Folder (Join-Path $destination $folder) }
foreach ($input in $inputs) {
    $target = switch ($input[2]) {
        'runtime' { 'local/runtime' }
        'cemu' { 'local/runtime' }
        'firmware' { 'local/frontend/firmware' }
        'core' { 'local/cores' }
        'GameOnly' { 'local/frontend/remote-play' }
        default { 'local/frontend/remote-play/' + $input[2] }
    }
    $target = Join-Path $destination $target
    New-Folder $target
    if($input[0].EndsWith('.zip')) {
        Expand-PinnedZip (Join-Path $project $input[0]) $target
    } else {
        & "$env:SystemRoot\System32\tar.exe" -xf (Join-Path $project $input[0]) -C $target
        if ($LASTEXITCODE -ne 0) { throw "Archive extraction failed: $($input[0])" }
    }
}
if ($IncludeConsoleBundles) {
$cemuSource = [IO.Path]::GetFullPath((Join-Path $destination 'local/runtime/Cemu_2.6'))
$cemuTarget = [IO.Path]::GetFullPath((Join-Path $destination 'local/runtime/cemu'))
if (-not $cemuSource.StartsWith($destination+'\') -or -not $cemuTarget.StartsWith($destination+'\')) { throw 'Cemu destination escaped package.' }
Move-Item -LiteralPath $cemuSource -Destination $cemuTarget
New-Folder (Join-Path $cemuTarget 'portable')
[IO.File]::WriteAllText((Join-Path $cemuTarget 'portable/.keep'), '', $utf8)
}
New-Folder (Join-Path $destination 'local/runtime/7zip')
foreach ($spec in @(@('7z.exe','dc0493429fe28136fcb177a0e77c9875cbb3b0bff5f2f8eeba4df302e98cef76'),@('7z.dll','500db9eb17f3c21b729ba41dd02ecfe1823da05028c7e4ba129084cc74cc364e'))) {
    $file = Join-Path $project ('local/runtime/7zip/' + $spec[0])
    if ((Get-FileHash $file).Hash -ine $spec[1]) { throw 'Archive decoder checksum mismatch.' }
    Copy-Item -LiteralPath $file -Destination (Join-Path $destination ('local/runtime/7zip/' + $spec[0]))
}
foreach ($name in @('License.txt','History.txt')) { Copy-Item -LiteralPath (Join-Path $project ('local/runtime/7zip/' + $name)) -Destination (Join-Path $destination ('local/runtime/7zip/' + $name)) }
foreach ($name in @('Setup.exe','Launch.exe')) { Copy-Item -LiteralPath (Join-Path $BuildDirectory 'multiconsole-setup.exe') -Destination (Join-Path $destination $name) }
Copy-Item -LiteralPath (Join-Path $BuildDirectory 'multiconsole-desktop.exe') -Destination $destination
if ($IncludeConsoleBundles) { Copy-Item -LiteralPath (Join-Path $project 'local/game-only-runtime.zip') -Destination $destination }
Copy-Item -LiteralPath (Join-Path $project 'docs/FRIENDS-START.txt') -Destination (Join-Path $destination 'START HERE.txt')
Copy-Item -LiteralPath (Join-Path $project 'LICENSE') -Destination $destination
Copy-Item -LiteralPath (Join-Path $project 'resources/controller-guides/REFERENCES.md') -Destination (Join-Path $destination 'CONTROLLER CREDITS.md')
# Use a synthetic root; Setup rebases it before the first launch.
$template = 'C:\MultiConsole'
$profiles = @()
foreach ($preset in (Get-Content -LiteralPath (Join-Path $project 'resources/core-presets.json') -Raw | ConvertFrom-Json)) {
    $backend = if ($preset.executable) {
        [ordered]@{ type='standalone'; executable=($template+'\local\'+$preset.executable.Replace('/','\')); args=@($preset.args) }
    } else {
        [ordered]@{ type='libretro'; core_path=($template+'\local\cores\'+$preset.core+'_libretro.dll') }
    }
    $profiles += [ordered]@{id=$preset.id;system=$preset.system;name=$preset.name;extensions=@($preset.extensions);backend=$backend}
}
Write-Json (Join-Path $destination 'local/frontend/settings.json') ([ordered]@{version=1;retroarch=($template+'\local\runtime\RetroArch-Win64\retroarch.exe');firmware_dir=($template+'\local\frontend\firmware');fullscreen=$false;profiles=$profiles})
Write-Json (Join-Path $destination 'local/frontend/library.json') ([ordered]@{version=1;games=@()})
if ($IncludeConsoleBundles) { [IO.File]::WriteAllText((Join-Path $destination 'local/frontend/remote-play/installed.txt'),'2026.914.233613/6.2.0',$utf8) }
Write-Json (Join-Path $destination 'package-components.json') ([ordered]@{starter=(-not $IncludeConsoleBundles);consoles=@();multiplayer=[bool]$IncludeConsoleBundles})
foreach ($dir in @('crates','scripts','resources','native')) { Copy-CleanTree (Join-Path $project $dir) (Join-Path $destination ('Source/'+$dir)) }
foreach ($name in @('Cargo.toml','Cargo.lock','README.md','LICENSE')) { Copy-Item -LiteralPath (Join-Path $project $name) -Destination (Join-Path $destination 'Source') }
Copy-CleanTree (Join-Path $project 'docs') (Join-Path $destination 'Source/docs')
Write-Json (Join-Path $destination 'PACKAGE-INPUTS.json') @($inputs | ForEach-Object { [ordered]@{file=[IO.Path]::GetFileName($_[0]);sha256=$_[1]} })
# Full checked-out source, including initialized submodules and local tracked
# modifications. Only tracked files enter; .git, build output and private state do not.
$archiveTool=Join-Path $destination 'local/runtime/7zip/7z.exe'
Assert-Clean (Split-Path -Parent $archiveTool)
if ($IncludeConsoleBundles) {
foreach ($repo in @('sunshine-game-only-source','retroarch-game-only-source','dolphin-nunchuk-source','friend-sources/mupen-source','friend-sources/mgba-source','friend-sources/cemu-source','friend-sources/moonlight-source')) {
    $source = Join-Path $project ('local/'+$repo)
    $archiveName = Split-Path -Leaf $source
    $paths = @(git -c core.quotepath=false -C $source ls-files --recurse-submodules)
    if ($LASTEXITCODE -ne 0 -or $paths.Count -eq 0) { throw "Cannot enumerate corresponding source: $repo" }
    # This upstream gitlink lacks a .gitmodules entry; it is fetched explicitly.
    if ($archiveName -eq 'mupen-source') {
        $prefix='mupen64plus-rsp-paraLLEl/lightning/gnulib/'
        $paths += @(git -c core.quotepath=false -C (Join-Path $source $prefix) ls-files | ForEach-Object { $prefix+$_ })
        if ($LASTEXITCODE -ne 0) { throw 'Missing pinned gnulib sources.' }
    }
    $paths = @($paths | Where-Object { Test-Path -LiteralPath (Join-Path $source $_) -PathType Leaf } | Sort-Object -Unique)
    foreach ($path in $paths) { if ((Get-Item -LiteralPath (Join-Path $source $path) -Force).Attributes -band [IO.FileAttributes]::ReparsePoint) { throw "Linked source rejected: $path" } }
    $list = Join-Path $project ('local/friends-source-'+$archiveName+'.txt')
    [IO.File]::WriteAllLines($list,$paths,$utf8)
    $sourceArchive=Join-Path $destination ('Source/'+$archiveName+'.zip')
    $temporaryArchive=$sourceArchive+'.'+[Guid]::NewGuid().ToString('N')+'.partial.zip'
    Push-Location $source
    try {
        & $archiveTool a -tzip -mx=1 -scsUTF-8 $temporaryArchive ('@'+$list) | Out-Null
        if ($LASTEXITCODE -ne 0) { throw "Source archive failed: $repo" }
    } finally { Pop-Location }
    if(-not [IO.Path]::GetFullPath($temporaryArchive).StartsWith($destination+'\') -or -not [IO.Path]::GetFullPath($sourceArchive).StartsWith($destination+'\')){throw 'Source archive path escaped package.'}
    Move-Item -LiteralPath $temporaryArchive -Destination $sourceArchive -Force
}
}
Copy-Item -LiteralPath (Join-Path $project 'docs/RELEASE-SOURCES.md') -Destination (Join-Path $destination 'Source')
$sevenSource=Join-Path $project 'local/friend-sources/7z2606-src.tar.xz'
if ((Get-FileHash $sevenSource).Hash -ine 'a4e374c8f864f51df48c2cfd0e1413ec3b2ea030deae852d6a655402ebb61ac4') { throw '7-Zip source checksum mismatch.' }
Copy-Item -LiteralPath $sevenSource -Destination (Join-Path $destination 'Source')
Assert-Clean $destination
$entries = @(Get-ChildItem -LiteralPath $destination -File -Recurse | ForEach-Object {
    if ($_.Attributes -band [IO.FileAttributes]::ReparsePoint) { throw 'Package contains a link.' }
    [ordered]@{path=$_.FullName.Substring($destination.Length+1).Replace('\','/');bytes=$_.Length;sha256=(Get-FileHash -LiteralPath $_.FullName -Algorithm SHA256).Hash.ToLowerInvariant()}
})
Write-Json (Join-Path $destination 'transfer-manifest.json') ([ordered]@{source_root=$template;created=(Get-Date).ToUniversalTime().ToString('o');games=0;files=$entries})
Write-Output "Clean package prepared at $destination. Validate it in a separate copy before sharing."
