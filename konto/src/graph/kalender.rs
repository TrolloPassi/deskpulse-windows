//! Termine: ansehen, anlegen, ändern, absagen, zusagen. Einladungen und Antworten verschickt Microsoft selbst.

use super::*;
use crate::{
    Eintrag, Spanne,
    termin::{Details, Gast, Planung, Rolle, Tun, Umfang, Zusage, auf_serie, geaendert, nicht_dort, weg},
    zeit::{aus_zone, ganzer_tag, iana, iso},
};
use deskpulse_kern::{
    frei::{Lage, Zeitraum},
    mail::Einladung,
    serie::{Ende, Serie, Takt},
};

const TAGE: [&str; 7] = ["monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday"];
const STELLEN: [&str; 5] = ["first", "second", "third", "fourth", "last"];
const LISTE: &str = "id,subject,location,start,end,isAllDay,type,seriesMasterId,responseStatus,isOrganizer,isCancelled,isReminderOn,reminderMinutesBeforeStart";
const ALLES: &str = "id,subject,location,start,end,isAllDay,type,seriesMasterId,responseStatus,isOrganizer,isCancelled,isReminderOn,reminderMinutesBeforeStart,showAs,sensitivity,attendees,organizer,body,recurrence";

/// Zeit und Zone stehen getrennt da. Meist ist es UTC.
pub(super) fn punkt(v: &Value, zone: Zone) -> Option<Zeit> {
    let (wann, wo) = (text(v, "dateTime").trim_end_matches('Z'), text(v, "timeZone"));
    if wo.is_empty() || wo.eq_ignore_ascii_case("UTC") {
        return lokal(&format!("{wann}Z"), zone);
    }
    match aus_zone(wann, wo) {
        Some(utc) => lokal(&(iso(utc) + "Z"), zone),
        None => lokal(wann, zone),
    }
}

fn zeiten(e: &Value, zone: Zone) -> Option<(Zeit, Zeit, bool)> {
    if e["isAllDay"] == true {
        let tag = |n: &str| ganzer_tag(text(&e[n], "dateTime"), zone).map(|d| Zeit::neu(d, 0));
        return Some((tag("start")?, tag("end")?, true));
    }
    Some((punkt(&e["start"], zone)?, punkt(&e["end"], zone)?, false))
}

fn zusage(v: &Value) -> Zusage {
    match text(v, "response") {
        "accepted" | "organizer" => Zusage::Ja,
        "tentativelyAccepted" => Zusage::Vorbehalt,
        "declined" => Zusage::Nein,
        _ => Zusage::Offen,
    }
}

fn erinnerung(e: &Value) -> Option<u32> {
    (e["isReminderOn"] == true).then(|| e["reminderMinutesBeforeStart"].as_u64())??.try_into().ok()
}

fn eintrag(e: &Value, zone: Zone) -> Option<Eintrag> {
    let (von, bis, ganztags) = zeiten(e, zone)?;
    let meins = zusage(&e["responseStatus"]);
    let leite = e["isOrganizer"] == true;
    // Abgesagt heißt auch bei Outlook: nicht mehr im Kalender.
    if !leite && meins == Zusage::Nein {
        return None;
    }
    Some(Eintrag {
        id: text(e, "id").into(),
        titel: text(e, "subject").into(),
        ort: text(&e["location"], "displayName").into(),
        von,
        bis,
        ganztags,
        serie: !matches!(text(e, "type"), "" | "singleInstance"),
        offen: !leite && text(&e["responseStatus"], "response") == "notResponded",
        erinnerung: erinnerung(e),
    })
}

fn lage(wort: &str) -> Lage {
    match wort {
        "free" => Lage::Frei,
        "tentative" => Lage::Vorbehalt,
        "oof" => Lage::Abwesend,
        "workingElsewhere" => Lage::Anderswo,
        _ => Lage::Beschaeftigt,
    }
}

