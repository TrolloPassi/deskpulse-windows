"""Baut die exe zum Weitergeben: target/fassung/DeskPulse.exe.

    python werkzeug/fassung.py
Anders als beim normalen Bauen stehen darin keine Pfade und kein Name von diesem PC.
Dauert beim ersten Mal ein paar Minuten. Hochgeladen oder signiert wird nichts.
"""
import hashlib, os, pathlib, re, shutil, subprocess, sys

import pruefen

HIER = pathlib.Path(__file__).resolve().parent.parent
ZIEL = HIER / "target/fassung"
# Die Laufzeit von Microsoft mit Schutz gegen Spectre. Kommt mit dem Baustein „Spectre-mitigated libs“ der Build Tools.
SPECTRE = "Microsoft Visual Studio/*/*/VC/Tools/MSVC/*/lib/spectre/x64/libcmt.lib"


def main():
    # Ohne baut die App auch, dann aber ohne eigenes Remotedesktop.
    freerdp = pathlib.Path(os.environ.get("DESKPULSE_FREERDP", HIER / "target/freerdp/fertig"))
    if not (freerdp / "lib/libssl.lib").exists():
        print("FreeRDP fehlt. Erst python werkzeug/freerdp.py")
        return 1
    daheim = pathlib.Path.home()
    # RUSTFLAGS ersetzt die Angaben aus .cargo/config.toml, darum steht der Schutz hier noch einmal.
    flaggen = ["-C", "control-flow-guard", "-C", "target-feature=+crt-static", "-C", "link-args=/NODEFAULTLIB:libucrt.lib /DEFAULTLIB:ucrt.lib",
               f"--remap-path-prefix={daheim}=daheim", f"--remap-path-prefix={HIER}=deskpulse"]
    spectre = [p.parent for v in ("ProgramFiles", "ProgramFiles(x86)") for p in pathlib.Path(os.environ[v]).glob(SPECTRE)]
    if spectre:
        flaggen += ["-C", f"link-arg=/LIBPATH:{spectre[-1]}"]
    print("Schutz gegen Spectre:", "an" if spectre else "aus, die Bibliotheken fehlen auf diesem PC", flush=True)
    umgebung = {**os.environ, "CARGO_ENCODED_RUSTFLAGS": "\x1f".join(flaggen)}
    if subprocess.run(["cargo", "build", "--release", "--locked", "-p", "deskpulse", "--target-dir", ZIEL], cwd=HIER, env=umgebung).returncode:
        return 1
    exe = ZIEL / "DeskPulse.exe"
    shutil.copyfile(ZIEL / "release/deskpulse.exe", exe)
    _, gut, _, fehlt = pruefen.schutz(exe)
    inhalt = exe.read_bytes()
    namen = {str(daheim), daheim.as_posix()}
    spuren = sum(len(re.findall(re.escape(n.encode(art)), inhalt, re.I)) for n in namen for art in ("utf-8", "utf-16-le"))
    print("Schutz der exe:", "gut" if gut else fehlt)
    print("Pfade von diesem PC:", spuren or "keine")
    print(f"{exe}\n{len(inhalt) / 1e6:.1f} MB, SHA-256 {hashlib.sha256(inhalt).hexdigest()}")
    return 0 if gut and not spuren else 1


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8")
    sys.exit(main())
