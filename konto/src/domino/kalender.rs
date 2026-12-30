//! Der Kalender. Die Liste des Servers sagt nur, welche Termine es gibt: Ihre Zeiten stimmten an echten Servern nicht immer,
//! Serien und Einladungen ohne Antwort fehlten. Darum holt die App jeden Termin einzeln und sucht dazu die Dokumente, an denen
//! Notes selbst den Kalender erkennt. Geschrieben wird immer in UTC, danach liest die App nach, was wirklich ankam.

use super::*;
use crate::{
    termin::{Details, Gast, Planung, Rolle, Tun, Umfang, Zusage, geaendert, nicht_dort, weg},
    zeit::{Zeit, aus_utc, aus_zone, dauer, heute, iso, lokal},
};
use deskpulse_kern::{
    frei::Lage,
    html,
    mail::Einladung,
    serie::{Ende, Serie, Takt},
};
use std::collections::{BTreeMap, HashMap};

/// So lange zählen eigene Änderungen mehr als die Liste, denn dort kommen sie erst nach Minuten an.
const EIGENES: Duration = Duration::from_secs(600);
/// So oft höchstens sucht die App nach den Dokumenten, das macht dem Server mehr Arbeit.
const DOKUMENTE: Duration = Duration::from_secs(300);
/// Ein Termin ohne Änderungsdatum wird nach dieser Zeit neu geholt.
const EINZELN: Duration = Duration::from_secs(600);
/// So weit zurück reichen die Dokumente, in Tagen.
const ZURUECK: i32 = 190;
const JE: usize = 500;
/// So lange kann es dauern, bis die Suche eine neue Einladung findet. Andere maßen bis zu einer Stunde.
const SUCHE_SPAET: i64 = 120;
/// So viele neue Mails sieht die App je Mal auf Einladungen durch.
const FRISCHE_POST: usize = 20;
/// Domino verrät nicht, wann ein Termin erinnern soll.
const VORHER: u32 = 15;
const TAGE: [&str; 7] = ["mo", "tu", "we", "th", "fr", "sa", "su"];

#[derive(Default)]
pub(super) struct Kalender {
    /// Jeder Termin, wie ihn der Server einzeln nannte: wann zuletzt geändert, wann geholt.
    einzeln: HashMap<String, (String, Instant, Value)>,
    dokumente: Option<(Instant, Datum, Vec<Dok>)>,
    /// Was in den neuesten Mails steckt, solange die Suche sie noch nicht kennt. Nichts heißt: keine Einladung.
    post: HashMap<String, (Instant, Option<Dok>)>,
    /// Die Suche ging nicht. Der Kalender läuft auch ohne.
    ohne: Option<Instant>,
    /// Gerade selbst angelegt, geändert oder, ohne Inhalt, gelöscht.
    eigenes: HashMap<String, (Instant, Option<Value>)>,
}

/// Ein Dokument, das im Kalender steht: eine Einladung, eine Verlegung, eine Absage oder der Termin selbst.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Dok {
    unid: String,
    /// Zu welchem Termin es gehört.
    zu: String,
    /// `I` Einladung, `U` verlegt, `C` abgesagt, `A` zugesagt.
    art: String,
    wann: String,
    zeiten: Vec<(Zeit, Zeit)>,
    ganztags: bool,
    titel: String,
    ort: String,
    leitet: String,
    muss: Vec<String>,
    kann: Vec<String>,
    /// Bei einer Serie die Tage, um die es geht.
    nur: Vec<Zeit>,
}

/// Einmal, an dem ein Termin stattfindet.
#[derive(Clone, Debug, PartialEq)]
struct Mal {
    von: Zeit,
    bis: Zeit,
    titel: Option<String>,
    /// Wann er ursprünglich war, falls ihn jemand verlegt hat.
    eigentlich: Zeit,
}

/// Notes schreibt Felder mal groß, mal klein, und mal als Liste.
fn feld(v: &Value, name: &str) -> Vec<String> {
    let f = v.as_object().and_then(|o| o.iter().find(|(n, _)| n.eq_ignore_ascii_case(name))).map(|(_, w)| w);
    let als = |w: &Value| w.as_str().map(String::from).or_else(|| w.as_i64().map(|n| n.to_string()));
    match f {
        Some(Value::Array(l)) => l.iter().filter_map(als).filter(|t| !t.is_empty()).collect(),
        Some(w) => als(w).into_iter().filter(|t| !t.is_empty()).collect(),
        None => vec![],
    }
}

fn erstes(v: &Value, name: &str) -> String {
    feld(v, name).into_iter().next().unwrap_or_default()
}

/// Eine Mail oder ein Dokument der Suche. Nichts, wenn darin kein Termin steckt.
pub(super) fn dok(v: &Value, zone: Zone) -> Option<Dok> {
    let unid = kennung(v).ok()?;
    let zeiten = |n: &str| feld(v, n).iter().filter_map(|t| aus_utc(t, zone)).collect::<Vec<_>>();
    let (von, bis) = (zeiten("StartDateTime"), zeiten("EndDateTime"));
    let ganztags = matches!(erstes(v, "AppointmentType").as_str(), "1" | "2");
    let zeiten_: Vec<_> = von
        .iter()
        .enumerate()
        .map(|(i, v)| (*v, bis.get(i).copied().filter(|b| b >= v).unwrap_or(*v)))
        .map(|(v, b)| if ganztags { (Zeit::neu(v.tag, 0), Zeit::neu(b.plus(-1).tag.max(v.tag) + 1, 0)) } else { (v, b) })
        .collect();
    if zeiten_.is_empty() {
        return None;
    }
    let zu = Some(erstes(v, "ApptUNID")).filter(|z| sauber(z)).unwrap_or_else(|| unid.clone());
    Some(Dok {
        zu,
        art: erstes(v, "NoticeType").to_uppercase(),
        wann: text(&v["@meta"], "created").into(),
        zeiten: zeiten_,
        ganztags,
        titel: erstes(v, "Subject").trim().into(),
        ort: erstes(v, "Location").trim().into(),
        leitet: erstes(v, "Chair"),
        muss: feld(v, "RequiredAttendees"),
        kann: feld(v, "OptionalAttendees"),
        nur: zeiten("RepeatInstanceDates"),
        unid,
    })
}

