"""Holt die Prüfprogramme in fester Version nach %LOCALAPPDATA%\\deskpulse-werkzeug und vergleicht ihre Prüfsumme."""
import hashlib, io, os, pathlib, tarfile, urllib.request, zipfile

ORT = pathlib.Path(os.environ["LOCALAPPDATA"]) / "deskpulse-werkzeug"
GH = "https://github.com/"
WAS = {
    "stalwart": (
        GH + "stalwartlabs/stalwart/releases/download/v1.3.2/stalwart-x86_64-pc-windows-msvc.zip",
        "8a1684a48ee6ea7de04218f1e02f8ce0c3a55cb4dc74e4aa27838ba056d4cac3",
    ),
    "cargo-deny": (
        GH + "EmbarkStudios/cargo-deny/releases/download/0.22.3/cargo-deny-0.22.3-x86_64-pc-windows-msvc.tar.gz",
        "244ce1116e926a0c16dec32fffcaac92f6580c14768c8609c3be6861291d724c",
    ),
    "nasm": (
        "https://www.nasm.us/pub/nasm/releasebuilds/2.16.03/win64/nasm-2.16.03-win64.zip",
        "3ee4782247bcb874378d02f7eab4e294a84d3d15f3f6ee2de2f47a46aa7226e6",
    ),
    "gitleaks": (
        GH + "gitleaks/gitleaks/releases/download/v8.30.1/gitleaks_8.30.1_windows_x64.zip",
        "d29144deff3a68aa93ced33dddf84b7fdc26070add4aa0f4513094c8332afc4e",
    ),
}


def holen(name):
    adresse, summe = WAS[name]
    ziel = ORT / f"{name}-{summe[:8]}.exe"
    if ziel.exists():
        return ziel
    print(f"Hole {name} …")
    daten = urllib.request.urlopen(adresse, timeout=60).read()
    if hashlib.sha256(daten).hexdigest() != summe:
        raise SystemExit(f"{name}: Die Prüfsumme stimmt nicht, nichts wurde gespeichert.")
    if adresse.endswith(".zip"):
        z = zipfile.ZipFile(io.BytesIO(daten))
        inhalt = z.read(next(n for n in z.namelist() if n.endswith(name + ".exe")))
    else:
        t = tarfile.open(fileobj=io.BytesIO(daten))
        inhalt = t.extractfile(next(m for m in t if m.name.endswith(name + ".exe"))).read()
    ORT.mkdir(parents=True, exist_ok=True)
    ziel.write_bytes(inhalt)
    return ziel


if __name__ == "__main__":
    # Den Testserver (75 MB) holt erst, wer ihn braucht.
    for n in ("cargo-deny", "gitleaks"):
        print(holen(n))
