# Klickt feste Schritte in DeskPulse durch und macht Bilder davon, ohne echte Maus und Tastatur.
#   .\werkzeug\ablauf.ps1 "klick 500,640; foto mail; strg R; schreib Hallo; foto antwort"
# Schritte: klick x,y · doppel x,y · rechts x,y · zieh x,y,nach x,nach y · rolle x,y,Rasten nach unten · taste <Name> · strg <Taste> · schreib <Text> · warte <ms> · anderes (weiter im zweiten Fenster, noch einmal: zurück) · zu (Fenster schließen) · foto <Name>. Orte in Punkten bei 100 %.
# Mit -Bewegung laufen auch die Animationen, sonst steht alles still.
# Bilder landen in target\bilder. Die App redet dabei nur mit dem erfundenen Server.
param([string]$Schritte, [string]$Exe = "$PSScriptRoot\..\target\schnell\deskpulse.exe", [string]$Mehr = '--bereich 2', [string]$Groesse = '1240x820', [string]$Aussehen = 'hell', [switch]$Bewegung)
$Aus = "$PSScriptRoot\..\target\bilder"; [void](New-Item -ItemType Directory -Force $Aus)
Add-Type -AssemblyName System.Drawing
Add-Type @'
using System; using System.Runtime.InteropServices; using System.Threading;
public class A {
 [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h, IntPtr dc, uint f);
 [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out R r);
 [DllImport("user32.dll")] static extern IntPtr SendMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
 [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
 [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
 [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr h);
 [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, IntPtr p);
 [DllImport("kernel32.dll")] static extern uint GetCurrentThreadId();
 [DllImport("user32.dll")] static extern bool AttachThreadInput(uint a, uint b, bool f);
 [DllImport("user32.dll")] static extern bool SetKeyboardState(byte[] k);
 [DllImport("user32.dll")] static extern IntPtr GetWindow(IntPtr h, uint n);
 [DllImport("user32.dll")] static extern IntPtr GetTopWindow(IntPtr h);
 [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
 [DllImport("user32.dll")] static extern int GetWindowTextLengthW(IntPtr h);
 [DllImport("user32.dll", EntryPoint = "GetWindowThreadProcessId")] static extern uint Prozess(IntPtr h, out uint p);
 // Das andere sichtbare Fenster mit Titel, das derselbe Prozess hat.
 public static IntPtr Anderes(IntPtr h) { uint ich, p; Prozess(h, out ich);
  for (IntPtr w = GetTopWindow(IntPtr.Zero); w != IntPtr.Zero; w = GetWindow(w, 2)) { Prozess(w, out p);
   if (p == ich && w != h && IsWindowVisible(w) && GetWindowTextLengthW(w) > 0) return w; }
  return h; }
 public struct R { public int L, T, Ri, B; }
 // Strg gilt nur für die gemeinsame Warteschlange mit diesem einen Fenster, nicht für den Menschen am PC.
 static void Mit(IntPtr h, bool strg, Action was) {
  uint t = GetWindowThreadProcessId(h, IntPtr.Zero), i = GetCurrentThreadId(); AttachThreadInput(i, t, true);
  byte[] b = new byte[256]; if (strg) { b[0x11] = 0x80; b[0xA2] = 0x80; } SetKeyboardState(b);
  was(); Thread.Sleep(200); SetKeyboardState(new byte[256]); AttachThreadInput(i, t, false); }
 public static void Klick(IntPtr h, int x, int y) { IntPtr l = (IntPtr)(y << 16 | x);
  Mit(h, false, () => { SendMessage(h, 0x200, IntPtr.Zero, l); Thread.Sleep(80); SendMessage(h, 0x201, (IntPtr)1, l); SendMessage(h, 0x202, IntPtr.Zero, l); }); }
 public static void Rechts(IntPtr h, int x, int y) { IntPtr l = (IntPtr)(y << 16 | x);
  Mit(h, false, () => { SendMessage(h, 0x200, IntPtr.Zero, l); Thread.Sleep(80); SendMessage(h, 0x204, (IntPtr)2, l); SendMessage(h, 0x205, IntPtr.Zero, l); }); }
 public static void Zieh(IntPtr h, int x, int y, int u, int v) {
  Mit(h, false, () => { IntPtr l = (IntPtr)(y << 16 | x); SendMessage(h, 0x200, IntPtr.Zero, l); Thread.Sleep(80); SendMessage(h, 0x201, (IntPtr)1, l);
   for (int i = 1; i <= 8; i++) { l = (IntPtr)((y + (v - y) * i / 8) << 16 | (x + (u - x) * i / 8)); SendMessage(h, 0x200, (IntPtr)1, l); Thread.Sleep(40); }
   SendMessage(h, 0x202, IntPtr.Zero, l); }); }
 public static void Rolle(IntPtr h, int x, int y, int n) { R r; GetWindowRect(h, out r); IntPtr l = (IntPtr)((r.T + y) << 16 | ((r.L + x) & 0xFFFF));
  Mit(h, false, () => { SendMessage(h, 0x200, IntPtr.Zero, (IntPtr)(y << 16 | x)); for (int i = 0; i < n; i++) SendMessage(h, 0x20A, (IntPtr)(-120 << 16), l); }); }
 public static void Taste(IntPtr h, int k, bool strg) { int e = k >= 0x21 && k <= 0x2E ? 1 << 24 : 0;
  Mit(h, strg, () => { PostMessage(h, 0x100, (IntPtr)k, (IntPtr)(1 | e));
    // Knöpfe drückt GPUI erst beim Loslassen.
    PostMessage(h, 0x101, (IntPtr)k, (IntPtr)(int)(0xC0000001 | (uint)e)); }); }
}
'@
[void][A]::SetProcessDPIAware()
$namen = @{ enter = 13; esc = 27; tab = 9; hoch = 38; links = 37; rechts = 39; runter = 40; entf = 46; f1 = 112; f2 = 113; f7 = 118; bildauf = 33; bildab = 34; ende = 35 }
$p = Start-Process $Exe -ArgumentList "--echt-probe $(if (-not $Bewegung) { '--ruhig' }) --neben --aussehen $Aussehen --groesse $Groesse $Mehr" -PassThru
Start-Sleep 4; $p.Refresh(); $h = $p.MainWindowHandle; $zuerst = $h; $f = [A]::GetDpiForWindow($h) / 96
try {
    foreach ($s in $Schritte.Split(';').Trim()) {
        $was, $wert = $s.Split(' ', 2)
        switch ($was) {
            'klick' { $x, $y = $wert.Split(','); [A]::Klick($h, [int]([int]$x * $f), [int]([int]$y * $f)) }
            'doppel' { $x, $y = $wert.Split(','); 1..2 | ForEach-Object { [A]::Klick($h, [int]([int]$x * $f), [int]([int]$y * $f)) } }
            'rechts' { $x, $y = $wert.Split(','); [A]::Rechts($h, [int]([int]$x * $f), [int]([int]$y * $f)) }
            'zieh' { $x, $y, $u, $v = $wert.Split(',') | ForEach-Object { [int]([int]$_ * $f) }; [A]::Zieh($h, $x, $y, $u, $v) }
            'rolle' { $x, $y, $n = $wert.Split(','); [A]::Rolle($h, [int]([int]$x * $f), [int]([int]$y * $f), [int]$n) }
            'taste' { [A]::Taste($h, $namen[$wert], $false) }
            'strg' { [A]::Taste($h, $(if ($namen[$wert]) { $namen[$wert] } else { [int][char]$wert }), $true) }
            'schreib' { foreach ($c in $wert.ToCharArray()) { [void][A]::PostMessage($h, 0x102, [IntPtr][int]$c, [IntPtr]1); Start-Sleep -m 15 } }
            'anderes' { $h = if ($h -eq $zuerst) { [A]::Anderes($h) } else { $zuerst } }
            'zu' { [void]$p.CloseMainWindow(); Start-Sleep -m 600; "Fenster zu: $($p.HasExited)"; if ($p.HasExited) { return } }
            'warte' { Start-Sleep -m ([int]$wert) }
            'foto' {
                $r = New-Object A+R; [void][A]::GetWindowRect($h, [ref]$r)
                $b = New-Object Drawing.Bitmap ($r.Ri - $r.L), ($r.B - $r.T)
                $g = [Drawing.Graphics]::FromImage($b); $d = $g.GetHdc(); [void][A]::PrintWindow($h, $d, 2); $g.ReleaseHdc($d)
                $b.Save("$Aus\$wert.png")
            }
            default { Write-Error "Diesen Schritt gibt es nicht: $s" }
        }
        Start-Sleep -m 450
    }
} finally {
    [void]$p.CloseMainWindow(); if (-not $p.WaitForExit(4000)) { $p.Kill() }
}
