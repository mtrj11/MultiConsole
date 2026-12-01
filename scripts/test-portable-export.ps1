$ErrorActionPreference = 'Stop'
$project = Split-Path -Parent $PSScriptRoot
$tokens=$null; $errors=$null
$ast = [Management.Automation.Language.Parser]::ParseFile((Join-Path $PSScriptRoot 'export-drive.ps1'),[ref]$tokens,[ref]$errors)
if ($errors.Count) { throw $errors[0] }
foreach ($name in @('Assert-NoReparsePath','Assert-PortableRuntimeConfig')) {
    $function = $ast.FindAll({param($n) $n -is [Management.Automation.Language.FunctionDefinitionAst]},$false) | Where-Object Name -eq $name
    Invoke-Expression $function.Extent.Text
}
$fixture = Join-Path $project ('local\transfer-tests\' + [Guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $fixture -Force | Out-Null
$xml = Join-Path $fixture 'settings.xml'
[IO.File]::WriteAllText($xml,'<mlc_path>C:\Users\other\saves</mlc_path>')
$rejected=$false
try { Assert-PortableRuntimeConfig $xml } catch { $rejected=$true }
if (-not $rejected) { throw 'External Cemu MLC path was accepted.' }
[IO.File]::WriteAllText($xml,'<mlc_path>\\server\saves</mlc_path>')
$rejected=$false
try { Assert-PortableRuntimeConfig $xml } catch { $rejected=$true }
if (-not $rejected) { throw 'UNC Cemu MLC path was accepted.' }
[IO.File]::WriteAllText($xml,'<!-- https://cemu.info/ --><mlc_path></mlc_path>')
Assert-PortableRuntimeConfig $xml
Assert-NoReparsePath (Join-Path $fixture 'new\folder')
$outside = Join-Path $fixture 'outside'
New-Item -ItemType Directory -Path $outside | Out-Null
$junction = Join-Path $fixture 'redirect'
New-Item -ItemType Junction -Path $junction -Target $outside | Out-Null
$rejected=$false
try { Assert-NoReparsePath (Join-Path $junction 'nested\game.iso') } catch { $rejected=$true }
if (-not $rejected) { throw 'Destination junction was accepted.' }
Write-Host 'PASS: external Cemu save paths and destination junctions are rejected; URLs and normal paths are accepted.'
