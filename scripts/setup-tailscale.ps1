param(
    [Parameter(Mandatory=$true)][string]$RuntimeRoot,
    [ValidateSet('Install','Firewall','Revoke')][string]$Action='Install',
    [string]$Peers,
    [string]$PeerIds,
    [string]$ExpectedAccount,
    [switch]$Elevated
)
$ErrorActionPreference='Stop'
$ProgressPreference='SilentlyContinue'
# A PowerShell 7 parent can pass incompatible module paths to Windows PowerShell.
if($PSVersionTable.PSVersion.Major -eq 5) { $env:PSModulePath="$PSHOME\Modules;$env:ProgramFiles\WindowsPowerShell\Modules" }
try {
    $RuntimeRoot=[IO.Path]::GetFullPath($RuntimeRoot)
    if($RuntimeRoot.Contains('"')) { throw 'Invalid runtime path.' }
    if($Action -eq 'Install') {
        # Official, pinned x64 MSI. No account keys, routing, or DNS changes supplied.
        $download=Join-Path $RuntimeRoot 'downloads\tailscale-setup-1.104.7-amd64.msi'
        New-Item -ItemType Directory -Force -Path ([IO.Path]::GetDirectoryName($download)) | Out-Null
        $expected='676b5b32fdd1aeaee90d8e8f38e222635b216fbdfbf877bf01cb1d7cda330ec5'
        $cli=Join-Path $env:ProgramFiles 'Tailscale\tailscale.exe'
        if(Test-Path -LiteralPath $cli) { Write-Output 'Tailscale is already installed. Use its own updater if needed, then Refresh connection in MultiConsole.'; exit 0 }
        [Net.ServicePointManager]::SecurityProtocol=[Net.SecurityProtocolType]::Tls12
        if(-not (Test-Path -LiteralPath $download) -or (Get-FileHash -LiteralPath $download).Hash -ine $expected) {
            Invoke-WebRequest -UseBasicParsing -Uri 'https://pkgs.tailscale.com/stable/tailscale-setup-1.104.7-amd64.msi' -OutFile $download -TimeoutSec 300
        }
        if((Get-FileHash -LiteralPath $download).Hash -ine $expected) { throw 'Tailscale installer checksum mismatch.' }
        $signature=Get-AuthenticodeSignature -LiteralPath $download
        if($signature.Status -ne 'Valid' -or $signature.SignerCertificate.Subject -notmatch 'O=Tailscale Inc\.(?:,|$)') { throw 'Tailscale publisher signature did not verify.' }
        $scanner=Get-ChildItem "$env:ProgramData\Microsoft\Windows Defender\Platform\*\MpCmdRun.exe" -ErrorAction SilentlyContinue | Where-Object FullName -NotMatch 'CurrentVersion' | Sort-Object FullName -Descending | Select-Object -First 1
        if(-not $scanner) { $scanner=Get-Item (Join-Path $env:ProgramFiles 'Windows Defender\MpCmdRun.exe') -ErrorAction SilentlyContinue }
        if(-not $scanner) { throw 'Microsoft Defender is required before running this installer.' }
        & $scanner.FullName -Scan -ScanType 3 -File $download -DisableRemediation
        if($LASTEXITCODE -ne 0) { throw 'Tailscale installer malware scan did not pass.' }
        Write-Output 'Installer verified. Approve Windows installation, then sign in through Tailscale.'
        $process=Start-Process -FilePath "$env:SystemRoot\System32\msiexec.exe" -ArgumentList ('/i "'+$download+'" /passive /norestart') -Verb RunAs -WindowStyle Hidden -Wait -PassThru
        if($process.ExitCode -notin @(0,3010)) { throw "Tailscale installation failed or was canceled ($($process.ExitCode))." }
        if($process.ExitCode -eq 3010) { Write-Output 'Restart Windows to finish Tailscale installation.' }
        Write-Output 'Tailscale installed. Open Tailscale and sign in, then refresh in MultiConsole.'
        exit 0
    }
    if($Action -ne 'Revoke' -and $Peers -notmatch '^100\.(?:\d{1,3}\.){2}\d{1,3}(?:,100\.(?:\d{1,3}\.){2}\d{1,3}){0,2}$') { throw 'Select one to three Tailscale peers.' }
    if($Action -ne 'Revoke') {
        if($ExpectedAccount -cnotmatch '^[a-f0-9]{64}$' -or $PeerIds -cnotmatch '^[A-Za-z0-9_-]{1,128}(?:,[A-Za-z0-9_-]{1,128}){0,2}$') { throw 'Missing or invalid selected Tailscale identities. Refresh and select again.' }
        $requested=@($Peers.Split(',')); $requestedIds=@($PeerIds.Split(','))
        if($requested.Count -ne $requestedIds.Count -or @($requested | Select-Object -Unique).Count -ne $requested.Count -or @($requestedIds | Select-Object -Unique).Count -ne $requestedIds.Count) { throw 'Invalid or duplicated selected Tailscale identities.' }
    }
    if(-not $Elevated) {
        $arguments='-NoProfile -ExecutionPolicy Bypass -File "'+$PSCommandPath+'" -RuntimeRoot "'+$RuntimeRoot+'" -Action '+$Action+' -Elevated'
        if($Action -ne 'Revoke') { $arguments+=' -Peers "'+$Peers+'" -PeerIds "'+$PeerIds+'" -ExpectedAccount "'+$ExpectedAccount+'"' }
        $process=Start-Process -FilePath 'powershell.exe' -ArgumentList $arguments -Verb RunAs -WindowStyle Hidden -Wait -PassThru
        if($process.ExitCode -ne 0) { throw 'Tailscale hosting permission was canceled or failed. Read this setup log.' }
        Write-Output ('Tailscale hosting permission action completed: '+$Action)
        exit 0
    }
    $identity=[Security.Principal.WindowsIdentity]::GetCurrent()
    if(-not (New-Object Security.Principal.WindowsPrincipal($identity)).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) { throw 'Windows administrator approval is required.' }
    $sunshine=Join-Path $RuntimeRoot 'GameOnly\Sunshine\sunshine.exe'
    $sha=[Security.Cryptography.SHA256]::Create()
    try { $hash=([BitConverter]::ToString($sha.ComputeHash([Text.Encoding]::UTF8.GetBytes($sunshine.ToLowerInvariant())))).Replace('-','').Substring(0,12) } finally { $sha.Dispose() }
    if($Action -eq 'Revoke') {
        foreach($protocol in @('TCP','UDP')) {
            $name='MultiConsole-Tailscale-'+$hash+'-'+$protocol
            if(Get-NetFirewallRule -Name $name -ErrorAction SilentlyContinue) { Remove-NetFirewallRule -Name $name }
        }
        Write-Output "Removed only this installation's Tailscale streaming rules. Existing third-party rules and Tailscale sharing are unchanged."
        exit 0
    }
    $cli=Join-Path $env:ProgramFiles 'Tailscale\tailscale.exe'
    if(-not (Test-Path -LiteralPath $cli)) { throw 'Tailscale is not installed.' }
    $status=& $cli status --json | ConvertFrom-Json
    if($LASTEXITCODE -ne 0 -or $status.BackendState -ne 'Running' -or -not $status.TUN) { throw 'Connect Tailscale before configuring hosting.' }
    # Recompute the exact Rust profile identity after elevation, so a switched
    # account or reused peer IP cannot authorize a different friend.
    $selfId=[string]$status.Self.ID
    $tailnet=[string]$status.CurrentTailnet.StableID
    if(-not $tailnet) { $tailnet=[string]$status.CurrentTailnet.MagicDNSSuffix }
    $userId=([uint64]$status.Self.UserID).ToString([Globalization.CultureInfo]::InvariantCulture)
    if(-not $selfId -or -not $tailnet -or $userId -eq '0' -or $status.Self.Expired) { throw 'The Tailscale account is missing or expired. Refresh and select again.' }
    $identityHash=[Security.Cryptography.SHA256]::Create()
    try { $account=([BitConverter]::ToString($identityHash.ComputeHash([Text.Encoding]::UTF8.GetBytes("$tailnet`n$userId`n$selfId")))).Replace('-','').ToLowerInvariant() } finally { $identityHash.Dispose() }
    if($account -cne $ExpectedAccount) { throw 'The signed-in Tailscale account changed. Refresh and select your friends again.' }
    function Is-TailscaleIPv4([string]$Text) {
        $ip=$null
        if(-not [Net.IPAddress]::TryParse($Text,[ref]$ip) -or $ip.AddressFamily -ne [Net.Sockets.AddressFamily]::InterNetwork) { return $false }
        $bytes=$ip.GetAddressBytes(); return ($bytes[0] -eq 100 -and $bytes[1] -ge 64 -and $bytes[1] -le 127)
    }
    $own=@($status.TailscaleIPs | Where-Object { Is-TailscaleIPv4 $_ })
    if($own.Count -ne 1) { throw 'One active Tailscale IPv4 address is required.' }
    $known=@($status.Peer.PSObject.Properties.Value | Where-Object { $_.Online -and -not $_.Expired -and $_.InNetworkMap })
    for($index=0;$index -lt $requested.Count;$index++) {
        $ip=$requested[$index]; $peerId=$requestedIds[$index]
        $matches=@($known | Where-Object { $_.ID -ceq $peerId -and $ip -cin $_.TailscaleIPs })
        if(-not (Is-TailscaleIPv4 $ip) -or $ip -eq $own[0] -or $matches.Count -ne 1) { throw 'A selected friend identity or address changed, or is no longer online. Refresh and select again.' }
    }
    $addresses=@(Get-NetIPAddress -AddressFamily IPv4 | Where-Object IPAddress -eq $own[0])
    if($addresses.Count -ne 1) { throw 'Could not uniquely identify the Tailscale interface.' }
    $adapter=Get-NetAdapter -InterfaceIndex $addresses[0].InterfaceIndex
    if($adapter.InterfaceDescription -notmatch '^Tailscale' -or $adapter.Status -ne 'Up') { throw 'The selected address is not on an active Tailscale adapter.' }
    $sunshine=Join-Path $RuntimeRoot 'GameOnly\Sunshine\sunshine.exe'
    if(-not (Test-Path -LiteralPath $sunshine -PathType Leaf)) { throw 'Install streaming tools first.' }
    $manifest=Get-Content -LiteralPath (Join-Path $RuntimeRoot 'GameOnly\manifest.json') -Raw | ConvertFrom-Json
    if((Get-FileHash -LiteralPath $sunshine).Hash -ine $manifest.sunshine_sha256) { throw 'Streaming host checksum mismatch.' }
    $sha=[Security.Cryptography.SHA256]::Create()
    try { $hash=([BitConverter]::ToString($sha.ComputeHash([Text.Encoding]::UTF8.GetBytes($sunshine.ToLowerInvariant())))).Replace('-','').Substring(0,12) } finally { $sha.Dispose() }
    foreach($spec in @(@('TCP','47984,47989,48010'),@('UDP','47998-48000'))) {
        $name='MultiConsole-Tailscale-'+$hash+'-'+$spec[0]
        if(Get-NetFirewallRule -Name $name -ErrorAction SilentlyContinue) { Remove-NetFirewallRule -Name $name }
        New-NetFirewallRule -Name $name -DisplayName ('MultiConsole Tailscale '+$spec[0]) -Direction Inbound -Action Allow -Program $sunshine -Protocol $spec[0] -LocalPort ($spec[1].Split(',')) -LocalAddress $own[0] -RemoteAddress $requested -InterfaceAlias $adapter.Name -Profile Any | Out-Null
    }
    Write-Output 'Only game streaming ports were allowed for selected peers. Administration port 47990 is not opened. Existing Tailscale policies and unrelated firewall rules were not changed.'
    exit 0
} catch { Write-Output ('Tailscale setup failed: '+$_.Exception.Message); exit 1 }
