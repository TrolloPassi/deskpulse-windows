# Sicherheitsprüfung der Windows-App

Stand: 25.12.2026, Zweig `windows-outlook-ordner`. Geprüft hat sie der Entwickler selbst, mit anerkannten, kostenlosen Werkzeugen, angelehnt an OWASP ASVS 5.0. **Das ist kein Zertifikat und kein Test durch eine unabhängige Stelle.**

So darf man es sagen: „Mit BinSkim, OSV-Scanner, RustSec, Semgrep, Gitleaks und Microsoft Defender geprüft, und selbst gegen OWASP ASVS 5.0 Stufe 1 abgeglichen.“ So nicht: „zertifiziert“, „OWASP-geprüft“ oder „sicher“.

## Ergebnis der Werkzeuge

| Werkzeug | Von | Was es prüft | Ergebnis |
| --- | --- | --- | --- |
| BinSkim 4.4.9 | Microsoft | Schutzfunktionen der fertigen exe | 16 von 19 zutreffenden Regeln gut, 3 offen (unten) |
| OSV-Scanner 2.8.1 | Google | bekannte Lücken in 741 fremden Bausteinen | keine Lücke, 5 Hinweise „nicht mehr gepflegt“ |
| cargo-deny 0.22.3 mit RustSec | Embark, Rust-Gemeinschaft | Lücken, Lizenzen, Herkunft | gut |
| Semgrep 1.190 | Semgrep | 254 Regeln über unseren Quelltext | 111 Hinweise, alle angesehen, keine Lücke (unten) |
| Gitleaks 8.30.1 | Gitleaks | Passwörter und Schlüssel im ganzen Verlauf | nichts gefunden |
| Microsoft Defender | Microsoft | Schadsoftware in der exe | keine Bedrohung |
| SonarQube Community 26.10 | Sonar | Qualität und Sicherheit im Quelltext | Sicherheit A. **Zählt hier nicht:** Es hat keine einzige Sicherheitsregel für Rust |
| Code-Prüfung durch Claude | Anthropic | die Änderungen dieses Zweigs, nur gelesen | keine Lücke, ein Fehler gefunden und behoben (unten) |

Dazu eigene Tests:

- **Bösartige Mail** (`werkzeug/angriff.py`): In Edge ohne Schutz löste sie 47 Verbindungen aus, in der App keine.
- **Echte Betrugsmails:** die ganze öffentliche Sammlung `phishing_pot`, 13.804 Mails mit gestaltetem Inhalt. Nach dem Filter der App öffnete Edge sie alle, ohne eine Verbindung nach draußen. Ohne Filter lösten schon 301 davon 905 aus. Die 200 heikelsten (Skripte, Formulare, Rahmen) und 60 weitere waren in der App selbst offen, ebenfalls ohne Verbindung. Alle Adressen zeigten dabei auf den eigenen PC. Nicht dabei: 378 Mails nur aus Text oder ohne Inhalt, und die echten Anhänge.
- **Virenprogramm:** Defender sperrt über die App das harmlose Prüfmuster von Microsoft.
- **Drucken:** Eine Mail kann den gedruckten Kopf mit Absender und Empfängern weder überdecken noch fälschen. Für die Vorschau macht Edge ein PDF daraus, und Windows malt es in der App. Das passiert nur, wenn jemand auf Drucken geht.
- **Gefährliche Anhänge:** `.exe`, `.lnk`, `.scr` und `.bat` starten beim Anklicken nicht, auch mit falschem Namen wie `Rechnung.pdf.exe`.
- **Verstümmelte Mails** (`kern/tests/kaputt.rs`): zufällig beschädigt, nichts kommt am Filter vorbei, nichts stürzt ab.
- **Falsches Zertifikat:** Beim Server kommt kein einziges Zeichen an.
- **Alte Verschlüsselung:** Ein Server mit TLS 1.1 wird abgelehnt.
- **Anfragen an Exchange** (`werkzeug/schema.py`): alle passen zum Schema von Microsoft.

## Was bei der Prüfung gefunden und behoben wurde

