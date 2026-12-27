<p align="center">
  <img src="docs/bilder/logo.png" width="112" alt="DeskPulse logo">
</p>

<h1 align="center">DeskPulse for Windows</h1>

<p align="center">
  Mail, calendar, room booking, tickets and servers in one fast app.<br>
  With or without Exchange.
</p>

<p align="center">
  <a href="https://github.com/TrolloPassi/deskpulse-windows/actions/workflows/pruefen.yml"><img src="https://github.com/TrolloPassi/deskpulse-windows/actions/workflows/pruefen.yml/badge.svg?branch=main" alt="CI"></a>
  <a href="../../releases/latest"><img src="https://img.shields.io/badge/Version-1.0.0-2438A8" alt="Version 1.0.0"></a>
  <a href="#download"><img src="https://img.shields.io/badge/Windows-10%20%7C%2011-2438A8" alt="Windows 10 | 11"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/License-GPL--3.0-2438A8" alt="GPL-3.0"></a>
  <a href="https://github.com/zed-industries/zed/tree/main/crates/gpui"><img src="https://img.shields.io/badge/Rust-GPUI-FF7A66" alt="Rust, GPUI"></a>
</p>

<p align="center">
  <a href="../../releases/latest"><b>Download</b></a> •
  <a href="#features">Features</a> •
  <a href="#screenshots">Screenshots</a> •
  <a href="#supported-servers">Servers</a> •
  <a href="#build-from-source">Build</a> •
  <a href="#contributing">Contributing</a> •
  <a href="README.de.md">Deutsch</a>
</p>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/bilder/mail-dunkel.png">
  <img src="docs/bilder/mail-hell.png" alt="Inbox with an open message">
</picture>

## Features

| | |
| --- | --- |
| **Mail** | Folders, search, rules, categories, flags, shared mailboxes, send later, undo send |
| **Calendar** | Recurring events, invitations, colleagues' calendars, find a time that suits everyone |
| **Rooms** | See which rooms are free and book a gap with one click |
| **Tickets** | Zammad: read, reply, assign, internal notes |
| **Systems** | Proxmox: load, storage and backups at a glance |
| **Fast** | No browser as its foundation. The window opened in 0.14 seconds when measured on a current PC |
| **Private** | No ads, no analytics. Remote images stay off until you load them. Once a day DeskPulse asks GitHub for a new version, which you can turn off |

Light, dark and high contrast. Everything works from the keyboard.

> [!IMPORTANT]
> The app itself is in German for now. English is planned for version 1.1.0.

## Screenshots

<table>
  <tr>
    <td width="50%"><picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/bilder/kalender-dunkel.png">
  <img src="docs/bilder/kalender-hell.png" alt="Calendar, work week">
</picture></td>
    <td width="50%"><picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/bilder/raeume-dunkel.png">
  <img src="docs/bilder/raeume-hell.png" alt="Rooms and their free slots">
</picture></td>
  </tr>
  <tr>
    <td align="center">Calendar</td>
    <td align="center">Rooms</td>
  </tr>
  <tr>
    <td><picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/bilder/tickets-dunkel.png">
  <img src="docs/bilder/tickets-hell.png" alt="An open ticket">
</picture></td>
    <td><picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/bilder/systeme-dunkel.png">
  <img src="docs/bilder/systeme-hell.png" alt="Servers and storage">
</picture></td>
  </tr>
  <tr>
    <td align="center">Tickets</td>
    <td align="center">Systems</td>
  </tr>
</table>

All data in the screenshots is made up.

## Download

1. Get **[DeskPulse.exe](../../releases/latest/download/DeskPulse.exe)** and run it. There is no installer.
2. Windows warns on first start because the file is not signed. Choose "More info", then "Run anyway".

To check that the file is genuine, compare its hash with [SHA256SUMS.txt](../../releases/latest/download/SHA256SUMS.txt):

```powershell
Get-FileHash .\DeskPulse.exe
```

Every release is scanned automatically. Click the tile for the full report:

<a href="https://www.virustotal.com/gui/file/ab29fa26b48a5b8a532eb9df0489a81e65e5e3bf0089ac952875ecf14218b878"><img src="docs/bilder/virustotal.svg" width="360" alt="VirusTotal"></a>


Just want to look around? `.\DeskPulse.exe --demo` uses made-up data and never touches the network.

> [!NOTE]
> DeskPulse is new and a hobby project. Keep your current mail app installed at first. It is developed on Windows 11 and not yet tested on Windows 10.

## Supported servers

| Server | Protocol | Tested with |
| --- | --- | --- |
| Exchange on-premises | EWS, Windows sign-in | Exchange 2019 |
| Without Exchange | JMAP, tasks via CalDAV | Stalwart 1.3.2 |
| Tickets | Zammad | mock server |
| Systems | Proxmox VE | mock server |

Microsoft 365, Gmail and plain IMAP are not supported.

## Build from source

You need [Rust](https://rustup.rs) and the Visual Studio Build Tools with "Desktop development with C++".

```powershell
git clone https://github.com/TrolloPassi/deskpulse-windows
cd deskpulse-windows
cargo run --release -- --demo
```

## Contributing

- **Found a bug or missing something?** [Open an issue](../../issues/new/choose)
- **Want to contribute code?** Read [CONTRIBUTING.md](CONTRIBUTING.md) first. AI is fine if you say so and understand every line.
- **Found a vulnerability?** Please report it privately, see [SECURITY.md](SECURITY.md)

## License

[GPL-3.0](LICENSE). Third-party components and their licenses are listed in [app/lizenzen.txt](app/lizenzen.txt).

DeskPulse is not affiliated with Microsoft, Zammad, Proxmox or Stalwart. All trademarks belong to their owners.
