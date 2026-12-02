# Pinned portable PS2/original Xbox setup. Never downloads games or console firmware.
param([ValidateSet('ps2','xbox')][string[]]$Systems = @('ps2','xbox'))
$ErrorActionPreference = 'Stop'
$project = [IO.Path]::GetFullPath((Split-Path -Parent $PSScriptRoot))
$runtime = Join-Path $project 'local/runtime'
$downloads = Join-Path $project 'local/downloads'
function Assert-PlainPath([string]$Path) {
    $cursor = [IO.Path]::GetFullPath($Path)
    while ($cursor) {
        $item = Get-Item -LiteralPath $cursor -Force -ErrorAction SilentlyContinue
        if ($item -and ($item.Attributes -band [IO.FileAttributes]::ReparsePoint)) { throw "Linked install paths are not supported: $cursor" }
        $cursor = [IO.Path]::GetDirectoryName($cursor)
    }
}
Assert-PlainPath $runtime
Assert-PlainPath $downloads
$platform = Get-ChildItem "$env:ProgramData\Microsoft\Windows Defender\Platform" -Directory -ErrorAction SilentlyContinue |
    Where-Object Name -Match '^\d' | Sort-Object { [version]($_.Name.Split('-')[0]) } -Descending | Select-Object -First 1
$scanner = if ($platform) { Join-Path $platform.FullName 'MpCmdRun.exe' } else { Join-Path $env:ProgramFiles 'Windows Defender/MpCmdRun.exe' }
function Assert-Clean([string]$Path) {
    if (!(Test-Path -LiteralPath $scanner)) { throw 'Windows Defender is required for emulator installation.' }
    & $scanner -Scan -ScanType 3 -File $Path -DisableRemediation | Out-Host
    if ($LASTEXITCODE -ne 0) { throw "Defender scan did not pass: $Path" }
}
$packages = @(
    @{system='xbox';folder='xemu';version='0.8.139';file='xemu-0.8.139-windows-x86_64.zip';url='https://github.com/xemu-project/xemu/releases/download/v0.8.139/xemu-0.8.139-windows-x86_64.zip';sha256='fbb14dd7ea08120ca9ec99c955758786645af16a5058250553b3b7d7592e8701';exe='xemu.exe';portable='xemu.toml'},
    @{system='ps2';folder='pcsx2';version='2.8.2';file='pcsx2-v2.8.2-windows-x64-Qt.7z';url='https://github.com/PCSX2/pcsx2/releases/download/v2.8.2/pcsx2-v2.8.2-windows-x64-Qt.7z';sha256='7dfc829ca1994cc1045ac49f05e39b6cf968b72e6a374c40e05c2a2b4ac200b4';exe='pcsx2-qt.exe';portable='portable.ini'}
)
New-Item -ItemType Directory -Force -Path $runtime,$downloads | Out-Null
foreach ($package in $packages | Where-Object { $_.system -in $Systems }) {
    $destination = Join-Path $runtime $package.folder
    Assert-PlainPath $destination
    if (Test-Path -LiteralPath $destination) {
        if (!(Test-Path -LiteralPath (Join-Path $destination $package.exe))) { throw "Existing folder is incomplete; preserved: $destination" }
        Write-Host "Already installed; existing files preserved: $destination"
        continue
    }
    $archive = Join-Path $downloads $package.file
    if (!(Test-Path -LiteralPath $archive)) {
        $partial = $archive + '.' + [Guid]::NewGuid().ToString('N') + '.partial'
        Invoke-WebRequest -Uri $package.url -OutFile $partial
        if ((Get-FileHash -LiteralPath $partial -Algorithm SHA256).Hash -ine $package.sha256) { throw 'Download checksum mismatch.' }
        Move-Item -LiteralPath $partial -Destination $archive
    }
    if ((Get-FileHash -LiteralPath $archive -Algorithm SHA256).Hash -ine $package.sha256) { throw 'Cached download checksum mismatch.' }
    Assert-Clean $archive
    $stage = Join-Path $runtime ($package.folder + '-install-' + [Guid]::NewGuid().ToString('N'))
    New-Item -ItemType Directory -Path $stage | Out-Null
    if ($package.file.EndsWith('.zip')) {
        Add-Type -AssemblyName System.IO.Compression.FileSystem
        $zip = [IO.Compression.ZipFile]::OpenRead($archive)
        try {
            foreach ($entry in $zip.Entries) {
                if ($entry.FullName.EndsWith('/')) { continue }
                $target = [IO.Path]::GetFullPath((Join-Path $stage $entry.FullName))
                if (!$target.StartsWith($stage+'\',[StringComparison]::OrdinalIgnoreCase) -or $entry.FullName.Contains(':')) { throw 'Unsafe archive member.' }
                [IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($target)) | Out-Null
                [IO.Compression.ZipFileExtensions]::ExtractToFile($entry,$target,$false)
            }
        } finally { $zip.Dispose() }
    } else {
        & (Join-Path $PSScriptRoot 'setup-archive-tools.ps1')
        $decoder = Join-Path $runtime '7zip/7z.exe'
        & $decoder x $archive "-o$stage" -y -bd -bb0 | Out-Host
        if ($LASTEXITCODE -ne 0) { throw 'Emulator extraction failed.' }
    }
    if (!(Test-Path -LiteralPath (Join-Path $stage $package.exe))) { throw 'Emulator executable missing from archive.' }
    if (Get-ChildItem -LiteralPath $stage -Recurse -Force | Where-Object { $_.Attributes -band [IO.FileAttributes]::ReparsePoint }) { throw 'Linked package files are not supported.' }
    [IO.File]::WriteAllText((Join-Path $stage $package.portable), '')
    $package | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $stage 'multiconsole-install.json') -Encoding utf8
    Assert-Clean $stage
    # Check both absolute paths before moving a directory; never replace user data.
    foreach ($path in @($stage,$destination)) {
        if (![IO.Path]::GetFullPath($path).StartsWith($runtime+'\',[StringComparison]::OrdinalIgnoreCase)) { throw 'Install path escaped the runtime folder.' }
    }
    Assert-PlainPath $destination
    [IO.Directory]::Move($stage, $destination)
    Write-Host "Installed $($package.folder) $($package.version). Open Controls in MultiConsole to finish setup."
}
Write-Host 'Console BIOS/boot ROMs, hard disk images and games must be supplied separately.'