- Die App überließ es Windows, welche Verschlüsselung mindestens gilt. Jetzt immer TLS 1.2 oder neuer.
- Schutz des Prozessors gegen verbogene Rücksprünge (CET) war aus, jetzt an.
- Fremde DLLs neben der App hätten sich laden lassen. Windows-DLLs kommen jetzt nur noch aus System32.
- In der exe standen Pfade mit dem Benutzernamen vom Bauen. `werkzeug/fassung.py` baut ohne.
- Outlook-Nachrichten (`.msg`) und einige andere Anhänge, die Windows zu einem fremden Server führen können, ließen sich direkt öffnen. So verriet Outlook im November 2026 die Windows-Anmeldung. Die App speichert sie jetzt nur noch.
- Ein Bild aus dem Netz hätte nach einem Passwort fragen können, und eine Mail etwas herunterladen. Beides ist gesperrt. Das ist nur eingebaut, ein eigener Angriffstest dafür fehlt.
- Wer einen Entwurf mit Anhängen weiterschrieb und schnell die Mail wechselte, bei dem konnten sich die Anhänge von selbst öffnen. Jetzt öffnet sich nur, was jemand anklickt.
- Bei einer Einladung war nicht zu sehen, wenn die Antwort an jemand anderen als den Absender geht. Jetzt steht es dabei.
- Auf langsamen PCs brach die App Edge nach acht Sekunden ab und zeigte danach nur noch Text. Jetzt steht der Text sofort da, und die Gestaltung kommt nach.
- Stürzte Edge ab, blieb eine gestaltete Mail leer. Jetzt lädt sie neu.

## Mails auf dem PC

Mails der letzten 6 Monate liegen ab Werk auf der Platte, wie bei Outlook. „Auch ohne Verbindung lesen“ in den Einstellungen schaltet das aus und löscht sie. Die Werkzeuge oben haben diesen Teil noch nicht geprüft.

- Windows verschlüsselt jede Datei (DPAPI) für das angemeldete Konto. Dateinamen sind nur Nummern. Ein Test sucht in den Dateien nach lesbarem Text.
- **Das schützt nicht vor allem:** Jedes Programm, das unter demselben Windows-Konto läuft, kann sie öffnen, ebenso wer das Windows-Passwort kennt. Gegen einen gestohlenen PC hilft zusätzlich BitLocker.
- Wird ein Konto in der Firma gesperrt, bleiben die Mails auf dem PC, bis jemand es ausschaltet oder den Ordner löscht. Nimmt der Server die Anmeldung nicht an, zeigt die App sie nicht.
- Anhänge werden nicht abgelegt. Gestaltete Mails gehen durch denselben Filter wie sonst.

## Offene Hinweise der Werkzeuge

- **BinSkim BA2014** (Stapelschutz in einzelnen Funktionen): rund 580 Funktionen, alle aus der fertigen Rust-Bibliothek (`core`, `std`, `alloc`, `panic_unwind`, `compiler_builtins`, `std_detect`). Keine ist von uns, keine aus FreeRDP oder OpenSSL. Rust prüft Grenzen selbst. Weg ginge der Hinweis nur mit einer selbst gebauten Rust-Bibliothek.
- **BinSkim BA2024** (Schutz gegen Spectre, nur eine Warnung): BinSkim kann bei FreeRDP und unserer kleinen C-Brücke nicht nachsehen, weil dort die Angaben zum Bauen fehlen. Es sagt nicht, dass der Schutz fehlt. `werkzeug/freerdp.py` baut FreeRDP und OpenSSL mit `/Qspectre`, `fern/build.rs` die Brücke ebenso.
- **BinSkim BA2026** (`/sdl`, nur eine Warnung): Der Schalter gehört zum C++-Compiler von Microsoft. Unser Code ist Rust und kennt ihn nicht.
- **C-Laufzeit:** Ein kleiner Teil von Microsoft steckt fest in der exe, weil die App sonst auf einem frischen Windows nicht startet. Bekommt er eine Lücke, hilft nur eine neue Fassung von uns. Der größere Teil kommt von Windows und wird mit ihm aktualisiert.
- **OSV:** `ttf-parser` (Schriften, kommt mit GPUI) wird nicht mehr gepflegt. `paste`, `zvariant`, `zvariant_derive` und `zbus_names` stehen nur in der Liste, in der Windows-App stecken sie nicht.
- **Semgrep:** 94 Hinweise zeigen auf `unsafe`, das sind Aufrufe von Windows. Die 10 temporären Ordner gehören zu Tests, die 5 Netzabrufe zu unseren Werkzeugen. 2 betreffen die Startschalter und den eigenen Programmpfad. „Angesehen“ heißt nicht, dass jede `unsafe`-Stelle von Fremden geprüft wurde.

## OWASP ASVS 5.0, Stufe 1

ASVS ist für Webanwendungen gemacht. Von 70 Anforderungen treffen 25 auf ein Programm wie dieses zu. Der Rest betrifft Server, Cookies oder Anmeldedienste, das liegt bei Exchange, Zammad und Proxmox.

