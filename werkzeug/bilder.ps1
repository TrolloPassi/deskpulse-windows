# Fotografiert Fenster, ohne dass sie vorne sein müssen. Von bilder.py benutzt.
param([string]$Exe, [string]$Aus, [string]$Liste)
Add-Type -AssemblyName System.Drawing
Add-Type @'
using System; using System.Runtime.InteropServices;
public class W {
 [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h, IntPtr dc, uint f);
 [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out R r);
 [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
 public struct R { public int L, T, Ri, B; }
}
'@
[void][W]::SetProcessDPIAware()
$alle = foreach ($z in $Liste.Split(';')) { $n, $a = $z.Split('|', 2); [pscustomobject]@{ n = $n; p = (Start-Process $Exe -ArgumentList $a -PassThru) } }
Start-Sleep 5
foreach ($x in $alle) {
    $x.p.Refresh(); $h = $x.p.MainWindowHandle; $r = New-Object W+R
    [void][W]::GetWindowRect($h, [ref]$r)
    if ($r.Ri -le $r.L) { Write-Error "$($x.n): kein Fenster"; continue }
    $b = New-Object Drawing.Bitmap ($r.Ri - $r.L), ($r.B - $r.T)
    $g = [Drawing.Graphics]::FromImage($b); $dc = $g.GetHdc()
    [void][W]::PrintWindow($h, $dc, 2); $g.ReleaseHdc($dc); $b.Save("$Aus\$($x.n).png")
}
foreach ($x in $alle) { [void]$x.p.CloseMainWindow() }
Start-Sleep 1
foreach ($x in $alle) { if (-not $x.p.HasExited) { $x.p.Kill() } }
