# Privacy

DeskPulse is a hobby project. There is no DeskPulse account, and no DeskPulse server except a small one that takes the problem reports you choose to send. The developer does not receive your mail, your events, your passwords or any usage data.

## Where the app connects to

- **The servers you set up:** your mail and calendar server, Zammad, Proxmox, computers you open with Remote Desktop or SSH. In a Windows domain the app can find the mail server on its own.
- **Your email provider, while you set up a mailbox.** To find the server, the app asks DNS and your provider's website about the part of your address after the @. It never sends the address itself, and it asks no other directory. If the entry points to a server under a different domain, you confirm it before your password goes there.
- **Google or Microsoft, if you sign in in the browser.** They ask for your password on their own page, DeskPulse never sees it. The app gets a token, keeps it in Windows Credential Manager and sends it only to that provider. With Google it lets the app read and send your mail. With Microsoft it also covers your calendar, contacts, tasks, mailbox settings and the people you write to. All of it goes straight between this PC and the provider. You can withdraw access at any time in your Google or Microsoft account.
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

Nothing is sent on its own. "Report a problem" gives you two ways:

- **Send to DeskPulse** shows the whole report first, and only a second click sends it. It contains what you wrote, the version of DeskPulse and Windows, a few display settings and, if you leave it ticked, the technical log. It goes through a small service at Cloudflare into a private GitHub repository that only the developer and the tools they use to sort reports can read. The service does not store the report or your IP address. It uses the address briefly to limit how many reports arrive, and Cloudflare sees it like any website does. To have a report deleted, tell the developer its number.
- **Open as message** opens a mail that you can read and change before you send it to someone yourself.

## Components from others

HTML mails are shown with Microsoft Edge WebView2, which is part of Windows. Microsoft describes its data processing in the [Microsoft privacy statement](https://privacy.microsoft.com/privacystatement). Your mail, ticket and server providers have their own rules.

## Questions

Open an [issue](https://github.com/TrolloPassi/deskpulse-windows/issues). For anything confidential use [private reporting](https://github.com/TrolloPassi/deskpulse-windows/security/advisories/new).

---

**Kurz auf Deutsch:** DeskPulse sammelt nichts. Einen eigenen Server gibt es nur für Fehlermeldungen, die du selbst abschickst und vorher ganz siehst. Die App spricht nur mit den Servern und Webseiten, die du einträgst, und fragt einmal am Tag bei GitHub nach einer neuen Fassung. Das lässt sich abschalten. Passwörter liegen in der Anmeldeinformationsverwaltung von Windows, Mails zum Lesen ohne Verbindung und angefangene Mails verschlüsselt auf deinem PC.
