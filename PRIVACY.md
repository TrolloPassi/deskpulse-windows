# Privacy

DeskPulse is a hobby project. There is no DeskPulse server and no DeskPulse account. The developer does not receive your mail, your events, your passwords or any usage data.

## Where the app connects to

- **The servers you set up:** your mail and calendar server, Zammad, Proxmox, computers you open with Remote Desktop or SSH. In a Windows domain the app can find the mail server on its own.
- **Websites you add** to the website check, once a minute.
- **GitHub, once a day,** to ask whether there is a new version. GitHub sees your IP address. Turn it off under "Settings", "General". The version from the Microsoft Store does not need this.
- **Pictures in mails,** only after you choose to load them. The sender can then see that you opened the mail.
- Links open in your browser.

## What stays on your PC

- **Settings** in your Windows user folder.
- **Passwords and tokens** in Windows Credential Manager.
- **Mail of the last 6 months,** so you can read it offline. Windows encrypts the files for your account. Turning this off in the settings deletes them.
- **A mail you are still writing,** so it is not lost if the PC crashes. Encrypted the same way, and deleted once the mail is sent or saved.
- **A technical log** with function names, times, counts and error types. It contains no names, subjects or search words, is deleted after seven days and can be turned off.

Spell checking happens on your PC.

## Reporting a problem

"Report a problem" opens a mail that you can read and change first. Nothing is sent on its own.

## Components from others

HTML mails are shown with Microsoft Edge WebView2, which is part of Windows. Microsoft describes its data processing in the [Microsoft privacy statement](https://privacy.microsoft.com/privacystatement). Your mail, ticket and server providers have their own rules.

## Questions

Open an [issue](https://github.com/TrolloPassi/deskpulse-windows/issues). For anything confidential use [private reporting](https://github.com/TrolloPassi/deskpulse-windows/security/advisories/new).

---

**Kurz auf Deutsch:** DeskPulse hat keinen eigenen Server und sammelt nichts. Die App spricht nur mit den Servern und Webseiten, die du einträgst, und fragt einmal am Tag bei GitHub nach einer neuen Fassung. Das lässt sich abschalten. Passwörter liegen in der Anmeldeinformationsverwaltung von Windows, Mails zum Lesen ohne Verbindung und angefangene Mails verschlüsselt auf deinem PC.
