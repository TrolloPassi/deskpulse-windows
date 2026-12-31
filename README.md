<p align="center">
  <img src="docs/bilder/logo.png" width="112" alt="DeskPulse logo">
</p>

<h1 align="center">DeskPulse for Windows</h1>

<p align="center">
  <b>A fast, native replacement for Outlook. For Exchange, iCloud, Gmail, GMX and any mailbox with IMAP.</b><br>
  Mail, calendar, rooms, contacts and tasks. Tickets, servers and remote access if you want them.
</p>

<p align="center">
  <a href="../../releases/latest"><img src="docs/bilder/schild-release.png" width="166" alt="Download"></a>
  <a href="#download"><img src="docs/bilder/schild-windows.png" width="122" alt="Windows 10 | 11"></a>
  <a href="LICENSE"><img src="docs/bilder/schild-lizenz.png" width="122" alt="GPL-3.0"></a>
  <a href="https://github.com/zed-industries/zed/tree/main/crates/gpui"><img src="docs/bilder/schild-rust.png" width="91" alt="Rust, GPUI"></a>
</p>

<p align="center">
  <a href="https://apps.microsoft.com/detail/9NNN2TL64PRM"><img src="docs/bilder/store.png" width="360" alt="Get DeskPulse Central in the Microsoft Store"></a>
</p>

<p align="center">
  <a href="../../releases/latest"><b>Download</b></a> •
  <a href="https://deskpulse.passitech.de"><b>Website</b></a> •
  <a href="https://deskpulse.passitech.de/demo/"><b>Try it in the browser</b></a> •
  <a href="#features">Features</a> •
  <a href="#screenshots">Screenshots</a> •
  <a href="#supported-servers">Servers</a> •
  <a href="#build-from-source">Build</a> •
  <a href="#contributing">Contributing</a> •
  <a href="README.de.md">Deutsch</a>
</p>

<img src="docs/bilder/rundgang.gif" alt="A tour of the app: start page, mail, calendar, rooms, tickets and servers">

Try it without an account: `DeskPulse.exe --demo` shows everything with made-up data.

## Features

| | |
| --- | --- |
| **Mail** | Folders, conversations, search, rules, categories, flags, shared mailboxes (also those with their own user and password), out of office |
| **Writing** | In its own window if you like, numbered lists, send later, undo send, text snippets, signatures with logo and links for each mailbox, spell check on your PC, a reminder when the attachment is missing |
| **Calendar** | Recurring events, invitations, colleagues' calendars, find a time that suits everyone |
| **Rooms** | See which rooms are free and book a gap with one click |
| **Tasks and contacts** | Tasks with due dates, an address book that includes your company's directory |
| **Tickets** | Zammad: read, reply, assign, internal notes, checklists, macros, time tracking |
| **Servers** | Proxmox: load, storage and backups at a glance, start and stop VMs, take snapshots |
| **Remote access** | Windows PCs open right in the app with Remote Desktop (RDP), several in tabs, with full screen and sound. SSH servers open in the same tabs if PuTTY is installed, otherwise in a terminal. Import your list from Royal TS |
| **Websites** | Checks every minute whether your sites respond and warns before a certificate expires |
| **Fast** | No browser as its foundation. The window opened in 0.14 seconds when measured on a current PC |
| **Private** | No ads, no analytics. Remote images stay off until you load them. Once a day DeskPulse asks GitHub for a new version, which you can turn off. [Privacy](PRIVACY.md) |

At first you only see mail and calendar. Turn on tickets and systems (servers, remote access, websites) under "Settings", "Accounts".

English and German. Light, dark and high contrast. Everything works from the keyboard.

## Screenshots

