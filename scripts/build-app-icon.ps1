$ErrorActionPreference='Stop'
$root=Split-Path -Parent $PSScriptRoot
New-Item -ItemType Directory -Path (Join-Path $root 'local') -Force | Out-Null
Add-Type -AssemblyName System.Drawing
function Round-Path([single]$x,[single]$y,[single]$w,[single]$h,[single]$r) {
    $p=New-Object Drawing.Drawing2D.GraphicsPath
    $d=2*$r
    $p.AddArc($x,$y,$d,$d,180,90);$p.AddArc($x+$w-$d,$y,$d,$d,270,90)
    $p.AddArc($x+$w-$d,$y+$h-$d,$d,$d,0,90);$p.AddArc($x,$y+$h-$d,$d,$d,90,90);$p.CloseFigure()
    return $p
}
$canvas=New-Object Drawing.Bitmap(1024,1024)
$g=[Drawing.Graphics]::FromImage($canvas)
$g.SmoothingMode=[Drawing.Drawing2D.SmoothingMode]::AntiAlias
$g.ScaleTransform(4,4)
$dark=New-Object Drawing.SolidBrush([Drawing.ColorTranslator]::FromHtml('#17202b'))
$mint=New-Object Drawing.SolidBrush([Drawing.ColorTranslator]::FromHtml('#75dfba'))
$pen=New-Object Drawing.Pen($mint,10)
$body=Round-Path 26 20 204 216 30
$g.FillPath($dark,$body);$g.DrawPath($pen,$body)
$label=Round-Path 47 48 162 118 16
$g.FillPath($mint,$label)
$g.FillRectangle($dark,77,80,18,58);$g.FillRectangle($dark,57,100,58,18)
$g.FillEllipse($dark,161,78,26,26);$g.FillEllipse($dark,135,114,26,26)
$pen.StartCap=[Drawing.Drawing2D.LineCap]::Round;$pen.EndCap=[Drawing.Drawing2D.LineCap]::Round
$g.DrawLine($pen,73,197,183,197)
$g.Dispose();$body.Dispose();$label.Dispose();$pen.Dispose();$dark.Dispose();$mint.Dispose()
$images=New-Object 'System.Collections.Generic.List[byte[]]'
$sizes=@(16,24,32,48,64,128,256)
foreach($size in $sizes) {
    $bmp=New-Object Drawing.Bitmap($size,$size)
    $draw=[Drawing.Graphics]::FromImage($bmp)
    $draw.InterpolationMode=[Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
    $draw.PixelOffsetMode=[Drawing.Drawing2D.PixelOffsetMode]::HighQuality
    $draw.DrawImage($canvas,0,0,$size,$size)
    $stream=New-Object IO.MemoryStream
    $bmp.Save($stream,[Drawing.Imaging.ImageFormat]::Png)
    $bytes=$stream.ToArray();$images.Add($bytes)
    if($size -eq 256){[IO.File]::WriteAllBytes((Join-Path $root 'resources/multiconsole.png'),$bytes)}
    $draw.Dispose();$bmp.Dispose();$stream.Dispose()
}
$canvas.Dispose()
$stream=New-Object IO.MemoryStream
$writer=New-Object IO.BinaryWriter($stream)
$writer.Write([uint16]0);$writer.Write([uint16]1);$writer.Write([uint16]$sizes.Count)
$offset=6+16*$sizes.Count
for($i=0;$i -lt $sizes.Count;$i++) {
    $dimension=if($sizes[$i] -eq 256){0}else{$sizes[$i]}
    $writer.Write([byte]$dimension);$writer.Write([byte]$dimension);$writer.Write([uint16]0)
    $writer.Write([uint16]1);$writer.Write([uint16]32);$writer.Write([uint32]$images[$i].Length);$writer.Write([uint32]$offset)
    $offset+=$images[$i].Length
}
foreach($bytes in $images){$writer.Write($bytes)}
[IO.File]::WriteAllBytes((Join-Path $root 'resources/multiconsole.ico'),$stream.ToArray())
$writer.Dispose();$stream.Dispose()
$rc=Get-ChildItem 'C:\Program Files (x86)\Windows Kits\10\bin' -Filter rc.exe -Recurse | Where-Object FullName -Match '\\x64\\rc.exe$' | Sort-Object FullName -Descending | Select-Object -First 1
if(-not $rc){throw 'Windows SDK resource compiler not found.'}
$definition=Join-Path $root 'local/multiconsole-icon.rc'
[IO.File]::WriteAllText($definition,('1 ICON "'+(Join-Path $root 'resources/multiconsole.ico').Replace('\','\\')+'"'))
& $rc.FullName /nologo /fo (Join-Path $root 'resources/multiconsole.res') $definition
if($LASTEXITCODE -ne 0){throw 'Icon resource compilation failed.'}
Write-Output 'Created PNG, multi-size ICO and Windows executable resource.'
