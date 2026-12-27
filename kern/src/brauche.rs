//! Was einen gerade braucht: ungelesene Mails, Fahnen, der nächste Termin, Tickets, Systeme.
//! Dazu „Später", freie Räume und worauf Windows hinweist.

use crate::{
    ablage,
    datum::{Datum, Minute, uhr, uhr_lesen, wochentag},
    einstellungen::VORLAUF,
    kalender::{Buch, Stand, Termin},
    mail::{Art, Fahne, Mail, Postfach},
};
use crate::{t, tf};
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    fs, io,
    path::Path,
};

/// Minuten seit dem 1.1.1970, in der Zeit an der Wand.
pub type Moment = i64;

pub fn moment(tag: Datum, minute: Minute) -> Moment {
    i64::from(tag.0) * 1440 + i64::from(minute)
}

#[derive(Clone, Debug, PartialEq)]
pub enum Ziel {
    /// Die Mails so, wie sie gerade stehen.
    Mails,
    Ungelesene,
    Posteingang,
    /// Die Kennung der Mail auf dem Server.
    Mail(String),
    Kalender,
    Raeume,
    Tickets,
    Systeme,
    Einstellungen,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Sache {
    /// Bleibt gleich, solange es um dieselbe Sache geht. Daran hängt „Später".
    pub id: String,
    /// Steigt, wenn etwas dazukommt. Dann zählt „Später" für das Alte nicht mehr.
    pub stufe: i64,
    pub titel: String,
    pub text: String,
    /// Kurz rechts daneben, meist wann.
    pub wert: String,
    pub dringend: bool,
    /// Seit wann, soweit bekannt. Daran hängt der Ausschlag in der Tageslinie.
    pub seit: Option<Moment>,
    pub ziel: Ziel,
}

/// So viele Mails mit Fahne stehen einzeln da.
const FAHNEN: usize = 3;

fn eingang(p: &Postfach) -> Option<usize> {
    p.finden(0, Art::Eingang)
}

fn mails_in(p: &Postfach, ordner: usize) -> impl Iterator<Item = &Mail> {
    (0..).map_while(|i| p.mail(i)).filter(move |m| m.ordner == ordner)
}

fn wann(m: &Mail) -> Moment {
    moment(m.tag, uhr_lesen(&m.uhr).unwrap_or(0))
}

/// Ungelesene und gekennzeichnete Mails im Posteingang. Fahnen sieht die App nur bei geladenen Mails.
pub fn mails(p: &Postfach) -> Vec<Sache> {
    let Some(ein) = eingang(p) else { return vec![] };
    let zeit = |m: &Mail| crate::mail::wann(p.heute(), m);
    let mut aus = vec![];
    let n = p.ungelesen(ein);
    if n > 0 {
        let neueste = mails_in(p, ein).filter(|m| !m.gelesen).max_by_key(|m| wann(m));
        aus.push(Sache {
            id: "ungelesen".into(),
            stufe: neueste.map_or(0, wann),
            titel: if n == 1 { t!("1 ungelesene Mail").into() } else { tf!("{n} ungelesene Mails"; n) },
            text: match neueste {
                Some(m) if n == 1 => format!("{}: {}", m.von, m.betreff),
                Some(m) => tf!("Zuletzt {}: {}", m.von, m.betreff),
                None => t!("Im Posteingang").into(),
            },
            wert: neueste.map_or(String::new(), zeit),
            dringend: false,
            seit: neueste.map(wann),
            ziel: Ziel::Ungelesene,
        });
    }
    let mut fahnen: Vec<&Mail> = mails_in(p, ein).filter(|m| matches!(m.fahne, Fahne::Offen(_))).collect();
    fahnen.sort_by_key(|m| std::cmp::Reverse(wann(m)));
    let rest = fahnen.len().saturating_sub(FAHNEN);
    aus.extend(fahnen.iter().take(FAHNEN).map(|m| Sache {
        id: format!("fahne/{}", m.id),
        stufe: 0,
        titel: m.betreff.clone(),
        text: tf!("{}, mit Fahne", m.von),
        wert: zeit(m),
        dringend: false,
        seit: Some(wann(m)),
        ziel: Ziel::Mail(m.id.clone()),
    }));
    if rest > 0 {
        aus.push(Sache {
            id: "fahnen".into(),
            stufe: rest as i64,
            titel: if rest == 1 { t!("Noch 1 Mail mit Fahne").into() } else { tf!("Noch {rest} Mails mit Fahne"; rest) },
            text: t!("Im Posteingang").into(),
            wert: String::new(),
            dringend: false,
            seit: None,
            ziel: Ziel::Posteingang,
        });
    }
    aus
}

/// „In 25 Minuten", „In 2 Stunden", „In 1 Std. 15 Min."
fn in_minuten(m: Minute) -> String {
    match (m / 60, m % 60) {
        (0, 0) => t!("Jetzt").into(),
        (0, 1) => t!("In 1 Minute").into(),
        (0, m) => tf!("In {m} Minuten"; m),
        (1, 0) => t!("In 1 Stunde").into(),
        (s, 0) => tf!("In {s} Stunden"; s),
        (s, m) => tf!("In {s} Std. {m} Min."; s, m),
    }
}

/// Wie lange es bis zu dem Termin von heute noch ist. Leer, wenn er vorbei ist.
pub fn bis_dahin(t: &Termin, jetzt: Minute) -> Option<String> {
    match t {
        t if t.von > jetzt => Some(in_minuten(t.von - jetzt)),
        t if t.bis > jetzt => Some(tf!("Läuft bis {}", uhr(t.bis))),
        _ => None,
    }
}

/// Der nächste Termin von heute. Läuft gerade nur einer und kommt gleich der nächste, zählt der nächste.
pub fn naechster(termine: &[Termin], jetzt: Minute) -> Option<&Termin> {
    let bald = |t: &&Termin| t.von > jetzt && t.von - jetzt <= VORLAUF;
    let offen = || termine.iter().filter(|t| !t.ganztags && t.bis > jetzt);
    offen().filter(bald).min_by_key(|t| t.von).or_else(|| offen().min_by_key(|t| (t.von, t.bis)))
}

pub fn termin(termine: &[Termin], jetzt: Minute) -> Option<Sache> {
    let t = naechster(termine, jetzt)?;
    let ort = if t.ort.is_empty() { String::new() } else { format!(", {}", t.ort) };
    Some(Sache {
        id: format!("termin/{}/{}/{}", t.tag.0, t.von, t.titel),
        stufe: 0,
        titel: t.titel.clone(),
        text: format!("{}{ort}", t.spanne()),
        wert: bis_dahin(t, jetzt)?,
        dringend: false,
        seit: None,
        ziel: Ziel::Kalender,
    })
}

pub fn tickets(offen: Option<usize>) -> Option<Sache> {
    let n = offen.filter(|n| *n > 0)?;
    Some(Sache {
        id: "tickets".into(),
        stufe: n as i64,
        titel: if n == 1 { t!("1 offenes Ticket").into() } else { tf!("{n} offene Tickets"; n) },
        text: t!("In Zammad").into(),
        wert: String::new(),
        dringend: false,
        seit: None,
        ziel: Ziel::Tickets,
    })
}

pub fn systeme(probleme: &[String]) -> Vec<Sache> {
    let sache = |p: &String| Sache {
        id: format!("system/{p}"),
        stufe: 0,
        titel: p.clone(),
        text: t!("Bei deinen Systemen").into(),
        wert: String::new(),
        dringend: true,
        seit: None,
        ziel: Ziel::Systeme,
    };
    probleme.iter().map(sache).collect()
}

pub fn getrennt(grund: &str) -> Sache {
    Sache {
        id: "postfach".into(),
        stufe: 0,
        titel: t!("Dein Postfach ist nicht verbunden").into(),
        text: grund.into(),
        wert: String::new(),
        dringend: true,
        seit: None,
        ziel: Ziel::Einstellungen,
    }
}

/// Eine Mail, die hinaus sollte und noch hier liegt.
pub fn nicht_gesendet(betreff: &str) -> Sache {
    let text = if betreff.is_empty() { t!("Sie hat keinen Betreff.").into() } else { tf!("„{betreff}“"; betreff) };
    Sache {
        id: format!("nicht-gesendet-{betreff}"),
        stufe: 0,
        titel: t!("Eine Mail ging nicht hinaus").into(),
        text,
        wert: String::new(),
        dringend: true,
        seit: None,
        ziel: Ziel::Mails,
    }
}

pub fn ueberschrift(n: usize) -> String {
    const WORTE: [&str; 9] = ["Eine", "Zwei", "Drei", "Vier", "Fünf", "Sechs", "Sieben", "Acht", "Neun"];
    match n {
        0 => t!("Alles ruhig").into(),
        1 => t!("Eine Sache braucht dich").into(),
        2..=9 => tf!("{} Sachen brauchen dich", t!(WORTE[n - 1])),
        _ => tf!("{n} Sachen brauchen dich"; n),
    }
}

/// Wann eine Aufgabe fällig ist, und ob es eilt.
pub fn faellig(tag: Datum, heute: Datum) -> (String, bool) {
    let text = match tag.0 - heute.0 {
        -1 => t!("Seit gestern fällig").into(),
        t @ ..0 => tf!("Seit {} Tagen fällig", -t),
        0 => t!("Heute").into(),
        1 => t!("Morgen").into(),
        2..=6 => wochentag(tag.wochentag()).into(),
        _ => tag.to_string(),
    };
    (text, tag < heute)
}

// Freie Räume

#[derive(Debug, Default, PartialEq)]
pub struct Raeume {
    /// Name und bis wann heute frei, die mit der meisten Zeit zuerst.
    pub frei: Vec<(String, Option<Minute>)>,
    pub laedt: bool,
    /// So viele Räume sagen nicht, ob sie frei sind.
    pub unbekannt: usize,
    pub gesamt: usize,
}

/// Kürzer frei lohnt sich nicht.
const MINDESTENS: Minute = 15;

pub fn raeume(buch: &Buch, tag: Datum, jetzt: Minute) -> Raeume {
    let mut aus = Raeume { gesamt: buch.raeume.len(), ..Default::default() };
    for (i, r) in buch.raeume.iter().enumerate() {
        match buch.stand(i, tag) {
            Stand::Laedt => aus.laedt = true,
            Stand::Unbekannt => aus.unbekannt += 1,
            Stand::Bekannt => {
                let belegt = buch.im_raum(r, tag);
                let bis = belegt.iter().filter(|t| t.bis > jetzt).map(|t| t.von).min();
                if bis.is_none_or(|b| b >= jetzt + MINDESTENS) {
                    aus.frei.push((r.name.clone(), bis));
                }
            }
        }
    }
    aus.frei.sort_by_key(|(_, bis)| std::cmp::Reverse(bis.unwrap_or(Minute::MAX)));
    aus
}

// Später

/// Bis wann man etwas zurückstellen kann. Was in weniger als einer Stunde wäre, ist keine Auswahl wert.
pub fn auswahl(tag: Datum, jetzt: Minute) -> Vec<(&'static str, Moment)> {
    let heute = |stunde: Minute| (stunde * 60 > jetzt + 60).then(|| moment(tag, stunde * 60));
    [
        (t!("In einer Stunde"), Some(moment(tag, jetzt) + 60)),
        (t!("Heute Nachmittag"), heute(14)),
        (t!("Heute Abend"), heute(18)),
        (t!("Morgen früh"), Some(moment(tag + 1, 8 * 60))),
    ]
    .into_iter()
    .filter_map(|(name, m)| Some((name, m?)))
    .collect()
}

/// Was zurückgestellt ist, bis wann und bei welcher Stufe.
#[derive(Debug, Default, PartialEq)]
pub struct Spaeter(HashMap<String, (Moment, i64)>);

/// In der Datei steht nur eine Zahl je Sache, kein Name und kein Betreff (FNV-1a).
fn schluessel(id: &str) -> String {
    let h = id.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3));
    format!("{h:016x}")
}

