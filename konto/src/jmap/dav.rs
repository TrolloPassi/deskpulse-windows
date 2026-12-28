//! Aufgaben liegen als iCalendar im Kalender. JMAP kann noch nicht nach ihnen suchen, CalDAV schon.
//! Es ist derselbe Server und dieselbe Anmeldung.

use super::*;
use crate::{
    xml::{Knoten, sicher},
    zeit::{ganzer_tag, iso, jetzt},
};
use deskpulse_kern::serie::{Ende, Serie, Takt};
use deskpulse_kern::t;

const RAUM: &str = r#"xmlns="DAV:" xmlns:C="urn:ietf:params:xml:ns:caldav""#;

/// Eine Zeile aus einer .ics-Datei: Name und Wert, die Zusätze braucht hier niemand.
struct Zeile<'a>(&'a str, &'a str);

impl<'a> Zeile<'a> {
    fn lesen(z: &'a str) -> Option<Self> {
        // Ein Doppelpunkt in Anführungszeichen gehört noch zu den Zusätzen.
        let mut zitat = false;
        let i = z.char_indices().find(|(_, c)| {
            zitat ^= *c == '"';
            *c == ':' && !zitat
        })?;
        let (vorn, wert) = (&z[..i.0], &z[i.0 + 1..]);
        Some(Self(vorn.split(';').next()?, wert))
    }

    fn ist(&self, name: &str) -> bool {
        self.0.eq_ignore_ascii_case(name)
    }
}

/// Lange Zeilen gehen in der nächsten nach einem Leerzeichen weiter.
fn zeilen(ics: &str) -> Vec<String> {
    let mut aus: Vec<String> = vec![];
    for z in ics.lines() {
        match (z.strip_prefix([' ', '\t']), aus.last_mut()) {
            (Some(rest), Some(l)) => l.push_str(rest),
            _ if z.is_empty() => {}
            _ => aus.push(z.into()),
        }
    }
    aus
}

/// Höchstens 75 Byte je Zeile, sonst lehnen manche Server die Datei ab.
fn falten(zeilen: &[String]) -> String {
    let mut aus = String::new();
    for z in zeilen {
        let mut n = 0;
        for c in z.chars() {
            if n + c.len_utf8() > 73 {
                aus.push_str("\r\n ");
                n = 1;
            }
            aus.push(c);
            n += c.len_utf8();
        }
        aus.push_str("\r\n");
    }
    aus
}

fn maske(t: &str) -> String {
    t.replace('\\', "\\\\").replace(';', "\\;").replace(',', "\\,").replace("\r\n", "\\n").replace(['\n', '\r'], "\\n")
}

fn ohne_maske(t: &str) -> String {
    let (mut aus, mut z) = (String::new(), t.chars());
    while let Some(c) = z.next() {
        match c {
            '\\' => match z.next() {
                Some('n' | 'N') => aus.push('\n'),
                Some(c) => aus.push(c),
                None => {}
            },
            c => aus.push(c),
        }
    }
    aus
}

/// `20261223T144500Z` oder `20261223` so, wie es `zeit` lesen kann.
fn mit_strichen(t: &str) -> Option<String> {
    let (tag, rest) = (t.get(..8)?, t.get(8..)?);
    let tag = format!("{}-{}-{}", &tag[..4], tag.get(4..6)?, tag.get(6..)?);
    match rest.strip_prefix('T') {
        Some(u) => Some(format!("{tag}T{}:{}:00{}", u.get(..2)?, u.get(2..4)?, if u.ends_with('Z') { "Z" } else { "" })),
        None => Some(tag),
    }
}

fn kompakt(z: &str) -> String {
    z.replace(['-', ':'], "")
}

