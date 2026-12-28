"""Ein echter Mailserver nur auf diesem PC, um das Ändern über EWS zu prüfen. Braucht keine Adminrechte.

    python werkzeug/testserver.py            starten (legt beim ersten Mal alles an)
    python werkzeug/testserver.py --neu      vorher alles vergessen
    python werkzeug/testserver.py --aus      beenden

Es ist Stalwart, nicht Exchange: gleiche Sprache, anderes Programm. Er hört nur auf 127.0.0.1 und kennt nur erfundene Leute.
Zugänge stehen in %LOCALAPPDATA%\\deskpulse-werkzeug\\testserver\\zugang.json, nie im Repo.
"""
import base64, json, os, secrets, shutil, subprocess, sys, time, urllib.error, urllib.request

import holen

ORT = holen.ORT / "testserver"
ZUGANG, NUMMER = ORT / "zugang.json", ORT / "nummer.txt"
PORT = 18080
IMAP, SMTP = 18143, 18587
URL = f"http://127.0.0.1:{PORT}"
FIRMA = "firma.example"


def fragen(pfad, wer, was=None):
    kopf = {"Authorization": "Basic " + base64.b64encode(":".join(wer).encode()).decode(), "Content-Type": "application/json"}
    r = urllib.request.Request(URL + pfad, json.dumps(was).encode() if was else None, kopf)
    return json.loads(urllib.request.urlopen(r, timeout=20).read())


def starten(einrichten, admin):
    umgebung = os.environ | {"STALWART_HOSTNAME": "mail." + FIRMA, "STALWART_PUBLIC_URL": URL}
    if einrichten:
        umgebung |= {"STALWART_RECOVERY_MODE": "1", "STALWART_RECOVERY_MODE_BIND": "127.0.0.1",
                     "STALWART_RECOVERY_MODE_PORT": str(PORT), "STALWART_RECOVERY_ADMIN": ":".join(admin)}
    with open(ORT / "protokoll.txt", "a", encoding="utf-8") as log:
        p = subprocess.Popen([holen.holen("stalwart"), "--config", ORT / "config.json"], cwd=ORT, env=umgebung, stdin=subprocess.DEVNULL,
                             stdout=log, stderr=log, creationflags=subprocess.CREATE_NO_WINDOW | subprocess.CREATE_NEW_PROCESS_GROUP)
    NUMMER.write_text(str(p.pid))
    for _ in range(120):
        if p.poll() is not None:
            break
        try:
            urllib.request.urlopen(URL + "/healthz/live", timeout=2)
            return p
        except urllib.error.HTTPError:
            return p
        except OSError:
            time.sleep(0.25)
    sys.exit(f"Der Testserver startet nicht, siehe {ORT / 'protokoll.txt'}")


def beenden():
    """Nur der selbst gestartete. Die Nummer könnte inzwischen einem anderen Programm gehören."""
    if NUMMER.exists():
        n = NUMMER.read_text().strip()
        liste = subprocess.run(["tasklist", "/fi", f"PID eq {n}", "/fo", "csv", "/nh"], capture_output=True, text=True, errors="replace").stdout
        if "stalwart" in liste.lower():
            subprocess.run(["taskkill", "/f", "/pid", n], capture_output=True)
            time.sleep(1)
        NUMMER.unlink()