impl Spaeter {
    pub fn laden(datei: &Path) -> Self {
        let v: Value = fs::read(datei).ok().and_then(|t| serde_json::from_slice(&t).ok()).unwrap_or_default();
        let eintrag = |(k, v): (&String, &Value)| Some((k.clone(), (v[0].as_i64()?, v[1].as_i64()?)));
        Self(v.as_object().map(|o| o.iter().filter_map(eintrag).collect()).unwrap_or_default())
    }

    pub fn sichern(&self, datei: &Path) -> io::Result<()> {
        ablage::tauschen(datei, &serde_json::to_vec(&self.0)?)
    }

    pub fn zurueckstellen(&mut self, s: &Sache, bis: Moment, jetzt: Moment) {
        self.0.retain(|_, (b, _)| *b > jetzt);
        self.0.insert(schluessel(&s.id), (bis, s.stufe));
    }

    pub fn ruht(&self, s: &Sache, jetzt: Moment) -> bool {
        self.0.get(&schluessel(&s.id)).is_some_and(|(bis, stufe)| *bis > jetzt && s.stufe <= *stufe)
    }

    pub fn alles_zurueck(&mut self) {
        self.0.clear();
    }
}

// Hinweise

/// So lange nach dem Beginn kommt der Hinweis noch.
const VERPASST: Minute = 10;
/// Davor steht das bei Erinnerungen, die jemand verschoben hat.
const WIEDER: &str = "wieder-";

