# Assets must match the installed PPSSPP core, not an arbitrary latest build.
$ErrorActionPreference = 'Stop'
$project = [IO.Path]::GetFullPath((Split-Path -Parent $PSScriptRoot))
function Assert-PlainPath([string]$Path) {
    $cursor = [IO.Path]::GetFullPath($Path)
    while ($cursor) {
        $item = Get-Item -LiteralPath $cursor -Force -ErrorAction SilentlyContinue
        if ($item -and ($item.Attributes -band [IO.FileAttributes]::ReparsePoint)) { throw "Linked install paths are not supported: $cursor" }
        $cursor = [IO.Path]::GetDirectoryName($cursor)
    }
}
$core = Join-Path $project 'local/cores/ppsspp_libretro.dll'
if (!(Test-Path -LiteralPath $core) -or (Get-FileHash -LiteralPath $core -Algorithm SHA256).Hash -ine '16bee808ddb90d11b2515c27fd5d84e7a3bcf2d6f6e7b9afe4002086543b1a08') { throw 'This asset set requires the pinned PPSSPP cdf563b8 core. Existing files were preserved.' }
$firmware = Join-Path $project 'local/frontend/firmware'
$settings = Join-Path $project 'local/frontend/settings.json'
if (Test-Path -LiteralPath $settings) { $firmware = (Get-Content -Raw -LiteralPath $settings | ConvertFrom-Json).firmware_dir }
if ([string]::IsNullOrWhiteSpace($firmware)) { throw 'Choose a firmware folder in MultiConsole Settings first.' }
$destination = [IO.Path]::GetFullPath((Join-Path $firmware 'PPSSPP'))
Assert-PlainPath $destination
if (Test-Path -LiteralPath $destination) { throw "Existing PSP assets were preserved: $destination" }
$archive = Join-Path $project 'local/downloads/ppsspp-cdf563b85c42-source.zip'
Assert-PlainPath $archive
$url = 'https://github.com/libretro/ppsspp/archive/cdf563b85c42c275ec2835a0883f48d63a9c9406.zip'
$hash = '01f2b4793f081e2a372d4cbb304827965170a1349cf22136be65baf8f5a231c2'
if (!(Test-Path -LiteralPath $archive)) {
    $partial = $archive + '.' + [Guid]::NewGuid().ToString('N') + '.partial'
    Invoke-WebRequest -Uri $url -OutFile $partial
    if ((Get-FileHash -LiteralPath $partial -Algorithm SHA256).Hash -ine $hash) { throw 'PSP download checksum mismatch.' }
    Move-Item -LiteralPath $partial -Destination $archive
}
if ((Get-FileHash -LiteralPath $archive -Algorithm SHA256).Hash -ine $hash) { throw 'PSP source archive checksum mismatch.' }
$platform = Get-ChildItem "$env:ProgramData\Microsoft\Windows Defender\Platform" -Directory -ErrorAction SilentlyContinue |
    Where-Object Name -Match '^\d' | Sort-Object { [version]($_.Name.Split('-')[0]) } -Descending | Select-Object -First 1
$scanner = if ($platform) { Join-Path $platform.FullName 'MpCmdRun.exe' } else { Join-Path $env:ProgramFiles 'Windows Defender/MpCmdRun.exe' }
function Assert-Clean([string]$Path) {
    & $scanner -Scan -ScanType 3 -File $Path -DisableRemediation | Out-Host
    if ($LASTEXITCODE -ne 0) { throw "Defender scan did not pass: $Path" }
}
Assert-Clean $archive
Assert-Clean $core
$stage = [IO.Path]::GetFullPath((Join-Path $firmware ('PPSSPP-install-'+[Guid]::NewGuid().ToString('N'))))
New-Item -ItemType Directory -Path $stage | Out-Null
Add-Type -AssemblyName System.IO.Compression.FileSystem
$zip = [IO.Compression.ZipFile]::OpenRead($archive)
try {
    $prefix = 'ppsspp-old-cdf563b85c42c275ec2835a0883f48d63a9c9406/assets/'
    foreach ($entry in $zip.Entries) {
        if (!$entry.FullName.StartsWith($prefix,[StringComparison]::Ordinal) -or $entry.FullName.EndsWith('/')) { continue }
        $relative = $entry.FullName.Substring($prefix.Length)
        $target = [IO.Path]::GetFullPath((Join-Path $stage $relative))
        if (!$target.StartsWith($stage+'\',[StringComparison]::OrdinalIgnoreCase) -or $relative.Contains(':')) { throw 'Unsafe PSP asset path.' }
        [IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($target)) | Out-Null
        [IO.Compression.ZipFileExtensions]::ExtractToFile($entry,$target,$false)
    }
} finally { $zip.Dispose() }
foreach ($file in @('flash0/font/ltn0.pgf','compat.ini','ppge_atlas.zim')) {
    if (!(Test-Path -LiteralPath (Join-Path $stage $file))) { throw "Required PSP asset missing: $file" }
}
Assert-Clean $stage
@{source=$url;sha256=$hash;core_revision='cdf563b85c42c275ec2835a0883f48d63a9c9406'} | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $stage 'multiconsole-assets.json') -Encoding utf8
$root = [IO.Path]::GetFullPath($firmware).TrimEnd('\')+'\'
foreach ($path in @($stage,$destination)) { if (!$path.StartsWith($root,[StringComparison]::OrdinalIgnoreCase)) { throw 'PSP install path escaped firmware folder.' } }
Assert-PlainPath $destination
[IO.Directory]::Move($stage, $destination)
Write-Host "Installed PSP assets matching the pinned core: $destination"
