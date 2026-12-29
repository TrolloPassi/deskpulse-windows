//! Termine: ansehen, anlegen, ändern, absagen, zusagen. Einladungen und Antworten verschickt der Server selbst.

use super::*;
use crate::{
    termin::{Gast, Planung, Rolle, Umfang, Versand, Zusage, auf_serie, geaendert, nicht_dort, weg},
    zeit::{dauer, iana, iso},
};
use deskpulse_kern::{
    frei::Lage,
    mail::Einladung,
    serie::{Ende, Serie, Takt},
};
use deskpulse_kern::{t, tf};

const TAGE: [&str; 7] = ["mo", "tu", "we", "th", "fr", "sa", "su"];
/// Dafür hat der Standard keine eigenen Werte. Andere sehen dann „beschäftigt“.
const ABWESEND: &str = "dp-abwesend";
const ANDERSWO: &str = "dp-anderswo";
/// Vor der Kennung einer Einladung, die noch in keinem Kalender steht.
const IN_MAIL: &str = "mail.";

const FELDER: [&str; 22] = [
    "id",
    "uid",
    "@type",
    "title",
    "description",
    "descriptionContentType",
    "start",
    "duration",
    "timeZone",
    "showWithoutTime",
    "locations",
    "status",
    "utcStart",
    "utcEnd",
    "participants",
    "organizerCalendarAddress",
    "alerts",
    "freeBusyStatus",
    "keywords",
    "privacy",
    "recurrenceRule",
    "baseEventId",
];

/// Die Adresse hinter `mailto:`.
fn adresse(v: &Value, name: &str) -> String {
    let a = text(v, name);
    let a = a.get(..7).filter(|v| v.eq_ignore_ascii_case("mailto:")).map_or(a, |_| &a[7..]);
    html::entprozent(a)
}

fn teilnehmer(t: &Value) -> impl Iterator<Item = (&String, &Value)> {
    t["participants"].as_object().into_iter().flatten()
}

fn leiter(t: &Value) -> Option<String> {
    let a = adresse(t, "organizerCalendarAddress");
    if !a.is_empty() {
        return Some(a);
    }
    teilnehmer(t).find(|(_, p)| p["roles"]["owner"] == true).map(|(_, p)| adresse(p, "calendarAddress"))
}

fn mein_eintrag<'a>(t: &'a Value, ich: &str) -> Option<(&'a String, &'a Value)> {
    teilnehmer(t).find(|(_, p)| adresse(p, "calendarAddress").eq_ignore_ascii_case(ich))
}

fn zusage(p: &Value) -> Zusage {
    match text(p, "participationStatus") {
        "accepted" => Zusage::Ja,
        "tentative" => Zusage::Vorbehalt,
        "declined" => Zusage::Nein,
        _ => Zusage::Offen,
    }
}

fn ort(t: &Value) -> String {
    let orte = t["locations"].as_object().map(|o| o.values().map(|l| text(l, "name").trim()).collect::<Vec<_>>());
    orte.unwrap_or_default().into_iter().filter(|o| !o.is_empty()).collect::<Vec<_>>().join(", ")
}

fn lage(t: &Value) -> Lage {
    if t["keywords"][ABWESEND] == true {
        return Lage::Abwesend;
    }
    if t["keywords"][ANDERSWO] == true {
        return Lage::Anderswo;
    }
    match text(t, "freeBusyStatus") {
        "free" => Lage::Frei,
        "tentative" => Lage::Vorbehalt,
        "unavailable" => Lage::Abwesend,
        _ => Lage::Beschaeftigt,
    }
}

/// Die früheste Erinnerung, die sich auf den Beginn bezieht.
fn erinnerung(t: &Value) -> Option<u32> {
    let je = |a: &Value| -> Option<u32> {
        let t = &a["trigger"];
        let vor = text(t, "offset").strip_prefix('-').unwrap_or(text(t, "offset"));
        (t["relativeTo"] != "end").then(|| dauer(vor))??.try_into().ok()
    };
    t["alerts"].as_object()?.values().filter_map(je).max()
}

fn zeiten(t: &Value, zone: Zone) -> Option<(Zeit, Zeit, bool)> {
    let ganztags = t["showWithoutTime"] == true;
    let lang = dauer(text(t, "duration")).unwrap_or(0);
    if !ganztags && let (Some(a), Some(b)) = (lokal(text(t, "utcStart"), zone), lokal(text(t, "utcEnd"), zone)) {
        return Some((a, b, false));
    }
    let start = lokal(text(t, "start"), zone)?;
    Some((start, start.plus(if ganztags { lang.max(1440) } else { lang }), ganztags))
}

