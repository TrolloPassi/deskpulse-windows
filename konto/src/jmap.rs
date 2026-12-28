//! JMAP, der offene Standard: Mails nach RFC 8621, Personen und Räume nach RFC 9670.
//! Der Teil für Kalender ist noch ein Entwurf und kann sich bis zum Ende ändern.
//! Regeln und Abwesenheit laufen als Sieve auf dem Server, Aufgaben liegen über CalDAV im Kalender.

pub(crate) mod dav;
mod kalender;
mod regeln;
mod sachen;
pub(crate) mod schreiben;

use crate::{
    Abwesend, Aufgabe, AufgabeTat, Ausgang, Brief, Eintrag, Erg, Fehler, Geteilt, Kontakt, KontaktTat, Kopf, Meldung, Ordner,
    Person, Raum, Regeln, Server, Spanne, Stueck, Treffer, Wache, baum,
    ews::{BILDER, Horcht, bildart, wachen},
    netz::{Adresse, Anmeldung, Frage, Leitung, Schnitt, WinHttp},
    termin::{Details, Tun},
    tresor::Zugang,
    verzeichnis::Ich,
    zeit::{Zeit, Zone, heute, lokal},
};
use base64::prelude::*;
use deskpulse_kern::{
    datum::Datum,
    frei::Zeitraum,
    html,
    mail::{Anhang, Art, Fahne, Filter, Inhalt, Reihe, Sortierung, Tat, Wer},
    schutz, suche,
};
use deskpulse_kern::{t, tf};
use serde_json::{Map, Value, json};

const KERN: &str = "urn:ietf:params:jmap:core";
const MAIL: &str = "urn:ietf:params:jmap:mail";
const TEILEN: &str = "urn:ietf:params:jmap:mail:share";
const SENDEN: &str = "urn:ietf:params:jmap:submission";
const KALENDER: &str = "urn:ietf:params:jmap:calendars";
const LESBAR: &str = "urn:ietf:params:jmap:calendars:parse";
const PERSONEN: &str = "urn:ietf:params:jmap:principals";
const FREI: &str = "urn:ietf:params:jmap:principals:availability";
const KONTAKTE: &str = "urn:ietf:params:jmap:contacts";
const SIEVE: &str = "urn:ietf:params:jmap:sieve";
const WEG: &str = "urn:ietf:params:jmap:vacationresponse";

/// Methoden, die nur lesen. In JMAP ändert alles andere, zum Beispiel `Email/set`.
fn liest(methode: &str) -> bool {
    matches!(methode.split_once('/'), Some((_, "get" | "query" | "getAvailability" | "parse")))
}

fn text<'a>(v: &'a Value, name: &str) -> &'a str {
    v[name].as_str().unwrap_or("")
}

fn liste(v: &Value) -> &[Value] {
    v.as_array().map_or(&[], |a| a)
}

fn zahl(v: &Value, name: &str) -> usize {
    v[name].as_u64().unwrap_or(0) as usize
}

fn wer(v: &Value) -> &str {
    if text(v, "name").is_empty() { text(v, "email") } else { text(v, "name") }
}

/// Ein Schlüssel in einem Pfad wie `keywords/$seen`.
fn schluessel(s: &str) -> String {
    s.replace('~', "~0").replace('/', "~1")
}

/// Für Adressen im Netz: alles außer Buchstaben und Ziffern als `%xx`.
fn maskiert(s: &str) -> String {
    let je =
        |b: u8| if b.is_ascii_alphanumeric() || b"-._~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") };
    s.bytes().map(je).collect()
}

/// Was der Server nicht wollte, in Worten.
fn grund(v: &Value) -> Fehler {
    let satz = match text(v, "type") {
        "forbidden" | "accountNotFound" | "accountReadOnly" => t!("Dafür fehlt dem Konto das Recht."),
        "forbiddenFrom" | "forbiddenMailFrom" | "forbiddenToSend" => t!("Mit diesem Absender darfst du nicht senden."),
        "notFound" => t!("Das gibt es auf dem Server nicht mehr."),
        "overQuota" => t!("Dein Postfach ist voll."),
        "tooLarge" => t!("Das ist größer, als der Server erlaubt."),
        "alreadyExists" => t!("Diesen Namen gibt es dort schon."),
        "invalidRecipients" | "noRecipients" => t!("Eine der Adressen stimmt nicht. Es ging nichts hinaus."),
        "cannotUnsend" => t!("Die Mail ist schon unterwegs."),
        "rateLimit" => return Fehler::Netz(t!("Der Server ist gerade überlastet.").into()),
        t => return Fehler::Abgelehnt(t.into(), text(v, "description").into()),
    };
    Fehler::Fehlt(satz.into())
}

/// Bei `…/set` steht je Teil, ob es ging. Der erste, der nicht ging, zählt.
fn getan(v: &Value) -> Erg<()> {
    let nein = ["notCreated", "notUpdated", "notDestroyed", "notSent"].iter().filter_map(|n| v[n].as_object());
    nein.flat_map(|o| o.values()).next().map_or(Ok(()), |f| Err(grund(f)))
}

/// Ein Konto, das diese Anmeldung öffnet: das eigene, ein geteiltes oder eins mit einer Freigabe.
struct Konto {
    id: String,
    name: String,
    eigen: bool,
    kann: Vec<String>,
}

pub struct Jmap {
    leitung: Box<dyn Leitung>,
    ziel: Adresse,
    pfad: String,
    /// Vorlagen des Servers für Dateien und Sofortmeldungen, mit Platzhaltern wie `{accountId}`.
    hoch: String,
    runter: String,
    melden: String,
    zone: Zone,
    konten: Value,
    alle: Vec<Konto>,
    kann: Vec<String>,
    server: String,
    name: String,
    /// Das Postfach für Termine und seine Aufgaben, sobald es jemand brauchte.
    kalender: Option<String>,
    dav: Option<String>,
    /// Das Adressbuch der Firma und seit wann es hier liegt.
    leute: Option<(std::time::Instant, Vec<Person>)>,
    lauschen: Option<Anmeldung>,
}

/// Was der Mailserver zur Echtheit des Absenders sagt, jede Zeile einzeln.
const ECHT: &str = "header:Authentication-Results:all";
const WICHTIG: &str = "header:Importance:asText";
const QUITTUNG: &str = "header:Disposition-Notification-To:asAddresses";

/// Macht aus einer Adresse vom Server den Pfad. Zu einem anderen Server ginge sonst die Anmeldung mit.
fn hier(ziel: &Adresse, url: &str) -> Erg<String> {
    if url.starts_with('/') && !url.starts_with("//") {
        return Ok(url.into());
    }
    let a = Adresse::lesen(url)?;
    if !a.gleicher_server(ziel) {
        return Err(Fehler::Unsicher(tf!("Der Server schickt weiter zu {}.", a.host)));
    }
    Ok(a.pfad)
}