/// Eine Kennung, die gefahrlos in einer Adresse steht.
fn sauber(id: &str) -> bool {
    !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric())
}

/// Der wievielte Sonntag, Montag … im Monat, von hinten mit Minus. Notes zählt ab Sonntag gleich 1.
fn am(jahr: i32, monat: u32, welcher: i32, tag: i32) -> Option<Datum> {
    let soll = (tag + 5).rem_euclid(7) as usize;
    let alle: Vec<_> = (1..=31).filter_map(|t| Datum::neu(jahr, monat, t)).filter(|d| d.wochentag() == soll).collect();
    let i = if welcher < 0 { alle.len() as i32 + welcher } else { welcher - 1 };
    alle.get(usize::try_from(i).ok()?).copied()
}

/// Minuten vor UTC nach Dominos eigener Schreibweise: `Z=5$DO=1$DL=3 2 1 11 1 1$ZX=40$ZN=Eastern`. `Z` zählt nach Westen,
/// halbe Stunden stehen davor (`-3005` ist +5:30). `DL` nennt Monat, Woche und Wochentag für Beginn und Ende der Sommerzeit.
pub(super) fn domino_abstand(wann: Zeit, zone: &str) -> Option<i64> {
    let teil = |n: &str| zone.split('$').find_map(|t| t.strip_prefix(n));
    let z: i64 = teil("Z=")?.trim().parse().ok()?;
    let normal = -(z.signum() * ((z.abs() % 100) * 60 + z.abs() / 100));
    let zahlen: Vec<i32> = teil("DL=").unwrap_or("").split_whitespace().filter_map(|n| n.parse().ok()).collect();
    let (Some("1"), [m1, w1, t1, m2, w2, t2]) = (teil("DO="), zahlen.as_slice()) else { return Some(normal) };
    let jahr = wann.tag.teile().0;
    let ab = Zeit::neu(am(jahr, *m1 as u32, *w1, *t1)?, 120);
    // In Europa endet sie um drei, in Amerika um zwei.
    let ende = if normal > -120 { 180 } else { 120 };
    let bis = Zeit::neu(am(jahr, *m2 as u32, *w2, *t2)?, ende);
    // Südlich des Äquators liegt der Winter dazwischen.
    let sommer = if ab < bis { wann >= ab && wann < bis } else { wann >= ab || wann < bis };
    Some(normal + if sommer { 60 } else { 0 })
}

/// Eine Uhrzeit aus einem Termin, umgerechnet in die Zeit dieses PCs.
pub(super) fn punkt(wann: &str, wo: &str, zone: Zone) -> Option<Zeit> {
    if wann.ends_with('Z') || matches!(wo, "" | "UTC" | "Etc/UTC" | "GMT") {
        return aus_utc(wann, zone);
    }
    let utc = if wo.contains("Z=") {
        let w = lokal(wann, |_| 0)?;
        w.plus(-domino_abstand(w, wo)?)
    } else {
        aus_zone(wann, wo)?
    };
    aus_utc(&iso(utc), zone)
}

fn datum(t: &str) -> Option<Datum> {
    lokal(t, |_| 0).map(|z| z.tag)
}

/// Die Regel einer Serie, geschrieben wie in RFC 8984. Ob Domino sie so nennt, hat noch niemand gesehen.
pub(super) fn serie(v: &Value) -> Option<Serie> {
    let r = v["recurrenceRules"].get(0)?;
    let alle = r["interval"].as_u64().unwrap_or(1).clamp(1, 1000) as u32;
    let von = datum(text(v, "start"))?;
    let (_, monat, tag) = von.teile();
    let tage = liste(&r["byDay"]);
    let mut woche: Vec<usize> = tage.iter().filter_map(|t| TAGE.iter().position(|x| text(t, "day") == *x)).collect();
    woche.sort();
    let nte = |t: &Value| t["nthOfPeriod"].as_i64();
    let anders = ["byMonth", "bySetPosition", "byYearDay", "byWeekNo", "byHour"].iter().any(|n| !r[*n].is_null());
    let am_tag = r["byMonthDay"].as_array().map(|t| t.iter().filter_map(Value::as_u64).collect::<Vec<_>>());
    let takt = match (text(r, "frequency"), tage) {
        _ if anders => Takt::Anders,
        ("daily", []) => Takt::Tage(alle),
        ("weekly", []) => Takt::Wochen(alle, vec![von.wochentag()]),
        ("weekly", _) if woche.len() == tage.len() => Takt::Wochen(alle, woche),
        ("monthly", []) => match am_tag.as_deref() {
            None => Takt::Monate(alle, tag as u32),
            Some([t]) => Takt::Monate(alle, *t as u32),
            _ => Takt::Anders,
        },
        ("monthly", [t]) => match (nte(t), woche.as_slice()) {
            (Some(n @ 1..=4), [w]) => Takt::MonateAm(alle, n as u32, *w),
            (Some(-1), [w]) => Takt::MonateAm(alle, 5, *w),
            _ => Takt::Anders,
        },
        ("yearly", []) if alle == 1 => Takt::Jahre(monat as u32, tag as u32),
        _ => Takt::Anders,
    };
    let ende = match (r["count"].as_u64(), datum(text(r, "until"))) {
        (Some(n), _) => Ende::Nach(n as u32),
        (_, Some(d)) => Ende::Am(d),
        _ => Ende::Nie,
    };
    Some(Serie { takt, ende })
}