/// Merkt sich, was schon da war, damit Windows nur auf Neues hinweist.
#[derive(Default)]
pub struct Melder {
    /// Ab hier zählt eine Mail als neu. Leer, bis der Posteingang zum ersten Mal da ist.
    ab: Option<Moment>,
    bekannt: HashSet<String>,
    /// Gezeigte Erinnerungen mit dem Beginn. Auch hier nur eine Zahl statt des Titels.
    termine: HashMap<String, Moment>,
}

impl Melder {
    /// Was schon gezeigt ist, kommt nach einem Neustart nicht noch einmal.
    pub fn laden(&mut self, datei: &Path) {
        self.termine = fs::read(datei).ok().and_then(|t| serde_json::from_slice(&t).ok()).unwrap_or_default();
    }

    pub fn sichern(&self, datei: &Path) -> io::Result<()> {
        ablage::tauschen(datei, &serde_json::to_vec(&self.termine)?)
    }

    /// Ungelesene Mails, die seit dem letzten Mal in den Posteingang kamen, die neueste zuerst.
    pub fn mails<'a>(&mut self, p: &'a Postfach, jetzt: Moment) -> Vec<&'a Mail> {
        let Some(ein) = eingang(p) else { return vec![] };
        let da: Vec<&Mail> = mails_in(p, ein).collect();
        if da.is_empty() && p.gesamt(ein) != Some(0) {
            return vec![];
        }
        // Mit „Älteste zuerst“ kommen erst nur alte. Was neu ist, zeigen erst die neuesten.
        if self.ab.is_none() && !da.is_empty() && p.geladen(ein) == 0 {
            return vec![];
        }
        let mut neu: Vec<&Mail> = da.iter().filter(|m| !self.bekannt.contains(&m.id)).copied().collect();
        self.bekannt.extend(neu.iter().map(|m| m.id.clone()));
        let Some(ab) = self.ab else {
            self.ab = Some(da.iter().map(|m| wann(m)).max().unwrap_or(jetzt));
            return vec![];
        };
        // Ältere kamen nur, weil jemand weiter nach unten blättert.
        neu.retain(|m| !m.gelesen && wann(m) >= ab);
        neu.sort_by_key(|m| std::cmp::Reverse(wann(m)));
        neu
    }

    /// Termine von heute, die gleich beginnen oder eben begonnen haben, etwa nach dem Ruhezustand.
    /// Jeden gibt es nur einmal.
    /// `termine` darf auch die nächsten Tage enthalten: Manche Erinnerung kommt einen Tag vorher.
    pub fn termine<'a>(&mut self, termine: &'a [Termin], heute: Datum, jetzt: Minute) -> Vec<&'a Termin> {
        let bald = |t: &&Termin| {
            // Geht er über mehrere Tage, zählt nur sein Anfang.
            let anfang = t.ganz.0 == Default::default() || t.ganz.0 == (t.tag, t.von);
            let noch = bis_beginn(t, heute, jetzt);
            // Ein ganzer Tag hat kein „zu spät“, solange er dauert.
            let frist = if t.ganztags { 1440 } else { VERPASST.min(t.bis.saturating_sub(t.von)) };
            let zu_spaet = noch <= -i64::from(frist);
            anfang && !zu_spaet && t.erinnerung.is_some_and(|v| noch <= i64::from(v))
        };
        self.termine.retain(|_, m| *m > moment(heute + -2, 0));
        let mut neu = |t: &&Termin| {
            // Ein verschobener kommt auch dann, wenn er inzwischen läuft.
            let wieder = format!("{WIEDER}{}", Self::kennung(t));
            if let Some(ab) = self.termine.get(&wieder).copied() {
                return ab <= moment(heute, jetzt) && self.termine.remove(&wieder).is_some();
            }
            bald(t) && self.termine.insert(Self::kennung(t), moment(t.tag, t.von)).is_none()
        };
        termine.iter().filter(&mut neu).collect()
    }

    fn kennung(t: &Termin) -> String {
        schluessel(&format!("{}-{}-{}", t.tag.0, t.von, t.titel))
    }

    /// Dieselbe Erinnerung kommt dann noch einmal, auch nach einem Neustart.
    pub fn verschieben(&mut self, t: &Termin, bis: Moment) {
        self.termine.insert(format!("{WIEDER}{}", Self::kennung(t)), bis);
    }
}

