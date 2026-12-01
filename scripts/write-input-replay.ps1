param(
    [Parameter(Mandatory)][string]$Scenario,
    [Parameter(Mandatory)][string]$Output
)
$ErrorActionPreference = 'Stop'
# Diagnostic virtual RetroPad replay for RetroArch 1.22.2. This bypasses the
# host keyboard driver; it is NOT proof of physical keyboard input delivery.
# BSV1: 24-byte header, then frames containing 8-byte input events.
# The 1.22.2 reader consumes 40 header bytes even for v1 boot-state recordings.
# Four neutral frames accommodate that reader quirk. Do not rewind this replay.
$phases = @(Get-Content -LiteralPath $Scenario -Raw | ConvertFrom-Json)
$buttonNames = @('b','y','select','start','up','down','left','right','a','x','l','r','l2','r2','l3','r3')
$axisNames = @('left_x','left_y','right_x','right_y')
$total = 0
foreach($phase in $phases) {
    if($null -eq $phase.frames -or $phase.frames -ne [int]$phase.frames -or $phase.frames -lt 1) { throw 'Each phase needs a positive integer frame count' }
    $total += $phase.frames
    if($total -gt 36000) { throw 'Replay exceeds ten minutes at 60 FPS' }
    foreach($button in @($phase.buttons | Where-Object { $null -ne $_ })) { if($button -notin $buttonNames) { throw "Unknown button: $button" } }
    foreach($axis in $axisNames) {
        $value = $phase.$axis
        if($null -ne $value -and ($value -ne [int]$value -or $value -lt -32767 -or $value -gt 32767)) { throw "Invalid axis: $axis" }
    }
}
if($total -eq 0) { throw 'Scenario is empty' }
$outputPath = [IO.Path]::GetFullPath($Output)
[IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($outputPath)) | Out-Null
$stream = [IO.File]::Open($outputPath, [IO.FileMode]::CreateNew, [IO.FileAccess]::Write)
$writer = [IO.BinaryWriter]::new($stream)
try {
    $writer.Write([uint32]0x42535632)
    $writer.Write([uint32]1)
    $writer.Write([uint32]0) # CRC is not checked by the pinned playback reader.
    $writer.Write([uint32]0) # Start from boot, no external savestate.
    $writer.Write([uint64]1)
    for($i=0; $i -lt 4; $i++) { $writer.Write([byte]0); $writer.Write([uint16]0); $writer.Write([byte]102) }
    foreach($phase in $phases) {
        $events = [IO.MemoryStream]::new()
        $eventWriter = [IO.BinaryWriter]::new($events)
        try {
            $mask = 0
            for($id=0; $id -lt 16; $id++) {
                $value = [int16]($buttonNames[$id] -in @($phase.buttons))
                if($value) { $mask = $mask -bor (1 -shl $id) }
                $eventWriter.Write([byte[]]@(0,1,0,0)); $eventWriter.Write([uint16]$id); $eventWriter.Write($value)
            }
            $eventWriter.Write([byte[]]@(0,1,0,0)); $eventWriter.Write([uint16]256); $eventWriter.Write([uint16]$mask)
            for($axis=0; $axis -lt 4; $axis++) {
                $eventWriter.Write([byte[]]@(0,5,[byte][math]::Floor($axis/2),0))
                $eventWriter.Write([uint16]($axis % 2)); $eventWriter.Write([int16]$phase.($axisNames[$axis]))
            }
            $data = $events.ToArray()
            for($frame=0; $frame -lt $phase.frames; $frame++) {
                $writer.Write([byte]0); $writer.Write([uint16]21); $writer.Write($data); $writer.Write([byte]102)
            }
        } finally { $eventWriter.Dispose(); $events.Dispose() }
    }
} finally { $writer.Dispose(); $stream.Dispose() }
Write-Output "Wrote $total virtual-controller frames to $outputPath"
