# DeskPulse für Windows

Mails, Kalender, Räume, Tickets und Systeme in einem schnellen Windows-Programm. Geschrieben in Rust mit [GPUI](https://github.com/zed-industries/gpui).

**Beta.** Noch nicht als einziges Mailprogramm benutzen.

- **Exchange 2019** über EWS, die Anmeldung kommt von Windows
- **Ohne Exchange** über JMAP, Aufgaben über CalDAV. Geprüft mit [Stalwart](https://stalw.art)
- Kalender mit Raumbuchung, Serien, Einladungen und Kalendern von Kollegen
- Tickets aus Zammad, Server aus Proxmox
- Keine Werbung, keine Statistik. DeskPulse spricht nur mit den Servern, die du einträgst oder die deine Firma vorgibt

## Ausprobieren

Gebraucht werden [Rust](https://rustup.rs) und die Build Tools für Visual Studio mit „Desktopentwicklung mit C++“.

```
cargo run --release -- --demo
```

Damit ist alles erfunden und nichts geht ins Netz.

## Mitmachen

Fehler und Wünsche gern als [Issue](../../issues), Code als Pull Request. Vorher bitte [CONTRIBUTING.md](CONTRIBUTING.md) lesen. Sicherheitslücken bitte **nicht** öffentlich melden, siehe [SECURITY.md](SECURITY.md).

Mehr dazu: [Entwickeln](docs/entwickeln.md), [Sicherheitsprüfung](docs/sicherheitspruefung.md).

## In English

DeskPulse is a mail, calendar, room booking and ticket client for Windows, written in Rust. It talks to Exchange 2019 (EWS) and to servers with JMAP. The app and the code comments are in German. Issues and pull requests in English are welcome.

## Lizenz

[GPL-3.0](LICENSE). Fremde Teile und ihre Lizenzen stehen in [app/lizenzen.txt](app/lizenzen.txt). DeskPulse gehört nicht zu Microsoft. Outlook, Exchange und Windows sind Marken von Microsoft.
