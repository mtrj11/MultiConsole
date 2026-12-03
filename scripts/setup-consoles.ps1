# Portable Windows x64 cores. Uses the same catalog as the Rust frontend.
param([string[]]$Systems = @('n64', 'gb', 'gbc', 'gba', 'gamecube', 'wii', 'wiiu'))
$ErrorActionPreference = 'Stop'
$projectRoot = Split-Path -Parent $PSScriptRoot
$catalog = Get-Content -Raw -LiteralPath (Join-Path $projectRoot 'resources/core-presets.json') | ConvertFrom-Json
foreach ($system in $Systems) {
    if ($system -ne 'all' -and $system -notin $catalog.system) { throw "Unknown console: $system" }
}
$selected = @($catalog | Where-Object { 'all' -in $Systems -or $_.system -in $Systems })
if ($selected.Count -eq 0) { throw 'Choose at least one console.' }
# Preserve the pinned runtime installer and its provenance record.
& (Join-Path $PSScriptRoot 'setup-n64.ps1')
$localRoot = Join-Path $projectRoot 'local'
$cores = Join-Path $localRoot 'cores'
$downloads = Join-Path $localRoot 'downloads'
Add-Type -AssemblyName System.IO.Compression.FileSystem
$platform = Get-ChildItem "$env:ProgramData\Microsoft\Windows Defender\Platform" -Directory -ErrorAction SilentlyContinue |
    Where-Object Name -Match '^\d' | Sort-Object { [version]($_.Name.Split('-')[0]) } -Descending | Select-Object -First 1
