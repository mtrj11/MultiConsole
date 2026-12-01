$ErrorActionPreference = 'Stop'
$root = (Resolve-Path (Join-Path $PSScriptRoot '..')).ProviderPath
$folder = Join-Path $root 'local/quality-review'
$games = @(
    @{id='f200e52e688e188c';name='BattleTanx';scene='1,800 frames: animated tank attract sequence';source='Quality: 1920×1440, no added MSAA; Clean: 1920×1440, 2× MSAA requested; Ultra: 2880×2160, 4× MSAA requested. Output viewport: 1920×1440.'},
    @{id='06c19e336073fe13';name='Wind Waker';scene='3,600 frames: animated title and boat';source='Quality/Clean: 4× native; Ultra: 6× native. Clean/Ultra request 2×/4× MSAA and 16× anisotropic filtering. Output viewport: 1920×1440.'},
    @{id='5ed6ab50c3180de3';name='Wii Sports';scene='8,000 frames: scripted Tennis player/position setup';source='Quality/Clean: 4× native; Ultra: 6× native. Clean/Ultra request 2×/4× MSAA and 16× anisotropic filtering. Output viewport: 2560×1440.'}
)
$html = @'
<!doctype html><html lang="en"><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>MultiConsole — Clean and Ultra</title>
<style>body{background:#101820;color:#e4ecef;font:17px/1.55 system-ui;margin:auto;padding:32px;max-width:1200px}h1,h2{line-height:1.2}p{max-width:95ch}a{color:#7edac6}section{margin:48px 0}label,select{font:inherit}select{margin:8px;padding:8px}figure{margin:14px 0;background:#080b0e}img{display:block;width:100%;height:auto}figcaption{padding:12px}.note{border-left:4px solid #7edac6;padding:12px 18px;background:#192630}</style>
<h1>Clean and Ultra graphics presets</h1>
<p>November 24, 2026 · RTX 3080 · NVIDIA 621.14 · 2560×1440 display · RetroArch 1.22.2 / GLCore.</p>
<p class="note">Clean is the recommended starting point: 1440p target and 2× MSAA. Ultra uses a 2160p target and 4× MSAA. Dolphin also gets 16× anisotropic filtering. Both disable FSR and post-processing shaders for the session. No texture packs are installed.</p>
<p>These are fixed-frame rendering smoke tests using copies of initial saves/settings, the same output viewport, and synchronization disabled. Each case retains its plan, session options, logs, native screenshot and exit result. A single run per mode is not a performance benchmark; elapsed time includes startup/compilation/shutdown. Do not interpret it as gameplay FPS.</p>
<p>Dolphin's saved GFX.ini confirms the resolution, MSAA and anisotropy settings after clean exit. N64 logs confirm geometry and saved core options retain the requested MSAA level, but the core does not log its actual hardware sample count. No GPU frame-capture instrumentation was used.</p>
'@
$results = @()
foreach ($game in $games) {
    $html += "<section><h2>$($game.name)</h2><p>$($game.scene). $($game.source)</p>"
    foreach ($mode in @('high','clean','ultra')) {
        $case = Join-Path $folder "$($game.id)-$mode-render"
        $result = Get-Content -LiteralPath (Join-Path $case 'result.json') -Raw | ConvertFrom-Json
        if ($result.exit_code -ne 0 -or -not $result.screenshot) { throw 'Incomplete render check' }
        $results += $result
    }
    $html += "<label for='$($game.id)-mode'>Compare the same scene:</label><select id='$($game.id)-mode' onchange='document.getElementById(`"$($game.id)-image`").src=this.value;document.getElementById(`"$($game.id)-link`").href=this.value'><option value='$($game.id)-high-render/frame.png'>Previous Quality preset</option><option value='$($game.id)-clean-render/frame.png'>Clean</option><option value='$($game.id)-ultra-render/frame.png'>Ultra</option></select><figure><img id='$($game.id)-image' src='$($game.id)-high-render/frame.png' alt='$($game.name) comparison frame'><figcaption><a id='$($game.id)-link' href='$($game.id)-high-render/frame.png'>Open selected capture at original size</a></figcaption></figure></section>"
}
$html += @'
<h2>Limits</h2><p>These captures assess short rendering sequences, not full playthroughs or long-term stability. Wii reaches Tennis setup, not an active match; its input is a generated virtual controller replay, not a physical keyboard or Wii Remote test. Static images cannot establish motion shimmer, frame pacing or input latency. The RX 6800 has not been tested. Higher source resolution and MSAA improve edges, but original texture artwork and bitmap text can remain soft. HD texture packs are a separate, game-specific addition.</p>
<p>Dolphin shared shader-worker warnings also occur in the old Quality control. All nine cases exited normally. User source options and main saves were not used for test writes; a separate deliberate GUI save enables Clean after testing.</p>
<p>Reproduce with scripts/compare-graphics.ps1 using -Review quality-review, a new -Trial name and -Mode high, clean or ultra. Wii uses local/fsr-review/wii-setup.bsv. The report generator expects the original -Trial render cases.</p></html>
'@
$html | Set-Content -LiteralPath (Join-Path $folder 'comparison.html') -Encoding utf8
$results | ConvertTo-Json -Depth 5 | Set-Content -LiteralPath (Join-Path $folder 'results.json') -Encoding utf8
$results | Select-Object game,mode,exit_code,screenshot | Format-Table -AutoSize
