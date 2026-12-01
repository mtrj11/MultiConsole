# Installs official Rust in .tools only; does not change the user's PATH or registry.
$ErrorActionPreference = 'Stop'
$projectRoot = Split-Path -Parent $PSScriptRoot
$toolsRoot = Join-Path $projectRoot '.tools'
New-Item -ItemType Directory -Force -Path $toolsRoot | Out-Null
$installer = Join-Path $toolsRoot 'rustup-init.exe'
Invoke-WebRequest -Uri 'https://static.rust-lang.org/rustup/dist/x86_64-pc-windows-msvc/rustup-init.exe' -OutFile $installer
$previousCargo = $env:CARGO_HOME
$previousRustup = $env:RUSTUP_HOME
try {
    $env:CARGO_HOME = Join-Path $toolsRoot 'cargo'
    $env:RUSTUP_HOME = Join-Path $toolsRoot 'rustup'
    & $installer -y --no-modify-path --profile minimal --component rustfmt --component clippy --default-host x86_64-pc-windows-msvc --default-toolchain stable-x86_64-pc-windows-msvc
    if ($LASTEXITCODE -ne 0) { throw 'Rust installation failed.' }
} finally {
    $env:CARGO_HOME = $previousCargo
    $env:RUSTUP_HOME = $previousRustup
}
Write-Host "Rust installed locally. Run: .\scripts\dev.ps1 run '--' demo"