/// Kategorien, Tage und Zeiten stehen als Schlagwort an der Mail. Andere Programme lassen sie in Ruhe.
const KATEGORIE: &str = "dp-kat-";
pub(crate) const BIS: &str = "dp-bis-";
pub(crate) const ERLEDIGT: &str = "dp-erledigt";
/// Der Server hält sie bis zur gewählten Zeit fest.
const GEPLANT: &str = "dp-geplant";
const UM: &str = "dp-um-";

/// Schlagwörter dürfen nur einfache Zeichen haben, und groß und klein ist dort dasselbe.
pub(crate) fn als_wort(name: &str) -> String {
    let je = |b: u8| {
        if b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' { (b as char).to_string() } else { format!("_{b:02x}") }
    };
    KATEGORIE.to_string() + &name.bytes().map(je).collect::<String>()
}

pub(crate) fn aus_wort(wort: &str) -> Option<String> {
    let mut rest = wort.strip_prefix(KATEGORIE)?.as_bytes();
    let mut aus = vec![];
    while let Some((b, r)) = rest.split_first() {
        rest = r;
        if *b == b'_' {
            aus.push(u8::from_str_radix(std::str::from_utf8(rest.get(..2)?).ok()?, 16).ok()?);
            rest = &rest[2..];
        } else {
            aus.push(*b);
        }
    }
    String::from_utf8(aus).ok().filter(|n| !n.is_empty())
}

/// Die gesetzten Schlagwörter einer Mail.
fn worte(m: &Value) -> impl Iterator<Item = &str> {
    m["keywords"].as_object().into_iter().flatten().filter(|(_, an)| **an == true).map(|(w, _)| w.as_str())
}

fn fahne(m: &Value) -> Fahne {
    let hat = |w: &str| worte(m).any(|x| x == w);
    if hat("$flagged") {
        let tag = |w: &str| {
            let t = w.strip_prefix(BIS).filter(|t| t.len() == 8 && t.is_ascii())?;
            Datum::neu(t[..4].parse().ok()?, t[4..6].parse().ok()?, t[6..].parse().ok()?)
        };
        Fahne::Offen(worte(m).find_map(tag))
    } else if hat(ERLEDIGT) {
        Fahne::Erledigt
    } else {
        Fahne::Keine
    }
}

/// Der Text einer Mail und ob er HTML ist. Auch eine reine Textmail steht in `htmlBody`.
fn inhalt(m: &Value) -> (bool, String) {
    let teile: Vec<(bool, &str)> = liste(&m["htmlBody"])
        .iter()
        .filter_map(|t| Some((t["type"] == "text/html", m["bodyValues"][t["partId"].as_str()?]["value"].as_str()?)))
        .collect();
    if teile.iter().any(|(html, _)| *html) {
        let je = |(h, t): &(bool, &str)| if *h { (*t).into() } else { format!("<pre>{}</pre>", crate::xml::sicher(t)) };
        (true, teile.iter().map(je).collect())
    } else {
        (false, teile.iter().map(|(_, t)| *t).collect::<Vec<_>>().join("\n"))
    }
}

fn leute(v: &Value) -> Vec<Wer> {
    liste(v).iter().map(|p| Wer { name: text(p, "name").into(), adresse: text(p, "email").into() }).collect()
}

fn cid(t: &Value) -> &str {
    text(t, "cid").trim_matches(['<', '>', ' '])
}

/// Meldet sich mit dem gespeicherten Zugang an. Ohne Mails ist es kein Postfach.
pub fn anmelden(z: &Zugang, zone: Zone) -> Erg<(Jmap, Ich)> {
    let mut j = Jmap::mit_anmeldung(&Adresse::lesen(&z.adresse)?, Anmeldung::Name(z.name.clone(), z.geheim.clone()), zone)?;
    let ich = j.ich()?;
    Ok((j, ich))
}

impl Jmap {
    /// Holt zuerst, was der Server kann und wohin die Fragen gehen.
    pub fn neu(mut leitung: Box<dyn Leitung>, ziel: &Adresse, zone: Zone) -> Erg<Self> {
        let mut pfad = if ziel.pfad.len() > 1 { ziel.pfad.clone() } else { "/.well-known/jmap".into() };
        let hier = |url: &str| hier(ziel, url);
        let keins = || Fehler::Fehlt(t!("Unter dieser Adresse gibt es kein JMAP.").into());
        let mut holen = |leitung: &mut dyn Leitung| -> Erg<Value> {
            let mut a = leitung.senden(&Frage { pfad: &pfad, ..Frage::default() })?;
            for _ in 0..3 {
                if a.ziel.is_empty() {
                    break;
                }
                pfad = hier(&a.ziel)?;
                a = leitung.senden(&Frage { pfad: &pfad, ..Frage::default() })?;
            }
            match a.status {
                200 => serde_json::from_str(&a.text).map_err(|_| keins()),
                429 | 502..=504 => Err(voll(a.status)),
                _ => Err(keins()),
            }
        };
        let mut s = holen(&mut *leitung)?;
        // Manche Server zeigen die Auskunft jedem, dann aber ohne Konten. Eine leere Frage
        // lässt sie nach der Anmeldung fragen, danach steht mehr darin.
        if s["primaryAccounts"].as_object().is_none_or(|k| k.is_empty()) && s["apiUrl"].is_string() {
            let echo = json!({"using": [KERN], "methodCalls": [["Core/echo", {}, "0"]]}).to_string();
            let frage = Frage { pfad: &hier(text(&s, "apiUrl"))?, inhalt: Some(("application/json", &echo)), ..Frage::default() };
            leitung.senden(&frage)?;
            s = holen(&mut *leitung)?;
        }
        let namen = |v: &Value| -> Vec<String> { v.as_object().map_or(vec![], |o| o.keys().cloned().collect()) };
        let kann = namen(&s["capabilities"]);
        if kann.is_empty() {
            return Err(keins());
        }
        let konto = |(id, k): (&String, &Value)| Konto {
            id: id.clone(),
            name: text(k, "name").into(),
            eigen: s["primaryAccounts"].as_object().is_some_and(|p| p.values().any(|p| p == id)),
            kann: namen(&k["accountCapabilities"]),
        };
        let alle = s["accounts"].as_object().map_or(vec![], |a| a.iter().map(konto).collect());
        // Die fehlen nur, wenn der Server gar keine Dateien oder Meldungen kann.
        let vorlage = |n: &str| if text(&s, n).is_empty() { Ok(String::new()) } else { hier(text(&s, n)) };
        Ok(Self {
            leitung,
            ziel: ziel.clone(),
            pfad: hier(text(&s, "apiUrl"))?,
            hoch: vorlage("uploadUrl")?,
            runter: vorlage("downloadUrl")?,
            melden: vorlage("eventSourceUrl")?,
            zone,
            konten: s["primaryAccounts"].clone(),
            alle,
            kann,
            server: text(&s["capabilities"][SIEVE], "implementation").into(),
            name: text(&s, "username").into(),
            kalender: None,
            dav: None,
            leute: None,
            lauschen: None,
        })
    }