fn serie_lesen(r: &Value) -> Option<Serie> {
    let (p, g) = (&r["pattern"], &r["range"]);
    if !p.is_object() {
        return None;
    }
    let alle = p["interval"].as_u64().unwrap_or(1).max(1) as u32;
    let mut tage: Vec<usize> =
        liste(&p["daysOfWeek"]).iter().filter_map(|t| TAGE.iter().position(|x| t.as_str() == Some(x))).collect();
    tage.sort();
    let (tag, monat) = (zahl(p, "dayOfMonth") as u32, zahl(p, "month") as u32);
    let takt = match (text(p, "type"), tage.as_slice()) {
        ("daily", _) => Takt::Tage(alle),
        ("weekly", t) if !t.is_empty() => Takt::Wochen(alle, tage),
        ("absoluteMonthly", _) => Takt::Monate(alle, tag),
        ("relativeMonthly", [t]) => match STELLEN.iter().position(|s| *s == text(p, "index")) {
            Some(i) => Takt::MonateAm(alle, i as u32 + 1, *t),
            None => Takt::Anders,
        },
        ("absoluteYearly", _) if alle == 1 => Takt::Jahre(monat, tag),
        _ => Takt::Anders,
    };
    let ende = match text(g, "type") {
        "numbered" => Ende::Nach(zahl(g, "numberOfOccurrences") as u32),
        "endDate" => lokal(&format!("{}T00:00:00", text(g, "endDate")), |_| 0).map_or(Ende::Nie, |z| Ende::Am(z.tag)),
        _ => Ende::Nie,
    };
    Some(Serie { takt, ende })
}

fn serie_json(s: &Serie, ab: Datum) -> Erg<Value> {
    let tag = |d: Datum| iso(Zeit::neu(d, 0))[..10].to_string();
    let p = match &s.takt {
        Takt::Tage(n) => json!({"type": "daily", "interval": n}),
        Takt::Wochen(n, t) => {
            let t: Vec<_> = t.iter().filter_map(|t| TAGE.get(*t)).collect();
            json!({"type": "weekly", "interval": n, "daysOfWeek": t, "firstDayOfWeek": "monday"})
        }
        Takt::Monate(n, t) => json!({"type": "absoluteMonthly", "interval": n, "dayOfMonth": t}),
        Takt::Jahre(m, t) => json!({"type": "absoluteYearly", "interval": 1, "month": m, "dayOfMonth": t}),
        Takt::MonateAm(..) | Takt::Anders => return Err(Fehler::Fehlt(t!("So eine Serie legt die App nicht an.").into())),
    };
    let mut g = json!({"startDate": tag(ab), "recurrenceTimeZone": iana()});
    match s.ende {
        Ende::Nie => g["type"] = json!("noEnd"),
        Ende::Am(d) => {
            g["type"] = json!("endDate");
            g["endDate"] = json!(tag(d));
        }
        Ende::Nach(n) => {
            g["type"] = json!("numbered");
            g["numberOfOccurrences"] = json!(n);
        }
    }
    Ok(json!({"pattern": p, "range": g}))
}

fn wann(z: Zeit) -> Value {
    json!({"dateTime": iso(z), "timeZone": iana()})
}

fn rolle(r: Rolle) -> &'static str {
    match r {
        Rolle::Muss => "required",
        Rolle::Kann => "optional",
        Rolle::Raum => "resource",
    }
}

fn gast_json(g: &Gast) -> Value {
    let a = g.wer.adresse.trim();
    let name = if g.wer.name.is_empty() { a } else { &g.wer.name };
    json!({"type": rolle(g.rolle), "emailAddress": {"address": a, "name": name}})
}

