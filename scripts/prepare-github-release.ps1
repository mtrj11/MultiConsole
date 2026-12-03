param([string]$OutputDirectory, [string]$BuildDirectory)
$ErrorActionPreference='Stop'
$project=Split-Path -Parent $PSScriptRoot
$cargo=Get-Content -LiteralPath (Join-Path $project 'Cargo.toml') -Raw
if ($cargo -notmatch '(?m)^version = "(?<version>[0-9]+\.[0-9]+\.[0-9]+)"') {throw 'Set a numeric workspace release version first.'}
$version=$Matches.version
if (-not $OutputDirectory) {$OutputDirectory=Join-Path $project ('dist/github-v'+$version)}
if (Test-Path -LiteralPath $OutputDirectory) {throw 'Choose a fresh release directory.'}
New-Item -ItemType Directory -Path $OutputDirectory -Force | Out-Null
if (-not $BuildDirectory) { $BuildDirectory=Join-Path $project 'local/development-v1/target/release' }
$exe=Join-Path ([IO.Path]::GetFullPath($BuildDirectory)) 'multiconsole-desktop.exe'
if (-not (Test-Path -LiteralPath $exe -PathType Leaf)) { throw 'Build the release executable with scripts/build-transfer.ps1 first.' }
Copy-Item -LiteralPath $exe -Destination $OutputDirectory
$hash=(Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash.ToLowerInvariant()
$utf8=New-Object Text.UTF8Encoding($false)
[IO.File]::WriteAllText((Join-Path $OutputDirectory 'multiconsole-desktop.exe.sha256'),$hash,$utf8)
$spec=@{schema=1;version=$version;runtime_sha256=(Get-Content -LiteralPath (Join-Path $project 'resources/game-only-package.sha256') -Raw).Trim()}
[IO.File]::WriteAllText((Join-Path $OutputDirectory 'multiconsole-update.json'),($spec|ConvertTo-Json),$utf8)
$manual=Join-Path $OutputDirectory 'Update'
New-Item -ItemType Directory -Path $manual | Out-Null
foreach ($name in @('multiconsole-desktop.exe','multiconsole-desktop.exe.sha256')) {Copy-Item -LiteralPath (Join-Path $OutputDirectory $name) -Destination $manual}
foreach ($name in @('Install-Update.cmd','update-portable-frontend.ps1')) {Copy-Item -LiteralPath (Join-Path $PSScriptRoot $name) -Destination $manual}
[IO.File]::WriteAllText((Join-Path $manual 'READ ME.txt'),"Close MultiConsole and all games. Extract this Update folder inside your existing MultiConsole folder, beside Launch.exe. Run Install-Update.cmd. Keep the backup until you have tested the update. Future updates are in Settings > Check for updates.",$utf8)
Compress-Archive -LiteralPath $manual -DestinationPath (Join-Path $OutputDirectory ('MultiConsole-Update-v'+$version+'.zip'))
Write-Output "Release files prepared in $OutputDirectory. Scan and validate before publishing."
