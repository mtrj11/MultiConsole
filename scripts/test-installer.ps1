# Offline regression checks against the actual extraction function.
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$tokens = $null
$errors = $null
$ast = [Management.Automation.Language.Parser]::ParseFile((Join-Path $PSScriptRoot 'setup-consoles.ps1'), [ref]$tokens, [ref]$errors)
if ($errors.Count) { throw $errors[0] }
$definition = $ast.Find({param($node) $node -is [Management.Automation.Language.FunctionDefinitionAst] -and $node.Name -eq 'Expand-MissingFiles'}, $true)
. ([ScriptBlock]::Create($definition.Extent.Text))
Add-Type -AssemblyName System.IO.Compression.FileSystem
$fixture = Join-Path $root ('local/installer-tests/' + [guid]::NewGuid().ToString('N'))
$destination = Join-Path $fixture 'installed'
New-Item -ItemType Directory -Path $destination -Force | Out-Null
$archive = Join-Path $fixture 'fixture.zip'
$zip = [IO.Compression.ZipFile]::Open($archive, [IO.Compression.ZipArchiveMode]::Create)
foreach ($name in @('package/runtime.exe', 'package/preferences.cfg')) {
    $entry = $zip.CreateEntry($name)
    $writer = [IO.StreamWriter]::new($entry.Open())
    $writer.Write('complete archive bytes')
    $writer.Dispose()
}
$zip.Dispose()
# Simulate an interrupted extraction alongside a user-customized file.
[IO.File]::WriteAllText((Join-Path $destination 'runtime.exe.partial'), 'incomplete')
[IO.File]::WriteAllText((Join-Path $destination 'preferences.cfg'), 'custom settings')
Expand-MissingFiles $archive $destination 'package/'
Expand-MissingFiles $archive $destination 'package/'
if ([IO.File]::ReadAllText((Join-Path $destination 'runtime.exe')) -ne 'complete archive bytes') { throw 'Partial extraction did not recover.' }
if ([IO.File]::ReadAllText((Join-Path $destination 'preferences.cfg')) -ne 'custom settings') { throw 'Existing preferences were replaced.' }
if (Test-Path -LiteralPath (Join-Path $destination 'runtime.exe.partial')) { throw 'Staging was not promoted.' }
$unsafeArchive = Join-Path $fixture 'unsafe.zip'
$zip = [IO.Compression.ZipFile]::Open($unsafeArchive, [IO.Compression.ZipArchiveMode]::Create)
$null = $zip.CreateEntry('package/../../escape.txt')
$zip.Dispose()
$rejected = $false
try { Expand-MissingFiles $unsafeArchive $destination 'package/' } catch { $rejected = $_.Exception.Message -eq 'Unsafe archive path.' }
if (!$rejected) { throw 'Traversal was not rejected.' }
Write-Host 'PASS: interrupted extraction recovery, repeat install, preserved preferences, and traversal rejection.'
