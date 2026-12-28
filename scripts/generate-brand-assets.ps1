<#
.SYNOPSIS
    Generates Multi-Audio's brand icon (assets/multi-audio.ico) and Inno Setup
    installer bitmaps (assets/installer-sidebar.bmp, assets/installer-header.bmp)
    using Windows .NET System.Drawing with the Molten Orange Gradient + Warm Obsidian palette.
#>
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

Add-Type -AssemblyName System.Drawing

$repoRoot = Split-Path -Parent $PSScriptRoot
$assetsDir = Join-Path $repoRoot 'assets'
if (-not (Test-Path $assetsDir)) {
    New-Item -ItemType Directory -Path $assetsDir | Out-Null
}

function New-RoundedRectPath {
    param([float]$X, [float]$Y, [float]$W, [float]$H, [float]$R)
    $path = New-Object System.Drawing.Drawing2D.GraphicsPath
    $d = $R * 2.0
    $path.AddArc($X, $Y, $d, $d, 180, 90)
    $path.AddArc($X + $W - $d, $Y, $d, $d, 270, 90)
    $path.AddArc($X + $W - $d, $Y + $H - $d, $d, $d, 0, 90)
    $path.AddArc($X, $Y + $H - $d, $d, $d, 90, 90)
    $path.CloseFigure()
    return $path
}

function Draw-BrandMark {
    param(
        [System.Drawing.Graphics]$G,
        [float]$X,
        [float]$Y,
        [float]$Size,
        [bool]$DrawSquircle = $true
    )

    $G.SmoothingMode = [System.Drawing.Drawing2D.SmoothingMode]::AntiAlias
    $G.PixelOffsetMode = [System.Drawing.Drawing2D.PixelOffsetMode]::HighQuality

    $s = $Size / 512.0

    $orangeStart = [System.Drawing.Color]::FromArgb(255, 0xFF, 0x4D, 0x00)
    $orangeMid   = [System.Drawing.Color]::FromArgb(255, 0xFF, 0x7A, 0x1A)
    $orangeEnd   = [System.Drawing.Color]::FromArgb(255, 0xFF, 0xB0, 0x20)
    $obsTop      = [System.Drawing.Color]::FromArgb(255, 0x1C, 0x18, 0x15)
    $obsBot      = [System.Drawing.Color]::FromArgb(255, 0x0E, 0x0D, 0x0C)
    $borderCol   = [System.Drawing.Color]::FromArgb(255, 0x3A, 0x31, 0x2A)
    $coreDark    = [System.Drawing.Color]::FromArgb(255, 0x12, 0x0E, 0x0B)

    $gradBrush = [System.Drawing.Drawing2D.LinearGradientBrush]::new(
        [System.Drawing.PointF]::new($X, $Y + $Size),
        [System.Drawing.PointF]::new($X + $Size, $Y),
        $orangeStart,
        $orangeEnd
    )
    $cb = New-Object System.Drawing.Drawing2D.ColorBlend(3)
    $cb.Colors = @($orangeStart, $orangeMid, $orangeEnd)
    $cb.Positions = @(0.0, 0.52, 1.0)
    $gradBrush.InterpolationColors = $cb

    $coreBrush = New-Object System.Drawing.SolidBrush($coreDark)

    if ($DrawSquircle) {
        $pad = 16.0 * $s
        $sqW = $Size - 2.0 * $pad
        $sqR = 104.0 * $s
        $sqPath = New-RoundedRectPath -X ($X + $pad) -Y ($Y + $pad) -W $sqW -H $sqW -R $sqR
        $bgBrush = [System.Drawing.Drawing2D.LinearGradientBrush]::new(
            [System.Drawing.PointF]::new($X, $Y),
            [System.Drawing.PointF]::new($X + $Size, $Y + $Size),
            $obsTop,
            $obsBot
        )
        $G.FillPath($bgBrush, $sqPath)
        $borderPen = New-Object System.Drawing.Pen($borderCol, [Math]::Max(1.0, 10.0 * $s))
        $G.DrawPath($borderPen, $sqPath)
        $borderPen.Dispose()
        $bgBrush.Dispose()
        $sqPath.Dispose()
    }

    # Fan-out traces
    $traceW = [Math]::Max(1.6, 22.0 * $s)
    $tracePen = New-Object System.Drawing.Pen($gradBrush, $traceW)
    $tracePen.StartCap = [System.Drawing.Drawing2D.LineCap]::Round
    $tracePen.EndCap = [System.Drawing.Drawing2D.LineCap]::Round

    $p0 = [System.Drawing.PointF]::new($X + 148 * $s, $Y + 256 * $s)
    $G.DrawBezier(
        $tracePen,
        $p0,
        [System.Drawing.PointF]::new($X + 220 * $s, $Y + 256 * $s),
        [System.Drawing.PointF]::new($X + 232 * $s, $Y + 148 * $s),
        [System.Drawing.PointF]::new($X + 316 * $s, $Y + 148 * $s)
    )
    $G.DrawLine($tracePen, $p0, [System.Drawing.PointF]::new($X + 326 * $s, $Y + 256 * $s))
    $G.DrawBezier(
        $tracePen,
        $p0,
        [System.Drawing.PointF]::new($X + 220 * $s, $Y + 256 * $s),
        [System.Drawing.PointF]::new($X + 232 * $s, $Y + 364 * $s),
        [System.Drawing.PointF]::new($X + 316 * $s, $Y + 364 * $s)
    )
    $tracePen.Dispose()

    # Helper for filled circle
    $fillCircle = {
        param($cx, $cy, $r, $brush)
        $G.FillEllipse($brush, ($X + ($cx - $r) * $s), ($Y + ($cy - $r) * $s), (2 * $r * $s), (2 * $r * $s))
    }

    # Source node + inner dot
    & $fillCircle 136 256 42 $gradBrush
    & $fillCircle 136 256 16 $coreBrush

    # 3 Output nodes + inner dots
    & $fillCircle 344 148 28 $gradBrush
    & $fillCircle 356 256 32 $gradBrush
    & $fillCircle 344 364 28 $gradBrush

    & $fillCircle 344 148 10 $coreBrush
    & $fillCircle 356 256 12 $coreBrush
    & $fillCircle 344 364 10 $coreBrush

    # Outer acoustic wave arc
    $arcPen = New-Object System.Drawing.Pen($gradBrush, [Math]::Max(1.4, 18.0 * $s))
    $arcPen.StartCap = [System.Drawing.Drawing2D.LineCap]::Round
    $arcPen.EndCap = [System.Drawing.Drawing2D.LineCap]::Round
    $G.DrawArc($arcPen, ($X + 226 * $s), ($Y + 150 * $s), (212 * $s), (212 * $s), -42, 84)
    $arcPen.Dispose()

    $coreBrush.Dispose()
    $gradBrush.Dispose()
}