/// Die Zeilen der Aufgabe selbst, ohne ihre Erinnerungen.
fn innen(alle: &[String]) -> Option<(usize, Vec<usize>)> {
    let an = alle.iter().position(|z| z.eq_ignore_ascii_case("BEGIN:VTODO"))?;
    let (mut tiefe, mut aus) = (0, vec![]);
    for (i, z) in alle.iter().enumerate().skip(an + 1) {
        let gross = z.to_ascii_uppercase();
        if gross == "END:VTODO" {
            return Some((i, aus));
        }
        tiefe += i32::from(gross.starts_with("BEGIN:"));
        if tiefe == 0 {
            aus.push(i);
        }
        tiefe -= i32::from(gross.starts_with("END:"));
    }
    None
}

fn wert<'a>(alle: &'a [String], meine: &[usize], name: &str) -> Option<Zeile<'a>> {
    meine.iter().filter_map(|i| Zeile::lesen(&alle[*i])).find(|z| z.ist(name))
}

/// Nur offene. Eine erledigte verschwindet aus der Liste.
fn aufgabe(id: &str, ics: &str, zone: Zone) -> Option<Aufgabe> {
    let alle = zeilen(ics);
    let (_, meine) = innen(&alle)?;
    let w = |n: &str| wert(&alle, &meine, n);
    let fertig = w("STATUS").is_some_and(|s| matches!(s.1.trim().to_ascii_uppercase().as_str(), "COMPLETED" | "CANCELLED"));
    if fertig || w("COMPLETED").is_some() {
        return None;
    }
    let tag = |z: Zeile| {
        let t = mit_strichen(z.1.trim())?;
        if t.len() == 10 { ganzer_tag(&t, zone) } else { lokal(&t, zone).map(|z| z.tag) }
    };
    Some(Aufgabe {
        id: id.into(),
        titel: w("SUMMARY").map_or(String::new(), |s| ohne_maske(s.1)),
        faellig: w("DUE").and_then(tag),
        serie: w("RRULE").is_some(),
    })
}

/// Die einfachen Muster. Bei allem anderen rät die App nicht.
fn muster(regel: &str, tag: Datum) -> Option<Serie> {
    let mut serie = Serie { takt: Takt::Anders, ende: Ende::Nie };
    let (mut takt, mut alle, mut tage) = ("", 1, vec![tag.wochentag()]);
    for teil in regel.split(';').filter(|t| !t.is_empty()) {
        match teil.split_once('=')? {
            ("FREQ", w) => takt = w,
            ("INTERVAL", w) => alle = w.parse().ok()?,
            ("WKST", _) => {}
            ("UNTIL", w) => serie.ende = Ende::Am(ganzer_tag(mit_strichen(w)?.get(..10)?, |_| 0)?),
            ("BYDAY", w) => {
                let t = |t: &str| ["MO", "TU", "WE", "TH", "FR", "SA", "SU"].iter().position(|x| *x == t);
                tage = w.split(',').map(t).collect::<Option<_>>()?;
            }
            ("BYMONTHDAY", w) if w.parse() == Ok(tag.teile().2) => {}
            ("BYMONTH", w) if w.parse() == Ok(tag.teile().1) => {}
            _ => return None,
        }
    }
    let nur_tag = tage == [tag.wochentag()];
    serie.takt = match takt {
        "DAILY" if nur_tag => Takt::Tage(alle),
        "WEEKLY" => Takt::Wochen(alle, tage),
        "MONTHLY" if nur_tag && !regel.contains("BYDAY") => Takt::Monate(alle, tag.teile().2),
        "YEARLY" if nur_tag && alle == 1 && !regel.contains("BYDAY") => Takt::Jahre(tag.teile().1, tag.teile().2),
        _ => return None,
    };
    Some(serie)
}