/// Was dieser Plan am Termin setzt. Mit `vorher` nur, was sich geändert hat, der Rest bleibt, wie er ist.
fn felder(n: &Planung, vorher: Option<&Planung>) -> Erg<Value> {
    let mut aus = json!({});
    let anders = |gleich: fn(&Planung, &Planung) -> bool| vorher.is_none_or(|v| !gleich(v, n));
    if anders(|a, b| a.titel == b.titel) {
        aus["subject"] = json!(n.titel.trim());
    }
    if anders(|a, b| a.text == b.text) {
        aus["body"] = json!({"contentType": "text", "content": n.text});
    }
    if anders(|a, b| a.ort == b.ort) {
        aus["location"] = json!({"displayName": n.ort.trim()});
    }
    if anders(|a, b| (a.von, a.bis, a.ganztags) == (b.von, b.bis, b.ganztags)) {
        aus["isAllDay"] = json!(n.ganztags);
        aus["start"] = wann(n.von);
        aus["end"] = wann(n.bis);
    }
    if anders(|a, b| a.privat == b.privat) {
        aus["sensitivity"] = json!(if n.privat { "private" } else { "normal" });
    }
    if anders(|a, b| a.erinnerung == b.erinnerung) {
        aus["isReminderOn"] = json!(n.erinnerung.is_some());
        if let Some(m) = n.erinnerung {
            aus["reminderMinutesBeforeStart"] = json!(m);
        }
    }
    if anders(|a, b| a.zeigen == b.zeigen) {
        aus["showAs"] = json!(match n.zeigen {
            Lage::Frei => "free",
            Lage::Vorbehalt => "tentative",
            Lage::Beschaeftigt => "busy",
            Lage::Abwesend => "oof",
            Lage::Anderswo => "workingElsewhere",
        });
    }
    if let Some(s) = n.serie.as_ref().filter(|_| vorher.is_none_or(|v| n.takt_neu(v))) {
        aus["recurrence"] = serie_json(s, n.von.tag)?;
    }
    Ok(aus)
}

/// Die neue Gästeliste. Microsoft kennt sie nur im Ganzen, darum bleibt stehen, wen inzwischen jemand anderes einlud.
fn gaeste_neu(roh: &Value, alt: &Planung, neu: &Planung) -> Option<Value> {
    if [Rolle::Muss, Rolle::Kann, Rolle::Raum].iter().all(|r| neu.gaeste_gleich(alt, *r)) {
        return None;
    }
    let ist = |v: &Value, g: &Gast| person(v).adresse.eq_ignore_ascii_case(&g.wer.adresse);
    let da = liste(&roh["attendees"]);
    let mut aus: Vec<Value> = vec![];
    for v in da {
        match neu.gaeste.iter().find(|g| ist(v, g)) {
            Some(g) => {
                let mut v = v.clone();
                v["type"] = json!(rolle(g.rolle));
                aus.push(v);
            }
            None if alt.gaeste.iter().any(|g| ist(v, g)) => {}
            None => aus.push(v.clone()),
        }
    }
    aus.extend(neu.gaeste.iter().filter(|g| !da.iter().any(|v| ist(v, g))).map(gast_json));
    Some(json!(aus))
}

fn ereignis(id: &str) -> String {
    format!("{ICH}/events/{}", maskiert(id))
}

impl Graph {
    pub(super) fn termine_holen(&mut self, von: Datum, bis: Datum) -> Erg<Vec<Eintrag>> {
        let zone = self.zone;
        let grenze = |d| Zeit::neu(d, 0).als_utc(zone);
        let pfad = format!(
            "{ICH}/calendarView?startDateTime={}&endDateTime={}&$top=500&$select={LISTE}",
            maskiert(&grenze(von)),
            maskiert(&grenze(bis))
        );
        let da = self.alle(&pfad)?;
        let mut aus: Vec<_> = da.iter().filter(|e| e["isCancelled"] != true).filter_map(|e| eintrag(e, zone)).collect();
        // Ganze Tage hängen an keiner Zone, die Frage kann den Tag davor oder danach mitbringen.
        aus.retain(|e| e.von.tag < bis && e.bis > Zeit::neu(von, 0));
        aus.sort_by_key(|e| (e.von, e.bis));
        Ok(aus)
    }