# 1. Generate multi-size PNG-encoded ICO (16, 24, 32, 48, 64, 128, 256)
$sizes = @(16, 24, 32, 48, 64, 128, 256)
$frames = New-Object System.Collections.Generic.List[byte[]]

foreach ($sz in $sizes) {
    $bmp = New-Object System.Drawing.Bitmap($sz, $sz, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.Clear([System.Drawing.Color]::Transparent)
    Draw-BrandMark -G $g -X 0 -Y 0 -Size $sz -DrawSquircle $true
    $g.Dispose()

    $ms = New-Object System.IO.MemoryStream
    $bmp.Save($ms, [System.Drawing.Imaging.ImageFormat]::Png)
    $frames.Add($ms.ToArray())
    $ms.Dispose()
    $bmp.Dispose()
}

$icoPath = Join-Path $assetsDir 'multi-audio.ico'
$fs = [System.IO.File]::Create($icoPath)
$bw = New-Object System.IO.BinaryWriter($fs)

# ICONDIR: reserved(2)=0, type(2)=1, count(2)
$bw.Write([uint16]0)
$bw.Write([uint16]1)
$bw.Write([uint16]$sizes.Count)

$offset = 6 + (16 * $sizes.Count)
for ($i = 0; $i -lt $sizes.Count; $i++) {
    $sz = $sizes[$i]
    $png = $frames[$i]
    $dimByte = if ($sz -ge 256) { [byte]0 } else { [byte]$sz }
    $bw.Write($dimByte)            # width
    $bw.Write($dimByte)            # height
    $bw.Write([byte]0)             # color count
    $bw.Write([byte]0)             # reserved
    $bw.Write([uint16]1)           # planes
    $bw.Write([uint16]32)          # bpp
    $bw.Write([uint32]$png.Length) # bytesInRes
    $bw.Write([uint32]$offset)     # imageOffset
    $offset += $png.Length
}

foreach ($png in $frames) {
    $bw.Write($png)
}

$bw.Flush()
$bw.Dispose()
$fs.Dispose()

# 2. Generate Inno Setup Sidebar Bitmap (164x314, 24bpp)
$sidebarPath = Join-Path $assetsDir 'installer-sidebar.bmp'
$sb = New-Object System.Drawing.Bitmap(164, 314, [System.Drawing.Imaging.PixelFormat]::Format24bppRgb)
$sg = [System.Drawing.Graphics]::FromImage($sb)
$sg.SmoothingMode = [System.Drawing.Drawing2D.SmoothingMode]::AntiAlias

$bgGrad = [System.Drawing.Drawing2D.LinearGradientBrush]::new(
    [System.Drawing.Point]::new(0, 0),
    [System.Drawing.Point]::new(164, 314),
    [System.Drawing.Color]::FromArgb(255, 0x18, 0x14, 0x11),
    [System.Drawing.Color]::FromArgb(255, 0x0C, 0x0B, 0x0A)
)
$sg.FillRectangle($bgGrad, 0, 0, 164, 314)
$bgGrad.Dispose()

# Top molten-orange accent bar
$barBrush = [System.Drawing.Drawing2D.LinearGradientBrush]::new(
    [System.Drawing.Point]::new(0, 0),
    [System.Drawing.Point]::new(164, 0),
    [System.Drawing.Color]::FromArgb(255, 0xFF, 0x4D, 0x00),
    [System.Drawing.Color]::FromArgb(255, 0xFF, 0xB0, 0x20)
)
$sg.FillRectangle($barBrush, 0, 0, 164, 5)
$sg.FillRectangle($barBrush, 24, 212, 116, 3)
$barBrush.Dispose()

# Subtle hardware horizontal meter ticks at bottom
$tickPen = New-Object System.Drawing.Pen([System.Drawing.Color]::FromArgb(255, 0x2B, 0x25, 0x20), 1)
for ($y = 248; $y -le 296; $y += 12) {
    $sg.DrawLine($tickPen, 24, $y, 140, $y)
}
$tickPen.Dispose()

# Centered brand emblem
Draw-BrandMark -G $sg -X 26 -Y 48 -Size 112 -DrawSquircle $true

# Crisp title text
$fontTitle = New-Object System.Drawing.Font('Segoe UI', 12, [System.Drawing.FontStyle]::Bold)
$fontSub   = New-Object System.Drawing.Font('Segoe UI', 8, [System.Drawing.FontStyle]::Regular)
$sf = New-Object System.Drawing.StringFormat
$sf.Alignment = [System.Drawing.StringAlignment]::Center
$textBrush = New-Object System.Drawing.SolidBrush([System.Drawing.Color]::FromArgb(255, 0xF7, 0xF4, 0xF0))
$subBrush  = New-Object System.Drawing.SolidBrush([System.Drawing.Color]::FromArgb(255, 0xA8, 0x9F, 0x96))
$sg.DrawString('Multi-Audio', $fontTitle, $textBrush, [System.Drawing.RectangleF]::new(8, 174, 148, 28), $sf)
$sg.DrawString('Windows Audio Router', $fontSub, $subBrush, [System.Drawing.RectangleF]::new(8, 222, 148, 20), $sf)

$textBrush.Dispose()
$subBrush.Dispose()
$sf.Dispose()
$fontTitle.Dispose()
$fontSub.Dispose()
$sg.Dispose()
$sb.Save($sidebarPath, [System.Drawing.Imaging.ImageFormat]::Bmp)
$sb.Dispose()

# 3. Generate Inno Setup Header Small Bitmap (55x55, 24bpp)
$headerPath = Join-Path $assetsDir 'installer-header.bmp'
$hb = New-Object System.Drawing.Bitmap(55, 55, [System.Drawing.Imaging.PixelFormat]::Format24bppRgb)
$hg = [System.Drawing.Graphics]::FromImage($hb)
$hg.Clear([System.Drawing.Color]::FromArgb(255, 0x12, 0x10, 0x0E))
Draw-BrandMark -G $hg -X 3 -Y 3 -Size 49 -DrawSquircle $true
$hg.Dispose()
$hb.Save($headerPath, [System.Drawing.Imaging.ImageFormat]::Bmp)
$hb.Dispose()

Write-Output "Generated brand assets:"
Get-Item $icoPath, $sidebarPath, $headerPath | Select-Object Name, Length
