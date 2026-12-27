//! Macht aus dem, was ein Server schickt, das, was die App zeigt.

use crate::{Brief, Eintrag, Kopf, Spanne, zeit::Zeit};
use deskpulse_kern::t;
use deskpulse_kern::{
    datum::{Datum, TAG_ENDE, uhr},
    frei::{Lage, Zeitraum},
    kalender::Termin,
    mail::{Anhang, Einladung, Inhalt, Mail, Wer},
    text::zeigbar,
};

fn oder(text: &str, sonst: &str) -> String {
    let t = zeigbar(text);
    if t.is_empty() { sonst.into() } else { t }
}

pub fn mail(k: Kopf, ordner: usize) -> Mail {
    Mail {
        id: k.id,
        von: oder(&k.von, t!("(Ohne Absender)")),
        adresse: String::new(),
        an: vec![],
        cc: vec![],
        bcc: vec![],
        betreff: oder(&k.betreff, t!("(Ohne Betreff)")),
        vorschau: zeigbar(&k.vorschau),
        tag: k.eingang.tag,
        uhr: uhr(k.eingang.minute),
        inhalt: Inhalt::Fehlt,
        gelesen: k.gelesen,
        fahne: k.fahne,
        beantwortet: k.beantwortet,
        kategorien: k.kategorien.iter().map(|k| zeigbar(k)).filter(|k| !k.is_empty()).collect(),
        wichtig: k.wichtig,
        unterhaltung: k.unterhaltung.clone(),
        einladung: None,
        gefaelscht: false,
        innen: false,
        quittung: false,
        spaeter: None,
        antwort_an: vec![],
        anhang: k.anhang,
        anhaenge: vec![],
        ordner,
    }
}

pub fn fuellen(m: &mut Mail, b: Brief) {
    // Statt einer Mailadresse steht bei Exchange manchmal ein interner Pfad.
    m.adresse = if b.adresse.contains('@') { b.adresse } else { String::new() };
    let leute = |l: Vec<Wer>| l.into_iter().map(|w| Wer { name: zeigbar(&w.name), ..w }).collect();
    (m.an, m.cc, m.bcc) = (leute(b.an), leute(b.cc), leute(b.bcc));
    m.inhalt = b.inhalt;
    m.einladung = b.einladung.map(|e| Einladung {
        ort: zeigbar(&e.ort),
        leitet: e.leitet.map(|w| Wer { name: zeigbar(&w.name), adresse: zeigbar(&w.adresse) }),
        ..e
    });
    (m.gefaelscht, m.innen) = (b.gefaelscht, b.innen);
    (m.quittung, m.spaeter) = (b.quittung, b.spaeter.map(|z| (z.tag, z.minute)));
    m.antwort_an = b.antwort_an.into_iter().map(|w| Wer { name: zeigbar(&w.name), ..w }).collect();
    m.anhaenge = b.anhaenge.into_iter().map(|a| Anhang { name: oder(&a.name, t!("Anhang")), ..a }).collect();
    m.anhang = !m.anhaenge.is_empty();
}

/// Teilt eine Zeitspanne auf ihre Tage auf, die Anzeige kennt nur Termine an einem Tag.
/// Was außerhalb liegt, bleibt weg.
fn stuecke((von, bis): Spanne, ab: Datum, ende: Datum) -> Vec<(Datum, u16, u16)> {
    let letzter = if bis.minute == 0 && bis > von { bis.tag + -1 } else { bis.tag };
    (von.tag.0.max(ab.0)..=letzter.0.min(ende.0 - 1))
        .map(Datum)
        .map(|tag| {
            let a = if tag == von.tag { von.minute } else { 0 };
            let b = if tag == bis.tag { bis.minute } else { TAG_ENDE };
            // Ohne Dauer wäre der Termin unsichtbar.
            (tag, a.min(TAG_ENDE - 5), b.max(a + 5).min(TAG_ENDE))
        })
        .collect()
}

pub fn termine(eintraege: Vec<Eintrag>, ab: Datum, ende: Datum) -> Vec<Termin> {
    let mut aus = Vec::new();
    for e in eintraege {
        for (tag, von, bis) in stuecke((e.von, e.bis), ab, ende) {
            let (von, bis) = if e.ganztags { (0, TAG_ENDE) } else { (von, bis) };
            let titel = oder(&e.titel, t!("(Ohne Titel)"));
            aus.push(Termin {
                titel,
                ort: zeigbar(&e.ort),
                tag,
                von,
                bis,
                ganztags: e.ganztags,
                schluessel: e.id.clone(),
                ganz: ((e.von.tag, e.von.minute), (e.bis.tag, e.bis.minute)),
                serie: e.serie,
                offen: e.offen,
                erinnerung: e.erinnerung,
                ..Termin::default()
            });
        }
    }
    aus
}

