"""Prüft den nachgestellten Domino selbst. Ohne HCLs Beschreibung geht es nicht, die holt `python werkzeug/dominoserver.py`.

    python werkzeug/dominoserver_test.py
"""
import base64, json, sys, time, unittest, urllib.error, urllib.parse, urllib.request, http.client, threading

import dominoserver as ds

TEILE = ds.beschreibung(ds.ORT, holen=False)
PIM, BASIS = "/api/pim-v1", "/api/v1"


@unittest.skipUnless(TEILE, "HCLs Beschreibung fehlt, einmal python werkzeug/dominoserver.py starten")
class Test(unittest.TestCase):
    def setUp(self):
        self.d = ds.Domino(TEILE)
        ds.fuellen(self.d)
        self.d.stoerung["zustellen"] = 0
        self.s = ds.oeffnen(self.d)
        threading.Thread(target=self.s.serve_forever, kwargs={"poll_interval": 0.02}, daemon=True).start()
        self.ausweis = {}

    def tearDown(self):
        self.s.shutdown()
        self.s.server_close()

    def ruf(self, verb, pfad, inhalt=None, wer="pascal", art="application/json", kopf=None):
        k = dict(kopf or {})
        if wer:
            k["Authorization"] = "Bearer " + self.anmelden(wer)
        if inhalt is not None:
            k["Content-Type"] = art
            inhalt = inhalt if isinstance(inhalt, bytes) else json.dumps(inhalt).encode()
        v = http.client.HTTPConnection("127.0.0.1", self.s.server_port, timeout=10)
        v.request(verb, pfad, inhalt, k)
        a = v.getresponse()
        roh = a.read()
        v.close()
        return a.status, json.loads(roh) if "json" in (a.headers["Content-Type"] or "") else roh

    def anmelden(self, wer, wort=None, scope="MAIL"):
        if wort is None and wer in self.ausweis:
            return self.ausweis[wer]
        s, a = self.ruf("POST", BASIS + "/auth", {"username": wer, "password": wort or self.d.passwort[wer], "scope": scope}, wer=None)
        self.letzte = s, a
        if s == 200:
            self.ausweis[wer] = a["bearer"]
        return a.get("bearer", "")

    def eingang(self, wer="pascal", mehr=""):
        return self.ruf("GET", f"{PIM}/inbox?column=$70&direction=des&unread=true{mehr}", wer=wer)[1]

    def test_anmelden(self):
        self.anmelden("pascal")
        s, a = self.letzte
        self.assertEqual(s, 200)
        self.assertIsNone(ds.passt(TEILE["basis"], {"$ref": "#/components/schemas/AuthResult"}, a))
        for name in ("Pascal Beispiel", "pascal@firma.example"):
            self.assertEqual(self.ruf("POST", BASIS + "/auth", {"username": name, "password": self.d.passwort["pascal"]}, wer=None)[0], 200)
        s, a = self.ruf("GET", BASIS + "/userinfo")
        self.assertEqual((s, a["email"]), (200, "pascal@firma.example"))
        self.assertIsNone(ds.passt(TEILE["basis"], {"$ref": "#/components/schemas/UserInfo"}, a))
        self.assertEqual(self.ruf("GET", PIM + "/inbox", wer=None)[0], 401)

    def test_falsches_passwort_wird_gezaehlt(self):
        self.anmelden("pascal", "falsch")
        self.assertEqual(self.letzte, (401, {"status": 401, "message": "Invalid credentials or account locked"}))
        self.assertEqual(self.d.steuern({})["doppelt"], 0)
        self.anmelden("pascal", "anders")
        self.assertEqual(self.d.steuern({})["doppelt"], 0)
        self.anmelden("pascal", "falsch")
        a = self.d.steuern({})
        self.assertEqual((a["abgelehnt"], a["doppelt"]), (3, 1))

    def test_liste_wie_beobachtet(self):
        def betreffs(frage):
            return [z["$73"] for z in self.ruf("GET", f"{PIM}/inbox{frage}")[1]]
        alle = betreffs("?count=10000")
        self.assertEqual(len(alle), 138)
        self.assertEqual(betreffs("?direction=des"), alle, "direction ohne column wirkt nicht")
        self.assertEqual(betreffs("?column=$70&direction=des&count=50&skip=50"), alle[::-1][50:100])
        self.assertEqual(self.ruf("GET", f"{PIM}/inbox?column=$73&direction=des")[0], 400)
        self.assertNotIn("@unread", self.ruf("GET", f"{PIM}/inbox")[1][0])
        self.assertEqual([z["@unread"] for z in self.eingang()[:4]], [True, True, True, False])

    def test_spalten_wie_im_javadoc(self):
        self.assertLessEqual({"$66", "$60", "$55"}, set(self.ruf("GET", f"{PIM}/drafts")[1][0]))
        self.assertLessEqual({"$82", "$65", "$62"}, set(self.ruf("GET", f"{PIM}/messages/($Sent)")[1][0]))
        self.ruf("PATCH", f"{PIM}/messages", {"softDeleteOn": [self.eingang()[0]["@unid"]]})
        self.assertLessEqual({"$102", "$74", "$68"}, set(self.ruf("GET", f"{PIM}/messages/($SoftDeletions)")[1][0]))

    def test_falsche_fragen(self):
        for verb, pfad, inhalt, soll in [
            ("GET", "/inbox?anzahl=5", None, 400), ("GET", "/inbox?count=viele", None, 400), ("GET", "/inbox?column=$70&direction=desc", None, 400),
            ("GET", "/gibtesnicht", None, 404), ("DELETE", "/inbox", None, 405), ("PATCH", "/messages", {"readOn": ["x"]}, 400),
            ("PATCH", "/messages", {"unreadOn": "x"}, 400), ("POST", "/message", {"to": ["a@firma.example"], "from": "x"}, 400), ("DELETE", "/label/X", None, 400),
        ]:
            self.assertEqual(self.ruf(verb, PIM + pfad, inhalt)[0], soll, f"{verb} {pfad}")
        self.assertEqual(self.ruf("POST", PIM + "/mime", b"x", art="text/plain")[0], 415)
        self.assertGreaterEqual(len(self.d.fehler), 7)

    def test_lesen_und_anhang(self):
        z = next(z for z in self.eingang() if z["$73"].startswith("Angebot"))
        s, roh = self.ruf("GET", f"{PIM}/message/{z['@unid']}/mime", kopf={"Accept": "text/base64"})
        self.assertEqual(s, 200)
        x = ds.lesen(base64.b64decode(roh, validate=True))
        self.assertEqual([t.get_filename() for t in x.iter_attachments()], ["Angebot Elbe-Werft.pdf", "Maße und Preise.txt"])
        self.assertTrue(self.ruf("GET", f"{PIM}/message/{z['@unid']}/mime")[1].startswith(b"From:"))
        self.assertEqual(self.ruf("GET", f"{PIM}/attachments/{z['@unid']}/{urllib.parse.quote('Maße und Preise.txt')}")[1].decode(), "Länge 12 m, Preis 3.400 €\n")
        self.assertTrue(self.eingang()[0]["@unread"], "Lesen allein ändert nichts")
        a = self.ruf("GET", f"{PIM}/message/{z['@unid']}")[1]
        self.assertEqual((a["@meta"]["unid"], a["subject"]), (z["@unid"], "Angebot für die Elbe-Werft"))
        self.assertEqual(self.ruf("GET", f"{PIM}/message/0000/mime")[0], 404)

    def test_schreiben_kommt_an(self):
        e = {"from": "pascal@firma.example", "to": ["jana@firma.example"], "bccto": ["tom@firma.example"], "subject": "Grüße",
             "body": {"message": base64.b64encode(b"x").decode(), "content-type": "text/plain", "encoding": "Base64"}}
        s, a = self.ruf("POST", f"{PIM}/message", e)
        self.assertEqual((s, a["subject"]), (201, "GrÃ¼Ã\x9fe"), "Umlaute im JSON gehen kaputt")
        u = a["@meta"]["unid"]
        self.assertEqual(self.ruf("PUT", f"{PIM}/message/{u}", {"to": ["mia@firma.example"]})[0], 500)
        roh = ds.brief("Pascal Beispiel <pascal@firma.example>", "jana", "Grüße aus Kiel", "Schöne Grüße")
        self.assertEqual(self.ruf("PUT", f"{PIM}/message/{u}/mime?send=true", base64.b64encode(roh), art="text/base64")[0], 200)
        for wer in ("jana", "tom"):
            self.assertEqual([(z["$73"], z["@unread"]) for z in self.eingang(wer)][:1], [("Grüße aus Kiel", True)])
        self.assertEqual(self.ruf("GET", f"{PIM}/messages/($Sent)")[1][-1]["$65"], "Grüße aus Kiel")
        self.assertEqual(len(self.ruf("GET", f"{PIM}/drafts")[1]), 1, "aus dem Entwurf wurde die gesendete Mail")
        self.assertEqual(self.ruf("PUT", f"{PIM}/message/{u}/mime?send=true", base64.b64encode(roh), art="text/base64")[0], 400)
        self.assertEqual(self.d.steuern({})["fehler"], [f"PUT {PIM}/message/{u}/mime: Not a draft"])

    def test_nach_draussen_geht_nichts(self):
        roh = base64.b64encode(ds.brief("pascal@firma.example", "wer@anderswo.example", "Hinaus", "x"))
        self.ruf("POST", f"{PIM}/mime?send=true", roh, art="text/base64")
        self.assertIn("DELIVERY FAILURE", self.eingang()[0]["$73"])

    def test_aendern_und_verschieben(self):
        a, b, c = (z["@unid"] for z in self.eingang()[:3])
        self.assertEqual(self.ruf("PATCH", f"{PIM}/messages", {"unreadOff": [a], "quickFlagOn": [b], "softDeleteOn": [c]})[0], 200)
        self.assertFalse(self.eingang()[0]["@unread"])
        self.assertIn("FollowUpStatus", self.ruf("GET", f"{PIM}/message/{b}")[1])
        self.assertEqual(self.ruf("PATCH", f"{PIM}/messages", {"unreadOn": [a, "0" * 32]})[0], 404)
        self.assertFalse(self.eingang()[0]["@unread"], "alles oder nichts")
        self.ruf("PATCH", f"{PIM}/messages", {"softDeleteOff": [c]})
        self.assertIn(c, [z["@unid"] for z in self.eingang()])
        ordner = {o["View"]: o for o in self.ruf("GET", f"{PIM}/labels?includeUnreadCount=true")[1]}
        self.assertEqual(ordner["Kunden\\Nord"]["ParentId"], ordner["Kunden"]["FolderId"])
        nord = ordner["Kunden\\Nord"]["FolderId"]
        r = self.ruf("PATCH", f"{PIM}/messages/{nord}", {"move": [a, "0" * 32]})[1]
        self.assertEqual([e["statusCode"] for e in r["movedIds"]], [200, 404])
        self.assertNotIn(a, [z["@unid"] for z in self.eingang()])
        self.assertIn(a, [z["@unid"] for z in self.ruf("GET", f"{PIM}/messages/{nord}")[1]])
        self.ruf("PATCH", f"{PIM}/messages/{ds.EINGANG}", {"move": [a]})
        self.assertIn(a, [z["@unid"] for z in self.eingang()])

    def test_ordner(self):
        neu = self.ruf("POST", f"{PIM}/label", {"DisplayName": "Projekte"})[1]["FolderId"]
        self.assertEqual(self.ruf("POST", f"{PIM}/label", {"DisplayName": "projekte"})[0], 400)
        kind = self.ruf("POST", f"{PIM}/label", {"DisplayName": "A", "ParentId": neu})[1]
        self.assertEqual(kind["View"], "Projekte\\A")
        self.ruf("PUT", f"{PIM}/label/{neu}", {"labelRenameTo": "Vorhaben"})
        self.assertEqual(self.d.faecher["pascal"].ordner[kind["FolderId"]][0], "Vorhaben\\A")
        self.assertEqual(self.ruf("DELETE", f"{PIM}/label/{neu}?documentdeletion=NONE")[0], 400)
        self.ruf("PATCH", f"{PIM}/label/($Root)", {"move": [kind["FolderId"]]})
        self.assertEqual(self.ruf("DELETE", f"{PIM}/label/{neu}?documentdeletion=NONE")[0], 200)
        self.assertEqual(self.ruf("DELETE", f"{PIM}/label/{ds.EINGANG}?documentdeletion=ALL")[0], 400)

    def test_geteiltes_postfach(self):
        self.assertEqual([z["$73"] for z in self.eingang(mehr="&mailboxid=support@firma.example")], ["Drucker im Lager"])
        self.assertEqual(self.ruf("GET", f"{PIM}/inbox?mailboxid=support", wer="jana")[0], 403)
        self.assertEqual(self.ruf("GET", f"{PIM}/inbox?mailboxid=jana")[0], 403)

    def test_adressbuch(self):
        def fragen(name):
            self.ausweis.clear()
            self.anmelden("pascal", self.d.passwort["pascal"], scope=name)
            return self.letzte[0], self.ruf("POST", f"{BASIS}/query?dataSource={name}&action=execute", {"query": "Form = 'Person'"})
        self.assertEqual(len(fragen("directory")[1][1]), 4)
        self.assertEqual(fragen("dominodirectory")[0], 403)
        self.d.steuern({"stoerung": {"adressbuch": "dominodirectory"}})
        self.assertEqual((fragen("dominodirectory")[0], fragen("directory")[0]), (200, 403))
        self.d.steuern({"stoerung": {"adressbuch": "aus"}})
        self.assertEqual({fragen("dominodirectory")[0], fragen("directory")[0]}, {403})
        self.ausweis.clear()
        self.assertEqual(self.ruf("POST", f"{BASIS}/query?dataSource=directory", {"query": "x"})[0], 400, "action ist Pflicht")

    def test_adressbuch_beim_tippen(self):
        self.d.stoerung["viele_leute"] = 30
        a = self.anmelden("pascal", self.d.passwort["pascal"], "directory")
        frage = {"query": "Form = 'Person' and ((LastName >= ?ab and LastName < ?bis))", "variables": {"ab": "Muster0001", "bis": "Muster0002"}}
        s, l = self.ruf("POST", BASIS + "/query?dataSource=directory&action=execute&count=5", frage, wer=None, kopf={"Authorization": "Bearer " + a})
        self.assertEqual((s, [p["LastName"] for p in l]), (200, [f"Muster0001{i}" for i in range(5)]))

    def test_suche(self):
        frage = {"query": "nordlicht*", "type": "FT", "count": 5, "skip": 0}
        self.assertEqual(self.ruf("POST", PIM + "/search", frage)[0], 500)
        self.d.stoerung["volltext"] = True
        s, a = self.ruf("POST", PIM + "/search", frage)
        self.assertEqual((s, a["count"], a["result"][0]["subject"]), (200, 1, "Termin in Kiel"))
        self.assertEqual(self.ruf("POST", PIM + "/search", frage | {"query": '[Subject] CONTAINS "gibt es nicht"'})[1]["count"], 0)

    def test_kalender(self):
        K = PIM + "/calendar/default"
        s, l = self.ruf("GET", K + "?startdate=2020-01-01&enddate=2040-01-01")
        namen = {t["title"]: t for t in l}
        self.assertNotIn("Morgenrunde", namen, "Serien fehlen in der Liste")
        self.assertNotIn("Probefahrt", namen, "Einladungen auch")
        echt = self.ruf("GET", f"{K}/{namen['Werkstattrunde']['uid']}")[1]
        self.assertTrue(echt["start"].endswith("T09:00:00"))
        self.assertNotEqual(echt["start"], namen["Werkstattrunde"]["start"], "Die Liste nennt die falsche Zeit")
        neu = {"@type": "jsevent", "title": "Neu", "start": "2026-07-01T08:00:00", "duration": "PT1H", "timeZone": "Etc/UTC"}
        s, a = self.ruf("POST", K + "?send=false", neu)
        self.assertEqual((s, a["start"]), (200, "2026-07-01T08:00:00"))
        self.assertEqual(self.ruf("POST", K + "?send=false", neu | {"timeZone": "Europe/Berlin"})[1]["start"], "2026-07-01T09:00:00")
        self.assertNotIn("Neu", [t["title"] for t in self.ruf("GET", K)[1]], "Neues steht erst später in der Liste")
        self.assertEqual(self.ruf("DELETE", f"{K}/{a['uid']}")[0], 200)
        self.assertEqual(self.ruf("GET", f"{K}/{a['uid']}")[0], 404)

    def test_einladung(self):
        frage = {"query": "Form in ('Appointment', 'Notice') and CalendarDateTime >= @dt('2020-01-01T00:00:00Z')", "type": "DQL"}
        doks = {(d["subject"], d.get("NoticeType")): d for d in self.ruf("POST", PIM + "/search", frage)[1]["result"]}
        self.assertGreater(len(doks["Morgenrunde", None]["StartDateTime"]), 10)
        i = doks["Probefahrt", "I"]["@meta"]["unid"]
        self.assertEqual(self.ruf("GET", f"{PIM}/calendar/default/{i}")[0], 404)
        self.assertEqual(self.ruf("POST", f"{PIM}/calendarresponse/default/{i}", {"participantAction": "accepted"})[0], 200)
        self.assertEqual(self.ruf("GET", f"{PIM}/calendar/default/{i}")[0], 200)
        self.assertEqual(self.ruf("GET", f"{PIM}/message/{i}")[1]["NoticeType"], "A")

    def test_zeitzonen(self):
        von = lambda t, zone: ds.iso(ds.zeiten({"start": t, "timeZone": zone, "duration": "PT1H"})[0][0])
        self.assertEqual(von("2026-03-28T10:00:00", "Europe/Berlin"), "2026-03-28T09:00:00Z")
        self.assertEqual(von("2026-03-29T10:00:00", "Europe/Berlin"), "2026-03-29T08:00:00Z")
        self.assertEqual(von("2026-10-25T10:00:00", "Europe/Berlin"), "2026-10-25T09:00:00Z")
        self.assertEqual(von("2026-03-08T09:00:00", ds.OSTEN), "2026-03-08T13:00:00Z")
        self.assertEqual(von("2026-11-01T09:00:00", ds.OSTEN), "2026-11-01T14:00:00Z")
        self.assertEqual(von("2021-10-13T10:30:00", "Asia/Manila"), "2021-10-13T02:30:00Z")

    def test_stoerungen(self):
        def mit(n, w, soll):
            self.d.steuern({"stoerung": {n: w}})
            try:
                soll()
            finally:
                self.d.steuern({"stoerung": {n: None}})
        self.anmelden("pascal")
        status = lambda: self.ruf("GET", f"{PIM}/inbox")[0]
        mit("api_aus", True, lambda: self.assertEqual(status(), 404))
        mit("mail_gesperrt", True, lambda: self.assertEqual(status(), 403))
        mit("umleitung", True, lambda: self.assertEqual(status(), 302))
        mit("ueberlastet", 1, lambda: self.assertEqual([status(), status()], [503, 200]))
        mit("gebremst", 1, lambda: self.assertEqual([status(), status()], [429, 200]))
        with self.assertRaises((http.client.HTTPException, OSError)):
            mit("weg", True, status)
        with self.assertRaises(ValueError):
            mit("kaputt", True, status)

        def langsam():
            los = time.time()
            status()
            self.assertGreater(time.time() - los, 0.2)
        mit("langsam", 250, langsam)
        mit("andere_spalten", True, lambda: self.assertIn("$203", self.eingang()[0]))
        mit("lesen_markiert", True, lambda: self.ruf("GET", f"{PIM}/message/{self.eingang()[0]['@unid']}/mime"))
        self.assertFalse(self.eingang()[0]["@unread"])
        self.d.steuern({"ablaufen": True})
        self.assertEqual(status(), 401)
        self.ausweis.clear()
        alt = self.d.passwort["pascal"]
        self.d.steuern({"passwort": {"pascal": None}})
        self.anmelden("pascal", alt)
        self.assertEqual(self.letzte[0], 401)

    def test_verbindung_weg_beim_senden(self):
        def senden():
            e = {"from": "pascal@firma.example", "to": ["mia@firma.example"], "body": {"message": "", "content-type": "text/plain"}}
            u = self.ruf("POST", f"{PIM}/message", e)[1]["@meta"]["unid"]
            roh = base64.b64encode(ds.brief("pascal@firma.example", "mia", "Weg", "x"))
            with self.assertRaises((http.client.HTTPException, OSError)):
                self.ruf("PUT", f"{PIM}/message/{u}/mime?send=true", roh, art="text/base64")
            return len(self.eingang("mia"))
        self.d.steuern({"stoerung": {"weg_vor_senden": True}})
        self.assertEqual(senden(), 0)
        self.d.steuern({"stoerung": {"weg_vor_senden": None, "weg_nach_senden": True}})
        self.assertEqual(senden(), 1)

    def test_steuerung_nur_mit_wort(self):
        self.assertEqual(self.ruf("POST", "/steuer", {}, wer=None)[0], 403)
        z = {"url": f"http://127.0.0.1:{self.s.server_port}", "steuer": self.d.steuer}
        self.assertEqual(ds.steuern({"einwerfen": [{"an": "mia", "anzahl": 60}]}, z)["abgelehnt"], 0)
        self.assertEqual(len(self.eingang("mia")), 60)
        self.assertEqual(self.s.server_address[0], "127.0.0.1")

    def test_behaelt_was_sich_aendert(self):
        import pathlib, tempfile
        with tempfile.TemporaryDirectory() as t:
            self.d.ort = pathlib.Path(t)
            u = self.eingang()[0]["@unid"]
            self.ruf("PATCH", f"{PIM}/messages", {"unreadOff": [u]})
            neu = ds.Domino(TEILE, pathlib.Path(t))
            neu.laden()
            self.assertFalse(neu.faecher["pascal"].mails[u].ungelesen)
            self.assertEqual(neu.passwort, self.d.passwort)
            self.d.ort = None


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8")
    unittest.main()
