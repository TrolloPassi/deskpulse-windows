"""DeskPulse auf einem nachgestellten langsamen PC: wenig Prozessor, wenig Arbeitsspeicher. Ohne Admin.

    python werkzeug/langsam.py                 alle Stufen, etwa eine Minute
    python werkzeug/langsam.py --exe target/fassung/DeskPulse.exe

DeskPulse und das WebView2 darin bekommen nur wenige Prozessorfäden, und ein Bremser nimmt jedem davon alle paar
Millisekunden den größten Teil der Zeit weg. Dauerlast mit gleichem Vorrang taugt dafür nicht: Dann verhungern
die Teile von Edge mit niedrigerem Vorrang, und es hängt an Stellen, an denen kein echter PC hängt. Wie viel
langsamer das wirklich ist, misst das Skript mit. Der Rest des PCs bleibt frei. Nicht nachgestellt sind
eine langsame Festplatte, eine alte Grafikkarte und ein altes Windows. Das zeigt nur ein echter alter PC.
"""
import argparse, contextlib, ctypes, json, os, pathlib, shutil, subprocess, sys, tempfile, time
from concurrent.futures import ThreadPoolExecutor
from ctypes import wintypes as w

HIER = pathlib.Path(__file__).resolve().parent.parent
# Name, Prozessorfäden, so viel mal langsamer, Arbeitsspeicher je Prozess in MB (0: egal)
STUFEN = [("dieser PC", 4, 1, 0), ("alter Büro-PC", 4, 3, 150), ("sehr schwach", 2, 6, 90)]
k = ctypes.WinDLL("kernel32", use_last_error=True)
k.CreateJobObjectW.restype = w.HANDLE
k.CreateJobObjectW.argtypes = [w.LPVOID, w.LPCWSTR]
k.SetInformationJobObject.argtypes = [w.HANDLE, ctypes.c_int, w.LPVOID, w.DWORD]
k.AssignProcessToJobObject.argtypes = [w.HANDLE, w.HANDLE]
k.TerminateJobObject.argtypes = [w.HANDLE, w.UINT]
k.CloseHandle.argtypes = [w.HANDLE]
k.QueryInformationJobObject.argtypes = [w.HANDLE, ctypes.c_int, w.LPVOID, w.DWORD, w.LPVOID]
k.OpenProcess.restype = w.HANDLE
k.OpenProcess.argtypes = [w.DWORD, w.BOOL, w.DWORD]
k.SetProcessWorkingSetSizeEx.argtypes = [w.HANDLE, ctypes.c_size_t, ctypes.c_size_t, w.DWORD]
ctypes.WinDLL("ntdll").NtResumeProcess.argtypes = [w.HANDLE]


class Grenzen(ctypes.Structure):
    _fields_ = [("zeit", ctypes.c_int64), ("zeit_job", ctypes.c_int64), ("art", w.DWORD), ("min", ctypes.c_size_t), ("max", ctypes.c_size_t),
                ("prozesse", w.DWORD), ("faeden", ctypes.c_size_t), ("vorrang", w.DWORD), ("plan", w.DWORD)]


def job(faeden, platz):
    j = k.CreateJobObjectW(None, None)
    # Jeder Lauf hat eigene Fäden, sonst stören sie sich. 0x10: nur diese Fäden.
    ab = platz * 4 % max(4, os.cpu_count() - 3)
    g = Grenzen(art=0x10, faeden=((1 << faeden) - 1) << ab)
    if not k.SetInformationJobObject(j, 2, ctypes.byref(g), ctypes.sizeof(g)):
        raise ctypes.WinError(ctypes.get_last_error())
    return j


def hinein(j, p):
    """Der Prozess wurde angehalten gestartet und läuft erst im Job los."""
    if not k.AssignProcessToJobObject(j, int(p._handle)):
        raise ctypes.WinError(ctypes.get_last_error())
    ctypes.WinDLL("ntdll").NtResumeProcess(int(p._handle))


@contextlib.contextmanager
def gedraenge(stufe, platz):
    """Die Bremser auf denselben Fäden. Gibt zurück, wie lange dieselbe kurze Rechnung dort braucht, in ms."""
    # Ein eigener Job ohne Fäden, denn jeder Bremser sucht sich seinen selbst.
    j, j2 = job(stufe[1], platz), k.CreateJobObjectW(None, None)
    ab = platz * 4 % max(4, os.cpu_count() - 3)
    # 4 ms frei, den Rest der Runde belegt. 0x80: hoher Vorrang, damit es alle gleich trifft.
    bremser = ("import ctypes, sys, time\n"
               "k = ctypes.WinDLL('kernel32'); k.GetCurrentProcess.restype = ctypes.c_void_p\n"
               "k.SetProcessAffinityMask.argtypes = [ctypes.c_void_p, ctypes.c_size_t]\n"
               "k.SetProcessAffinityMask(k.GetCurrentProcess(), 1 << int(sys.argv[1])); ctypes.WinDLL('winmm').timeBeginPeriod(1)\n"
               "while True:\n e = time.perf_counter() + float(sys.argv[2])\n while time.perf_counter() < e: pass\n time.sleep(.004)")
    alle = [subprocess.Popen([sys.executable, "-I", "-c", bremser, str(ab + i), str((stufe[2] - 1) * 0.004)], creationflags=0x4 | 0x80)
            for i in range(stufe[1] if stufe[2] > 1 else 0)]
    try:
        for p in alle:
            hinein(j2, p)
        time.sleep(0.5)
        probe = "import time\nfor _ in range(9):\n a=time.perf_counter()\n for i in range(3000000): pass\n print((time.perf_counter()-a)*1000)\n time.sleep(.05)"
        p = subprocess.Popen([sys.executable, "-I", "-c", probe], creationflags=0x4, stdout=subprocess.PIPE, text=True)
        hinein(j, p)
        yield sorted(map(float, p.communicate()[0].split()))[4]
    finally:
        for x in (j, j2):
            k.TerminateJobObject(x, 0)
            k.CloseHandle(x)