fn eintrag(t: &Value, ich: &str, fremd: bool, zone: Zone) -> Option<Eintrag> {
    let (von, bis, ganztags) = zeiten(t, zone)?;
    let meins = mein_eintrag(t, ich).map(|(_, p)| zusage(p));
    let geleitet = leiter(t).is_none_or(|l| l.eq_ignore_ascii_case(ich));
    // Abgesagt heißt auch bei Outlook: nicht mehr im Kalender.
    if !fremd && !geleitet && meins == Some(Zusage::Nein) {
        return None;
    }
    let privat = fremd && matches!(text(t, "privacy"), "private" | "secret");
    Some(Eintrag {
        id: if privat { String::new() } else { text(t, "id").into() },
        titel: if privat { t!("Privater Termin").into() } else { text(t, "title").into() },
        ort: if privat { String::new() } else { ort(t) },
        von,
        bis,
        ganztags,
        serie: t["baseEventId"].is_string() || t["recurrenceRule"].is_object(),
        offen: !fremd && !geleitet && meins == Some(Zusage::Offen),
        // Eine Einladung bringt meist keine Erinnerung mit. Outlook nimmt dann eine Viertelstunde.
        erinnerung: erinnerung(t).or((!ganztags && !geleitet).then_some(15)),
    })
}

fn serie_lesen(r: &Value, start: Datum, zone: Zone) -> Option<Serie> {
    if !r.is_object() {
        return None;
    }
    let alle = r["interval"].as_u64().unwrap_or(1) as u32;
    let tage: Vec<(usize, Option<i64>)> = liste(&r["byDay"])
        .iter()
        .filter_map(|t| Some((TAGE.iter().position(|x| *x == text(t, "day"))?, t["nthOfPeriod"].as_i64())))
        .collect();
    let zahlen = |n: &str| -> Vec<i64> { liste(&r[n]).iter().filter_map(Value::as_i64).collect() };
    let (im_monat, stelle) = (zahlen("byMonthDay"), zahlen("bySetPosition"));
    let (_, monat, tag) = start.teile();
    let bekannt = ["byWeekNo", "byYearDay", "byHour", "byMinute", "bySecond"].iter().all(|n| liste(&r[*n]).is_empty());
    let monate: Vec<u32> = liste(&r["byMonth"]).iter().filter_map(|m| m.as_str()?.parse().ok()).collect();
    // Am letzten Tag steht als -1 da, und „am 30. oder letzten“ als Liste, siehe `serie_json`.
    let tag_im_monat = match (im_monat.as_slice(), stelle.as_slice()) {
        ([], []) => Some(tag),
        ([-1], []) => Some(31),
        ([t @ 1..=31], []) => Some(*t as u32),
        ([.., t @ 1..=31], [-1]) => Some(*t as u32),
        _ => None,
    };
    let takt = match (text(r, "frequency"), tage.as_slice()) {
        _ if !bekannt => None,
        ("daily", []) => Some(Takt::Tage(alle)),
        ("weekly", []) => Some(Takt::Wochen(alle, vec![start.wochentag()])),
        ("weekly", t) => {
            let mut t: Vec<_> = t.iter().map(|(t, _)| *t).collect();
            t.sort();
            Some(Takt::Wochen(alle, t))
        }
        ("monthly", []) => tag_im_monat.map(|t| Takt::Monate(alle, t)),
        ("monthly", [(t, Some(wie @ 1..=4))]) => Some(Takt::MonateAm(alle, *wie as u32, *t)),
        ("monthly", [(t, Some(-1))]) => Some(Takt::MonateAm(alle, 5, *t)),
        ("yearly", []) if alle == 1 && monate.len() < 2 => {
            tag_im_monat.map(|t| Takt::Jahre(monate.first().copied().unwrap_or(monat), t))
        }
        _ => None,
    };
    let ende = match (r["count"].as_u64(), lokal(text(r, "until"), zone)) {
        (Some(n), _) => Ende::Nach(n as u32),
        (_, Some(z)) => Ende::Am(z.tag),
        _ => Ende::Nie,
    };
    Some(Serie { takt: takt.unwrap_or(Takt::Anders), ende })
}

fn serie_json(s: &Serie) -> Erg<Value> {
    // Gibt es den Tag in einem Monat nicht, ist der letzte gemeint. Sonst fiele der Termin dort aus.
    let am = |r: &mut Value, tag: u32| match tag {
        31 => r["byMonthDay"] = json!([-1]),
        29 | 30 => {
            r["byMonthDay"] = json!((28..=tag).collect::<Vec<_>>());
            r["bySetPosition"] = json!([-1]);
        }
        t => r["byMonthDay"] = json!([t]),
    };
    let neu = |takt: &str, alle: u32| json!({"@type": "RecurrenceRule", "frequency": takt, "interval": alle});
    let mut r = match &s.takt {
        Takt::Tage(n) => neu("daily", *n),
        Takt::Wochen(n, t) => {
            let mut r = neu("weekly", *n);
            r["byDay"] = t.iter().filter_map(|t| TAGE.get(*t)).map(|t| json!({"@type": "NDay", "day": t})).collect();
            r
        }
        Takt::Monate(n, t) => {
            let mut r = neu("monthly", *n);
            am(&mut r, *t);
            r
        }
        Takt::Jahre(m, t) => {
            let mut r = neu("yearly", 1);
            r["byMonth"] = json!([m.to_string()]);
            am(&mut r, *t);
            r
        }
        Takt::MonateAm(..) | Takt::Anders => return Err(Fehler::Fehlt(t!("So eine Serie legt die App nicht an.").into())),
    };
    match s.ende {
        Ende::Nie => {}
        Ende::Am(d) => r["until"] = json!(iso(Zeit::neu(d, 1439))),
        Ende::Nach(n) => r["count"] = json!(n),
    }
    Ok(r)
}

