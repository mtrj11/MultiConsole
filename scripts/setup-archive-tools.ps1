# Portable decoder only. Does not install software or change system associations.
$ErrorActionPreference = 'Stop'
$projectRoot = Split-Path -Parent $PSScriptRoot
$download = Join-Path $projectRoot 'local\downloads\7z2606-x64.exe'
$runtime = Join-Path $projectRoot 'local\runtime\7zip'
$expectedInstaller = '9B697F65ECC2D9B0152F5EE96D72DDE522A7827690349D9307935DACF40F42EC'
$expectedFiles = @{
    '7z.exe' = 'DC0493429FE28136FCB177A0E77C9875CBB3B0BFF5F2F8EEBA4DF302E98CEF76'
    '7z.dll' = '500DB9EB17F3C21B729BA41DD02ECFE1823DA05028C7E4BA129084CC74CC364E'
}
$platformRoot = Join-Path $env:ProgramData 'Microsoft\Windows Defender\Platform'
$platform = Get-ChildItem -LiteralPath $platformRoot -Directory -ErrorAction SilentlyContinue |
    Where-Object { $_.Name -match '^\d+\.\d+\.\d+\.\d+-\d+$' } |
    Sort-Object { [version]($_.Name.Split('-')[0]) } -Descending | Select-Object -First 1
$scanner = if ($platform) { Join-Path $platform.FullName 'MpCmdRun.exe' } else { Join-Path $env:ProgramFiles 'Windows Defender\MpCmdRun.exe' }
if (-not (Test-Path -LiteralPath $scanner)) { throw 'Windows Defender is required before installing the archive decoder.' }
function Assert-Clean([string]$ScanPath) {
    & $scanner -Scan -ScanType 3 -File $ScanPath -DisableRemediation
    if ($LASTEXITCODE -ne 0) { throw "Defender did not approve $ScanPath; setup stopped." }
}
New-Item -ItemType Directory -Force -Path (Split-Path -Parent $download), $runtime | Out-Null
if (-not (Test-Path -LiteralPath $download) -or (Get-FileHash -LiteralPath $download -Algorithm SHA256).Hash -ne $expectedInstaller) {
    $partial = $download + '.' + [guid]::NewGuid().ToString('N') + '.partial'
    try {
        Invoke-WebRequest -Uri 'https://github.com/ip7z/7zip/releases/download/26.06/7z2606-x64.exe' -OutFile $partial
        if ((Get-FileHash -LiteralPath $partial -Algorithm SHA256).Hash -ne $expectedInstaller) { throw 'Downloaded 7-Zip installer checksum mismatch.' }
        Assert-Clean $partial
        Move-Item -LiteralPath $partial -Destination $download -Force
    } finally {
        if (Test-Path -LiteralPath $partial) { Remove-Item -LiteralPath $partial -Force }
    }
}
if ((Get-FileHash -LiteralPath $download -Algorithm SHA256).Hash -ne $expectedInstaller) { throw '7-Zip installer checksum mismatch.' }
Assert-Clean $download
# The pinned, scanned installer is read as an archive; it is never executed.
$temporary = Join-Path $projectRoot ('local\archive-runtime-stage-' + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $temporary | Out-Null
try {
    & (Join-Path $env:SystemRoot 'System32\tar.exe') -xf $download -C $temporary '7z.exe' '7z.dll' 'License.txt' 'History.txt'
    if ($LASTEXITCODE -ne 0) { throw 'Windows tar could not unpack the pinned runtime.' }
    foreach ($name in $expectedFiles.Keys) {
        if ((Get-FileHash -LiteralPath (Join-Path $temporary $name) -Algorithm SHA256).Hash -ne $expectedFiles[$name]) { throw "Decoder checksum mismatch: $name" }
    }
    Assert-Clean $temporary
    foreach ($name in @('7z.exe','7z.dll','License.txt','History.txt')) {
        Copy-Item -LiteralPath (Join-Path $temporary $name) -Destination (Join-Path $runtime $name)
    }
} finally {
    $resolvedStage = [IO.Path]::GetFullPath($temporary)
    $allowedParent = [IO.Path]::GetFullPath((Join-Path $projectRoot 'local')) + [IO.Path]::DirectorySeparatorChar
    if (-not $resolvedStage.StartsWith($allowedParent, [StringComparison]::OrdinalIgnoreCase)) { throw 'Refusing cleanup outside the workspace local folder.' }
    if (Test-Path -LiteralPath $resolvedStage) { Remove-Item -LiteralPath $resolvedStage -Recurse -Force }
}
Write-Output '7-Zip 26.06 archive runtime is ready. ZIP, 7z and RAR use the scanned import flow.'
