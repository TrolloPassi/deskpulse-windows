# Misst die fertige Probe: Start, Speicher, Leerlauf, Scrollen, bewegtes Bild.
# Start in PowerShell:  .\messen.ps1            (Fenster dabei nicht verdecken)
#                       .\messen.ps1 -Kerne 2   (nur zwei Prozessorkerne)
param([string]$Exe = "$PSScriptRoot\target\release\deskpulse.exe", [int]$Kerne = 0, [int]$Leerlauf = 10)
$ErrorActionPreference = 'Stop'
$aus = Join-Path $env:TEMP "deskpulse-messung-$PID.txt"

function Start-Probe([string[]]$Schalter) {
    Remove-Item $aus -ErrorAction Ignore
    $p = Start-Process $Exe -ArgumentList ($Schalter + @('--ausgabe', "`"$aus`"")) -PassThru
    $null = $p.Handle
    if ($Kerne) { $p.ProcessorAffinity = [IntPtr]([int64][math]::Pow(2, $Kerne) - 1) }
    $p
}
# Der Prozess samt allen Kindern, denn WebView2 startet eigene Prozesse.
function Get-Familie($Id) {
    $alle = Get-CimInstance Win32_Process -Property ProcessId, ParentProcessId
    $ids = @($Id); $neu = @($Id)
    while ($neu) { $neu = @($alle | Where-Object { $_.ParentProcessId -in $neu -and $_.ProcessId -notin $ids } | ForEach-Object { [int]$_.ProcessId }); $ids += $neu }
    Get-Process -Id $ids -ErrorAction Ignore
}
function Get-Stand($Id) {
    $f = @(Get-Familie $Id)
    [pscustomobject]@{
        MB       = [math]::Round(($f | Measure-Object WorkingSet64 -Sum).Sum / 1MB)
        PrivatMB = [math]::Round(($f | Measure-Object PrivateMemorySize64 -Sum).Sum / 1MB)
        Prozesse = $f.Count
        CpuMs    = ($f | ForEach-Object { $_.TotalProcessorTime.TotalMilliseconds } | Measure-Object -Sum).Sum
    }
}
function Measure-Ruhe([string]$Name, [string[]]$Schalter, [switch]$Minimiert) {
    $p = Start-Probe $Schalter
    Start-Sleep 4
    if ($Minimiert) { $null = [Win]::ShowWindow($p.MainWindowHandle, 6); Start-Sleep 1 }
    $a = Get-Stand $p.Id; $uhr = [Diagnostics.Stopwatch]::StartNew()
    Start-Sleep $Leerlauf
    $b = Get-Stand $p.Id
    $last = ($b.CpuMs - $a.CpuMs) / $uhr.Elapsed.TotalMilliseconds * 100
    "{0,-22} {1,4} MB ({2} MB privat), {3} Prozesse, {4:N2} % von einem Kern" -f $Name, $b.MB, $b.PrivatMB, $b.Prozesse, $last
    if ($Name -like '*WebView2') { Get-Content $aus | Select-String original }
    $null = $p.CloseMainWindow(); if (-not $p.WaitForExit(5000)) { $p.Kill() }
}
Add-Type 'using System; using System.Runtime.InteropServices; public class Win { [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int n); }'

"Start, 5 Mal hintereinander:"
1..5 | ForEach-Object { $p = Start-Probe @('--groesse', '1240x820'); Start-Sleep 2; Get-Content $aus; $null = $p.CloseMainWindow(); if (-not $p.WaitForExit(5000)) { $p.Kill() } }
"Ruhe, $Leerlauf Sekunden:"
Measure-Ruhe 'Startseite' @('--groesse', '1240x820')
Measure-Ruhe 'Startseite minimiert' @('--groesse', '1240x820') -Minimiert
Measure-Ruhe '10.000 Mails' @('--groesse', '1240x820', '--bereich', '2', '--mail', '0')
Measure-Ruhe 'HTML in GPUI' @('--groesse', '1240x820', '--bereich', '2', '--mail', '1', '--einfach')
Measure-Ruhe 'HTML im WebView2' @('--groesse', '1240x820', '--bereich', '2', '--mail', '1')
"Bewegung:"
foreach ($was in 'scrollen', 'bild') {
    $p = Start-Probe @('--groesse', '1240x820', '--bereich', '2', '--messen', $was, '--dauer', '8')
    if (-not $p.WaitForExit(30000)) { $p.Kill() }
    $zeile = Get-Content $aus | Select-String 'bilder_je_s'
    "{0}  Prozessor: {1:N0} % von einem Kern" -f $zeile, ($p.TotalProcessorTime.TotalMilliseconds / 8500 * 100)
}
Remove-Item $aus -ErrorAction Ignore