fn ganzer(v: &Value) -> bool {
    v["showWithoutTime"] == true
}

/// Wann der Termin selbst ist, bei einer Serie der erste.
fn zeiten(v: &Value, zone: Zone) -> Option<(Zeit, Zeit)> {
    let (start, lang) = (text(v, "start"), dauer(text(v, "duration")).unwrap_or(0));
    if ganzer(v) {
        // Ein ganzer Tag hängt an keiner Zone.
        let ab = Zeit::neu(datum(start)?, 0);
        return Some((ab, ab.plus((lang + 1439) / 1440 * 1440).max(ab.plus(1440))));
    }
    let von = punkt(start, text(v, "timeZone"), zone)?;
    Some((von, von.plus(lang)))
}

/// Alle Male eines Termins von `ab` bis vor `ende`.
fn male(v: &Value, dok: Option<&Dok>, ab: Datum, ende: Datum, zone: Zone) -> Vec<Mal> {
    let mal = |(von, bis)| Mal { von, bis, titel: None, eigentlich: von };
    // Notes führt jedes Mal einer Serie einzeln, auch verlegte. Das geht vor jeder Regel.
    if let Some(d) = dok.filter(|d| d.zeiten.len() > 1) {
        return d.zeiten.iter().copied().map(mal).collect();
    }
    let Some(eins) = zeiten(v, zone) else { return vec![] };
    let Some(s) = serie(v).filter(|s| s.takt != Takt::Anders) else { return vec![mal(eins)] };
    let (Some(start), wo) = (lokal(text(v, "start"), |_| 0), text(v, "timeZone")) else { return vec![] };
    let lang = eins.0.bis(eins.1);
    let mut aus = vec![];
    // Einen Tag mehr, denn anderswo kann schon oder noch ein anderer Tag sein.
    for tag in s.tage(start.tag, Datum(ab.0 - 1), ende + 1) {
        // Die Uhrzeit gilt dort, wo der Termin angelegt wurde, auch über die Zeitumstellung hinweg.
        let dort = iso(Zeit::neu(tag, start.minute));
        let als = |t: &str| if ganzer(v) { lokal(t, |_| 0) } else { punkt(t, wo, zone) };
        let Some(eigentlich) = als(&dort) else { continue };
        let w = &v["recurrenceOverrides"][&dort];
        if w["excluded"] == true {
            continue;
        }
        let von = w["start"].as_str().and_then(als).unwrap_or(eigentlich);
        let lang = w["duration"].as_str().and_then(dauer).unwrap_or(lang);
        aus.push(Mal { von, bis: von.plus(lang), titel: w["title"].as_str().map(String::from), eigentlich });
    }
    aus
}

/// Ein Mal einer Serie heißt nach seiner Zeit, sonst wüsste beim Öffnen niemand, welches gemeint ist.
fn mal_id(id: &str, m: &Mal, zone: Zone) -> String {
    let kurz = |z: Zeit| z.als_utc(zone).chars().filter(char::is_ascii_alphanumeric).collect::<String>();
    format!("{id}.{}.{}", kurz(m.von), kurz(m.bis))
}

fn mal_lesen(id: &str, zone: Zone) -> (&str, Option<(Zeit, Zeit)>) {
    let mut t = id.split('.');
    let lang = |k: &str| {
        let s = |a: usize, b: usize| k.get(a..b);
        aus_utc(&format!("{}-{}-{}T{}:{}:00Z", s(0, 4)?, s(4, 6)?, s(6, 8)?, s(9, 11)?, s(11, 13)?), zone)
    };
    let unid = t.next().unwrap_or("");
    (unid, t.next().and_then(lang).zip(t.next().and_then(lang)))
}

fn ort(v: &Value) -> String {
    let alle = v["locations"].as_object().into_iter().flat_map(|o| o.values());
    alle.map(|o| text(o, "name").trim()).find(|n| !n.is_empty()).unwrap_or("").into()
}

fn beschreibung(v: &Value) -> String {
    let t = text(v, "description");
    let marken = t.trim_start().starts_with('<') || text(v, "descriptionContentType").starts_with("text/html");
    if marken { html::als_text(t) } else { t.replace("\r\n", "\n") }.trim_end().into()
}

fn nur_lesen() -> &'static str {
    t!("Diesen Termin kann DeskPulse bei Domino noch nicht ändern. Beim Speichern könnte etwas verloren gehen.")
}

fn wer(name: &str) -> Wer {
    if name.contains('@') {
        let (n, a) = name_und_anmeldung(name);
        return Wer { name: if n == a { String::new() } else { n.into() }, adresse: a.into() };
    }
    Wer { name: mensch(name), adresse: String::new() }
}

/// Ob der Server die Antwort nicht nannte oder abbrach: Vielleicht ist es trotzdem geschehen.
fn ungewiss(f: Fehler) -> Fehler {
    match f {
        Fehler::Netz(s) | Fehler::Antwort(s) => Fehler::Netz(tf!(
            "{}. Vielleicht ist es trotzdem angekommen. Sieh nach, bevor du es noch einmal versuchst.",
            s.trim_end_matches('.')
        )),
        f => f,
    }
}

