# DeskPulse entwickeln

Eine Probe in Rust mit GPUI: Startseite, Mails und Kalender mit Raumbuchung. Ohne Schalter ist alles erfunden, mit `--echt` ist es das eigene Postfach auf Exchange oder auf einem anderen Mailserver. Dann sind Senden, Löschen und Verschieben echt. Mails und Kalender sind aufgebaut, wie man es aus Outlook kennt. Sie ist nur für die Arbeit: kein Zuhause, kein Smart Home, kein Strom. Ohne `--echt` geht nichts ins Netz.

- `kern/`: Daten und Logik, kennt GPUI nicht.
- `konto/`: Verbindung zu Exchange (EWS) und zu Mailservern ohne Exchange (JMAP mit Aufgaben über CalDAV, Microsoft Graph, sonst IMAP und SMTP).
- `fern/`: Remotedesktop mit FreeRDP. `bruecke/` ist C, `src/draht.rs` die einzige Stelle, die damit spricht.
- `app/`: nur die Anzeige. `build.rs` erzeugt Farben, Größen, Federn und Symbole aus `design/tokens.json`.

## Bauen und starten

Gebraucht werden Rust ([rustup.rs](https://rustup.rs)) und die „Build Tools für Visual Studio“ mit „Desktopentwicklung mit C++“ samt Windows SDK. Dann in PowerShell:

```
cargo test --release
cargo run --release
```

| Schalter | Wirkung |
| --- | --- |
| `--aussehen hell`, `dunkel`, `kontrast` | statt der Einstellung von Windows |
| `--sprache en`, `de` | statt der Sprache von Windows |
| `--echt` | eigenes Postfach, eigener Kalender und Räume. Mails und Termine lassen sich ändern und senden |
| `--echt-probe` | dasselbe von einem erfundenen Server, zum Ansehen und Prüfen |
| `--testserver` | der Testserver auf diesem PC, siehe „Testserver“ |
| `--testserver-jmap` | derselbe ohne Exchange, also über JMAP |
| `--testserver-imap` | derselbe über IMAP und SMTP, also nur Mails |
| `--testserver-domino` | der nachgestellte HCL Domino aus `werkzeug/dominoserver.py`, Mails und Kalender. Kein echter Domino |
| `--neue-fassung 9.9.9` | zeigt oben den Hinweis auf eine neue Fassung, ohne jemanden zu fragen |
| `--fern 127.0.0.1:3390` | öffnet einen RDP-Testserver mit dem Benutzer „test“, mehrere mit Komma, `ssh:127.0.0.1:2222` für SSH mit PuTTY. Das Passwort steht in der Umgebung unter `FERN_WORT` |
| `--royal DATEI` | liest eine Datei aus Royal TS ein |
| `--schlank` | nur Start, Mails, Kalender und Einstellungen, wie nach dem ersten Start. Mit fester Größe sind sonst alle Bereiche da |
| `--ruhig` | keine Bewegung |
| `--willkommen mail` | der Bildschirm vom ersten Start, mit `firma` so, als gäbe es dort Exchange. Alles erfunden. Eine Adresse mit „hoster“ führt zu einem fremden Server, eine mit „ohne“ zu keinem. Zusammen mit `--echt-probe` benutzen. `--willkommen echt` richtet wirklich ein Postfach ein, das darf nur ein Mensch |
| `--bereich 2` | Bereich 1 bis 6 öffnen |
| `--ansicht 5` | Kalender: Tag, Arbeitswoche, Woche, Monat, Räume. Systeme: Server, Fernzugriff, Webseiten |
| `--neu`, `--antworten` | neuer Termin, Antwort auf die geöffnete Mail |
| `--mails 10000`, `--mail 1` | Anzahl, geöffnete Mail (1 ist die HTML-Mail) |
| `--einfach` | HTML-Mail nur als Text zeigen, ohne WebView2 |
| `--groesse 520x860` | Fenstergröße, wird dann nicht gemerkt |
| `--zoom 150` | Größe von Schrift und Knöpfen in Prozent, statt der Einstellung |
| `--nutzer 7 --schritte 2000` | ein virtueller Nutzer bedient die App, immer mit erfundenem Server |
| `--ohne-netz` | der erfundene Server ist nicht zu erreichen |
| `--lager ORDNER` | erfundene Mails zum Lesen ohne Verbindung liegen hier und bleiben dort. Erst mit `--echt-probe` füllen, dann mit `--ohne-netz` ansehen |
| `--launen 7` | der erfundene Server ist mal langsam und lehnt mal ab |
| `--raeume 3000` | der erfundene Server hat so viele Räume mehr, wie in einer großen Firma |
| `--neben` | Fenster auf dem zweiten Bildschirm, ohne die Tastatur zu nehmen. Gibt es nur einen, liegt es unsichtbar daneben. Dateien, Links und Druckfenster gehen dann nicht auf |
| `--fragen`, `--backup` | Rückfrage oder laufendes Backup zeigen |

## Werkzeuge

Alle brauchen Python und laufen im obersten Ordner.

| Befehl | Was er macht |
| --- | --- |
| `python werkzeug/pruefen.py` | Vor jedem Commit: bauen, Format, Tests, bekannte Lücken und Lizenzen (`deny.toml`), Geheimnisse im Verlauf, Schutz der exe, zwölf virtuelle Nutzer. Dauert rund eine Minute, beim ersten Mal ein paar mehr, weil dann alles gebaut wird. Baut im Profil `schnell`. Mit `--release` testet GitHub jeden Stand auf main, auf dem PC tut es `--lang`, nötig vor einer neuen Fassung |
| `cargo run --profile schnell` | Zum Ausprobieren zwischendurch: nach einer kleinen Änderung 5 bis 10 Sekunden statt rund 85. Ausgeliefert wird immer `--release` |
| `python werkzeug/nutzer.py` | Nur die virtuellen Nutzer. Findet einer etwas, steht der Befehl zum Wiederholen dabei |
| `python werkzeug/bilder.py` | Jeder Bereich in acht Größen, mit Vergleich zum gemerkten Stand (`--merken`). Braucht Pillow |
| `.\werkzeug\ablauf.ps1 "klick 500,240; strg R; foto x"` | Klickt Schritte am erfundenen Server durch und macht Bilder. Stört Maus und Tastatur nicht |
| `python werkzeug/testserver.py` | Startet einen echten Mailserver mit erfundenen Leuten, nur auf diesem PC. `--neu` fängt von vorn an, `--aus` beendet ihn |
| `python werkzeug/dominoserver.py` | Startet einen nachgestellten HCL Domino, nur auf diesem PC. `--neu`, `--aus`, `--stand`, `--angenommen` |
| `python werkzeug/tlsserver.py` | Prüft an zwei winzigen Servern auf diesem PC, ob die App bei IMAP fremde und falsche Zertifikate ablehnt. Braucht `pip install cryptography` |
| `python werkzeug/schema.py` | Prüft jede Anfrage, die unsere Tests an Exchange schicken, gegen das Schema von Microsoft. Läuft in `pruefen.py` mit |
| `python werkzeug/angriff.py` | Schickt am Testserver eine bösartige Mail mit Fallen auf diesem PC und zählt, ob die App etwas nach draußen fragt. Edge ist die Gegenprobe. Läuft mit `--lang` mit |
| `python werkzeug/fassung.py` | Baut die exe zum Weitergeben, ohne Pfade und Namen von diesem PC. Sie läuft ohne Installer und ohne Admin, am besten fest abgelegt, sonst findet der Autostart sie nicht mehr. Lädt nichts hoch |
| `python werkzeug/storepaket.py` | Packt diese exe für den Microsoft Store. Braucht Pillow und das Windows SDK, lädt nichts hoch |
| `python werkzeug/virustotal.py DeskPulse.exe ORDNER` | Schickt die exe zu VirusTotal und schreibt das Ergebnis auf. Läuft bei jedem Release auf GitHub (`virustotal.yml`), der Schlüssel liegt dort als `VT_API_KEY` |
| `python werkzeug/freerdp.py` | Lädt FreeRDP und OpenSSL mit fester Prüfsumme und baut beide nach `target/freerdp`. Einmal nötig, dauert rund 10 Minuten. Braucht CMake, Ninja, NASM und Perl. Ohne läuft alles, nur öffnet Remotedesktop dann das Programm von Windows. Liegt es woanders: `DESKPULSE_FREERDP` |
| `python werkzeug/lizenzen.py` | Sammelt die Lizenztexte aller fremden Teile in `app/lizenzen.txt`. Nötig nach jeder Änderung an `Cargo.lock`, `pruefen.py` achtet darauf |
| `python werkzeug/langsam.py` | Start, gestaltete Mail, Rollen und Bedienung auf nachgestellten langsamen PCs |
| `.\messen.ps1` | Tempo und Speicher, siehe „Messen“ |

- Virtuelle Nutzer gibt es zweimal: ohne Oberfläche in `kern/tests/nutzer.rs` (Tausende Läufe in Sekunden, vergleicht am Ende mit dem Server) und in der ganzen App (`app/src/nutzer.rs`).
- Was die App verlässt (Browser, Programme, Zwischenablage, Dateifenster), geht nur durch `app/src/draussen.rs`. Neues gehört auch dorthin, sonst löst ein virtueller Nutzer es wirklich aus.
- `nutzer.py` zeigt auch, was kein Nutzer erreicht hat. Diese Funktionen sind damit nicht geprüft.
- `kern/tests/kaputt.rs` verstümmelt Mails zufällig und prüft mit einem eigenen Leser, dass nichts am Filter vorbeikommt, hängt oder abstürzt. Mehr Läufe mit `KAPUTT_LAEUFE=200000`.
- `holen.py` lädt cargo-deny und gitleaks in fester Version und vergleicht die Prüfsumme.

### Testserver

`python werkzeug/testserver.py` lädt Stalwart 1.3.2 mit geprüfter Prüfsumme und legt drei Leute, zwei Räume und ein geteiltes Postfach an. Er hört nur auf `127.0.0.1`, stellt nichts nach draußen zu und braucht keinen Admin. Das Passwort ist zufällig und liegt nur in `%LOCALAPPDATA%\deskpulse-werkzeug\testserver`.

- Alle Reihen ohne Exchange, je eine nach der anderen: `cargo test -q -p deskpulse-konto --test testserver NAME -- --exact --ignored --nocapture`. Stand 27.12.2026, keiner schlecht: `alltag_jmap` 98 Schritte, `ohne_exchange` 61, `schwierige_mails_jmap` 42, `schwierige_termine_jmap` 39, `alles_in_einem_skript` 20.
- Über IMAP und SMTP, Stand 28.12.2026, keiner schlecht: `alltag_imap` 50 Schritte, `schwierige_mails_imap` 28, `viele_mails_imap` 8 mit 5000 Mails in einem Ordner. Verschlüsselt ist das nicht, das prüft `werkzeug/tlsserver.py`. An iCloud und Gmail selbst lief bisher nur Anmelden und Lesen von Hand, an GMX und WEB.DE noch nichts. Am echten Outlook.com (Graph) gingen am 28.12.2026 Listen, Kalender, Kontakte, Aufgaben, Regeln und Abwesenheit, dann sperrte Microsoft das neue Konto. Darum hat 1.3.0 die Knöpfe für Microsoft und Google noch nicht.
- Dasselbe über EWS: `alltag`, 93 Schritte gut. Darin: Dieselbe Mail liegt im eigenen und im geteilten Postfach, Löschen trifft nur die eine.
- Ansehen: `cargo run --release -- --testserver-jmap`, `--testserver-imap` oder `--testserver`. Über EWS heißen die Ordner englisch.
- **Über EWS kann er nicht antworten und weiterleiten**, ebenso keine Windows-Anmeldung. Das geht nur an einem echten Exchange. Über JMAP geht es.

### Nachgestellter Domino

**Kein echter Domino.** `python werkzeug/dominoserver.py` spielt die Domino REST API auf `127.0.0.1:18090` nach, mit erfundenen Leuten. Er lädt zwei Beschreibungsdateien von HCL mit fester Prüfsumme nach `%LOCALAPPDATA%\deskpulse-werkzeug\dominoserver` und prüft jede Anfrage dagegen. Was HCL nicht beschreibt, steht im Skript als „angenommen“, die Liste zeigt `--angenommen`. Sag darum „am nachgestellten Server geprüft“, nie „mit Domino getestet“.

- Dabei sind Mails, Ordner, Suche, Adressbuch, geteilte Postfächer, Kalender und Einladungen. Es fehlen: andere einladen, Serien und ganze Tage anlegen, Kategorien, später senden, Regeln, Abwesenheit, Räume, freie Zeiten, Aufgaben, Kontakte und Senden im Namen eines geteilten Postfachs.
- Kalender (`konto/src/domino/kalender.rs`): Die Liste des Servers sagt nur, welche Termine es gibt. Zeiten kommen aus dem einzelnen Termin, Einladungen und Verlegtes aus einer Suche nach Dokumenten. Die findet Neues erst nach einer halben bis ganzen Stunde, darum sieht die App dazu in den Mails der letzten zwei Stunden nach. Geschrieben wird in UTC und mit `send=false`, danach liest die App nach. Eigene Änderungen gelten zehn Minuten lang mehr als die Liste.
- Suche: Volltext, wenn das Postfach einen Index hat. Ohne ihn sucht die App nur in Absender, Betreff und Vorschau und sagt, wie viele Ordner sich nicht durchsuchen ließen.
- Adressbuch: Der Zugang heißt `directory`. Heißt er anders, steht er hinter dem Server: `domino://mail.firma.example?adressbuch=dominodirectory`.
- Prüfen: `python werkzeug/dominoserver.py --neu`, dann `cargo test -p deskpulse-konto --test dominoserver -- --ignored --test-threads=1`. Der Server selbst: `python werkzeug/dominoserver_test.py`.
- Störungen: `--stoerung NAME=WERT`, etwa `api_aus=true` oder `weg_nach_senden=true`.
- Ansehen: `cargo run --release -- --testserver-domino`.
- Einrichten: in der App `domino://` vor den Server schreiben. Das Passwort geht nur über https hinaus. Ein abgelehntes schickt die App nie von selbst noch einmal, nur wenn jemand es selbst zweimal eingibt.

#### Mit einem echten Domino prüfen

Das hat noch niemand getan. Nimm ein **eigenes Testpostfach**, nie dein echtes, und ein zweites als Gegenüber.

Der Domino-Admin muss die HCL Domino REST API installieren, den Task `restapi` starten und sie über https mit gültigem Zertifikat erreichbar machen. Das Testpostfach braucht ein Internet-Kennwort. Fürs Adressbuch muss `names.nsf` für die REST API freigegeben sein.

Hak ab, was ging, und schreib die Fassung von Domino und REST API dazu. Keine Passwörter, Namen oder Mailinhalte in ein Issue.

Die REST API sollte möglichst neu sein. Laut HCL ließen sich manche Einladungen vor 1.1.7 gar nicht beantworten. Abgeglichen ist die Anbindung mit den Neuerungen bis 1.1.8, aber nur auf dem Papier.

- [ ] Anmelden mit Mailadresse und mit Kurzname. Ein falsches Passwort einmal, die App fragt danach nicht von selbst weiter.
- [ ] Posteingang: Absender, Betreff, Zeit und „ungelesen“ stimmen mit Notes überein. Umlaute auch.
- [ ] Mail mit Anhang und mit Bild öffnen. Sie bleibt in Notes ungelesen, bis die App sie als gelesen markiert.
- [ ] Neue Mail, Antwort und Weiterleiten kommen genau einmal an, mit Umlauten und Anhang. Heimliche Empfänger sieht niemand.
- [ ] Entwurf sichern, wieder öffnen, senden. Er liegt danach nicht mehr unter „Entwürfe“.
- [ ] Verschieben, Löschen, Fahne, Ordner anlegen, umbenennen und löschen. In Notes nachsehen.
- [ ] Eine neue Mail erscheint nach höchstens einer Minute.
- [ ] Suche nach einem Wort mitten im Text, mit und ohne Volltextindex.
- [ ] Adressbuch: Beim Tippen kommen Kollegen, die noch nie geschrieben haben. Sonst steht in den Einstellungen „nicht freigegeben“.
- [ ] Geteiltes Postfach mit und ohne Freigabe.
- [ ] Kalender: einfache Termine, eine Serie mit einem verschobenen und einem gelöschten Tag, ein ganzer Tag und ein Termin aus einer anderen Zeitzone stehen wie in Notes.
- [ ] Termin anlegen, verschieben und löschen. Die Uhrzeit in Notes stimmt auf die Minute, auch nach der Zeitumstellung.
- [ ] Einladung zusagen, mit Vorbehalt, absagen, andere Zeit vorschlagen. Das Gegenüber bekommt genau eine Antwort.
- [ ] Das Gegenüber verlegt den Termin und sagt ihn danach ab.
- [ ] Eine neue Einladung steht nach dem nächsten Laden im Kalender, auch in der ersten Stunde.

### Exchange 2019 in einer VM

Am 27.12.2026 lief der ganze Alltag an einem echten Exchange 2019 (15.2.1748) in einer Hyper-V-VM ohne Netz, mit Domäne, Windows-Anmeldung und erfundenen Leuten.

- `cargo test -p deskpulse-konto --test testserver --no-run`, die exe in die VM kopieren und dort mit `alltag --ignored --exact` starten: 98 Schritte gut, auch Antworten und Weiterleiten.
- `nur_exchange --ignored`: 57 Schritte gut. Serie auf anderen Abstand und Tag umstellen, Termine im geteilten Kalender, Regeln, Junk, Kategorien, Aufgaben, Kontakte, Suche nach Datum, Serien, Räume, andere Zeit vorschlagen, späteres Senden, Senden als geteiltes Postfach.
- `schwierige_mails --ignored`: 42 Schritte gut. Bilder im Text und in Antworten, Entwürfe mit Datei, geplante Mails aufhalten, große Mails, Mail als Anhang, gefälschter Absender, Lesebestätigung, Abwesenheit, Postfach mit nur Leserecht.
- `schwierige_termine --ignored`: 43 Schritte gut. Ganze Serien, ein dritter Gast, ganze Tage, genau eine Absage, 200 Termine in einer Serie, „Da können alle“, fremder Kalender mit privatem Termin.
- `grosse_firma --ignored`: 27 Schritte gut, angemeldet als pascal. Postfach, Adressbuch und Räume über die Domäne, Raumlisten, fünfzig Leute in einer Frage nach freien Zeiten, Kollegen mit anderer Maildomäne. Eine Mail von draußen gilt auch mit gefälschter Zeile `AuthAs: Internal` als fremd. Mehrere Windows-Domänen gibt es dort nicht.
- `neue_mail_sofort --ignored`: hört so viele Minuten zu, wie in `WACHE_MINUTEN` steht, im eigenen und im geteilten Postfach. Exchange sammelt Meldungen etwa fünf Sekunden lang, schneller geht es nicht. Am 28.12.2026 über 35 Minuten: 280 Mails, beide Leitungen nach 29 Minuten ohne Lücke gewechselt, 279 Mails in höchstens 7 Sekunden. Eine kam nach 15, dort hat Exchange laut `Get-MessageTrackingLog` selbst 11 Sekunden bis zum Zustellen gebraucht.
- Schlaf: App in der VM öffnen, `Save-VM`, nach einigen Minuten `Start-VM`. Sie holt von selbst alles nach, neue Mails sind danach in ein bis zwei Sekunden da. Client und Server schlafen dabei zusammen, eine unterwegs gekappte Leitung prüft das nicht.
- Vorgaben: `OfflineMail` 0 löscht die abgelegten Mails, 1 holt sie wieder. Bei `UpdateCheck` 0 fragt die App nie nach GitHub, bei 1 nach einer Minute (DNS-Protokoll von Windows).
- `viele_daten --ignored`: 9 Schritte gut, mit 6000 Mails und 150 Ordnern. In der App fiel damit nichts Zähes auf, gemessen ist ihr Tempo dort nicht.
- In der App selbst: Dateien aus dem Explorer ziehen, einfügen, Anhang öffnen und speichern, Tabelle, geplante Mail bei geschlossener App, zweiter Start.
- Alle lesen `zugang.json` wie beim Testserver und sprechen außer mit diesem PC nur mit `ex1.firma.test`.
- Leute dort brauchen Adressen auf `.internal`, an `.test` stellt Exchange nichts zu.
- Dabei gefunden und behoben: Die Suche mit `ab:` und `bis:` fand nie etwas, die erste Kategorie ging nur mit Outlook, und bei einem Exchange im Neustart (Status 503) kamen die Mails auf diesem PC nicht zum Zug. Geplante Mails lagen gleich unter „Gesendet“ und waren nicht aufzuhalten. Über der alten Mail stand die Uhrzeit in Weltzeit. Dateien ließen sich nicht auf den Text einer gestalteten Mail ziehen.

## Zwei Sprachen

Der deutsche Text steht im Code und ist zugleich der Schlüssel: `t!("Senden")`, mit Werten `tf!("{} von {alle}", da; alle)`. Die Übersetzung steht in `kern/src/en.txt`, je Zeile deutsch, Tabulator, englisch. Hat ein Wort im Englischen zwei Bedeutungen, bekommt der Schlüssel eine Marke, die niemand sieht: `t!("Alle#mails")`. `kern/tests/uebersetzung.rs` findet jeden Text ohne Zeile. Das Protokoll bleibt deutsch. Nach sichtbaren Änderungen macht `python werkzeug/readmebilder.py` die Bilder für beide READMEs neu.

## Mails und Kalender

- Mails: Favoriten, je Konto die Ordner mit ungelesenen, Liste mit „Alle“, „Ungelesen“ und „Mit Fahne“, Gruppen nach Tagen, Lesebereich. Schreiben, Antworten und Weiterleiten im Lesebereich. Angefangenes landet unter „Entwürfe“.
- Sortieren: neueste oder älteste zuerst, nach Absender oder Betreff. Der Server sortiert den ganzen Ordner, die Liste zeigt nur, was ohne Lücke da ist. Die App merkt es sich. Auch „Ungelesen“ und „Mit Fahne“ gehen durch den ganzen Ordner.
- Anhänge stehen als Kacheln unter dem Kopf der Mail, mit Zeichen, Name und Größe. Ein Klick öffnet, der Pfeil daneben oder ein Rechtsklick speichert. Was Programme starten kann (`kern/src/datei.rs`), lässt sich nur speichern.
- Fahnen: heute, morgen, diese oder nächste Woche, ohne Datum, erledigt. In der Liste reicht ein Klick auf die Fahne.
- Schreiben: An, Cc und Bcc mit Vorschlägen aus dem Adressbuch, Dateien per Knopf oder hineinziehen, zusammen höchstens 25 MB. Exchange nimmt oft weniger, ab Werk 10 MB je Mail. Dann sagt die App das nach dem Senden, und die Mail bleibt offen.
- Signaturen (`kern/src/signatur.rs`, Karte in `app/src/signatur.rs`): mehrere mit Namen, je Postfach eine Vorgabe für neue Mails und eine für Antworten. Sie stehen samt Logo in `einstellungen.json`, die eine aus 1.3.0 wird beim ersten Lesen übernommen. Im Feld steht für das Logo `[Logo.png]`. Welche Stelle die Signatur ist und wohin ein Link führt, merkt sich das Feld in unsichtbaren Marken (`Zutat` in `app/src/feld.rs`), darum lässt sie sich austauschen. „Aus Outlook holen“ liest `%APPDATA%\Microsoft\Signatures`, Bilder nur aus diesem Ordner. Tabellen darin werden zu Text. Am Testserver prüft `signaturen`, dass Farbe, Links und Logo über EWS, JMAP und IMAP beim Empfänger ankommen (29.12.2026: 9 Schritte gut).
- Rechtschreibung: Falsches ist unterstrichen, in jedem Textfeld. Rechtsklick oder F7 zeigt Vorschläge und „Wort merken“. Die Wörter prüft Windows auf dem PC, Deutsch und Englisch zugleich, **nichts geht ins Netz**. Eigene Regeln (`kern/src/schreibhilfe.rs`) finden, was ein Wörterbuch nicht sieht: falscher Wochentag zum Datum, Anrede passt nicht zum Empfänger, doppelte Wörter, das/dass, seit/seid, Sie klein geschrieben, vergessene Platzhalter. Namen aus dem Postfach gelten als richtig. Vor dem Senden fragt die App einmal nach, wenn Anhang, Wochentag oder Anrede nicht stimmen.
- Beim Antworten steht die alte Mail unter dem Textfeld, zum Nachlesen und Kopieren. In niedrigen Fenstern ist sie erst zu.
- Rechtsklick im Text einer Mail: kopieren, alles markieren, antworten, weiterleiten, drucken.
- Adressbuch: Suche nach Leuten, Mailadresse kopieren, sehen, bis wann jemand frei ist.
- Links in Mails zeigen erst, wohin sie wirklich führen. Eine Warnung steht dabei, wenn der Text etwas anderes nennt, der Name Sonderzeichen enthält, nur eine Nummer ist oder vorne einen anderen vortäuscht.
- Absender: „Von außerhalb“ steht bei jeder Mail von fremden Adressen. Eine Warnung kommt, wenn die Adresse der eigenen Firma nachgemacht ist (`f1rma` statt `firma`) oder im Namen eine andere Adresse steht. Ebenso, wenn der Mailserver im Kopf der Mail `dmarc=fail` vermerkt hat. Ein „pass“ zeigt die App nicht, das könnte ein Betrüger selbst hineingeschrieben haben. Keine Warnung heißt nicht, dass die Mail echt ist. Die Regeln stehen in `kern/src/schutz.rs`.
- Junk zeigt nur Text. Links und Bilder bleiben dort zu.
- Geteilte Postfächer: Exchange nennt sie von selbst, weitere trägt man unter „Einstellungen“ ein. Antworten gehen vom geteilten Postfach aus, „Von“ lässt sich umstellen, die Kopie liegt dort in „Gesendet“. Neue Mails meldet Exchange auch dort sofort, für die ersten fünf Postfächer mit je einer eigenen Leitung (`Mithoerer` in `app/src/echt.rs`). Was andere dort lesen und markieren, sieht die App alle zwei Minuten nach, ebenso weitere Postfächer. Kommt viel auf einmal, holt sie es höchstens alle fünf Sekunden. Löschen und Verschieben sagen dort „für alle in …“. Zieht man eine Mail in ein anderes Postfach, fragt die App nach. Fehlt das Postfach nach neuem Verbinden, geht eine angefangene Mail nicht still vom eigenen aus.
- Postfächer mit eigenem Benutzer: Lehnt Exchange ein geteiltes Postfach ab, fragt das Fenster von Windows nach Benutzer und Passwort (`app/src/anmelden.rs`), von selbst nur, wenn die App vorne ist. Wer abbricht, hat bis zum nächsten Start Ruhe und findet „Anmelden“ über dem Ordnerbaum und in den Einstellungen. `konto/src/mehrere.rs` hält je solchem Postfach eine eigene Leitung zum selben Server und schreibt `@adresse ` vor dessen Kennungen, daran erkennt es die zuständige. Ein falsches Passwort geht einmal hinaus und wird dann vergessen, der Benutzer bleibt stehen. Verschieben zwischen Postfächern mit verschiedenen Benutzern geht nicht.
- Antworten gehen an „Antwort an“ (Reply-To), wenn der Absender das gesetzt hat, zum Beispiel bei Kontaktformularen.
- Automatische Antwort: unter „Einstellungen“ an, aus oder für einen Zeitraum, für Kollegen und auf Wunsch für andere. Solange sie eingestellt ist, steht das über der Mailliste.
- Als Anhang weiterleiten: Rechtsklick auf eine oder mehrere Mails, höchstens 20. Sie gehen als `.eml` mit allem, was im Kopf steht. Gut, um der IT eine verdächtige Mail zu zeigen.
- Kategorien aus Outlook stehen als Farbpunkt in der Liste und mit Namen über der Mail. Sie haben dieselbe Farbe wie dort, ein Rechtsklick auf die Mail setzt sie. Neue Kategorien legt man weiter in Outlook an.
- Einladungen: Über der Mail steht, wann und wo. „Zusagen“, „Mit Vorbehalt“ und „Absagen“ gehen gleich dort. Kommt eine ganze Serie, gilt die Antwort für alle Termine.
- Wichtigkeit: „Wichtig“ beim Schreiben, ein Ausrufezeichen in der Liste.
- Entwürfe lassen sich mit Anhängen, Cc und Bcc weiterschreiben. Was die App selbst an Gestaltung kennt, bleibt, ebenso Lesebestätigung und Sendezeit.
- Am App-Symbol in der Taskleiste steht, wie viele Mails ungelesen sind, ab 100 „99+“.
- Drucken (Strg+P): zuerst die Vorschau mit allen Seiten, dunkel auf Weiß, mit Absender, Empfängern und Datum darüber. Blättern mit Bild auf und Bild ab. Daneben stehen Drucker, Kopien, Seiten und Hoch- oder Querformat. „Drucken“ oder Eingabe druckt sofort, „Mehr Einstellungen …“ oder noch einmal Strg+P öffnet das Druckfenster von Windows. Mit `--neben` und `--nutzer` kommt nie Papier heraus. Die Vorschau zeigt A4, die Mail kann den Kopf nicht überdecken.
- Ordner: Rechtsklick auf einen Ordner oder ein Postfach. Anlegen, umbenennen (F2), löschen (Entf), alle als gelesen markieren. „Gelöschte Elemente“ und „Junk“ lassen sich leeren, das fragt vorher nach und ist endgültig.
- Ordnerbaum und Liste lassen sich am Rand breiter ziehen, ein Doppelklick setzt sie zurück.
- Kalender von Kollegen: links die Mailadresse eintragen. Geteilte Postfächer stehen dort von allein. Ohne Freigabe zeigt Exchange nur, wann jemand beschäftigt ist. Ändern und Löschen gibt es dort nur, wenn der Server es erlaubt, und nie bei Terminen mit Gästen: Sonst ginge Post im Namen anderer hinaus.
- Ein Klick auf einen Termin öffnet ein kleines Fenster daneben, mit dem, was man dort darf: bearbeiten, absagen, antworten, Mail an alle. „Anzeigen als“, „Privat“ und die Erinnerung ändern sich dort sofort, ohne Post an die Gäste. Doppelklick bearbeitet, Rechtsklick zeigt ein Menü.
- Kalender: Tag, Arbeitswoche, Woche, Monat und Räume. Ein Klick in eine Lücke legt einen Termin an oder bucht den Raum. Ein belegter Raum lässt sich nicht doppelt buchen.
- Ziehen: Mails auf Ordner, Termine auf eine andere Zeit.
- Ohne `--echt` wird nichts gesendet, Änderungen sind nach dem Schließen weg.

| Taste | Wirkung |
| --- | --- |
| Strg+1 bis 6 | Bereich |
| Strg+N | neue Mail, neuer Termin oder neues Ticket. Auf Start eine Mail |
| Strg+R, Strg+Umschalt+R, Strg+F | Antworten, Allen antworten, Weiterleiten. Auf Start und im Kalender sucht Strg+F |
| Strg+Eingabe | Senden |
| Strg+B, Strg+I, Strg+U | Beim Schreiben fett, kursiv, unterstrichen. Auch Strg+Umschalt+F, K und U |
| Strg+E, F3 | Suchen |
| Pfeile, Eingabe bei den Vorschlägen | Person wählen und nehmen |
| Strg+Q, Strg+U, Einfg | gelesen, ungelesen, Fahne |
| Entf, Rücktaste, Strg+Umschalt+V, Strg+Z | Löschen, Archivieren, Verschieben, Rückgängig |
| Strg+Klick, Umschalt+Klick, Umschalt+Pfeil, Strg+A | mehrere Mails auswählen, Esc hebt es auf |
| F7 | nächster Schreibfehler |
| Strg+P | Druckvorschau, noch einmal: Druckfenster von Windows |
| F2, Entf im Ordnerbaum | Ordner umbenennen, löschen |
| Strg+Umschalt+I | Posteingang |
| Umschalt+F10 | Rechtsklick-Menü |
| Pfeile, Bild auf/ab, Pos1 im Kalender | Tag, blättern, heute |
| Strg+Plus, Strg+Minus, Strg+0 | alles größer, kleiner, wie Windows |
| F1 | Fehler melden |
| Esc | Menü, Formular, Mail schließen |

Die App merkt sich Größe und Platz in `%LOCALAPPDATA%\DeskPulse-Probe`. Der Ordner kann jederzeit weg.

## Fehler melden und Größe

- „An DeskPulse senden“ (`konto/src/meldung.rs`) schickt die Meldung an den kleinen Dienst in `dienst/feedback`, einen Cloudflare Worker. Er legt sie als Issue in ein privates Repo. Nur er kennt den Schlüssel zu GitHub, in der App steht keiner. Der erste Klick zeigt alles, erst der zweite schickt es. Prüfen mit `node --test dienst/feedback/test.mjs`, veröffentlichen mit `npx wrangler@4 deploy` in dem Ordner.
- „Fehler melden“ steht in jedem Bereich oben rechts (auch F1). Es sammelt, was jemand schreibt, dazu Technik und Protokoll, und öffnet es als Mail ohne Empfänger. Von allein geht nichts hinaus, „Ansehen“ zeigt vorher alles.
- Das Protokoll (`%LOCALAPPDATA%\DeskPulse-Probe\protokoll`) nennt nur Funktionen, Zeiten, Anzahlen, Fehlerart und das Kürzel vom Server. `kern/src/protokoll.rs` nimmt nur Wörter an, die fest im Programm stehen, darum kommen keine Namen, Betreffe oder Suchwörter hinein. Nach sieben Tagen ist es weg, abschalten löscht es gleich. Vor einem Einsatz in der Firma mit Betriebsrat und Datenschutz klären.
- Anhänge aus Mails und Tickets gehen vor dem Speichern über AMSI an das Virenprogramm (`viren.rs`). Warnt es, kommt nichts auf die Platte. Antwortet keins, lässt die App die Datei durch, den Rest macht der Dateischutz. **Noch nie mit einem Virenprogramm gesehen, das antwortet**, auch nicht mit Kaspersky: `cargo test --release -p deskpulse viren -- --ignored` prüft es mit dem harmlosen Muster von Microsoft.
- Die Größe gilt für alles, denn die Oberfläche nimmt `stil::px` statt `gpui_kit::px`. Ohne eigene Wahl zählt die Textgröße aus Windows (Barrierefreiheit). Reicht das Fenster nicht, bleibt es kleiner, damit kein Knopf verschwindet.
- Die Suche versteht neben Wörtern `von:jana`, `betreff:drucker`, `mit:anhang`, `ab:1.12.`, `bis:24.12.` und `in:ordner` (`kern/src/suche.rs`). Der Trichter daneben setzt das per Klick.
- Ein Doppelklick auf eine Mail öffnet sie in ihrem eigenen Fenster (`app/src/mailfenster.rs`). Es zeigt nur, Antworten und Anhänge laufen über das Hauptfenster. Esc oder Strg+W schließt es.
- Schreiben geht auch in einem eigenen Fenster (`app/src/schreibfenster.rs`), mit dem Knopf neben „Verwerfen“ oder immer, wenn man es in den Einstellungen anhakt. Darin steckt eine zweite `MailSeite`, die nur das Schreiben zeigt. Senden, Entwürfe und Rückgängig macht das Hauptfenster: Die Mail zieht dafür als `Umzug` um, weil Textfelder zu ihrem Fenster gehören. Geht die App zu, sammelt `einsammeln` alle offenen ein. Beim Umziehen geht nur verloren, was Strg+Z noch wusste.
- Vor dem Löschen und Archivieren fragt ein kleines Menü an der Maus, Eingabe bestätigt. Es ist an, abschalten geht unter „Einstellungen“, „Mails“.
- Die Zeichen neben Anhängen kommen vom Explorer. `datei::bild` verkleinert sie selbst auf die genaue Größe, die Grafikkarte machte sie pixelig.
- Beim Schreiben gibt es Rot, Grün, Blau, große und kleine Schrift. Die Größe sieht man erst in der fertigen Mail, das Textfeld von GPUI kann nur eine. Bilder stehen im Feld als `[Bild 1.png]` und kommen beim Senden an diese Stelle (`gestalt::bild_hinein`), für Exchange als `cid:` mit Anhang.
- Eine Mail kann später hinausgehen. Exchange hält sie so lange unter „Entwürfe“ zurück (`PidTagDeferredSendTime`), die App darf dabei zu sein. Löscht man sie dort oder schreibt sie weiter, geht sie nicht hinaus. Auch eine Lesebestätigung lässt sich anfordern. Bittet jemand dich darum, schickt die App keine.
- „Junk, Absender sperren“ im Rechtsklick meldet Mails über `MarkAsJunk`. „Kein Junk“ und „Rückgängig“ geben den Absender wieder frei.
- „Immer verschieben …“ im Rechtsklick legt eine Regel auf dem Server an (`UpdateInboxRules`). In den Einstellungen stehen alle Regeln, dort lassen sie sich löschen. Hat Outlook eigene Daten zu seinen Regeln abgelegt, zeigt die App sie nur an: Zum Ändern müsste sie diese Daten löschen, und dabei gingen Regeln verloren.
- Auf der Startseite stehen die offenen Aufgaben aus Outlook. Man hakt sie ab, nimmt es zurück und legt neue an, auf Wunsch mit Tag. Löschen, Notizen und Erinnerungen bleiben in Outlook.
- Eigene Kontakte stehen im Adressbuch vorn und in den Vorschlägen beim Schreiben. Beim Ändern schickt die App nur die geänderten Felder, alles andere am Kontakt bleibt. Gelöschte liegen in den gelöschten Elementen.
- „Unterhaltungen zusammen“ im Sortieren-Menü fasst Mails desselben Ordners zusammen, die neueste steht oben. Klick auf die Zahl oder Pfeil rechts und links klappen auf und zu. Löschen und Verschieben treffen nur die Mail, die man sieht, nicht die ganze Unterhaltung. Eigene Antworten aus „Gesendete Elemente“ stehen nicht dabei.
- „Auch ohne Verbindung lesen“ in den Einstellungen legt Mails der letzten 6 Monate auf den PC (`konto/src/lager.rs`), höchstens 3 GB, und 5 GB bleiben auf der Platte immer frei. Wird es voll, weichen die ältesten Mails den neuen. Ab Werk ist es an, wie bei Outlook. Ausschalten löscht alles. Windows verschlüsselt die Dateien für den, der angemeldet ist. Es fehlen Anhänge, Kalender, geteilte Postfächer, Junk und Gelöschtes. Ohne Verbindung kann man lesen und suchen, aber nichts ändern. Beim Start steht zuerst da, was hier liegt (`ErstVonHier`), die Verbindung entsteht nebenher. Auch eine geöffnete Mail kommt von hier, außer Entwürfe und Einladungen. Den Text der neuesten fünf ungelesenen im Posteingang holt die App im Voraus (`Vorrat`). Verglichen wird alle 15 Minuten, was ganz neu ist, kann also noch fehlen.
- Neue Kategorien legt man in den Einstellungen an. Sie kommen in dieselbe Liste wie die von Outlook, alles andere darin bleibt unverändert.
- Textbausteine für Mails merkt sich die App in den Einstellungen auf dem PC, ohne Schriftauszeichnung.
- Bei Terminen mit Gästen schlägt die App bis zu drei Zeiten vor, zu denen alle können, die müssen, du selbst und die gewählten Räume (`frei::freie_zeiten`).
- Im Kalender sucht Strg+F in Titel und Ort, ein halbes Jahr zurück und ein Jahr voraus. Die App holt die Termine stückweise und filtert selbst, weil Exchange bei Serien nur das Muster durchsucht. Strg+P druckt, was gerade zu sehen ist.
- Einladungen lassen sich weiterleiten und mit einer anderen Zeit beantworten (`ProposedStart`). Kommt so ein Vorschlag bei dir an, zeigt die App die Zeit noch nicht, Outlook schon.
- Zum Einstellen: Liste mit Vorschau oder kompakt (auch gleich über der Liste), wann eine Mail als gelesen gilt, was nach dem Löschen aufgeht, Erinnerung an vergessene Anhänge.
- Angefangenes geht nicht still verloren: „Rückgängig“ holt Verworfenes zwei Minuten lang zurück, bei Mails, Terminen und Tickets. Beim Schließen sichert die App Mails als Entwurf. Bei Terminen und Tickets warnt sie, erst ein zweites Schließen verwirft sie. Fährt Windows herunter, wartet es darauf.
- An Termine erinnert die App so, wie es am Termin eingestellt ist. Unten im Fenster lässt sich die Erinnerung um fünf Minuten oder bis zum Beginn verschieben, auch über einen Neustart hinweg.

## Echte Konten

Über `trait Server` in `konto/` spricht die App mit jedem Server gleich: Ordner, Mails, Termine, Räume, belegte Zeiten. Darunter ist austauschbar, womit gesprochen wird.

| | EWS | JMAP |
| --- | --- | --- |
| Server | Exchange im eigenen Haus, auch Stalwart | Stalwart und andere |
| Stand | Exchange 2019 kann es. In der Cloud von Microsoft endet es am 1.4.2027 | Mails sind fertiger Standard (RFC 8621), Kalender noch ein Entwurf |
| Anmeldung | Windows (Negotiate, NTLM), von selbst | Server, Name und Passwort unter „Einstellungen“, „Mailserver“ |

### Anmelden bei Google und Microsoft

`konto/src/ausweis.rs` meldet im Browser an (OAuth mit PKCE, die Antwort kommt an `127.0.0.1`). Im Tresor liegt nur der Ausweis, der kurze Zugriff bleibt im Speicher. Beides geht nur an die Rechner, die dort fest stehen. In der Adresse des Zugangs steht dann bei Google `?anmeldung=google`, bei Microsoft heißt sie `graph://graph.microsoft.com`.

Microsoft geht über Graph (`konto/src/graph.rs`), nicht über IMAP: Bei Outlook.com ist IMAP am Anfang aus, und ein neues Konto behielt den Schalter nicht (28.12.2026). Graph meldet Neues nur an Server im Netz, darum fragt die App alle 20 Sekunden nach. Einen Testserver gibt es dafür nicht, die Tests spielen Antworten vor.

Die Nummern der App kommen beim Bauen aus der Umgebung: `DESKPULSE_GOOGLE_ID`, `DESKPULSE_GOOGLE_BEIWERK` (Google nennt es Clientschlüssel und hält es bei PC-Programmen selbst nicht für geheim) und `DESKPULSE_MICROSOFT_ID`. Fehlen sie, gibt es den Knopf nicht. Gmail geht dann mit App-Passwort, Microsoft gar nicht. Ansehen geht immer: `--echt-probe --willkommen mail` mit einer Adresse von Gmail oder Hotmail.

### Ohne Exchange

IMAP hat zwei Leitungen: Auf der ersten läuft, worauf jemand wartet. Die zweite (`app/src/hinten.rs`) holt im Paket, was gerade in der Liste zu sehen ist, und füllt das Lager auf dem PC. Eine dritte wartet mit IDLE auf neue Mails. Wie schnell ein Klick über eine lange Leitung ist, misst `cargo test -p deskpulse klicken_ueber -- --ignored --nocapture` am Testserver, allein und ohne andere Tests.

Beim ersten Start (`app/src/willkommen.rs`) richtet jemand sein Postfach ein. Er kommt, solange es keine Datei mit Einstellungen gibt oder `begruesst` darin auf `false` steht. Erst danach entsteht das eigentliche Fenster, im selben Rahmen.

Den Server sucht `konto/src/wegweiser.rs`, in dieser Reihenfolge: bekannte Anbieter (`BEKANNT` in `imap.rs`), JMAP im DNS, die Auskunft auf der Webseite des Anbieters (`config-v1.1.xml`, wie Thunderbird), IMAP im DNS, der Eintrag für ankommende Mails. Gefragt wird nur nach der Domäne, nie mit der Mailadresse. DNS kann jemand fälschen: Führt es zu einem fremden Server, muss ein Mensch zustimmen, bevor das Passwort hingeht. Findet sich nichts, probiert `finden.rs` JMAP und die üblichen Namen für IMAP.

Unter „Einstellungen“, „Zugänge“, „Mailserver“ stehen Mailadresse, Passwort, der eigene Name und der Server. Die App prüft sie, legt sie in die Anmeldeinformationsverwaltung von Windows und startet einmal neu. Ab dann kommt das Postfach von dort, „Trennen“ stellt Exchange wieder ein. Beim Wechsel löscht sie, was vom anderen Postfach auf dem PC lag.

- Geprüft ist es nur mit **Stalwart 1.3.2**. Mit JMAP gehen auch Kalender, Räume und Kontakte, für Aufgaben braucht es CalDAV. Über IMAP gibt es nur Mails. Was einer nicht kann, sagt die App an der Stelle.
- IMAP: Die Kennung einer Mail ist Stand des Ordners, Nummer und Ordnername. Die Verbindung ist immer verschlüsselt, ohne geht es nur zum Testserver. Kann der Server Gelöschtes nur im Ganzen leeren (ohne UIDPLUS), markiert die App nur und zeigt die Mail nicht mehr.
- Regeln, gesperrte Absender, Abwesenheit und Kategorien stehen zusammen in einem Sieve-Skript „deskpulse“ auf dem Server. Läuft dort schon ein eigenes Skript, schaltet die App es nicht ab und sagt das.
- Fahnen mit Datum, Kategorien und geplante Mails merkt sich der Server als Schlagwörter mit `dp-`. Andere Programme zeigen sie nicht oder nur als Wort.
- Antworten und Weiterleiten baut hier die App zusammen, nicht der Server. Gelöschte Termine sind gleich weg, einen Papierkorb für sie gibt es nicht.
- Hat jemand den Text einer Absage oder einen neuen Vorschlag geschrieben, geht er als eigene Mail hinaus, der Server gibt ihn sonst nicht weiter.
- Einladungen und Absagen schreibt der Server selbst, bei Stalwart auf Englisch, wenn dort nichts anderes eingestellt ist.
- Kommt eine Mail nicht durch, etwa weil der Server nur eine bestimmte Zahl je Stunde zulässt, geht sie wieder auf und die App nennt den Grund.

Prüfen, ob ein Server mitspielt:

```
cargo run --release -p deskpulse-konto --bin kontopruefen
```

Enter ohne Eingabe sucht das Exchange selbst. Sonst fragt es nach Server, Name und Passwort. Es zeigt Ordner, die neuesten Mails, Termine und Räume und am Ende einen Bericht ohne Namen und Inhalte. Es speichert nichts.

- EWS kennt nur die Aufrufe aus `enum Befehl`. Bei JMAP geht Lesen über `rufen`, das alles andere ablehnt, Ändern nur über `tun`. `kontopruefen` liest nur.
- Beim Schreiben gibt es fett, kursiv, unterstrichen und Listen mit Punkten oder Nummern (`kern/src/gestalt.rs`). Beide stehen als Text in der Mail, nicht als `<ol>`: So bleiben sie beim Weiterschreiben gleich und kommen in jedem Programm an. Neue und gelöschte Zeilen zählen weiter (`weiterzaehlen`), aber nur, was vorher fortlaufend war. „3. Januar“ über „9. März“ bleibt so. Internetadressen werden beim Senden zu Links. Entwürfe behalten das, auch welche aus Outlook. Was Outlook sonst an Gestaltung kennt, geht beim Weiterschreiben verloren. Strg+Z holt gelöschten Text ohne seine Gestaltung zurück.
- Dateien lassen sich überall in den Bereich Mails ziehen, auch in Tickets, dazu mit Strg+V einfügen, ebenso Bilder. Die App hält sie beim Anhängen fest, spätere Änderungen gehen nicht mit. Zellen aus Excel gehen als Tabelle hinaus. Zellen mit der Maus aus Excel ziehen und Anhänge direkt aus Outlook ziehen geht nicht, GPUI nimmt nur echte Dateien.
- Nach „Senden“ bleibt die Mail zehn Sekunden hier. „Zurückholen“ unten öffnet sie wieder. Wer das Fenster in der Zeit schließt, schickt sie sofort ab. Stürzt die App in den zehn Sekunden ab, ist die Mail weg.
- In ein anderes Postfach verschobene Mails holt „Rückgängig“ nicht zurück, Exchange nennt ihren neuen Namen nicht. Die App lädt sie dort neu.
- Eine Änderung zeigt die App sofort und nimmt sie zurück, wenn der Server sie ablehnt. Jede geht genau einmal hinaus. Bricht beim Senden die Verbindung ab, sagt die App, dass du unter „Gesendete Elemente“ nachsehen sollst, und schickt nichts von selbst noch einmal.
- Antworten und Weiterleiten baut Exchange selbst zusammen: Die App schickt nur den neuen Text, die alte Mail kommt auf dem Server darunter.
- Geöffnete Anhänge liegen in `%LOCALAPPDATA%\DeskPulse-Probe\anhaenge`, mit dem Vermerk „aus dem Internet“, und verschwinden beim Start nach drei Tagen.
- Nur https mit gültigem Zertifikat und mindestens TLS 1.2, `http` nur zum eigenen PC. Umleitungen zu anderen Servern werden abgelehnt.
- Ein falsches Passwort geht nur einmal hinaus, sonst sperrt der Server das Konto.
- Der PC muss in der Domäne sein, dann finden sich Server und Räume ohne Eingabe: Das Active Directory nennt die Mailadresse, die Adresse für Autodiscover und alle Räume. Ohne Domäne kommen Räume aus den Raumlisten von Exchange. Die Räume aus der Domäne merkt sich die App drei bis sechs Tage, verschlüsselt neben den Einstellungen. Nennt die Domäne mehrere Server für Autodiscover, kommen die vom eigenen Standort zuerst.
- Die App verlangt immer ausdrücklich das Postfach zum Windows-Konto. Ohne das öffnete sie am 23.12.2026 ein anderes: Windows hatte für den Namen des Mailservers eine zweite Anmeldung gespeichert und nahm sie ungefragt. Passt die Anmeldung nicht, versucht die App den Servernamen aus dem Active Directory, sonst meldet sie einen Fehler.
- Gestaltete Mails zeigt das WebView2, mit ihren eingebetteten Bildern. Bilder aus dem Netz kommen erst auf Klick, nur für diese Mail und nur über https. Skripte laufen nicht. Im Dunkeln rechnet `kern/src/farbe.rs` die Farben um, „Auf Weiß“ zeigt die Mail unverändert.
- `--echt` schreibt keine Mails und Termine auf die Platte, nur geöffnete Anhänge. Geöffnete Mails gelten als gelesen. Ein Raum, zu dem der Server nichts sagt, heißt „nicht bekannt“, nie „frei“.
- Neue Mails und eigene Termine meldet der Server sofort, über eine zweite Verbindung, die offen bleibt. Bricht sie ab, baut die App sie neu auf. Nach dem Aufwachen beginnen alle Leitungen gleich neu (`ruhe::aufgewacht`). Geteilte Postfächer warten auf die Leitung zum eigenen, damit ein falsches Passwort nur einmal hinausgeht. Zusätzlich fragt sie alle zwei bis drei Minuten nach, denn Raumbuchungen von anderen meldet der Server nicht. Solange der Server von selbst meldet, sind das nur Kalender und Räume, und nur, wenn vorne Kalender oder Startseite offen sind; alles andere kommt jedes achte Mal. Die freien Zeiten der Gäste kommen zu fünfzig in einer Anfrage. Bei Firmen mit mehreren Domänen im Verzeichnis fragt die App Exchange nach Leuten und Räumen, das eigene Verzeichnis kennt nur die der eigenen Domäne. Ob eine andere Domäne zur Firma gehört, sagt ihr ein Postfach dort oder der Kopf der Mail (`X-MS-Exchange-Organization-AuthAs`). Bis zu fünfzig Räume gehen in eine Anfrage. Hat die Firma mehr als vierzig, sucht sich jeder seine aus. Bittet Exchange um eine Pause, hält sich die App daran, und alle Wartezeiten sind auf jedem PC etwas anders.
- Mehrere Mails: Löschen, Archivieren, Verschieben, Ziehen, Gelesen, Fahne und Rückgängig gelten für die ganze Auswahl, bis zu 50 je Anfrage (`aendern_viele`). Antworten und Weiterleiten gehen wie in Outlook nur mit einer. Strg+A nimmt nur, was schon geladen ist. Was aus der Liste verschwindet, ist nicht mehr ausgewählt.
- Suche: Geladene Mails zeigt die App sofort, danach fragt sie den Server, 20 Ordner auf einmal, je Ordner die neuesten 50 Treffer. So findet sie auch Wörter mitten in alten Mails. Was man tippt, ist immer normaler Text, nie ein Suchbefehl (`suchfrage` in `ews.rs`). Treffer stehen erst in der Ordnerliste, wenn sie bis dorthin geladen ist. Ließ sich ein Ordner nicht durchsuchen, steht das unten. In `--echt-probe` findet „plan“ alles, „geht nicht“ zeigt den Fehler. Noch nie an einem echten Exchange gelaufen.

Geprüft gegen Stalwart 1.3.2 auf dem eigenen PC mit erfundenen Daten: beide Wege zeigen dasselbe, eine Raumbuchung erscheint als belegt. Windows-Anmeldung gegen einen kleinen Testserver von Windows. Exchange 2019 mit Windows-Anmeldung über Negotiate: siehe oben, in der VM.

Stalwart nimmt keine Windows-Anmeldung an, und Räume zeigt es erst mit `allowDirectoryQueries`. Raumlisten sind dort Verteiler, in denen Räume stehen.

## Messen

`.\messen.ps1`, mit nur zwei Kernen `.\messen.ps1 -Kerne 2`. Dauert knapp zwei Minuten. Das Fenster dabei nicht verdecken.

Ergebnis vom 23.12.2026, Windows 11, Core Ultra 7 265, Intel-Grafik, 2560 × 1440 bei 120 Hz:

| | Ziel | normal | ohne Grafikkarte (WARP) | WARP, 2 Kerne |
| --- | --- | --- | --- | --- |
| Zeit bis zum Fenster | unter 1 s | 0,14 s | 0,06 s | 0,06 s |
| Speicher Startseite | unter 200 MB | 85 MB | 60 MB | 54 MB |
| Speicher 10.000 Mails | unter 200 MB | 93 MB | 60 MB | 55 MB |
| Speicher mit WebView2 | unter 200 MB | **425 MB** (219 MB davon privat) | 391 MB | 387 MB |
| Leerlauf, Anteil eines Kerns | 0 % | rund 1 % | unter 1 % | unter 1 % |
| 10.000 Mails scrollen | kein Ruckeln | 120 Bilder/s | 120 Bilder/s | 120 Bilder/s |
| Bild in 2560 × 1440 | 60 Bilder/s | 120 Bilder/s | 120 Bilder/s | 111 Bilder/s |

- Die Spalte „normal“ ist mit Ordnern und Kalender gemessen, die WARP-Spalten noch mit der Fassung davor.
- Kein Bild brauchte beim Scrollen länger als 20 ms. Das große Bild kostet normal 0,8 Kerne, mit WARP knapp 2.
- Die Zeit läuft vom Start des Prozesses bis zum ersten gezeichneten Bild. Es waren Starts kurz nacheinander, der allererste nach dem Einschalten dauert länger.
- Mit zwei Kernen, aber Grafikkarte, waren die Werte in der Fassung davor wie normal.
- „Zwei Kerne“ heißt: zwei Kerne dieses schnellen PCs. Ein alter PC ist langsamer.
- Für WARP wurde eine Kopie von GPUI geändert, die liegt nicht im Repo.
- GPUI wacht bei jedem Bildschirmtakt kurz auf, auch minimiert. Messbar ist das kaum, ganz still steht die App aber nicht.

## HTML-Mails: GPUI oder WebView2

| | Einfach (GPUI) | Original (WebView2) |
| --- | --- | --- |
| Aussehen | Text, Listen, echte Tabellen, Links, eingebettete Bilder. Keine Farben, Spalten oder Ausrichtung der Mail | wie im Browser |
| Speicher | 6 MB mehr | rund 330 MB mehr, 6 weitere Prozesse |
| Zeit | sofort | 0,25 bis 0,35 s |
| Dunkel | ja | Mail bleibt hell |

„Original“ ist der Normalfall, „Nur Text“ gibt es auf Knopfdruck. Das WebView2 startet mit der ersten gestalteten Mail und bleibt dann bereit: Die erste braucht rund 0,25 Sekunden, jede weitere rund 0,02. Der Speicher aus der Tabelle bleibt dafür belegt, bis die App zugeht.

Das WebView2 ist gesperrt: keine Skripte, jede Anfrage abgelehnt, Links öffnen nichts. Geprüft am 23.12.2026 mit einer bösartigen Testmail, 29 Tricks gegen einen Zähler auf dem eigenen PC: 0 Verbindungen. Nach „Bilder laden“ kamen nur Bilder über https. Rahmen und Filme entfernt `html::seite` ganz, denn für sie baut WebView2 eine Verbindung auf, bevor es fragt.

## Geprüft

Am echten Windows 11: Hell, Dunkel, schmal, breit. Alles mit der Tastatur, auch in die HTML-Mail und wieder hinaus. Umlaute und Emoji im Suchfeld, Markieren und Kopieren. Größe und Platz auf zwei Bildschirmen, maximiert, mit fehlendem Bildschirm und kaputter Datei. Windows erkennt den Maximieren-Knopf, daran hängen die Snap-Layouts. Namen, Rollen und Fokus so gelesen, wie ein Vorleser sie bekommt. Mails und Kalender: Kürzel, Rechtsklick, Ordnerbaum, Ziehen, Schreiben, Raum buchen, doppelte Buchung, Löschen. Klicks und Ziehen kamen vom Testskript, nicht von Hand. Der Bau mit den Build Tools von Microsoft läuft seit dem 23.12.2026, mit allen Tests und einer AMD-Grafikkarte.

## Nicht geprüft

- **Alles, was in einem echten Postfach etwas ändert:** Senden, Entwürfe, Fahnen, Gelesen, Verschieben, Löschen, Termine und Einladungen. Geprüft mit `--echt-probe`, Tests, am Testserver und am Exchange in der VM, in einem echten Postfach nie. Probier es zuerst mit einer Mail an dich selbst.
- Geteilte Postfächer und Kalender, automatische Antwort, Sortieren, Filter, Kategorien, Ordner ändern und leeren, Wichtigkeit, Einladungen in der Mail, Mails als Anhang und die Absenderprüfung (`dmarc=fail`) in einem echten Postfach. Mails als Anhang und die Absenderprüfung liefen auch in der VM nicht.
- Drucken auf Papier, auch mit dem Knopf neben der Vorschau. Geprüft ist dort nur die Antwort, wenn es den Drucker nicht gibt. Das Druckfenster ging auf, die Vorschau ist angesehen, auch mit einer Mail, die den Kopf fälschen will.
- Einen echten Anhang von Exchange öffnen, Speichern unter und Dateien hineinziehen.
- Alter PC, virtuelle Maschine, Remotedesktop, Windows 10.
- Bildschirme mit verschiedener Skalierung, hier hatten beide 100 %.
- Hoher Kontrast, Hell/Dunkel und reduzierte Bewegung beim Umschalten in Windows. Gesehen sind sie nur über die Schalter.
- Die Sprachausgabe mit den Ohren. Die Emoji-Auswahl mit Win + Punkt von Hand, das Emoji kam vom Testskript.
- Snap-Layouts mit den Augen.

## Fehlt noch

Im Vergleich zu Outlook: in geteilten Kalendern Leute und Räume einladen, S/MIME. Mails zurückrufen geht nicht, Exchange bietet es Programmen wie diesem nicht an. Automatische Updates kommen erst mit dem Microsoft Store, die einzelne exe hat keine. Außerdem fehlt das kleine Schrumpfen beim Drücken (GPUI kann Elemente nicht skalieren).

## Fallen

- Mit der GNU-Fassung von Rust stürzt `konto` schon beim Start ab, wenn dessen eigener Linker bindet. Mit `rust-lld` geht es, mit den Build Tools stellt sich die Frage nicht.
- WinHTTP nimmt bei `localhost` und IP-Adressen die Windows-Anmeldung, auch wenn man es verbietet. Darum läuft die erste Anfrage mit `WINHTTP_DISABLE_AUTHENTICATION`.
- Kürzel hängen an der App (`Fenster::kurz`), nicht an einem Element. Sonst sind sie tot, solange nichts den Fokus hat.
- Ein Klick auf einen Namen im Kopf der Mail zeigt, bis wann jemand frei ist (`kern/src/frei.rs`). Die App fragt nur nach Zeiten, nie nach Titeln, und nur bei Adressen mit derselben Domain wie die eigene.
- Nach einer Taste gilt in GPUI nichts als unter der Maus, bis sie sich bewegt. Dateien aus dem Explorer melden keine Bewegung, darum hilft `on_drag_move` in `main.rs` nach. Zum Prüfen: `--echt-probe --faellt <Datei>`.
- Hover immer mit `drueber(s, …)` und nur an Elementen mit eigener `id`. Ohne `id` zeichnet GPUI beim Drüberfahren nicht neu. Tests mit künstlicher Maus zeigen den Fehler nicht, sie lösen nebenbei ein Neuzeichnen aus.
- Edge kann mitten im Betrieb abstürzen (gesehen mit acht Fenstern zugleich, `0xc0000005`). Dann fängt die Mail einmal neu an, beim zweiten Mal kommt der Text.
- Braucht das WebView2 länger als knapp eine Sekunde, steht so lange schon der Text da. Antwortet es 25 Sekunden nicht, startet es einmal neu, danach bleibt für diese Mail der Text.
- Das WebView2 liegt über allem. Solange ein Menü offen ist, wird es ausgeblendet.
- GPUI 0.3 verpasst beim Start „Fenster ist aktiv“, ein Vorleser kennt den Fokus dann nicht. `system::aktiv_nachmelden` behebt das.
- `tab_index` am Element gilt nicht, wenn es einen eigenen `FocusHandle` hat. Dann `.tab_stop(true)` am Griff setzen.
- In Tests kein `use super::*`, wenn die Datei `gpui_kit::*` einbindet, das bringt ein anderes `#[test]` mit.

## Kalender: Termine ändern

Anlegen, Verschieben (auch mit der Maus), Ändern, Löschen, Einladen, Räume buchen, Serien und Antworten auf Einladungen laufen über EWS und JMAP.

- `konto/src/termin.rs` beschreibt, was man tun kann, `konto/src/ews/kalender.rs` übersetzt es für Exchange, `app/src/kalender/termin.rs` ist die rechte Seite. `konto/src/speicher.rs` ist der Kalender der Demo und von `--echt-probe`.
- Vor jeder Änderung holt die App den Termin frisch. Hat ihn inzwischen jemand geändert, schreibt sie nichts und sagt das. Geändert wird nur, was im Formular anders ist.
- Bricht die Verbindung beim Schreiben ab, weiß niemand, ob es ankam. Die App sagt das und versucht es nicht von selbst noch einmal, sonst gingen Einladungen doppelt hinaus.
- Zeiten gehen als UTC mit dem Namen der Windows-Zeitzone hinaus, nur so bleiben Serien über die Zeitumstellung bei derselben Uhrzeit.
- Bei „Ganze Serie“ ändert sich nur die Uhrzeit, nicht der Tag. Für einen anderen Tag oder Abstand wählt man bei „Wiederholen“ etwas Neues, etwa „Wöchentlich“. Das gilt dann für die ganze Serie, auch für vergangene Termine, und einzeln geänderte fallen auf sie zurück.
- Neue Termine gehen auch in geteilte Kalender und in die von Kollegen, wenn man dort schreiben darf. Einladen geht dort nicht.
- Ändert man den Text eines gestalteten Termins, bleibt nur der reine Text übrig.
- In `--echt-probe` scheitert jeder Termin mit „geht nicht“ im Titel. So sieht man, wie Fehler aussehen.
- Am Exchange in der VM gelaufen, auch mit Räumen, Serien, Weiterleiten und anderer Zeit.

## Einstellungen und Startseite

- Einstellungen stehen in `einstellungen.json` neben `fenster.json` (`kern/src/einstellungen.rs`). Kaputte oder fehlende Felder fallen einzeln auf den Standard zurück. Schalter gehen vor. Mit `--groesse` oder `--messen` gilt die Datei nicht, dann ändert auch „Mit Windows starten“ nichts.
- „Beim Start: Echtes Postfach“ gilt, wenn weder `--echt` noch `--echt-probe` noch `--demo` dasteht. `--demo` erzwingt die Demo.
- Zugänge zu Zammad und Proxmox: erst prüfen, dann in die Anmeldeinformationsverwaltung von Windows, dann `ZugaengeNeu`. Ohne `--echt` ist das nur gespielt. Eine Adresse mit „falsch“ zeigt dort einen Fehler. Bei Proxmox mit eigenem Zertifikat zeigt die App erst den Fingerabdruck, und warnt, wenn er sich geändert hat.
- „Was dich gerade braucht“ rechnet `kern/src/brauche.rs`. Tickets und Systeme kommen über `TicketSeite::offene` und `SystemSeite::probleme` dazu. Fahnen sieht die App nur bei geladenen Mails im Posteingang.
- „Später“ steht mit `--echt` in `spaeter.json`, nur als Prüfzahl, ohne Namen und Betreff. Kommt etwas dazu, meldet sich die Sache trotzdem.
- Hinweise von Windows laufen über `Shell_NotifyIcon` (`app/src/hinweis.rs`). Das Zeichen neben der Uhr ist nur da, solange ein Hinweis zu sehen ist. `--hinweise` zeigt sie auch mit `--echt-probe`, dort kommt nach 20 Sekunden eine neue Mail.
Die Firma kann `OfflineMail` und `UpdateCheck` für alle festlegen, siehe README und `system::vorgabe`. Der Schalter zeigt dann, was gilt, und lässt sich nicht umlegen.

## Systeme

Server, Fernzugriff und Webseiten. Logik in `kern/src/{systeme,fern}.rs`, Netz in `konto/src/{proxmox,siegel,seiten,fernstart}.rs`, Anzeige in `app/src/systeme.rs` und `app/src/systeme/`. Je Proxmox läuft ein Faden (`draht.rs`), je Aktion ein weiterer, der die Aufgabe bis zum Ende verfolgt. In der Demo antwortet `proxmox_probe.rs` anstelle des Servers, der Rest ist derselbe Weg.

- **Eigenes Zertifikat:** Kennt Windows es nicht, zeigt die App den Fingerabdruck und wartet auf „Vertrauen“. Vor jeder Anfrage wird er verglichen. Passt er nicht, geht kein Byte der Anfrage hinaus, auch nicht das Token.
- **Dateien** in `%LOCALAPPDATA%\DeskPulse-Probe`: `vertraut.json` (Fingerabdrücke), `fern.json`, `seiten.json`, `fern\<Nummer>.rdp`. Passwörter stehen in keiner. Eine unlesbare Datei bleibt als `.kaputt` liegen.
- **Fernzugriff:** `mstsc.exe` und `ssh.exe` starten direkt aus dem Windows-Ordner, ohne Shell. Adressen und Namen gehen nur durch, wenn jedes Zeichen erlaubt ist.
- **Tests mit echtem TLS** laufen nur auf Wunsch und nur auf diesem PC. Sie brauchen OpenSSL: `OPENSSL=<Pfad zu openssl.exe> cargo test --release -p deskpulse-konto --lib siegel -- --ignored`

Nicht geprüft: ein echter Proxmox, ein echter Start von Remotedesktop und SSH.
## Tickets

- `konto/src/zammad.rs` spricht mit Zammad, `ticketdraht.rs` ist der Faden dazu, `tickets.rs` zeichnet Ansichten und Liste, `tickets/` das Ticket und das Schreiben. Alle zwei Minuten und nach jeder Änderung wird nachgesehen.
- Ohne `--echt` antwortet `konto/src/ticketprobe.rs`, ein erfundenes Zammad im Speicher.
- Was der Kunde sehen kann, fragt vor dem Abschicken nach. Jeder Weg (intern, E-Mail, öffentlich, Telefonat) hat seinen eigenen Entwurf, damit aus einer Notiz nie eine Mail wird.
- Anhänge landen in `%LOCALAPPDATA%\DeskPulse-Probe\anhaenge` mit der Marke „aus dem Internet“ (`ticketdatei.rs`). Programme und Skripte werden nur gespeichert, nie geöffnet. Aufgeräumt wird dort noch nicht.
- Noch nie an einem echten Zammad geprüft.
