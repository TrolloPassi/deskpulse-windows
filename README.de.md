<p align="center">
  <img src="docs/bilder/logo.png" width="112" alt="DeskPulse Logo">
</p>

<h1 align="center">DeskPulse für Windows</h1>

<p align="center">
  <b>Der schnelle Ersatz für Outlook. Für Exchange, iCloud, Gmail, GMX und jedes Postfach mit IMAP.</b><br>
  Mails, Kalender, Räume, Kontakte und Aufgaben. Tickets, Server und Fernzugriff, wenn du sie willst.
</p>

<p align="center">
  <a href="../../releases/latest"><img src="docs/bilder/schild-release-de.png" width="185" alt="Download"></a>
  <a href="#download"><img src="docs/bilder/schild-windows.png" width="122" alt="Windows 10 | 11"></a>
  <a href="LICENSE"><img src="docs/bilder/schild-lizenz-de.png" width="116" alt="GPL-3.0"></a>
  <a href="https://github.com/zed-industries/zed/tree/main/crates/gpui"><img src="docs/bilder/schild-rust.png" width="91" alt="Rust, GPUI"></a>
</p>

<p align="center">
  <a href="https://apps.microsoft.com/detail/9NNN2TL64PRM"><img src="docs/bilder/store-de.png" width="360" alt="DeskPulse Central im Microsoft Store laden"></a>
</p>

<p align="center">
  <a href="../../releases/latest"><b>Download</b></a> •
  <a href="https://deskpulse.passitech.de/de/"><b>Webseite</b></a> •
  <a href="https://deskpulse.passitech.de/de/demo/"><b>Im Browser ausprobieren</b></a> •
  <a href="#funktionen">Funktionen</a> •
  <a href="#bilder">Bilder</a> •
  <a href="#welcher-server">Server</a> •
  <a href="#selbst-bauen">Selbst bauen</a> •
  <a href="#mitmachen">Mitmachen</a> •
  <a href="README.md">English</a>
</p>

<img src="docs/bilder/mail-de.png" alt="Posteingang mit einer geöffneten Mail">

## Funktionen

| | |
| --- | --- |
| **Mails** | Ordner, Unterhaltungen, Suche, Regeln, Kategorien, Fahnen, geteilte Postfächer (auch mit eigenem Benutzer und Passwort), Abwesenheit |
| **Schreiben** | Auf Wunsch im eigenen Fenster, nummerierte Listen, später senden, Senden zurückholen, Textbausteine, Signaturen mit Logo und Links je Postfach, Rechtschreibung auf dem PC, Hinweis bei fehlendem Anhang |
| **Kalender** | Serien, Einladungen, Kalender von Kollegen, „Da können alle“ |
| **Räume** | Freie Räume sehen und mit einem Klick in die Lücke buchen |
| **Aufgaben und Kontakte** | Aufgaben mit Termin, Adressbuch samt Verzeichnis der Firma |
| **Tickets** | Zammad: lesen, antworten, zuweisen, interne Notizen, Checklisten, Makros, Zeiterfassung |
| **Server** | Proxmox: Auslastung, Speicher und Backups im Blick, VMs starten und stoppen, Snapshots |
| **Fernzugriff** | Windows-PCs öffnen direkt in der App mit Remotedesktop (RDP), mehrere in Reitern, mit Vollbild und Ton. SSH-Server öffnen in denselben Reitern, wenn PuTTY installiert ist, sonst im Terminal. Deine Liste kommt per Import aus Royal TS |
| **Webseiten** | Prüft jede Minute, ob deine Seiten antworten, und warnt, bevor ein Zertifikat abläuft |
| **Schnell** | Kein Browser als Unterbau. Auf einem aktuellen PC war das Fenster beim Messen in 0,14 Sekunden da |
| **Privat** | Keine Werbung, keine Statistik. Bilder aus dem Netz sind aus, bis du sie lädst. Einmal am Tag fragt DeskPulse bei GitHub nach einer neuen Fassung, das lässt sich abschalten. [Datenschutz (englisch)](PRIVACY.md) |

Am Anfang siehst du nur Mails und Kalender. Tickets und Systeme (Server, Fernzugriff, Webseiten) schaltest du unter „Einstellungen“, „Zugänge“ dazu.

Deutsch und Englisch. Hell, dunkel und hoher Kontrast. Alles geht mit der Tastatur.

## Bilder

