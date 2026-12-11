<#
.SYNOPSIS
  Checks whether the NapWallpaper test pattern is visible on every monitor's desktop.
.DESCRIPTION
  Samples an 8x8 grid per screen, keeps only points where the desktop itself is visible
  (the root window under the point is Progman or WorkerW), and counts how many of them show
  a test-pattern color (#2040A0 background or #FF00FF bar, +-24 per channel). Also saves a
  50% screenshot of the virtual screen to target/probe/<Label>.png and counts napwallpaper
  windows that could show up in Alt-Tab.
  Exit codes: 0 pass, 1 fail, 2 inconclusive (a screen had no visible desktop point).
#>
param(
    [string]$Label = 'probe',
    [ValidateSet('pattern', 'normal')]
    [string]$Expect = 'pattern'
)

$ErrorActionPreference = 'Stop'

Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Text;

public static class NapWallpaperProbe {
    [StructLayout(LayoutKind.Sequential)]
    public struct POINT { public int X; public int Y; }

    public delegate bool EnumWindowsProc(IntPtr hwnd, IntPtr lParam);

    [DllImport("user32.dll")] public static extern bool SetProcessDpiAwarenessContext(IntPtr value);
    [DllImport("user32.dll")] public static extern IntPtr SetThreadDpiAwarenessContext(IntPtr value);
    [DllImport("user32.dll")] public static extern IntPtr WindowFromPoint(POINT p);
    [DllImport("user32.dll")] public static extern IntPtr GetAncestor(IntPtr hwnd, uint flags);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetClassNameW(IntPtr hwnd, StringBuilder name, int max);
    [DllImport("user32.dll")] public static extern bool EnumWindows(EnumWindowsProc proc, IntPtr lParam);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr hwnd);
    [DllImport("user32.dll")] public static extern int GetWindowLongW(IntPtr hwnd, int index);
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint pid);

    public static string RootClassAt(int x, int y) {
        POINT p; p.X = x; p.Y = y;
        IntPtr h = WindowFromPoint(p);
        if (h == IntPtr.Zero) return "";
        IntPtr root = GetAncestor(h, 2); // GA_ROOT
        StringBuilder sb = new StringBuilder(256);
        GetClassNameW(root, sb, sb.Capacity);
        return sb.ToString();
    }

    public static int CountAltTabCandidates(uint[] pids) {
        HashSet<uint> set = new HashSet<uint>(pids);
        int count = 0;
        EnumWindows(delegate (IntPtr h, IntPtr l) {
            uint pid;
            GetWindowThreadProcessId(h, out pid);
            const int GWL_EXSTYLE = -20;
            const int WS_EX_TOOLWINDOW = 0x80;
            if (set.Contains(pid) && IsWindowVisible(h) && (GetWindowLongW(h, GWL_EXSTYLE) & WS_EX_TOOLWINDOW) == 0) count++;
            return true;
        }, IntPtr.Zero);
        return count;
    }
}
'@

# Physical coordinates: per-monitor aware v2, set before WinForms/Drawing load.
$perMonitorV2 = [IntPtr](-4)
[void][NapWallpaperProbe]::SetProcessDpiAwarenessContext($perMonitorV2)
[void][NapWallpaperProbe]::SetThreadDpiAwarenessContext($perMonitorV2)

Add-Type -AssemblyName System.Windows.Forms
Add-Type -AssemblyName System.Drawing

$colors = @(@(0x20, 0x40, 0xA0), @(0xFF, 0x00, 0xFF))
$tolerance = 24
$copyOp = [System.Drawing.CopyPixelOperation]::SourceCopy

function Test-PatternColor([System.Drawing.Color]$c) {
    foreach ($p in $colors) {
        if ([Math]::Abs($c.R - $p[0]) -le $tolerance -and [Math]::Abs($c.G - $p[1]) -le $tolerance -and [Math]::Abs($c.B - $p[2]) -le $tolerance) {
            return $true
        }
    }
    return $false
}

$pixel = New-Object System.Drawing.Bitmap 1, 1
$pixelGfx = [System.Drawing.Graphics]::FromImage($pixel)

$screens = @()
foreach ($screen in [System.Windows.Forms.Screen]::AllScreens) {
    $b = $screen.Bounds
    $kept = 0
    $hits = 0
    for ($i = 0; $i -lt 8; $i++) {
        for ($j = 0; $j -lt 8; $j++) {
            $x = [int]($b.Left + ($i + 0.5) * $b.Width / 8)
            $y = [int]($b.Top + ($j + 0.5) * $b.Height / 8)
            $root = [NapWallpaperProbe]::RootClassAt($x, $y)
            if ($root -ne 'Progman' -and $root -ne 'WorkerW') { continue }
            $kept++
            $pixelGfx.CopyFromScreen($x, $y, 0, 0, (New-Object System.Drawing.Size 1, 1), $copyOp)
            if (Test-PatternColor $pixel.GetPixel(0, 0)) { $hits++ }
        }
    }
    $ratio = if ($kept -gt 0) { [Math]::Round($hits / $kept, 3) } else { $null }
    $screens += [pscustomobject]@{
        device        = $screen.DeviceName
        primary       = $screen.Primary
        bounds        = "$($b.Left),$($b.Top) $($b.Width)x$($b.Height)"
        kept_points   = $kept
        pattern_ratio = $ratio
    }
}
$pixelGfx.Dispose()
$pixel.Dispose()

# 50% screenshot of the whole virtual screen.
$outDir = Join-Path (Split-Path -Parent $PSScriptRoot) 'target\probe'
New-Item -ItemType Directory -Force -Path $outDir | Out-Null
$shotPath = Join-Path $outDir "$Label.png"
$v = [System.Windows.Forms.SystemInformation]::VirtualScreen
$full = New-Object System.Drawing.Bitmap $v.Width, $v.Height
$fullGfx = [System.Drawing.Graphics]::FromImage($full)
$fullGfx.CopyFromScreen($v.Left, $v.Top, 0, 0, $v.Size, $copyOp)
$half = New-Object System.Drawing.Bitmap ([int]($v.Width / 2)), ([int]($v.Height / 2))
$halfGfx = [System.Drawing.Graphics]::FromImage($half)
$halfGfx.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::HighQualityBilinear
$halfGfx.DrawImage($full, 0, 0, $half.Width, $half.Height)
$half.Save($shotPath, [System.Drawing.Imaging.ImageFormat]::Png)
$halfGfx.Dispose(); $half.Dispose(); $fullGfx.Dispose(); $full.Dispose()

$pids = @(Get-Process -Name napwallpaper -ErrorAction SilentlyContinue | ForEach-Object { [uint32]$_.Id })
$altTab = [NapWallpaperProbe]::CountAltTabCandidates([uint32[]]$pids)

[pscustomobject]@{
    label              = $Label
    expect             = $Expect
    screens            = $screens
    alt_tab_candidates = $altTab
    screenshot         = $shotPath
} | ConvertTo-Json -Depth 4

if (@($screens | Where-Object { $_.kept_points -eq 0 }).Count -gt 0) { exit 2 }
if ($Expect -eq 'pattern') {
    $ok = @($screens | Where-Object { $_.pattern_ratio -lt 0.6 }).Count -eq 0 -and $altTab -eq 0
} else {
    $ok = @($screens | Where-Object { $_.pattern_ratio -gt 0.05 }).Count -eq 0
}
if ($ok) { exit 0 } else { exit 1 }
