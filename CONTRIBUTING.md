# Mitmachen

Schön, dass du helfen willst. Deutsch oder Englisch, beides geht. *(English is fine, too.)*

## Fehler melden

Nimm die Vorlage. Am meisten helfen: was du getan hast, was passiert ist, welche Fassung und welcher Server. **Keine echten Mails, Namen, Adressen oder Passwörter**, auch nicht auf Bildern. Mit `--demo` lassen sich Bilder mit erfundenen Daten machen.

## Code beitragen

1. Bei allem, was größer ist als eine kleine Korrektur, erst ein Issue. Sonst baust du vielleicht etwas, das nicht passt.
2. Ein Pull Request, ein Thema. Kleine gehen schneller.
3. Neue Logik bekommt einen Test, eine Korrektur einen Test, der vorher rot war.
4. Vorher `cargo fmt` und `python werkzeug/pruefen.py`. Am Ende muss „Fehler: 0“ stehen. Geht das bei dir nicht, schreib dazu, was du geprüft hast.
5. Neue Bausteine von außen nur mit gutem Grund. Danach `python werkzeug/lizenzen.py`.

Mit einem Pull Request stellst du deinen Beitrag unter die [GPL-3.0](LICENSE) und bestätigst, dass du das darfst.

## Mit KI geschrieben

Ist erlaubt. Ein Teil von DeskPulse ist selbst so entstanden. Es gilt dasselbe wie für alles andere:

- Schreib in den Pull Request, dass und womit.
- Lies und verstehe jede Zeile, bevor du sie schickst. Fragen dazu beantwortest du.
- Behaupte nur Tests, die wirklich gelaufen sind.
- Massenhaft erzeugte oder ungeprüfte Beiträge werden ohne lange Begründung geschlossen.

Hinweise für Agenten stehen in [AGENTS.md](AGENTS.md).

## Regeln im Code

- Namen, Texte und Kommentare auf Deutsch, kurz, mit Du.
- `kern` kennt weder Netz noch Anzeige, `konto` keine Anzeige.
- Was die App verlässt, geht nur durch `app/src/draussen.rs`.
- Farben, Abstände und Schriften nur aus `design/tokens.json`.
- Nichts darf so tun, als hätte es geklappt, solange der Server es nicht bestätigt hat.
