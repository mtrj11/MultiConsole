$ErrorActionPreference = 'Stop'
$root = (Resolve-Path (Join-Path $PSScriptRoot '..')).ProviderPath
$folder = Join-Path $root 'local/fsr-review'
$games = @(
    @{id='f200e52e688e188c';name='BattleTanx';scene='1,800 frames: animated tank attract sequence';high='1920×1440';low='960×720';output='1920×1440 (4:3 viewport)'},
    @{id='06c19e336073fe13';name='Wind Waker';scene='3,600 frames: animated title and boat';high='2560×2112 (4× native)';low='1280×1056 (2× native)';output='1920×1440 (4:3 viewport)'},
    @{id='5ed6ab50c3180de3';name='Wii Sports';scene='8,000 frames: scripted Tennis player/position setup, not a match';high='2560×2112 (4× native)';low='1280×1056 (2× native)';output='2560×1440 (16:9 viewport)'}
)
$html = @'
<!doctype html><html lang="en"><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>MultiConsole — FSR 1 comparison</title>
<style>body{background:#101820;color:#e4ecef;font:17px/1.55 system-ui;margin:auto;padding:32px;max-width:1200px}h1,h2{line-height:1.2}p{max-width:95ch}a{color:#7edac6}table{border-collapse:collapse;width:100%;margin:20px 0}th,td{padding:10px;text-align:left;border-bottom:1px solid #40505c}section{margin:48px 0}label,select{font:inherit}select{margin:8px;padding:8px}figure{margin:14px 0;background:#080b0e}img{display:block;width:100%;height:auto}figcaption{padding:12px}.note{border-left:4px solid #7edac6;padding:12px 18px;background:#192630}code{font-size:.9em}.scroll{overflow-x:auto}</style>
<h1>FSR 1: quality and performance comparison</h1>
<p>November 24, 2026 · RTX 3080 · NVIDIA driver 621.14 · 2560×1440 display · RetroArch 1.22.2 / GLCore.</p>
<p class="note">Keep FSR off when high internal resolution already performs well. FSR makes some lower-resolution edges more defined, but high internal resolution preserves finer geometry. This is spatial FSR 1, not AI, DLSS or frame generation. RX 6800 compatibility is expected; its performance has not been tested.</p>
<h2>How to read the timing results</h2>
<p>Each mode ran three times, with VSync and audio synchronization disabled, the same output viewport, copied initial saves, identical compatibility settings and a fixed frame count. Times are whole-process seconds, including startup, compilation and shutdown. Lower is faster for this sequence; these are <strong>not gameplay FPS, frame-time percentiles or input latency</strong>. Short-run overhead and normal system activity affect the results. Pilot runs are excluded.</p>
<p>The high and low controls explicitly disable shaders. FSR uses the same source resolution as low, with EASU plus RCAS, sharpening 0.3 and no added film grain. Source options, controller mappings and normal saves are preserved. Runtime logs confirm both FSR passes compiled and every reported run exited normally. Dolphin shared shader-worker warnings also occur without FSR.</p>
'@
$summary = @()
foreach ($game in $games) {
    $html += "<section><h2>$($game.name)</h2><p>$($game.scene). Output: $($game.output). High source: $($game.high). Low/FSR source: $($game.low).</p><div class='scroll'><table><tr><th>Mode</th><th>Median seconds</th><th>Range (3 runs)</th></tr>"
    foreach ($mode in @('high','low','fsr')) {
        $runs = @(1..3 | ForEach-Object { Get-Content -LiteralPath (Join-Path $folder "$($game.id)-$mode-run$_/result.json") -Raw | ConvertFrom-Json })
        if (@($runs | Where-Object { $_.exit_code -ne 0 -or -not $_.screenshot }).Count) { throw 'Incomplete comparison' }
        $times = @($runs.whole_process_seconds | Sort-Object)
        $median = $times[1]
        $summary += [pscustomobject]@{game=$game.name;mode=$mode;frames=$runs[0].requested_frames;median_seconds=$median;min_seconds=$times[0];max_seconds=$times[2]}
        $html += ('<tr><td>{0}</td><td>{1:F2}</td><td>{2:F2}–{3:F2}</td></tr>' -f $mode,$median,$times[0],$times[2])
    }
    $html += "</table></div><label for='$($game.id)-mode'>Compare the same frame:</label><select id='$($game.id)-mode' onchange='document.getElementById(`"$($game.id)-image`").src=this.value; document.getElementById(`"$($game.id)-link`").href=this.value'><option value='$($game.id)-high-run1/frame.png'>High internal resolution</option><option value='$($game.id)-low-run1/frame.png'>Lower resolution, no shader</option><option value='$($game.id)-fsr-run1/frame.png'>Lower resolution + FSR 1</option></select><figure><img id='$($game.id)-image' src='$($game.id)-high-run1/frame.png' alt='$($game.name) comparison frame'><figcaption><a id='$($game.id)-link' href='$($game.id)-high-run1/frame.png'>Open selected capture at original size</a></figcaption></figure></section>"
}
$html += @'
<h2>Quality observations and limits</h2>
<p>BattleTanx: FSR sharpens some tank and building boundaries compared with the low control; high resolution retains cleaner fine polygon edges. Wind Waker: boat and logo edges become more defined with FSR, while bitmap prompts remain soft. Wii Sports: FSR smooths some Mii/racket outlines and sharpens game text compared with low. High resolution preserves cleaner racket strings and grass detail; FSR grass looks coarser and more contrasty. Compare in-game text, not the separately drawn statistics overlay.</p>
<p>These are short rendering comparisons, not full playthroughs. Still images cannot establish motion stability or input latency. Wii testing here reaches Tennis setup; earlier gameplay verification is separate. Controller input for the Wii comparison is a generated virtual replay, not a physical keyboard or remote test. Audio listening and gameplay save/load round trips were not tested. Do not infer RX 6800 results from RTX 3080 measurements.</p>
<p>Reproduction: build <code>graphics_probe</code>, then use <code>scripts/compare-graphics.ps1</code> with a new trial name. Each case folder retains its plan, session, core options, logs, result and native screenshot. Wii uses <code>wii-setup.bsv</code>, generated from <code>wii-setup.json</code>.</p>
<p><a href="https://gpuopen.com/fidelityfx-superresolution/">AMD FSR 1 documentation</a> · <a href="https://github.com/libretro/slang-shaders/tree/master/edge-smoothing/fsr">Libretro shader sources</a></p>
</html>
'@
$html | Set-Content -LiteralPath (Join-Path $folder 'comparison.html') -Encoding utf8
$summary | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $folder 'summary.json') -Encoding utf8
$summary | Format-Table -AutoSize
