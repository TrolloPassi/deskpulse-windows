"""Ein nachgestellter HCL Domino mit REST API, nur auf diesem PC. Es ist KEIN Domino.

    python werkzeug/dominoserver.py                      starten, behält, was beim letzten Mal geändert wurde
    python werkzeug/dominoserver.py --neu                vorher alles vergessen
    python werkzeug/dominoserver.py --aus                beenden
    python werkzeug/dominoserver.py --stoerung NAME=WERT eine Störung einschalten, ohne WERT wieder aus. Ohne NAME: alle zeigen
    python werkzeug/dominoserver.py --stand              was bisher gefragt und abgelehnt wurde
    python werkzeug/dominoserver.py --angenommen         alle Stellen, für die es keine Quelle gibt

Nur die Standardbibliothek von Python. Hört nur auf 127.0.0.1, stellt nichts nach draußen zu und kennt nur erfundene Leute.
Zugänge stehen in %LOCALAPPDATA%\\deskpulse-werkzeug\\dominoserver\\zugang.json, nie im Repo.

Woher das Verhalten kommt. Hinter jeder Stelle steht eins davon:
    [HCL]         die Beschreibungen openapi.pim.json und openapi.basis.json von HCL (Apache 2.0). Der Server lädt sie selbst,
                  mit fester Prüfsumme, und prüft damit jede Anfrage.
    [Javadoc]     HCLs Javadoc zu Domino Keep, dem Vorgänger mit demselben Code: Beispiele für Antworten.
    [beobachtet]  docs/design.md von ACMail: was dort an einem echten Server zu sehen war. Geht bei Widerspruch vor.
    angenommen:   Dazu schweigen alle drei. So könnte es sein, geprüft hat es niemand.

Was hier läuft, beweist nichts über einen echten Domino. App und Server kommen aus derselben Hand und können sich gleich irren.
"""
import base64, datetime, email, email.message, email.policy, email.utils, hashlib, http.server, json, os, pathlib, re, secrets, socket
import subprocess, sys, threading, time, urllib.parse, urllib.request

ORT = pathlib.Path(os.environ.get("LOCALAPPDATA", ".")) / "deskpulse-werkzeug" / "dominoserver"
PORT = 18090
FIRMA = "firma.example"
QUELLE = "https://opensource.hcltechsw.com/Domino-rest-api/assets/downloads/"
# Öffentliche Prüfsummen, keine Geheimnisse. gitleaks hält sie sonst für Schlüssel.
BESCHREIBUNG = {
    "openapi.pim.json": "5bf64d1effe375e526c999167f3cb9ef45c64a24cf4dba0a434613b4e43b8eda",  # gitleaks:allow
    "openapi.basis.json": "6b8ee5de16b34f822f43f500ea7db3c058bee8b6f6fa5cae14eb3df7ccddf511",  # gitleaks:allow
}
LEUTE = {"pascal": "Pascal Beispiel", "jana": "Jana Weber", "tom": "Tom Öztürk", "mia": "Mia Sørensen"}
GETEILT = {"support": "Support"}
# Die Kennungen der ersten beiden stehen so bei [HCL].
EINGANG, ALLE = "38D46BF5E8F08834852564B500129B2C", "A4D87D90E1B19842852564FF006DED4E"
JUNK = "5B2E1F0D3C4A59687786958493021A2B"

STOERUNGEN = {
    "adressbuch": ("directory", "directory, dominodirectory oder aus"),
    "api_aus": (False, "Die REST API läuft nicht, nur der Webserver"),
    "mail_gesperrt": (False, "Mails und Kalender sind für die REST API nicht freigegeben"),
    "weg": (False, "Jede Verbindung bricht ohne Antwort ab"),
    "langsam": (0, "So viele Millisekunden wartet jede Antwort"),
    "ordner_langsam": (0, "So viele Millisekunden wartet /labels, beobachtet sind 2000"),
    "liste_langsam": (0, "So viele Millisekunden wartet eine Liste, nachdem sie schon gelesen ist"),
    "kaputt": (False, "Antworten auf Mails sind abgeschnitten"),
    "ueberlastet": (0, "So viele der nächsten Anfragen bekommen 503"),
    "gebremst": (0, "So viele der nächsten Anfragen bekommen 429"),
    "gilt": (21600, "So viele Sekunden hält eine Anmeldung"),
    "weg_nach_senden": (False, "Die Mail geht hinaus, aber die Antwort kommt nicht an"),
    "weg_vor_senden": (False, "Die Verbindung bricht ab, bevor die Mail hinausgeht"),
    "umleitung": (False, "Das Postfach liegt auf einem anderen Server"),
    "lesen_markiert": (False, "Eine Mail zu holen, macht sie gelesen"),
    "andere_spalten": (False, "Der Posteingang nennt seine Spalten anders"),
    "ohne_umlaut": (True, "Umlaute im JSON kommen kaputt an, wie beobachtet"),
    "volltext": (False, "Das Postfach hat einen Volltextindex, beobachtet ist es ohne"),
    "viele_leute": (0, "So viele erfundene Leute stehen zusätzlich im Adressbuch"),
    "liste_zeiten": (True, "Die Terminliste nennt als Beginn den Augenblick der Anfrage, wie beobachtet"),
    "termin_spaet": (120, "So viele Sekunden fehlt ein neuer Termin in der Liste, beobachtet sind einige Minuten"),
    "suche_spaet": (1800, "So viele Sekunden findet die Suche eine neue Einladung nicht, andere maßen 30 bis 60 Minuten"),
    "ohne_serien": (True, "In der Terminliste fehlen Serien, wie beobachtet"),
    "zone_falsch": (True, "Termine, die nicht in UTC kommen, werden still eine Stunde daneben gespeichert, wie beobachtet"),
    "termin_daneben": (False, "Auch Termine in UTC landen eine Stunde daneben"),
    "ohne_dokumente": (False, "Die Suche nach Dokumenten wird abgelehnt"),
    "antwort_vergessen": (False, "Eine Antwort auf eine Einladung wird bestätigt, aber nicht behalten"),
    "weg_nach_termin": (False, "Der Termin ist gespeichert oder beantwortet, aber die Antwort des Servers kommt nicht an"),
    "zustellen": (1.0, "So viele Sekunden braucht eine Mail zum Empfänger, beobachtet sind etwa 3"),
}


# ---- Die Beschreibung von HCL und wie eine Anfrage dagegen geprüft wird

def beschreibung(ort, holen=True):
    """Lädt HCLs Beschreibung einmal und nimmt sie nur mit der bekannten Prüfsumme."""
    aus = {}
    for name, summe in BESCHREIBUNG.items():
        datei = ort / name
        if not datei.exists():
            if not holen:
                return None
            print(f"Hole {name} von HCL …")
            daten = urllib.request.urlopen(QUELLE + name, timeout=60).read()
            if hashlib.sha256(daten).hexdigest() != summe:
                raise SystemExit(f"{name}: HCL hat die Datei geändert, nichts wurde gespeichert. Erst ansehen, dann die Prüfsumme anpassen.")
            ort.mkdir(parents=True, exist_ok=True)
            datei.write_bytes(daten)
        daten = datei.read_bytes()
        if hashlib.sha256(daten).hexdigest() != summe:
            raise SystemExit(f"{datei}: Die Prüfsumme stimmt nicht. Lösch die Datei, dann kommt sie neu.")
        aus[name.split(".")[1]] = json.loads(daten)
    return aus


def auf(d, s):
    while "$ref" in s:
        teil = d
        for t in s["$ref"].removeprefix("#/").split("/"):
            teil = teil[t]
        s = teil
    return s


def passt(d, s, wert, wo="Inhalt"):
    """Der erste Verstoß gegen das Schema oder nichts."""
    s = auf(d, s)
    if "oneOf" in s:
        return None if any(passt(d, x, wert, wo) is None for x in s["oneOf"]) else f"{wo}: passt auf keine der Möglichkeiten"
    arten = {"object": dict, "array": list, "string": str, "integer": int, "number": (int, float), "boolean": bool}
    art = s.get("type")
    if art and (not isinstance(wert, arten[art]) or isinstance(wert, bool) and art in ("integer", "number")):
        return f"{wo}: soll {art} sein"
    if "enum" in s and wert not in s["enum"]:
        return f"{wo}: nur {', '.join(map(str, s['enum']))}"
    if isinstance(wert, dict):
        bekannt = s.get("properties", {})
        for n in s.get("required", []):
            if n not in wert:
                return f"{wo}: {n} fehlt"
        for n, w in wert.items():
            if n in bekannt:
                if f := passt(d, bekannt[n], w, f"{wo}.{n}"):
                    return f
            # Strenger als [HCL]: Was dort nicht steht, ist fast immer ein Tippfehler.
            elif bekannt and s.get("additionalProperties", False) is False:
                return f"{wo}: {n} ist unbekannt"
    if isinstance(wert, list) and "items" in s:
        for i, w in enumerate(wert):
            if f := passt(d, s["items"], w, f"{wo}[{i}]"):
                return f
    return None


class Nein(Exception):
    """Eine Absage in der Form, die HCL als ErrorMessage beschreibt."""

    def __init__(self, status, satz, kopf=None):
        super().__init__(satz)
        self.status, self.satz, self.kopf = status, satz, kopf or {}


class Abbruch(Exception):
    """Die Leitung geht zu, ohne ein Wort."""


