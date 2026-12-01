# Companion to the transactional frontend updater, distributed in WiiLobbyUpdate10.
# Run only after that updater succeeds and while the launcher and games are closed.
$ErrorActionPreference = 'Stop'
$installLock = $null
try {
    $folder = Get-Item -LiteralPath $PSScriptRoot
    while ($folder -and -not (Test-Path -LiteralPath (Join-Path $folder.FullName 'installed.json'))) { $folder = $folder.Parent }
    if (-not $folder) { throw 'Extract this update inside the installed MultiConsole folder.' }
    $root = $folder.FullName
    $ancestor = $root
    while ($ancestor) {
        $item = Get-Item -LiteralPath $ancestor -Force
        if ($item.Attributes -band [IO.FileAttributes]::ReparsePoint) { throw 'Linked installation path is not supported.' }
        $ancestor = [IO.Path]::GetDirectoryName($ancestor)
    }
    $lockPath = Join-Path $root 'setup.lock'
    $existingLock = Get-Item -LiteralPath $lockPath -Force -ErrorAction SilentlyContinue
    if ($existingLock -and ($existingLock.Attributes -band [IO.FileAttributes]::ReparsePoint)) { throw 'Linked setup lock is not supported.' }
    $installLock = [IO.File]::Open($lockPath, [IO.FileMode]::OpenOrCreate, [IO.FileAccess]::ReadWrite, [IO.FileShare]::ReadWrite)
    try { $installLock.Lock(0, [long]::MaxValue) } catch { throw 'Another Setup, Launch or update is running.' }
    foreach ($process in Get-Process) {
        if ($process.ProcessName -in @('multiconsole-desktop','retroarch','sunshine','Moonlight','Dolphin','DolphinQt2','dolphin-emu','Cemu','rpcs3','xenia','xenia_canary','Ryujinx','yuzu','suyu','sudachi')) { throw "Close $($process.ProcessName) normally before updating the runtime." }
        try { $processPath = $process.Path } catch { $processPath = $null }
        if ($processPath -and $processPath.StartsWith($root + '\', [StringComparison]::OrdinalIgnoreCase)) { throw 'Close applications running from this installation before updating.' }
    }
    $receipt = Get-Content -LiteralPath (Join-Path $root 'installed.json') -Raw | ConvertFrom-Json
    if ($receipt.root -ine $root) { throw 'Installed library location does not match its receipt.' }
    $archive = Join-Path $PSScriptRoot 'game-only-runtime.zip'
    $expected = '3f6331d6209edf277ecfc30393089c3c39273efd40a5e467e366c656a86627e7'
    if ((Get-FileHash -LiteralPath $archive -Algorithm SHA256).Hash -ine $expected) { throw 'Game-only runtime checksum mismatch.' }
    $scanner = Get-ChildItem "$env:ProgramData\Microsoft\Windows Defender\Platform\*\MpCmdRun.exe" -ErrorAction SilentlyContinue | Where-Object FullName -NotMatch 'CurrentVersion' | Sort-Object FullName -Descending | Select-Object -First 1
    if (-not $scanner) { $scanner = Get-Item (Join-Path $env:ProgramFiles 'Windows Defender\MpCmdRun.exe') -ErrorAction SilentlyContinue }
    if (-not $scanner) { throw 'Microsoft Defender is unavailable.' }
    & $scanner.FullName -Scan -ScanType 3 -File $archive -DisableRemediation
    if ($LASTEXITCODE -ne 0) { throw 'Runtime archive scan did not pass.' }
    $runtime = Join-Path $root 'local\active\remote-play'
    # Reject links at every existing destination component before extracting the pinned archive.
    $cursor = Join-Path $runtime 'GameOnly'
    while ($cursor) {
        $item = Get-Item -LiteralPath $cursor -Force -ErrorAction SilentlyContinue
        if ($item -and ($item.Attributes -band [IO.FileAttributes]::ReparsePoint)) { throw "Linked destination is not supported: $cursor" }
        $cursor = [IO.Path]::GetDirectoryName($cursor)
    }
    if (Test-Path -LiteralPath (Join-Path $runtime 'GameOnly')) {
        if (Get-ChildItem -LiteralPath (Join-Path $runtime 'GameOnly') -Recurse -Force | Where-Object { $_.Attributes -band [IO.FileAttributes]::ReparsePoint }) { throw 'Runtime contains linked files; update stopped.' }
    }
    Expand-Archive -LiteralPath $archive -DestinationPath $runtime -Force
    & $scanner.FullName -Scan -ScanType 3 -File (Join-Path $runtime 'GameOnly') -DisableRemediation
    if ($LASTEXITCODE -ne 0) { throw 'Extracted runtime scan did not pass.' }
    $repairArchive = Join-Path $root 'game-only-runtime.zip'
    $repairItem = Get-Item -LiteralPath $repairArchive -Force -ErrorAction SilentlyContinue
    if ($repairItem -and ($repairItem.Attributes -band [IO.FileAttributes]::ReparsePoint)) { throw 'Linked repair archive is not supported.' }
    Copy-Item -LiteralPath $archive -Destination $repairArchive -Force
    Write-Output 'Game-only runtime installed. Open Launch.exe. Use streaming setup for the viewer and private-network hosting permission if needed.'
    exit 0
} catch { Write-Error $_; exit 1 }
finally { if ($installLock) { $installLock.Dispose() } }