    /// Mit Name und Passwort. Nur so kann `wache` eine zweite Verbindung öffnen.
    pub fn mit_anmeldung(ziel: &Adresse, anmeldung: Anmeldung, zone: Zone) -> Erg<Self> {
        let mut j = Self::neu(Box::new(WinHttp::neu(ziel, anmeldung.clone())?), ziel, zone)?;
        j.lauschen = Some(anmeldung);
        Ok(j)
    }

    fn konto(&self, bereich: &str, name: &str) -> Erg<String> {
        match self.konten[bereich].as_str() {
            Some(k) => Ok(k.into()),
            None => Err(Fehler::Fehlt(tf!("Der Server bietet {name} nicht über JMAP an."; name))),
        }
    }

    /// Kennungen gelten nur in ihrem Konto. Bei fremden steht es darum davor.
    fn mit_konto(&self, konto: &str, id: &str) -> String {
        if self.konten[MAIL] == konto || self.konten[KALENDER] == konto { id.into() } else { format!("{konto}/{id}") }
    }

    fn trennen(&self, bereich: &str, id: &str) -> Erg<(String, String)> {
        match id.split_once('/') {
            Some((k, id)) => Ok((k.into(), id.into())),
            None => Ok((self.konto(bereich, "das")?, id.into())),
        }
    }

    fn konto_von(&self, adresse: &str) -> Option<&Konto> {
        self.alle.iter().find(|k| k.name.eq_ignore_ascii_case(adresse))
    }

    /// Mehrere Fragen auf einmal, die Antworten in derselben Reihenfolge. Ändert nie etwas.
    fn rufen(&mut self, bereiche: &[&str], rufe: &[(&str, Value)]) -> Erg<Vec<Value>> {
        if let Some((m, _)) = rufe.iter().find(|(m, _)| !liest(m)) {
            return Err(Fehler::Fehlt(tf!("{m} würde etwas ändern."; m)));
        }
        self.schicken(bereiche, rufe)
    }

    /// Wie `rufen`, darf aber ändern. Lehnt der Server einen Teil ab, ist das ein Fehler.
    fn tun(&mut self, bereiche: &[&str], rufe: &[(&str, Value)]) -> Erg<Vec<Value>> {
        let a = self.schicken(bereiche, rufe)?;
        a.iter().try_for_each(getan)?;
        Ok(a)
    }

    fn schicken(&mut self, bereiche: &[&str], rufe: &[(&str, Value)]) -> Erg<Vec<Value>> {
        let mit: Vec<_> = [KERN].iter().chain(bereiche).filter(|b| self.kann.iter().any(|k| k == *b)).collect();
        let rufe_: Vec<_> = rufe.iter().enumerate().map(|(i, (m, w))| json!([m, w, i.to_string()])).collect();
        let frage = json!({"using": mit, "methodCalls": rufe_}).to_string();
        let a =
            self.leitung.senden(&Frage { pfad: &self.pfad, inhalt: Some(("application/json", &frage)), ..Frage::default() })?;
        match a.status {
            200 => {}
            429 | 502..=504 => return Err(voll(a.status)),
            s => return Err(Fehler::Antwort(format!("Status {s}"))),
        }
        let mut v: Value = serde_json::from_str(&a.text).map_err(|_| Fehler::Antwort(t!("kein JSON").into()))?;
        let antworten = v["methodResponses"].as_array_mut().map(std::mem::take).unwrap_or_default();
        let mut aus = Vec::new();
        for (i, (m, _)) in rufe.iter().enumerate() {
            let Some(r) = antworten.iter().find(|r| r[2] == i.to_string()) else {
                return Err(Fehler::Antwort(tf!("nichts zu {m}"; m)));
            };
            if r[0] == "error" {
                return Err(match text(&r[1], "type") {
                    "unknownMethod" => Fehler::Fehlt(tf!("Der Server kennt {m} nicht."; m)),
                    _ => grund(&r[1]),
                });
            }
            aus.push(r[1].clone());
        }
        Ok(aus)
    }

    /// Legt eine Datei auf den Server. Erst damit lässt sie sich an etwas anhängen.
    fn hochladen(&mut self, konto: &str, art: &str, daten: &[u8]) -> Erg<String> {
        let pfad = self.hoch.replace("{accountId}", &maskiert(konto));
        if pfad.is_empty() {
            return Err(Fehler::Fehlt(t!("Der Server nimmt keine Dateien an.").into()));
        }
        // Eine leere Datei hätte sonst keinen Inhalt und würde zur bloßen Frage.
        let a = self.leitung.senden(&Frage { verb: Some("POST"), pfad: &pfad, datei: Some((art, daten)), ..Frage::default() })?;
        match a.status {
            200 | 201 => {}
            413 => return Err(Fehler::Fehlt(t!("Das ist größer, als der Server erlaubt.").into())),
            429 => return Err(Fehler::Fehlt(t!("Zu viele Dateien in kurzer Zeit. Versuch es später noch einmal.").into())),
            502..=504 => return Err(voll(a.status)),
            s => return Err(Fehler::Antwort(format!("Status {s}"))),
        }
        let v: Value = serde_json::from_str(&a.text).unwrap_or_default();
        let id = text(&v, "blobId");
        if id.is_empty() { Err(Fehler::Antwort(t!("keine Kennung zur Datei").into())) } else { Ok(id.into()) }
    }

    /// Eine angehängte Mail hat meist keinen Namen. Dann heißt sie wie ihr Betreff.
    fn innen(&mut self, konto: &str, dabei: &[Value]) -> std::collections::HashMap<String, String> {
        let ohne = |t: &&Value| t["type"] == "message/rfc822" && text(t, "name").is_empty();
        let ids: Vec<_> = dabei.iter().filter(ohne).map(|t| &t["blobId"]).collect();
        if ids.is_empty() {
            return Default::default();
        }
        let gefragt = json!({"accountId": konto, "blobIds": ids, "properties": ["subject"]});
        let a = self.rufen(&[MAIL], &[("Email/parse", gefragt)]).unwrap_or_default();
        let alle = a.first().and_then(|a| a["parsed"].as_object()).into_iter().flatten();
        alle.filter(|(_, m)| !text(m, "subject").trim().is_empty())
            .map(|(id, m)| (id.clone(), format!("{}.eml", text(m, "subject").trim())))
            .collect()
    }

