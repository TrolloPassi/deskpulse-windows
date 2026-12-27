"""Baut FreeRDP und OpenSSL als feste Bibliotheken für die Fernsteuerung. Ergebnis: ein Ordner mit include und lib.

    python werkzeug/freerdp.py [--ordner PFAD]
Die Quellen kommen von den offiziellen Seiten, ihre Prüfsummen stehen hier fest. Gebraucht werden die Build Tools von
Visual Studio, Strawberry Perl, CMake, Ninja und NASM, im Pfad oder über --pfad. Dauert rund zehn Minuten.
"""
import hashlib, shutil, os, pathlib, subprocess, sys, tarfile, urllib.request

QUELLEN = {
    "openssl-3.5.10": ("https://github.com/openssl/openssl/releases/download/openssl-3.5.10/openssl-3.5.10.tar.gz",
                       "809c73022dfbda5dc7c6c6908cb838d59cbbace61c02f4e6b5cbf0b3c456ca03"),
    "freerdp-3.35.0": ("https://github.com/FreeRDP/FreeRDP/releases/download/3.35.0/freerdp-3.35.0.tar.gz",
                       "573106e98d0a5cc74d7321ac0966bc0a73a5e02f2c0acca72a2de30fbe39acb8"),
}
SSL = ("no-shared no-tests no-apps no-docs no-engine no-dso no-async no-legacy no-ui-console no-module no-quic no-srtp no-cmp no-cms no-ts "
       "no-ocsp no-ct no-comp no-psk no-srp no-gost no-idea no-seed no-camellia no-aria no-bf no-cast no-sm2 no-sm3 no-sm4 no-whirlpool no-rmd160").split()
AUS = """BUILD_SHARED_LIBS BUILD_TESTING WITH_CLIENT WITH_CLIENT_SDL WITH_SAMPLE WITH_SERVER WITH_MANPAGES WITH_AAD WITH_KRB5 WITH_FFMPEG
WITH_VIDEO_FFMPEG WITH_DSP_FFMPEG WITH_SWSCALE WITH_OPUS WITH_OPENH264 WITH_CUPS WITH_PCSC WITH_FUSE WITH_URIPARSER WITH_WINPR_TOOLS
WITH_BINARY_VERSIONING WITH_CCACHE WITH_CLANG_FORMAT WITH_TIMEZONE_COMPILED WITH_TIMEZONE_ICU WINPR_UTILS_IMAGE_PNG WINPR_UTILS_IMAGE_WEBP WINPR_UTILS_IMAGE_JPEG
CHANNEL_URBDRC CHANNEL_SMARTCARD CHANNEL_PRINTER CHANNEL_RDPECAM CHANNEL_SERIAL CHANNEL_PARALLEL CHANNEL_TSMF CHANNEL_SSHAGENT CHANNEL_AUDIN CHANNEL_RDPEWA CHANNEL_DRIVE CHANNEL_REMDESK
WITH_MEDIA_FOUNDATION WITH_VERBOSE_WINPR_ASSERT WITH_SMARTCARD_EMULATE""".split()
AN = "WITH_CLIENT_COMMON WITH_CLIENT_CHANNELS WITH_WINMM WITH_INTERNAL_RC4 WITH_INTERNAL_MD4 WITH_INTERNAL_MD5 WITH_JSON_DISABLED OPENSSL_USE_STATIC_LIBS WITH_SIMD".split()


# Diese Ordner stehen fest in den Bibliotheken, dort suchen sie Einstellungen und Erweiterungen. Es gibt sie nicht, und
# anlegen kann sie nur ein Admin. Ein Pfad im Ordner eines Benutzers ließe sich unterschieben.
FEST = "C:/Program Files/DeskPulse"


def neueste(muster, wurzel):
    l = sorted(p for p in wurzel.glob(muster))
    return l[-1] if l else sys.exit(f"Nicht gefunden: {wurzel}\\{muster}")


def umgebung(dazu):
    """Was `vcvars64.bat` setzen würde. Das fehlt in manchen Installationen."""
    x86 = pathlib.Path(os.environ["ProgramFiles(x86)"])
    vs = [p for w in (x86, pathlib.Path(os.environ["ProgramFiles"])) for p in w.glob("Microsoft Visual Studio/*/*/VC/Tools/MSVC/*/bin/Hostx64/x64/cl.exe")]
    if not vs:
        sys.exit("Der Compiler von Visual Studio fehlt.")
    msvc, kit = sorted(vs)[-1].parents[3], x86 / "Windows Kits/10"
    inc = neueste("Include/10.*", kit)
    pfad = [msvc / "bin/Hostx64/x64", kit / "bin" / inc.name / "x64", *dazu]
    return os.environ | {
        "INCLUDE": ";".join(map(str, [msvc / "include", *(inc / t for t in ("ucrt", "shared", "um", "winrt"))])),
        "LIB": ";".join(map(str, [msvc / "lib/x64", *(kit / "Lib" / inc.name / t / "x64" for t in ("ucrt", "um"))])),
        "PATH": ";".join(map(str, pfad)) + ";" + os.environ["PATH"],
    }


