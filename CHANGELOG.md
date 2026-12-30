# Changelog

## Unreleased

- **Signatures like in Outlook.** Create several with a name: bold, italic, colors, links and your logo. Pick one for new messages and one for replies, separately for each mailbox, and switch while you write. If you change the sender, the signature changes with it
- "Import from Outlook" brings over the signatures from this PC, with links and logo. Tables become plain text
- Your current signature stays, in the same places as before
- **Printing like in Outlook.** A print button above your mail opens the preview. Next to it you pick printer, copies, pages and portrait or landscape. Works for the calendar too
- The print preview is sharp, and DeskPulse no longer crashes in the background when you close it after a preview
- **Write mail in its own window.** A button next to "Discard" moves the message out, so the list and calendar stay visible. Under "Settings", "Mail" you can make it always start that way
- **Numbered lists.** The next number comes by itself. Add or delete a line in the middle and the rest counts on
- DeskPulse asks before it deletes or archives. Press Enter to confirm, or turn it off under "Settings", "Mail"
- Numbered lists in mail you answer keep their numbers, before they turned into dots
- File icons next to attachments are sharp at every size
- **HCL Domino, as an experiment.** Mail, search, address book, shared mailboxes, calendar and answering invitations, over the HCL Domino REST API. **Nobody has tried it with a real Domino server yet,** only with a mock one. Please start with a test mailbox, not your everyday one, and [tell us](https://github.com/TrolloPassi/deskpulse-windows/issues) what works and what doesn't. If you don't use Domino, nothing changes

Known limits with Domino: no inviting others, no creating repeating or all-day events, no categories and no sending later.

## 1.3.0

- **A new first start.** DeskPulse welcomes you and gets your mailbox: on its own if your company uses Exchange, otherwise with your email address and password. You can also look around with made-up mail first
- **Gmail, iCloud, GMX, WEB.DE and any other mailbox with IMAP and SMTP.** Later you find it under "Settings", "Accounts", "Mail server". Gmail and iCloud need an app password, GMX and WEB.DE only after you allow IMAP in the mailbox settings in the browser
- **DeskPulse finds the mail server by itself,** also for your own domain. If the entry points to a server under a different domain, it asks before your password goes there
- Send a problem report straight from the app. You see all of it first, and it is not made public
- The newest mails and the ones next to the open mail are loaded ahead, so they open at once
- New mail shows up right away if the server supports it (IDLE)
- The connection is always encrypted, and DeskPulse refuses servers whose certificate Windows doesn't trust

Known limits over IMAP: mail only, no calendar or contacts yet, and no sending later. Outlook.com and Microsoft 365 do not work yet, sign-in with Microsoft and Google comes in a later version.

## 1.2.2

- **Just mail and calendar if that's all you need.** Tickets and Systems (servers, remote access, websites) are now off at first. Turn them on under "Settings", "Accounts". If you have already set them up, they stay on. While they are off, DeskPulse doesn't connect to them
- **Mailboxes with their own user.** If a shared mailbox needs a different user name and password, Windows now asks for them, as it does with Outlook. The mailbox then works like any other: read, reply, search, new mail right away
- If you like, Windows remembers the password, encrypted. A wrong one is only tried once, so the account doesn't get locked

Known limit: mail can't be moved between two mailboxes that have different users.

## 1.2.1

Only fixes, most of them for large companies.

- **A mail you are writing survives a crash or power failure.** It opens again at the next start
- **Your mail is there the moment the app opens.** It comes from this PC first, the server joins a moment later
- New mail in shared mailboxes shows up right away instead of every two minutes, for up to five of them
- The newest unread mail is already loaded when you click it
- New mail shows up without a gap when Exchange closes the connection, which it does every half hour, and right after the PC wakes up
- Offline mail: once the 3 GB are full, new mail replaces the oldest instead of being left out. Lost files are fetched again
- Stays small when it runs for weeks: the text of opened mails no longer piles up in memory
- On a Windows Server, where many people share one disk, offline mail is off unless you turn it on
- In companies with several domains, colleagues from the other ones are no longer treated as strangers, and the address book and room list include everyone
- Opening a meeting with hundreds of guests no longer blocks everything else
- Asks the server far less often while nobody is looking
- Company IT can switch offline mail and the update check on or off for everyone, see the README
- More room for deeply nested windows, so security software that hooks into the app is less likely to crash it
- Goes easy on busy mail servers and waits when Exchange asks for it
- Works in companies with thousands of rooms and very large address books
- A draft you changed on another device no longer shows its old text
- Moving a mail back and forth several times could make the app hang
- Some messages were German in the English app

## 1.2.0

- **Remote Desktop inside the app:** Windows PCs open right in DeskPulse, several at once in tabs, each with an x to close it. All your computers stay on the left
- **SSH in the same tabs**, with your installed PuTTY. Without PuTTY, SSH opens in the terminal as before
- Full screen, sound, text clipboard in both directions, and the picture follows the size of the window
- Passwords are only asked for when you connect. If you like, Windows remembers them encrypted
- A PC with an unknown or changed certificate is only opened after you say yes
- **Import from Royal TS:** folders, names, addresses, ports and users from a `.rtsz` file. Passwords are not included

Known limits:

- Remote Desktop has only run against a Linux test server so far, not against a real Windows PC. Sound, clipboard and the AltGr key are untested. [Tell us how it goes](https://github.com/TrolloPassi/deskpulse-windows/issues)
- The import has only seen files we made ourselves, not one saved by Royal TS
- The file is not signed, so Windows warns on first start

## 1.1.0

- **English:** the whole app is now available in English and German. It follows the language of Windows. Change it under "Settings", "General".
- Search understands `from:`, `subject:`, `has:attachment`, `since:`, `until:` and `in:` next to the German words
- Dates can be typed the English way too, such as "Dec 24" or "2:30 pm"

## 1.0.0

The first release.

- **Mail:** folders, search, rules, categories, flags, drafts, shared mailboxes, out of office, send later and undo send
- **Calendar:** recurring events, invitations, colleagues' and shared calendars, free slots for everyone
- **Rooms:** see what is free and book it right away
- **Tickets and systems:** Zammad and Proxmox
- **With Exchange** via EWS and Windows sign-in, **without Exchange** via JMAP and CalDAV
- A notice when GitHub has a new version. Turn it off under "Einstellungen", "Allgemein"

Known limits:

- The app is in German. English is planned for 1.1.0.
- The file is not signed, so Windows warns on first start.
- Tested with Exchange 2019 in a test environment and Stalwart 1.3.2. Zammad and Proxmox have only run against mock servers so far.
- Not tested on Windows 10. No S/MIME, Microsoft 365, Gmail or IMAP.
