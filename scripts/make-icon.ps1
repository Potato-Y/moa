# Builds assets/moa.ico from assets/moa-logo.png.
# The bird is dark, so it sits on a light rounded tile to stay readable on a dark taskbar.
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
$assets = Join-Path (Split-Path $PSScriptRoot) 'assets'
$logo = [Drawing.Bitmap]::FromFile((Join-Path $assets 'moa-logo.png'))
# The bird without the leaf below it, which is too thin to survive small sizes.
$bird = New-Object Drawing.Rectangle 575, 260, 275, 622

function New-Tile([int]$size) {
    $bitmap = New-Object Drawing.Bitmap $size, $size, ([Drawing.Imaging.PixelFormat]::Format32bppArgb)
    $g = [Drawing.Graphics]::FromImage($bitmap)
    $g.SmoothingMode = 'AntiAlias'
    $g.InterpolationMode = 'HighQualityBicubic'
    $g.PixelOffsetMode = 'HighQuality'
    $d = [single]($size * 0.45)
    $edge = [single]($size - $d)
    $path = New-Object Drawing.Drawing2D.GraphicsPath
    $path.AddArc(0, 0, $d, $d, 180, 90)
    $path.AddArc($edge, 0, $d, $d, 270, 90)
    $path.AddArc($edge, $edge, $d, $d, 0, 90)
    $path.AddArc(0, $edge, $d, $d, 90, 90)
    $path.CloseFigure()
    $area = New-Object Drawing.Rectangle 0, 0, $size, $size
    $fill = New-Object Drawing.Drawing2D.LinearGradientBrush $area,
        ([Drawing.Color]::FromArgb(255, 253, 253, 251)), ([Drawing.Color]::FromArgb(255, 221, 228, 235)), 90
    $g.FillPath($fill, $path)
    # Small sizes give the bird more of the tile, or it turns into a smudge.
    $height = [single]($size * $(if ($size -lt 48) { 0.92 } else { 0.80 }))
    $width = [single]($height * $bird.Width / $bird.Height)
    $target = New-Object Drawing.RectangleF (($size - $width) / 2), (($size - $height) / 2), $width, $height
    $g.DrawImage($logo, $target, [Drawing.RectangleF]$bird, 'Pixel')
    $g.Dispose()
    $stream = New-Object IO.MemoryStream
    $bitmap.Save($stream, [Drawing.Imaging.ImageFormat]::Png)
    $bitmap.Dispose()
    , $stream.ToArray()
}

$sizes = 16, 20, 24, 32, 40, 48, 64, 128, 256
$images = $sizes | ForEach-Object { , (New-Tile $_) }
$out = New-Object IO.BinaryWriter ([IO.File]::Create((Join-Path $assets 'moa.ico')))
$out.Write([uint16]0); $out.Write([uint16]1); $out.Write([uint16]$sizes.Count)
$offset = 6 + 16 * $sizes.Count
for ($i = 0; $i -lt $sizes.Count; $i++) {
    $side = [byte]($sizes[$i] % 256)
    $out.Write($side); $out.Write($side); $out.Write([uint16]0)
    $out.Write([uint16]1); $out.Write([uint16]32)
    $out.Write([uint32]$images[$i].Length); $out.Write([uint32]$offset)
    $offset += $images[$i].Length
}
$images | ForEach-Object { $out.Write([byte[]]$_) }
$out.Dispose(); $logo.Dispose()
