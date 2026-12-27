# Changelog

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