def lauf(name, befehl, wo, um, log):
    print(name, flush=True)
    with open(log, "w", encoding="utf-8") as f:
        # Der PC soll dabei benutzbar bleiben.
        r = subprocess.run([str(b) for b in befehl], cwd=wo, env=um, stdout=f, stderr=subprocess.STDOUT, creationflags=subprocess.BELOW_NORMAL_PRIORITY_CLASS)
    if r.returncode:
        z = log.read_text(encoding="utf-8", errors="replace").splitlines()
        wichtig = [x for x in z if "error" in x.lower()][:15]
        sys.exit("\n".join([f"{name}: Fehler, mehr in {log}", *wichtig, *z[-10:]]))


def quellen(ordner):
    for name, (url, summe) in QUELLEN.items():
        datei = ordner / f"{name}.tar.gz"
        if not datei.exists():
            print("lädt", name, flush=True)
            urllib.request.urlretrieve(url, datei)
        if hashlib.sha256(datei.read_bytes()).hexdigest() != summe:
            sys.exit(f"{datei} hat eine falsche Prüfsumme.")
        if not (ordner / name).exists():
            with tarfile.open(datei) as t:
                t.extractall(ordner, filter="data")


def ohne_export(rdp):
    """FreeRDP rechnet unter Windows immer mit einer DLL. Fest eingebaut stünden sonst alle seine Funktionen als Ausfuhr in der exe."""
    kopf = rdp / "include/freerdp/api.h"
    text = kopf.read_text(encoding="utf-8")
    for art in ("dllexport", "dllimport"):
        text = text.replace(f"#define FREERDP_API __declspec({art})", "#define FREERDP_API")
    kopf.write_text(text, encoding="utf-8", newline="\n")


def main(worte):
    wert = lambda n, sonst: worte[worte.index(n) + 1] if n in worte else sonst
    ordner = pathlib.Path(wert("--ordner", pathlib.Path(__file__).resolve().parent.parent / "target/freerdp")).resolve()
    ordner.mkdir(parents=True, exist_ok=True)
    um = umgebung([p for p in wert("--pfad", "").split(";") if p])
    quellen(ordner)
    ohne_export(ordner / "freerdp-3.35.0")
    aus, ssl, rdp, bau = ordner / "fertig", ordner / "openssl-3.5.10", ordner / "freerdp-3.35.0", ordner / "bau"
    # Derselbe Schutz wie in der App.
    schutz = ["/guard:cf", "/guard:ehcont", "/Qspectre"]
    # Sonst steht in jeder Meldung der Pfad von diesem PC.
    trimmen = f"/d1trimfile:{ordner}"
    if not (aus / "lib/libssl.lib").exists():
        such = lambda n: next((pathlib.Path(p) / n for p in um["PATH"].split(";") if (pathlib.Path(p) / n).exists()), n)
        lauf("OpenSSL einrichten", [such("perl.exe"), "Configure", "VC-WIN64A", *SSL, f"--prefix={FEST}/OpenSSL", f"--openssldir={FEST}/OpenSSL/ssl", *schutz, trimmen], ssl, um, ordner / "ssl-1.log")
        lauf("OpenSSL bauen", [such("nmake.exe"), "/nologo", "build_libs"], ssl, um | {"CL": "/MP4"}, ordner / "ssl-2.log")
        print("OpenSSL ablegen", flush=True)
        shutil.copytree(ssl / "include/openssl", aus / "include/openssl", dirs_exist_ok=True)
        (aus / "lib").mkdir(exist_ok=True)
        for n in ("libcrypto.lib", "libssl.lib"):
            shutil.copy(ssl / n, aus / "lib")
    cmake = [next((str(pathlib.Path(p) / "cmake.exe") for p in um["PATH"].split(";") if (pathlib.Path(p) / "cmake.exe").exists()), "cmake")]
    lauf("FreeRDP einrichten", [*cmake, "-G", "Ninja", "-S", rdp, "-B", bau, "-DCMAKE_BUILD_TYPE=Release", f"-DCMAKE_INSTALL_PREFIX={FEST}/FreeRDP", "-DCMAKE_INSTALL_LIBDIR=lib",
         "-DCMAKE_C_COMPILER=cl.exe", "-DCMAKE_CXX_COMPILER=cl.exe", "-DCMAKE_POLICY_DEFAULT_CMP0091=NEW", "-DCMAKE_MSVC_RUNTIME_LIBRARY=MultiThreaded", "-DMSVC_RUNTIME=static", "-DCMAKE_INTERPROCEDURAL_OPTIMIZATION=OFF",
         f"-DCMAKE_C_FLAGS={' '.join([*schutz, trimmen])}", f"-DOPENSSL_ROOT_DIR={aus.as_posix()}", *(f"-D{x}=OFF" for x in AUS), *(f"-D{x}=ON" for x in AN)], ordner, um, ordner / "rdp-1.log")
    lauf("FreeRDP bauen", [*cmake, "--build", bau, "-j", wert("--kerne", "4")], ordner, um, ordner / "rdp-2.log")
    lauf("FreeRDP ablegen", [*cmake, "--install", bau, "--prefix", aus], ordner, um, ordner / "rdp-3.log")
    print("Fertig:", aus)


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8")
    main(sys.argv[1:])
