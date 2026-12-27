<p align="center">
  <img src="docs/bilder/logo.png" width="112" alt="DeskPulse Logo">
</p>

<h1 align="center">DeskPulse für Windows</h1>

<p align="center">
  Mails, Kalender, Räume, Tickets und Server in einem schnellen Programm.<br>
  Mit Exchange und ohne.
</p>

<p align="center">
  <a href="https://github.com/TrolloPassi/deskpulse-windows/actions/workflows/pruefen.yml"><img src="https://github.com/TrolloPassi/deskpulse-windows/actions/workflows/pruefen.yml/badge.svg?branch=main" alt="CI"></a>
  <a href="../../releases/latest"><img src="https://img.shields.io/badge/Version-1.0.0-2438A8" alt="Version 1.0.0"></a>
  <a href="#download"><img src="https://img.shields.io/badge/Windows-10%20%7C%2011-2438A8" alt="Windows 10 | 11"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/Lizenz-GPL--3.0-2438A8" alt="GPL-3.0"></a>
  <a href="https://github.com/zed-industries/zed/tree/main/crates/gpui"><img src="https://img.shields.io/badge/Rust-GPUI-FF7A66" alt="Rust, GPUI"></a>
</p>

<p align="center">
  <a href="../../releases/latest"><b>Download</b></a> •
  <a href="#funktionen">Funktionen</a> •
  <a href="#bilder">Bilder</a> •
  <a href="#welcher-server">Server</a> •
  <a href="#selbst-bauen">Selbst bauen</a> •
  <a href="#mitmachen">Mitmachen</a> •
  <a href="README.md">English</a>
</p>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/bilder/mail-dunkel.png">
  <img src="docs/bilder/mail-hell.png" alt="Posteingang mit einer geöffneten Mail">
</picture>

## Funktionen

| | |
| --- | --- |
| **Mails** | Ordner, Suche, Regeln, Kategorien, Fahnen, geteilte Postfächer, später senden, Senden zurückholen |
| **Kalender** | Serien, Einladungen, Kalender von Kollegen, „Da können alle“ |
| **Räume** | Freie Räume sehen und mit einem Klick in die Lücke buchen |
| **Tickets** | Zammad: lesen, antworten, zuweisen, interne Notizen |
| **Systeme** | Proxmox: Auslastung, Speicher und Backups im Blick |
| **Schnell** | Kein Browser als Unterbau. Auf einem aktuellen PC war das Fenster beim Messen in 0,14 Sekunden da |
| **Privat** | Keine Werbung, keine Statistik. Bilder aus dem Netz sind aus, bis du sie lädst. Einmal am Tag fragt DeskPulse bei GitHub nach einer neuen Fassung, das lässt sich abschalten |

Hell, dunkel und hoher Kontrast. Alles geht mit der Tastatur.

## Bilder

<table>
  <tr>
    <td width="50%"><picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/bilder/kalender-dunkel.png">
  <img src="docs/bilder/kalender-hell.png" alt="Kalender, Arbeitswoche">
</picture></td>
    <td width="50%"><picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/bilder/raeume-dunkel.png">
  <img src="docs/bilder/raeume-hell.png" alt="Räume und ihre freien Zeiten">
</picture></td>
  </tr>
  <tr>
    <td align="center">Kalender</td>
    <td align="center">Räume</td>
  </tr>
  <tr>
    <td><picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/bilder/tickets-dunkel.png">
  <img src="docs/bilder/tickets-hell.png" alt="Ein geöffnetes Ticket">
</picture></td>
    <td><picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/bilder/systeme-dunkel.png">
  <img src="docs/bilder/systeme-hell.png" alt="Server und Speicher">
</picture></td>
  </tr>
  <tr>
    <td align="center">Tickets</td>
    <td align="center">Systeme</td>
  </tr>
</table>

Alle Daten auf den Bildern sind erfunden.

## Download

1. **[DeskPulse.exe](../../releases/latest/download/DeskPulse.exe)** laden und starten. Eine Installation gibt es nicht.
2. Windows warnt beim ersten Start, weil die Datei nicht signiert ist. „Weitere Informationen“, dann „Trotzdem ausführen“.

Ob die Datei echt ist, zeigt ihre Prüfsumme. Sie muss zu [SHA256SUMS.txt](../../releases/latest/download/SHA256SUMS.txt) passen:

```powershell
Get-FileHash .\DeskPulse.exe
```

Jede Fassung wird von selbst geprüft. Ein Klick auf die Kachel zeigt den ganzen Bericht:

<a href="https://www.virustotal.com/gui/file/ab29fa26b48a5b8a532eb9df0489a81e65e5e3bf0089ac952875ecf14218b878"><img src="docs/bilder/virustotal.svg" width="360" alt="VirusTotal"></a>


Erst nur ansehen? Mit `.\DeskPulse.exe --demo` ist alles erfunden und nichts geht ins Netz.

> [!NOTE]
> DeskPulse ist neu und ein Hobbyprojekt. Lass dein bisheriges Mailprogramm am Anfang noch installiert. Entwickelt wird auf Windows 11, auf Windows 10 ist es noch nicht getestet.

## Welcher Server?

| Server | Geht über | Geprüft mit |
| --- | --- | --- |
| Exchange im eigenen Haus | EWS, Anmeldung über Windows | Exchange 2019 |
| Ohne Exchange | JMAP, Aufgaben über CalDAV | Stalwart 1.3.2 |
| Tickets | Zammad | erfundener Server |
| Systeme | Proxmox VE | erfundener Server |

Microsoft 365, Gmail und reines IMAP gehen nicht.

## Selbst bauen

Gebraucht werden [Rust](https://rustup.rs) und die Build Tools für Visual Studio mit „Desktopentwicklung mit C++“.

```powershell
git clone https://github.com/TrolloPassi/deskpulse-windows
cd deskpulse-windows
cargo run --release -- --demo
```

Aufbau, Schalter und Werkzeuge stehen in [docs/entwickeln.md](docs/entwickeln.md).

## Mitmachen

- **Fehler oder Wunsch?** [Issue öffnen](../../issues/new/choose)
- **Code beitragen?** Erst [CONTRIBUTING.md](CONTRIBUTING.md) lesen. KI ist erlaubt, wenn du es dazuschreibst und jede Zeile verstehst.
- **Sicherheitslücke?** Bitte nicht öffentlich, sondern so: [SECURITY.md](SECURITY.md)

## Lizenz

[GPL-3.0](LICENSE). Fremde Teile und ihre Lizenzen stehen in [app/lizenzen.txt](app/lizenzen.txt).

DeskPulse gehört nicht zu Microsoft, Zammad, Proxmox oder Stalwart. Alle Marken gehören ihren Inhabern.
