"""Lässt eine Datei von VirusTotal prüfen und schreibt das Ergebnis auf. Läuft bei jedem Release auf GitHub.

    python werkzeug/virustotal.py DeskPulse.exe ORDNER
Der Schlüssel steht in VT_API_KEY. Die Datei ist danach bei VirusTotal für andere zu sehen.
In ORDNER liegt dann `virustotal.md` für den Text zum Release. Die Kachel in den READMEs bekommt das neue Ergebnis.
"""
import datetime, hashlib, json, os, pathlib, re, sys, time, urllib.error, urllib.parse, urllib.request, uuid

HIER = pathlib.Path(__file__).resolve().parent.parent
KACHEL = HIER / "docs/bilder/virustotal.svg"
API = "https://www.virustotal.com/api/v3"
ANFANG, ENDE = "<!-- virustotal:start -->", "<!-- virustotal:end -->"


def fragen(adresse, daten=None, art=None):
    kopf = {"x-apikey": os.environ["VT_API_KEY"], "accept": "application/json"} | ({"content-type": art} if art else {})
    for versuch in range(5):
        try:
            with urllib.request.urlopen(urllib.request.Request(adresse, daten, kopf), timeout=300) as r:
                return json.load(r)
        except urllib.error.HTTPError as e:
            if e.code == 404:
                return None
            # Kostenlos gehen nur vier Fragen in der Minute.
            if e.code != 429 or versuch == 4:
                raise SystemExit(f"VirusTotal antwortet mit {e.code}.") from None
            time.sleep(60)


def hochladen(name, inhalt):
    grenze = uuid.uuid4().hex
    kopf = f'--{grenze}\r\nContent-Disposition: form-data; name="file"; filename="{name}"\r\nContent-Type: application/octet-stream\r\n\r\n'
    # Über 32 MB braucht es eine eigene Adresse. Sie geht auch für kleinere.
    ziel = fragen(f"{API}/files/upload_url")["data"]
    # Die Anleitung zeigt hier http. Darüber ginge der Schlüssel offen durchs Netz.
    ziel = re.sub(r"^http://", "https://", ziel)
    host = urllib.parse.urlsplit(ziel).hostname or ""
    if not (ziel.startswith("https://") and host.endswith(".virustotal.com")):
        raise SystemExit(f"VirusTotal nennt eine fremde Adresse zum Hochladen: {host}")
    da = fragen(ziel, kopf.encode() + inhalt + f"\r\n--{grenze}--\r\n".encode(), f"multipart/form-data; boundary={grenze}")
    return da["data"]["id"]


def pruefen(name, inhalt, pause=30):
    """Zahl der Funde, Zahl der Scanner und Tag der Prüfung."""
    summe = hashlib.sha256(inhalt).hexdigest()
    da = fragen(f"{API}/files/{summe}")
    if not da or not da["data"]["attributes"].get("last_analysis_date"):
        nummer = hochladen(name, inhalt)
        for _ in range(60):
            time.sleep(pause)
            if fragen(f"{API}/analyses/{nummer}")["data"]["attributes"]["status"] == "completed":
                break
        else:
            raise SystemExit("VirusTotal ist nach 30 Minuten noch nicht fertig.")
        da = fragen(f"{API}/files/{summe}")
    a = da["data"]["attributes"]
    s = a["last_analysis_stats"]
    funde = s["malicious"] + s["suspicious"]
    tag = datetime.datetime.fromtimestamp(a["last_analysis_date"], datetime.UTC).date().isoformat()
    return summe, funde, funde + s["undetected"] + s["harmless"], tag


def schreiben(name, summe, funde, alle, tag):
    if not alle:
        raise SystemExit("Kein Scanner hat geantwortet.")
    quelle = f"https://www.virustotal.com/gui/file/{summe}"
    text = f"{ANFANG}\n### VirusTotal\n\n**{funde} of {alle}** scanners flagged `{name}` ({tag}). [Full report]({quelle})\n\nSHA-256: `{summe}`\n{ENDE}\n"
    return text, quelle


def kachel(gross, klein, gut):
    """Ein kleines Bild in den Farben von DeskPulse. Ohne Skripte und fremde Schriften, sonst zeigt GitHub es nicht."""
    farbe = "#34C77B" if gut else "#FF7A66"
    zeichen = "M31 43l7 7 13-15" if gut else "M41 32v13M41 51v1"
    return f"""<svg xmlns="http://www.w3.org/2000/svg" width="360" height="84" viewBox="0 0 360 84" role="img" aria-label="VirusTotal: {gross}, {klein}">
<rect width="360" height="84" rx="16" fill="#2438A8"/>
<path d="M41 14l21 8v17c0 14-9 25-21 31-12-6-21-17-21-31V22z" fill="{farbe}"/>
<path d="{zeichen}" fill="none" stroke="#fff" stroke-width="5" stroke-linecap="round" stroke-linejoin="round"/>
<g fill="#fff" font-family="Segoe UI,Helvetica,Arial,sans-serif">
<text x="80" y="38" font-size="19" font-weight="700">{gross}</text>
<text x="80" y="61" font-size="14" fill="#D6DDFA">{klein}</text>
</g>
<path d="M326 34l8 8-8 8" fill="none" stroke="#fff" stroke-width="3" stroke-linecap="round" stroke-linejoin="round"/>
</svg>
"""


def verlinken(text, quelle):
    """Die Kachel zeigt auf den Bericht zur neuesten Fassung."""
    neu, n = re.subn(r'<a href="[^"]*">(<img src="docs/bilder/virustotal\.svg")', lambda t: f'<a href="{quelle}">{t[1]}', text)
    if n != 1:
        raise SystemExit("Die Kachel fehlt in der README.")
    return neu


def einsetzen(alt, neu):
    """Der Text zum Release mit dem neuen Ergebnis. Ein altes fällt heraus."""
    if ANFANG in alt and ENDE in alt:
        alt = alt[:alt.index(ANFANG)] + alt[alt.index(ENDE) + len(ENDE):]
    return alt.strip() + "\n\n" + neu


def main():
    datei, ordner = map(pathlib.Path, sys.argv[1:3])
    ergebnis = pruefen(datei.name, datei.read_bytes())
    text, quelle = schreiben(datei.name, *ergebnis)
    notiz = ordner / "virustotal.md"
    notiz.write_text(einsetzen(notiz.read_text(encoding="utf-8") if notiz.exists() else "", text), encoding="utf-8", newline="\n")
    _, funde, alle, tag = ergebnis
    KACHEL.write_text(kachel(f"{funde} of {alle} detections", f"VirusTotal, {tag}", funde == 0), encoding="utf-8", newline="\n")
    for name in ("README.md", "README.de.md"):
        seite = HIER / name
        seite.write_text(verlinken(seite.read_text(encoding="utf-8"), quelle), encoding="utf-8", newline="\n")
    print(text)


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8")
    main()
