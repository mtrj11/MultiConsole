$ErrorActionPreference = 'Stop'
& (Join-Path $PSScriptRoot 'dev-isolated.ps1') build -p multiconsole-desktop --release --locked
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
# The bootstrap must run even before the Visual C++ redistributable is installed.
& (Join-Path $PSScriptRoot 'dev-isolated.ps1') rustc -p multiconsole-setup --bin multiconsole-setup --release --locked '--' -C target-feature=+crt-static
exit $LASTEXITCODE
