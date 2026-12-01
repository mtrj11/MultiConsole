# Portable Windows x64 runtime. Existing installations and user data are preserved.
# RetroArch and Mupen64Plus-Next retain their own upstream licenses.
$ErrorActionPreference = 'Stop'
$projectRoot = Split-Path -Parent $PSScriptRoot
$localRoot = Join-Path $projectRoot 'local'
$downloads = Join-Path $localRoot 'downloads'
$runtime = Join-Path $localRoot 'runtime'
$cores = Join-Path $localRoot 'cores'
foreach ($directory in @($downloads, $runtime, $cores)) {
    New-Item -ItemType Directory -Force -Path $directory | Out-Null
}

function Assert-ArchivePaths([string]$archive) {
    $entries = & tar -tf $archive
    if ($LASTEXITCODE -ne 0) { throw "Cannot list archive: $archive" }
    foreach ($entry in $entries) {
        if ($entry -match '^[/\\]|^[A-Za-z]:|(^|[/\\])\.\.($|[/\\])') {
            throw "Unsafe archive entry: $entry"
        }
    }
}

$runtimeUrl = 'https://buildbot.libretro.com/stable/1.22.2/windows/x86_64/RetroArch.7z'
$runtimeHash = 'B2139B1D0F9D4526DC6B5CE23CBB3EFDC766096FA6F2C3DF016818B486AC6372'
$runtimeArchive = Join-Path $downloads 'RetroArch-1.22.2.7z'
if (!(Test-Path -LiteralPath (Join-Path $runtime 'RetroArch-Win64\retroarch.exe'))) {
    if (!(Test-Path -LiteralPath $runtimeArchive)) {
        Invoke-WebRequest -Uri $runtimeUrl -OutFile "$runtimeArchive.partial"
        Move-Item -LiteralPath "$runtimeArchive.partial" -Destination $runtimeArchive -Force
    }
    if ((Get-FileHash -LiteralPath $runtimeArchive -Algorithm SHA256).Hash -ne $runtimeHash) {
        throw 'RetroArch archive does not match the verified release checksum. No installation was performed.'
    }
    Assert-ArchivePaths $runtimeArchive
    $staging = Join-Path $runtime ('.install-' + [guid]::NewGuid().ToString('N'))
    New-Item -ItemType Directory -Path $staging | Out-Null
    & tar -xf $runtimeArchive -C $staging
    if ($LASTEXITCODE -ne 0) { throw 'RetroArch extraction failed.' }
    $source = [IO.Path]::GetFullPath((Join-Path $staging 'RetroArch-Win64'))
    $destination = [IO.Path]::GetFullPath((Join-Path $runtime 'RetroArch-Win64'))
    $runtimeRoot = [IO.Path]::GetFullPath($runtime).TrimEnd('\') + '\'
    if (!$source.StartsWith($runtimeRoot, [StringComparison]::OrdinalIgnoreCase) -or !$destination.StartsWith($runtimeRoot, [StringComparison]::OrdinalIgnoreCase)) { throw 'Install path escaped runtime folder.' }
    if (!(Test-Path -LiteralPath (Join-Path $source 'retroarch.exe'))) { throw 'Runtime archive is incomplete.' }
    if (Test-Path -LiteralPath $destination) { throw "An incomplete runtime folder already exists at $destination. Rename it before retrying; it has been preserved." }
    Move-Item -LiteralPath $source -Destination $destination
}

$coreUrl = 'https://buildbot.libretro.com/nightly/windows/x86_64/latest/mupen64plus_next_libretro.dll.zip'
$coreArchive = Join-Path $downloads 'mupen64plus_next_libretro.dll.zip'
if (!(Test-Path -LiteralPath (Join-Path $cores 'mupen64plus_next_libretro.dll'))) {
    Invoke-WebRequest -Uri $coreUrl -OutFile "$coreArchive.partial"
    Move-Item -LiteralPath "$coreArchive.partial" -Destination $coreArchive -Force
    Assert-ArchivePaths $coreArchive
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $zip = [IO.Compression.ZipFile]::OpenRead($coreArchive)
    try {
        $entry = $zip.GetEntry('mupen64plus_next_libretro.dll')
        if (!$entry) { throw 'N64 core not found in archive.' }
        $destination = Join-Path $cores 'mupen64plus_next_libretro.dll'
        [IO.Compression.ZipFileExtensions]::ExtractToFile($entry, "$destination.partial", $true)
        Move-Item -LiteralPath "$destination.partial" -Destination $destination
    } finally { $zip.Dispose() }
}

# Record the exact installed files, including the rolling upstream core build.
$manifest = [ordered]@{
    installed_at = (Get-Date).ToUniversalTime().ToString('o')
    retroarch = [ordered]@{
        version = '1.22.2'
        source = $runtimeUrl
        executable_sha256 = (Get-FileHash -LiteralPath (Join-Path $runtime 'RetroArch-Win64\retroarch.exe')).Hash
    }
    n64_core = [ordered]@{
        name = 'Mupen64Plus-Next'
        source = $coreUrl
        library_sha256 = (Get-FileHash -LiteralPath (Join-Path $cores 'mupen64plus_next_libretro.dll')).Hash
    }
}
$manifest | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath (Join-Path $localRoot 'runtime-manifest.json') -Encoding utf8
Write-Host 'N64 runtime files are ready. Open MultiConsole and choose Add games.'
Write-Host 'No game files, firmware, or keys were installed by this script.'
