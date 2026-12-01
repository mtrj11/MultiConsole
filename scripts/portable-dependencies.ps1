param([Parameter(Mandatory=$true)][string]$PackageRoot, [switch]$ScanPackage)
# Embedded in the static-CRT Rust Setup.exe. Compatible with Windows PowerShell 5.1.
$ErrorActionPreference = 'Stop'
try {
    if (-not [Environment]::Is64BitOperatingSystem) { throw 'Windows 10/11 x64 is required.' }
    $drive = New-Object System.IO.DriveInfo ([IO.Path]::GetPathRoot($PackageRoot))
    if ($drive.DriveFormat -notin @('NTFS','ReFS')) { throw 'This app needs an NTFS or ReFS drive for scanned game imports. No drive was formatted.' }
    $requiredSpace = 1GB
    $manifestPath = Join-Path $PackageRoot 'transfer-manifest.json'
    if ($ScanPackage -and (Test-Path -LiteralPath $manifestPath)) {
        $snapshot = Get-Content -LiteralPath $manifestPath -Raw | ConvertFrom-Json
        $stateBytes = ($snapshot.files | Where-Object { $_.path.StartsWith('local/frontend/') } | Measure-Object -Property bytes -Sum).Sum
        $requiredSpace = [Math]::Max($requiredSpace, [double]$stateBytes + 512MB)
    }
    if ($drive.AvailableFreeSpace -lt $requiredSpace) { throw ('Setup needs at least {0:N1} GB of free space, plus room for games and saves.' -f ($requiredSpace / 1GB)) }
    $platform = Get-ChildItem -LiteralPath "$env:ProgramData\Microsoft\Windows Defender\Platform" -Directory -ErrorAction SilentlyContinue |
        Where-Object { $_.Name -match '^\d' } | Sort-Object { [version]($_.Name.Split('-')[0]) } -Descending | Select-Object -First 1
    $scanner = if ($platform) { Join-Path $platform.FullName 'MpCmdRun.exe' } else { Join-Path $env:ProgramFiles 'Windows Defender\MpCmdRun.exe' }
    function Scan-File([string]$Path) {
        if (-not (Test-Path -LiteralPath $scanner)) { throw 'Microsoft Defender is unavailable. Enable Defender and rerun Setup; nothing will be executed without a successful scan.' }
        & $scanner -Scan -ScanType 3 -File $Path -DisableRemediation
        if ($LASTEXITCODE -ne 0) { throw "Defender did not pass (exit $LASTEXITCODE): $Path" }
    }
    if ($ScanPackage) { Write-Host 'Scanning the full package with Microsoft Defender. This can take several minutes.'; Scan-File $PackageRoot }
    $runtime = Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\VisualStudio\14.0\VC\Runtimes\x64' -ErrorAction SilentlyContinue
    if (-not $runtime -or $runtime.Installed -ne 1 -or [version]($runtime.Version.TrimStart('v')) -lt [version]'14.50.0.0') {
        Write-Host 'Downloading the Microsoft Visual C++ x64 runtime from Microsoft. Windows may request administrator approval.'
        [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
        $downloadDir = Join-Path ([IO.Path]::GetTempPath()) ('MultiConsole-runtime-' + [Guid]::NewGuid().ToString('N'))
        New-Item -ItemType Directory -Path $downloadDir | Out-Null
        $installer = Join-Path $downloadDir 'vc_redist.x64.exe'
        Invoke-WebRequest -UseBasicParsing -Uri 'https://aka.ms/vc14/vc_redist.x64.exe' -OutFile $installer
        $signature = Get-AuthenticodeSignature -LiteralPath $installer
        if ($signature.Status -ne 'Valid' -or $signature.SignerCertificate.Subject -notmatch '(^|,\s*)O=Microsoft Corporation(,|$)') { throw 'The downloaded runtime does not have a valid Microsoft signature.' }
        Scan-File $installer
        $process = Start-Process -FilePath $installer -ArgumentList '/install','/passive','/norestart' -Verb RunAs -WindowStyle Hidden -Wait -PassThru
        if ($process.ExitCode -notin @(0,3010,1638)) { throw "Microsoft runtime installer returned $($process.ExitCode). Download retained at $installer" }
        $runtime = Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\VisualStudio\14.0\VC\Runtimes\x64' -ErrorAction Stop
        if ($runtime.Installed -ne 1 -or [version]($runtime.Version.TrimStart('v')) -lt [version]'14.50.0.0') { throw 'The required Microsoft runtime was not installed.' }
        if ($process.ExitCode -eq 3010) { Write-Host 'Windows requires a restart to finish installing the runtime. Restart, then run Setup again.'; exit 1 }
    }
    Write-Host 'Windows runtime check passed. No Rust or Visual Studio installation is needed.'
    $video = @(Get-CimInstance Win32_VideoController)
    $video | ForEach-Object { Write-Host ('Graphics: {0}, driver {1}' -f $_.Name,$_.DriverVersion) }
    $amdNeedsDriver = @($video | Where-Object {
        $_.PNPDeviceID -match 'VEN_1002' -and
        ($_.Name -match 'Microsoft Basic' -or -not $_.DriverVersion -or $_.ConfigManagerErrorCode -ne 0)
    }).Count -gt 0
    if ($amdNeedsDriver) {
        Write-Host 'An AMD graphics driver is missing or not working. Complete the official AMD installer, then return here.'
        [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
        $supportUrl = 'https://www.amd.com/en/support/download/drivers.html'
        $support = Invoke-WebRequest -UseBasicParsing -Uri $supportUrl
        $link = [regex]::Match($support.Content, 'https://drivers\.amd\.com/drivers/installer/[^"<>\s]+minimalsetup[^"<>\s]+\.exe')
        if (-not $link.Success) { throw "AMD changed its download link. Get the Auto-Detect tool from $supportUrl, then rerun Setup." }
        $amdDir = Join-Path ([IO.Path]::GetTempPath()) ('MultiConsole-AMD-' + [Guid]::NewGuid().ToString('N'))
        New-Item -ItemType Directory -Path $amdDir | Out-Null
        $amdInstaller = Join-Path $amdDir 'AMD-Driver-Setup.exe'
        Invoke-WebRequest -UseBasicParsing -Uri $link.Value -Headers @{ Referer = $supportUrl } -OutFile $amdInstaller
        $signature = Get-AuthenticodeSignature -LiteralPath $amdInstaller
        if ($signature.Status -ne 'Valid' -or $signature.SignerCertificate.Subject -notmatch 'O="?Advanced Micro Devices(?:,? Inc\.?)?"?(?:,|$)') { throw 'The AMD installer does not have a valid AMD publisher signature.' }
        Scan-File $amdInstaller
        # This is an interactive vendor installer the user must see and control.
        $amdProcess = Start-Process -FilePath $amdInstaller -Verb RunAs -Wait -PassThru
        if ($amdProcess.ExitCode -notin @(0,3010)) { throw "AMD installer returned $($amdProcess.ExitCode). Complete its driver installation and rerun Setup." }
        if ($amdProcess.ExitCode -eq 3010) { Write-Host 'AMD requires a Windows restart. Restart, then run Setup again before playing.'; exit 1 }
        Write-Host 'If AMD requested a restart, restart Windows and rerun Setup before playing.'
    }
    $video = @(Get-CimInstance Win32_VideoController)
    if (-not @($video | Where-Object { $_.Name -notmatch 'Microsoft Basic|Remote Display' -and $_.DriverVersion -and $_.ConfigManagerErrorCode -eq 0 }).Count) {
        throw 'No working vendor graphics driver was detected. Install the GPU manufacturer driver and rerun Setup.'
    }
    Write-Host 'Graphics check passed. Use your GPU manufacturer app for driver updates. Graphics presets are in MultiConsole Settings.'
    exit 0
} catch { Write-Error $_ -ErrorAction Continue; exit 1 }
