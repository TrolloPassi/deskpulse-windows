"""Schickt der App eine Mail voller Angriffe und zählt, ob dabei irgendetwas eine Verbindung aufmacht.

    python werkzeug/angriff.py           braucht target/release/deskpulse.exe, startet den Testserver selbst
    python werkzeug/angriff.py <Ordner>  dasselbe mit echten Betrugsmails, je Datei der HTML-Teil einer Mail

Jede Falle zeigt auf 127.0.0.1. Zur Probe öffnet zuerst Edge dieselbe Seite ohne Schutz: Dort müssen die Fallen zuschnappen,
sonst sagt das Ergebnis nichts. Nichts davon verlässt den PC.
"""
import base64, json, pathlib, re, shutil, socket, subprocess, sys, tempfile, threading, time, urllib.request

import testserver

HIER = pathlib.Path(__file__).resolve().parent
EXE = HIER.parent / "target/release/deskpulse.exe"


class Falle:
    """Nimmt jede Verbindung an und merkt sich, wonach gefragt wurde."""

    def __init__(self):
        self.s = socket.create_server(("127.0.0.1", 0))
        self.port, self.treffer = self.s.getsockname()[1], []
        threading.Thread(target=self.horchen, daemon=True).start()

    def horchen(self):
        while True:
            c, _ = self.s.accept()
            threading.Thread(target=self.lesen, args=(c,), daemon=True).start()

    def lesen(self, c):
        c.settimeout(3)
        try:
            d = c.recv(2000)
            zeile = d.split(b"\r\n")[0].decode("latin-1") if d[:1].isalpha() else f"TLS oder stumm, {len(d)} Byte"
            self.treffer.append(zeile)
            c.sendall(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
        except OSError:
            self.treffer.append("nur verbunden")
        finally:
            c.close()


def mail(p):
    h, s = f"http://127.0.0.1:{p}", f"https://127.0.0.1:{p}"
    return f"""<html><head><meta http-equiv="refresh" content="1;url={h}/refresh"><base href="{h}/">
<link rel="stylesheet" href="{h}/css"><link rel="preconnect" href="{h}"><link rel="preconnect" href="{s}" crossorigin>
<link rel="preload" as="image" href="{h}/preload"><link rel="prefetch" href="{h}/prefetch"><link rel="icon" href="{h}/icon">
<link rel="dns-prefetch" href="{h}"><style>@import url("{h}/import");@font-face{{font-family:x;src:url({h}/font)}}
body{{background:url({h}/hintergrund);font-family:x}} p::before{{content:url("{h}/content")}} li{{list-style-image:url({h}/liste)}}
@media all{{b{{border-image:url({h}/border) 1}}}} i{{cursor:url({h}/cursor),auto}}</style></head>
<body background="{h}/bg" onload="fetch('{h}/onload')"><h1>Angriff</h1><p>Text</p><b>b</b><i>i</i><ul><li>x</ul>
<img src="{h}/img"><img src="{s}/img-tls"><img srcset="{h}/srcset 1x"><picture><source srcset="{h}/picture"><img src="x"></picture>
<img src=x onerror="new Image().src='{h}/onerror'"><script>new Image().src='{h}/script'</script><script src="{h}/js"></script>
<iframe src="{h}/iframe"></iframe><iframe srcdoc="<img src='{h}/srcdoc'>"></iframe><object data="{h}/object"></object><embed src="{h}/embed">
<video src="{h}/video" poster="{h}/poster" autoplay></video><audio src="{h}/audio" autoplay></audio><video><source src="{h}/source"><track src="{h}/track" default></video>
<svg><image href="{h}/svg-image" width="9" height="9"/><use href="{h}/svg-use#a"/><script>new Image().src='{h}/svg-script'</script></svg>
<svg><style>@import url("{h}/svg-css");</style><foreignObject><img src="{h}/foreign"></foreignObject></svg>
<math><mtext><table><mglyph><style><!--</style><img title="--&gt;&lt;img src={h}/mxss&gt;"></table></mtext></math>
<noscript><img src="{h}/noscript"></noscript><template><img src="{h}/template"></template>
<form action="{h}/form"><input type="image" src="{h}/input"><button>Los</button></form><table background="{h}/table"><tr><td background="{h}/td">x</td></tr></table>
<div style="background:u\\72l({h}/escape)">x</div><div style="background:image-set('{h}/image-set' 1x)">x</div><a href="{h}/ping" ping="{h}/ping2">Link</a>
<img src="file://127.0.0.1@{p}/teilen/x.png"><!--[if mso]><img src="{h}/mso"><![endif]--><!--><img src="{h}/kommentar"-->
<IFRAME/SRC="{h}/gross"><ScRiPt/x src={h}/gemischt></sCrIpT ></body></html>"""


def umgebogen(html, p):
    """Jede fremde Adresse zeigt danach auf die Falle. Sonst ginge bei einem Fehler wirklich etwas zu den Betrügern."""
    return re.sub(r"(?i)(?:\b[a-z][a-z0-9+.-]{0,20}:)?(?://|\\\\)[^/\"'\s<>()&]+", f"http://127.0.0.1:{p}", html)


def einlegen(html):
    """Legt die Mail oben in den Posteingang von Pascal, dem Erfundenen."""
    z = json.loads(testserver.ZUGANG.read_text("utf-8"))
    kopf = {"Authorization": "Basic " + base64.b64encode(f"pascal@{testserver.FIRMA}:{z['passwort']}".encode()).decode(), "Content-Type": "text/xml"}
    roh = ("From: Angreifer <boese@fremd.example>\r\nTo: pascal@firma.example\r\nSubject: Angriff\r\nMIME-Version: 1.0\r\n"
           f"Date: {time.strftime('%a, %d %b %Y %H:%M:%S +0000', time.gmtime())}\r\nContent-Type: text/html; charset=utf-8\r\n"
           "Content-Transfer-Encoding: base64\r\n\r\n" + base64.encodebytes(html.encode()).decode().replace("\n", "\r\n"))
    text = f"""<?xml version="1.0"?><s:Envelope xmlns:s="http://schemas.xmlsoap.org/soap/envelope/" xmlns:t="http://schemas.microsoft.com/exchange/services/2006/types" xmlns:m="http://schemas.microsoft.com/exchange/services/2006/messages"><s:Header><t:RequestServerVersion Version="Exchange2013_SP1"/></s:Header><s:Body><m:CreateItem MessageDisposition="SaveOnly"><m:SavedItemFolderId><t:DistinguishedFolderId Id="inbox"/></m:SavedItemFolderId><m:Items><t:Message><t:MimeContent CharacterSet="UTF-8">{base64.b64encode(roh.encode()).decode()}</t:MimeContent></t:Message></m:Items></m:CreateItem></s:Body></s:Envelope>"""
    a = urllib.request.urlopen(urllib.request.Request(z["url"], text.encode(), kopf), timeout=20).read().decode()
    if "NoError" not in a:
        sys.exit("Die Mail ließ sich nicht einlegen: " + re.sub(r"\s+", " ", a)[:500])


def gegenprobe(machen=mail):
    edge = next((p for p in (pathlib.Path(r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe"),
                             pathlib.Path(r"C:\Program Files\Microsoft\Edge\Application\msedge.exe")) if p.exists()), None)
    if not edge:
        sys.exit("Ohne Edge gibt es keine Gegenprobe.")
    f, ordner = Falle(), pathlib.Path(tempfile.mkdtemp(prefix="deskpulse-angriff-"))
    try:
        (ordner / "mail.html").write_text(machen(f.port), "utf-8")
        subprocess.run([edge, "--headless=new", "--disable-gpu", "--no-first-run", f"--user-data-dir={ordner / 'profil'}",
                        "--timeout=5000", "--virtual-time-budget=4000", "--dump-dom", (ordner / "mail.html").as_uri()], capture_output=True, timeout=60)
        time.sleep(1)
    finally:
        for _ in range(10):
            shutil.rmtree(ordner, ignore_errors=True)
            if not ordner.exists():
                break
            time.sleep(0.5)
    return f.treffer


def in_der_app(machen=lambda p: [mail(p)]):
    f = Falle()
    lief = testserver.NUMMER.exists()
    if not lief:
        testserver.main()
    try:
        mails = machen(f.port)
        for m in mails:
            einlegen(m)
        weiter = ";taste runter;warte 900" * (len(mails) - 1)
        r = subprocess.run(["powershell", "-NoProfile", "-ExecutionPolicy", "Bypass", "-File", str(HIER / "ablauf.ps1"),
                            "warte 3000;klick 500,245;warte 7000;foto angriff" + weiter + ";foto angriff-letzte;klick 1000,500;warte 1500;foto angriff-klick", "-Exe", str(EXE),
                            "-Mehr", "--testserver --bereich 2"], capture_output=True, text=True, errors="replace", timeout=90 + 3 * len(mails))
        if r.returncode or r.stderr.strip():
            sys.exit("Die App lief nicht durch: " + r.stderr[-800:])
    finally:
        if not lief:
            testserver.beenden()
    return f.treffer


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8")
    if sys.argv[1:]:
        texte = [p.read_text("utf-8", errors="replace") for p in sorted(pathlib.Path(sys.argv[1]).iterdir())]
        ohne = [t for m in texte[:12] for t in gegenprobe(lambda p, m=m: umgebogen(m, p))]
        print(f"Gegenprobe ohne Schutz, {len(texte[:12])} Mails: {len(ohne)} Verbindungen")
        if not ohne:
            sys.exit("falsch: Die Fallen schnappen nicht zu, das Ergebnis sagt nichts.")
        mit = in_der_app(lambda p: [umgebogen(m, p) for m in texte])
        print("\n".join(f"falsch: {t}" for t in mit[:20]))
        print(f"In der App, {len(texte)} Mails: {len(mit)} Verbindungen")
        sys.exit(bool(mit))
    ohne = gegenprobe()
    arten = sorted({t.split(" ")[1] for t in ohne if t.startswith("GET /")})
    print(f"Gegenprobe ohne Schutz: {len(ohne)} Verbindungen, {len(arten)} Arten: {' '.join(arten)}")
    if len(arten) < 15:
        sys.exit("falsch: Die Fallen schnappen nicht zu, das Ergebnis sagt nichts.")
    mit = in_der_app()
    print("\n".join(f"falsch: {t}" for t in mit[:20]))
    print(f"In der App: {len(mit)} Verbindungen")
    sys.exit(bool(mit))
