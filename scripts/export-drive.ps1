param([string]$Destination = 'F:\MultiConsole')
# Export only. Never format, delete, mirror, or overwrite a different file.
$ErrorActionPreference = 'Stop'
$sourceRoot = [IO.Path]::GetFullPath((Split-Path -Parent $PSScriptRoot)).TrimEnd('\')
$destinationRoot = [IO.Path]::GetFullPath($Destination).TrimEnd('\')
function Assert-NoReparsePath([string]$Path) {
    $check = [IO.Path]::GetFullPath($Path)
    while ($check) {
        if (Test-Path -LiteralPath $check) {
            $item = Get-Item -LiteralPath $check -Force
            if ($item.Attributes -band [IO.FileAttributes]::ReparsePoint) { throw "Reparse destination rejected: $check" }
        }
        $parent = Split-Path -Parent $check
        if ($parent -eq $check) { break }
        $check = $parent
    }
}
function Assert-PortableRuntimeConfig([string]$Path) {
    # Histories are excluded. Refuse unsupported path-bearing runtime configs,
    # especially Cemu external MLC storage, rather than silently losing saves.
    if ([IO.Path]::GetExtension($Path) -in @('.lpl','.xml','.cfg','.ini','.opt','.rmp')) {
        $content = [IO.File]::ReadAllText($Path)
        if ($content -match '(?i)(?<![a-z])[a-z]:[\\/]' -or $content -match '[">][ \t]*\\\\') { throw "Runtime config has an absolute path requiring explicit migration before export: $Path" }
    }
}
Assert-NoReparsePath $destinationRoot
if ($destinationRoot.StartsWith($sourceRoot + '\', [StringComparison]::OrdinalIgnoreCase)) { throw 'Export must be outside the source checkout.' }
if (Get-Process multiconsole-desktop,retroarch,Cemu -ErrorAction SilentlyContinue) { throw 'Close MultiConsole and all emulators before exporting the save snapshot.' }
if (Test-Path -LiteralPath (Join-Path $destinationRoot 'installed.json')) { throw 'This destination is already initialized. Its games and saves will not be overwritten.' }
New-Item -ItemType Directory -Force -Path $destinationRoot | Out-Null
$libraryPath = Join-Path $sourceRoot 'local\frontend\library.json'
$libraryHash = (Get-FileHash -LiteralPath $libraryPath -Algorithm SHA256).Hash
$library = Get-Content -LiteralPath $libraryPath -Raw | ConvertFrom-Json
$entries = New-Object 'System.Collections.Generic.List[object]'
$seen = @{}
function Copy-Verified([string]$Source, [string]$Relative) {
    $item = Get-Item -LiteralPath $Source
    if ($item.Attributes -band [IO.FileAttributes]::ReparsePoint) { throw "Reparse point rejected: $Source" }
    $relativePath = $Relative.Replace('\','/')
    if ($seen.ContainsKey($relativePath)) { return }
    $seen[$relativePath] = $true
    $target = Join-Path $destinationRoot $Relative
    $targetFull = [IO.Path]::GetFullPath($target)
    if (-not $targetFull.StartsWith($destinationRoot + '\', [StringComparison]::OrdinalIgnoreCase)) { throw 'Export path escaped destination.' }
    Assert-NoReparsePath $targetFull
    if ($relativePath.StartsWith('local/runtime/')) { Assert-PortableRuntimeConfig $Source }
    $hash = (Get-FileHash -LiteralPath $Source -Algorithm SHA256).Hash.ToLowerInvariant()
    if ($item.Length -gt 100MB) { Write-Host ('Copying {0} ({1:N2} GB)' -f $relativePath,($item.Length / 1e9)) }
    New-Item -ItemType Directory -Force -Path (Split-Path -Parent $target) | Out-Null
    if (-not (Test-Path -LiteralPath $target)) {
        $partial = $target + '.' + [Guid]::NewGuid().ToString('N') + '.partial'
        [IO.File]::Copy($Source,$partial,$false)
        if ((Get-FileHash -LiteralPath $partial -Algorithm SHA256).Hash.ToLowerInvariant() -ne $hash) { throw "Copy verification failed: $partial" }
        [IO.File]::Move($partial,$target)
    } elseif ((Get-FileHash -LiteralPath $target -Algorithm SHA256).Hash.ToLowerInvariant() -ne $hash) {
        throw "Destination contains a different file; it was preserved: $target"
    }
    $entries.Add([ordered]@{ path=$relativePath; bytes=$item.Length; sha256=$hash })
}
function Copy-Tree([string]$Source, [string]$Relative, [string[]]$Excluded=@()) {
    foreach ($item in Get-ChildItem -LiteralPath $Source -Force) {
        if ($item.Name -in $Excluded -or ($Relative.StartsWith('local\runtime') -and $item.Name -like '*_history.lpl')) { continue }
        if ($item.Attributes -band [IO.FileAttributes]::ReparsePoint) { throw "Reparse point rejected: $($item.FullName)" }
        $targetRelative = Join-Path $Relative $item.Name
        if ($item.PSIsContainer) { Copy-Tree $item.FullName $targetRelative $Excluded }
        else { Copy-Verified $item.FullName $targetRelative }
    }
}
Copy-Verified (Join-Path $sourceRoot 'target\release\multiconsole-setup.exe') 'Setup.exe'
Copy-Verified (Join-Path $sourceRoot 'target\release\multiconsole-setup.exe') 'Launch.exe'
Copy-Verified (Join-Path $sourceRoot 'target\release\multiconsole-desktop.exe') 'multiconsole-desktop.exe'
Copy-Verified (Join-Path $sourceRoot 'docs\DRIVE-SETUP.txt') 'START HERE.txt'
Copy-Tree (Join-Path $sourceRoot 'local\runtime') 'local\runtime' @('logs','screenshots','recordings','shaderCache','cache')
Copy-Tree (Join-Path $sourceRoot 'local\cores') 'local\cores'
Copy-Tree (Join-Path $sourceRoot 'local\frontend') 'local\frontend' @('games','logs','sessions','imports','import-logs','library.lock','desktop.log','cache')
$exportedSets = @{}
foreach ($game in $library.games) {
    $rom = $game.path -replace '^\\\\\?\\',''
    if (-not $rom.StartsWith($sourceRoot + '\', [StringComparison]::OrdinalIgnoreCase)) { throw "Game outside checkout requires an explicit export mapping: $rom" }
    $relative = $rom.Substring($sourceRoot.Length + 1)
    if ($relative -match '^(local\\frontend\\games\\[a-z0-9]+\\sets\\[a-f0-9]{64})\\') {
        $set = $Matches[1]
        if (-not $exportedSets.ContainsKey($set)) {
            Copy-Tree (Join-Path $sourceRoot $set) $set
            $exportedSets[$set] = $true
        }
        continue
    }
    $numberedSbi = [IO.Path]::GetExtension($rom) -eq '.pbp' -and
        (1..8 | Where-Object { Test-Path -LiteralPath ([IO.Path]::ChangeExtension($rom, $null).TrimEnd('.') + "_$_.sbi") } | Select-Object -First 1)
    if ($numberedSbi -or (Test-Path -LiteralPath ($rom + '.data') -PathType Container) -or [IO.Path]::GetExtension($rom) -in @('.cue','.ccd','.toc','.m3u','.rpx','.tmd','.xex','.self') -or
        [IO.Path]::GetFileName($rom) -in @('EBOOT.BIN','EBOOT.PBP') -or
        (Test-Path -LiteralPath ([IO.Path]::ChangeExtension($rom, '.sbi'))) -or
        (Test-Path -LiteralPath ([IO.Path]::ChangeExtension($rom, '.wbf1')))) {
        throw "This game needs companion files. Import its complete archive with the console selected before export: $rom"
    }
    Copy-Verified $rom $rom.Substring($sourceRoot.Length + 1)
}
# Cemu uses portable/ adjacent to its executable for all future saves/settings.
$cemuPortable = Join-Path $destinationRoot 'local\runtime\cemu\portable'
New-Item -ItemType Directory -Force -Path $cemuPortable | Out-Null
if (Test-Path -LiteralPath "$env:APPDATA\Cemu") {
    if (Test-Path -LiteralPath (Join-Path $sourceRoot 'local\runtime\cemu\portable')) { throw 'Both portable and AppData Cemu exist; choose the active save source before export.' }
    Copy-Tree "$env:APPDATA\Cemu" 'local\runtime\cemu\portable' @('shaderCache','cache','log.txt')
}
foreach ($dir in @('crates','scripts','resources','docs')) { Copy-Tree (Join-Path $sourceRoot $dir) (Join-Path 'Source' $dir) }
foreach ($file in @('Cargo.toml','Cargo.lock','README.md','CHECKPOINT.md','LICENSE')) {
    $path = Join-Path $sourceRoot $file
    if (Test-Path -LiteralPath $path) { Copy-Verified $path (Join-Path 'Source' $file) }
}
foreach ($file in @('sources.json','installed.json')) {
    Copy-Verified (Join-Path $sourceRoot ('local\cover-review\' + $file)) ('Provenance\covers-' + $file)
}
if ((Get-FileHash -LiteralPath $libraryPath -Algorithm SHA256).Hash -ne $libraryHash) { throw 'The source library changed during export. This snapshot is incomplete.' }
$manifest = [ordered]@{ source_root=$sourceRoot; created=(Get-Date).ToUniversalTime().ToString('o'); games=@($library.games).Count; files=@($entries.ToArray()) }
$manifestPath = Join-Path $destinationRoot 'transfer-manifest.json'
if (Test-Path -LiteralPath $manifestPath) { throw 'Export already has a manifest. Use a new destination for a fresh snapshot.' }
$json = $manifest | ConvertTo-Json -Depth 8
[IO.File]::WriteAllText($manifestPath,$json,(New-Object Text.UTF8Encoding($false)))
$totalBytes = 0L
foreach ($entry in $entries) { $totalBytes += $entry.bytes }
Write-Host ('Export complete: {0} games, {1} files, {2:N2} GB at {3}' -f $manifest.games,$entries.Count,($totalBytes / 1e9),$destinationRoot)