def anlegen(admin, passwort):
    konto = fragen("/jmap/session", admin)["primaryAccounts"]
    konto = konto.get("urn:stalwart:jmap") or next(iter(konto.values()))

    def neu(art, **felder):
        a = fragen("/jmap/", admin, {"using": ["urn:ietf:params:jmap:core", "urn:stalwart:jmap"],
                                     "methodCalls": [[f"x:{art}/set", {"accountId": konto, "create": {"a": felder}}, "0"]]})
        r = a["methodResponses"][0][1]
        if "a" not in (r.get("created") or {}):
            sys.exit(f"{art} ging nicht: {json.dumps(r, ensure_ascii=False)[:600]}")
        return r["created"]["a"]["id"]

    def setzen(art, **felder):
        a = fragen("/jmap/", admin, {"using": ["urn:ietf:params:jmap:core", "urn:stalwart:jmap"],
                                     "methodCalls": [[f"x:{art}/set", {"accountId": konto, "update": {"singleton": felder}}, "0"]]})
        r = a["methodResponses"][0][1]
        if "singleton" not in (r.get("updated") or {}):
            sys.exit(f"{art} ging nicht: {json.dumps(r, ensure_ascii=False)[:600]}")

    setzen("Exchange", enable=True, ewsVersion="exchange2016")
    setzen("Sharing", allowDirectoryQueries=True)
    # Nichts verlässt diesen PC: Auch fremde Adressen gelten als hiesige, und die gibt es dann nicht.
    setzen("MtaOutboundStrategy", route={"match": {}, "else": "'local'"})
    neu("NetworkListener", name="http", bind={f"127.0.0.1:{PORT}": True}, protocol="http", useTls=False)
    # Ohne Verschlüsselung, das geht nur auf diesem PC. Die App lässt es auch nur dort zu.
    for name, art, port in (("imap", "imap", IMAP), ("senden", "smtp", SMTP)):
        neu("NetworkListener", name=name, bind={f"127.0.0.1:{port}": True}, protocol=art, useTls=False)
    setzen("Imap", allowPlainTextAuth=True)
    setzen("MtaStageAuth", saslMechanisms={"match": {}, "else": "[plain, login]"})
    d = neu("Domain", name=FIRMA, enable=True)
    gruppe = neu("Account", **{"@type": "Group"}, name="support", domainId=d, description="Support")
    leute = {"pascal": "Pascal Beispiel", "jana": "Jana Weber", "tom": "Tom Öztürk"}
    for name, ganz in leute.items():
        mehr = {"memberGroupIds": {gruppe: True}} if name == "pascal" else {}
        neu("Account", **{"@type": "User"}, name=name, domainId=d, description=ganz, timeZone="Europe/Berlin",
            credentials={"0": {"@type": "Password", "secret": passwort}}, **mehr)
    for name, plaetze in (("elbe", 8), ("alster", 6)):
        neu("Account", **{"@type": "Resource"}, name=name, domainId=d, description=name.capitalize(), kind="room", capacity=plaetze)
    neu("MailingList", name="raeume", domainId=d, description="Räume", recipients={f"{n}@{FIRMA}": True for n in ("elbe", "alster")})


def entbremsen(admin):
    """Sonst kämen nach 25 Mails je Stunde keine mehr an, und die Prüfungen schicken mehr. Fehlt die Bremse ganz, legt der Server
    sie beim nächsten Start neu an. Darum abschalten, und das geht erst, wenn sie da ist."""
    konto = fragen("/jmap/session", admin)["primaryAccounts"]
    konto = konto.get("urn:stalwart:jmap") or next(iter(konto.values()))

    def ruf(was, **mehr):
        a = fragen("/jmap/", admin, {"using": ["urn:ietf:params:jmap:core", "urn:stalwart:jmap"],
                                     "methodCalls": [[f"x:{was}", {"accountId": konto, **mehr}, "0"]]})
        return a["methodResponses"][0][1]

    ids = [b["id"] for b in ruf("MtaInboundThrottle/get", ids=None).get("list") or []]
    aus = ruf("MtaInboundThrottle/set", update={i: {"enable": False} for i in ids}).get("updated") or {}
    if not ids or len(aus) != len(ids):
        sys.exit("Die Bremse für viele Mails ließ sich nicht lösen.")
    if "singleton" not in (ruf("Jmap/set", update={"singleton": {"uploadQuota": 2_000_000_000}}).get("updated") or {}):
        sys.exit("Die Grenze fürs Hochladen ließ sich nicht heben.")


def main():
    beenden()
    if "--aus" in sys.argv:
        return print("Beendet.")
    if "--neu" in sys.argv:
        shutil.rmtree(ORT, ignore_errors=True)
    # Wer den Testserver vor IMAP angelegt hat, bekommt einen neuen. Darin steht nur Erfundenes.
    if not ZUGANG.exists() or "imap" not in json.loads(ZUGANG.read_text("utf-8")):
        shutil.rmtree(ORT, ignore_errors=True)
        ORT.mkdir(parents=True)
        (ORT / "config.json").write_text(json.dumps({"@type": "RocksDb", "path": str(ORT / "daten")}), "utf-8")
        admin, passwort = ("admin", secrets.token_urlsafe(18)), secrets.token_urlsafe(12)
        starten(True, admin)
        try:
            anlegen(admin, passwort)
            beenden()
            starten(False, None)
            beenden()
            starten(True, admin)
            entbremsen(admin)
        finally:
            beenden()
        ZUGANG.write_text(json.dumps({"url": URL + "/EWS/Exchange.asmx", "passwort": passwort, "imap": IMAP, "smtp": SMTP, "leute": [f"{n}@{FIRMA}" for n in ("pascal", "jana", "tom")]}), "utf-8")
    starten(False, None)
    print(f"Läuft auf {URL}, Zugänge in {ZUGANG}")


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8")
    main()
