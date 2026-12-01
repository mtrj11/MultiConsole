$ErrorActionPreference = 'Stop'
$projectRoot = Split-Path -Parent $PSScriptRoot
$release = Join-Path $projectRoot 'target\release\multiconsole-desktop.exe'
$debug = Join-Path $projectRoot 'target\debug\multiconsole-desktop.exe'
$executable = if (Test-Path -LiteralPath $release) { $release } elseif (Test-Path -LiteralPath $debug) { $debug } else {
    throw "Desktop app is not built. Run: .\scripts\dev.ps1 build --release --workspace"
}
Start-Process -FilePath $executable -WorkingDirectory $projectRoot -WindowStyle Hidden
