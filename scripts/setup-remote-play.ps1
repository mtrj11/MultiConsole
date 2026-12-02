param([Parameter(Mandatory=$true)][string]$RuntimeRoot, [switch]$Firewall, [switch]$ElevatedFirewall, [string]$GameOnlyArchive, [string]$GameOnlyHash)
# Embedded by frontend-core. Windows PowerShell 5.1; no input drivers or services.
$ErrorActionPreference = 'Stop'
try {
    if (-not [Environment]::Is64BitOperatingSystem) { throw 'Remote play requires Windows x64.' }
    $RuntimeRoot = [IO.Path]::GetFullPath($RuntimeRoot)
    New-Item -ItemType Directory -Force -Path $RuntimeRoot | Out-Null
    $sunshine = Join-Path $RuntimeRoot 'GameOnly\Sunshine\sunshine.exe'
    if ($Firewall -or $ElevatedFirewall) {
        if (-not (Test-Path -LiteralPath $sunshine)) { throw 'Install streaming tools before allowing LAN hosting.' }
        if (-not $ElevatedFirewall) {
            # This branch is the explicit Allow LAN hosting button. No broad rules,
            # public networks, UPnP or changes to another Sunshine installation.
            if ($RuntimeRoot.Contains('"')) { throw 'Invalid runtime path.' }
            $arguments = '-NoProfile -ExecutionPolicy Bypass -File "' + $PSCommandPath + '" -RuntimeRoot "' + $RuntimeRoot + '" -ElevatedFirewall'
            $process = Start-Process -FilePath 'powershell.exe' -ArgumentList $arguments -Verb RunAs -WindowStyle Hidden -Wait -PassThru
            if ($process.ExitCode -ne 0) { throw 'Windows did not approve the private-network firewall rules.' }
        } else {
            $identity = [Security.Principal.WindowsIdentity]::GetCurrent()
            $principal = New-Object Security.Principal.WindowsPrincipal($identity)
            if (-not $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) { throw 'Administrator approval is required for the firewall.' }
            $sha = [Security.Cryptography.SHA256]::Create()
            try { $hash = ([BitConverter]::ToString($sha.ComputeHash([Text.Encoding]::UTF8.GetBytes($sunshine.ToLowerInvariant())))).Replace('-','').Substring(0,12) } finally { $sha.Dispose() }
            foreach ($spec in @(@('TCP','47984,47989,48010'), @('UDP','47998-48000'))) {
                $name = 'MultiConsole-LAN-' + $hash + '-' + $spec[0]
                $rule = Get-NetFirewallRule -Name $name -ErrorAction SilentlyContinue
                if ($rule) { Remove-NetFirewallRule -Name $name }
                New-NetFirewallRule -Name $name -DisplayName ('MultiConsole LAN ' + $spec[0]) -Direction Inbound -Action Allow -Program $sunshine -Protocol $spec[0] -LocalPort ($spec[1].Split(',')) -RemoteAddress LocalSubnet -Profile Private | Out-Null
            }
        }
        Write-Output 'LAN hosting allowed on Private networks for the local subnet. Port 47990 (administration) is not opened.'
        exit 0
    }
    [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
    $ProgressPreference = 'SilentlyContinue'
    $platform = Get-ChildItem -LiteralPath "$env:ProgramData\Microsoft\Windows Defender\Platform" -Directory -ErrorAction SilentlyContinue |
        Where-Object { $_.Name -match '^\d' } | Sort-Object { [version]($_.Name.Split('-')[0]) } -Descending | Select-Object -First 1
    $scanner = if ($platform) { Join-Path $platform.FullName 'MpCmdRun.exe' } else { Join-Path $env:ProgramFiles 'Windows Defender\MpCmdRun.exe' }
    function Scan-File([string]$Path) {
        if (-not (Test-Path -LiteralPath $scanner)) { throw 'Microsoft Defender is unavailable. Nothing will be extracted or run without a successful scan.' }
        & $scanner -Scan -ScanType 3 -File $Path -DisableRemediation
        if ($LASTEXITCODE -ne 0) { throw "Defender scan did not pass: $Path (exit $LASTEXITCODE)." }
    }
    $downloads = Join-Path $RuntimeRoot 'downloads'
    New-Item -ItemType Directory -Force -Path $downloads | Out-Null
    $packages = @(
        @('Sunshine','https://github.com/SunshineStream/Sunshine/releases/download/v2026.914.233613/Sunshine-Windows-AMD64-lite.zip','233008e46f4c0e501a586cbfd6c4fd4a4c0d414a0b5fc7f13c070eb92ec3824b','Sunshine\sunshine.exe'),
        @('Moonlight','https://github.com/moonlight-stream/moonlight-qt/releases/download/v6.2.0/MoonlightPortable-x64-6.2.0.zip','6f91d268b41ed5ca8066d9d7578dc403b8db190991ff48f00b1700465f8f7ebf','Moonlight.exe')
    )
    foreach ($package in $packages) {
        $archive = Join-Path $downloads ($package[0] + '.zip')
        if (-not (Test-Path -LiteralPath $archive) -or (Get-FileHash -LiteralPath $archive -Algorithm SHA256).Hash -ne $package[2]) {
            Write-Output ('Downloading official ' + $package[0] + ' package...')
            Invoke-WebRequest -UseBasicParsing -Uri $package[1] -OutFile $archive -TimeoutSec 300
        }
        if ((Get-FileHash -LiteralPath $archive -Algorithm SHA256).Hash -ne $package[2]) { throw ('Checksum mismatch: ' + $package[0]) }
        Write-Output ('Scanning ' + $package[0] + ' before extraction...')
        Scan-File $archive
        $destination = Join-Path $RuntimeRoot $package[0]
        # Exact pinned, hash-verified publisher archive; never extract game input here.
        Expand-Archive -LiteralPath $archive -DestinationPath $destination -Force
        if (-not (Test-Path -LiteralPath (Join-Path $destination $package[3]))) { throw ('Executable missing from ' + $package[0] + ' package.') }
        Scan-File $destination
    }
    if ($GameOnlyArchive -and (Test-Path -LiteralPath $GameOnlyArchive)) {
        if ($GameOnlyHash -notmatch '^[0-9a-f]{64}$' -or (Get-FileHash -LiteralPath $GameOnlyArchive -Algorithm SHA256).Hash -ine $GameOnlyHash) {
            throw 'The bundled game-only runtime checksum is incorrect. Reinstall the matching launcher update.'
        }
        Scan-File $GameOnlyArchive
        Expand-Archive -LiteralPath $GameOnlyArchive -DestinationPath $RuntimeRoot -Force
        Scan-File (Join-Path $RuntimeRoot 'GameOnly')
    }
    $runtime = Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\VisualStudio\14.0\VC\Runtimes\x64' -ErrorAction SilentlyContinue
    if (-not $runtime -or $runtime.Installed -ne 1 -or [version]($runtime.Version.TrimStart('v')) -lt [version]'14.50.0.0') {
        Write-Output 'Installing Microsoft Visual C++ x64 runtime. Windows may request administrator approval.'
        $installer = Join-Path $downloads 'vc_redist.x64.exe'
        Invoke-WebRequest -UseBasicParsing -Uri 'https://aka.ms/vc14/vc_redist.x64.exe' -OutFile $installer -TimeoutSec 300
        $signature = Get-AuthenticodeSignature -LiteralPath $installer
        if ($signature.Status -ne 'Valid' -or $signature.SignerCertificate.Subject -notmatch 'O=Microsoft Corporation(?:,|$)') { throw 'Invalid Microsoft runtime signature.' }
        Scan-File $installer
        $process = Start-Process -FilePath $installer -ArgumentList @('/install','/passive','/norestart') -Verb RunAs -WindowStyle Hidden -Wait -PassThru
        if ($process.ExitCode -notin @(0,1638,3010)) { throw ('Runtime installation failed: ' + $process.ExitCode) }
        if ($process.ExitCode -eq 3010) { throw 'The runtime was installed. Restart Windows, then run streaming setup again.' }
    }
    [IO.File]::WriteAllText((Join-Path $RuntimeRoot 'installed.txt'), '2026.914.233613/6.2.0')
    Write-Output 'Streaming tools ready. No gamepad driver, Windows service, or Bluetooth driver was installed.'
    if (-not (Test-Path -LiteralPath $sunshine)) { Write-Output 'Joining is ready. Hosting also requires game-only-runtime.zip beside the launcher; install the matching launcher update.' }
    exit 0
} catch {
    Write-Output ('Remote play setup failed: ' + $_.Exception.Message)
    Write-Output $_.InvocationInfo.PositionMessage
    exit 1
}