/// Hakt ab oder nimmt den Haken zurück. Wiederholt sich die Aufgabe, rückt sie stattdessen auf den nächsten Tag.
fn abhaken(ics: &str, fertig: bool, jetzt: Zeit, zone: Zone) -> Erg<String> {
    let fehlt = || Fehler::Antwort(t!("keine Aufgabe").into());
    let mut alle = zeilen(ics);
    let (_, meine) = innen(&alle).ok_or_else(fehlt)?;
    let da = aufgabe("", ics, zone);
    if let (true, Some(tag), Some(r)) = (fertig, da.and_then(|a| a.faellig), wert(&alle, &meine, "RRULE")) {
        let nicht = || Fehler::Fehlt(t!("So eine wiederkehrende Aufgabe kann DeskPulse nicht abhaken.").into());
        if r.1.contains("COUNT") {
            return Err(nicht());
        }
        let serie = muster(r.1, tag).ok_or_else(nicht)?;
        // Weiter als vier Jahre liegt der nächste nur beim 29. Februar.
        if let Some(neu) = serie.tage(tag, tag + 1, tag + 1500).first() {
            let versatz = neu.0 - tag.0;
            for i in meine {
                let Some(z) = Zeile::lesen(&alle[i]).filter(|z| z.ist("DUE") || z.ist("DTSTART")) else { continue };
                let alt = mit_strichen(z.1.trim()).and_then(|t| ganzer_tag(t.get(..10)?, |_| 0)).ok_or_else(fehlt)?;
                let tag = kompakt(&iso(Zeit::neu(alt + versatz, 0))[..10]);
                let neu = format!("{}{tag}{}", &alle[i][..alle[i].len() - z.1.len()], &z.1.trim()[8..]);
                alle[i] = neu;
            }
            return Ok(falten(&alle));
        }
    }
    let weg = ["STATUS", "COMPLETED", "PERCENT-COMPLETE", "LAST-MODIFIED", "DTSTAMP"];
    let utc = kompakt(&jetzt.als_utc(zone));
    let mut neu = vec![format!("DTSTAMP:{utc}"), format!("LAST-MODIFIED:{utc}")];
    if fertig {
        neu.extend(["STATUS:COMPLETED".into(), "PERCENT-COMPLETE:100".into(), format!("COMPLETED:{utc}")]);
    } else {
        neu.push("STATUS:NEEDS-ACTION".into());
    }
    for i in meine.into_iter().rev() {
        if Zeile::lesen(&alle[i]).is_some_and(|z| weg.iter().any(|w| z.ist(w))) {
            alle.remove(i);
        }
    }
    let (ende, _) = innen(&alle).ok_or_else(fehlt)?;
    alle.splice(ende..ende, neu);
    Ok(falten(&alle))
}

/// Text in einer Kopfzeile. Umlaute darf eine Mail dort nur verpackt tragen.
pub(crate) fn kopftext(t: &str) -> String {
    let t: String = t.chars().filter(|c| !c.is_control()).collect();
    if t.is_ascii() && t.len() < 900 {
        return t;
    }
    let mut stuecke = vec![String::new()];
    for c in t.chars() {
        if stuecke.last().is_some_and(|s| s.len() + c.len_utf8() > 42) {
            stuecke.push(String::new());
        }
        stuecke.last_mut().into_iter().for_each(|s| s.push(c));
    }
    stuecke.iter().map(|s| format!("=?utf-8?B?{}?=", BASE64_STANDARD.encode(s))).collect::<Vec<_>>().join("\r\n ")
}

pub(crate) fn verpackt(t: &str) -> String {
    let b = BASE64_STANDARD.encode(t);
    b.as_bytes().chunks(76).map(|z| String::from_utf8_lossy(z) + "\r\n").collect()
}