    fn details(&self, e: &Value) -> Erg<Details> {
        let (von, bis, ganztags) = zeiten(e, self.zone).ok_or_else(|| Fehler::Antwort(t!("ein Termin ohne Uhrzeit").into()))?;
        let leitet = Some(person(&e["organizer"])).filter(|w| !w.adresse.is_empty());
        let ist_leiter = |a: &str| leitet.as_ref().is_some_and(|l| l.adresse.eq_ignore_ascii_case(a));
        let gaeste = liste(&e["attendees"]).iter().map(|v| Gast {
            wer: person(v),
            rolle: match text(v, "type") {
                "optional" => Rolle::Kann,
                "resource" => Rolle::Raum,
                _ => Rolle::Muss,
            },
            zusage: zusage(&v["status"]),
        });
        let (body, wie) = (text(&e["body"], "content"), text(&e["body"], "contentType"));
        let plan = Planung {
            titel: text(e, "subject").trim().into(),
            ort: text(&e["location"], "displayName").into(),
            text: if wie.eq_ignore_ascii_case("html") { html::als_text(body) } else { body.replace("\r\n", "\n") }
                .trim_end()
                .into(),
            von,
            bis,
            ganztags,
            gaeste: gaeste.filter(|g| !ist_leiter(&g.wer.adresse)).collect(),
            zeigen: lage(text(e, "showAs")),
            erinnerung: erinnerung(e),
            privat: matches!(text(e, "sensitivity"), "private" | "confidential"),
            serie: serie_lesen(&e["recurrence"]),
            kalender: 0,
            wo: String::new(),
        };
        Ok(Details {
            in_serie: !matches!(text(e, "type"), "" | "singleInstance"),
            plan,
            ich_leite: e["isOrganizer"] == true,
            organisator: leitet,
            meine: zusage(&e["responseStatus"]),
            abgesagt: e["isCancelled"] == true,
            darf_aendern: true,
            darf_loeschen: true,
            nur_lesen: None,
            in_den_korb: true,
        })
    }

    /// Der Termin, wie er gerade auf dem Server steht, oder die Serie, zu der er gehört.
    fn gemeint(&mut self, id: &str, umfang: Umfang) -> Erg<(Value, Details)> {
        let holen = |g: &mut Self, id: &str| {
            g.frage(&format!("{}?$select={ALLES}", ereignis(id))).map_err(|f| match f {
                Fehler::Fehlt(s) if s == t!("Das gibt es auf dem Server nicht mehr.") => weg(),
                f => f,
            })
        };
        let mut e = holen(self, id)?;
        if umfang == Umfang::Alle
            && let Some(serie) = e["seriesMasterId"].as_str().map(String::from)
        {
            e = holen(self, &serie)?;
        }
        let d = self.details(&e)?;
        Ok((e, d))
    }

    pub(super) fn termin_holen(&mut self, id: &str) -> Erg<Details> {
        let (_, mut d) = self.gemeint(id, Umfang::Dieser)?;
        if d.in_serie && d.plan.serie.is_none() {
            // Das Muster steht nur an der Serie. Kommt es nicht, ist der Termin trotzdem zu lesen.
            d.plan.serie = self.gemeint(id, Umfang::Alle).ok().and_then(|(_, d)| d.plan.serie);
        }
        Ok(d)
    }

    /// Der Termin zu einer Einladung oder Absage. Kommt er nicht, ist die Mail trotzdem zu lesen.
    pub(super) fn einladung(&mut self, mail: &str) -> Option<Einladung> {
        let art = "microsoft.graph.eventMessage";
        let pfad = format!("{}?$select=id,{art}/meetingMessageType&$expand={art}/event($select={ALLES})", mail_pfad(mail));
        let m = self.frage(&pfad).ok()?;
        let wie = text(&m, "meetingMessageType");
        if !matches!(wie, "meetingRequest" | "meetingCancelled") || !m["event"].is_object() {
            return None;
        }
        let mut e = self.details(&m["event"]).ok()?.einladung(text(&m["event"], "id").into());
        e.abgesagt |= wie == "meetingCancelled";
        Some(e)
    }

    fn post(&mut self, pfad: &str, was: Value) -> Erg<()> {
        self.ruf("POST", pfad, Some(&was)).map(|_| ()).map_err(schreiben::ungewiss)
    }

