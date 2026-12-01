$ErrorActionPreference = 'Stop'
$catalog = @{ version=1; sources=@(); n64=@{}; gamecube=@{} }
foreach ($entry in @(
    @('n64','local/reference/n64-maxusers.dat','metadat/maxusers/Nintendo - Nintendo 64.dat'),
    @('gamecube','local/reference/gamecube-metadata.dat','dat/Nintendo - GameCube.dat')
)) {
    $text = [IO.File]::ReadAllText((Join-Path $PWD $entry[1]))
    $ambiguous = @{}
    foreach ($block in [regex]::Matches($text, '(?ms)^game \(\r?\n(.*?)^\)')) {
        $users = [regex]::Match($block.Value, '(?m)^\s*users (\d+)\s*$')
        if (-not $users.Success) { continue }
        $count = [int]$users.Groups[1].Value
        if ($count -lt 1 -or $count -gt 4) { continue }
        $key = if ($entry[0] -eq 'n64') {
            [regex]::Match($block.Value, '\bcrc ([0-9A-Fa-f]{8})\b')
        } else { [regex]::Match($block.Value, '(?m)^\s*serial "([A-Z0-9]{6})"') }
        if (-not $key.Success) { continue }
        $id = $key.Groups[1].Value.ToUpperInvariant()
        if ($catalog[$entry[0]].ContainsKey($id) -and $catalog[$entry[0]][$id] -ne $count) { $ambiguous[$id]=$true }
        $catalog[$entry[0]][$id]=$count
    }
    foreach ($id in $ambiguous.Keys) { $catalog[$entry[0]].Remove($id) }
    $catalog.sources += @{ url=('https://github.com/libretro/libretro-database/blob/master/'+$entry[2]); sha256=(Get-FileHash $entry[1] -Algorithm SHA256).Hash; retrieved='2026-11-25' }
}
$catalog | ConvertTo-Json -Depth 5 | Set-Content -LiteralPath resources/player-metadata.json -Encoding utf8NoBOM
Write-Output ('N64 CRC entries: '+$catalog.n64.Count+'; GameCube disc IDs: '+$catalog.gamecube.Count)