/// Eine Einladung für jemand Weiteren. Seine Antwort geht an den, der eingeladen hat.
pub(super) fn einladung_weiter(von: &str, an: &[String], betreff: &str, brief: &str, ics: &str) -> String {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut alle = zeilen(ics);
    // Innere Angaben von Stalwart kennt sonst niemand.
    alle.retain(|z| !z.starts_with("JSPROP") && !z.to_ascii_uppercase().starts_with("METHOD:"));
    if let Some(i) = alle.iter().position(|z| z.eq_ignore_ascii_case("BEGIN:VCALENDAR")) {
        alle.insert(i + 1, "METHOD:REQUEST".into());
    }
    let sauber =
        |a: &String| a.chars().filter(|c| !c.is_control() && !c.is_whitespace() && !"<>\",;".contains(*c)).collect::<String>();
    let an: Vec<String> = an.iter().map(sauber).collect();
    let mut i = 0;
    while i < alle.len() {
        if alle[i].eq_ignore_ascii_case("END:VEVENT") {
            for a in &an {
                alle.insert(i, format!("ATTENDEE;PARTSTAT=NEEDS-ACTION;RSVP=TRUE;ROLE=REQ-PARTICIPANT:mailto:{a}"));
                i += 1;
            }
        }
        i += 1;
    }
    let mut h = DefaultHasher::new();
    (betreff, brief, ics, std::time::SystemTime::now()).hash(&mut h);
    let nr = h.finish();
    let utc = jetzt(|_| 0);
    let (j, m, t) = utc.tag.teile();
    let tag = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"][utc.tag.wochentag()];
    let monat = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"][m as usize - 1];
    let leute = an.iter().map(|a| format!("<{a}>")).collect::<Vec<_>>().join(",\r\n ");
    let grenze = format!("dp-{nr:016x}");
    let kopf = format!(
        "From: <{von}>\r\nTo: {leute}\r\nSubject: {}\r\nDate: {tag}, {t} {monat} {j} {:02}:{:02}:00 +0000\r\nMessage-ID: <{nr:016x}@deskpulse>\r\nMIME-Version: 1.0\r\nContent-Type: multipart/alternative; boundary=\"{grenze}\"\r\n\r\n",
        kopftext(betreff),
        utc.minute / 60,
        utc.minute % 60,
    );
    let teil = |art: &str, was: &str| {
        format!("--{grenze}\r\nContent-Type: {art}\r\nContent-Transfer-Encoding: base64\r\n\r\n{}", verpackt(was))
    };
    let plan = teil("text/calendar; charset=utf-8; method=REQUEST", &falten(&alle));
    format!("{kopf}{}{plan}--{grenze}--\r\n", teil("text/plain; charset=utf-8", brief))
}

fn fehler(status: u32) -> Fehler {
    match status {
        401 => Fehler::Anmeldung,
        403 => Fehler::Fehlt(t!("Dafür fehlt dem Konto das Recht.").into()),
        404 | 405 | 501 => Fehler::Fehlt(t!("Der Server bietet Aufgaben nicht über CalDAV an.").into()),
        409 | 412 => Fehler::Fehlt(t!("Die Aufgabe wurde inzwischen geändert.").into()),
        429 | 502..=504 => voll(status),
        s => Fehler::Antwort(format!("Status {s}")),
    }
}

impl Jmap {
    fn dav(&mut self, verb: &str, pfad: &str, tiefe: u8, innen: &str) -> Erg<(String, Knoten)> {
        let mut pfad = pfad.to_string();
        for _ in 0..4 {
            let a = self.leitung.senden(&Frage {
                verb: Some(verb),
                pfad: &pfad,
                inhalt: Some(("application/xml; charset=utf-8", innen)),
                kopf: &format!("Depth: {tiefe}\r\n"),
                ..Frage::default()
            })?;
            match a.status {
                207 => return Knoten::lesen(&a.text).map(|k| (pfad, k)),
                300..=399 if !a.ziel.is_empty() => pfad = hier(&self.ziel, &a.ziel)?,
                s => return Err(fehler(s)),
            }
        }
        Err(fehler(404))
    }