$scanner = if ($platform) { Join-Path $platform.FullName 'MpCmdRun.exe' } else { Join-Path $env:ProgramFiles 'Windows Defender/MpCmdRun.exe' }
function Assert-Clean([string]$path) {
    if (!(Test-Path -LiteralPath $scanner)) { throw 'Windows Defender is required to install emulator files.' }
    & $scanner -Scan -ScanType 3 -File ([IO.Path]::GetFullPath($path)) -DisableRemediation | Out-Host
    if ($LASTEXITCODE -ne 0) { throw "Defender scan did not pass: $path" }
}
function Get-AtomicDownload([string]$url, [string]$archive) {
    $partial = "$archive.partial"
    Invoke-WebRequest -Uri $url -OutFile $partial
    Assert-Clean $partial
    Move-Item -LiteralPath $partial -Destination $archive -Force
}
foreach ($preset in ($selected | Where-Object { $_.core } | Sort-Object core -Unique)) {
    $filename = "$($preset.core)_libretro.dll"
    $destination = Join-Path $cores $filename
    $url = "https://buildbot.libretro.com/nightly/windows/x86_64/latest/$filename.zip"
    if (!(Test-Path -LiteralPath $destination)) {
        $archive = Join-Path $downloads "$filename.zip"
        Get-AtomicDownload $url $archive
        # Extract only the expected library, never paths supplied by an archive.
        $zip = [IO.Compression.ZipFile]::OpenRead($archive)
        try {
            $entries = @($zip.Entries | Where-Object { $_.FullName -eq $filename })
            if ($entries.Count -ne 1) { throw "Expected one $filename in archive." }
            $staging = Join-Path $cores "$filename.partial"
            [IO.Compression.ZipFileExtensions]::ExtractToFile($entries[0], $staging, $true)
            Assert-Clean $staging
            Move-Item -LiteralPath $staging -Destination $destination
        } finally { $zip.Dispose() }
    }
    $record = [ordered]@{
        name = $preset.name
        source = $url
        recorded_at = (Get-Date).ToUniversalTime().ToString('o')
        library_sha256 = (Get-FileHash -LiteralPath $destination -Algorithm SHA256).Hash
    }
    $record | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $cores "$filename.manifest.json") -Encoding utf8
    Write-Host "$($preset.name): library installed (game compatibility and firmware not checked)."
}
function Expand-MissingFiles([string]$archive, [string]$destination, [string]$prefix) {
    Assert-Clean $archive
    $root = [IO.Path]::GetFullPath($destination).TrimEnd('\') + '\'
    $zip = [IO.Compression.ZipFile]::OpenRead($archive)
    try {
        foreach ($entry in $zip.Entries) {
            if (!$entry.FullName.StartsWith($prefix, [StringComparison]::Ordinal)) { throw 'Unexpected archive root.' }
            $relative = $entry.FullName.Substring($prefix.Length)
            $target = [IO.Path]::GetFullPath((Join-Path $root $relative))
            if ($target -ne $root.TrimEnd('\') -and !$target.StartsWith($root, [StringComparison]::OrdinalIgnoreCase)) { throw 'Unsafe archive path.' }
            if ($entry.FullName.EndsWith('/')) { continue }
            if (!(Test-Path -LiteralPath $target)) {
                [IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($target)) | Out-Null
                $staging = "$target.partial"
                [IO.Compression.ZipFileExtensions]::ExtractToFile($entry, $staging, $true)
                Move-Item -LiteralPath $staging -Destination $target
            }
        }
    } finally { $zip.Dispose() }
    Assert-Clean $destination
}
if (@($selected | Where-Object { $_.core -eq 'dolphin' }).Count -gt 0) {
    $firmware = Join-Path $localRoot 'frontend/firmware'
    $settingsFile = Join-Path $localRoot 'frontend/settings.json'
    if (Test-Path -LiteralPath $settingsFile) {
        $firmware = (Get-Content -Raw -LiteralPath $settingsFile | ConvertFrom-Json).firmware_dir
    }
    $packages = (Get-Content -Raw -LiteralPath (Join-Path $projectRoot 'resources/console-downloads.json') | ConvertFrom-Json).packages
    $assets = $packages | Where-Object id -eq 'dolphin-assets'
    $archive = Join-Path $downloads $assets.release_asset
    $url = "https://github.com/mtrj11/MultiConsole/releases/download/$($assets.release_tag)/$($assets.release_asset)"
    if (!(Test-Path -LiteralPath $archive -PathType Leaf) -or (Get-FileHash -LiteralPath $archive).Hash -ine $assets.sha256) {
        $helper = Get-Command gh.exe -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1 -ExpandProperty Source
        if (!$helper) {
            $helper = Join-Path $localRoot 'frontend/updates/github-cli/gh.exe'
            $receipt = [IO.Path]::ChangeExtension($helper, 'sha256')
            if (!(Test-Path -LiteralPath $receipt) -or !(Test-Path -LiteralPath $helper) -or (Get-FileHash -LiteralPath $helper).Hash -ine (Get-Content -Raw -LiteralPath $receipt).Trim()) {
                throw 'Sign in to GitHub in MultiConsole Settings or install the GitHub CLI to download Dolphin support files.'
            }
        }
        $partial = Join-Path $downloads ([guid]::NewGuid().ToString('N') + '.partial')
        try {
            & $helper release download $assets.release_tag --repo mtrj11/MultiConsole --pattern $assets.release_asset --output $partial
            if ($LASTEXITCODE -ne 0) { throw 'Could not download Dolphin support files from the MultiConsole release.' }
            if ((Get-FileHash -LiteralPath $partial).Hash -ine $assets.sha256) { throw 'Dolphin support files failed verification.' }
            Move-Item -LiteralPath $partial -Destination $archive -Force
        } finally { if (Test-Path -LiteralPath $partial) { Remove-Item -LiteralPath $partial } }
    }
    Expand-MissingFiles $archive $firmware ''
    @{source=$url; archive_sha256=(Get-FileHash -LiteralPath $archive).Hash} | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $localRoot 'dolphin-assets-manifest.json')
    Write-Host 'Dolphin support files installed; existing files preserved.'
}
if ('wiiu' -in $selected.system) {
    $archive = Join-Path $downloads 'cemu-2.6-windows-x64.zip'
    $url = 'https://github.com/cemu-project/Cemu/releases/download/v2.6/cemu-2.6-windows-x64.zip'
    if (!(Test-Path -LiteralPath $archive)) { Get-AtomicDownload $url $archive }
    $hash = (Get-FileHash -LiteralPath $archive).Hash
    if ($hash -ne 'A6BCC2BC42A362D10213819948F3152FAE7D47F70067F25939B51D3DDCFB0896') { throw 'Cemu archive checksum mismatch.' }
    Expand-MissingFiles $archive (Join-Path $localRoot 'runtime/cemu') 'Cemu_2.6/'
    @{source=$url; version='2.6'; archive_sha256=$hash} | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $localRoot 'cemu-manifest.json')
    Write-Host 'Cemu installed; configure controllers and game-specific requirements in Cemu.'
}
$nativeSystems = @($selected.system | Where-Object { $_ -in @('ps2','xbox') })
if ($nativeSystems.Count -gt 0) { & (Join-Path $PSScriptRoot 'setup-expanded-consoles.ps1') -Systems $nativeSystems }
Write-Host 'Open Emulators in MultiConsole for per-console setup guides.'
Write-Host 'No game dumps, console keys, or PPSSPP assets were installed.'
foreach ($preset in ($selected | Where-Object { $_.executable -and $_.system -notin @('wiiu','ps2','xbox') })) {
    Write-Host "$($preset.name): manual installation required. $($preset.docs)"
}
