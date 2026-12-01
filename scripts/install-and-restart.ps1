param([Parameter(Mandatory=$true)][string]$PackageRoot,
      [Parameter(Mandatory=$true)][int]$LauncherProcessId,
      [Parameter(Mandatory=$true)][string]$LibraryHome,
      [switch]$NoRestart)
$ErrorActionPreference = 'Stop'
$result = [ordered]@{ ok=$false; restart_safe=$false; message='Update did not finish.' }
$log = Join-Path $PSScriptRoot 'install.log'
try {
    $launcher = Get-Process -Id $LauncherProcessId -ErrorAction SilentlyContinue
    if ($launcher -and -not $launcher.WaitForExit(60000)) { throw 'The launcher did not close. Close it and retry the update.' }
    & (Join-Path $PSScriptRoot 'update-portable-frontend.ps1') -PackageRoot $PackageRoot -UpdateDirectory $PSScriptRoot *>&1 | Out-File -LiteralPath $log -Encoding utf8
    $result.ok=$true
    $result.message='Update installed.'
} catch {
    $result.message='Update failed: '+$_.Exception.Message+' Log: '+$log
} finally {
    try {
        if (Test-Path -LiteralPath (Join-Path $PackageRoot 'frontend-update.pending.json')) { throw 'Recovery is incomplete. Keep the backup files and rerun the updater.' }
        $manifestPath=Join-Path $PackageRoot 'transfer-manifest.json'
        $receipt=Get-Content -LiteralPath (Join-Path $PackageRoot 'installed.json') -Raw | ConvertFrom-Json
        if (-not [string]::Equals($receipt.root, [IO.Path]::GetFullPath($PackageRoot), [StringComparison]::OrdinalIgnoreCase)) {throw 'Installation location changed.'}
        if ($receipt.manifest_hash -ine (Get-FileHash -LiteralPath $manifestPath -Algorithm SHA256).Hash) {throw 'Manifest verification failed.'}
        $manifest=Get-Content -LiteralPath $manifestPath -Raw | ConvertFrom-Json
        foreach ($name in @('multiconsole-desktop.exe','Launch.exe')) {
            $entries=@($manifest.files | Where-Object {$_.path -ceq $name})
            $path=Join-Path $PackageRoot $name
            if ($entries.Count -ne 1 -or $entries[0].sha256 -ine (Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash -or $entries[0].bytes -ne (Get-Item -LiteralPath $path).Length) {throw "Restart verification failed: $name"}
        }
        $result.restart_safe=$true
    } catch {
        $result.ok=$false
        $result.message+=' Restart blocked: '+$_.Exception.Message
    }
    $encoding=New-Object Text.UTF8Encoding($false)
    Add-Content -LiteralPath $log -Value $result.message
    [IO.File]::WriteAllText((Join-Path $PackageRoot 'frontend-update-result.json'),($result|ConvertTo-Json),$encoding)
}
# Reopen the current installation after success or rollback. The existing
# updater preserves games, saves and settings, and refuses active emulators.
if (-not $NoRestart -and $result.restart_safe -and -not (Get-Process -Id $LauncherProcessId -ErrorAction SilentlyContinue)) {
    $env:MULTICONSOLE_HOME=$LibraryHome
    Start-Process -FilePath (Join-Path $PackageRoot 'Launch.exe') -WorkingDirectory $PackageRoot -WindowStyle Hidden
}
if (-not $NoRestart -and -not $result.restart_safe) {
    # This is an interactive recovery report, not a background helper window.
    Start-Process -FilePath (Join-Path $env:SystemRoot 'System32/notepad.exe') -ArgumentList ('"'+$log+'"')
}