/// Wann jemand beschäftigt ist, wie Termine ohne Titel.
pub fn nur_zeiten(zeiten: Vec<Zeitraum>) -> Vec<Eintrag> {
    let z = |(tag, minute)| Zeit::neu(tag, minute);
    let eintrag = |t: Zeitraum| {
        let titel = match t.lage {
            Lage::Frei => return None,
            Lage::Vorbehalt => t!("Unter Vorbehalt"),
            Lage::Beschaeftigt => t!("Beschäftigt"),
            Lage::Abwesend => t!("Abwesend"),
            Lage::Anderswo => t!("Arbeitet woanders"),
        };
        let (von, bis) = (z(t.von), z(t.bis));
        let ganztags = von.minute == 0 && bis.minute == 0 && bis > von;
        Some(Eintrag {
            id: String::new(),
            titel: titel.into(),
            ort: String::new(),
            von,
            bis,
            ganztags,
            serie: false,
            offen: false,
            erinnerung: None,
        })
    };
    zeiten.into_iter().filter_map(eintrag).collect()
}

/// Belegte Zeiten eines Raums. Auch ein ganzer Tag ist hier eine Uhrzeit, denn der Raum ist dann ja weg.
pub fn belegung(spannen: Vec<(Spanne, String)>, ab: Datum, ende: Datum) -> Vec<Termin> {
    let mut aus = vec![];
    for (s, titel) in spannen {
        let titel = zeigbar(&titel);
        aus.extend(stuecke(s, ab, ende).into_iter().map(|(tag, von, bis)| Termin {
            titel: titel.clone(),
            tag,
            von,
            bis,
            ..Termin::default()
        }));
    }
    aus
}

#[cfg(test)]
mod tests {
    use super::*;
    use deskpulse_kern::mail::Fahne;

    fn z(t: u32, h: u16) -> Zeit {
        Zeit::neu(Datum::neu(2026, 12, t).unwrap(), h * 60)
    }

    #[test]
    fn ueber_mitternacht() {
        let (ab, ende) = (z(1, 0).tag, z(31, 0).tag);
        let f = |a, b| stuecke((a, b), ab, ende);
        assert_eq!(f(z(5, 9), z(5, 10)), [(z(5, 0).tag, 540, 600)]);
        assert_eq!(f(z(5, 22), z(6, 2)), [(z(5, 0).tag, 1320, 1440), (z(6, 0).tag, 0, 120)]);
        assert_eq!(f(z(5, 0), z(7, 0)).len(), 2);
        assert_eq!(f(z(5, 9), z(5, 9)), [(z(5, 0).tag, 540, 545)]);
        assert_eq!(f(z(30, 0), Zeit::neu(ende + 9, 0)).len(), 1, "der Rest gehört zum nächsten Monat");
        assert_eq!(belegung(vec![((z(5, 0), z(6, 0)), String::new())], ab, ende)[0].bis, TAG_ENDE);
    }

    #[test]
    fn anhaenge() {
        let mut m = mail(
            Kopf {
                id: "1".into(),
                von: "\u{F8FF}".into(),
                betreff: " ".into(),
                vorschau: String::new(),
                eingang: z(5, 9),
                gelesen: false,
                fahne: Fahne::Keine,
                beantwortet: false,
                kategorien: vec![],
                anhang: true,
                wichtig: false,
                unterhaltung: String::new(),
            },
            0,
        );
        assert_eq!((m.von.as_str(), m.betreff.as_str(), m.uhr.as_str()), ("(Ohne Absender)", "(Ohne Betreff)", "9:00"));
        let a = |name: &str, byte| Anhang { id: String::new(), name: name.into(), byte };
        let anhaenge = vec![a("Plan.pdf", 2_000_000), a("", 1)];
        fuellen(
            &mut m,
            Brief {
                adresse: "/O=X".into(),
                an: vec![],
                cc: vec![],
                bcc: vec![],
                einladung: None,
                inhalt: Inhalt::Text("x".into()),
                anhaenge,
                gefaelscht: false,
                innen: false,
                quittung: false,
                spaeter: None,
                antwort_an: vec![],
            },
        );
        assert_eq!((m.anhaenge[0].groesse().as_str(), m.anhaenge[1].name.as_str()), ("1,9 MB", "Anhang"));
        assert_eq!(m.adresse, "");
    }
}
