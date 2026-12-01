# Isolated restart decisions. Fixture executables are text and never run.
$ErrorActionPreference='Stop'
$base=Join-Path (Split-Path -Parent $PSScriptRoot) ('local/update-restart-tests/'+[Guid]::NewGuid().ToString('N'))
$utf8=New-Object Text.UTF8Encoding($false)
foreach ($case in @('success','safe-failure','pending-recovery','changed-launcher')) {
    $root=Join-Path $base $case
    $stage=Join-Path $root 'payload'
    New-Item -ItemType Directory -Path $stage -Force | Out-Null
    $files=@()
    foreach ($name in @('multiconsole-desktop.exe','Launch.exe')) {
        $file=Join-Path $root $name
        [IO.File]::WriteAllText($file,'fixture only',$utf8)
        $files+=@{path=$name;bytes=(Get-Item -LiteralPath $file).Length;sha256=(Get-FileHash -LiteralPath $file).Hash.ToLowerInvariant()}
    }
    $manifest=Join-Path $root 'transfer-manifest.json'
    [IO.File]::WriteAllText($manifest,(@{files=$files}|ConvertTo-Json -Depth 10),$utf8)
    [IO.File]::WriteAllText((Join-Path $root 'installed.json'),(@{root=$root;manifest_hash=(Get-FileHash -LiteralPath $manifest).Hash.ToLowerInvariant()}|ConvertTo-Json),$utf8)
    Copy-Item -LiteralPath (Join-Path $PSScriptRoot 'install-and-restart.ps1') -Destination $stage
    $mock = switch ($case) {
        'success' { 'param($PackageRoot,$UpdateDirectory)' }
        'safe-failure' { 'param($PackageRoot,$UpdateDirectory); throw "Fixture update failed without replacing files"' }
        'pending-recovery' { 'param($PackageRoot,$UpdateDirectory); [IO.File]::WriteAllText((Join-Path $PackageRoot "frontend-update.pending.json"),"pending"); throw "Fixture rollback failed"' }
        'changed-launcher' { 'param($PackageRoot,$UpdateDirectory); [IO.File]::WriteAllText((Join-Path $PackageRoot "Launch.exe"),"changed")' }
    }
    [IO.File]::WriteAllText((Join-Path $stage 'update-portable-frontend.ps1'),$mock,$utf8)
    & (Join-Path $stage 'install-and-restart.ps1') -PackageRoot $root -LibraryHome (Join-Path $root 'local/active') -LauncherProcessId 2147483647 -NoRestart
    $result=Get-Content -LiteralPath (Join-Path $root 'frontend-update-result.json') -Raw | ConvertFrom-Json
    $expected=$case -in @('success','safe-failure')
    if ($result.restart_safe -ne $expected) {throw "Unsafe restart decision: $case"}
    if ($result.ok -ne ($case -eq 'success')) {throw "Wrong update result: $case"}
    Write-Output "PASS: $case, restart_safe=$($result.restart_safe)"
}
