param([string]$Executable = (Join-Path $PSScriptRoot '../local/wii-input-build/wii-input.exe'))
$ErrorActionPreference = 'Stop'
# Run only after Defender scanning the newly built helper.
$start = New-Object Diagnostics.ProcessStartInfo
$start.FileName = [IO.Path]::GetFullPath($Executable)
$start.UseShellExecute = $false
$start.CreateNoWindow = $true
$start.RedirectStandardInput = $true
$start.RedirectStandardOutput = $true
$start.RedirectStandardError = $true
$process = New-Object Diagnostics.Process
$process.StartInfo = $start
try {
    if (-not $process.Start()) { throw 'Cannot start Wii helper' }
    $errors = $process.StandardError.ReadToEndAsync()
    $process.StandardInput.WriteLine('{"leds":{},"nunchuk":{}}')
    $process.StandardInput.Flush()
    for ($i=0; $i -lt 5; $i++) {
        $read = $process.StandardOutput.ReadLineAsync()
        if (-not $read.Wait(5000)) { throw 'Helper output timed out' }
        if (-not $read.Result) { throw 'Helper exited without input status' }
        $sample = $read.Result | ConvertFrom-Json
        if ($null -eq $sample.samples -or -not $sample.status) { throw 'Invalid helper JSON output' }
    }
    $process.StandardInput.Close()
    if (-not $process.WaitForExit(10000)) { throw 'Helper did not stop after its launcher closed input' }
    if ($process.ExitCode -ne 0) { throw "Helper failed: $($errors.Result)" }
    if ($errors.Result -notmatch 'wiiuse v') { throw 'WiiUse diagnostic attribution missing' }
    Write-Output 'PASS: five clean JSON snapshots, accepted assignment command, diagnostic banner on stderr, clean parent-pipe shutdown'
} finally {
    if ($process.Id -and -not $process.HasExited) { $process.Kill(); $process.WaitForExit() }
    $process.Dispose()
}
