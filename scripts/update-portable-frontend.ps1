param(
    [string]$PackageRoot,
    [string]$UpdateDirectory,
    [switch]$ConfirmTarget,
    [switch]$CheckTarget,
    [int]$AllowLauncherProcessId = 0
)
# Windows PowerShell 5.1. Updates only the frontend and its export bookkeeping.
# Keep the resulting frontend-backup-* directory until the update is confirmed.
$ErrorActionPreference = 'Stop'
# Windows PowerShell -File does not reliably populate PSScriptRoot while
# evaluating parameter defaults. Resolve it in the script body instead.
if ([string]::IsNullOrWhiteSpace($UpdateDirectory)) { $UpdateDirectory = $PSScriptRoot }

function Find-InstalledPackage([string]$Start) {
    $folder = Get-Item -LiteralPath $Start
    while ($null -ne $folder) {
        $found = $true
        foreach ($name in @('installed.json','transfer-manifest.json','multiconsole-desktop.exe')) {
            if (-not (Test-Path -LiteralPath (Join-Path $folder.FullName $name) -PathType Leaf)) { $found = $false; break }
        }
        if ($found) { return $folder.FullName }
        $folder = $folder.Parent
    }
    throw 'No initialized MultiConsole installation found above this update folder. Extract the update inside the folder containing Setup.exe and Launch.exe, then retry.'
}

function Assert-UpdatePath([string]$Path) {
    $full = [IO.Path]::GetFullPath($Path)
    if ($full -notmatch '^[A-Za-z]:\\') { throw 'Use a local Windows drive path.' }
    $cursor = $full
    while ($cursor) {
        $item = Get-Item -LiteralPath $cursor -Force -ErrorAction SilentlyContinue
        if ($item) {
            if ($item.Attributes -band [IO.FileAttributes]::ReparsePoint) {
                throw "Update paths must not contain links or junctions: $cursor"
            }
        }
        $parent = [IO.Path]::GetDirectoryName($cursor)
        if ($parent -eq $cursor) { break }
        $cursor = $parent
    }
}

