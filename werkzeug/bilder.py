"""Zeigt jeden Bereich in acht Fenstergrößen, je vier auf einem Blatt in target/bilder. Braucht Pillow.

    python werkzeug/bilder.py                     alle Bereiche, rund eine Minute
    python werkzeug/bilder.py mails schreiben     nur diese
    python werkzeug/bilder.py --merken            das hier ist jetzt der Vergleich
Danach steht da, welche Bilder anders sind als die gemerkten. Alles kommt aus der Demo.
"""
import pathlib, subprocess, sys

from PIL import Image, ImageChops, ImageDraw

HIER = pathlib.Path(__file__).resolve().parent.parent
EXE, AUS = HIER / "target/release/deskpulse.exe", HIER / "target/bilder"
GROESSEN = [("480x420", 150), ("800x600", 100), ("1280x720", 100), ("1366x728", 125),
            ("1366x728", 150), ("960x1040", 125), ("1920x1040", 100), ("1920x1040", 150)]
SEITEN = {
    "start": "--bereich 1", "mails": "--bereich 2", "mail": "--bereich 2 --mail 1", "nurtext": "--bereich 2 --mail 1 --einfach",
    "schreiben": "--bereich 2 --mail 1 --antworten", "kalender": "--bereich 3", "monat": "--bereich 3 --ansicht 4",
    "raeume": "--bereich 3 --ansicht 5", "termin": "--bereich 3 --neu", "tickets": "--bereich 4", "ticket": "--bereich 4 --mail 1",
    "systeme": "--bereich 5", "einstellungen": "--bereich 6",
}


def seite(name):
    liste = [(f"{name}-{g}-{z}", f"--demo --ruhig --neben {SEITEN[name]} --groesse {g} --zoom {z} --aussehen hell") for g, z in GROESSEN]
    r = subprocess.run(["powershell", "-NoProfile", "-ExecutionPolicy", "Bypass", "-File", HIER / "werkzeug/bilder.ps1", EXE, AUS,
                        ";".join("|".join(x) for x in liste)], capture_output=True, text=True, errors="replace")
    if r.stderr.strip():
        print(r.stderr[:400])
    namen = [n for n, _ in liste]
    for teil in (0, 1):
        blatt = Image.new("RGB", (1900, 1300), "#888")
        for i, n in enumerate(namen[teil * 4:teil * 4 + 4]):
            b = Image.open(AUS / f"{n}.png").convert("RGB")
            soll = tuple(map(int, n.split("-")[1].split("x")))
            # Der Rahmen von Windows kommt noch dazu.
            if not all(0 <= ist - s <= 20 for ist, s in zip(b.size, soll)):
                print(f"Falsche Größe: {n} ist {b.size[0]}x{b.size[1]}")
            b.thumbnail((940, 620))
            x, y = i % 2 * 950, i // 2 * 650
            blatt.paste(b, (x, y + 22))
            ImageDraw.Draw(blatt).text((x + 4, y + 4), n, fill="white")
        blatt.save(AUS / f"blatt-{name}-{teil + 1}.png")
    return namen


def main(worte):
    merken = "--merken" in worte
    AUS.mkdir(parents=True, exist_ok=True)
    (AUS / "gemerkt").mkdir(exist_ok=True)
    anders, ohne = [], 0
    for s in [w for w in worte if w in SEITEN] or SEITEN:
        for n in seite(s):
            neu, alt = AUS / f"{n}.png", AUS / "gemerkt" / f"{n}.png"
            if merken:
                alt.write_bytes(neu.read_bytes())
            elif alt.exists():
                a, b = Image.open(alt).convert("RGB"), Image.open(neu).convert("RGB")
                # Ein paar Punkte Unterschied macht schon die Kantenglättung.
                if a.size != b.size or sum(ImageChops.difference(a, b).convert("L").point(lambda p: p > 24 and 1).get_flattened_data()) > 40:
                    anders.append(n)
            else:
                ohne += 1
        print(s, "fertig")
    print("Anders als gemerkt:", ", ".join(anders) or "nichts")
    if ohne:
        print(f"Ohne Vergleich: {ohne} Bilder. Erst ansehen, dann --merken.")


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8")
    main(sys.argv[1:])
