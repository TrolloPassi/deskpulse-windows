"""Prüft jede Anfrage an Exchange, die in den Tests entsteht, gegen das Schema von Microsoft.

So fallen falsche Anfragen auf, die der Testserver nicht kann, zum Beispiel Antworten und Weiterleiten.
Aufruf: python werkzeug/schema.py
"""
import hashlib, os, pathlib, subprocess, sys, tempfile, urllib.request

HIER = pathlib.Path(__file__).resolve().parent
ORT = pathlib.Path(os.environ["LOCALAPPDATA"]) / "deskpulse-werkzeug" / "ews-schema"
VON = "https://raw.githubusercontent.com/grommunio/gromox/b2349c5f276f698bc7a46d8be09951c0d23aea4d/data/"
DATEIEN = {
    "messages.xsd": ("Messages.xsd", "004d0c24aa68123c7541a80c1c1c67197ec0bf91a77159d9d5452618d77250d5"),
    "types.xsd": ("Types.xsd", "18f05abe08e7c0915813c32e88c720ce5da057cf75252044214436ae0483ef23"),
}


def schema():
    ORT.mkdir(parents=True, exist_ok=True)
    for name, (dort, summe) in DATEIEN.items():
        ziel = ORT / name
        if ziel.exists() and hashlib.sha256(ziel.read_bytes()).hexdigest() == summe:
            continue
        daten = urllib.request.urlopen(VON + dort, timeout=60).read()
        if hashlib.sha256(daten).hexdigest() != summe:
            raise SystemExit(f"{name}: Die Prüfsumme stimmt nicht, nichts wurde gespeichert.")
        ziel.write_bytes(daten)
    return ORT


def pruefen(ort, anfragen):
    return subprocess.run(
        ["powershell", "-NoProfile", "-ExecutionPolicy", "Bypass", "-File", str(HIER / "schema.ps1"), "-Schema", str(ort), "-Anfragen", anfragen]
    ).returncode


def main():
    ort = schema()
    # `pruefen.py` hat die Tests schon laufen lassen und nennt den Ordner mit den Anfragen.
    if len(sys.argv) > 1:
        return pruefen(ort, sys.argv[1])
    with tempfile.TemporaryDirectory(prefix="deskpulse-anfragen-") as t:
        r = subprocess.run(
            ["cargo", "test", "-q", "--profile", "schnell", "-p", "deskpulse-konto", "--lib"],
            cwd=HIER.parent, env={**os.environ, "ANFRAGEN_NACH": t}, capture_output=True, text=True, encoding="utf-8",
        )
        if r.returncode:
            print(r.stdout[-3000:], r.stderr[-3000:])
            return r.returncode
        return pruefen(ort, t)


if __name__ == "__main__":
    sys.exit(main())
