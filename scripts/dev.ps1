# Uses the project-local toolchain if present, otherwise an existing system Cargo.
# Quote the separator ('--') when invoking this script; PowerShell strips a bare --.
$CargoArgs = $args
$ErrorActionPreference = 'Stop'
$projectRoot = Split-Path -Parent $PSScriptRoot
$localCargo = Join-Path $projectRoot '.tools\cargo\bin\cargo.exe'
$previousPath = $env:PATH
$previousCargo = $env:CARGO_HOME
$previousRustup = $env:RUSTUP_HOME
$previousTemp = $env:TEMP
$previousTmp = $env:TMP
Push-Location $projectRoot
try {
    if (Test-Path -LiteralPath $localCargo) {
        $env:CARGO_HOME = Join-Path $projectRoot '.tools\cargo'
        $env:RUSTUP_HOME = Join-Path $projectRoot '.tools\rustup'
        $env:PATH = "$(Split-Path -Parent $localCargo);$env:PATH"
        $buildTemp = Join-Path $projectRoot '.tools\tmp'
        New-Item -ItemType Directory -Force -Path $buildTemp | Out-Null
        $env:TEMP = $buildTemp
        $env:TMP = $buildTemp
        & $localCargo @CargoArgs
    } else {
        & cargo @CargoArgs
    }
    $result = $LASTEXITCODE
} finally {
    Pop-Location
    $env:PATH = $previousPath
    $env:CARGO_HOME = $previousCargo
    $env:RUSTUP_HOME = $previousRustup
    $env:TEMP = $previousTemp
    $env:TMP = $previousTmp
}
exit $result