    /// Der Kalender, in dem die Aufgaben liegen.
    fn dav_kalender(&mut self) -> Erg<String> {
        if let Some(k) = &self.dav {
            return Ok(k.clone());
        }
        let wo = format!(r#"<propfind {RAUM}><prop><current-user-principal/><C:calendar-home-set/></prop></propfind>"#);
        let stelle = |k: &Knoten, name: &str| -> Option<String> {
            let h = k.alle(name).iter().find_map(|n| n.alle("href").first().map(|h| h.text.trim().to_string()));
            h.filter(|h| !h.is_empty())
        };
        let (_, k) = self.dav("PROPFIND", "/.well-known/caldav", 0, &wo)?;
        let heim = match (stelle(&k, "calendar-home-set"), stelle(&k, "current-user-principal")) {
            (Some(h), _) => h,
            (None, Some(p)) => {
                let p = hier(&self.ziel, &p)?;
                stelle(&self.dav("PROPFIND", &p, 0, &wo)?.1, "calendar-home-set").ok_or_else(|| fehler(404))?
            }
            _ => return Err(fehler(404)),
        };
        let heim = hier(&self.ziel, &heim)?;
        let was = format!(r#"<propfind {RAUM}><prop><resourcetype/><C:supported-calendar-component-set/></prop></propfind>"#);
        let (_, k) = self.dav("PROPFIND", &heim, 1, &was)?;
        let passt = |r: &&Knoten| {
            let arten = r.alle("comp");
            // Freigegebene Kalender von anderen stehen auch in der Liste, aber an einer anderen Stelle.
            let mein = html::entprozent(r.wert(&["href"]).trim());
            let mein = hier(&self.ziel, &mein).is_ok_and(|h| h.starts_with(&html::entprozent(&heim)));
            mein && !r.alle("calendar").is_empty() && (arten.is_empty() || arten.iter().any(|a| a.attribut("name") == "VTODO"))
        };
        let r = k.alle("response").into_iter().find(passt).map(|r| r.wert(&["href"]).trim().to_string());
        let r = hier(
            &self.ziel,
            &r.ok_or_else(|| Fehler::Fehlt(t!("In diesem Konto gibt es keinen Kalender für Aufgaben.").into()))?,
        )?;
        self.dav = Some(r.clone());
        Ok(r)
    }

    /// Kennung, Stand und Inhalt von allem, was auf die Frage passt.
    fn dav_holen(&mut self, wo: &str, frage: &str) -> Erg<Vec<(String, String, String)>> {
        let (_, k) = self.dav("REPORT", wo, 1, frage)?;
        let je = |r: &Knoten| {
            let ics = r.alle("calendar-data").first()?.text.clone();
            let stand = r.alle("getetag").first().map_or(String::new(), |e| e.text.trim().into());
            Some((r.wert(&["href"]).trim().to_string(), stand, ics))
        };
        Ok(k.alle("response").into_iter().filter_map(je).collect())
    }

    fn ablegen(&mut self, pfad: &str, bedingung: &str, ics: &str) -> Erg<()> {
        let a = self.leitung.senden(&Frage {
            verb: Some("PUT"),
            pfad,
            inhalt: Some(("text/calendar; charset=utf-8", ics)),
            kopf: bedingung,
            ..Frage::default()
        })?;
        if (200..300).contains(&a.status) { Ok(()) } else { Err(fehler(a.status)) }
    }

    /// Der Termin mit dieser Nummer, so wie er im Kalender liegt.
    pub(super) fn ics_zu(&mut self, uid: &str) -> Erg<String> {
        let k = self.dav_kalender()?;
        let frage = format!(
            r#"<C:calendar-query {RAUM}><prop><C:calendar-data/></prop><C:filter><C:comp-filter name="VCALENDAR"><C:comp-filter name="VEVENT"><C:prop-filter name="UID"><C:text-match collation="i;octet">{}</C:text-match></C:prop-filter></C:comp-filter></C:comp-filter></C:filter></C:calendar-query>"#,
            sicher(uid)
        );
        // `text-match` findet auch Teile einer Nummer.
        let genau = |ics: &String| zeilen(ics).iter().filter_map(|z| Zeile::lesen(z)).any(|z| z.ist("UID") && z.1.trim() == uid);
        let da = self.dav_holen(&k, &frage)?.into_iter().map(|(.., i)| i).find(genau);
        da.ok_or_else(crate::termin::weg)
    }

    pub(super) fn aufgaben_holen(&mut self) -> Erg<Vec<Aufgabe>> {
        let k = self.dav_kalender()?;
        let frage = format!(
            r#"<C:calendar-query {RAUM}><prop><getetag/><C:calendar-data/></prop><C:filter><C:comp-filter name="VCALENDAR"><C:comp-filter name="VTODO"/></C:comp-filter></C:filter></C:calendar-query>"#
        );
        let zone = self.zone;
        let alle = self.dav_holen(&k, &frage)?;
        let mut aus: Vec<_> = alle.iter().filter_map(|(id, _, ics)| aufgabe(id, ics, zone)).collect();
        aus.sort_by_key(|a| (a.faellig.is_none(), a.faellig, a.titel.to_lowercase()));
        Ok(aus)
    }

    pub(super) fn aufgabe_aendern(&mut self, tat: &AufgabeTat) -> Erg<()> {
        let (k, zone) = (self.dav_kalender()?, self.zone);
        match tat {
            AufgabeTat::Neu(titel, faellig) => {
                use std::hash::{BuildHasher, RandomState};
                let nr = format!(
                    "{:016x}{:016x}",
                    RandomState::new().hash_one(titel),
                    RandomState::new().hash_one(faellig.map(|f| f.0))
                );
                let mut z = vec!["BEGIN:VCALENDAR".into(), "VERSION:2.0".into(), "PRODID:-//DeskPulse//DE".into()];
                z.extend(["BEGIN:VTODO".into(), format!("UID:{nr}"), format!("DTSTAMP:{}", kompakt(&jetzt(zone).als_utc(zone)))]);
                z.push(format!("SUMMARY:{}", maske(titel.trim())));
                z.extend(faellig.map(|f| format!("DUE;VALUE=DATE:{}", kompakt(&iso(Zeit::neu(f, 0))[..10]))));
                z.extend(["STATUS:NEEDS-ACTION".into(), "END:VTODO".into(), "END:VCALENDAR".into()]);
                self.ablegen(&format!("{}/{nr}.ics", k.trim_end_matches('/')), "If-None-Match: *\r\n", &falten(&z))
            }
            AufgabeTat::Erledigt(id, fertig) => {
                let pfad = hier(&self.ziel, id)?;
                let frage = format!(
                    r#"<C:calendar-multiget {RAUM}><prop><getetag/><C:calendar-data/></prop><href>{}</href></C:calendar-multiget>"#,
                    sicher(id)
                );
                let da = self.dav_holen(&k, &frage)?.into_iter().next();
                let (_, stand, ics) = da.ok_or_else(|| Fehler::Fehlt(t!("Die Aufgabe gibt es nicht mehr.").into()))?;
                let neu = abhaken(&ics, *fertig, jetzt(zone), zone)?;
                // Nur, wenn inzwischen niemand anderes sie geändert hat.
                let gut = !stand.is_empty() && !stand.contains(['\r', '\n']);
                self.ablegen(&pfad, &if gut { format!("If-Match: {stand}\r\n") } else { String::new() }, &neu)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::zeit::berlin;

    const ICS: &str = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VTODO\r\nUID:1\r\nSUMMARY:Öl\\, Brot\r\n  und Käse\r\nDUE;TZID=\"Europe:Berlin\":20270131T090000\r\nSTATUS:NEEDS-ACTION\r\nBEGIN:VALARM\r\nSUMMARY:Falsch\r\nEND:VALARM\r\nEND:VTODO\r\nEND:VCALENDAR\r\n";

    fn d(j: i32, m: u32, t: u32) -> Datum {
        Datum::neu(j, m, t).unwrap()
    }

    #[test]
    fn aufgabe_lesen_und_abhaken() {
        let a = aufgabe("x", ICS, berlin).unwrap();
        assert_eq!((a.titel.as_str(), a.faellig, a.serie), ("Öl, Brot und Käse", Some(d(2027, 1, 31)), false));
        let jetzt = Zeit::neu(d(2026, 12, 27), 600);
        let fertig = abhaken(ICS, true, jetzt, berlin).unwrap();
        assert!(aufgabe("x", &fertig, berlin).is_none());
        assert!(fertig.contains("COMPLETED:20261227T090000Z") && fertig.contains("SUMMARY:Falsch"), "{fertig}");
        assert_eq!(aufgabe("x", &abhaken(&fertig, false, jetzt, berlin).unwrap(), berlin), Some(a));
    }

    #[test]
    fn wiederholt_sich() {
        let mit = |r: &str| ICS.replace("STATUS:NEEDS-ACTION", &format!("RRULE:{r}"));
        let jetzt = Zeit::neu(d(2026, 12, 27), 600);
        for (r, tag) in [
            ("FREQ=WEEKLY", d(2027, 2, 7)),
            ("FREQ=MONTHLY", d(2027, 2, 28)),
            ("FREQ=DAILY;INTERVAL=3", d(2027, 2, 3)),
            ("FREQ=WEEKLY;BYDAY=WE,SU", d(2027, 2, 3)),
        ] {
            let neu = abhaken(&mit(r), true, jetzt, berlin).unwrap();
            let a = aufgabe("x", &neu, berlin).unwrap();
            assert_eq!((a.faellig, a.serie), (Some(tag), true), "{r}");
            assert!(neu.contains("T090000"), "die Uhrzeit bleibt");
        }
        assert!(aufgabe("x", &abhaken(&mit("FREQ=DAILY;UNTIL=20270131"), true, jetzt, berlin).unwrap(), berlin).is_none());
        for r in ["FREQ=MONTHLY;BYDAY=2TU", "FREQ=DAILY;COUNT=3", "FREQ=HOURLY"] {
            assert!(abhaken(&mit(r), true, jetzt, berlin).is_err(), "{r}");
        }
    }

    #[test]
    fn einladung_weiterleiten() {
        let ics = "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:1\r\nJSPROP;JSPTR=\"a\":\"b\r\n c\"\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
        let m = einladung_weiter(
            "jana@firma.example",
            &["tom@firma.example\r\nBcc: x@y.example".into()],
            "WG: Übergabe",
            "Komm mit",
            ics,
        );
        assert!(m.contains("Subject: =?utf-8?B?V0c6IMOcYmVyZ2FiZQ==?=\r\n") && !m.contains("\r\nBcc:"), "{m}");
        let teil = m.split("method=REQUEST").nth(1).unwrap().split("\r\n\r\n").nth(1).unwrap();
        let teil: String = teil.split("--dp").next().unwrap().split_whitespace().collect();
        let t = zeilen(&String::from_utf8(BASE64_STANDARD.decode(teil).unwrap()).unwrap()).join("|");
        assert!(t.starts_with("BEGIN:VCALENDAR|METHOD:REQUEST|BEGIN:VEVENT|UID:1|ATTENDEE;") && !t.contains("JSPROP"), "{t}");
    }

    #[test]
    fn falten_und_zurueck() {
        let lang = vec![format!("SUMMARY:{}", "äöü ".repeat(60))];
        let f = falten(&lang);
        assert!(f.lines().all(|z| z.len() <= 75));
        assert_eq!(zeilen(&f), lang);
        assert_eq!(ohne_maske(&maske("a;b,c\\d\ne")), "a;b,c\\d\ne");
    }
}