    fn herunterladen(&mut self, konto: &str, id: &str) -> Erg<Vec<u8>> {
        let pfad = [("{accountId}", konto), ("{blobId}", id), ("{name}", "datei"), ("{type}", "application/octet-stream")]
            .iter()
            .fold(self.runter.clone(), |p, (was, wert)| p.replace(was, &maskiert(wert)));
        match self.leitung.laden(&Frage { pfad: &pfad, ..Frage::default() })? {
            (200, d) => Ok(d),
            (404, _) => Err(Fehler::Fehlt(t!("Das gibt es auf dem Server nicht mehr.").into())),
            (s @ (429 | 502..=504), _) => Err(voll(s)),
            (s, _) => Err(Fehler::Antwort(format!("Status {s}"))),
        }
    }

    /// Wer angemeldet ist, mit Name und Adresse.
    pub fn ich(&mut self) -> Erg<Ich> {
        let k = self.konto(MAIL, t!("Mails"))?;
        let a = self.rufen(&[MAIL, SENDEN], &[("Identity/get", json!({"accountId": k, "ids": null}))])?;
        let alle = liste(&a[0]["list"]);
        let ich = alle.iter().find(|i| text(i, "email").eq_ignore_ascii_case(&self.name)).or(alle.first());
        let adresse = ich.map_or(self.name.as_str(), |i| text(i, "email")).to_string();
        if !adresse.contains('@') {
            return Err(Fehler::Antwort(t!("keine Mailadresse zu diesem Konto").into()));
        }
        let name = ich.map_or("", |i| text(i, "name"));
        self.name = adresse.clone();
        Ok(Ich { name: if name.is_empty() { adresse.clone() } else { name.into() }, adresse })
    }

    /// Welcher Ordner in diesem Konto diese Aufgabe hat, zum Beispiel `sent`.
    fn rolle(&mut self, konto: &str, rolle: &str) -> Erg<String> {
        let a = self.rufen(&[MAIL], &[("Mailbox/query", json!({"accountId": konto, "filter": {"role": rolle}}))])?;
        let id = a[0]["ids"].get(0).and_then(Value::as_str);
        id.map(String::from).ok_or_else(|| Fehler::Fehlt(t!("Dem Postfach fehlt ein Ordner, den es dafür braucht.").into()))
    }

    fn ordner_in(&mut self, konto: &str) -> Erg<Vec<Ordner>> {
        // Klappt das Aufräumen nicht, bleibt eine schon verschickte Mail nur länger in den Entwürfen.
        // Das Prüfprogramm meldet sich anders an und darf nichts ändern.
        if self.lauschen.is_some() {
            let _ = self.nachraeumen(konto);
        }
        let a = self.rufen(&[MAIL], &[("Mailbox/get", json!({"accountId": konto, "ids": null}))])?;
        let flach = liste(&a[0]["list"])
            .iter()
            .map(|o| {
                // Der Server nennt sie oft englisch. Sie heißen hier wie in Outlook.
                let (art, name) = match text(o, "role") {
                    "inbox" => (Art::Eingang, t!("Posteingang")),
                    "drafts" => (Art::Entwuerfe, t!("Entwürfe")),
                    "sent" => (Art::Gesendet, t!("Gesendete Elemente")),
                    "archive" => (Art::Archiv, t!("Archiv")),
                    "junk" => (Art::Junk, t!("Junk-E-Mail")),
                    "trash" => (Art::Geloescht, t!("Gelöschte Elemente")),
                    _ => (Art::Eigen, text(o, "name")),
                };
                let o_ = Ordner {
                    id: self.mit_konto(konto, text(o, "id")),
                    name: name.into(),
                    art,
                    tiefe: 0,
                    gesamt: zahl(o, "totalEmails"),
                    ungelesen: zahl(o, "unreadEmails"),
                };
                (o_, o["parentId"].as_str().map(|e| self.mit_konto(konto, e)))
            })
            .collect();
        Ok(baum(flach))
    }

    /// Die neuesten Mails, auf die der Filter passt, je mit ihren Ordnern.
    fn koepfe(&mut self, k: &str, filter: Value, nach: Sortierung, ab: usize, anzahl: usize) -> Erg<Vec<(Vec<String>, Kopf)>> {
        let feld = |name: &str, auf: bool| json!({"property": name, "isAscending": auf});
        let reihe = match nach {
            Sortierung::Neueste => json!([feld("receivedAt", false)]),
            Sortierung::Aelteste => json!([feld("receivedAt", true)]),
            Sortierung::Absender => json!([feld("from", true), feld("receivedAt", false)]),
            Sortierung::Betreff => json!([feld("subject", true), feld("receivedAt", false)]),
        };
        let a = self.rufen(
            &[MAIL],
            &[
                (
                    "Email/query",
                    json!({"accountId": k, "filter": filter, "sort": reihe, "position": ab, "limit": anzahl}),
                ),
                (
                    "Email/get",
                    json!({"accountId": k, "#ids": {"resultOf": "0", "name": "Email/query", "path": "/ids"}, "properties": ["id", "mailboxIds", "from", "subject", "preview", "receivedAt", "keywords", "hasAttachment", "threadId", WICHTIG]}),
                ),
            ],
        )?;
        let zone = self.zone;
        let mails = liste(&a[1]["list"]);
        // Die Reihenfolge steht nur in der Suche fest.
        Ok(liste(&a[0]["ids"])
            .iter()
            .filter_map(|id| {
                let m = mails.iter().find(|m| m["id"] == *id)?;
                let hat = |w: &str| m["keywords"][w] == true;
                let ordner = m["mailboxIds"].as_object().map_or(vec![], |o| o.keys().map(|o| self.mit_konto(k, o)).collect());
                let kopf = Kopf {
                    id: self.mit_konto(k, text(m, "id")),
                    von: m["from"].get(0).map_or("", wer).into(),
                    betreff: text(m, "subject").into(),
                    vorschau: text(m, "preview").split_whitespace().collect::<Vec<_>>().join(" "),
                    eingang: lokal(text(m, "receivedAt"), zone)?,
                    gelesen: hat("$seen"),
                    fahne: fahne(m),
                    beantwortet: hat("$answered") || hat("$forwarded"),
                    kategorien: worte(m).filter_map(aus_wort).collect(),
                    anhang: m["hasAttachment"] == true,
                    wichtig: text(m, WICHTIG).trim().eq_ignore_ascii_case("high"),
                    unterhaltung: self.mit_konto(k, text(m, "threadId")),
                };
                Some((ordner, kopf))
            })
            .collect())
    }

    /// Setzt die Bilder ein, die mitten im Text stehen. Zurück kommt auch, welche davon jetzt zu sehen sind.
    fn bilder(&mut self, konto: &str, text_: String, dabei: &[Value]) -> (String, Vec<String>) {
        let cids = html::cids(&text_);
        let (mut platz, mut bilder) = (BILDER, vec![]);
        for t in dabei.iter().filter(|t| !cid(t).is_empty() && cids.iter().any(|c| c == cid(t))) {
            let byte = zahl(t, "size");
            if byte > platz {
                continue;
            }
            // Fehlt ein Bild, ist die Mail trotzdem zu lesen.
            let Ok(daten) = self.herunterladen(konto, text(t, "blobId")) else { continue };
            platz -= byte;
            let daten = BASE64_STANDARD.encode(daten);
            if let Some(art) = bildart(&daten) {
                bilder.push((cid(t).to_string(), format!("data:image/{art};base64,{daten}")));
            }
        }
        if bilder.is_empty() { (text_, vec![]) } else { html::bilder_einsetzen(&text_, &bilder, 2 * BILDER) }
    }
}

