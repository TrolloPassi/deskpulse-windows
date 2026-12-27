"""Macht die Bilder für README.md (englisch) und README.de.md (deutsch) neu. Braucht Pillow und eine fertige exe.

    python werkzeug/readmebilder.py [--exe target/release/deskpulse.exe]
Alles kommt aus der Demo. Danach jedes Bild ansehen, bevor es ins Repo geht.
"""
import pathlib, subprocess, sys

from PIL import Image, ImageDraw, ImageFont

HIER = pathlib.Path(__file__).resolve().parent.parent
ZIEL, ROH = HIER / "docs/bilder", HIER / "target/readme"
B, H = 1360, 850
# Name, Schalter, hell oder dunkel. Die Mail zeigt beides in einem Bild.
SEITEN = [("mail", "--bereich 2 --mail 1", "beides"), ("kalender", "--bereich 3", "hell"), ("raeume", "--bereich 3 --ansicht 5", "dunkel"),
          ("tickets", "--bereich 4 --mail 1", "dunkel"), ("systeme", "--bereich 5", "hell"), ("fernzugriff", "--bereich 5 --ansicht 2", "hell")]
VORSCHAU = {"en": "Mail, calendar, rooms\nand tickets for Windows"}


def aufnehmen(exe, sprache):
    liste = []
    for name, schalter, wie in SEITEN:
        for a in ("hell", "dunkel") if wie == "beides" else (wie,):
            liste.append(f"{name}-{sprache}-{a}|--sprache {sprache} --demo --ruhig --neben {schalter} --groesse {B}x{H} --zoom 100 --aussehen {a}")
    for i in range(0, len(liste), 4):
        r = subprocess.run(["powershell", "-NoProfile", "-ExecutionPolicy", "Bypass", "-File", HIER / "werkzeug/bilder.ps1", exe, ROH, ";".join(liste[i:i + 4])],
                           capture_output=True, text=True, errors="replace")
        if r.stderr.strip():
            sys.exit(r.stderr[:400])


def ohne_rahmen(datei):
    """Der unsichtbare Rahmen von Windows liegt links, rechts und unten."""
    b = Image.open(datei).convert("RGB")
    links = (b.width - B) // 2
    return b.crop((links, 0, links + B, H))


def ecken(b, r=10):
    maske = Image.new("L", (B * 4, H * 4), 0)
    ImageDraw.Draw(maske).rounded_rectangle((0, 0, B * 4 - 1, H * 4 - 1), r * 4, fill=255)
    b = b.convert("RGBA")
    b.putalpha(maske.resize((B, H), Image.LANCZOS))
    return b


def sichern(b, name):
    # 255 Farben und Durchsichtig: ein Drittel der Größe, zu sehen ist davon nichts.
    b.quantize(255, method=Image.Quantize.FASTOCTREE, dither=Image.Dither.NONE).save(ZIEL / name, optimize=True)


def vorschau(hell, text):
    """Das Bild, das andere Seiten bei einem Link auf das Repo zeigen."""
    alt = Image.open(ZIEL / "vorschau.png").convert("RGB")
    blau = alt.getpixel((20, 20))
    neu = alt.copy()
    d = ImageDraw.Draw(neu)
    d.rectangle((60, 380, 545, 470), fill=blau)
    d.multiline_text((72, 386), text, font=ImageFont.truetype("segoeui.ttf", 29), fill="#c9d1f5", spacing=7)
    d.rectangle((560, 100, 1280, 640), fill=blau)
    klein = ecken(hell).resize((B * 3 // 4, H * 3 // 4), Image.LANCZOS)
    neu.paste(klein, (560, 110), klein)
    neu.save(ZIEL / "vorschau.png", optimize=True)


def main(worte):
    exe = pathlib.Path(worte[worte.index("--exe") + 1] if "--exe" in worte else HIER / "target/release/deskpulse.exe").resolve()
    ROH.mkdir(parents=True, exist_ok=True)
    for sprache, ende in (("en", ""), ("de", "-de")):
        aufnehmen(exe, sprache)
        for name, _, wie in SEITEN:
            b = ohne_rahmen(ROH / f"{name}-{sprache}-{'hell' if wie == 'beides' else wie}.png")
            if wie == "beides":
                if sprache in VORSCHAU:
                    vorschau(b, VORSCHAU[sprache])
                maske = Image.new("L", (B * 2, H * 2), 0)
                ImageDraw.Draw(maske).polygon([(1640, 0), (B * 2, 0), (B * 2, H * 2), (1196, H * 2)], fill=255)
                b.paste(ohne_rahmen(ROH / f"{name}-{sprache}-dunkel.png"), (0, 0), maske.resize((B, H), Image.LANCZOS))
            sichern(ecken(b), f"{name}{ende}.png")
        print(sprache, "fertig")


if __name__ == "__main__":
    main(sys.argv[1:])