def aufruf(teile, verb, pfad, frage, art, inhalt):
    """Sucht den Aufruf in der Beschreibung und prüft alles, was mitkam. Zurück: Name des Aufrufs, Angaben, Inhalt."""
    for teil, wurzel in (("pim", "/api/pim-v1"), ("basis", "/api/v1")):
        if not pfad.startswith(wurzel + "/"):
            continue
        d, rest = teile[teil], pfad.removeprefix(wurzel)
        treffer = []
        for muster, o in d["paths"].items():
            m = re.fullmatch(re.sub(r"\{(\w+)\}", r"(?P<\1>[^/]+)", muster.replace("$", r"\$")), rest)
            if m:
                treffer.append((muster.count("{"), muster, o, {n: urllib.parse.unquote(w) for n, w in m.groupdict().items()}))
        if not treffer:
            raise Nein(404, "This is not the data you seek!")
        _, muster, o, angaben = min(treffer, key=lambda t: t[0])
        if verb.lower() not in o:
            raise Nein(405, "Method not allowed")
        op = o[verb.lower()]
        erlaubt = {p["name"]: p for p in o.get("parameters", []) + op.get("parameters", []) if p["in"] == "query"}
        if muster == "/inbox":
            # [beobachtet] geht auch hier, HCL nennt es nur bei /messages.
            erlaubt["unread"] = {"schema": {"type": "boolean"}}
        for n, w in frage.items():
            if n not in erlaubt:
                raise Nein(400, f"Parameter {n} ist bei {verb} {muster} nicht beschrieben")
            s = auf(d, erlaubt[n]["schema"])
            if s.get("type") == "integer":
                if not w.isdigit():
                    raise Nein(400, f"Parameter {n} ist keine Zahl")
                w = int(w)
            elif s.get("type") == "boolean":
                if w not in ("true", "false"):
                    raise Nein(400, f"Parameter {n} ist weder true noch false")
                w = w == "true"
            if "enum" in s and w not in s["enum"]:
                raise Nein(400, f"Parameter {n}: nur {', '.join(s['enum'])}")
            angaben[n] = w
        for n, p in erlaubt.items():
            if p.get("required") and n not in angaben:
                raise Nein(400, f"Parameter {n} fehlt")
        soll = op.get("requestBody")
        if soll:
            arten = soll["content"]
            art = art.split(";")[0].strip().lower()
            if art not in arten:
                raise Nein(415, f"Content-Type {art or '(keiner)'}, erwartet {', '.join(arten)}")
            if art == "application/json":
                try:
                    inhalt = json.loads(inhalt.decode("utf-8"))
                except ValueError:
                    raise Nein(400, "Kein JSON") from None
                if f := passt(d, arten[art].get("schema", {}), inhalt):
                    raise Nein(400, f)
            else:
                try:
                    inhalt = base64.b64decode(inhalt, validate=False if b"\n" in inhalt else True)
                except ValueError:
                    raise Nein(400, "Kein Base64") from None
        return teil, op["operationId"], angaben, inhalt
    raise Nein(404, "This is not the data you seek!")


# ---- Die Postfächer

def kennung():
    return secrets.token_hex(16).upper()


def jetzt():
    return datetime.datetime.now(datetime.timezone.utc).replace(microsecond=0)


