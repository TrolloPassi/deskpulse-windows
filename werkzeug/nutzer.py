"""Viele virtuelle Nutzer auf einmal. Jeder bedient seine eigene DeskPulse, mit erfundenem, launischem Server.

    python werkzeug/nutzer.py                      8 Nutzer, je 1500 Schritte
    python werkzeug/nutzer.py --anzahl 40 --schritte 5000
    python werkzeug/nutzer.py --start 17 --anzahl 1   denselben Nutzer noch einmal

Die Fenster liegen auf dem zweiten Bildschirm, wenn es einen gibt. Nichts verlässt dabei die App, siehe app/src/draussen.rs.
"""
import argparse, collections, os, pathlib, re, shutil, subprocess, sys, tempfile, time
from concurrent.futures import ThreadPoolExecutor

HIER = pathlib.Path(__file__).resolve().parent.parent
GROESSEN = ["1240x820", "800x600", "1366x728", "1920x1040", "480x420", "960x1040"]
ZOOM, AUSSEHEN = [100, 125, 150, 90, 175], ["hell", "dunkel", "kontrast"]
WAS = {0: "gut", 101: "ABGESTÜRZT", 102: "HÄNGT", 103: "FALSCHER STAND"}


def einer(exe, nr, schritte, grenze, ordner):
    aus = ordner / f"nutzer-{nr}.txt"
    aus.unlink(missing_ok=True)
    wahl = ["--groesse", GROESSEN[nr % 6], "--zoom", str(ZOOM[nr % 5]), "--aussehen", AUSSEHEN[nr % 3]]
    # Jeder fängt woanders an, sonst sind alle immer nur bei den Mails.
    wahl += ["--bereich", str(2 + nr // 6 % 5)] + (["--mail", str(nr % 4 + 1)] if nr % 2 else [])
    # Jeder Dritte hat einen Server ohne Launen, damit auch der gute Weg oft genug drankommt.
    launen = [] if nr % 3 == 0 else ["--launen", str(nr)]
    # Manche haben Tickets und Systeme nicht an, wie ab Werk.
    launen += ["--schlank"] if nr % 4 == 3 else []
    # Und manche arbeiten in einer sehr großen Firma.
    launen += ["--raeume", "3000"] if nr % 4 == 2 else []
    p = subprocess.Popen([exe, "--nutzer", str(nr), "--schritte", str(schritte), "--ausgabe", aus, *wahl, *launen],
                         stderr=subprocess.PIPE, text=True, encoding="utf-8", errors="replace")
    try:
        fehler = p.communicate(timeout=grenze)[1]
        code = p.returncode
    except subprocess.TimeoutExpired:
        p.kill()
        fehler, code = p.communicate()[1], "ZU LANGSAM"
    shutil.rmtree(pathlib.Path(tempfile.gettempdir()) / f"deskpulse-nutzer-{p.pid}", ignore_errors=True)
    zeilen = aus.read_text("utf-8", "replace").splitlines() if aus.exists() else []
    return nr, code, zeilen, fehler, wahl + launen


def main():
    a = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    a.add_argument("--anzahl", type=int, default=8)
    a.add_argument("--schritte", type=int, default=1500)
    a.add_argument("--start", type=int, default=1)
    a.add_argument("--gleichzeitig", type=int, default=max(2, (os.cpu_count() or 4) // 3))
    a.add_argument("--exe", type=lambda p: pathlib.Path(p).resolve(), default=HIER / "target/release/deskpulse.exe")
    a = a.parse_args()
    ordner = HIER / "target/nutzer"
    ordner.mkdir(parents=True, exist_ok=True)
    beginn, schlecht, benutzt = time.time(), 0, collections.Counter()
    grenze = 60 + a.schritte / 10
    with ThreadPoolExecutor(a.gleichzeitig) as viele:
        laeufe = viele.map(lambda n: einer(a.exe, n, a.schritte, grenze, ordner), range(a.start, a.start + a.anzahl))
        for nr, code, zeilen, fehler, wahl in laeufe:
            benutzt.update(z[2:] for z in zeilen if z.startswith("> "))
            ende = zeilen[-1] if zeilen else "keine Ausgabe"
            print(f"Nutzer {nr:>4}: {WAS.get(code, code)}  {ende[:230]}")
            if code != 0:
                schlecht += 1
                print("    davor:", *[z[:150] for z in zeilen[-7:-1]], sep="\n      ")
                print("    nochmal: deskpulse.exe --nutzer", nr, "--schritte", a.schritte, *wahl)
                print("   ", fehler.strip()[-600:])
    # Was im Programm fürs Protokoll steht, aber kein Nutzer erreicht hat.
    alle = set()
    for f in (HIER / "app/src").rglob("*.rs"):
        alle |= set(re.findall(r'"((?:Knopf |Termin |Einladung |Ticket |Anhang |Ins Ticket|Mail öffnen|Ordner öffnen|Senden|Entwurf|Maschine )[^"{}]*)"', f.read_text("utf-8")))
    alle = {w for w in alle if w[-1] not in '.?' and '.' not in w and 'NUL' not in w}
    # So heißen Felder und Fenster, im Protokoll stehen sie nie.
    alle -= {"Senden am", "Senden um", "Entwurf"}
    erreicht = {b.split(": ", 1)[1] for b in benutzt}
    print("Am meisten benutzt:", ", ".join(f"{w} {n}" for w, n in benutzt.most_common(12)))
    print("Von niemandem erreicht:", ", ".join(sorted(alle - erreicht)) or "nichts")
    print(f"{a.anzahl} Nutzer, {a.anzahl * a.schritte} Schritte, {time.time() - beginn:.0f} s. Fehler: {schlecht}")
    return schlecht > 0


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8")
    sys.exit(main())
