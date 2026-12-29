"""Prüft alles, was sich ohne Menschen prüfen lässt, möglichst gleichzeitig. Am Ende steht je Prüfung eine Zeile.

    python werkzeug/pruefen.py            vor jedem Commit, im Profil `schnell`
    python werkzeug/pruefen.py --lang     vor einer neuen Fassung: so gebaut wie ausgeliefert, mehr Nutzer, mehr Läufe

`--release` zu bauen dauert Minuten, die Tests selbst nur Sekunden. Mit `--release` testet GitHub jeden Stand auf main.
"""
import json, os, pathlib, re, struct, subprocess, sys, tempfile, time
from concurrent.futures import ThreadPoolExecutor

import holen

HIER = pathlib.Path(__file__).resolve().parent.parent
LANG = "--lang" in sys.argv
PROFIL = "release" if LANG else "schnell"
EXE = HIER / "target" / PROFIL / "deskpulse.exe"
KURZ = re.compile(r"test result: FAILED|panicked|FAILED|^error|^warning: unused|falsch|leaks found|Fehler: [1-9]", re.M)


def lauf(name, *befehl, umgebung=None, ordner=HIER):
    beginn = time.time()
    r = subprocess.run([str(b) for b in befehl], cwd=ordner, capture_output=True, text=True, encoding="utf-8", errors="replace",
                       env=os.environ | {"PYTHONUTF8": "1", "CARGO_TERM_COLOR": "never"} | (umgebung or {}))
    return name, r.returncode == 0, time.time() - beginn, r.stdout + r.stderr


def bauen():
    """Baut App und Tests in einem Zug, so teilen sich alle dieselben Bausteine. Zurück kommt auch, wo die Tests liegen."""
    beginn = time.time()
    r = subprocess.run(["cargo", "build", "--profile", PROFIL, "--workspace", "--lib", "--bins", "--tests", "--message-format", "json-render-diagnostics"],
                       cwd=HIER, capture_output=True, text=True, encoding="utf-8", errors="replace", env=os.environ | {"CARGO_TERM_COLOR": "never"})
    programme = []
    for zeile in r.stdout.splitlines():
        m = json.loads(zeile) if zeile.startswith("{") else {}
        if m.get("reason") == "compiler-artifact" and m["profile"]["test"] and m["executable"]:
            programme.append((m["target"]["name"], m["target"]["kind"][0], m["executable"], pathlib.Path(m["manifest_path"]).parent))
    gut = r.returncode == 0 and bool(programme)
    return ("App und Tests bauen", gut, time.time() - beginn, r.stderr), programme


def test(programm, anfragen):
    name, art, exe, ordner = programm
    umgebung = {"NUTZER_LAEUFE": "60000" if LANG else "3000", "CARGO_MANIFEST_DIR": str(ordner)}
    # Diese Tests legen nebenbei ihre Anfragen an Exchange ab, die prüft danach `schema.py`.
    konto = (name, art) == ("deskpulse_konto", "lib")
    if konto:
        umgebung["ANFRAGEN_NACH"] = anfragen
    ergebnis = [lauf(f"Tests {ordner.name}: {name}", exe, umgebung=umgebung, ordner=ordner)]
    if konto and ergebnis[0][1]:
        ergebnis.append(lauf("Anfragen nach dem Schema von Exchange", sys.executable, "werkzeug/schema.py", anfragen))
    return ergebnis


def schutz(exe=EXE):
    """Hat die fertige Datei die Schutzfunktionen von Windows eingeschaltet?"""
    d = exe.read_bytes()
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
    # Erst bauen. Danach haben Tests und Nutzer den Rechner für sich.
    gebaut, programme = bauen()
    ergebnis = [gebaut]
    print(*gebaut[:2], f"{gebaut[2]:.0f} s", flush=True)
    if gebaut[1]:
        nutzer = ["--anzahl", "60", "--schritte", "6000"] if LANG else ["--anzahl", "12", "--schritte", "1200", "--gleichzeitig", "6"]
        with tempfile.TemporaryDirectory(prefix="deskpulse-anfragen-") as anfragen, ThreadPoolExecutor(8) as alle:
            offen = [
                alle.submit(lauf, "Virtuelle Nutzer", sys.executable, "werkzeug/nutzer.py", "--exe", EXE, "--start", str(int(time.time()) % 100000), *nutzer),
                alle.submit(lauf, "Format", "cargo", "fmt", "--check"),
                alle.submit(lauf, "Bausteine: Lücken, Lizenzen, Herkunft", deny, "check"),
                alle.submit(lauf, "Lizenztexte", sys.executable, "werkzeug/lizenzen.py", "--pruefen"),
                alle.submit(lauf, "Geheimnisse im Verlauf", leaks, "git", "--no-banner", "--redact", "."),
                # Einzeln: Bei mehreren Ordnern nimmt gitleaks den ganzen Ordner samt `target` und sperrt dem Bauen Dateien.
                *(alle.submit(lauf, f"Geheimnisse in {d}", leaks, "dir", "--no-banner", "--redact", d)
                  for d in ("app", "kern", "konto", "fern", "werkzeug")),
                alle.submit(schutz),
                alle.submit(lauf, "Beispiele in der Beschreibung", "cargo", "test", "--profile", PROFIL, "--workspace", "--doc"),
            ]
            reihen = [alle.submit(test, p, anfragen) for p in programme]
            ergebnis += [o.result() for o in offen] + [e for r in reihen for e in r.result()]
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
