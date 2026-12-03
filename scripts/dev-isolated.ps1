# Builds and runs development code without replacing the working executable or data.
$CargoArgs = $args
$ErrorActionPreference = 'Stop'
$project = [IO.Path]::GetFullPath((Split-Path -Parent $PSScriptRoot))
$development = Join-Path $project 'local/development-v1'
$oldTarget = $env:CARGO_TARGET_DIR
$oldHome = $env:MULTICONSOLE_HOME
$oldDevelopment = $env:MULTICONSOLE_DEVELOPMENT
try {
    New-Item -ItemType Directory -Force -Path $development | Out-Null
    $env:CARGO_TARGET_DIR = Join-Path $development 'target'
    $env:MULTICONSOLE_HOME = Join-Path $development 'data/frontend'
    $env:MULTICONSOLE_DEVELOPMENT = '1'
    & (Join-Path $PSScriptRoot 'dev.ps1') @CargoArgs
    exit $LASTEXITCODE
} finally {
    $env:CARGO_TARGET_DIR = $oldTarget
    $env:MULTICONSOLE_HOME = $oldHome
    $env:MULTICONSOLE_DEVELOPMENT = $oldDevelopment
}
