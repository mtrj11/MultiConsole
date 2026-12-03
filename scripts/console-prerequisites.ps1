param([Parameter(Mandatory=$true)][string]$DownloadFolder, [switch]$CheckOnly)
$ErrorActionPreference = 'Stop'
try {
    function Runtime-Ready {
        $runtime = Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\VisualStudio\14.0\VC\Runtimes\x64' -ErrorAction SilentlyContinue
        return ($runtime -and $runtime.Installed -eq 1 -and [version]($runtime.Version.TrimStart('v')) -ge [version]'14.50.0.0')
    }
    if (Runtime-Ready) { Write-Output 'Windows runtime is ready.'; exit 0 }
    if ($CheckOnly) { throw 'This test needs Microsoft Visual C++ x64 14.50 or newer. Development mode did not change Windows.' }
    New-Item -ItemType Directory -Force -Path $DownloadFolder | Out-Null
    [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
    $installer = Join-Path $DownloadFolder 'vc_redist.x64.exe'
    Invoke-WebRequest -UseBasicParsing -Uri 'https://aka.ms/vc14/vc_redist.x64.exe' -OutFile $installer -TimeoutSec 300
    $signature = Get-AuthenticodeSignature -LiteralPath $installer
    if ($signature.Status -ne 'Valid' -or $signature.SignerCertificate.Subject -notmatch '(^|,\s*)O=Microsoft Corporation(,|$)') { throw 'Microsoft runtime signature verification failed.' }
    $platform = Get-ChildItem -LiteralPath "$env:ProgramData\Microsoft\Windows Defender\Platform" -Directory -ErrorAction SilentlyContinue |
        Where-Object Name -Match '^\d' | Sort-Object { [version]($_.Name.Split('-')[0]) } -Descending | Select-Object -First 1
    $scanner = if ($platform) { Join-Path $platform.FullName 'MpCmdRun.exe' } else { Join-Path $env:ProgramFiles 'Windows Defender\MpCmdRun.exe' }
    & $scanner -Scan -ScanType 3 -File $installer -DisableRemediation | Out-Host
    if ($LASTEXITCODE -ne 0) { throw 'Microsoft runtime did not pass the Defender scan.' }
    $process = Start-Process -FilePath $installer -ArgumentList '/install','/passive','/norestart' -Verb RunAs -WindowStyle Hidden -Wait -PassThru
    if ($process.ExitCode -notin @(0,1638,3010)) { throw ('Runtime installation failed: '+$process.ExitCode) }
    if ($process.ExitCode -eq 3010) { throw 'Restart Windows to finish installing the runtime, then retry.' }
    if (!(Runtime-Ready)) { throw 'The required Windows runtime is still missing.' }
    Write-Output 'Windows runtime is ready.'
    exit 0
} catch { Write-Output $_.Exception.Message; exit 1 }