fn voll(status: u32) -> Fehler {
    Fehler::Netz(tf!("Der Server ist gerade nicht erreichbar ({status})."; status))
}

impl Horcht for Jmap {
    fn horchen(&mut self, melden: &mut dyn FnMut(Meldung) -> bool) -> Erg<()> {
        let arten = "Email,Mailbox,CalendarEvent";
        let pfad = [("{types}", arten), ("{closeafter}", "no"), ("{ping}", "60")]
            .iter()
            .fold(self.melden.clone(), |p, (was, wert)| p.replace(was, wert));
        if pfad.is_empty() {
            return Err(Fehler::Fehlt(t!("Der Server meldet nichts von sich aus.").into()));
        }
        let (mut steht, mut erg) = (false, Ok(()));
        let frage = Frage { pfad: &pfad, kopf: "Accept: text/event-stream\r\n", ..Frage::default() };
        self.leitung.strom(&frage, Schnitt::Zeile, &mut |status, zeile| {
            if status != 200 {
                erg = Err(match status {
                    429 | 500..=599 => voll(status),
                    _ => Fehler::Fehlt(t!("Der Server meldet nichts von sich aus.").into()),
                });
                return false;
            }
            if !std::mem::replace(&mut steht, true) {
                return melden(Meldung::Steht);
            }
            let Some(v) = zeile.strip_prefix("data:").and_then(|d| serde_json::from_str::<Value>(d).ok()) else { return true };
            let neu = |arten: &[&str]| {
                v["changed"].as_object().is_some_and(|k| k.values().any(|k| arten.iter().any(|a| k[a].is_string())))
            };
            (!neu(&["Email", "Mailbox"]) || melden(Meldung::Mails)) && (!neu(&["CalendarEvent"]) || melden(Meldung::Kalender))
        })?;
        erg
    }
}

impl Server for Jmap {
    fn version(&self) -> String {
        let hat = |b: &str| if self.konten[b].is_string() { "ja" } else { "nein" };
        tf!(
            "{}JMAP, Mails {}, Kalender {}, Räume {}, Anmeldung: {}",
            if self.server.is_empty() { String::new() } else { tf!("{} über ", self.server.replace(',', " ")) },
            hat(MAIL),
            hat(KALENDER),
            hat(PERSONEN),
            self.leitung.verfahren()
        )
    }

    fn rechner(&self) -> String {
        self.ziel.host.clone()
    }

    fn wache(&self) -> Option<Wache> {
        let (ziel, mit, zone) = (self.ziel.clone(), self.lauschen.clone()?, self.zone);
        let warten = |s| std::thread::sleep(crate::ruhe::vor_neuem_versuch(s));
        Some(Box::new(move |melden| wachen(true, || Jmap::mit_anmeldung(&ziel, mit.clone(), zone), warten, melden)))
    }

    fn ordner(&mut self) -> Erg<Vec<Ordner>> {
        let k = self.konto(MAIL, t!("Mails"))?;
        self.ordner_in(&k)
    }

    /// Wer nur seinen Kalender freigibt, steht auch in der Liste. Dort gibt es dann aber keine Ordner.
    fn geteilte(&mut self) -> Vec<Geteilt> {
        let fremd: Vec<_> = self.alle.iter().filter(|k| !k.eigen && k.kann.iter().any(|k| k == MAIL)).collect();
        let namen: Vec<(String, String)> = fremd.iter().map(|k| (k.id.clone(), k.name.clone())).collect();
        let mut aus = vec![];
        for (id, adresse) in namen.into_iter().filter(|(_, n)| n.contains('@')) {
            let rufe = [
                ("Mailbox/query", json!({"accountId": id, "filter": {"role": "inbox"}})),
                ("Identity/get", json!({"accountId": id, "ids": null})),
            ];
            let Ok(a) = self.rufen(&[MAIL, SENDEN], &rufe) else { continue };
            if liste(&a[0]["ids"]).is_empty() {
                continue;
            }
            let ich = liste(&a[1]["list"]).iter().find(|i| text(i, "email").eq_ignore_ascii_case(&adresse));
            let name = ich.map_or("", |i| text(i, "name"));
            aus.push(Geteilt { name: if name.is_empty() { adresse.clone() } else { name.into() }, adresse });
        }
        aus
    }

    fn ordner_von(&mut self, adresse: &str) -> Erg<Vec<Ordner>> {
        let k = self.konto_von(adresse).map(|k| k.id.clone());
        let k = k.ok_or_else(|| Fehler::Fehlt(t!("Dieses Postfach ist für dich nicht freigegeben.").into()))?;
        let o = self.ordner_in(&k)?;
        if o.is_empty() { Err(Fehler::Fehlt(t!("Dieses Postfach ist für dich nicht freigegeben.").into())) } else { Ok(o) }
    }

    fn ordner_anlegen(&mut self, eltern: Option<&str>, postfach: Option<&str>, name: &str) -> Erg<()> {
        self.neuer_ordner(eltern, postfach, name)
    }

    fn ordner_umbenennen(&mut self, id: &str, name: &str) -> Erg<()> {
        self.ordner_setzen(id, json!({"name": name.trim()}))
    }

    fn ordner_verschieben(&mut self, id: &str, ziel: &str) -> Erg<()> {
        let ((k, _), (z, eltern)) = (self.trennen(MAIL, id)?, self.trennen(MAIL, ziel)?);
        if k != z {
            return Err(Fehler::Fehlt(t!("Ein Ordner lässt sich nicht in ein anderes Postfach legen.").into()));
        }
        self.ordner_setzen(id, json!({"parentId": eltern}))
    }

    fn ordner_loeschen(&mut self, id: &str) -> Erg<()> {
        self.ordner_weg(id, true)
    }

    fn ordner_leeren(&mut self, id: &str) -> Erg<()> {
        self.ordner_weg(id, false)
    }

    fn alle_gelesen(&mut self, id: &str) -> Erg<()> {
        self.alles_gelesen(id)
    }

    fn kategorien(&mut self) -> Erg<Vec<(String, i32)>> {
        self.kategorien_holen()
    }

    fn kategorie_neu(&mut self, name: &str, farbe: i32) -> Erg<()> {
        self.kategorie_dazu(name, farbe)
    }

    fn mails(&mut self, ordner: &str, ab: usize, anzahl: usize) -> Erg<Stueck> {
        self.mails_sortiert(ordner, Reihe::default(), ab, anzahl)
    }