    pub(super) fn termin_aendern(&mut self, was: &Tun) -> Erg<()> {
        match was {
            Tun::Anlegen(p) => {
                if !p.wo.is_empty() {
                    return Err(nicht_dort());
                }
                let mut neu = felder(p, None)?;
                neu["attendees"] = p.gaeste.iter().map(gast_json).collect();
                self.post(&format!("{ICH}/events"), neu)
            }
            Tun::Aendern { id, umfang, vorher, neu } => self.termin_neu(id, *umfang, vorher, neu),
            Tun::Loeschen { id, umfang, absagen } => {
                let (e, d) = self.gemeint(id, *umfang)?;
                let gaeste = d.ich_leite && !d.plan.gaeste.is_empty();
                // Sonst verschwände der Termin, ohne dass jemand die Absage bestätigt hat.
                if gaeste && !*absagen {
                    return Err(geaendert());
                }
                let pfad = ereignis(text(&e, "id"));
                if gaeste {
                    return self.post(&format!("{pfad}/cancel"), json!({}));
                }
                self.ruf("DELETE", &pfad, None).map(|_| ()).map_err(schreiben::ungewiss)
            }
            Tun::Antworten { id, umfang, zusage, text, vorschlag } => self.antworten(id, *umfang, *zusage, text, *vorschlag),
            Tun::Weiterleiten { id, an, text: brief } => {
                let (e, _) = self.gemeint(id, Umfang::Alle)?;
                let was = json!({"toRecipients": schreiben::adressen(an), "comment": brief.trim()});
                self.post(&format!("{}/forward", ereignis(text(&e, "id"))), was)
            }
        }
    }

    fn termin_neu(&mut self, id: &str, umfang: Umfang, vorher: &Planung, neu: &Planung) -> Erg<()> {
        let (mut e, mut d) = self.gemeint(id, Umfang::Dieser)?;
        if !d.plan.kern_gleich(vorher) {
            return Err(geaendert());
        }
        let (mut alt, mut neu) = (vorher.clone(), neu.clone());
        if umfang == Umfang::Alle {
            (e, d) = self.gemeint(id, Umfang::Alle)?;
            auf_serie(&mut alt, &mut neu, &d.plan)?;
        }
        // Kam inzwischen jemand dazu oder ging weg, soll man das erst sehen.
        let rollen = [Rolle::Muss, Rolle::Kann, Rolle::Raum];
        if rollen.iter().any(|r| !alt.gaeste_gleich(&neu, *r) && !alt.gaeste_gleich(&d.plan, *r)) {
            return Err(geaendert());
        }
        let mut aus = felder(&neu, Some(&alt))?;
        if let Some(g) = gaeste_neu(&e, &alt, &neu) {
            aus["attendees"] = g;
        }
        if aus == json!({}) {
            return Ok(());
        }
        self.ruf("PATCH", &ereignis(text(&e, "id")), Some(&aus)).map(|_| ()).map_err(schreiben::ungewiss)
    }

    fn antworten(&mut self, id: &str, umfang: Umfang, zusage: Zusage, brief: &str, vorschlag: Option<Spanne>) -> Erg<()> {
        let wie = match zusage {
            Zusage::Ja => "accept",
            Zusage::Vorbehalt => "tentativelyAccept",
            Zusage::Nein => "decline",
            Zusage::Offen => return Err(Fehler::Fehlt(t!("Eine Antwort lässt sich nicht zurücknehmen.").into())),
        };
        let (e, d) = self.gemeint(id, umfang)?;
        if d.abgesagt {
            return Err(Fehler::Fehlt(t!("Der Termin wurde abgesagt.").into()));
        }
        if d.ich_leite {
            return Err(Fehler::Fehlt(t!("Das ist dein eigener Termin.").into()));
        }
        let mut brief = brief.trim().to_string();
        if let Some((von, bis)) = vorschlag {
            // Als Text, denn einen richtigen Vorschlag darf der Organisator verbieten.
            let zeit = Details { plan: Planung { von, bis, ganztags: false, ..d.plan.clone() }, in_serie: false, ..d };
            brief = tf!("Mein Vorschlag: {}\n\n{brief}", zeit.einladung(String::new()).wann; brief).trim_end().into();
        }
        self.post(&format!("{}/{wie}", ereignis(text(&e, "id"))), json!({"comment": brief, "sendResponse": true}))
    }