<table>
  <tr>
    <td width="50%"><img src="docs/bilder/kalender-de.png" alt="Kalender, Arbeitswoche"></td>
    <td width="50%"><img src="docs/bilder/raeume-de.png" alt="Räume und ihre freien Zeiten"></td>
  </tr>
  <tr>
    <td align="center">Kalender</td>
    <td align="center">Räume</td>
  </tr>
  <tr>
    <td><img src="docs/bilder/tickets-de.png" alt="Ein geöffnetes Ticket"></td>
    <td><img src="docs/bilder/systeme-de.png" alt="Server und Speicher"></td>
  </tr>
  <tr>
    <td align="center">Tickets</td>
    <td align="center">Server</td>
  </tr>
  <tr>
    <td colspan="2" align="center"><img src="docs/bilder/fernzugriff-de.png" width="50%" alt="Liste der Rechner für Remotedesktop und SSH"></td>
  </tr>
  <tr>
    <td colspan="2" align="center">Fernzugriff</td>
  </tr>
</table>

Alle Daten auf den Bildern sind erfunden.

## Download

**Aus dem [Microsoft Store](https://apps.microsoft.com/detail/9NNN2TL64PRM):** Dort heißt die App „DeskPulse Central“. Windows hält sie aktuell und warnt nicht. Neue Fassungen kommen ein paar Tage später als hier.

**Als einzelne Datei:**

1. **[DeskPulse.exe](../../releases/latest/download/DeskPulse.exe)** laden und starten. Eine Installation gibt es nicht.
2. Windows warnt beim ersten Start, weil die Datei nicht signiert ist. „Weitere Informationen“, dann „Trotzdem ausführen“.

Ob die Datei echt ist, zeigt ihre Prüfsumme. Sie muss zu [SHA256SUMS.txt](../../releases/latest/download/SHA256SUMS.txt) passen:

```powershell
Get-FileHash .\DeskPulse.exe
```

Jede Fassung wird von selbst geprüft. Ein Klick auf die Kachel zeigt den ganzen Bericht:

<a href="https://www.virustotal.com/gui/file/fc2a448ac8e1a619f886b44a0e553c269e9cdfca4d8fa042bce5191570b48bb7"><img src="docs/bilder/virustotal.svg" width="360" alt="VirusTotal"></a>


Erst nur ansehen? Mit `.\DeskPulse.exe --demo` ist alles erfunden und nichts geht ins Netz.

> [!NOTE]
> DeskPulse ist neu und ein Hobbyprojekt. Lass dein bisheriges Mailprogramm am Anfang noch installiert.

### Für die Firmen-IT

Zwei Einstellungen lassen sich für alle festlegen, etwa mit einer Gruppenrichtlinie. Es sind `DWORD`-Werte unter `HKLM\SOFTWARE\Policies\DeskPulse`, sie gelten ab dem nächsten Start:

| Wert | 0 | 1 |
|---|---|---|
| `OfflineMail` | Auf dem PC bleiben keine Mails, vorhandene werden gelöscht | Die letzten 6 Monate liegen verschlüsselt auf dem PC |
| `UpdateCheck` | Fragt GitHub nie nach einer neuen Fassung | Fragt einmal am Tag |

## Welcher Server?

| Server | Geht über | Geprüft mit |
| --- | --- | --- |
| Exchange im eigenen Haus | EWS, Anmeldung über Windows | Exchange 2019 |
| Ohne Exchange | JMAP, Aufgaben über CalDAV | Stalwart 1.3.2 |
| iCloud, Gmail, GMX, WEB.DE und andere | IMAP und SMTP, nur Mails | Stalwart 1.3.2, Lesen mit iCloud und Gmail |
| HCL Domino (Versuch) | Domino REST API | nur nachgestellter Server, noch nicht mit einem echten Server geprüft |
| Tickets | Zammad | erfundener Server |
| Server | Proxmox VE | erfundener Server |
| Fernzugriff | RDP direkt in der App, SSH mit PuTTY oder dem Programm von Windows | |

Gib deine Mailadresse ein, DeskPulse findet den Server. Gmail und iCloud brauchen ein App-Passwort. Bei GMX und WEB.DE erlaubst du vorher IMAP in den Einstellungen des Postfachs im Browser.

HCL Domino ist ein Versuch, noch nicht mit einem echten Server geprüft. Der Domino-Admin muss die Domino REST API einschalten. Danach schreibst du `domino://` vor den Server, etwa `domino://mail.firma.example`. Serien, ganze Tage und Termine mit Gästen sind dort nur lesbar. Hast du einen Domino-Server, zeigt [diese Liste](docs/entwickeln.md#mit-einem-echten-domino-prüfen), wie du es mit einem eigenen Testpostfach prüfst.

Microsoft 365 und Outlook.com gehen noch nicht, siehe [Kommt noch](#kommt-noch).

## Kommt noch

- **Microsoft 365 und Outlook.com**
- **Anmelden mit Google** statt App-Passwort, dazu Google Kalender

Ohne Termin, das hier ist ein Hobby. Magst du helfen? Fang mit einer [leichten Aufgabe](../../issues?q=is%3Aissue+is%3Aopen+label%3A%22good+first+issue%22) an oder [teste etwas, das wir nicht können](../../issues?q=is%3Aissue+is%3Aopen+label%3A%22help+wanted%22).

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