    fn mails_sortiert(&mut self, ordner: &str, wie: Reihe, ab: usize, anzahl: usize) -> Erg<Stueck> {
        let (k, ordner) = self.trennen(MAIL, ordner)?;
        let filter = match wie.1 {
            Filter::Alle => json!({"inMailbox": ordner}),
            Filter::Ungelesen => json!({"inMailbox": ordner, "notKeyword": "$seen"}),
            Filter::Fahne => json!({"inMailbox": ordner, "hasKeyword": "$flagged"}),
        };
        let mails: Vec<_> = self.koepfe(&k, filter, wie.0, ab, anzahl)?.into_iter().map(|(_, k)| k).collect();
        Ok(Stueck { ende: mails.len() < anzahl, mails })
    }

    /// Hier gilt die Grenze für alle Ordner eines Postfachs zusammen, eine Frage je Postfach genügt.
    fn suchen(&mut self, text: &str, ordner: &[String], je: usize) -> Erg<Treffer> {
        let f = suche::Frage::lesen(text, heute(self.zone));
        if f.leer() || ordner.is_empty() {
            return Ok(Treffer::default());
        }
        // Stalwart findet mit Stern auch Wortanfänge. Andere suchten sonst nach dem Stern.
        let stern = self.alle.iter().any(|k| k.kann.iter().any(|k| k == "urn:stalwart:jmap"));
        let wort = |w: &String| if stern && w.chars().all(char::is_alphanumeric) { format!("{w}*") } else { w.clone() };
        let mut was = vec![];
        if !f.worte.is_empty() {
            was.push(json!({"text": f.worte.iter().map(wort).collect::<Vec<_>>().join(" ")}));
        }
        was.extend(f.von.iter().map(|w| json!({"from": wort(w)})));
        was.extend(f.betreff.iter().map(|w| json!({"subject": wort(w)})));
        if f.anhang {
            was.push(json!({"hasAttachment": true}));
        }
        // Ein Tag mehr auf jeder Seite wegen der Zeitzone. Genau nimmt es die Liste.
        let iso = |d: Datum| {
            let (j, m, t) = d.teile();
            format!("{j:04}-{m:02}-{t:02}T00:00:00Z")
        };
        was.extend(f.ab.map(|d| json!({"after": iso(d + -1)})));
        was.extend(f.bis.map(|d| json!({"before": iso(d + 2)})));
        let mut je_konto: Vec<(String, Vec<String>)> = vec![];
        for o in ordner {
            let (k, o) = self.trennen(MAIL, o)?;
            match je_konto.iter_mut().find(|(da, _)| *da == k) {
                Some((_, l)) => l.push(o),
                None => je_konto.push((k, vec![o])),
            }
        }
        let (mut aus, mut letzter) = (Treffer::default(), None);
        for (k, dort) in je_konto {
            let hoechstens = (je * dort.len()).min(250);
            let wo: Vec<_> = dort.iter().map(|o| json!({"inMailbox": o})).collect();
            let mut was = was.clone();
            was.insert(0, json!({"operator": "OR", "conditions": wo}));
            match self.koepfe(&k, json!({"operator": "AND", "conditions": was}), Sortierung::Neueste, 0, hoechstens) {
                Ok(alle) => {
                    aus.mehr |= alle.len() == hoechstens;
                    let wo = |da: &[String]| ordner.iter().find(|o| da.contains(o)).cloned();
                    aus.mails.extend(alle.into_iter().filter_map(|(da, k)| Some((wo(&da)?, k))));
                }
                Err(f @ (Fehler::Netz(_) | Fehler::Anmeldung)) => return Err(f),
                Err(f) => {
                    aus.fehlen += dort.len();
                    letzter = Some(f);
                }
            }
        }
        match letzter {
            Some(f) if aus.fehlen == ordner.len() => Err(f),
            _ => Ok(aus),
        }
    }

    fn mail(&mut self, id: &str) -> Erg<Brief> {
        let (k, id) = self.trennen(MAIL, id)?;
        let a = self.rufen(
            &[MAIL],
            &[(
                "Email/get",
                json!({"accountId": k, "ids": [id], "properties": ["from", "to", "cc", "bcc", "replyTo", "keywords", "htmlBody", "bodyValues", "attachments", ECHT, QUITTUNG], "bodyProperties": ["partId", "blobId", "type", "name", "size", "disposition", "cid"], "fetchHTMLBodyValues": true, "maxBodyValueBytes": 8 << 20}),
            )],
        )?;
        let m = a[0]["list"].get(0).ok_or_else(|| Fehler::Fehlt(t!("Diese Mail gibt es nicht mehr.").into()))?;
        let dabei = liste(&m["attachments"]);
        let (html, text_) = inhalt(m);
        let (text_, zu_sehen) = if html { self.bilder(&k, text_, dabei) } else { (text_, vec![]) };
        let plan = dabei.iter().find(|t| t["type"] == "text/calendar" && t["blobId"].is_string());
        let einladung = plan.and_then(|t| self.einladung(&k, text(t, "blobId")));
        let innen = self.innen(&k, dabei);
        let anhaenge = dabei
            .iter()
            // „inline“ heißt nicht, dass der Text es auch zeigt. Die Einladung steht schon oben in der Mail.
            .filter(|t| !zu_sehen.iter().any(|c| c == cid(t)))
            .filter(|t| einladung.is_none() || !matches!(text(t, "type"), "text/calendar" | "application/ics"))
            .map(|t| {
                let name = match text(t, "name") {
                    "" if t["type"] == "message/rfc822" => innen.get(text(t, "blobId")).map_or("Mail.eml", String::as_str),
                    "" if t["type"] == "text/calendar" => "Termin.ics",
                    "" => t!("Anhang"),
                    n => n,
                };
                let blob = text(t, "blobId");
                Anhang {
                    id: if blob.is_empty() { String::new() } else { self.mit_konto(&k, blob) },
                    name: name.into(),
                    byte: t["size"].as_u64().unwrap_or(0),
                }
            })
            .collect();
        let um = worte(m).find_map(|w| w.strip_prefix(UM)).and_then(|w| schreiben::um_lesen(w, self.zone));
        Ok(Brief {
            gefaelscht: liste(&m[ECHT]).iter().filter_map(Value::as_str).any(schutz::gefaelscht),
            innen: false,
            quittung: !liste(&m[QUITTUNG]).is_empty(),
            spaeter: um,
            adresse: m["from"].get(0).map_or("", |f| text(f, "email")).into(),
            an: leute(&m["to"]),
            cc: leute(&m["cc"]),
            bcc: leute(&m["bcc"]),
            antwort_an: leute(&m["replyTo"]),
            einladung,
            inhalt: if html { Inhalt::Html(text_) } else { Inhalt::Text(text_) },
            anhaenge,
        })
    }

