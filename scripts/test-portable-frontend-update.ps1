# Isolated fixtures; no installed games or executables are launched. Uses real Defender scans.
$ErrorActionPreference = 'Stop'
$tokens=$null; $parseErrors=$null
$ast = [Management.Automation.Language.Parser]::ParseFile((Join-Path $PSScriptRoot 'update-portable-frontend.ps1'),[ref]$tokens,[ref]$parseErrors)
if ($parseErrors.Count) { throw $parseErrors[0] }
foreach ($definition in $ast.FindAll({param($node) $node -is [Management.Automation.Language.FunctionDefinitionAst]},$false)) {
    . ([ScriptBlock]::Create($definition.Extent.Text))
}
$testRoot = Join-Path (Split-Path -Parent $PSScriptRoot) ('local\frontend-update-tests\' + [Guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $testRoot -Force | Out-Null
$utf8 = New-Object Text.UTF8Encoding($false)
function Assert-True($Condition, [string]$Message) { if (-not $Condition) { throw $Message } }
function New-Fixture([string]$Name) {
    $root = Join-Path $testRoot $Name
    $updates = Join-Path $testRoot ($Name + '-payload')
    foreach ($dir in @($root,$updates,(Join-Path $root 'local\active'),(Join-Path $root 'local\frontend'))) {
        New-Item -ItemType Directory -Path $dir -Force | Out-Null
    }
    $exe = Join-Path $root 'multiconsole-desktop.exe'
    [IO.File]::WriteAllText($exe,'old fixture frontend, never executable',$utf8)
    [IO.File]::WriteAllText((Join-Path $root 'local\active\precious-save.dat'),'new user progress and settings',$utf8)
    [IO.File]::WriteAllText((Join-Path $root 'local\frontend\snapshot.dat'),'frozen export',$utf8)
    $manifest = [ordered]@{ source_root='E:\Original'; created='fixture'; games=1; files=@(
        [ordered]@{path='multiconsole-desktop.exe';bytes=(Get-Item -LiteralPath $exe).Length;sha256=(Get-UpdateHash $exe)},
        [ordered]@{path='local/frontend/snapshot.dat';bytes=13;sha256=(Get-UpdateHash (Join-Path $root 'local\frontend\snapshot.dat'))}
    ) }
    Write-UpdateJson (Join-Path $root 'transfer-manifest.json') $manifest
    Write-UpdateJson (Join-Path $root 'installed.json') ([ordered]@{root=$root;manifest_hash=(Get-UpdateHash (Join-Path $root 'transfer-manifest.json'));games=1})
    [IO.File]::WriteAllText((Join-Path $updates 'multiconsole-desktop.exe'),'updated fixture frontend, never executable',$utf8)
    [IO.File]::WriteAllText((Join-Path $updates 'multiconsole-desktop.exe.sha256'),((Get-UpdateHash (Join-Path $updates 'multiconsole-desktop.exe')) + '  multiconsole-desktop.exe'),$utf8)
    @{ Root=$root; Updates=$updates; Before=(Get-Trio $root) }
}
function Get-Trio([string]$Root) {
    (@('multiconsole-desktop.exe','transfer-manifest.json','installed.json','local\active\precious-save.dat','local\frontend\snapshot.dat') | ForEach-Object { Get-UpdateHash (Join-Path $Root $_) }) -join ','
}
function Expect-Failure($Fixture, [string]$Pattern) {
    $message = ''
    try { Invoke-PortableFrontendUpdate $Fixture.Root $Fixture.Updates } catch { $message = $_.Exception.Message }
    Assert-True ($message -match $Pattern) "Expected rejection /$Pattern/, got '$message'"
}

$ok = New-Fixture 'success'
Invoke-PortableFrontendUpdate $ok.Root $ok.Updates
$manifest = Get-Content -LiteralPath (Join-Path $ok.Root 'transfer-manifest.json') -Raw | ConvertFrom-Json
foreach ($entry in $manifest.files) {
    $path = Join-Path $ok.Root $entry.path
    Assert-True ((Get-UpdateHash $path) -eq $entry.sha256 -and (Get-Item -LiteralPath $path).Length -eq $entry.bytes) 'Updated manifest verification failed.'
}
$receipt = Get-Content -LiteralPath (Join-Path $ok.Root 'installed.json') -Raw | ConvertFrom-Json
Assert-True ($receipt.manifest_hash -eq (Get-UpdateHash (Join-Path $ok.Root 'transfer-manifest.json'))) 'Receipt hash was not updated.'
Assert-True ([IO.File]::ReadAllText((Join-Path $ok.Root 'local\active\precious-save.dat')) -eq 'new user progress and settings') 'Active saves were changed.'
$after = Get-Trio $ok.Root
Invoke-PortableFrontendUpdate $ok.Root $ok.Updates
Assert-True ((Get-Trio $ok.Root) -eq $after) 'Repeat update changed files.'

$bad = New-Fixture 'bad-hash'
[IO.File]::WriteAllText((Join-Path $bad.Updates 'multiconsole-desktop.exe.sha256'),('0' * 64),$utf8)
Expect-Failure $bad 'SHA256 mismatch'
Assert-True ((Get-Trio $bad.Root) -eq $bad.Before) 'Bad payload changed the package.'

$originalReplace = (Get-Command Replace-UpdateFile).ScriptBlock
$script:replacementCount = 0
function Replace-UpdateFile([string]$Source, [string]$Destination) {
    $script:replacementCount++
    if ($script:replacementCount -eq 2) { throw 'Injected manifest replacement failure' }
    & $originalReplace $Source $Destination
}
$rollback = New-Fixture 'rollback'
Expect-Failure $rollback 'Injected manifest replacement failure'
Assert-True ((Get-Trio $rollback.Root) -eq $rollback.Before) 'Rollback did not restore the exact original trio.'
Assert-True (-not (Test-Path -LiteralPath (Join-Path $rollback.Root 'frontend-update.pending.json'))) 'Successful rollback retained a pending journal.'

# Simulate a locked drive during rollback, then retry recovery after it clears.
$script:replacementCount = 0
function Replace-UpdateFile([string]$Source, [string]$Destination) {
    $script:replacementCount++
    if ($script:replacementCount -in @(2,3)) { throw 'Injected replacement and recovery failure' }
    & $originalReplace $Source $Destination
}
$recover = New-Fixture 'recover'
Expect-Failure $recover 'Recovery also stopped'
Assert-True (Test-Path -LiteralPath (Join-Path $recover.Root 'frontend-update.pending.json')) 'Recovery journal was lost.'
Set-Item -Path Function:\Replace-UpdateFile -Value $originalReplace
Restore-PendingFrontendUpdate $recover.Root
Assert-True ((Get-Trio $recover.Root) -eq $recover.Before) 'Rerun recovery failed to restore original files.'

# Interrupt a partial journal write before it can be published, then retry.
$prepublication = New-Fixture 'prepublication'
$originalWrite = (Get-Command Write-UpdateJson).ScriptBlock
function Write-UpdateJson([string]$Path, $Value) {
    if ($Path.EndsWith('.journal')) {
        [IO.File]::WriteAllText($Path,'{"root":',$utf8)
        throw 'Injected partial journal write failure'
    }
    & $originalWrite $Path $Value
}
Expect-Failure $prepublication 'Injected partial journal write failure'
Assert-True ((Get-Trio $prepublication.Root) -eq $prepublication.Before) 'Prepublication interruption changed package files.'
Assert-True (-not (Test-Path -LiteralPath (Join-Path $prepublication.Root 'frontend-update.pending.json'))) 'A partial pending journal was published.'
Set-Item -Path Function:\Write-UpdateJson -Value $originalWrite
# A hard interruption can leave the temporary sibling; it must not block recovery.
$abandonedJournal = Join-Path $prepublication.Root ('.frontend-update-' + [Guid]::NewGuid().ToString('N') + '.journal')
[IO.File]::WriteAllText($abandonedJournal,'{"root":',$utf8)
Invoke-PortableFrontendUpdate $prepublication.Root $prepublication.Updates
Assert-True ((Get-UpdateHash (Join-Path $prepublication.Root 'multiconsole-desktop.exe')) -eq (Get-UpdateHash (Join-Path $prepublication.Updates 'multiconsole-desktop.exe'))) 'Retry after a partial journal did not install the update.'
Assert-True (-not (Test-Path -LiteralPath (Join-Path $prepublication.Root 'frontend-update.pending.json'))) 'Retry left a pending journal.'

# Fault injection is confined to this harness; the shipped updater has no scan bypass.
$originalScan = (Get-Command Scan-UpdateExecutable).ScriptBlock
function Scan-UpdateExecutable([string]$Path) { throw 'Injected Defender rejection' }
$denied = New-Fixture 'scan-denied'
Expect-Failure $denied 'Injected Defender rejection'
Assert-True ((Get-Trio $denied.Root) -eq $denied.Before) 'Rejected scan changed files.'
Set-Item -Path Function:\Scan-UpdateExecutable -Value $originalScan

$moved = New-Fixture 'wrong-root'
$receiptPath = Join-Path $moved.Root 'installed.json'
$receipt = Get-Content -LiteralPath $receiptPath -Raw | ConvertFrom-Json
$receipt.root = 'Z:\Elsewhere'
[IO.File]::WriteAllText($receiptPath,($receipt | ConvertTo-Json),$utf8)
$moved.Before = Get-Trio $moved.Root
Expect-Failure $moved 'initialized at'
Assert-True ((Get-Trio $moved.Root) -eq $moved.Before) 'Wrong-location package changed.'

# The standard Windows compatibility junction is inspected only, never mutated.
$junction = Join-Path $env:SystemDrive 'Documents and Settings'
$rejected = $false
try { Assert-UpdatePath (Join-Path $junction 'installed.json') } catch { $rejected = $_.Exception.Message -match 'links or junctions' }
Assert-True $rejected 'Junction target was accepted.'
function Get-Process { [pscustomobject]@{ ProcessName='Dolphin'; Path='C:\fixture\Dolphin.exe' } }
$rejected = $false
try { Assert-UpdateIdle $ok.Root } catch { $rejected = $_.Exception.Message -match 'Close Dolphin' }
Remove-Item Function:\Get-Process
Assert-True $rejected 'Running emulator was accepted.'

# Exercise the shipped -File entry point, not just extracted functions. Windows
# PowerShell evaluates script parameter defaults differently in this path.
$entryFixture = New-Fixture 'entry point with spaces'
$nested = Join-Path $entryFixture.Root 'MultiConsole-Passthrough-Update\PassthroughUpdate'
New-Item -ItemType Directory -Force -Path $nested | Out-Null
foreach ($name in @('update-portable-frontend.ps1','Install-Update.cmd')) {
    Copy-Item -LiteralPath (Join-Path $PSScriptRoot $name) -Destination $nested
}
Copy-Item -LiteralPath (Join-Path $entryFixture.Updates 'multiconsole-desktop.exe'),(Join-Path $entryFixture.Updates 'multiconsole-desktop.exe.sha256') -Destination $nested
$launcher = Join-Path $nested 'Install-Update.cmd'
$targetOutput = (& $launcher --check | Out-String)
Assert-True ($LASTEXITCODE -eq 0 -and $targetOutput.Contains($entryFixture.Root)) 'CMD launcher did not resolve nested installation.'
Assert-True ((Get-Trio $entryFixture.Root) -eq $entryFixture.Before) 'Check-only launcher changed the installation.'
$shell = Join-Path $env:SystemRoot 'System32\WindowsPowerShell\v1.0\powershell.exe'
& $shell -NoProfile -ExecutionPolicy Bypass -File (Join-Path $nested 'update-portable-frontend.ps1')
Assert-True ($LASTEXITCODE -eq 0) 'Actual Windows PowerShell -File update failed.'
Assert-True ((Get-UpdateHash (Join-Path $entryFixture.Root 'multiconsole-desktop.exe')) -eq (Get-UpdateHash (Join-Path $nested 'multiconsole-desktop.exe'))) 'Entry point did not install payload.'
Assert-True ([IO.File]::ReadAllText((Join-Path $entryFixture.Root 'local\active\precious-save.dat')) -eq 'new user progress and settings') 'Entry point changed saves.'
$rejected = $false
try { Find-InstalledPackage $entryFixture.Updates } catch { $rejected = $_.Exception.Message -match 'No initialized MultiConsole' }
Assert-True $rejected 'Unrelated extraction folder was accepted.'
Write-Host 'PASS: actual CMD launcher, nested extraction with spaces, Windows PowerShell -File update, and unrelated-folder rejection.'
Write-Host "PASS: real Defender scans, hash/manifest/receipt update, repeat update, saves preserved, bad hash, rollback, recovery retry, partial-journal retry, scan rejection, moved package, junction rejection, and running-emulator guard. Fixtures retained: $testRoot"
