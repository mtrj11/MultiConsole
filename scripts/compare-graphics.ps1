param(
    [Parameter(Mandatory)][ValidatePattern('^[a-f0-9]{16}$')][string]$GameId,
    [Parameter(Mandatory)][ValidateSet('high','low','fsr','clean','ultra')][string]$Mode,
    [Parameter(Mandatory)][ValidatePattern('^[a-z0-9-]+$')][string]$Trial,
    [ValidateRange(60,36000)][int]$Frames = 3600,
    [switch]$Unthrottled,
    [string]$Replay,
    [ValidatePattern('^[a-z0-9-]+$')][string]$Review = 'fsr-review'
)
# Fixed-frame comparison in a new, isolated home. Never write original saves.
# Elapsed time includes startup/shader compilation/shutdown, NOT gameplay FPS.
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path (Join-Path $PSScriptRoot '..')).ProviderPath
$case = Join-Path $root "local/$Review/$GameId-$Mode-$Trial"
if (Test-Path -LiteralPath $case) { throw 'Use a new Trial name; existing results are preserved.' }
New-Item -ItemType Directory -Path $case | Out-Null
$source = Join-Path $root 'local/frontend'
foreach ($name in @('settings.json','library.json','retroarch.cfg','wii-controller-core-options.cfg')) {
    $path = Join-Path $source $name
    if (Test-Path -LiteralPath $path) { Copy-Item -LiteralPath $path -Destination (Join-Path $case $name) }
}
$save = Join-Path $source "saves/$GameId"
if (Test-Path -LiteralPath $save) {
    New-Item -ItemType Directory -Path (Join-Path $case 'saves') | Out-Null
    Copy-Item -LiteralPath $save -Destination (Join-Path $case 'saves') -Recurse
}
$probe = Join-Path $root 'target/release/examples/graphics_probe.exe'
$planText = & $probe $case $GameId $Mode
if ($LASTEXITCODE -ne 0) { throw 'Could not prepare launch plan' }
$planText | Set-Content -LiteralPath (Join-Path $case 'plan.json')
$plan = $planText | ConvertFrom-Json
$session = $plan.args[4]
$config = Get-Content -LiteralPath $session -Raw
$overrides = [ordered]@{
    config_save_on_exit='false'; video_shader_delay='0'; auto_shaders_enable='false';
    video_shader_enable=($(if ($Mode -eq 'fsr') {'true'} else {'false'}));
    video_gpu_screenshot='true'; fps_show='true'; statistics_show='true';
    video_font_enable='true'; video_font_size='18'; pause_nonactive='false';
    video_vsync=($(if ($Unthrottled) {'false'} else {'true'}));
    audio_sync=($(if ($Unthrottled) {'false'} else {'true'}));
    vrr_runloop_enable='false'; video_threaded='false'
}
foreach ($key in $overrides.Keys) {
    $config = [regex]::Replace($config, ('(?m)^'+[regex]::Escape($key)+'\s*=.*\r?\n?'), '')
    $config += "$key = `"$($overrides[$key])`"`n"
}
Set-Content -LiteralPath $session -Value $config
$start = [Diagnostics.ProcessStartInfo]::new($plan.executable)
$start.WorkingDirectory = $plan.working_dir
$start.UseShellExecute = $false
$start.CreateNoWindow = $true
$start.WindowStyle = [Diagnostics.ProcessWindowStyle]::Hidden
$start.RedirectStandardOutput = $true
$start.RedirectStandardError = $true
foreach ($arg in $plan.args) { $start.ArgumentList.Add([string]$arg) }
foreach ($arg in @("--max-frames=$Frames",'--max-frames-ss',('--max-frames-ss-path='+(Join-Path $case 'frame.png')))) { $start.ArgumentList.Add($arg) }
if ($Replay) { $start.ArgumentList.Add('--play-replay='+(Resolve-Path -LiteralPath $Replay).ProviderPath) }
$clock = [Diagnostics.Stopwatch]::StartNew()
$process = [Diagnostics.Process]::Start($start)
$out = $process.StandardOutput.ReadToEndAsync()
$err = $process.StandardError.ReadToEndAsync()
$process.WaitForExit()
$clock.Stop()
$out.Result | Set-Content -LiteralPath (Join-Path $case 'stdout.log')
$err.Result | Set-Content -LiteralPath (Join-Path $case 'stderr.log')
$result = [ordered]@{game=$GameId;mode=$Mode;trial=$Trial;requested_frames=$Frames;unthrottled=[bool]$Unthrottled;whole_process_seconds=$clock.Elapsed.TotalSeconds;exit_code=$process.ExitCode;screenshot=(Test-Path -LiteralPath (Join-Path $case 'frame.png'));note=$plan.note}
$result | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $case 'result.json')
$result | ConvertTo-Json -Compress
if ($process.ExitCode -ne 0) { throw 'Emulator did not exit cleanly; inspect case logs.' }