    fn mail_datei(&mut self, id: &str) -> Erg<Vec<u8>> {
        let (k, id) = self.trennen(MAIL, id)?;
        let a = self.rufen(&[MAIL], &[("Email/get", json!({"accountId": k, "ids": [id], "properties": ["blobId"]}))])?;
        let blob = a[0]["list"].get(0).map_or("", |m| text(m, "blobId"));
        if blob.is_empty() {
            return Err(Fehler::Fehlt(t!("Diese Mail gibt es nicht mehr.").into()));
        }
        self.herunterladen(&k, blob)
    }

    fn anhang(&mut self, id: &str) -> Erg<Vec<u8>> {
        let (k, id) = self.trennen(MAIL, id)?;
        self.herunterladen(&k, &id)
    }

    fn aendern(&mut self, id: &str, tat: Tat, ziel: &str) -> Erg<Option<String>> {
        self.aendern_viele(&[id.into()], tat, ziel).pop().unwrap_or(Ok(None))
    }

    fn aendern_viele(&mut self, ids: &[String], tat: Tat, ziel: &str) -> Vec<Erg<Option<String>>> {
        self.mails_aendern(ids, tat, ziel)
    }

    fn senden(&mut self, mail: &Ausgang) -> Erg<()> {
        self.hinaus(mail, true)
    }

    fn entwurf(&mut self, mail: &Ausgang) -> Erg<()> {
        self.hinaus(mail, false)
    }

    fn regeln(&mut self) -> Erg<Regeln> {
        self.regeln_holen()
    }

    fn regel_neu(&mut self, von: &str, ordner: &str) -> Erg<()> {
        self.regel_dazu(von, ordner)
    }

    fn regel_weg(&mut self, id: &str) -> Erg<()> {
        self.regel_loeschen(id)
    }

    fn abwesend(&mut self) -> Erg<Abwesend> {
        self.abwesenheit()
    }

    fn abwesend_setzen(&mut self, a: &Abwesend) -> Erg<()> {
        self.abwesenheit_setzen(a)
    }

    fn aufgaben(&mut self) -> Erg<Vec<Aufgabe>> {
        self.aufgaben_holen()
    }

    fn aufgabe_tun(&mut self, tat: &AufgabeTat) -> Erg<()> {
        self.aufgabe_aendern(tat)
    }

    fn kontakte(&mut self) -> Erg<Vec<Kontakt>> {
        self.kontakte_holen()
    }

    fn kontakt_tun(&mut self, tat: &KontaktTat) -> Erg<()> {
        self.kontakt_aendern(tat)
    }

    fn termine(&mut self, von: Datum, bis: Datum) -> Erg<Vec<Eintrag>> {
        let k = self.konto(KALENDER, t!("Kalender"))?;
        self.termine_in(&k, von, bis)
    }

    fn termine_von(&mut self, adresse: &str, von: Datum, bis: Datum) -> Erg<Vec<Eintrag>> {
        if let Some(k) = self.konto_von(adresse).map(|k| k.id.clone()) {
            match self.termine_in(&k, von, bis) {
                Err(Fehler::Fehlt(_) | Fehler::Abgelehnt(..)) => {}
                r => return r,
            }
        }
        Ok(crate::anzeige::nur_zeiten(self.zeiten(adresse, von, bis)?))
    }

    fn termin(&mut self, id: &str) -> Erg<Details> {
        self.termin_holen(id)
    }

    fn termin_tun(&mut self, was: &Tun) -> Erg<()> {
        self.termin_aendern(was)
    }

    fn personen(&mut self, suche: &str) -> Erg<Vec<Person>> {
        self.leute_suchen(suche)
    }

    fn raeume(&mut self) -> Erg<Vec<Raum>> {
        self.raeume_holen()
    }

    fn belegt(&mut self, raum: &Raum, von: Datum, bis: Datum) -> Erg<Vec<(Spanne, String)>> {
        let z = self.verfuegbar(&raum.id, von, bis)?;
        Ok(z.into_iter().map(|(s, _, t)| (s, t)).collect())
    }

