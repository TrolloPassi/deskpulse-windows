"""Prüft alles, was sich ohne Menschen prüfen lässt, möglichst gleichzeitig. Am Ende steht je Prüfung eine Zeile.

    python werkzeug/pruefen.py            vor jedem Commit
    python werkzeug/pruefen.py --lang     vor einer neuen Fassung: mehr Nutzer, mehr Läufe
"""
import os, pathlib, re, struct, subprocess, sys, time
from concurrent.futures import ThreadPoolExecutor

import holen

HIER = pathlib.Path(__file__).resolve().parent.parent
LANG = "--lang" in sys.argv
KURZ = re.compile(r"test result: FAILED|panicked|FAILED|^error|^warning: unused|falsch|leaks found|Fehler: [1-9]", re.M)


def lauf(name, *befehl, umgebung=None):
    beginn = time.time()
    r = subprocess.run([str(b) for b in befehl], cwd=HIER, capture_output=True, text=True, encoding="utf-8", errors="replace",
                       env=os.environ | {"PYTHONUTF8": "1", "CARGO_TERM_COLOR": "never"} | (umgebung or {}))
    return name, r.returncode == 0, time.time() - beginn, r.stdout + r.stderr


def tests(paket):
    # Eigene Ordner, sonst warten die drei aufeinander.
    return lauf(f"Tests {paket}", "cargo", "test", "--release", "-p", paket, "--target-dir", f"target/{paket}",
                umgebung={"NUTZER_LAEUFE": "60000" if LANG else "3000"})


def schutz(exe=None):
    """Hat die fertige Datei die Schutzfunktionen von Windows eingeschaltet?"""
    d = (exe or HIER / "target/release/deskpulse.exe").read_bytes()
    kopf = struct.unpack_from("<I", d, 0x3C)[0]
    bits = struct.unpack_from("<H", d, kopf + 24 + 70)[0]
    soll = {"ASLR": 0x40, "ASLR 64 Bit": 0x20, "DEP": 0x100, "CFG": 0x4000}
    fehlt = [n for n, b in soll.items() if not bits & b]
    # Steht in der „Load Configuration“, dem zehnten Verzeichnis: DLLs nur aus System32.
    ort, _ = struct.unpack_from("<II", d, kopf + 24 + 112 + 10 * 8)
    teile, ab = struct.unpack_from("<H", d, kopf + 6)[0], kopf + 24 + struct.unpack_from("<H", d, kopf + 20)[0]

    def stelle(ziel):
        for i in range(teile):
            groesse, va, roh_groesse, roh = struct.unpack_from("<IIII", d, ab + 40 * i + 8)
            if va <= ziel < va + max(groesse, roh_groesse):
                return roh + ziel - va

    if not ort or struct.unpack_from("<H", d, stelle(ort) + 0x4E)[0] != 0x800:
        fehlt.append("DLLs nur aus System32")
    # Eintrag 20 im siebten Verzeichnis: der Schutz für Rücksprünge.
    ort, lang = struct.unpack_from("<II", d, kopf + 24 + 112 + 6 * 8)
    eintraege = [struct.unpack_from("<IIII", d, stelle(ort) + n + 12) for n in range(0, lang, 28)] if ort else []
    if not any(art == 20 and struct.unpack_from("<I", d, wo)[0] & 1 for art, _, _, wo in eintraege):
        fehlt.append("Rücksprünge (CET)")
    # Das zweite Verzeichnis nennt die DLLs. Was nicht zu Windows gehört, fehlt auf einem frischen PC.
    wo = stelle(struct.unpack_from("<I", d, kopf + 24 + 112 + 8)[0])
    while name := struct.unpack_from("<I", d, wo + 12)[0]:
        name = d[stelle(name):stelle(name) + 80].split(b"\0", 1)[0].decode().lower()
        if name.startswith(("vcruntime", "msvcp")):
            fehlt.append(f"{name} in der exe")
        wo += 20
    return "Schutz der exe", not fehlt, 0, "Es fehlt: " + ", ".join(fehlt) if fehlt else ""


def main():
    deny, leaks = holen.holen("cargo-deny"), holen.holen("gitleaks")
    beginn = time.time()
    # Erst die App. Danach haben Tests und Nutzer den Rechner für sich.
    ergebnis = [lauf("App bauen", "cargo", "build", "--release", "--workspace")]
    print(*ergebnis[0][:2], f"{ergebnis[0][2]:.0f} s", flush=True)
    if ergebnis[0][1]:
        nutzer = ["--anzahl", "60", "--schritte", "6000"] if LANG else ["--anzahl", "12", "--schritte", "1200", "--gleichzeitig", "6"]
        with ThreadPoolExecutor(8) as alle:
            offen = [
                alle.submit(lauf, "Format", "cargo", "fmt", "--check"),
                alle.submit(lauf, "Bausteine: Lücken, Lizenzen, Herkunft", deny, "check"),
                alle.submit(lauf, "Lizenztexte", sys.executable, "werkzeug/lizenzen.py", "--pruefen"),
                alle.submit(lauf, "Geheimnisse im Verlauf", leaks, "git", "--no-banner", "--redact", "."),
                # Einzeln: Bei mehreren Ordnern nimmt gitleaks den ganzen Ordner samt `target` und sperrt dem Bauen Dateien.
                *(alle.submit(lauf, f"Geheimnisse in {d}", leaks, "dir", "--no-banner", "--redact", d)
                  for d in ("app", "kern", "konto", "werkzeug")),
                alle.submit(schutz),
                *(alle.submit(tests, p) for p in ("deskpulse-kern", "deskpulse-konto", "deskpulse-fern", "deskpulse")),
                alle.submit(lauf, "Virtuelle Nutzer", sys.executable, "werkzeug/nutzer.py", "--start", str(int(time.time()) % 100000), *nutzer),
            ]
            ergebnis += [o.result() for o in offen]
        # Benutzt denselben Ordner wie die Tests von konto, darum danach.
        ergebnis.append(lauf("Anfragen nach dem Schema von Exchange", sys.executable, "werkzeug/schema.py"))
        if LANG:
            ergebnis.append(lauf("Angriffe in einer Mail", sys.executable, "werkzeug/angriff.py"))
    print()
    for name, gut, dauer, _ in ergebnis:
        print(f"{'gut   ' if gut else 'FEHLER'}  {name}  ({dauer:.0f} s)")
    for name, gut, _, text in ergebnis:
        if not gut:
            zeilen = text.splitlines()
            wichtig = [i for i, z in enumerate(zeilen) if KURZ.search(z)][:12]
            zeigen = sorted({j for i in wichtig for j in range(i, min(i + 6, len(zeilen)))}) or range(max(0, len(zeilen) - 25), len(zeilen))
            print(f"\n== {name}", *[zeilen[j][:300] for j in zeigen], sep="\n")
    schlecht = sum(not e[1] for e in ergebnis)
    print(f"\n{time.time() - beginn:.0f} s. Fehler: {schlecht}")
    return schlecht > 0


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8")
    sys.exit(main())