    /// Wann jemand aus der Firma beschäftigt ist. Bei privaten Konten gibt es das nicht.
    pub(super) fn verfuegbar(&mut self, adressen: &[&str], von: Datum, bis: Datum) -> Erg<Vec<Erg<Vec<Zeitraum>>>> {
        let zone = self.zone;
        let utc = |d| json!({"dateTime": Zeit::neu(d, 0).als_utc(zone).trim_end_matches('Z'), "timeZone": "UTC"});
        let was = json!({"schedules": adressen, "startTime": utc(von), "endTime": utc(bis)});
        let v = self.ruf("POST", &format!("{ICH}/calendar/getSchedule"), Some(&was))?;
        let da = liste(&v["value"]);
        let je = |a: &&str| -> Erg<Vec<Zeitraum>> {
            let s = da.iter().find(|s| text(s, "scheduleId").eq_ignore_ascii_case(a));
            let s = s.filter(|s| s["error"].is_null()).ok_or_else(|| Fehler::Antwort(t!("keine Zeiten").into()))?;
            let p = |z: Zeit| (z.tag, z.minute);
            let mut aus: Vec<_> = liste(&s["scheduleItems"])
                .iter()
                .map(|i| {
                    let (von, bis) = (punkt(&i["start"], zone)?, punkt(&i["end"], zone)?);
                    Some(Zeitraum { von: p(von), bis: p(bis), lage: lage(text(i, "status")) })
                })
                .collect::<Option<_>>()
                .ok_or_else(|| Fehler::Antwort(t!("Zeiten nicht lesbar").into()))?;
            aus.sort_by_key(|z: &Zeitraum| (z.von, z.bis));
            Ok(aus)
        };
        Ok(adressen.iter().map(je).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::graph;
    use super::*;

    fn termin(mehr: Value) -> Value {
        let mut e = json!({
            "id": "T", "subject": "Planung", "location": {"displayName": "Raum 1"}, "type": "singleInstance", "isAllDay": false,
            "start": {"dateTime": "2026-12-29T08:00:00.0000000", "timeZone": "UTC"},
            "end": {"dateTime": "2026-12-29T09:00:00.0000000", "timeZone": "UTC"},
            "isOrganizer": true, "isReminderOn": true, "reminderMinutesBeforeStart": 15, "showAs": "busy", "sensitivity": "normal",
            "responseStatus": {"response": "organizer"},
            "organizer": {"emailAddress": {"name": "Pascal", "address": "pascal@firma.example"}},
            "attendees": [{"type": "required", "status": {"response": "accepted"}, "emailAddress": {"name": "Jana", "address": "jana@firma.example"}}],
            "body": {"contentType": "text", "content": "Hallo"}
        });
        mehr.as_object().unwrap().iter().for_each(|(k, v)| e[k] = v.clone());
        e
    }

    fn tag(t: u32) -> Datum {
        Datum::neu(2026, 12, t).unwrap()
    }

    #[test]
    fn ansehen() {
        let ganz = json!({
            "id": "G", "isAllDay": true, "type": "occurrence", "isOrganizer": false, "responseStatus": {"response": "notResponded"},
            "start": {"dateTime": "2026-12-30T00:00:00.0000000", "timeZone": "UTC"},
            "end": {"dateTime": "2026-12-31T00:00:00.0000000", "timeZone": "UTC"}
        });
        let nein = termin(json!({"isOrganizer": false, "responseStatus": {"response": "declined"}}));
        let v = json!({"value": [ganz, termin(json!({})), nein, termin(json!({"isCancelled": true}))]}).to_string();
        let (mut g, gefragt) = graph(&[(200, &v)]);
        let l = g.termine(tag(28), tag(31)).unwrap();
        assert_eq!(l.len(), 2);
        assert_eq!((l[0].von, l[0].bis, l[0].erinnerung), (Zeit::neu(tag(29), 540), Zeit::neu(tag(29), 600), Some(15)));
        assert_eq!((l[1].von, l[1].bis), (Zeit::neu(tag(30), 0), Zeit::neu(tag(31), 0)));
        assert!(l[1].ganztags && l[1].serie && l[1].offen);
        assert!(gefragt.borrow()[0].contains("startDateTime=2026-12-27T23%3A00%3A00Z"), "{}", gefragt.borrow()[0]);
    }

    #[test]
    fn nur_die_aenderung() {
        let roh = termin(json!({}));
        let (mut g, gefragt) = graph(&[(200, &roh.to_string()), (200, &roh.to_string()), (200, "{}")]);
        let alt = g.termin("T").unwrap().plan;
        let mut neu = alt.clone();
        neu.ort = "Raum 2".into();
        neu.gaeste.push(Gast::neu(Wer { name: "Tom".into(), adresse: "tom@firma.example".into() }, Rolle::Kann));
        let was = |alt: &Planung, neu: &Planung| Tun::Aendern {
            id: "T".into(),
            umfang: Umfang::Dieser,
            vorher: Box::new(alt.clone()),
            neu: Box::new(neu.clone()),
        };
        g.termin_tun(&was(&alt, &neu)).unwrap();
        let f = gefragt.borrow()[2].clone();
        assert!(f.starts_with("PATCH /v1.0/me/events/T ") && f.contains("Raum 2") && f.contains("tom@firma.example"), "{f}");
        assert!(f.contains("jana@firma.example") && !f.contains("subject") && !f.contains("dateTime"), "{f}");
        // Hat ihn inzwischen jemand geändert, passiert nichts.
        let (mut g, gefragt) = graph(&[(200, &termin(json!({"subject": "Anders"})).to_string())]);
        assert_eq!(g.termin_tun(&was(&alt, &neu)), Err(geaendert()));
        assert_eq!(gefragt.borrow().len(), 1);
    }

    #[test]
    fn absagen_nur_mit_ansage() {
        let roh = termin(json!({})).to_string();
        let was = |absagen| Tun::Loeschen { id: "T".into(), umfang: Umfang::Dieser, absagen };
        let (mut g, gefragt) = graph(&[(200, &roh), (200, &roh), (202, "")]);
        assert_eq!(g.termin_tun(&was(false)), Err(geaendert()));
        g.termin_tun(&was(true)).unwrap();
        assert!(gefragt.borrow()[2].starts_with("POST /v1.0/me/events/T/cancel"));
    }

    #[test]
    fn antworten_an_die_serie() {
        let fremd = json!({"isOrganizer": false, "responseStatus": {"response": "notResponded"}, "type": "occurrence", "seriesMasterId": "S"});
        let serie = termin(json!({"id": "S", "isOrganizer": false, "type": "seriesMaster"})).to_string();
        let (mut g, gefragt) = graph(&[(200, &termin(fremd).to_string()), (200, &serie), (202, "")]);
        let was = Tun::Antworten {
            id: "T".into(),
            umfang: Umfang::Alle,
            zusage: Zusage::Ja,
            text: "Bin dabei".into(),
            vorschlag: None,
        };
        g.termin_tun(&was).unwrap();
        let f = &gefragt.borrow()[2];
        assert!(f.starts_with("POST /v1.0/me/events/S/accept") && f.contains("Bin dabei"), "{f}");
    }

    #[test]
    fn serien_hin_und_zurueck() {
        for takt in [Takt::Tage(2), Takt::Wochen(1, vec![0, 3]), Takt::Monate(1, 31), Takt::Jahre(12, 24)] {
            for ende in [Ende::Nie, Ende::Nach(5), Ende::Am(tag(31))] {
                let s = Serie { takt: takt.clone(), ende };
                assert_eq!(serie_lesen(&serie_json(&s, tag(1)).unwrap()), Some(s));
            }
        }
        let r = json!({"pattern": {"type": "relativeMonthly", "interval": 1, "daysOfWeek": ["friday"], "index": "last"}, "range": {"type": "noEnd"}});
        assert_eq!(serie_lesen(&r).unwrap().takt, Takt::MonateAm(1, 5, 4));
    }
}