    fn zeiten(&mut self, adresse: &str, von: Datum, bis: Datum) -> Erg<Vec<Zeitraum>> {
        let id = self.person_id(adresse)?;
        let p = |z: Zeit| (z.tag, z.minute);
        let z = self.verfuegbar(&id, von, bis)?;
        Ok(z.into_iter().map(|((a, b), lage, _)| Zeitraum { von: p(a), bis: p(b), lage }).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        netz::{Antwort, probe::Band},
        zeit::berlin,
    };

    fn ziel() -> Adresse {
        Adresse::lesen("post.firma.example").unwrap()
    }

    fn sitzung(api: &str) -> String {
        json!({"capabilities": {KERN: {}, MAIL: {}, KALENDER: {}, PERSONEN: {}}, "primaryAccounts": {MAIL: "a", KALENDER: "a", PERSONEN: "a"}, "apiUrl": api}).to_string()
    }

    fn jmap(antworten: &[Value]) -> (Jmap, crate::netz::probe::Gefragt) {
        let mut texte = vec![sitzung("https://post.firma.example/jmap/")];
        texte.extend(antworten.iter().map(|a| {
            let r: Vec<_> = liste(a)
                .iter()
                .enumerate()
                .map(|(i, v)| json!([v.get("fehler").map_or("ok", |_| "error"), v, i.to_string()]))
                .collect();
            json!({"methodResponses": r}).to_string()
        }));
        let (b, g) = Band::neu(&texte.iter().map(|t| (200, t.as_str())).collect::<Vec<_>>());
        (Jmap::neu(b, &ziel(), berlin).unwrap(), g)
    }

    fn z(t: u32, h: u16, m: u16) -> Zeit {
        Zeit::neu(Datum::neu(2026, 12, t).unwrap(), h * 60 + m)
    }

    #[test]
    fn nur_lesen() {
        let (mut j, g) = jmap(&[]);
        for m in ["Email/set", "Email/import", "EmailSubmission/set", "CalendarEvent/copy", "Mailbox/set", "Email", "x/getset"] {
            assert!(matches!(j.rufen(&[MAIL], &[("Email/get", json!({})), (m, json!({}))]), Err(Fehler::Fehlt(_))), "{m}");
        }
        assert_eq!(g.borrow().len(), 1, "nichts davon ging hinaus");
    }

    #[test]
    fn anmeldung_bleibt_beim_server() {
        for api in [
            "https://boese.example/jmap/",
            "//boese.example/jmap/",
            "http://post.firma.example/jmap/",
            "https://post.firma.example:99/",
        ] {
            let (b, _) = Band::neu(&[(200, &sitzung(api))]);
            assert!(Jmap::neu(b, &ziel(), berlin).is_err(), "{api}");
        }
        let (mut b, g) = Band::neu(&[(0, ""), (200, &sitzung("/api"))]);
        b.antworten[0] = Antwort { status: 307, ziel: "/jmap/session".into(), text: String::new() };
        assert_eq!(Jmap::neu(b, &ziel(), berlin).unwrap().pfad, "/api");
        assert!(g.borrow()[1].starts_with("/jmap/session"));
        // Erst ohne Konten, nach der Anmeldung mit.
        let leer = json!({"capabilities": {KERN: {}}, "primaryAccounts": {}, "apiUrl": "/api"}).to_string();
        let (b, g) = Band::neu(&[(200, &leer), (200, "{}"), (200, &sitzung("/api"))]);
        assert!(Jmap::neu(b, &ziel(), berlin).unwrap().konto(MAIL, "Mails").is_ok());
        assert!(g.borrow()[1].starts_with("/api ") && g.borrow()[1].contains("Core/echo"));
        let (b, _) = Band::neu(&[(200, "<html>")]);
        assert!(matches!(Jmap::neu(b, &ziel(), berlin), Err(Fehler::Fehlt(_))));
    }

    #[test]
    fn mails() {
        let (mut j, _) = jmap(&[
            json!([{"list": [{"id": "2", "name": "Kunden", "parentId": "1", "role": null}, {"id": "1", "name": "Inbox", "parentId": null, "role": "inbox", "totalEmails": 3, "unreadEmails": 2}]}]),
            json!([{"ids": ["x", "y"]}, {"list": [
                {"id": "y", "from": [{"name": null, "email": "tom@nordwind.example"}], "subject": null, "receivedAt": "2026-12-21T09:00:00Z", "keywords": {"$seen": true}},
                {"id": "x", "from": [{"name": "Jana Weber", "email": "jana@firma.example"}], "subject": "Schlüssel", "receivedAt": "2026-12-23T07:46:00Z", "keywords": {"$flagged": true}, "hasAttachment": true}]}]),
            json!([{"list": [{"from": [{"email": "jana@firma.example"}], "to": [{"name": "Pascal"}], "cc": null, "htmlBody": [{"partId": "1", "type": "text/plain"}], "bodyValues": {"1": {"value": "Hallo"}}, "attachments": [{"name": "Plan.pdf", "size": 9}, {"name": "logo", "disposition": "inline"}]}]}]),
            json!([{"list": [{"htmlBody": [{"partId": "1", "type": "text/html"}, {"partId": "2", "type": "text/plain"}], "bodyValues": {"1": {"value": "<b>A</b>"}, "2": {"value": "<script>"}}}]}]),
        ]);
        let o = j.ordner().unwrap();
        assert_eq!((o[0].art, o[0].ungelesen, o[1].name.as_str(), o[1].tiefe), (Art::Eingang, 2, "Kunden", 1));
        let l = j.mails("1", 0, 50).unwrap().mails;
        assert_eq!(
            (l[0].von.as_str(), l[0].eingang, l[0].gelesen, l[0].fahne),
            ("Jana Weber", z(23, 8, 46), false, Fahne::Offen(None))
        );
        assert_eq!((l[1].von.as_str(), l[1].betreff.as_str(), l[1].gelesen), ("tom@nordwind.example", "", true));
        let m = j.mail("x").unwrap();
        assert_eq!((m.inhalt, m.anhaenge.len(), m.an.len()), (Inhalt::Text("Hallo".into()), 2, 1));
        // Text neben HTML darf nicht selbst zu HTML werden.
        assert_eq!(j.mail("x").unwrap().inhalt, Inhalt::Html("<b>A</b><pre>&lt;script&gt;</pre>".into()));
    }

    #[test]
    fn suchen() {
        let (mut j, g) = jmap(&[json!([{"ids": ["x", "y"]}, {"list": [
            {"id": "x", "mailboxIds": {"2": true}, "receivedAt": "2026-12-21T09:00:00Z"},
            {"id": "y", "mailboxIds": {"9": true}, "receivedAt": "2026-12-20T09:00:00Z"}]}])]);
        let t = j.suchen(" keller ", &["1".into(), "2".into()], 50).unwrap();
        assert_eq!(t.mails.iter().map(|(o, m)| (o.as_str(), m.id.as_str())).collect::<Vec<_>>(), [("2", "x")]);
        assert!(!t.mehr && g.borrow()[1].contains(r#""text":"keller""#));
        assert_eq!(j.suchen(" ", &["1".into()], 50), Ok(Treffer::default()));
    }

    #[test]
    fn kalender_und_raeume() {
        let (mut j, _) = jmap(&[
            json!([{"ids": ["1", "2", "3", "4", "5"]}, {"list": [
                {"id": "1", "title": "Heiligabend", "start": "2026-12-24T00:00:00", "duration": "P1D", "showWithoutTime": true, "utcStart": "2026-12-23T23:00:00Z", "utcEnd": "2026-12-24T23:00:00Z"},
                {"id": "2", "title": "Runde", "start": "2026-12-23T08:45:00", "duration": "PT1H30M", "utcStart": "2026-12-23T13:45:00Z", "utcEnd": "2026-12-23T15:15:00Z", "locations": {"o": {"name": "Elbe"}}},
                {"id": "3", "title": "Ohne Zone", "start": "2026-12-22T10:00:00", "duration": "PT30M"},
                {"id": "4", "title": "Abgesagt", "start": "2026-12-22T10:00:00", "duration": "PT30M", "status": "cancelled"},
                {"id": "5", "title": "Danach", "start": "2026-12-28T00:00:00", "duration": "P1D", "showWithoutTime": true}]}]),
            json!([{"ids": ["r"]}, {"list": [{"id": "r", "name": "elbe@firma.example", "description": "Elbe", "email": "elbe@firma.example"}]}]),
            json!([{"list": [{"utcStart": "2026-12-23T13:45:00Z", "utcEnd": "2026-12-23T15:15:00Z", "busyStatus": "confirmed"}]}]),
            json!([{"fehler": 1, "type": "forbidden"}]),
            json!([{"ids": []}, {"list": []}]),
        ]);
        let (von, bis) = (z(21, 0, 0).tag, z(28, 0, 0).tag);
        let l = j.termine(von, bis).unwrap();
        assert_eq!(l.iter().map(|t| t.titel.as_str()).collect::<Vec<_>>(), ["Ohne Zone", "Runde", "Heiligabend"]);
        assert_eq!((l[1].von, l[1].bis, l[1].ort.as_str()), (z(23, 14, 45), z(23, 16, 15), "Elbe"));
        assert_eq!((l[2].von, l[2].bis), (z(24, 0, 0), z(25, 0, 0)));
        let r = j.raeume().unwrap();
        assert_eq!(r[0].name, "Elbe");
        assert_eq!(j.belegt(&r[0], von, bis).unwrap(), [((z(23, 14, 45), z(23, 16, 15)), String::new())]);
        assert!(matches!(j.belegt(&r[0], von, bis), Err(Fehler::Fehlt(_))));
        assert!(matches!(j.raeume(), Err(Fehler::Fehlt(_))));
    }
}