<table>
  <tr>
    <td width="50%"><img src="docs/bilder/kalender.png" alt="Calendar, work week"></td>
    <td width="50%"><img src="docs/bilder/raeume.png" alt="Rooms and their free slots"></td>
  </tr>
  <tr>
    <td align="center">Calendar</td>
    <td align="center">Rooms</td>
  </tr>
  <tr>
    <td><img src="docs/bilder/tickets.png" alt="An open ticket"></td>
    <td><img src="docs/bilder/systeme.png" alt="Servers and storage"></td>
  </tr>
  <tr>
    <td align="center">Tickets</td>
    <td align="center">Servers</td>
  </tr>
  <tr>
    <td colspan="2" align="center"><img src="docs/bilder/fernzugriff.png" width="50%" alt="List of computers for Remote Desktop and SSH"></td>
  </tr>
  <tr>
    <td colspan="2" align="center">Remote access</td>
  </tr>
</table>

All data in the screenshots is made up.

## Download

**From the [Microsoft Store](https://apps.microsoft.com/detail/9NNN2TL64PRM):** the app is called "DeskPulse Central" there. Windows keeps it up to date and shows no warning. New versions arrive a few days later than here.

**As a single file:**

1. Get **[DeskPulse.exe](../../releases/latest/download/DeskPulse.exe)** and run it. There is no installer.
2. Windows warns on first start because the file is not signed. Choose "More info", then "Run anyway".

To check that the file is genuine, compare its hash with [SHA256SUMS.txt](../../releases/latest/download/SHA256SUMS.txt):

```powershell
Get-FileHash .\DeskPulse.exe
```

Every release is scanned automatically. Click the tile for the full report:

<a href="https://www.virustotal.com/gui/file/fc2a448ac8e1a619f886b44a0e553c269e9cdfca4d8fa042bce5191570b48bb7"><img src="docs/bilder/virustotal.svg" width="360" alt="VirusTotal"></a>


Just want to look around? `.\DeskPulse.exe --demo` uses made-up data and never touches the network.

> [!NOTE]
> DeskPulse is new and a hobby project. Keep your current mail app installed at first.

### For company IT

Two settings can be fixed for everyone, for example with a group policy. They are `DWORD` values under `HKLM\SOFTWARE\Policies\DeskPulse` and apply at the next start:

| Value | 0 | 1 |
|---|---|---|
| `OfflineMail` | No mail is kept on the PC, existing copies are deleted | The last 6 months stay encrypted on the PC |
| `UpdateCheck` | Never asks GitHub for a new version | Asks once a day |

## Supported servers

| Server | Protocol | Tested with |
| --- | --- | --- |
| Exchange on-premises | EWS, Windows sign-in | Exchange 2019 |
| Without Exchange | JMAP, tasks via CalDAV | Stalwart 1.3.2 |
| iCloud, Gmail, GMX, WEB.DE and others | IMAP and SMTP, mail only | Stalwart 1.3.2, reading with iCloud and Gmail |
| HCL Domino (experimental) | Domino REST API | mock server only, not yet tested with a real server |
| Tickets | Zammad | mock server |
| Servers | Proxmox VE | mock server |
| Remote access | RDP inside the app, SSH with PuTTY or the program built into Windows | |

Enter your email address and DeskPulse finds the server. Gmail and iCloud need an app password. For GMX and WEB.DE, first allow IMAP in the mailbox settings in the browser.

HCL Domino is an experiment and has not been tested with a real server yet. Your Domino admin has to switch on the Domino REST API. Then put `domino://` in front of the server, for example `domino://mail.firma.example`. Recurring events, all-day events and events with guests are read-only there. If you have a Domino server, [this checklist](docs/entwickeln.md#mit-einem-echten-domino-prüfen) (in German) shows how to test it with a mailbox of its own.

Microsoft 365 and Outlook.com do not work yet, see [Coming soon](#coming-soon).

## Coming soon

- **Microsoft 365 and Outlook.com**
- **Sign in with Google** instead of an app password, and Google Calendar

No dates, this is a hobby project. Want to help? Start with a [good first issue](../../issues?q=is%3Aissue+is%3Aopen+label%3A%22good+first+issue%22) or [test something we cannot](../../issues?q=is%3Aissue+is%3Aopen+label%3A%22help+wanted%22).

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