fn fehlt(satz: &'static str) -> Fehler {
    Fehler::Fehlt(satz.into())
}

/// Was sich bei Domino anlegen lässt, ohne dass dabei etwas verloren geht.
fn schlicht(p: &Planung) -> Erg<()> {
    if !p.gaeste.is_empty() {
        return Err(fehlt(t!("Andere einladen kann DeskPulse bei Domino noch nicht.")));
    }
    if p.serie.is_some() || p.ganztags {
        return Err(fehlt(t!("Serien und ganze Tage kann DeskPulse bei Domino noch nicht anlegen.")));
    }
    // Endet er um Mitternacht, ist es noch derselbe Tag.
    if p.bis.plus(-1).tag > p.von.tag {
        return Err(fehlt(t!("Termine über Mitternacht kann DeskPulse bei Domino noch nicht anlegen.")));
    }
    if p.erinnerung != Some(VORHER) || p.zeigen != Lage::Beschaeftigt {
        return Err(fehlt(t!(
            "Erinnerung und „Anzeigen als“ kennt DeskPulse bei Domino noch nicht. Lass sie auf „15 Minuten vorher“ und „Beschäftigt“."
        )));
    }
    Ok(())
}

/// Setzt, was der Plan sagt. Alles andere am Termin bleibt, wie es war.
fn felder(v: &mut Value, n: &Planung, vorher: Option<&Planung>, zone: Zone) {
    let neu = |gleich: fn(&Planung, &Planung) -> bool| vorher.is_none_or(|a| !gleich(a, n));
    if neu(|a, b| a.titel == b.titel) {
        v["title"] = json!(n.titel.trim());
    }
    // Die drei gehen immer mit, das verlangt der Server seit Version 1.1.8. Und immer in UTC, auch wenn sich nur der Titel
    // ändert: Andere Zonen speichern manche Versionen still um Stunden daneben.
    v["start"] = json!(n.von.als_utc(zone).trim_end_matches('Z'));
    v["duration"] = json!(format!("PT{}M", n.von.bis(n.bis)));
    v["timeZone"] = json!("Etc/UTC");
    if neu(|a, b| a.text == b.text) {
        v["description"] = json!(n.text);
    }
    if neu(|a, b| a.ort == b.ort) {
        v["locations"] = match n.ort.trim() {
            "" => json!({}),
            o => json!({"ort": {"@type": "Location", "name": o}}),
        };
    }
    if neu(|a, b| a.privat == b.privat) {
        v["privacy"] = json!(if n.privat { "private" } else { "public" });
    }
}