**19 erfüllt, 5 teilweise, 1 offen.**

| Nr. | Thema | Stand |
| --- | --- | --- |
| 1.2.1, 1.2.2, 1.2.3 | Fremde Zeichen in HTML, XML, Adressen, JSON | erfüllt |
| 1.2.5 | Programme starten ohne Befehlszeile, Zeichen fest erlaubt | erfüllt |
| 1.3.1 | HTML säubern mit bekannter Bibliothek | teilweise: eigener Filter. Dahinter sind Skripte aus, eine strenge CSP gilt und jede Anfrage ist gesperrt |
| 1.3.2 | Kein Ausführen von Text als Code | erfüllt |
| 1.5.1 | XML ohne fremde Verweise (XXE) | erfüllt, DOCTYPE wird abgelehnt |
| 2.1.1 | Regeln für Eingaben beschrieben | teilweise, verstreut im docs/entwickeln.md und im Code |
| 2.2.1 | Eingaben geprüft | erfüllt |
| 3.2.1, 3.2.2 | Fremder Inhalt eingesperrt, Text bleibt Text | erfüllt |
| 5.2.1 | Größen begrenzt | erfüllt |
| 5.2.2 | Endung und Inhalt einer Datei passen zusammen | teilweise: Die Endung zählt, der Inhalt geht nur ans Virenprogramm |
| 5.3.2 | Dateinamen gesäubert | erfüllt |
| 6.2.6, 6.2.7, 6.2.8 | Passwortfelder verdeckt, Einfügen geht, nichts gekürzt | erfüllt |
| 11.4.1 | Nur sichere Prüfsummen, wo es um Sicherheit geht | erfüllt, SHA-256 |
| 12.1.1 | Mindestens TLS 1.2 | erfüllt |
| 12.2.1 | Immer verschlüsselt | erfüllt, `http` nur zum eigenen PC |
| 13.4.1 | Keine Daten der Versionsverwaltung in der Fassung | erfüllt |
| 14.2.1 | Nichts Geheimes in Adressen | erfüllt, Token gehen in der Kopfzeile |
| 14.3.1 | Daten nach dem Ende weg | teilweise: Geöffnete Anhänge bleiben bis zu drei Tage auf dem PC |
| 15.1.1 | Frist, bis Lücken in Bausteinen behoben sind | **offen**, noch festzulegen |
| 15.2.1 | Bausteine innerhalb dieser Frist aktuell | teilweise: Die Prüfung läuft, die Frist fehlt |

## Noch nicht geprüft

- Euer Server selbst: Exchange 2019 bekommt von Microsoft seit Oktober 2025 keine normale Unterstützung mehr, auch die bezahlten Updates endeten im Oktober 2026. Das kann die App nicht ausgleichen.
- Echtes Zammad und Proxmox. Exchange 2019 lief nur in einer VM mit erfundenen Leuten.
- Der Hinweis auf neue Fassungen (`konto/src/neues.rs`) fragt einmal am Tag `api.github.com`, ohne Anmeldung und ohne Angaben über den Nutzer. GitHub sieht dabei die IP-Adresse. Die App lädt und startet nichts, sie öffnet nur eine fest eingebaute Seite.
- Ein Mailserver ohne Exchange, außer dem Testserver (Stalwart) auf dem PC. Name und Passwort dafür liegen in der Anmeldeinformationsverwaltung von Windows und gehen nur über `https` und nur an den eingetragenen Server.
- Andere Virenprogramme als Defender. Antwortet keins, geht der Anhang trotzdem auf, und nur das Protokoll sagt es.
- Ob eine Mail Betrug ist, erkennt die App selten: Bei 1.046 der 13.804 Betrugsmails warnt sie vor einem Link. Das Aussortieren bleibt Sache des Mailservers.
- Die exe ist nicht signiert. Windows warnt beim ersten Start, und niemand kann sehen, von wem sie kommt. Aus dem Microsoft Store käme sie signiert.
- Ein Test durch Fremde. Vor einem Einsatz in der ganzen Firma sollte eure IT oder ein Dienstleister darauf schauen.

## Wiederholen

`python werkzeug/pruefen.py --lang` macht cargo-deny, Gitleaks, Schutz der exe, Angriffsmail und alle Tests. BinSkim, OSV-Scanner, Semgrep und Defender liefen von Hand, alle nur auf diesem PC, ohne etwas hochzuladen.