function Get-UpdateHash([string]$Path) {
    (Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash.ToLowerInvariant()
}

function Write-UpdateJson([string]$Path, $Value) {
    Assert-UpdatePath $Path
    $bytes = (New-Object Text.UTF8Encoding($false)).GetBytes(($Value | ConvertTo-Json -Depth 100))
    $stream = [IO.File]::Open($Path, [IO.FileMode]::CreateNew, [IO.FileAccess]::Write, [IO.FileShare]::None)
    try { $stream.Write($bytes, 0, $bytes.Length); $stream.Flush($true) } finally { $stream.Dispose() }
}

function Assert-UpdateIdle([string]$Root, [int]$AllowedProcess = 0) {
    $names = @('multiconsole-desktop','retroarch','Dolphin','DolphinQt2','dolphin-emu','Cemu','rpcs3','xenia','xenia_canary','Ryujinx','yuzu','suyu','sudachi')
    foreach ($process in Get-Process) {
        if ($AllowedProcess -gt 0 -and $process.Id -eq $AllowedProcess) { continue }
        if ($names -contains $process.ProcessName) { throw "Close $($process.ProcessName) normally before updating; your games were not stopped." }
        try { $path = $process.Path } catch { $path = $null }
        if ($path -and $path.StartsWith($Root + '\', [StringComparison]::OrdinalIgnoreCase)) {
            throw "Close the application running from this package before updating: $($process.ProcessName)"
        }
    }
}

function Scan-UpdateExecutable([string]$Path) {
    $platformRoot = Join-Path $env:ProgramData 'Microsoft\Windows Defender\Platform'
    $platform = Get-ChildItem -LiteralPath $platformRoot -Directory -ErrorAction SilentlyContinue |
        Where-Object { $_.Name -match '^\d' } | Sort-Object { [version]($_.Name.Split('-')[0]) } -Descending | Select-Object -First 1
    $scanner = if ($platform) { Join-Path $platform.FullName 'MpCmdRun.exe' } else { Join-Path $env:ProgramFiles 'Windows Defender\MpCmdRun.exe' }
    if (-not (Test-Path -LiteralPath $scanner -PathType Leaf)) { throw 'Microsoft Defender is unavailable. Enable it before updating.' }
    Write-Host 'Scanning the replacement frontend with Microsoft Defender...'
    & $scanner -Scan -ScanType 3 -File $Path -DisableRemediation
    if ($LASTEXITCODE -ne 0) { throw "Defender did not pass (exit $LASTEXITCODE). Nothing has been installed." }
}

function Replace-UpdateFile([string]$Source, [string]$Destination) {
    Assert-UpdatePath $Source
    Assert-UpdatePath $Destination
    [IO.File]::Replace($Source, $Destination, [System.Management.Automation.Language.NullString]::Value)
}

function Restore-PendingFrontendUpdate([string]$Root) {
    $journalPath = Join-Path $Root 'frontend-update.pending.json'
    Assert-UpdatePath $journalPath
    if (-not (Test-Path -LiteralPath $journalPath)) { return }
    $journal = Get-Content -LiteralPath $journalPath -Raw | ConvertFrom-Json
    if (-not [string]::Equals($journal.root, $Root, [StringComparison]::OrdinalIgnoreCase)) { throw 'Recovery record belongs to a different package location.' }
    if ($journal.backup -notmatch '^frontend-backup-[0-9]{8}-[0-9]{6}-[0-9a-f]{32}$') { throw 'Invalid update recovery record; package preserved.' }
    $backup = Join-Path $Root $journal.backup
    $names = @('multiconsole-desktop.exe','transfer-manifest.json','installed.json')
    if (@($journal.files).Count -ne 3) { throw 'Incomplete update recovery record; package preserved.' }
    foreach ($name in $names) {
        $entries = @($journal.files | Where-Object { $_.name -ceq $name })
        if ($entries.Count -ne 1 -or $entries[0].old -notmatch '^[0-9a-f]{64}$' -or $entries[0].new -notmatch '^[0-9a-f]{64}$') { throw 'Invalid update recovery hashes; package preserved.' }
        $original = Join-Path $backup $name
        $target = Join-Path $Root $name
        Assert-UpdatePath $original
        Assert-UpdatePath $target
        if ((Get-UpdateHash $original) -ne $entries[0].old) { throw "Recovery backup was changed: $original" }
        if ((Get-UpdateHash $target) -notin @($entries[0].old, $entries[0].new)) { throw "Package changed since the interrupted update: $target. Backups were preserved." }
    }
    Write-Host "Restoring the previous frontend and manifest from $backup"
    foreach ($name in $names) {
        $stage = Join-Path $Root ('.frontend-restore-' + [Guid]::NewGuid().ToString('N'))
        Assert-UpdatePath $stage
        [IO.File]::Copy((Join-Path $backup $name), $stage, $false)
        Replace-UpdateFile $stage (Join-Path $Root $name)
    }
    Assert-UpdatePath $journalPath
    [IO.File]::Delete($journalPath)
}

function Invoke-PortableFrontendUpdate([string]$Root, [string]$Updates) {
    $Root = [IO.Path]::GetFullPath((Get-Item -LiteralPath $Root).FullName).TrimEnd('\')
    $Updates = [IO.Path]::GetFullPath((Get-Item -LiteralPath $Updates).FullName).TrimEnd('\')
    Assert-UpdatePath $Root
    Assert-UpdatePath $Updates
    $drive = New-Object IO.DriveInfo ([IO.Path]::GetPathRoot($Root))
    if ($drive.DriveFormat -notin @('NTFS','ReFS')) { throw 'Atomic frontend updates require an NTFS or ReFS drive.' }
    $lockPath = Join-Path $Root 'setup.lock'
    Assert-UpdatePath $lockPath
    $lock = [IO.File]::Open($lockPath, [IO.FileMode]::OpenOrCreate, [IO.FileAccess]::ReadWrite, [IO.FileShare]::ReadWrite)
    $stages = @()
    $journalStage = $null
    $transactionStarted = $false
    $journalPath = Join-Path $Root 'frontend-update.pending.json'
    try {
        try { $lock.Lock(0, [long]::MaxValue) } catch { throw 'Another Setup, Launch, or updater is running. Close it and retry.' }
        Assert-UpdateIdle $Root
        Restore-PendingFrontendUpdate $Root
        $exe = Join-Path $Root 'multiconsole-desktop.exe'
        $manifestPath = Join-Path $Root 'transfer-manifest.json'
        $receiptPath = Join-Path $Root 'installed.json'
        $payload = Join-Path $Updates 'multiconsole-desktop.exe'
        $hashPath = Join-Path $Updates 'multiconsole-desktop.exe.sha256'
        foreach ($path in @($exe,$manifestPath,$receiptPath,$payload,$hashPath)) {
            Assert-UpdatePath $path
            if (-not (Test-Path -LiteralPath $path -PathType Leaf)) { throw "Required file missing: $path. Run initial Setup first for a new export." }
        }
        $receipt = Get-Content -LiteralPath $receiptPath -Raw | ConvertFrom-Json
        if (-not [string]::Equals($receipt.root, $Root, [StringComparison]::OrdinalIgnoreCase)) { throw "This library was initialized at $($receipt.root). Restore that drive location before updating." }
        if ($receipt.manifest_hash -cne (Get-UpdateHash $manifestPath)) { throw 'Installed receipt and export manifest disagree; package preserved.' }
        $manifest = Get-Content -LiteralPath $manifestPath -Raw | ConvertFrom-Json
        $entries = @($manifest.files | Where-Object { $_.path -ieq 'multiconsole-desktop.exe' })
        if ($entries.Count -ne 1 -or $entries[0].path -cne 'multiconsole-desktop.exe') { throw 'Manifest must contain exactly one frontend executable entry.' }
        $entry = $entries[0]
        if ($entry.sha256 -ine (Get-UpdateHash $exe) -or $entry.bytes -ne (Get-Item -LiteralPath $exe).Length) { throw 'The installed frontend differs from its manifest; package preserved.' }
        $record = (Get-Content -LiteralPath $hashPath -Raw).Trim()
        if ($record -notmatch '^(?<hash>[0-9a-fA-F]{64})(?:\s+\*?multiconsole-desktop\.exe)?$') { throw 'Invalid frontend SHA256 record.' }
        $expected = $Matches.hash.ToLowerInvariant()
        if ((Get-UpdateHash $payload) -ne $expected) { throw 'Replacement frontend SHA256 mismatch; nothing installed.' }
        if ($entry.sha256 -ieq $expected) { Write-Host 'This frontend is already installed. Nothing changed.'; return }
        $token = [Guid]::NewGuid().ToString('N')
        $newExe = Join-Path $Root ('.frontend-update-' + $token + '.exe')
        $newManifest = Join-Path $Root ('.frontend-update-' + $token + '.manifest')
        $newReceipt = Join-Path $Root ('.frontend-update-' + $token + '.receipt')
        $journalStage = Join-Path $Root ('.frontend-update-' + $token + '.journal')
        $stages = @($newExe,$newManifest,$newReceipt)
        foreach ($path in $stages) { Assert-UpdatePath $path }
        [IO.File]::Copy($payload, $newExe, $false)
        # Hold a read-only sharing handle across hashing, scanning, and install preparation.
        $payloadLock = [IO.File]::Open($newExe, [IO.FileMode]::Open, [IO.FileAccess]::Read, [IO.FileShare]::Read)
        try {
            if ((Get-UpdateHash $newExe) -ne $expected) { throw 'Replacement changed while copying; nothing installed.' }
            Scan-UpdateExecutable $newExe
            if ((Get-UpdateHash $newExe) -ne $expected) { throw 'Replacement changed during scanning; nothing installed.' }
            $entry.bytes = (Get-Item -LiteralPath $newExe).Length
            $entry.sha256 = $expected
            Write-UpdateJson $newManifest $manifest
            $receipt.manifest_hash = Get-UpdateHash $newManifest
            Write-UpdateJson $newReceipt $receipt
            Assert-UpdateIdle $Root
            $backupName = 'frontend-backup-' + (Get-Date -Format 'yyyyMMdd-HHmmss') + '-' + $token
            $backup = Join-Path $Root $backupName
            Assert-UpdatePath $backup
            [IO.Directory]::CreateDirectory($backup) | Out-Null
            $targets = @($exe,$manifestPath,$receiptPath)
            $journalEntries = @()
            for ($i = 0; $i -lt $targets.Count; $i++) {
                $name = [IO.Path]::GetFileName($targets[$i])
                $copy = Join-Path $backup $name
                Assert-UpdatePath $targets[$i]
                Assert-UpdatePath $copy
                [IO.File]::Copy($targets[$i], $copy, $false)
                $oldHash = Get-UpdateHash $targets[$i]
                if ((Get-UpdateHash $copy) -ne $oldHash) { throw 'Backup verification failed; nothing installed.' }
                $journalEntries += [ordered]@{ name=$name; old=$oldHash; new=(Get-UpdateHash $stages[$i]) }
            }
            $journal = [ordered]@{ root=$Root; backup=$backupName; files=$journalEntries }
            Write-UpdateJson (Join-Path $backup 'recovery.json') $journal
            # A crash while writing must leave only an ignored temporary file.
            # Publish the flushed, complete journal atomically before any replacement.
            Write-UpdateJson $journalStage $journal
            Assert-UpdatePath $journalStage
            Assert-UpdatePath $journalPath
            [IO.File]::Move($journalStage, $journalPath)
            $transactionStarted = $true
            # ReplaceFile needs write access: release the scan handle only at promotion.
            $payloadLock.Dispose()
            for ($i = 0; $i -lt $targets.Count; $i++) {
                if ((Get-UpdateHash $stages[$i]) -ne $journalEntries[$i].new) { throw 'Staged update changed before installation.' }
                Replace-UpdateFile $stages[$i] $targets[$i]
            }
            for ($i = 0; $i -lt $targets.Count; $i++) {
                if ((Get-UpdateHash $targets[$i]) -ne $journalEntries[$i].new) { throw 'Installed update verification failed.' }
            }
            Assert-UpdatePath $journalPath
            [IO.File]::Delete($journalPath)
            $transactionStarted = $false
        } finally { $payloadLock.Dispose() }
        Write-Host "Frontend updated. Games, settings, saves, cores, and drivers were preserved. Backup: $backup"
    } catch {
        $failure = $_
        if ($transactionStarted -and (Test-Path -LiteralPath $journalPath)) {
            try { Restore-PendingFrontendUpdate $Root }
            catch { throw "Update stopped: $($failure.Exception.Message). Recovery also stopped: $($_.Exception.Message). Keep all backup files and rerun this updater after fixing the cause." }
        }
        throw $failure
    } finally {
        try {
            foreach ($path in ($stages + @($journalStage))) {
                if (-not $path) { continue }
                Assert-UpdatePath $path
                if (Test-Path -LiteralPath $path) { [IO.File]::Delete($path) }
            }
        } finally { $lock.Dispose() }
    }
}

if ([string]::IsNullOrWhiteSpace($PackageRoot)) {
    $PackageRoot = Find-InstalledPackage $UpdateDirectory
}
Assert-UpdatePath $PackageRoot
Assert-UpdatePath $UpdateDirectory
Write-Host "Update target: $PackageRoot"
if ($CheckTarget) {
    $drive = New-Object IO.DriveInfo ([IO.Path]::GetPathRoot([IO.Path]::GetFullPath($PackageRoot)))
    if ($drive.DriveFormat -notin @('NTFS','ReFS')) { throw 'Atomic updates require NTFS or ReFS.' }
    Assert-UpdateIdle $PackageRoot $AllowLauncherProcessId
    return
}
if ($ConfirmTarget) {
    Write-Host 'Close MultiConsole and all emulators. No Bluetooth driver will be changed.'
    [void](Read-Host 'Press Enter to update this installation, or close this window to cancel')
}
Invoke-PortableFrontendUpdate $PackageRoot $UpdateDirectory