impl Domino {
    fn kalender(&self) -> MutexGuard<'_, Kalender> {
        auf(&self.g.kalender)
    }

    fn bin_ich(&self, name: &str) -> bool {
        let w = wer(name);
        if w.adresse.is_empty() {
            w.name.eq_ignore_ascii_case(&self.ich.name)
        } else {
            w.adresse.eq_ignore_ascii_case(&self.ich.adresse)
        }
    }

    fn einzeln(&mut self, id: &str) -> Erg<Value> {
        let v = self.frage(&format!("/calendar/default/{id}"))?;
        if text(&v, "start").is_empty() {
            return Err(Fehler::Antwort(t!("ein Termin ohne Uhrzeit").into()));
        }
        let mut k = self.kalender();
        k.einzeln.insert(id.into(), (text(&v, "updated").into(), Instant::now(), v.clone()));
        Ok(v)
    }

    /// Die Dokumente, an denen Notes den Kalender erkennt. Lehnt der Server die Suche ab, fehlen Einladungen und manche Serien.
    fn dokumente(&mut self, ab: Datum) -> Erg<Vec<Dok>> {
        let g = self.g.clone();
        let ab = Datum(ab.0.min(heute(self.zone).0 - ZURUECK));
        {
            let k = auf(&g.kalender);
            if let Some((wann, von, d)) = &k.dokumente
                && wann.elapsed() < DOKUMENTE
                && *von <= ab
            {
                return Ok(d.clone());
            }
            if k.ohne.is_some_and(|w| w.elapsed() < EIGENES) {
                return Ok(vec![]);
            }
        }
        let was =
            format!("Form in ('Appointment', 'Notice') and CalendarDateTime >= @dt('{}')", Zeit::neu(ab, 0).als_utc(self.zone));
        let mut aus = vec![];
        for seite in 0..20 {
            let r = self.tun("POST", "/search", &json!({"query": was, "type": "DQL", "count": JE, "skip": seite * JE}));
            let r = match r {
                Err(f @ Fehler::Anmeldung) => return Err(f),
                Err(f @ Fehler::Netz(_)) if !self.beantwortet => return Err(f),
                Err(_) => {
                    self.kalender().ohne = Some(Instant::now());
                    return Ok(vec![]);
                }
                Ok(r) => r,
            };
            let da = liste(&r["result"]);
            aus.extend(da.iter().filter_map(|v| dok(v, self.zone)));
            if da.len() < JE {
                break;
            }
        }
        // Die Suche findet auch, was schon im Papierkorb liegt.
        if self.liste_holen(PAPIERKORB, false).is_ok() {
            let s = self.stand();
            let korb: HashSet<&str> =
                s.listen.get(PAPIERKORB).iter().flat_map(|(_, l)| l.iter().map(|z| z.unid.as_str())).collect();
            aus.retain(|d| !korb.contains(d.unid.as_str()));
        }
        self.kalender().dokumente = Some((Instant::now(), ab, aus.clone()));
        Ok(aus)
    }

    /// Einladungen aus den neuesten Mails, die die Suche noch nicht kennt.
    fn aus_neuer_post(&mut self, doks: &mut Vec<Dok>) -> Erg<()> {
        match self.eingang_holen() {
            Err(f @ (Fehler::Netz(_) | Fehler::Anmeldung)) => return Err(f),
            Err(_) => return Ok(()),
            Ok(()) => {}
        }
        let jetzt = crate::zeit::jetzt(self.zone);
        let neue: Vec<String> = {
            let s = self.stand();
            let viele = if s.takt.langsam() { FRISCHE_POST / 4 } else { FRISCHE_POST };
            let frisch = s.eingang.iter().flatten().filter(|z| z.eingang.bis(jetzt) <= SUCHE_SPAET);
            frisch.map(|z| z.unid.clone()).filter(|u| !doks.iter().any(|d| d.unid == *u)).take(viele).collect()
        };
        self.kalender().post.retain(|u, _| neue.contains(u));
        for unid in neue {
            // Eine Einladung kann inzwischen beantwortet sein, jede andere Mail bleibt, was sie ist.
            let bekannt = self.kalender().post.get(&unid).filter(|(w, d)| d.is_none() || w.elapsed() < DOKUMENTE).cloned();
            let d = match bekannt {
                Some((_, d)) => d,
                None => {
                    let ungelesen = self.stand().ist_ungelesen(&unid);
                    let v = self.frage(&format!("/message/{unid}"));
                    if ungelesen {
                        self.bleibt_ungelesen(&unid, true)?;
                    }
                    let d = match v {
                        Err(f @ (Fehler::Netz(_) | Fehler::Anmeldung)) => return Err(f),
                        v => v.ok().and_then(|v| dok(&v, self.zone)).filter(|d| !d.art.is_empty()),
                    };
                    self.kalender().post.insert(unid, (Instant::now(), d.clone()));
                    d
                }
            };
            doks.extend(d);
        }
        Ok(())
    }

    pub(super) fn termine_holen(&mut self, von: Datum, bis: Datum) -> Erg<Vec<Eintrag>> {
        // Einen Tag Rand auf beiden Seiten, denn der Server rechnet in seiner Zone.
        let tag = |d: Datum| iso(Zeit::neu(d, 0))[..10].to_string();
        let da = self.frage(&format!("/calendar/default?startdate={}&enddate={}", tag(Datum(von.0 - 1)), tag(bis)))?;
        if !da.is_array() {
            return Err(Fehler::Antwort(t!("keine Liste").into()));
        }
        let mut doks = self.dokumente(von)?;
        self.aus_neuer_post(&mut doks)?;
        let mut alle: HashMap<String, Value> = HashMap::new();
        for zeile in liste(&da) {
            let Some(id) = [text(zeile, "@unid"), text(zeile, "uid")].into_iter().find(|i| sauber(i)) else { continue };
            if alle.contains_key(id) {
                continue;
            }
            let stand = text(zeile, "updated");
            let bekannt = self.kalender().einzeln.get(id).cloned();
            let frisch = bekannt.filter(|(s, w, _)| if stand.is_empty() { w.elapsed() < EINZELN } else { s == stand });
            let v = match frisch {
                Some((.., v)) => v,
                None => match self.einzeln(id) {
                    Ok(v) => v,
                    Err(f @ (Fehler::Netz(_) | Fehler::Anmeldung)) => return Err(f),
                    // Den gibt es nicht mehr, oder er ist nicht zu lesen. Die anderen zeigt die App trotzdem.
                    Err(_) => continue,
                },
            };
            alle.insert(id.into(), v);
        }
        {
            let mut k = self.kalender();
            k.eigenes.retain(|_, (w, _)| w.elapsed() < EIGENES);
            for (id, (_, v)) in &k.eigenes {
                match v {
                    Some(v) => alle.insert(id.clone(), v.clone()),
                    None => alle.remove(id),
                };
            }
        }
        // Serien und eben Zugesagtes fehlen in der Liste, haben aber trotzdem ihren eigenen Termin.
        for d in doks.iter().filter(|d| matches!(d.art.as_str(), "" | "A" | "T")) {
            let id = if d.art.is_empty() { &d.unid } else { &d.zu };
            let weg = self.kalender().eigenes.get(id).is_some_and(|(_, v)| v.is_none());
            if weg || alle.contains_key(id) || !d.zeiten.iter().any(|(v, b)| v.tag < bis && *b > Zeit::neu(von, 0)) {
                continue;
            }
            let bekannt = self.kalender().einzeln.get(id).filter(|(_, w, _)| w.elapsed() < EINZELN).map(|(.., v)| v.clone());
            let v = match bekannt.map_or_else(|| self.einzeln(id), Ok) {
                Err(f @ (Fehler::Netz(_) | Fehler::Anmeldung)) => return Err(f),
                v => v.ok(),
            };
            alle.extend(v.map(|v| (id.clone(), v)));
        }
        let mut aus = self.zusammen(&alle, &doks, von, bis);
        aus.retain(|e| e.von.tag < bis && (e.bis > Zeit::neu(von, 0) || e.von >= Zeit::neu(von, 0)));
        aus.sort_by(|a, b| (a.von, a.bis, &a.id).cmp(&(b.von, b.bis, &b.id)));
        Ok(aus)
    }

    /// Aus Terminen und Dokumenten wird ein Kalender: Verlegtes steht an seiner neuen Zeit, Abgesagtes gar nicht mehr da.
    fn zusammen(&self, alle: &HashMap<String, Value>, doks: &[Dok], von: Datum, bis: Datum) -> Vec<Eintrag> {
        let zone = self.zone;
        // Zu jedem Termin und jedem Tag einer Serie zählt nur das neueste Schreiben.
        let mut neueste: BTreeMap<(&str, Option<Zeit>), &Dok> = BTreeMap::new();
        for d in doks.iter().filter(|d| matches!(d.art.as_str(), "U" | "C")) {
            let tage = if d.nur.is_empty() { vec![None] } else { d.nur.iter().copied().map(Some).collect() };
            for t in tage {
                let alt = neueste.entry((&d.zu, t)).or_insert(d);
                if d.wann > alt.wann {
                    *alt = d;
                }
            }
        }
        let abgeloest =
            |id: &str, m: &Mal| [None, Some(m.eigentlich), Some(m.von)].into_iter().any(|t| neueste.contains_key(&(id, t)));
        let mut aus = vec![];
        for (id, v) in alle {
            let doc = doks.iter().find(|d| d.art.is_empty() && d.unid == *id);
            let d = self.aus_ereignis(v, None);
            let Some(d) = d.filter(|d| d.ich_leite || d.meine != Zusage::Nein) else { continue };
            let in_serie = d.in_serie || doc.is_some_and(|d| d.zeiten.len() > 1);
            for m in male(v, doc, von, bis, zone).into_iter().filter(|m| !abgeloest(id, m)) {
                aus.push(Eintrag {
                    id: if in_serie { mal_id(id, &m, zone) } else { id.clone() },
                    titel: m.titel.unwrap_or_else(|| d.plan.titel.clone()),
                    ort: d.plan.ort.clone(),
                    von: m.von,
                    bis: m.bis,
                    ganztags: d.plan.ganztags,
                    serie: in_serie,
                    offen: !d.ich_leite && d.meine == Zusage::Offen,
                    erinnerung: (!d.plan.ganztags && (d.ich_leite || d.meine != Zusage::Offen)).then_some(VORHER),
                });
            }
        }
        // Einladungen ohne Antwort, und neue Zeiten für einen Termin, den es schon gibt.
        let offene = doks.iter().filter(|d| match d.art.as_str() {
            "I" => !alle.contains_key(&d.zu) && !alle.contains_key(&d.unid),
            "U" => neueste.values().any(|n| n.unid == d.unid),
            _ => false,
        });
        for d in offene.filter(|d| !self.bin_ich(&d.leitet)) {
            for (von, bis) in &d.zeiten {
                let m = Mal { von: *von, bis: *bis, titel: None, eigentlich: *von };
                if d.art == "I" && abgeloest(&d.zu, &m) {
                    continue;
                }
                aus.push(Eintrag {
                    id: if d.zeiten.len() > 1 { mal_id(&d.unid, &m, zone) } else { d.unid.clone() },
                    titel: d.titel.clone(),
                    ort: d.ort.clone(),
                    von: *von,
                    bis: *bis,
                    ganztags: d.ganztags,
                    serie: d.zeiten.len() > 1,
                    offen: true,
                    erinnerung: None,
                });
            }
        }
        aus
    }

    fn aus_ereignis(&self, v: &Value, mal: Option<(Zeit, Zeit)>) -> Option<Details> {
        let (von, bis) = mal.or_else(|| zeiten(v, self.zone))?;
        let leute: Vec<&Value> = v["participants"].as_object().into_iter().flat_map(|o| o.values()).collect();
        let chef = |p: &Value| p["roles"]["chair"] == true || p["roles"]["owner"] == true;
        let zusage = |p: &Value| match text(p, "participationStatus") {
            "accepted" => Zusage::Ja,
            "tentative" => Zusage::Vorbehalt,
            "declined" => Zusage::Nein,
            _ => Zusage::Offen,
        };
        let als = |p: &Value| {
            let mut w = wer(text(p, "email"));
            if w.name.is_empty() {
                w.name = mensch(text(p, "name"));
            }
            w
        };
        let organisator = leute.iter().find(|p| p["roles"]["chair"] == true).or_else(|| leute.iter().find(|p| chef(p)));
        // Ohne Teilnehmer ist es ein Termin nur für einen selbst.
        let ich_leite = organisator.is_none_or(|p| self.bin_ich(text(p, "email")));
        let ich = leute.iter().find(|p| self.bin_ich(text(p, "email")));
        let gaeste: Vec<_> = leute
            .iter()
            .filter(|p| !chef(p))
            .map(|p| Gast {
                wer: als(p),
                rolle: if p["roles"]["optional"] == true || p["roles"]["informational"] == true {
                    Rolle::Kann
                } else {
                    Rolle::Muss
                },
                zusage: zusage(p),
            })
            .collect();
        let in_serie = !liste(&v["recurrenceRules"]).is_empty();
        let ueber_nacht = bis.plus(-1).tag > von.tag;
        let darf = ich_leite && gaeste.is_empty() && !in_serie && !ganzer(v) && !ueber_nacht;
        let plan = Planung {
            titel: text(v, "title").trim().into(),
            ort: ort(v),
            text: beschreibung(v),
            von,
            bis,
            ganztags: ganzer(v),
            gaeste,
            zeigen: Lage::Beschaeftigt,
            erinnerung: (!ganzer(v)).then_some(VORHER),
            privat: matches!(text(v, "privacy"), "private" | "secret"),
            serie: serie(v),
            kalender: 0,
            wo: String::new(),
        };
        Some(Details {
            plan,
            organisator: organisator.map(|p| als(p)),
            ich_leite,
            meine: ich.map_or(Zusage::Offen, |p| zusage(p)),
            abgesagt: text(v, "status") == "cancelled",
            in_serie,
            darf_aendern: darf,
            darf_loeschen: darf,
            nur_lesen: (ich_leite && !darf).then(nur_lesen),
            in_den_korb: false,
        })
    }

    fn aus_dok(&self, d: &Dok, mal: Option<(Zeit, Zeit)>, brief: String) -> Details {
        let (von, bis) = mal.unwrap_or(d.zeiten[0]);
        let ich_leite = self.bin_ich(&d.leitet);
        let gast = |rolle| move |n: &String| Gast::neu(wer(n), rolle);
        Details {
            plan: Planung {
                titel: d.titel.clone(),
                ort: d.ort.clone(),
                text: brief,
                von,
                bis,
                ganztags: d.ganztags,
                gaeste: d.muss.iter().map(gast(Rolle::Muss)).chain(d.kann.iter().map(gast(Rolle::Kann))).collect(),
                zeigen: Lage::Beschaeftigt,
                erinnerung: None,
                privat: false,
                serie: None,
                kalender: 0,
                wo: String::new(),
            },
            organisator: Some(wer(&d.leitet)).filter(|w| !w.text().is_empty()),
            ich_leite,
            meine: match d.art.as_str() {
                "A" => Zusage::Ja,
                "T" => Zusage::Vorbehalt,
                "D" | "R" => Zusage::Nein,
                _ => Zusage::Offen,
            },
            abgesagt: d.art == "C",
            in_serie: d.zeiten.len() > 1 || !d.nur.is_empty(),
            darf_aendern: false,
            darf_loeschen: false,
            nur_lesen: ich_leite.then(nur_lesen),
            in_den_korb: false,
        }
    }

    /// Was in einer Mail über einen Termin steht, falls sie eine Einladung ist.
    pub(super) fn einladung(&self, felder: &Value) -> Option<Einladung> {
        let d = dok(felder, self.zone).filter(|d| matches!(d.art.as_str(), "I" | "U" | "C" | "A" | "T" | "D"))?;
        Some(self.aus_dok(&d, None, String::new()).einladung(d.unid.clone()))
    }

    /// Der Termin, wie er gerade auf dem Server steht. Eine offene Einladung ist noch keiner, dann gilt ihr Dokument.
    fn gemeint(&mut self, id: &str) -> Erg<(Option<Value>, Details)> {
        let (unid, mal) = mal_lesen(id, self.zone);
        if !sauber(unid) {
            return Err(weg());
        }
        let dok_da = {
            let k = self.kalender();
            let post = k.post.values().filter_map(|(_, d)| d.as_ref());
            k.dokumente.iter().flat_map(|(.., d)| d).chain(post).find(|d| d.unid == unid).cloned()
        };
        // Eine Verlegung oder Absage hat ihr eigenes Dokument, auch wenn es den Termin schon gibt.
        if dok_da.as_ref().is_none_or(|d| d.art.is_empty() || d.art == "A" || d.art == "T") {
            match self.einzeln(unid) {
                Ok(v) => {
                    let mut d =
                        self.aus_ereignis(&v, mal).ok_or_else(|| Fehler::Antwort(t!("ein Termin ohne Uhrzeit").into()))?;
                    if mal.is_some() && !d.in_serie {
                        // Die Regel steht nicht dabei, aber es sind mehrere.
                        (d.in_serie, d.darf_aendern, d.darf_loeschen) = (true, false, false);
                        d.nur_lesen = d.ich_leite.then(nur_lesen);
                    }
                    return Ok((Some(v), d));
                }
                Err(Fehler::Fehlt(_)) if self.beantwortet => {}
                Err(f) => return Err(f),
            }
        }
        let v = match self.frage(&format!("/message/{unid}")) {
            Err(Fehler::Fehlt(_)) => return Err(weg()),
            v => v?,
        };
        let d = dok(&v, self.zone).ok_or_else(weg)?;
        let inhalt = self.roh(unid).ok().and_then(|r| brief::lesen(&r, &[], id).ok());
        let brief = inhalt.map_or(String::new(), |b| match b.inhalt {
            deskpulse_kern::mail::Inhalt::Html(h) => html::als_text(&h),
            deskpulse_kern::mail::Inhalt::Text(t) => t,
            _ => String::new(),
        });
        Ok((None, self.aus_dok(&d, mal, brief.trim_end().into())))
    }

    pub(super) fn termin_holen(&mut self, id: &str) -> Erg<Details> {
        self.gemeint(id).map(|(_, d)| d)
    }

    pub(super) fn termin_aendern(&mut self, was: &Tun) -> Erg<()> {
        match was {
            Tun::Anlegen(p) => {
                if !p.wo.is_empty() {
                    return Err(nicht_dort());
                }
                schlicht(p)?;
                let mut v = json!({"@type": "jsevent"});
                felder(&mut v, p, None, self.zone);
                let r = self.tun("POST", "/calendar/default?send=false", &v).map_err(ungewiss)?;
                let id = [text(&r, "uid"), text(&r, "unid"), text(&r["@meta"], "unid")].into_iter().find(|i| sauber(i));
                match id {
                    Some(id) => self.nachlesen(&id.to_string(), p),
                    None => Err(ungewiss(Fehler::Antwort(t!("nichts zum Termin").into()))),
                }
            }
            Tun::Aendern { id, vorher, neu, .. } => {
                let (v, d) = self.gemeint(id)?;
                let Some(mut v) = v.filter(|_| d.darf_aendern) else { return Err(fehlt(nur_lesen())) };
                if !d.plan.kern_gleich(vorher) {
                    return Err(geaendert());
                }
                schlicht(neu)?;
                felder(&mut v, neu, Some(vorher), self.zone);
                let unid = mal_lesen(id, self.zone).0;
                self.tun("PUT", &format!("/calendar/default/{unid}?send=false"), &v).map_err(ungewiss)?;
                self.nachlesen(unid, neu)
            }
            Tun::Loeschen { id, .. } => {
                let (_, d) = self.gemeint(id)?;
                if !d.darf_loeschen {
                    return Err(fehlt(nur_lesen()));
                }
                let unid = mal_lesen(id, self.zone).0;
                self.ruf("DELETE", &self.pim(&format!("/calendar/default/{unid}")), None).map_err(ungewiss)?;
                self.selbst(unid, None);
                Ok(())
            }
            Tun::Antworten { id, umfang, zusage, text, vorschlag } => self.antworten(id, *umfang, *zusage, text, *vorschlag),
            Tun::Weiterleiten { .. } => Err(fehlt(t!("Andere einladen kann DeskPulse bei Domino noch nicht."))),
        }
    }

    /// Was gerade selbst geschah, zählt eine Weile mehr als die Liste des Servers.
    fn selbst(&mut self, id: &str, v: Option<Value>) {
        let mut k = self.kalender();
        k.eigenes.insert(id.into(), (Instant::now(), v));
        k.einzeln.remove(id);
        k.post.remove(id);
        k.dokumente = None;
    }

    /// Steht der Termin wirklich so da? Manche Versionen speichern still etwas anderes.
    fn nachlesen(&mut self, id: &str, soll: &Planung) -> Erg<()> {
        let v = self.einzeln(id).map_err(ungewiss)?;
        self.selbst(id, Some(v.clone()));
        let da = self.aus_ereignis(&v, None).ok_or_else(|| Fehler::Antwort(t!("ein Termin ohne Uhrzeit").into()))?.plan;
        if (da.von, da.bis) != (soll.von, soll.bis) {
            return Err(Fehler::Antwort(tf!(
                "Domino hat den Termin auf {} bis {} gelegt. Prüf ihn im Kalender.",
                da.von.text(),
                da.bis.text()
            )));
        }
        if (da.titel.trim(), da.ort.trim(), da.text.trim()) != (soll.titel.trim(), soll.ort.trim(), soll.text.trim()) {
            return Err(Fehler::Antwort(t!("Domino hat den Text des Termins verändert. Prüf ihn im Kalender.").into()));
        }
        Ok(())
    }

    fn antworten(&mut self, id: &str, umfang: Umfang, zusage: Zusage, brief: &str, vorschlag: Option<Spanne>) -> Erg<()> {
        let tat = match (vorschlag, zusage) {
            (Some(_), _) => "counter",
            (_, Zusage::Ja) => "accepted",
            (_, Zusage::Vorbehalt) => "tentative",
            (_, Zusage::Nein) => "declined",
            (_, Zusage::Offen) => return Err(fehlt(t!("Eine Antwort lässt sich nicht zurücknehmen."))),
        };
        let (v, d) = self.gemeint(id)?;
        if d.abgesagt {
            return Err(fehlt(t!("Der Termin wurde abgesagt.")));
        }
        if d.ich_leite {
            return Err(fehlt(t!("Das ist dein eigener Termin.")));
        }
        let (unid, mal) = mal_lesen(id, self.zone);
        if mal.is_some() && umfang == Umfang::Dieser {
            return Err(fehlt(t!("Bei Domino gilt eine Antwort immer für die ganze Serie. Wähl „Ganze Serie“.")));
        }
        let mut was = json!({"participantAction": tat, "participantComment": brief.trim()});
        if let Some((von, bis)) = vorschlag {
            was["proposedStart"] = json!(von.als_utc(self.zone));
            was["proposedEnd"] = json!(bis.als_utc(self.zone));
        }
        self.tun("POST", &format!("/calendarresponse/default/{unid}"), &was).map_err(ungewiss)?;
        {
            let mut k = self.kalender();
            k.dokumente = None;
            k.einzeln.remove(unid);
            k.post.remove(unid);
        }
        if vorschlag.is_some() {
            return Ok(());
        }
        // Nur das Dokument selbst zeigt, ob der Server die Antwort behalten hat.
        let behalten = if v.is_some() {
            match self.einzeln(unid) {
                Ok(v) => self.aus_ereignis(&v, None).is_none_or(|d| d.meine == zusage),
                Err(_) => true,
            }
        } else {
            let da = self.frage(&format!("/message/{unid}")).ok().and_then(|v| dok(&v, self.zone));
            da.is_none_or(|d| !matches!(d.art.as_str(), "I" | "U"))
        };
        if zusage == Zusage::Nein && behalten {
            self.selbst(unid, None);
        } else if behalten && let Ok(v) = self.einzeln(unid) {
            // In der Liste steht der neue Termin erst nach Minuten.
            self.selbst(unid, Some(v));
        }
        if behalten {
            Ok(())
        } else {
            Err(Fehler::Antwort(t!("Domino hat die Antwort nicht behalten. Sieh in der Einladung nach.").into()))
        }
    }
}

#[cfg(test)]
mod tests;