fn wann(p: &Planung, zone: Zone) -> [(&'static str, Value); 4] {
    let utc = |z: Zeit| lokal(&z.als_utc(zone), |_| 0).unwrap_or(z);
    let (lang, name) = if p.ganztags {
        (format!("P{}D", (p.bis.tag.0 - p.von.tag.0).max(1)), Value::Null)
    } else {
        // Über die Zeitumstellung hinweg zählt, wie lange es wirklich dauert.
        (format!("PT{}M", utc(p.von).bis(utc(p.bis)).max(0)), json!(iana()))
    };
    [("start", json!(iso(p.von))), ("duration", json!(lang)), ("timeZone", name), ("showWithoutTime", json!(p.ganztags))]
}

fn gast_json(g: &Gast) -> Value {
    let mut p = json!({
        "@type": "Participant",
        "calendarAddress": format!("mailto:{}", g.wer.adresse.trim()),
        "roles": rollen(g.rolle),
        "participationStatus": "needs-action",
        "expectReply": true,
    });
    if !g.wer.name.is_empty() {
        p["name"] = json!(g.wer.name);
    }
    if g.rolle == Rolle::Raum {
        p["kind"] = json!("resource");
    }
    p
}

fn rollen(r: Rolle) -> Value {
    if r == Rolle::Kann { json!({"attendee": true, "optional": true}) } else { json!({"attendee": true}) }
}

/// Was dieser Plan am Termin setzt. Mit `vorher` nur, was sich geändert hat, der Rest bleibt, wie er ist.
fn felder(n: &Planung, vorher: Option<&Planung>, zone: Zone) -> Erg<Map<String, Value>> {
    let mut aus = Map::new();
    let anders = |gleich: fn(&Planung, &Planung) -> bool| vorher.is_none_or(|v| !gleich(v, n));
    if anders(|a, b| a.titel == b.titel) {
        aus.insert("title".into(), json!(n.titel.trim()));
    }
    if anders(|a, b| a.text == b.text) {
        aus.insert("description".into(), json!(n.text));
        aus.insert("descriptionContentType".into(), json!("text/plain"));
    }
    if anders(|a, b| a.ort == b.ort) {
        let ort = n.ort.trim();
        let ort = if ort.is_empty() { Value::Null } else { json!({"1": {"@type": "Location", "name": ort}}) };
        aus.insert("locations".into(), ort);
    }
    if anders(|a, b| (a.von, a.bis, a.ganztags) == (b.von, b.bis, b.ganztags)) {
        aus.extend(wann(n, zone).map(|(k, v)| (k.to_string(), v)));
    }
    if anders(|a, b| a.privat == b.privat) {
        aus.insert("privacy".into(), json!(if n.privat { "private" } else { "public" }));
    }
    if anders(|a, b| a.erinnerung == b.erinnerung) {
        let a = n.erinnerung.map(|m| {
            json!({"1": {"@type": "Alert", "action": "display", "trigger": {"@type": "OffsetTrigger", "offset": format!("-PT{m}M")}}})
        });
        aus.insert("alerts".into(), json!(a));
    }
    if anders(|a, b| a.zeigen == b.zeigen) {
        let (wie, wort) = match n.zeigen {
            Lage::Frei => ("free", None),
            Lage::Vorbehalt => ("tentative", None),
            Lage::Beschaeftigt => ("busy", None),
            Lage::Abwesend => ("busy", Some(ABWESEND)),
            Lage::Anderswo => ("free", Some(ANDERSWO)),
        };
        aus.insert("freeBusyStatus".into(), json!(wie));
        aus.insert("keywords".into(), wort.map_or(Value::Null, |w| json!({w: true})));
    }
    if let Some(s) = n.serie.as_ref().filter(|_| vorher.is_none_or(|v| n.takt_neu(v))) {
        aus.insert("recurrenceRule".into(), serie_json(s)?);
        // Einzeln geänderte Tage gehören zum alten Takt.
        aus.insert("recurrenceOverrides".into(), Value::Null);
    }
    if vorher.is_none() {
        // Leeres gar nicht erst mitschicken.
        aus.retain(|_, v| !v.is_null() && *v != "");
        aus.insert("@type".into(), json!("Event"));
    }
    Ok(aus)
}

/// Bricht es beim Schreiben ab, weiß niemand, ob es ankam. Dann nie so tun, als wäre nichts passiert.
fn ungewiss(f: Fehler) -> Fehler {
    match f {
        Fehler::Netz(s) | Fehler::Antwort(s) => Fehler::Netz(tf!(
            "{}. Vielleicht ist es trotzdem angekommen. Sieh nach, bevor du es noch einmal versuchst.",
            s.trim_end_matches('.')
        )),
        f => f,
    }
}

/// Ein Termin, so wie er gerade auf dem Server steht.
struct Frisch {
    details: Details,
    roh: Value,
    konto: String,
}

impl Jmap {
    /// Das Konto, dessen Kalender zu diesem Postfach gehört.
    fn kalender_zu(&self, konto: &str) -> Erg<String> {
        let hat = |k: &&Konto| k.id == konto && k.kann.iter().any(|b| b == KALENDER);
        match self.alle.iter().find(hat) {
            Some(k) => Ok(k.id.clone()),
            None => self.konto(KALENDER, t!("Kalender")),
        }
    }

    /// Unter welcher Adresse dieses Konto eingeladen wird.
    fn wer_in(&self, konto: &str) -> String {
        let fremd = self.alle.iter().find(|k| k.id == konto && !k.eigen);
        fremd.map_or(&self.name, |k| &k.name).clone()
    }

    pub(super) fn haupt(&mut self, konto: &str) -> Erg<String> {
        let eigen = self.konten[KALENDER] == konto;
        if let Some(k) = self.kalender.clone().filter(|_| eigen) {
            return Ok(k);
        }
        let gefragt = json!({"accountId": konto, "ids": null, "properties": ["id", "isDefault", "myRights"]});
        let a = self.rufen(&[KALENDER], &[("Calendar/get", gefragt)])?;
        let alle = liste(&a[0]["list"]);
        let k = alle.iter().find(|k| k["isDefault"] == true).or(alle.first()).map(|k| text(k, "id").to_string());
        let k = k.ok_or_else(|| Fehler::Fehlt(t!("In diesem Konto gibt es keinen Kalender.").into()))?;
        if eigen {
            self.kalender = Some(k.clone());
        }
        Ok(k)
    }

    pub(super) fn termine_in(&mut self, k: &str, von: Datum, bis: Datum) -> Erg<Vec<Eintrag>> {
        let zone = self.zone;
        let fremd = self.konten[KALENDER] != k;
        let ich = self.wer_in(k);
        // Der Filter rechnet ohne eigene Zone in UTC, darum die Grenzen auch.
        let grenze = |d| Zeit::neu(d, 0).als_utc(zone).trim_end_matches('Z').to_string();
        let mut aus: Vec<Eintrag> = Vec::new();
        let mut ab = 0;
        loop {
            let a = self.rufen(
                &[KALENDER],
                &[
                    (
                        "CalendarEvent/query",
                        json!({"accountId": k, "filter": {"after": grenze(von), "before": grenze(bis)}, "expandRecurrences": true, "timeZone": "Etc/UTC", "sort": [{"property": "start", "isAscending": true}], "position": ab, "limit": 250}),
                    ),
                    (
                        "CalendarEvent/get",
                        json!({"accountId": k, "#ids": {"resultOf": "0", "name": "CalendarEvent/query", "path": "/ids"}, "properties": FELDER}),
                    ),
                ],
            )?;
            let ids = liste(&a[0]["ids"]).len();
            // Auch Aufgaben liegen im Kalender.
            let termin = |t: &&Value| t["status"] != "cancelled" && t["@type"] != "Task";
            aus.extend(liste(&a[1]["list"]).iter().filter(termin).filter_map(|t| eintrag(t, &ich, fremd, zone)));
            ab += ids;
            if ids < 250 {
                break;
            }
        }
        for e in aus.iter_mut().filter(|e| !e.id.is_empty()) {
            e.id = self.mit_konto(k, &e.id);
        }
        // Ganze Tage hängen an keiner Zone, der Filter kann den Tag davor oder danach mitbringen.
        aus.retain(|e| e.von.tag < bis && e.bis > Zeit::neu(von, 0));
        aus.sort_by_key(|e| (e.von, e.bis));
        Ok(aus)
    }

    fn details(&self, t: &Value, ich: &str, darf: (bool, bool)) -> Erg<Details> {
        let (von, bis, ganztags) = zeiten(t, self.zone).ok_or_else(|| Fehler::Antwort(t!("ein Termin ohne Uhrzeit").into()))?;
        let leitet = leiter(t);
        let ist_leiter = |a: &str| leitet.as_ref().is_some_and(|l| l.eq_ignore_ascii_case(a));
        let gaeste = teilnehmer(t).filter(|(_, p)| !ist_leiter(&adresse(p, "calendarAddress"))).map(|(_, p)| Gast {
            wer: Wer { name: text(p, "name").into(), adresse: adresse(p, "calendarAddress") },
            rolle: if matches!(text(p, "kind"), "resource" | "location") {
                Rolle::Raum
            } else if p["roles"]["optional"] == true {
                Rolle::Kann
            } else {
                Rolle::Muss
            },
            zusage: zusage(p),
        });
        let beschreibung = text(t, "description");
        let als_html = text(t, "descriptionContentType").eq_ignore_ascii_case("text/html");
        let beschreibung = if als_html { html::als_text(beschreibung) } else { beschreibung.replace("\r\n", "\n") };
        let plan = Planung {
            titel: text(t, "title").trim().into(),
            ort: ort(t),
            text: beschreibung.trim_end().into(),
            von,
            bis,
            ganztags,
            gaeste: gaeste.collect(),
            zeigen: lage(t),
            erinnerung: erinnerung(t),
            privat: matches!(text(t, "privacy"), "private" | "secret"),
            serie: serie_lesen(&t["recurrenceRule"], von.tag, self.zone),
            kalender: 0,
            wo: String::new(),
        };
        let name = teilnehmer(t).find(|(_, p)| ist_leiter(&adresse(p, "calendarAddress"))).map_or("", |(_, p)| text(p, "name"));
        Ok(Details {
            in_serie: plan.serie.is_some() || t["baseEventId"].is_string(),
            plan,
            ich_leite: leitet.is_none() || ist_leiter(ich),
            organisator: leitet.map(|l| Wer { name: name.into(), adresse: l }),
            meine: mein_eintrag(t, ich).map_or(Zusage::Offen, |(_, p)| zusage(p)),
            abgesagt: t["status"] == "cancelled",
            darf_aendern: darf.0,
            darf_loeschen: darf.1,
            nur_lesen: None,
            in_den_korb: true,
        })
    }

    fn frisch(&mut self, id: &str) -> Erg<Frisch> {
        let (konto, id) = self.trennen(KALENDER, id)?;
        if let Some(blob) = id.strip_prefix(IN_MAIL) {
            let roh = self.aus_mail(&konto, blob)?.ok_or_else(weg)?;
            return Ok(Frisch { details: self.details(&roh, &self.wer_in(&konto), (true, true))?, roh, konto });
        }
        let mut rufe = vec![("CalendarEvent/get", json!({"accountId": konto, "ids": [id], "properties": FELDER}))];
        let fremd = self.konten[KALENDER] != *konto;
        if fremd {
            rufe.push(("Calendar/get", json!({"accountId": konto, "ids": null, "properties": ["myRights"]})));
        }
        let a = self.rufen(&[KALENDER], &rufe)?;
        let roh = a[0]["list"].get(0).cloned().ok_or_else(weg)?;
        let recht = |n: &str| !fremd || liste(&a[1]["list"]).iter().any(|k| k["myRights"][n] == true);
        let darf = (recht("mayWriteAll"), recht("mayWriteAll"));
        Ok(Frisch { details: self.details(&roh, &self.wer_in(&konto), darf)?, roh, konto })
    }

    /// Der Termin selbst oder die Serie, zu der er gehört.
    fn gemeint(&mut self, id: &str, umfang: Umfang) -> Erg<Frisch> {
        let f = self.frisch(id)?;
        match f.roh["baseEventId"].as_str() {
            Some(b) if umfang == Umfang::Alle && f.roh["id"] != b => {
                let b = format!("{}/{b}", f.konto);
                self.frisch(&b)
            }
            _ => Ok(f),
        }
    }

    pub(super) fn termin_holen(&mut self, id: &str) -> Erg<Details> {
        let mut d = self.frisch(id)?.details;
        if d.in_serie && d.plan.serie.is_none() {
            // Das Muster steht nur an der Serie. Kommt es nicht, ist der Termin trotzdem zu lesen.
            d.plan.serie = self.gemeint(id, Umfang::Alle).ok().and_then(|f| f.details.plan.serie);
        }
        Ok(d)
    }

    /// Liest eine Einladung direkt aus der Mail.
    fn aus_mail(&mut self, konto: &str, blob: &str) -> Erg<Option<Value>> {
        let gefragt = json!({"accountId": konto, "blobIds": [blob]});
        let a = self.rufen(&[KALENDER, LESBAR], &[("CalendarEvent/parse", gefragt)])?;
        let da = &a[0]["parsed"][blob];
        let mut t = da.get(0).unwrap_or(da).clone();
        if !t.is_object() {
            return Ok(None);
        }
        // Hier stehen nur Ortszeit und Zone. Ohne UTC gälte die fremde Uhrzeit als hiesige.
        if let Some(utc) =
            t["timeZone"].as_str().filter(|z| *z != iana()).and_then(|z| crate::zeit::aus_zone(text(&t, "start"), z))
        {
            let lang = dauer(text(&t, "duration")).unwrap_or(0);
            t["utcStart"] = json!(iso(utc) + "Z");
            t["utcEnd"] = json!(iso(utc.plus(lang)) + "Z");
        }
        Ok(Some(t))
    }

    /// Der Termin zu einer Einladung oder Absage. Kommt er nicht, ist die Mail trotzdem zu lesen.
    pub(super) fn einladung(&mut self, konto: &str, blob: &str) -> Option<Einladung> {
        let t = self.aus_mail(konto, blob).ok()??;
        let art = text(&t, "method").to_lowercase();
        if !matches!(art.as_str(), "request" | "cancel") {
            return None;
        }
        let dort = self.kalender_zu(konto).ok()?;
        let gefragt = json!({"accountId": dort, "filter": {"uid": t["uid"]}});
        let da = self.rufen(&[KALENDER], &[("CalendarEvent/query", gefragt)]).ok();
        let da = da.and_then(|a| a[0]["ids"].get(0)?.as_str().map(String::from));
        let (d, id) = match da {
            Some(id) => {
                let id = self.mit_konto(&dort, &id);
                (self.frisch(&id).ok()?.details, id)
            }
            // Weitergeleitete Einladungen trägt der Server nicht selbst ein. Das macht die App bei der Antwort.
            None if konto == dort => {
                (self.details(&t, &self.wer_in(konto), (true, true)).ok()?, self.mit_konto(konto, &format!("{IN_MAIL}{blob}")))
            }
            None => return None,
        };
        let mut e = d.einladung(id);
        e.abgesagt |= art == "cancel";
        Some(e)
    }

    fn setzen(&mut self, konto: &str, melden: bool, was: &str, inhalt: Value) -> Erg<()> {
        let ruf = json!({"accountId": konto, "sendSchedulingMessages": melden, was: inhalt});
        self.tun(&[KALENDER], &[("CalendarEvent/set", ruf)]).map_err(ungewiss).map(|_| ())
    }

    /// Trägt mich als den ein, der einlädt.
    fn mit_mir(&self) -> Value {
        json!({
            "@type": "Participant",
            "calendarAddress": format!("mailto:{}", self.name),
            "roles": {"owner": true, "attendee": true},
            "participationStatus": "accepted",
        })
    }

    /// Das Konto, dem dieser Kalender gehört, wenn man dort etwas eintragen darf.
    fn fremder_kalender(&mut self, adresse: &str) -> Erg<String> {
        let konto = self.konto_von(adresse).map(|k| k.id.clone()).ok_or_else(nicht_dort)?;
        let dort = self.haupt(&konto)?;
        let gefragt = json!({"accountId": konto, "ids": [dort], "properties": ["myRights"]});
        let a = self.rufen(&[KALENDER], &[("Calendar/get", gefragt)])?;
        let recht = |n: &str| a[0]["list"][0]["myRights"][n] == true;
        if recht("mayWriteAll") || recht("mayWriteOwn") { Ok(konto) } else { Err(nicht_dort()) }
    }

    pub(super) fn termin_aendern(&mut self, was: &Tun) -> Erg<()> {
        match was {
            Tun::Anlegen(p) => {
                let konto = if p.wo.is_empty() { self.konto(KALENDER, t!("Kalender"))? } else { self.fremder_kalender(&p.wo)? };
                let mut neu = felder(p, None, self.zone)?;
                neu.insert("calendarIds".into(), json!({self.haupt(&konto)?: true}));
                if !p.gaeste.is_empty() {
                    let mut alle = json!({"ich": self.mit_mir()});
                    for (i, g) in p.gaeste.iter().enumerate() {
                        alle[format!("g{i}")] = gast_json(g);
                    }
                    neu.insert("participants".into(), alle);
                    neu.insert("organizerCalendarAddress".into(), json!(format!("mailto:{}", self.name)));
                }
                self.setzen(&konto, p.versand(None) != Versand::Niemand, "create", json!({"t": neu}))
            }
            Tun::Aendern { id, umfang, vorher, neu } => self.termin_neu(id, *umfang, vorher, neu),
            Tun::Loeschen { id, umfang, absagen } => {
                let f = self.gemeint(id, *umfang)?;
                // Sonst verschwände der Termin, und die Gäste erführen es nicht.
                if !*absagen && f.details.ich_leite && !f.details.plan.gaeste.is_empty() {
                    return Err(geaendert());
                }
                self.setzen(&f.konto, *absagen, "destroy", json!([f.roh["id"]]))
            }
            Tun::Antworten { id, umfang, zusage, text, vorschlag } => self.antworten(id, *umfang, *zusage, text, *vorschlag),
            Tun::Weiterleiten { id, an, text } => self.weiterleiten(id, an, text),
        }
    }

    fn termin_neu(&mut self, id: &str, umfang: Umfang, vorher: &Planung, neu: &Planung) -> Erg<()> {
        let mut f = self.frisch(id)?;
        if !f.details.plan.kern_gleich(vorher) {
            return Err(geaendert());
        }
        let (mut alt, mut neu) = (vorher.clone(), neu.clone());
        if umfang == Umfang::Alle {
            f = self.gemeint(id, Umfang::Alle)?;
            auf_serie(&mut alt, &mut neu, &f.details.plan)?;
        }
        // Kam inzwischen jemand dazu oder ging weg, soll man das erst sehen.
        let rollen_ = [Rolle::Muss, Rolle::Kann, Rolle::Raum];
        if rollen_.iter().any(|r| !alt.gaeste_gleich(&neu, *r) && !alt.gaeste_gleich(&f.details.plan, *r)) {
            return Err(geaendert());
        }
        let mut aus = felder(&neu, Some(&alt), self.zone)?;
        self.gaeste_neu(&f, &alt, &neu, &mut aus);
        if aus.is_empty() {
            return Ok(());
        }
        let melden = neu.versand(Some(&alt)) != Versand::Niemand;
        self.setzen(&f.konto, melden, "update", json!({text(&f.roh, "id"): aus}))
    }

    /// Je Gast eine eigene Änderung. So gehen Antworten, die gerade eintreffen, nicht verloren.
    /// Wen jemand anderes inzwischen einlud, den fasst das hier nicht an.
    fn gaeste_neu(&self, f: &Frisch, alt: &Planung, neu: &Planung, aus: &mut Map<String, Value>) {
        let gleich = |p: &Value, g: &Gast| adresse(p, "calendarAddress").eq_ignore_ascii_case(&g.wer.adresse);
        let leitet = leiter(&f.roh);
        let da: Vec<_> = teilnehmer(&f.roh)
            .filter(|(_, p)| !leitet.as_ref().is_some_and(|l| l.eq_ignore_ascii_case(&adresse(p, "calendarAddress"))))
            .collect();
        for (k, p) in &da {
            let pfad = format!("participants/{}", schluessel(k));
            match neu.gaeste.iter().find(|g| gleich(p, g)) {
                None => {
                    if alt.gaeste.iter().any(|a| gleich(p, a)) {
                        aus.insert(pfad, Value::Null);
                    }
                }
                Some(g) => {
                    let alt = f.details.plan.gaeste.iter().find(|a| gleich(p, a));
                    if alt.is_some_and(|a| a.rolle != g.rolle) {
                        aus.insert(format!("{pfad}/roles"), rollen(g.rolle));
                        aus.insert(format!("{pfad}/kind"), if g.rolle == Rolle::Raum { json!("resource") } else { Value::Null });
                    }
                }
            }
        }
        let dazu: Vec<_> = neu
            .gaeste
            .iter()
            .filter(|g| !da.iter().any(|(_, p)| gleich(p, g)))
            .filter(|g| !alt.gaeste.iter().any(|a| a.wer.adresse.eq_ignore_ascii_case(&g.wer.adresse)))
            .collect();
        if dazu.is_empty() {
            return;
        }
        if f.roh["participants"].is_object() {
            let frei = (0..).map(|i| format!("g{i}")).filter(|k| f.roh["participants"][k.as_str()].is_null());
            aus.extend(frei.zip(dazu).map(|(k, g)| (format!("participants/{k}"), gast_json(g))));
        } else {
            let mut alle = json!({"ich": self.mit_mir()});
            for (i, g) in dazu.into_iter().enumerate() {
                alle[format!("g{i}")] = gast_json(g);
            }
            aus.insert("participants".into(), alle);
            aus.insert("organizerCalendarAddress".into(), json!(format!("mailto:{}", self.name)));
        }
    }

    fn antworten(&mut self, id: &str, umfang: Umfang, zusage: Zusage, text_: &str, vorschlag: Option<Spanne>) -> Erg<()> {
        let (wie, wort) = match zusage {
            Zusage::Ja => ("accepted", t!("Zugesagt")),
            Zusage::Vorbehalt => ("tentative", t!("Mit Vorbehalt")),
            Zusage::Nein => ("declined", t!("Abgelehnt")),
            Zusage::Offen => return Err(Fehler::Fehlt(t!("Eine Antwort lässt sich nicht zurücknehmen.").into())),
        };
        let mut f = self.gemeint(id, umfang)?;
        if f.details.abgesagt {
            return Err(Fehler::Fehlt(t!("Der Termin wurde abgesagt.").into()));
        }
        if f.details.ich_leite {
            return Err(Fehler::Fehlt(t!("Das ist dein eigener Termin.").into()));
        }
        let ich = self.wer_in(&f.konto);
        let meiner = mein_eintrag(&f.roh, &ich).map(|(k, _)| k.clone());
        let neu = |wie: &str| json!({"@type": "Participant", "calendarAddress": format!("mailto:{ich}"), "roles": {"attendee": true}, "participationStatus": wie});
        if f.roh["id"].is_string() {
            let was = match meiner {
                Some(k) => json!({format!("participants/{}/participationStatus", schluessel(&k)): wie}),
                None => json!({"participants/ich": neu(wie)}),
            };
            self.setzen(&f.konto, true, "update", json!({text(&f.roh, "id"): was}))?;
        } else {
            // Steht noch in keinem Kalender: mit der Antwort eintragen.
            let kalender = self.haupt(&f.konto)?;
            let o = f.roh.as_object_mut().ok_or_else(weg)?;
            let ohne =
                ["id", "baseEventId", "method", "isDraft", "isOrigin", "created", "updated", "sequence", "utcStart", "utcEnd"];
            o.retain(|k, v| !v.is_null() && !ohne.contains(&k.as_str()));
            o.insert("calendarIds".into(), json!({kalender: true}));
            match meiner {
                Some(k) => o["participants"][&k]["participationStatus"] = json!(wie),
                None => o["participants"]["ich"] = neu(wie),
            }
            self.setzen(&f.konto, true, "create", json!({"t": f.roh}))?;
        }
        let mut brief = text_.trim().to_string();
        if let Some((von, bis)) = vorschlag {
            let zeit = Details {
                plan: Planung { von, bis, ganztags: false, ..f.details.plan.clone() },
                in_serie: false,
                ..f.details.clone()
            };
            brief = tf!("Mein Vorschlag: {}\n\n{brief}", zeit.einladung(String::new()).wann; brief).trim_end().into();
        }
        // Der Server schickt nur die Antwort selbst. Was man dazu schreibt, geht als Mail hinterher.
        match f.details.organisator {
            Some(l) if !brief.is_empty() => {
                self.dazu_schreiben(vec![l.adresse], format!("{wort}: {}", f.details.plan.titel), brief)
            }
            _ => Ok(()),
        }
    }

    fn dazu_schreiben(&mut self, an: Vec<String>, betreff: String, text: String) -> Erg<()> {
        let r = self.hinaus(&Ausgang { an, betreff, text, ..Ausgang::default() }, true);
        r.map_err(|f| Fehler::Fehlt(tf!("Der Termin ist erledigt, aber dein Text ging nicht hinaus. {}", f.text())))
    }

    fn weiterleiten(&mut self, id: &str, an: &[String], text_: &str) -> Erg<()> {
        let f = self.gemeint(id, Umfang::Alle)?;
        let p = &f.details.plan;
        if f.details.ich_leite {
            let mut neu = p.clone();
            for a in an.iter().filter(|a| !p.gaeste.iter().any(|g| g.wer.adresse.eq_ignore_ascii_case(a))) {
                neu.gaeste.push(Gast::neu(Wer::from(a.trim().to_string()), Rolle::Muss));
            }
            let mut aus = Map::new();
            self.gaeste_neu(&f, p, &neu, &mut aus);
            if !aus.is_empty() {
                self.setzen(&f.konto, true, "update", json!({text(&f.roh, "id"): aus}))?;
            }
            return match text_.trim() {
                "" => Ok(()),
                t => self.dazu_schreiben(an.to_vec(), p.titel.clone(), t.into()),
            };
        }
        let ics = match f.roh["id"].is_string() {
            true => self.ics_zu(text(&f.roh, "uid"))?,
            false => {
                let (k, blob) = self.trennen(KALENDER, id)?;
                String::from_utf8_lossy(&self.herunterladen(&k, blob.trim_start_matches(IN_MAIL))?).into_owned()
            }
        };
        let wann = f.details.einladung(String::new()).wann;
        let brief = [text_.trim(), &p.titel, &wann, &p.ort].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join("\n");
        let mime = dav::einladung_weiter(&self.name, an, &tf!("WG: {}", p.titel), &brief, &ics);
        self.roh_senden(an, &mime).map_err(ungewiss)
    }

    pub(super) fn raeume_holen(&mut self) -> Erg<Vec<Raum>> {
        let k = self.konto(PERSONEN, t!("Räume"))?;
        let a = self.rufen(
            &[PERSONEN],
            &[
                ("Principal/query", json!({"accountId": k, "filter": {"type": "location"}, "limit": 250})),
                (
                    "Principal/get",
                    json!({"accountId": k, "#ids": {"resultOf": "0", "name": "Principal/query", "path": "/ids"}, "properties": ["id", "name", "description", "email"]}),
                ),
            ],
        )?;
        let mut aus: Vec<Raum> = liste(&a[1]["list"])
            .iter()
            .map(|r| Raum {
                id: text(r, "id").into(),
                name: [text(r, "description"), text(r, "name")].into_iter().find(|s| !s.is_empty()).unwrap_or("").into(),
                adresse: text(r, "email").into(),
                info: String::new(),
            })
            .collect();
        if aus.is_empty() {
            return Err(Fehler::Fehlt(t!("Der Server zeigt diesem Konto keine Räume.").into()));
        }
        aus.sort_by_cached_key(|r| r.name.to_lowercase());
        Ok(aus)
    }

    pub(super) fn person_id(&mut self, adresse: &str) -> Erg<String> {
        let k = self.konto(PERSONEN, t!("Personen"))?;
        let gefragt = json!({"accountId": k, "filter": {"email": adresse}, "limit": 2});
        let a = self.rufen(&[PERSONEN], &[("Principal/query", gefragt)])?;
        let id = a[0]["ids"].get(0).and_then(Value::as_str).map(String::from);
        id.ok_or_else(|| Fehler::Fehlt(t!("Diese Person kennt der Server nicht.").into()))
    }

    /// Wann jemand oder ein Raum belegt ist und, wenn der Server es verrät, womit.
    pub(super) fn verfuegbar(&mut self, id: &str, von: Datum, bis: Datum) -> Erg<Vec<(Spanne, Lage, String)>> {
        let k = self.konto(PERSONEN, t!("Personen"))?;
        let zone = self.zone;
        let a = self.rufen(
            &[PERSONEN, KALENDER, FREI],
            &[(
                "Principal/getAvailability",
                json!({"accountId": k, "id": id, "utcStart": Zeit::neu(von, 0).als_utc(zone), "utcEnd": Zeit::neu(bis, 0).als_utc(zone), "showDetails": true, "eventProperties": ["title", "privacy", "keywords"]}),
            )],
        )?;
        let l = a[0]["list"].as_array().ok_or_else(|| Fehler::Antwort(t!("keine Zeiten").into()))?;
        let mut aus = l
            .iter()
            .map(|b| {
                let e = &b["event"];
                let lage = match (lage(e), text(b, "busyStatus")) {
                    (l @ Lage::Abwesend, _) => l,
                    (_, "tentative") => Lage::Vorbehalt,
                    (_, "unavailable") => Lage::Abwesend,
                    _ => Lage::Beschaeftigt,
                };
                let offen = !matches!(text(e, "privacy"), "private" | "secret");
                let titel = if offen { text(e, "title").trim() } else { "" };
                Some(((lokal(text(b, "utcStart"), zone)?, lokal(text(b, "utcEnd"), zone)?), lage, titel.to_string()))
            })
            .collect::<Option<Vec<_>>>()
            .ok_or_else(|| Fehler::Antwort(t!("Zeiten nicht lesbar").into()))?;
        aus.sort_by_key(|(s, ..)| *s);
        Ok(aus)
    }
}