fn bis_beginn(t: &Termin, heute: Datum, jetzt: Minute) -> i64 {
    i64::from(t.tag.0 - heute.0) * 1440 + i64::from(t.von) - i64::from(jetzt)
}

/// Überschrift und Text für den Hinweis. Ohne `inhalt` steht nichts darin, was andere nicht lesen sollen.
pub fn mail_hinweis(neu: &[&Mail], inhalt: bool) -> (String, String) {
    match neu {
        [m] if inhalt => (m.von.clone(), m.betreff.clone()),
        [m, ..] if inhalt => (tf!("{} neue Mails", neu.len()), tf!("Zuletzt {}: {}", m.von, m.betreff)),
        [_] | [] => (t!("Neue Mail").into(), t!("In deinem Posteingang.").into()),
        _ => (tf!("{} neue Mails", neu.len()), t!("In deinem Posteingang.").into()),
    }
}

pub fn termin_hinweis(t: &Termin, heute: Datum, jetzt: Minute, inhalt: bool) -> (String, String) {
    let wann = match t.tag.0 - heute.0 {
        ..=0 if t.ganztags => t!("Heute").into(),
        ..=0 => in_minuten(t.von.saturating_sub(jetzt)),
        1 => t!("Morgen").into(),
        n => tf!("In {n} Tagen"; n),
    };
    if !inhalt {
        let um = if t.ganztags { String::new() } else { tf!(", um {}", uhr(t.von)) };
        return (t!("Bald ein Termin").into(), format!("{wann}{um}."));
    }
    let ort = if t.ort.is_empty() { String::new() } else { format!(", {}", t.ort) };
    (t.titel.clone(), format!("{wann}, {}{ort}", t.spanne()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        kalender::Raum,
        mail::{Inhalt, Konto, Ordner, Sortierung},
    };

    const HEUTE: Datum = Datum(20_810);

    fn mail(id: &str, uhr: &str, gelesen: bool, gekennzeichnet: bool) -> Mail {
        Mail {
            id: id.into(),
            von: "Jana Weber".into(),
            adresse: String::new(),
            an: vec![],
            cc: vec![],
            bcc: vec![],
            betreff: format!("Betreff {id}"),
            vorschau: String::new(),
            tag: HEUTE,
            uhr: uhr.into(),
            inhalt: Inhalt::Fehlt,
            gelesen,
            fahne: if gekennzeichnet { Fahne::Offen(None) } else { Fahne::Keine },
            beantwortet: false,
            kategorien: vec![],
            wichtig: false,
            unterhaltung: String::new(),
            einladung: None,
            gefaelscht: false,
            innen: false,
            quittung: false,
            spaeter: None,
            antwort_an: vec![],
            anhang: false,
            anhaenge: vec![],
            ordner: 0,
        }
    }

    fn postfach(ungelesen: usize) -> Postfach {
        let konto = Konto { name: "a".into(), adresse: "a@firma.example".into(), zu: false };
        let o = |name: &str, art| Ordner { konto: 0, name: name.into(), art, tiefe: 0, zu: false };
        let ordner = vec![o("Posteingang", Art::Eingang), o("Kunden", Art::Eigen)];
        Postfach::vom_server(vec![konto], ordner, vec![(10, ungelesen), (3, 1)], HEUTE)
    }

    fn termin_um(titel: &str, von: Minute, bis: Minute, ort: &str) -> Termin {
        Termin {
            id: 0,
            titel: titel.into(),
            ort: ort.into(),
            kalender: 0,
            tag: HEUTE,
            von,
            bis,
            ganztags: false,
            erinnerung: Some(15),
            ..Termin::default()
        }
    }

    #[test]
    fn mails_und_fahnen() {
        let mut p = postfach(2);
        assert_eq!(mails(&p)[0].text, "Im Posteingang", "noch nicht geladen");
        let mut fremd = mail("x", "12:00", false, true);
        fremd.ordner = 1;
        p.einordnen(1, vec![fremd], true, true);
        let l = [("e", 11), ("d", 10), ("c", 9), ("b", 8), ("a", 7)];
        let l = l.map(|(id, h)| mail(id, &format!("{h}:05"), h != 10 && h != 9, true));
        p.einordnen(0, l.into(), true, true);
        let s = mails(&p);
        let t: Vec<_> = s.iter().map(|s| s.titel.as_str()).collect();
        assert_eq!(t, ["2 ungelesene Mails", "Betreff e", "Betreff d", "Betreff c", "Noch 2 Mails mit Fahne"]);
        assert_eq!((s[0].text.as_str(), s[0].wert.as_str()), ("Zuletzt Jana Weber: Betreff d", "10:05"));
        assert_eq!(s[1].ziel, Ziel::Mail("e".into()));
        assert!(mails(&postfach(0)).is_empty());
    }

    #[test]
    fn naechster_termin() {
        let l = [termin_um("Runde", 540, 660, "Elbe"), termin_um("Anruf", 650, 680, ""), termin_um("Spät", 900, 960, "")];
        let f = |jetzt| termin(&l, jetzt).map(|s| (s.titel, s.wert, s.text));
        let t = |a: &str, b: &str, c: &str| Some((a.to_string(), b.to_string(), c.to_string()));
        assert_eq!(f(515), t("Runde", "In 25 Minuten", "9:00 bis 11:00, Elbe"));
        assert_eq!(f(540), t("Runde", "Läuft bis 11:00", "9:00 bis 11:00, Elbe"));
        assert_eq!(f(640), t("Anruf", "In 10 Minuten", "10:50 bis 11:20"), "der nächste ist wichtiger");
        assert_eq!(f(700), t("Spät", "In 3 Std. 20 Min.", "15:00 bis 16:00"));
        assert_eq!(f(960), None);
        assert_eq!(
            (in_minuten(1), in_minuten(60), in_minuten(120)),
            ("In 1 Minute".into(), "In 1 Stunde".into(), "In 2 Stunden".into())
        );
    }

    #[test]
    fn spaeter_bis_etwas_dazukommt() {
        let mut s = Spaeter::default();
        let sache = |stufe| Sache { stufe, ..tickets(Some(3)).unwrap() };
        s.zurueckstellen(&sache(3), 100, 50);
        assert!(s.ruht(&sache(3), 99) && s.ruht(&sache(2), 99));
        assert!(!s.ruht(&sache(4), 99), "ein neues Ticket meldet sich");
        assert!(!s.ruht(&sache(3), 100), "die Zeit ist um");
        assert!(!s.ruht(&getrennt("x"), 60));

        let ordner = std::env::temp_dir().join(format!("deskpulse-spaeter-{}", std::process::id()));
        let datei = ordner.join("spaeter.json");
        assert_eq!(Spaeter::laden(&datei), Spaeter::default());
        s.zurueckstellen(&systeme(&["Server Nord ist aus".into()])[0], 200, 60);
        s.sichern(&datei).unwrap();
        assert_eq!(Spaeter::laden(&datei), s);
        assert!(!fs::read_to_string(&datei).unwrap().contains("Nord"), "keine Namen in der Datei");
        fs::write(&datei, r#"{"a":7,"b":[1],"c":[1,2]}"#).unwrap();
        assert_eq!(Spaeter::laden(&datei).0.len(), 1);
        fs::remove_dir_all(ordner).unwrap();
        // Abgelaufenes fliegt beim nächsten Mal heraus.
        s.zurueckstellen(&sache(1), 900, 500);
        assert_eq!(s.0.len(), 1);
        s.alles_zurueck();
        assert!(!s.ruht(&sache(1), 501));
    }

    #[test]
    fn wann_spaeter() {
        let namen = |jetzt| auswahl(HEUTE, jetzt).into_iter().map(|a| a.0).collect::<Vec<_>>();
        assert_eq!(namen(9 * 60), ["In einer Stunde", "Heute Nachmittag", "Heute Abend", "Morgen früh"]);
        assert_eq!(namen(13 * 60), ["In einer Stunde", "Heute Abend", "Morgen früh"]);
        assert_eq!(namen(23 * 60 + 30), ["In einer Stunde", "Morgen früh"]);
        assert_eq!(auswahl(HEUTE, 23 * 60 + 30)[0].1, moment(HEUTE + 1, 30));
    }

    #[test]
    fn freie_raeume() {
        let r = |n: &str| Raum { name: n.into(), info: String::new(), an: true, adresse: String::new() };
        let mut b = Buch::vom_server(vec![], ["Alster", "Elbe", "Weser", "Oste", "Bille"].map(r).into());
        assert!(raeume(&b, HEUTE, 600).laedt);
        let monat = HEUTE.monatsanfang();
        for (i, zeiten) in [
            Some(vec![]),
            Some(vec![termin_um("", 540, 660, "")]),
            None,
            Some(vec![termin_um("", 720, 780, ""), termin_um("", 540, 600, "")]),
            Some(vec![termin_um("", 610, 660, "")]),
        ]
        .into_iter()
        .enumerate()
        {
            b.belegung_setzen(i, monat, zeiten);
        }
        let e = raeume(&b, HEUTE, 600);
        assert_eq!(e.frei, [("Alster".to_string(), None), ("Oste".to_string(), Some(720))]);
        assert_eq!((e.laedt, e.unbekannt, e.gesamt), (false, 1, 5));
    }

    #[test]
    fn hinweis_nur_auf_neues() {
        let (mut m, mut p) = (Melder::default(), postfach(1));
        assert!(m.mails(&p, 0).is_empty(), "noch nicht geladen");
        p.einordnen(0, vec![mail("b", "9:00", false, false), mail("a", "8:00", false, false)], true, false);
        assert!(m.mails(&p, 0).is_empty(), "das war schon da");
        p.einordnen(0, vec![mail("z", "7:00", false, false)], false, false);
        assert!(m.mails(&p, 0).is_empty(), "nur weiter geblättert");
        let neu = vec![
            mail("e", "9:01", true, false),
            mail("d", "9:01", false, false),
            mail("c", "9:00", false, false),
            mail("b", "9:00", false, false),
            mail("a", "8:00", false, false),
        ];
        p.einordnen(0, neu, true, false);
        let l = m.mails(&p, 0);
        assert_eq!(l.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), ["d", "c"], "gelesene zählen nicht");
        let (titel, text) = mail_hinweis(&l, false);
        assert!(!format!("{titel}{text}").contains("Jana") && titel == "2 neue Mails");
        assert_eq!(mail_hinweis(&l[..1], true), ("Jana Weber".into(), "Betreff d".into()));
        assert!(m.mails(&p, 0).is_empty(), "nur einmal");
        // Älteste zuerst: Beim Start kommen erst die alten, danach die neuesten. Neu ist davon nichts.
        let (mut m, mut p) = (Melder::default(), postfach(1));
        p.sortieren(Sortierung::Aelteste);
        p.sortiert_da(p.wie(), 0, vec![mail("a", "8:00", false, false)], false);
        assert!(m.mails(&p, 0).is_empty());
        p.einordnen(0, vec![mail("c", "9:30", false, false), mail("b", "9:00", false, false)], true, false);
        assert!(m.mails(&p, 0).is_empty());
        p.einordnen(0, vec![mail("d", "9:40", false, false), mail("c", "9:30", false, false)], true, false);
        assert_eq!(m.mails(&p, 0).len(), 1);
        // Ein leerer Posteingang beim Start: Die erste Mail danach ist neu.
        let konto = Konto { name: "a".into(), adresse: String::new(), zu: false };
        let o = Ordner { konto: 0, name: "Posteingang".into(), art: Art::Eingang, tiefe: 0, zu: false };
        let mut p = Postfach::vom_server(vec![konto], vec![o], vec![(0, 0)], HEUTE);
        let mut m = Melder::default();
        assert!(m.mails(&p, moment(HEUTE, 600)).is_empty());
        p.einordnen(0, vec![mail("n", "10:00", false, false)], true, true);
        assert_eq!(m.mails(&p, moment(HEUTE, 601)).len(), 1);
    }

    #[test]
    fn hinweis_vor_terminen() {
        let l = [termin_um("Runde", 600, 660, "Elbe"), termin_um("Spät", 700, 720, "")];
        let mut m = Melder::default();
        assert!(m.termine(&l, HEUTE, 584).is_empty());
        assert_eq!(m.termine(&l, HEUTE, 585).len(), 1);
        assert!(m.termine(&l, HEUTE, 590).is_empty(), "nur einmal");
        assert_eq!(Melder::default().termine(&l, HEUTE, 601).len(), 1, "nach dem Ruhezustand");
        assert!(Melder::default().termine(&l, HEUTE, 610).is_empty(), "läuft schon länger");
        // Nach einem Neustart weiß die App noch, was sie schon gezeigt hat.
        let datei = std::env::temp_dir().join(format!("deskpulse-melder-{}.json", std::process::id()));
        m.sichern(&datei).unwrap();
        let mut neu = Melder::default();
        neu.laden(&datei);
        fs::remove_file(&datei).unwrap();
        assert!(neu.termine(&l, HEUTE, 590).is_empty(), "auch nach einem Neustart nur einmal");
        // Verschoben kommt er genau einmal wieder, auch nach dem Beginn und nach einem Neustart.
        m.verschieben(&l[0], moment(HEUTE, 595));
        assert!(m.termine(&l, HEUTE, 594).is_empty());
        m.sichern(&datei).unwrap();
        let mut neu = Melder::default();
        neu.laden(&datei);
        fs::remove_file(&datei).unwrap();
        assert_eq!((neu.termine(&l, HEUTE, 596).len(), neu.termine(&l, HEUTE, 597).len()), (1, 0));
        m.verschieben(&l[0], moment(HEUTE, 620));
        assert_eq!(m.termine(&l[..1], HEUTE, 620).len(), 1, "läuft schon");
        // Der PC ging erst am Morgen an.
        let ganz: Vec<_> = l.iter().map(|t| Termin { ganztags: true, von: 0, bis: 1440, ..t.clone() }).collect();
        assert_eq!(Melder::default().termine(&ganz, HEUTE, 480).len(), ganz.len());
        // Wie es am Termin eingestellt ist, auch ohne oder einen Tag vorher.
        let ohne = [Termin { erinnerung: None, ..l[0].clone() }];
        assert!(Melder::default().termine(&ohne, HEUTE, 599).is_empty());
        let morgen = [Termin { tag: HEUTE + 1, erinnerung: Some(1440), ..l[0].clone() }];
        assert!(Melder::default().termine(&morgen, HEUTE, 599).is_empty());
        assert_eq!(Melder::default().termine(&morgen, HEUTE, 600).len(), 1);
        assert_eq!(termin_hinweis(&morgen[0], HEUTE, 600, true).1, "Morgen, 10:00 bis 11:00, Elbe");
        assert_eq!(termin_hinweis(&l[0], HEUTE, 585, false), ("Bald ein Termin".into(), "In 15 Minuten, um 10:00.".into()));
        assert_eq!(termin_hinweis(&l[0], HEUTE, 585, true), ("Runde".into(), "In 15 Minuten, 10:00 bis 11:00, Elbe".into()));
    }

    #[test]
    fn aufgaben_nennen_ihren_tag() {
        let f = |t: i32| faellig(Datum(HEUTE.0 + t), HEUTE);
        assert_eq!((f(-1), f(-3)), (("Seit gestern fällig".into(), true), ("Seit 3 Tagen fällig".into(), true)));
        assert_eq!((f(0).0, f(1).0, f(0).1), ("Heute".into(), "Morgen".into(), false));
        assert_eq!(f(6).0, wochentag(Datum(HEUTE.0 + 6).wochentag()));
        assert_eq!(f(7).0, Datum(HEUTE.0 + 7).to_string());
    }

    #[test]
    fn zahlen_in_worten() {
        let l = [0, 1, 2, 9, 12].map(ueberschrift);
        assert_eq!(l[0], "Alles ruhig");
        assert_eq!(l[1], "Eine Sache braucht dich");
        assert_eq!(l[2], "Zwei Sachen brauchen dich");
        assert_eq!(l[3], "Neun Sachen brauchen dich");
        assert_eq!(l[4], "12 Sachen brauchen dich");
        assert_eq!((tickets(None), tickets(Some(0))), (None, None));
    }
}
