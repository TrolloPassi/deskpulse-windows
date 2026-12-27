"""Sammelt die Lizenztexte aller fremden Teile, die in der exe stecken: app/lizenzen.txt.

    python werkzeug/lizenzen.py             nach jeder Änderung an Cargo.lock
    python werkzeug/lizenzen.py --pruefen   sagt nur, ob die Datei noch stimmt
MIT, BSD, Apache und andere verlangen, dass ihr Text mitkommt. In der App steht er unter „Über DeskPulse“, „Lizenzen“.
"""
import json, pathlib, re, subprocess, sys

HIER = pathlib.Path(__file__).resolve().parent.parent
DATEI = HIER / "app/lizenzen.txt"
TEXT = re.compile(r"(?i)(licen[cs]e|copying|notice|copyright|unlicense)")
MIT = """MIT License

{wer}

Permission is hereby granted, free of charge, to any person obtaining a copy of this software and associated documentation files (the "Software"), to deal in the Software without restriction, including without limitation the rights to use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies of the Software, and to permit persons to whom the Software is furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE."""


def pakete():
    """Alles, was in die exe kommt, ohne Werkzeuge zum Bauen und Testen."""
    r = subprocess.run(["cargo", "metadata", "--format-version", "1", "--locked", "--filter-platform", "x86_64-pc-windows-msvc"],
                       cwd=HIER, capture_output=True, check=True)
    m = json.loads(r.stdout)
    alle, knoten = {p["id"]: p for p in m["packages"]}, {n["id"]: n for n in m["resolve"]["nodes"]}
    da, offen = set(), [p["id"] for p in m["packages"] if p["name"] == "deskpulse"]
    while offen:
        if (i := offen.pop()) not in da:
            da.add(i)
            offen += [d["pkg"] for d in knoten[i]["deps"] if any(k["kind"] is None for k in d["dep_kinds"])]
    return sorted((alle[i] for i in da if alle[i]["source"]), key=lambda p: (p["name"], p["version"]))


def lesen(datei):
    zeilen = datei.read_text(encoding="utf-8", errors="replace").replace("\r\n", "\n").split("\n")
    return "\n".join(z.rstrip() for z in zeilen).strip()


def texte(p):
    ordner = pathlib.Path(p["manifest_path"]).parent
    dateien = sorted(d for d in ordner.iterdir() if d.is_file() and TEXT.match(d.name))
    mit = [d for d in dateien if "mit" in d.name.lower()]
    # Darf man wählen, gilt MIT. Hinweise und Lizenzen von Beigelegtem kommen trotzdem mit.
    if mit and " AND " not in p["license"]:
        dateien = [d for d in dateien if "apache" not in d.name.lower()]
    if dateien:
        return [lesen(d) for d in dateien]
    if "MIT" in p["license"]:
        return [MIT.format(wer="Copyright (c) " + (", ".join(p["authors"]) or f"{p['name']} contributors"))]
    return []


def bauen():
    gruppen, apache = {}, None
    liste = pakete()
    for p in liste:
        for t in texte(p):
            if p["name"] == "gpui" and "Apache License" in t:
                apache = t
    for p in liste:
        for t in texte(p) or [apache]:
            gruppen.setdefault(t, []).append(f"{p['name']} {p['version']} ({p['license']})")
    gruppen.setdefault(lesen(HIER / "app/schrift/OFL.txt"), []).append("Archivo Expanded, Schrift (OFL-1.1)")
    # Der kleine Teil von Microsoft, der das WebView2 startet. Der Text stammt aus dessen NuGet-Paket.
    gruppen.setdefault(lesen(HIER / "app/webview2-lizenz.txt"), []).append("WebView2 Loader von Microsoft (BSD-3-Clause)")
    # Beide stehen unter genau diesem Text, auch wenn FreeRDP auf diesem PC nicht gebaut ist.
    gruppen.setdefault(lesen(HIER / "fern/apache-lizenz.txt"), []).append("FreeRDP 3.35.0 mit WinPR, OpenSSL 3.5.10 (Apache-2.0)")
    gruppen.setdefault(MIT.format(wer="Copyright (c) The Rust Project Contributors"), []).append("Rust, Standardbibliothek (MIT OR Apache-2.0)")
    kopf = "Diese Teile von anderen stecken in DeskPulse. Danke dafür.\nErzeugt von werkzeug/lizenzen.py, nicht von Hand ändern."
    trenner = "\n\n" + "=" * 80 + "\n\n"
    return kopf + trenner + trenner.join("\n".join(namen) + "\n\n" + t for t, namen in sorted(gruppen.items(), key=lambda g: g[1])) + "\n"


def main():
    neu = bauen()
    if "--pruefen" in sys.argv:
        gleich = DATEI.exists() and DATEI.read_text(encoding="utf-8") == neu
        print("stimmt" if gleich else "falsch: app/lizenzen.txt ist alt. Starte python werkzeug/lizenzen.py")
        return 0 if gleich else 1
    DATEI.write_bytes(neu.encode())
    print(f"{DATEI}\n{len(neu) // 1024} KB")
    return 0


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8")
    sys.exit(main())