def iso(z):
    return z.astimezone(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")


def adresse(name):
    return f"{name}@{FIRMA}"


def nur_adresse(t):
    return email.utils.parseaddr(t)[1].lower()


def lesen(roh):
    return email.message_from_bytes(roh, policy=email.policy.default)


def anzeige(kopfzeile):
    """So stehen Leute in einer Notes-Liste: der Name, sonst die Adresse."""
    return [n or a for n, a in email.utils.getaddresses([str(kopfzeile or "")]) if n or a]


def sonntag(jahr, monat, welcher):
    """Der wievielte Sonntag im Monat, -1 ist der letzte."""
    alle = [t for t in range(1, 32) if (monat, t) <= (monat, 31 if monat in (3, 10) else 30) and datetime.date(jahr, monat, t).weekday() == 6]
    return datetime.datetime(jahr, monat, alle[welcher])


def versatz(z, zone):
    """Stunden vor UTC zu dieser Ortszeit. Nur die Zonen, die hier vorkommen."""
    if "Manila" in zone:
        return 8
    if "Berlin" in zone or "ZN=W. Europe" in zone:
        return 2 if sonntag(z.year, 3, -1) + STUNDE * 2 <= z < sonntag(z.year, 10, -1) + STUNDE * 3 else 1
    if "New_York" in zone or "ZN=Eastern" in zone:
        return -4 if sonntag(z.year, 3, 1) + STUNDE * 2 <= z < sonntag(z.year, 11, 0) + STUNDE * 2 else -5
    if zone in ("UTC", "Etc/UTC"):
        return 0
    raise Nein(400, f"Die Zone {zone} ist nicht nachgestellt")


STUNDE = datetime.timedelta(hours=1)
DAUER = re.compile(r"PT(?:(\d+)H)?(?:(\d+)M)?|P(\d+)D")


def dauer(t):
    m = DAUER.fullmatch(t)
    if not m or not any(m.groups()):
        raise Nein(400, f"duration {t} ist nicht nachgestellt")
    return datetime.timedelta(hours=int(m[1] or 0), minutes=int(m[2] or 0), days=int(m[3] or 0))


def in_utc(z, zone):
    return (z - STUNDE * versatz(z, zone)).replace(tzinfo=datetime.timezone.utc)


def zeiten(e):
    """Alle Zeiten eines Termins in UTC, bei Serien die ersten 200. Einzeln geänderte und gelöschte sind schon verrechnet."""
    ab = datetime.datetime.fromisoformat(e["start"].removesuffix("Z"))
    zone, tage = "UTC" if e["start"].endswith("Z") else e["timeZone"], [ab]
    for regel in e.get("recurrenceRules", [])[:1]:
        schritt, z, tage = regel.get("interval", 1), ab, []
        bis = datetime.datetime.fromisoformat(regel["until"]) if "until" in regel else ab + datetime.timedelta(days=365)
        while z <= bis and len(tage) < min(200, regel.get("count", 200)):
            woche = ((z - ab).days + ab.weekday()) // 7
            if regel["frequency"] == "daily":
                gut = (z - ab).days % schritt == 0
            elif regel["frequency"] == "weekly":
                gut = woche % schritt == 0 and "mo tu we th fr sa su".split()[z.weekday()] in [t["day"] for t in regel["byDay"]]
            else:
                gut = z.day == ab.day
            tage += [z] if gut else []
            z += datetime.timedelta(days=1)
    aus = []
    for z in tage:
        w = e.get("recurrenceOverrides", {}).get(z.isoformat(), {})
        if not w.get("excluded"):
            v = in_utc(datetime.datetime.fromisoformat(w.get("start", z.isoformat())), zone)
            aus.append((v, v + dauer(w.get("duration", e["duration"]))))
    return aus


class Mail:
    def __init__(self, roh, zeit, ordner=(), **mehr):
        self.unid, self.noteid = kennung(), secrets.randbelow(90000) + 2000
        self.roh, self.zeit, self.ordner = roh, zeit, set(ordner)
        self.ungelesen, self.fahne, self.weg, self.entwurf, self.gesendet = False, False, False, False, False
        self.an, self.cc, self.bcc = [], [], []
        # Eine Einladung ist bei Notes ein Dokument mit mehr Feldern, dazu der Termin, von dem sie spricht.
        self.felder, self.termin = {}, None
        self.sichtbar = 0.0
        self.__dict__.update(mehr)

    def als_json(self):
        return self.__dict__ | {"roh": base64.b64encode(self.roh).decode(), "zeit": iso(self.zeit), "ordner": sorted(self.ordner)}

    @classmethod
    def aus_json(cls, j):
        m = cls(b"", jetzt())
        m.__dict__.update(j | {"roh": base64.b64decode(j["roh"]), "ordner": set(j["ordner"]),
                               "zeit": datetime.datetime.fromisoformat(j["zeit"])})
        return m


class Postfach:
    def __init__(self, name, ganz):
        self.name, self.ganz, self.mails = name, ganz, {}
        # Kennung zu {"e": Termin in HCLs Form, "art": AppointmentType, "ab": seit wann er in der Liste steht}
        self.termine = {}
        self.ordner = {EINGANG: ("($Inbox)", "Inbox", None), JUNK: ("($JunkMail)", "Junk", None)}

    def dazu(self, mail):
        self.mails[mail.unid] = mail
        return mail

    def da(self):
        """Alles, was schon zugestellt ist, das Älteste zuerst."""
        return sorted((m for m in self.mails.values() if m.sichtbar <= time.time()), key=lambda m: m.zeit)


class Domino:
    def __init__(self, teile, ort=None):
        self.teile, self.ort, self.schloss = teile, ort, threading.RLock()
        self.passwort = {n: secrets.token_urlsafe(12) for n in LEUTE}
        self.steuer = secrets.token_urlsafe(18)
        self.faecher = {n: Postfach(n, g) for n, g in (LEUTE | GETEILT).items()}
        self.freigaben = {"support": {"pascal"}}
        self.ausweise, self.stoerung = {}, {n: w for n, (w, _) in STOERUNGEN.items()}
        self.gefragt, self.abgelehnt, self.fehler = [], {}, []

    # -- behalten

    def sichern(self):
        if not self.ort:
            return
        stand = {"passwort": self.passwort, "steuer": self.steuer,
                 "faecher": {n: {"ordner": f.ordner, "termine": f.termine, "mails": [m.als_json() for m in f.mails.values()]} for n, f in self.faecher.items()}}
        daneben = self.ort / "stand.neu"
        daneben.write_text(json.dumps(stand, ensure_ascii=False), "utf-8")
        os.replace(daneben, self.ort / "stand.json")

    def laden(self):
        stand = json.loads((self.ort / "stand.json").read_text("utf-8"))
        self.passwort, self.steuer = stand["passwort"], stand["steuer"]
        for n, f in stand["faecher"].items():
            self.faecher[n].ordner = {i: tuple(o) for i, o in f["ordner"].items()}
            self.faecher[n].termine = f.get("termine", {})
            for j in f["mails"]:
                self.faecher[n].dazu(Mail.aus_json(j))

    # -- anmelden

    def wer(self, name):
        n = name.strip().lower()
        for kurz, ganz in LEUTE.items():
            # angenommen: Kurzname, voller Name und Mailadresse gehen alle. [HCL] sagt nur „Who you are or your eMail“.
            if n in (kurz, ganz.lower(), adresse(kurz)):
                return kurz
        return None

    def anmelden(self, was):
        name, wort, rechte = was["username"], was["password"], was.get("scope", "MAIL $DATA").split()
        wer = self.wer(name)
        if not wer or not secrets.compare_digest(self.passwort[wer].encode(), wort.encode()):
            # Nur eine Prüfsumme, das Wort selbst merkt sich niemand.
            k = hashlib.sha256(f"{self.steuer}|{name.lower()}|{wort}".encode()).hexdigest()
            self.abgelehnt[k] = self.abgelehnt.get(k, 0) + 1
            raise Nein(401, "Invalid credentials or account locked")  # [HCL] wörtlich
        buch = self.stoerung["adressbuch"]
        for r in rechte:
            if r not in ("MAIL", "$DATA", "$DECRYPT") and r != buch:
                # angenommen: Ein unbekanntes Recht gibt 403 und nicht 401. Bei 401 sähe es aus wie ein falsches Passwort.
                raise Nein(403, f"Scope {r} is not available")
        ausweis = "nachgestellt." + secrets.token_urlsafe(32)
        gilt = self.stoerung["gilt"]
        self.ausweise[ausweis] = (wer, rechte, time.time() + gilt)
        # Der Aufbau steht so bei [HCL] unter AuthResult.
        return {"bearer": ausweis, "claims": {"iss": "Nachgestellt", "sub": f"CN={LEUTE[wer]}/O=Firma", "scopes": " ".join(rechte)},
                "leeway": 5, "expSeconds": gilt, "issueDate": iso(jetzt())}

    def ausweis(self, kopf):
        art, _, a = (kopf or "").partition(" ")
        wer, rechte, bis = self.ausweise.get(a, (None, [], 0))
        if art != "Bearer" or not wer or bis < time.time():
            # [HCL] nennt für 401 nur den Status. angenommen: Eine abgelaufene Anmeldung sieht genauso aus wie eine falsche.
            raise Nein(401, "Unauthorized")
        return wer, rechte

    # -- Listen

    def fach(self, wer, angaben):
        ziel = angaben.get("mailboxid")
        if not ziel:
            return self.faecher[wer]
        n = ziel.lower().removesuffix("@" + FIRMA)
        if n == wer:
            return self.faecher[wer]
        if n not in self.faecher:
            raise Nein(404, "This is not the data you seek!")
        if wer not in self.freigaben.get(n, ()):
            raise Nein(403, "Nice try chap, ask before next time")  # [HCL] wörtlich
        return self.faecher[n]

    def zeile(self, m, i, art, unread):
        """Eine Zeile einer Liste. Laut [HCL] wäre es ein einfacher Text, an echten Servern sind es Objekte wie hier."""
        x = lesen(m.roh)
        von, an, betreff = anzeige(x["from"]), m.an or anzeige(x["to"]), str(x["subject"] or "")
        z = {"@unid": m.unid, "@noteid": m.noteid, "@index": str(i + 1)}
        if unread:
            # [beobachtet] kommt nur mit unread=true dazu. angenommen: Darin steht true oder false.
            z["@unread"] = m.ungelesen
        wichtig = "1.0" if str(x["importance"] or "").lower() == "high" else "0.0"
        groesse = f"{len(m.roh)}.0"
        an_text = [email.utils.parseaddr(a)[0] or email.utils.parseaddr(a)[1] for a in an] or [""]
        if len(an_text) == 1:
            an_text = an_text[0]
        wer = (von or [""])[0]
        if art == "entwurf":  # [Javadoc] GetDrafts, dieselben Spalten [beobachtet]
            return z | {"$ScheduleStat": "Drafts", "$86": "58.0", "SametimeInfo": " ", "$66": an_text, "$60": betreff, "$55": iso(m.zeit),
                        "$106": groesse, "$62": "9999.0", "$109": "0.0"}
        if art == "gesendet":  # [Javadoc] GetSentList
            return z | {"$86": "0.0", "$Importance": wichtig, "$padding": "null", "SametimeInfo": an_text, "$82": an_text, "AltWho": an_text,
                        "$65": betreff, "$62": iso(m.zeit), "$106": groesse, "$75": "9999.0", "$109": "0.0"}
        if art == "alle":  # [Javadoc] GetMessageList und GetTrash, beim Papierkorb auch [beobachtet]
            return z | {"$Sender1": "", "$86": "0.0", "$Importance": wichtig, "SametimeInfo": str(x["from"] or ""), "$102": wer, "$107": wer,
                        "$74": betreff, "$68": iso(m.zeit), "$106": groesse, "$ToStuff": "", "$105": "9999.0", "$109": "0.0"}
        if self.stoerung["andere_spalten"]:
            return z | {"$201": "0.0", "$202": wer, "$203": betreff, "$70": iso(m.zeit), "$204": groesse}
        # $70 ist [beobachtet].
        # angenommen: Der Absender steht in $98 und der Betreff in $73. Der Rest ist wie bei den anderen Listen.
        # angenommen: Eigene Ordner haben dieselben Spalten wie der Posteingang.
        # angenommen: Ob eine Mail Anhänge oder eine Fahne hat, verrät die Liste nicht.
        return z | {"$86": "0.0", "$Importance": wichtig, "SametimeInfo": str(x["from"] or ""), "$98": wer, "$73": betreff,
                    "$70": iso(m.zeit), "$106": groesse, "$ToStuff": "", "$109": "0.0"}

    def liste(self, mails, art, a, spalten=()):
        if a.get("column"):
            if a["column"] not in spalten:
                # [beobachtet] nicht jede Spalte lässt sich sortieren. angenommen: Dann kommt 400.
                raise Nein(400, f"Column {a['column']} is not sortable")
            if a.get("direction") == "des":
                mails = mails[::-1]
        # [beobachtet] direction ohne column wirkt nicht. angenommen: Ohne beides kommt das Älteste zuerst.
        ab = a.get("skip", 0)
        mails = mails[ab:ab + a.get("count", 1000)]  # 1000 steht bei [HCL]
        if a.get("documents"):
            # [HCL] „document fields (minus the Body content)“. angenommen: So sehen diese Felder aus.
            return [self.dokument(m) for m in mails]
        return [self.zeile(m, ab + i, art, a.get("unread", False)) for i, m in enumerate(mails)]

    def dokument(self, m):
        x = lesen(m.roh)
        # @meta steht so bei [HCL] unter GET /document. angenommen: Eine Mail trägt es auch, und die Felder heißen wie beim Anlegen.
        d = {"@meta": {"noteid": m.noteid, "unid": m.unid, "created": iso(m.zeit), "lastmodified": iso(m.zeit), "noteclass": ["DATA", "DOCUMENT"],
                       "unread": m.ungelesen, "size": len(m.roh)},
             "Form": "Memo", "from": nur_adresse(str(x["from"] or "")), "to": [nur_adresse(a) for a in m.an] or adressen(x["to"]),
             "copyto": [nur_adresse(a) for a in m.cc] or adressen(x["cc"]), "bccto": m.bcc, "subject": str(x["subject"] or "")}
        if m.fahne:
            # [beobachtet] diese beiden kommen dazu. angenommen: ihre Werte.
            d |= {"FollowUpStatus": "2", "quickFlagStatus": True}
        return d | self.terminfelder(m.termin) | m.felder

    def terminfelder(self, e):
        """Womit Notes einen Termin im Kalender hält. [beobachtet] CalendarDateTime, NoticeType, ApptUNID, RepeatInstanceDates.
        angenommen: Die übrigen Felder heißen wie seit jeher in Notes, und Zeiten kommen in UTC."""
        if not e:
            return {}
        z = zeiten(e)
        wer = lambda rolle: [p["email"] for p in e.get("participants", {}).values() if p["roles"].get(rolle)]
        return {"StartDateTime": [iso(v) for v, _ in z], "EndDateTime": [iso(b) for _, b in z], "CalendarDateTime": [iso(v) for v, _ in z],
                "subject": e["title"], "Location": next((o["name"] for o in e.get("locations", {}).values()), ""),
                "Chair": (wer("chair") or [""])[0], "RequiredAttendees": [a for a in wer("attendee") if a not in wer("chair")]}

    # -- die Aufrufe, benannt wie bei HCL

    def getUserInfo(self, wer, a, _):
        ganz = LEUTE[wer]
        # Der Aufbau steht so bei [HCL] unter UserInfo.
        return {"sub": f"CN={ganz}/O=Firma", "name": f"CN={ganz}/O=Firma", "given_name": ganz.split()[0], "family_name": ganz.split()[1],
                "preferred_username": wer, "email": adresse(wer), "names": [f"CN={ganz}/O=Firma", ganz, "*", "*/O=Firma"],
                "mailServer": "CN=nachgestellt/O=Firma", "mailFile": f"mail/{wer}.nsf", "scope": "MAIL"}

    def buch(self):
        # angenommen: Die Felder heißen wie in jedem Domino-Verzeichnis.
        leute = [{"FirstName": g.split()[0], "LastName": g.split()[1], "InternetAddress": adresse(n), "ShortName": [n], "Department": "Werft"}
                 for n, g in LEUTE.items()]
        leute += [{"FirstName": "Kim", "LastName": f"Muster{i:05}", "InternetAddress": adresse(f"kim{i}"), "ShortName": [f"kim{i}"]}
                  for i in range(self.stoerung["viele_leute"])]
        for p in leute:
            g = f"{p['FirstName']} {p['LastName']}"
            yield {"@meta": {"unid": hashlib.md5(g.encode()).hexdigest().upper()}, "Form": "Person", "FullName": [f"CN={g}/O=Firma", g]} | p

    def query(self, wer, a, was):
        buch = self.stoerung["adressbuch"]
        if a["dataSource"] != buch:
            raise Nein(403, "Nice try chap, ask before next time")
        if a["action"] != "execute":
            raise Nein(501, "Nur execute ist nachgestellt")
        m = re.fullmatch(r"Form = 'Person'(?: and \((.+)\))?", was["query"])
        if not m:
            raise Nein(400, "Nur Form = 'Person' ist nachgestellt")
        wege = []
        for t in m[1].split(" or ") if m[1] else []:
            # Vergleiche mit Variablen stehen so in HCLs Beschreibung von DQL.
            w = re.fullmatch(r"\((\w+) >= \?(\w+) and \1 < \?(\w+)\)", t)
            if not w or not {w[2], w[3]} <= set(was.get("variables", {})):
                raise Nein(400, "Diese Abfrage ist nicht nachgestellt")
            wege.append((w[1], was["variables"][w[2]], was["variables"][w[3]]))
        # angenommen: Groß und klein ist beim Vergleichen nicht egal.
        def trifft(p):
            alle = lambda n: p.get(n) if isinstance(p.get(n), list) else [p.get(n, "")]
            return not wege or any(ab <= x < bis for n, ab, bis in wege for x in alle(n))
        ab = a.get("start", 0)
        return [p for p in self.buch() if trifft(p)][ab:ab + a.get("count", 10 ** 9)]

    def searchPIM(self, wer, a, was):
        if was["type"] == "DQL":
            return self.dokumente(self.fach(wer, a), was)
        if not self.stoerung["volltext"]:
            # [beobachtet] FT schlägt ohne Index fehl. angenommen: mit 500 und einem Satz dazu.
            raise Nein(500, "Database is not full-text indexed")
        teile = []
        for t in was["query"].split(" AND "):
            w = re.fullmatch(r"""(?:\[(From|Subject)\] CONTAINS )?(?:"([^"]+)"|(\w+)(\*?))""", t)
            if not w:
                raise Nein(400, f"Diese Volltextsuche ist nicht nachgestellt: {t}")
            muster = r"\b" + re.escape(w[2] or w[3]) + ("" if w[4] else r"\b")
            teile.append((w[1], re.compile(muster, re.I)))

        def passt_(m):
            x = lesen(m.roh)
            felder = {"From": str(x["from"] or ""), "Subject": str(x["subject"] or "")}
            t = x.get_body(("plain", "html"))
            felder[None] = " ".join([*felder.values(), t.get_content() if t else ""])
            return all(r_.search(felder[n]) for n, r_ in teile)

        ab = a.get("skip", was.get("skip", 0))
        da = [m for m in reversed(self.fach(wer, a).da()) if passt_(m)]
        # angenommen: Jeder Treffer sieht aus wie ein Dokument mit @meta. Bei [HCL] steht nur „object“. Auch der Papierkorb kommt mit [beobachtet].
        return {"count": len(da), "result": [self.dokument(m) for m in da[ab:ab + was.get("count", 1000)]]}

    def dokumente(self, f, was):
        # @dt('…') steht so in HCLs Beschreibung von DQL.
        w = re.fullmatch(r"Form in \('Appointment', 'Notice'\) and CalendarDateTime >= @dt\('([^']+)'\)", was["query"])
        if self.stoerung["ohne_dokumente"]:
            raise Nein(500, "Sorry pal, we screwed up")  # angenommen: der Code. [beobachtet] ist nur, dass die Suche abgelehnt werden kann
        if not w:
            raise Nein(400, "Diese Abfrage ist nicht nachgestellt")
        da = [self.dokument(m) | {"Form": "Notice"} for m in f.da() if m.felder and (jetzt() - m.zeit).total_seconds() >= self.stoerung["suche_spaet"]]
        for i, t in f.termine.items():
            if i not in f.mails:
                da.append({"@meta": {"unid": i, "created": t["e"]["created"]}, "Form": "Appointment", "ApptUNID": i,
                           "AppointmentType": t["art"]} | self.terminfelder(t["e"]))
        da = [d for d in da if any(z >= w[1] for z in d["CalendarDateTime"])]
        ab = was.get("skip", 0)
        return {"count": len(da), "result": da[ab:ab + was.get("count", 1000)]}

    # -- Kalender

    def eintrag(self, wer, a):
        if a["calid"] != "default":
            raise Nein(404, "This is not the data you seek!")
        f = self.fach(wer, a)
        if a["calentryid"] not in f.termine:
            raise Nein(404, "This is not the data you seek!")
        return f, f.termine[a["calentryid"]]

    def getOneCalendar(self, wer, a, _):
        if a["calid"] != "default":
            raise Nein(404, "This is not the data you seek!")
        von, bis = a.get("startdate", "0001-01-01"), a.get("enddate", "9999-12-31")
        aus = []
        for t in self.fach(wer, a).termine.values():
            e = t["e"]
            if t["ab"] > time.time() or "recurrenceRules" in e and self.stoerung["ohne_serien"]:
                continue
            if any(iso(v)[:10] <= bis and iso(b)[:10] >= von for v, b in zeiten(e)):
                aus.append(e | ({"start": iso(jetzt()).removesuffix("Z")} if self.stoerung["liste_zeiten"] else {}))
        return aus

    def getCalendarEntry(self, wer, a, _):
        return self.eintrag(wer, a)[1]["e"]

    def annehmen(self, was):
        """So kommt ein Termin an, mit allem, was dabei schiefgehen kann."""
        for n in ("title", "start", "duration", "timeZone"):
            if n not in was:
                raise Nein(400, f"{n} fehlt")
        e = json.loads(json.dumps(was))
        # angenommen: Auch hier kommen Umlaute im JSON kaputt an, solange sie nicht als \\u im Text stehen. Siehe antworten.
        if e["timeZone"] not in ("UTC", "Etc/UTC") and self.stoerung["zone_falsch"] or self.stoerung["termin_daneben"]:
            e["start"] = (datetime.datetime.fromisoformat(e["start"].removesuffix("Z")) + STUNDE).isoformat()
        zeiten(e)
        return e | {"updated": iso(jetzt())}

    def gespeichert(self, aus):
        if self.stoerung["weg_nach_termin"]:
            self.sichern()
            raise Abbruch
        return aus

    def createCalendarEntry(self, wer, a, was):
        if a.get("send") is not False:
            self.fehler.append("Ein Termin ohne send=false")
        i = kennung()
        e = self.annehmen(was) | {"uid": i, "created": iso(jetzt())}
        self.fach(wer, a).termine[i] = {"e": e, "art": "0", "ab": time.time() + self.stoerung["termin_spaet"]}
        # angenommen: Zurück kommt der Termin mit seiner Kennung. [HCL] sagt nur „Successful calendar entry creation“.
        return self.gespeichert(e)

    def updateCalendarEntry(self, wer, a, was):
        if a.get("send") is not False:
            self.fehler.append("Ein Termin ohne send=false")
        f, t = self.eintrag(wer, a)
        t["e"] = self.annehmen(was) | {"uid": a["calentryid"], "created": t["e"]["created"]}
        return self.gespeichert(t["e"])

    def deleteCalendarEntry(self, wer, a, _):
        f, _t = self.eintrag(wer, a)
        del f.termine[a["calentryid"]]
        return self.gespeichert({"status": "OK", "statusCode": 200})

    def createCalendarResponse(self, wer, a, was):
        f, tat = self.fach(wer, a), was["participantAction"]
        m, t = f.mails.get(a["calentryid"]), f.termine.get(a["calentryid"])
        if not t and not (m and m.felder.get("NoticeType") in ("I", "U", "A", "T", "D")):
            raise Nein(404, "This is not the data you seek!")
        if tat == "counter" and not {"proposedStart", "proposedEnd"} <= set(was):
            raise Nein(400, "Required for participantAction: counter")
        if tat in ("delegated", "cancel"):
            raise Nein(501, f"{tat} ist nicht nachgestellt")
        e = t["e"] if t else m.termin
        chef = next(p["email"] for p in e["participants"].values() if p["roles"].get("chair"))
        self.antworten_an = getattr(self, "antworten_an", [])
        self.antworten_an.append([chef, tat, was.get("participantComment", ""), was.get("proposedStart", ""), was.get("proposedEnd", "")])
        if tat != "counter" and not self.stoerung["antwort_vergessen"]:
            for p in e["participants"].values():
                if p["email"] == adresse(wer):
                    p["participationStatus"] = tat
            if m:
                # [beobachtet] A steht für zugesagt. angenommen: T für Vorbehalt und D für abgesagt.
                m.felder["NoticeType"] = {"accepted": "A", "tentative": "T", "declined": "D"}[tat]
            ziel = m.felder["ApptUNID"] if m and m.felder["ApptUNID"] in f.termine else a["calentryid"]
            if tat == "declined":
                f.termine.pop(ziel, None)
            elif m and m.felder.get("RepeatInstanceDates"):
                pass
            else:
                f.termine[ziel] = {"e": e | {"uid": ziel, "updated": iso(jetzt())}, "art": "3", "ab": time.time() + self.stoerung["termin_spaet"]}
        return self.gespeichert({"status": "OK", "statusCode": 200})

    def getInbox(self, wer, a, _):
        # angenommen: Nach $70 lässt sich auch mit unread=true sortieren.
        mails = [m for m in self.fach(wer, a).da() if EINGANG in m.ordner and not m.weg]
        return self.liste(mails, "eingang", a, ("$70",))

    def getSentList(self, wer, a, _):
        return self.liste([m for m in self.fach(wer, a).da() if m.gesendet and not m.weg], "gesendet", a)

    def getDrafts(self, wer, a, _):
        return self.liste([m for m in self.fach(wer, a).da() if m.entwurf and not m.weg], "entwurf", a)

    def getMessageList(self, wer, a, _):
        return self.liste([m for m in self.fach(wer, a).da() if not m.weg], "alle", a, ("$68",))

    def getMessagesWithLabel(self, wer, a, _):
        f, n = self.fach(wer, a), a["labelid"]
        if n in ("($Sent)", "($Drafts)", "($SoftDeletions)"):
            passt_, art = {"($Sent)": (lambda m: m.gesendet and not m.weg, "gesendet"), "($Drafts)": (lambda m: m.entwurf and not m.weg, "entwurf"),
                           "($SoftDeletions)": (lambda m: m.weg, "alle")}[n]
            return self.liste([m for m in f.da() if passt_(m)], art, a)
        i = next((i for i, (sicht, *_) in f.ordner.items() if n in (i, sicht)), None)  # Name bei [HCL], Kennung [beobachtet]
        if not i:
            raise Nein(404, "This is not the data you seek!")
        return self.liste([m for m in f.da() if i in m.ordner and not m.weg], "eingang", a)

    def getLabels(self, wer, a, _):
        f = self.fach(wer, a)

        def eins(i, sicht, name, eltern, mails):
            # [Javadoc] GetLabels, ParentId wie in GetMailboxInfo.
            z = {"FolderId": i, "View": sicht, "DocumentCount": len(mails)}
            if a.get("includeUnreadCount"):
                z["UnreadCount"] = sum(m.ungelesen for m in mails)
            return z | ({"ParentId": eltern} if eltern else {}) | {"DisplayName": name}

        da = [m for m in f.da() if not m.weg]
        # angenommen: Gesendet, Entwürfe und Papierkorb fehlen ohne includeSystemLabels. Im Beispiel im [Javadoc] fehlen sie.
        return [eins(ALLE, "($All)", "All Documents", None, da)] + [eins(i, s, n, e, [m for m in da if i in m.ordner]) for i, (s, n, e) in f.ordner.items()]

    def eine(self, wer, a):
        m = self.fach(wer, a).mails.get(a["unid"])
        if not m or m.sichtbar > time.time():
            raise Nein(404, "This is not the data you seek!")
        if self.stoerung["lesen_markiert"]:
            m.ungelesen = False
        return m

    def getMessage(self, wer, a, _):
        m = self.eine(wer, a)
        x = lesen(m.roh)
        teil = x.get_body(("html", "plain"))
        text = teil.get_content() if teil else ""
        # MessageBody steht bei [HCL]. angenommen: Der Text einer gelesenen Mail kommt in derselben Form.
        return self.dokument(m) | {"body": {"content-type": f"{teil.get_content_type() if teil else 'text/plain'}; charset=utf-8", "encoding": "Base64",
                                            "message": base64.b64encode(text.encode()).decode()}}

    def getMimeMessage(self, wer, a, _):
        return self.eine(wer, a).roh

    def getMailAttachment(self, wer, a, _):
        for t in lesen(self.eine(wer, a).roh).iter_attachments():
            if t.get_filename() == a["attachmentName"]:
                return t.get_payload(decode=True) or b""
        raise Nein(404, "This is not the data you seek!")

    def createMessage(self, wer, a, was):
        def leute(n):
            return [self.kaputt(x) for x in was.get(n, [])]
        x = email.message.EmailMessage()
        x["From"], x["Subject"] = was["from"], self.kaputt(was.get("subject", "")).replace("\n", " ")
        try:
            text = base64.b64decode(was["body"]["message"], validate=True)
        except ValueError:
            raise Nein(400, "body.message ist kein Base64") from None
        x.set_content(text.decode("utf-8", "replace"), subtype="html" if "html" in was["body"]["content-type"] else "plain")
        m = self.fach(wer, a).dazu(Mail(bytes(x), jetzt(), entwurf=True, an=leute("to"), cc=leute("copyto"), bcc=leute("bccto")))
        if a.get("send"):
            self.senden(self.fach(wer, a), m)
        # [HCL] zeigt als Antwort nur den Inhalt der Anfrage, ohne Kennung. [beobachtet] ist, dass danach PUT /message/{unid}/mime geht.
        # angenommen: Die Kennung steht in @meta.unid wie bei POST /document.
        return 201, self.dokument(m)

    def kaputt(self, t):
        # [beobachtet] in manchen Versionen. angenommen: Der Schaden sieht aus wie UTF-8, das jemand als Latin-1 liest.
        return t.encode("utf-8").decode("latin-1") if self.stoerung["ohne_umlaut"] else t

    def createMimeMessage(self, wer, a, roh):
        f = self.fach(wer, a)
        x = lesen(roh)
        m = f.dazu(Mail(roh, jetzt(), entwurf=True, an=[str(x["to"])] if x["to"] else [], cc=[str(x["cc"])] if x["cc"] else []))
        if a.get("send"):
            self.senden(f, m)
        return 201, self.dokument(m)

    def updateMimeMessage(self, wer, a, roh):
        f, m = self.fach(wer, a), self.eine(wer, a)
        if not m.entwurf:
            # angenommen: „Applies to draft messages“ bei [HCL] heißt, dass andere abgelehnt werden.
            raise Nein(400, "Not a draft")
        if a.get("send") and self.stoerung["weg_vor_senden"]:
            raise Abbruch
        m.roh, m.zeit = roh, jetzt()
        if a.get("send"):
            self.senden(f, m)
            if self.stoerung["weg_nach_senden"]:
                self.sichern()
                raise Abbruch
        # angenommen: Die Antwort sieht aus wie die anderen Bestätigungen im [Javadoc].
        return {"status": "OK", "statusCode": 200, "message": "update complete", "unid": m.unid}

    def updateMessage(self, wer, a, was):
        if {n.lower() for n in was} & {"to", "copyto", "bccto", "sendto", "blindcopyto"}:
            raise Nein(500, "Sorry pal, we screwed up")  # [beobachtet] Empfänger ändern geht schief
        self.eine(wer, a)
        return {"status": "OK", "statusCode": 200, "message": "update complete", "unid": a["unid"]}

    def senden(self, f, m):
        """[beobachtet] Es zählen die Listen im Entwurf, nicht die Kopfzeilen."""
        an = [nur_adresse(a) for a in m.an + m.cc + m.bcc]
        if not any(an):
            raise Nein(400, "No recipients")
        x = lesen(m.roh)
        if not x["subject"]:
            raise Nein(400, "Subject must not be empty when sending")  # [HCL] „Must not be empty when sending“
        if x["bcc"]:
            self.fehler.append("Bcc steht in der Mail selbst")
        m.entwurf, m.gesendet, m.zeit = False, True, jetzt()
        for a in dict.fromkeys(an):
            n = a.removesuffix("@" + FIRMA)
            if a.endswith("@" + FIRMA) and n in self.faecher:
                self.einwerfen(n, m.roh, warten=self.stoerung["zustellen"])
            else:
                # Nichts verlässt diesen PC. angenommen: So sieht eine Unzustellbar-Meldung aus.
                self.einwerfen(f.name, brief("Mail Router <mailrouter@firma.example>", f.name, "DELIVERY FAILURE: User not listed in directory",
                                             f"{a}: Den Empfänger gibt es hier nicht."), warten=0)

    def einwerfen(self, wer, roh, warten=0.0, zeit=None, ungelesen=True):
        return self.faecher[wer].dazu(Mail(roh, zeit or jetzt(), [EINGANG], ungelesen=ungelesen, sichtbar=time.time() + warten if warten else 0.0))

    def einladen(self, wer, art, e, zu=None, tag=None, zeit=None):
        """I lädt ein, U verlegt, C sagt ab. `zu` ist der Titel des Termins, um den es geht, `tag` der eine Tag einer Serie."""
        f = self.faecher[wer]
        satz = {"I": "Einladung", "U": "Neue Zeit", "C": "Abgesagt"}[art]
        chef = next(p["email"] for p in e["participants"].values() if p["roles"].get("chair"))
        m = f.dazu(Mail(brief(f"{LEUTE[nur_adresse(chef).split('@')[0]]} <{chef}>", wer, f"{satz}: {e['title']}", e.get("description", "Kommst du?")), zeit or jetzt(), [EINGANG], ungelesen=not zeit))
        alt = next((i for i, t in f.termine.items() if t["e"]["title"] == zu), None) or next((i for i, x in f.mails.items() if x.termin and x.termin["title"] == zu and i != m.unid), m.unid)
        m.termin = {"@type": "jsevent", "uid": alt, "created": iso(m.zeit), "updated": iso(m.zeit)} | e
        m.felder = {"NoticeType": art, "ApptUNID": alt, "AppointmentType": "3"} | ({"RepeatInstanceDates": [tag]} if tag else {})
        return m

    def updateMessageProperties(self, wer, a, was):
        f = self.fach(wer, a)
        ids = [u for l in was.values() for u in l]
        if any(u not in f.mails for u in ids):
            # angenommen: Eine unbekannte Kennung lässt alles scheitern, und nichts ändert sich.
            raise Nein(404, "This is not the data you seek!")
        for tat, l in was.items():
            for m in (f.mails[u] for u in l):
                if tat.startswith("unread"):
                    m.ungelesen = tat == "unreadOn"
                elif tat.startswith("quickFlag"):
                    m.fahne = tat == "quickFlagOn"
                elif tat == "softDeleteOn":
                    m.weg, m.ordner = True, set()  # [HCL] „Removes the message from all labels and puts it into trash“
                elif m.weg:
                    m.weg = False
                    # [beobachtet] zurück in den Posteingang. angenommen: Entwürfe und Gesendetes gehen dorthin zurück, wo sie waren.
                    m.ordner = set() if m.entwurf or m.gesendet else {EINGANG}
        # SuccessMessage bei [HCL], samt dem verlangten „Id“ neben „id“.
        return {"code": 200, "message": "Message properties updated", "id": ids[0] if ids else "", "Id": ids[0] if ids else ""}

    def deleteMimeMessage(self, wer, a, _):
        self.eine(wer, a)
        return self.updateMessageProperties(wer, {n: w for n, w in a.items() if n == "mailboxid"}, {"softDeleteOn": [a["unid"]]})

    def addRemoveToLabel(self, wer, a, was):
        f, i = self.fach(wer, a), a["labelid"]
        if i not in f.ordner:  # [HCL] „for PATCH Id of Label/Folder“
            raise Nein(404, "This is not the data you seek!")
        aus = {}
        for tat, wort, danach in (("add", "Add", "added"), ("remove", "Remove", "removed"), ("move", "Move", "moved"), ("copy", "Copy", "copied")):
            if tat not in was:
                continue
            einzeln = []
            for u in was[tat]:
                m = f.mails.get(u)
                if not m or m.weg:
                    # angenommen: Fehlt eine, steht das nur bei ihr, und die anderen gehen durch.
                    einzeln.append({"status": "Error", "statusCode": 404, "message": f"{tat} failed", "unid": u})
                    continue
                if tat == "remove":
                    m.ordner.discard(i)
                elif tat == "move":
                    # angenommen: „move“ nimmt die Mail aus allen anderen Ordnern, nicht nur aus dem Posteingang.
                    m.ordner = {i}
                else:
                    m.ordner.add(i)
                einzeln.append({"status": "OK", "statusCode": 200, "message": f"{tat} successful", "unid": u})
            gut = sum(e["status"] == "OK" for e in einzeln)
            # [Javadoc] AddRemoveToLabel zeigt add und remove. angenommen: move heißt entsprechend movedIds.
            aus |= {f"{wort} Status": f"Successful {tat} of {gut} documents to label {i}", f"{danach}Ids": einzeln}
        return aus

    def createLabel(self, wer, a, was):
        f, name, eltern = self.fach(wer, a), self.kaputt(was.get("DisplayName", "")).strip(), was.get("ParentId")
        if eltern and eltern not in f.ordner:
            raise Nein(404, "This is not the data you seek!")
        sicht = f"{f.ordner[eltern][0]}\\{name}" if eltern else name
        if not name or any(sicht.lower() == s.lower() for s, *_ in f.ordner.values()):
            raise Nein(400, "Folder already exists")  # [beobachtet] abgelehnt. angenommen: mit 400
        i = kennung()
        f.ordner[i] = (sicht, name, eltern)
        return {"FolderId": i, "View": sicht, "DocumentCount": 0, "DisplayName": name}  # [Javadoc]

    def eigener(self, wer, a):
        f = self.fach(wer, a)
        if a["labelid"] not in f.ordner:
            raise Nein(404, "This is not the data you seek!")
        if a["labelid"] in (EINGANG, JUNK):
            raise Nein(400, "System folder")  # angenommen
        return f, a["labelid"]

    def neu_haengen(self, f, i, name, eltern):
        """Der Name der Sicht enthält den ganzen Weg, also ändern sich auch die Unterordner."""
        f.ordner[i] = (f"{f.ordner[eltern][0]}\\{name}" if eltern else name, name, eltern)
        for k, (_, n, e) in list(f.ordner.items()):
            if e == i:
                self.neu_haengen(f, k, n, i)

    def updateLabel(self, wer, a, was):
        f, i = self.eigener(wer, a)
        self.neu_haengen(f, i, self.kaputt(was.get("labelRenameTo", "")), f.ordner[i][2])
        return {"status": "OK", "statusCode": 200, "message": "update complete", "unid": i}

    def moveLabel(self, wer, a, was):
        f, ziel = self.fach(wer, a), a["labelid"]
        if ziel != "($Root)" and ziel not in f.ordner:
            raise Nein(404, "This is not the data you seek!")
        for i in was.get("move", []):
            self.neu_haengen(f, i, f.ordner[i][1], None if ziel == "($Root)" else ziel)
        # [HCL] Beispiel zu PATCH /label/{labelid}
        return {"Move Status": f"Successful move of {len(was.get('move', []))} folders to label {ziel}",
                "movedFolderIds": [{"status": "OK", "statusCode": 200, "message": "move folder successful", "unid": i} for i in was.get("move", [])]}

    def deleteLabel(self, wer, a, _):
        f, i = self.eigener(wer, a)
        if any(e == i for *_, e in f.ordner.values()):
            raise Nein(400, "Folder has subfolders")  # angenommen
        drin = [m for m in f.mails.values() if i in m.ordner]
        weg = [m for m in drin if a["documentdeletion"] == "ALL" or a["documentdeletion"] == "LASTFOLDER" and m.ordner == {i}]
        for m in weg:
            m.weg, m.ordner = True, set()
        for m in drin:
            m.ordner.discard(i)  # [beobachtet] Bei NONE liegen sie danach in keinem Ordner mehr.
        del f.ordner[i]
        return {"deletedDocuments": len(weg), "status": "OK", "statusCode": 200, "message": "deletion complete", "unid": i}  # [Javadoc]

    # -- eine Anfrage

    def antworten(self, verb, ziel, kopf, inhalt):
        """Zurück: Status, Kopfzeilen, Inhalt."""
        s = self.stoerung
        teile = urllib.parse.urlsplit(ziel)
        pfad, frage = teile.path, dict(urllib.parse.parse_qsl(teile.query, keep_blank_values=True, strict_parsing=bool(teile.query)))
        self.gefragt.append((round(time.time(), 3), verb, pfad, teile.query))
        if s["weg"]:
            raise Abbruch
        if s["langsam"]:
            time.sleep(s["langsam"] / 1000)
        if s["api_aus"]:
            # angenommen: Ohne den Task restapi antwortet höchstens der Webserver von Domino, mit einer HTML-Seite.
            return 404, {"Content-Type": "text/html"}, b"<html><body><h1>Error 404</h1>HTTP Web Server: Couldn't find design note</body></html>"
        for was, code in (("ueberlastet", 503), ("gebremst", 429)):
            if s[was] > 0:
                s[was] -= 1
                raise Nein(code, "Not now, maybe tomorrow", {"Retry-After": "1"})  # angenommen, [HCL] nennt beide nicht
        teil, name, angaben, was = aufruf(self.teile, verb, pfad, frage, kopf.get("Content-Type", ""), inhalt)
        nach = 0
        with self.schloss:
            if name == "authLogin":
                aus = self.anmelden(was)
            else:
                wer, rechte = self.ausweis(kopf.get("Authorization"))
                if teil == "pim" and s["umleitung"]:
                    # [HCL] „If the mailbox is located on a different server, a 302 redirect reply gets issued.“
                    return 302, {"Location": "https://mail2.firma.example" + ziel}, b""
                if teil == "pim" and (s["mail_gesperrt"] or "MAIL" not in rechte):
                    raise Nein(403, "Nice try chap, ask before next time")
                if name == "query" and angaben["dataSource"] not in rechte:
                    raise Nein(403, "Nice try chap, ask before next time")
                if name == "getLabels":
                    nach = s["ordner_langsam"]
                elif name in ("getInbox", "getMessagesWithLabel", "getDrafts", "getSentList"):
                    nach = s["liste_langsam"]
                tun = getattr(self, name, None)
                if not tun:
                    raise Nein(501, f"{name} ist noch nicht nachgestellt")
                aus = tun(wer, angaben, was)
                if verb != "GET" or s["lesen_markiert"]:
                    self.sichern()
        # Erst lesen, dann warten: So kommt eine alte Liste nach einer neueren Änderung an.
        if nach:
            time.sleep(nach / 1000)
        status, aus = aus if isinstance(aus, tuple) else (200, aus)
        if isinstance(aus, bytes):
            if name == "getMimeMessage":
                # Beide Arten stehen bei [HCL]. angenommen: Accept wählt, und ohne kommt text/plain.
                if "text/base64" in kopf.get("Accept", ""):
                    return status, {"Content-Type": "text/base64"}, base64.b64encode(aus)
                return status, {"Content-Type": "text/plain"}, aus
            return status, {"Content-Type": "application/octet-stream"}, aus
        roh = json.dumps(aus, ensure_ascii=False).encode()
        if s["kaputt"] and teil == "pim":
            roh = roh[:len(roh) * 2 // 3]
        return status, {"Content-Type": "application/json"}, roh

    # -- Steuerung, nur für Tests

    def steuern(self, was):
        with self.schloss:
            for n, w in was.get("stoerung", {}).items():
                if n not in STOERUNGEN:
                    raise Nein(400, f"Störung {n} gibt es nicht")
                self.stoerung[n] = STOERUNGEN[n][0] if w is None else w
            if "passwort" in was:
                self.passwort |= {n: w or secrets.token_urlsafe(12) for n, w in was["passwort"].items()}
            if was.get("ablaufen"):
                self.ausweise.clear()
            for e in was.get("einwerfen", []):
                for _ in range(e.get("anzahl", 1)):
                    roh = e["mime"].encode() if "mime" in e else brief(e.get("von", "Jana Weber <jana@firma.example>"), e["an"], e.get("betreff", "Neu"), e.get("text", "Hallo"))
                    self.einwerfen(e["an"], roh)
            for wer, e, art in was.get("termine", []):
                i = kennung()
                self.faecher[wer].termine[i] = {"e": {"@type": "jsevent", "uid": i, "created": iso(jetzt()), "updated": iso(jetzt())} | e, "art": art, "ab": 0}
            if was.get("termine_neu"):  # Die Beispiele wieder rund um heute
                for f in self.faecher.values():
                    f.termine = {}
                    f.mails = {i: m for i, m in f.mails.items() if not m.felder}
                termine_fuellen(self)
            for wer, art, e, zu, tag in was.get("einladen", []):
                self.einladen(wer, art, e, zu, tag)
            # Als hätte jemand die Mail in Notes angefasst: Betreff, was geschehen soll, Wert.
            for wer, betreff, tat, wert in was.get("woanders", []):
                f = self.faecher[wer]
                m = next(m for m in f.mails.values() if str(lesen(m.roh)["subject"]) == betreff)
                if tat == "ordner":
                    m.ordner = {next(i for i, (s, *_) in f.ordner.items() if s == wert)}
                elif tat == "weg":
                    m.weg, m.ordner = True, set()
                else:
                    setattr(m, tat, wert)
            if was.get("vergessen"):
                self.gefragt, self.abgelehnt, self.fehler, self.antworten_an = [], {}, [], []
            if len(was) > 0:
                self.sichern()
            return {"gefragt": self.gefragt[-500:], "abgelehnt": sum(self.abgelehnt.values()),
                    "antworten": getattr(self, "antworten_an", []), "doppelt": sum(n > 1 for n in self.abgelehnt.values()), "fehler": self.fehler, "stoerung": self.stoerung,
                    "passwort": self.passwort, "faecher": {n: [{"betreff": str(lesen(m.roh)["subject"]), "an": m.an, "cc": m.cc, "bcc": m.bcc,
                    "ordner": [f.ordner[i][0] for i in m.ordner], "ungelesen": m.ungelesen, "fahne": m.fahne, "weg": m.weg, "entwurf": m.entwurf, "gesendet": m.gesendet}
                    for m in f.da()] for n, f in self.faecher.items()} if was.get("zeigen") else {}}


def adressen(kopfzeile):
    return [a for _, a in email.utils.getaddresses([str(kopfzeile or "")]) if a]


def brief(von, an, betreff, text, html=None, dateien=(), zeit=None, **mehr):
    x = email.message.EmailMessage(policy=email.policy.SMTP)
    x["From"], x["Subject"] = von, betreff
    x["To"] = an if "@" in an else f"{(LEUTE | GETEILT)[an]} <{adresse(an)}>"
    x["Date"] = email.utils.format_datetime(zeit or jetzt())
    x["Message-ID"] = f"<{secrets.token_hex(12)}@{FIRMA}>"
    for n, w in mehr.items():
        x[n.replace("_", "-")] = w
    x.set_content(text)
    if html:
        x.add_alternative(html, subtype="html")
        for name, art, daten, cid in dateien:
            if cid:
                x.get_payload()[1].add_related(daten, *art.split("/"), cid=f"<{cid}>", filename=name, disposition="inline")
    for name, art, daten, cid in dateien:
        if not cid:
            x.add_attachment(daten, *art.split("/"), filename=name)
    return bytes(x)


BILD = base64.b64decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==")


def fuellen(d):
    """Erfundene Mails, damit gleich etwas zu sehen ist."""
    nun = jetzt()
    vor = lambda **k: nun - datetime.timedelta(**k)
    p = d.faecher["pascal"]
    kunden, nord = kennung(), kennung()
    p.ordner |= {kunden: ("Kunden", "Kunden", None), nord: ("Kunden\\Nord", "Nord", kunden)}
    jana, tom, mia = (f"{LEUTE[n]} <{adresse(n)}>" for n in ("jana", "tom", "mia"))

    def dazu(von, betreff, text, ordner=EINGANG, ungelesen=False, an="pascal", zeit=None, **mehr):
        return d.faecher[an].dazu(Mail(brief(von, an, betreff, text, zeit=zeit, **mehr), zeit, [ordner], ungelesen=ungelesen))

    for i in range(130):
        dazu([jana, tom, mia][i % 3], f"Wochenbericht {130 - i}", f"Hallo Pascal,\n\nder Bericht Nummer {130 - i} ist fertig.\n\nGrüße", zeit=vor(days=3 + i, minutes=7 * i))
    dazu(jana, "Angebot für die Elbe-Werft", "Hallo Pascal,\n\nim Anhang das Angebot. Schaust du bis Freitag drüber?\n\nViele Grüße\nJana", ungelesen=True, zeit=vor(minutes=12),
         dateien=[("Angebot Elbe-Werft.pdf", "application/pdf", b"%PDF-1.4\n% nachgestellt\n%%EOF\n", None), ("Maße und Preise.txt", "text/plain", "Länge 12 m, Preis 3.400 €\n".encode(), None)])
    dazu(tom, "Umbau in der Küche ☕", "Moin,\n\nab Montag ist die Küche zu. Kaffee gibt es solange im 2. Stock.\n\nTom", ungelesen=True, zeit=vor(minutes=48),
         html="<p>Moin,</p><p>ab <b>Montag</b> ist die Küche zu. Kaffee gibt es solange im 2.&nbsp;Stock.</p><p>Tom</p><p><img src=\"cid:logo@firma.example\" width=\"40\" height=\"40\"></p>",
         dateien=[("logo.png", "image/png", BILD, "logo@firma.example")])
    dazu(mia, "Größe der Übergabe-Mappe", "Hej Pascal,\n\npasst A4 oder lieber A5?\n\nMia", ungelesen=True, zeit=vor(hours=3), Importance="high")
    dazu(tom, "Schlüssel fürs Lager", "Liegt am Empfang.", zeit=vor(hours=7))
    dazu(jana, "Protokoll vom Dienstag", "Ich habe das Protokoll abgelegt. Fehlt etwas, sag Bescheid.", zeit=vor(days=1, hours=2))
    dazu("Newsletter <news@anbieter.example>", "Rabatt nur heute", "Jetzt zugreifen!", ordner=JUNK, ungelesen=True, zeit=vor(days=1))
    dazu(mia, "Rahmenvertrag 2027", "Der Entwurf vom Kunden, bitte lesen.", ordner=kunden, zeit=vor(days=2))
    dazu(jana, "Termin in Kiel", "Die Nordlichter hätten gern einen Termin in Kiel.", ordner=nord, ungelesen=True, zeit=vor(days=5))
    g = p.dazu(Mail(brief(f"Pascal Beispiel <{adresse('pascal')}>", "tom", "Schlüssel?", "Wo liegt der Schlüssel fürs Lager?", zeit=vor(hours=8)), vor(hours=8), gesendet=True))
    g.an = [adresse("tom")]
    e = p.dazu(Mail(brief(f"Pascal Beispiel <{adresse('pascal')}>", "mia", "Mappe, Antwort offen", "A4 passt besser, weil", zeit=vor(hours=1)), vor(hours=1), entwurf=True))
    e.an, e.bcc = [adresse("mia")], [adresse("tom")]
    termine_fuellen(d)
    dazu(tom, "Drucker im Lager", "Der Drucker im Lager klemmt.", an="support", ungelesen=True, zeit=vor(hours=2))


OSTEN = "Z=5$DO=1$DL=3 2 1 11 1 1$ZX=40$ZN=Eastern"  # [HCL] wörtlich


def runde(**leute):
    """Wer dabei ist: name="chair" leitet, sonst steht da die Antwort."""
    return {hashlib.md5(n.encode()).hexdigest(): {"@type": "Participant", "email": adresse(n), "participationStatus": "accepted" if w == "chair" else w,
            "roles": {"chair": True, "owner": True} if w == "chair" else {"attendee": True}} for n, w in leute.items()}


def termine_fuellen(d):
    heute = datetime.datetime.now().replace(hour=0, minute=0, second=0, microsecond=0)
    montag = heute - datetime.timedelta(days=heute.weekday())
    p = d.faecher["pascal"]

    def termin(titel, tag, stunde, laenge="PT1H", ort="", zone="Europe/Berlin", art="0", **mehr):
        i, z = kennung(), heute + datetime.timedelta(days=tag, hours=stunde)
        e = {"@type": "jsevent", "uid": i, "title": titel, "start": z.isoformat(), "duration": laenge, "timeZone": zone, "privacy": "public",
             "description": "", "created": iso(jetzt()), "updated": iso(jetzt())} | mehr
        if ort:
            e["locations"] = {"o1": {"@type": "Location", "name": ort}}
        return i, {"e": e, "art": art, "ab": 0}

    p.termine |= dict([
        termin("Werkstattrunde", 0, 9, ort="Halle 1"),
        termin("Telefonat mit New York", 1, 10, zone=OSTEN, art="3", participants=runde(jana="chair", pascal="accepted")),
        termin("Abstimmung mit Manila", 1, 15, zone="Asia/Manila", art="3", participants=runde(pascal="chair", tom="accepted", mia="needs-action")),
        # angenommen: Ganze Tage tragen showWithoutTime wie in RFC 8984.
        termin("Betriebsferien", 3, 0, "P2D", art="2", showWithoutTime=True),
        termin("Abnahme Halle 3", 2, 14, art="3", participants=runde(tom="chair", pascal="accepted")),
        termin("Kaffee mit Mia", 0, 15, art="3", participants=runde(mia="chair", pascal="accepted")),
    ])
    # angenommen: Serien stehen im Termin wie in RFC 8984. [HCL] zeigt keine.
    i, t = termin("Morgenrunde", (montag - heute).days - 14, 8, "PT15M", art="3", participants=runde(jana="chair", pascal="accepted"),
                  recurrenceRules=[{"@type": "RecurrenceRule", "frequency": "weekly", "interval": 1, "byDay": [{"day": "mo"}, {"day": "we"}]}])
    p.termine[i] = t
    neu = lambda titel, tag, stunde, **mehr: termin(titel, tag, stunde, art="3", **mehr)[1]["e"]
    d.einladen("pascal", "I", neu("Probefahrt", 2, 11, ort="Anleger 4", participants=runde(jana="chair", pascal="needs-action", tom="accepted")), zeit=jetzt() - 9 * STUNDE)
    d.einladen("pascal", "U", neu("Abnahme Halle 3", 2, 16, participants=runde(tom="chair", pascal="needs-action")), "Abnahme Halle 3", zeit=jetzt() - 10 * STUNDE)
    d.einladen("pascal", "C", neu("Kaffee mit Mia", 0, 15, participants=runde(mia="chair", pascal="accepted")), "Kaffee mit Mia", zeit=jetzt() - 11 * STUNDE)


# ---- Der Webserver

class Tuer(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    domino: Domino = None

    def log_message(self, *_):
        pass  # In Anfragen stehen Passwörter und Mails.

    def alles(self):
        inhalt = self.rfile.read(int(self.headers.get("Content-Length") or 0))
        d = self.domino
        if self.path == "/steuer":
            # Nur wer zugang.json lesen kann, kennt das Wort.
            if not secrets.compare_digest(self.headers.get("X-Steuer", ""), d.steuer):
                return self.hinaus(403, {}, b"")
            was = json.loads(inhalt or b"{}")
            try:
                self.hinaus(200, {"Content-Type": "application/json"}, json.dumps(d.steuern(was)).encode())
            except Nein as n:
                self.hinaus(n.status, {}, n.satz.encode())
            if was.get("aus"):
                threading.Thread(target=self.server.shutdown, daemon=True).start()
            return
        try:
            self.hinaus(*d.antworten(self.command, self.path, self.headers, inhalt))
        except Nein as n:
            if n.status in (400, 405, 415):
                # Das darf die App nie auslösen. Der Test sieht hier nach.
                d.fehler.append(f"{self.command} {self.path.split('?')[0]}: {n.satz}")
            self.hinaus(n.status, {"Content-Type": "application/json"} | n.kopf, json.dumps({"status": n.status, "message": n.satz}).encode())
        except Abbruch:
            self.close_connection = True
            try:
                self.connection.shutdown(socket.SHUT_RDWR)
            except OSError:
                pass

    def hinaus(self, status, kopf, inhalt):
        self.send_response(status)
        for n, w in kopf.items():
            self.send_header(n, w)
        self.send_header("Content-Length", str(len(inhalt)))
        self.end_headers()
        self.wfile.write(inhalt)

    do_GET = do_POST = do_PUT = do_PATCH = do_DELETE = alles


class Webserver(http.server.ThreadingHTTPServer):
    daemon_threads = True
    # Unter Windows hieße das sonst: Ein zweites Programm darf denselben Anschluss mitbenutzen.
    allow_reuse_address = False

    def handle_error(self, *_):
        pass  # Die App darf jederzeit auflegen.


def oeffnen(domino, port=0):
    """Nur auf 127.0.0.1, von anderen Rechnern ist er nicht zu erreichen."""
    return Webserver(("127.0.0.1", port), type("Diese", (Tuer,), {"domino": domino}))


# ---- Starten und Beenden

def steuern(was, zugang=None):
    z = zugang or json.loads((ORT / "zugang.json").read_text("utf-8"))
    r = urllib.request.Request(z["url"] + "/steuer", json.dumps(was).encode(), {"X-Steuer": z["steuer"]})
    return json.loads(urllib.request.urlopen(r, timeout=20).read())


def beenden():
    """Bittet den eigenen Server aufzuhören. Andere Programme fasst das nie an."""
    try:
        steuern({"aus": True})
        time.sleep(0.5)
        return True
    except (OSError, ValueError):
        return False


def laufen(port):
    d = Domino(beschreibung(ORT), ORT)
    if (ORT / "stand.json").exists():
        d.laden()
    else:
        fuellen(d)
        d.sichern()
    s = oeffnen(d, port)
    (ORT / "zugang.json").write_text(json.dumps({"url": f"http://127.0.0.1:{s.server_port}", "passwort": d.passwort, "steuer": d.steuer,
                                                 "leute": [adresse(n) for n in LEUTE]}), "utf-8")
    s.serve_forever()


def main():
    w = sys.argv[1:]
    if "--angenommen" in w:
        zeilen = pathlib.Path(__file__).read_text("utf-8").splitlines()
        n = 0
        for i, z in enumerate(zeilen, 1):
            if (m := re.search(r"#.*?\b(angenommen\b.*)", z)) and "zeilen" not in z:
                n += 1
                print(f"{n:3}. Zeile {i}: {m[1].strip()}")
        return
    if "--laufen" in w:
        return laufen(int(w[w.index("--laufen") + 1]))
    if "--stoerung" in w:
        rest = w[w.index("--stoerung") + 1:]
        if not rest:
            jetzt_ = steuern({})["stoerung"]
            for n, (_, was) in STOERUNGEN.items():
                print(f"{n:16} {jetzt_[n]!s:10} {was}")
            return
        n, _, wert = rest[0].partition("=")
        try:
            wert = json.loads(wert) if wert else None
        except ValueError:
            pass
        steuern({"stoerung": {n: wert}})
        return print(f"{n}: {'wie vorher' if wert is None else wert}")
    if "--stand" in w:
        s = steuern({})
        print(f"Anfragen: {len(s['gefragt'])}, abgelehnte Passwörter: {s['abgelehnt']}, davon mehrfach: {s['doppelt']}")
        return print("Verstöße gegen die Beschreibung:", *(s["fehler"] or ["keine"]), sep="\n  ")
    lief = beenden()
    if "--aus" in w:
        return print("Beendet." if lief else "Lief nicht.")
    ORT.mkdir(parents=True, exist_ok=True)
    if "--neu" in w:
        for n in ("stand.json", "zugang.json"):
            (ORT / n).unlink(missing_ok=True)
    beschreibung(ORT)
    alt = (ORT / "zugang.json").stat().st_mtime_ns if (ORT / "zugang.json").exists() else 0
    with open(ORT / "protokoll.txt", "w", encoding="utf-8") as log:
        subprocess.Popen([sys.executable, __file__, "--laufen", str(PORT)], stdin=subprocess.DEVNULL, stdout=log, stderr=log,
                         creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0) | getattr(subprocess, "CREATE_NEW_PROCESS_GROUP", 0))
    for _ in range(80):
        time.sleep(0.1)
        try:
            if (ORT / "zugang.json").stat().st_mtime_ns != alt:
                steuern({})
                break
        except (OSError, ValueError):
            pass
    else:
        sys.exit(f"Der Server startet nicht, siehe {ORT / 'protokoll.txt'}")
    print(f"Läuft auf http://127.0.0.1:{PORT}, Zugänge in {ORT / 'zugang.json'}. Nachgestellt, kein echter Domino.")


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8")
    main()