def beengen(j, mb, schon):
    """Arbeitsspeicher je Prozess, auch für die vom WebView2. Für den ganzen Job bräuchte das einen Admin."""
    liste = (ctypes.c_size_t * 65)()
    if not mb or not k.QueryInformationJobObject(j, 3, liste, ctypes.sizeof(liste), None):
        return
    for nr in liste[1:1 + (liste[0] >> 32)]:
        if nr not in schon and (h := k.OpenProcess(0x0500, False, nr)):
            # 0x4: feste Obergrenze, 0x2: keine feste Untergrenze.
            if k.SetProcessWorkingSetSizeEx(h, 1 << 20, mb << 20, 0x4 | 0x2):
                schon.add(nr)
            k.CloseHandle(h)


def lauf(exe, stufe, platz, *wahl, bis=None, grenze=60):
    """Startet die App in der Stufe. Hört auf, wenn eine Zeile mit `bis` da ist oder die App selbst endet."""
    aus = pathlib.Path(tempfile.mkdtemp(prefix="deskpulse-langsam-")) / "aus.txt"
    j, enge = job(stufe[1], platz), set()
    # 0x4: steht still, bis die Bremse sitzt.
    p = subprocess.Popen([exe, "--demo", "--neben", "--groesse", "1240x820", "--ausgabe", aus, *wahl], creationflags=0x4, stderr=subprocess.DEVNULL)
    try:
        hinein(j, p)
        ende = time.time() + grenze
        while time.time() < ende:
            beengen(j, stufe[3], enge)
            zeilen = aus.read_text("utf-8", "replace").splitlines() if aus.exists() else []
            if p.poll() is not None or bis and any(f'"was":"{bis}"' in z for z in zeilen):
                break
            time.sleep(0.1)
        code = p.poll()
    finally:
        # Beendet auch das WebView2, aber nur das aus diesem Lauf.
        k.TerminateJobObject(j, 0)
        p.wait()
        k.CloseHandle(j)
    zeilen = aus.read_text("utf-8", "replace").splitlines() if aus.exists() else []
    shutil.rmtree(aus.parent, ignore_errors=True)
    shutil.rmtree(pathlib.Path(tempfile.gettempdir()) / f"deskpulse-nutzer-{p.pid}", ignore_errors=True)
    if stufe[3] and not enge:
        raise RuntimeError("Die Speichergrenze greift nicht.")
    return code, zeilen


def werte(zeilen, was, feld="ms"):
    return next((json.loads(z)[feld] for z in zeilen if f'"was":"{was}"' in z), None)


def stufe_messen(a, s, platz):
    starts, texte, mails = [], [], []
    with gedraenge(s, platz) as probe:
        for _ in range(a.mal):
            _, z = lauf(a.exe, s, platz, "--bereich", "2", "--mail", "1", bis="original")
            starts.append(werte(z, "start"))
            mails.append(werte(z, "original"))
            texte.append(werte(z, "text"))
            if pannen := [x for x in z if '"was":"web_' in x]:
                print(f"  {s[0]}, Lauf {len(mails)}:", *pannen, "danach gestaltet" if mails[-1] else "nur Text", flush=True)
        if a.nur_mail:
            return probe, starts, texte, mails, "-"
        _, z = lauf(a.exe, s, platz, "--bereich", "2", "--messen", "scrollen", "--dauer", "6")
    return probe, starts, texte, mails, z[-1] if z else "keine Ausgabe"


def stufe_bedienen(a, s, platz):
    if a.nur_mail:
        return 0, []
    with gedraenge(s, platz):
        return lauf(a.exe, s, platz, "--nutzer", str(platz), "--schritte", str(a.schritte), "--launen", "5", grenze=240)


def main():
    a = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    a.add_argument("--exe", type=lambda p: pathlib.Path(p).resolve(), default=HIER / "target/release/deskpulse.exe")
    a.add_argument("--mal", type=int, default=4)
    a.add_argument("--nur-mail", action="store_true", help="nur Start und gestaltete Mail")
    a.add_argument("--schritte", type=int, default=800)
    a = a.parse_args()
    schlecht, schnell = 0, None
    with ThreadPoolExecutor(6) as alle:
        messen = [alle.submit(stufe_messen, a, s, i) for i, s in enumerate(STUFEN)]
        nutzer = [alle.submit(stufe_bedienen, a, s, 3 + i) for i, s in enumerate(STUFEN)]
        for s, m, n in zip(STUFEN, messen, nutzer):
            probe, starts, texte, mails, rollen = m.result()
            schnell = schnell or probe
            code, z = n.result()
            leer = mails.count(None)
            print(f"\n{s[0]}: {s[1]} Fäden, gemessen {probe / schnell:.1f}-mal so langsam" + (f", {s[3]} MB je Prozess" if s[3] else ""))
            print("  Start in ms:          ", starts)
            print("  Text ab Start in ms:  ", texte, " None: Die Gestaltung war schneller.")
            print("  gestaltete Mail in ms:", mails, f"  {leer} leer" if leer else "")
            print("  Rollen:               ", rollen)
            print("  virtueller Nutzer:    ", "gut" if code == 0 else f"FEHLER {code}", z[-1][:200] if z else "", flush=True)
            schlecht += leer + starts.count(None) + (code != 0)
    print("\nFehler:", schlecht)
    return schlecht > 0


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8")
    sys.exit(main())
