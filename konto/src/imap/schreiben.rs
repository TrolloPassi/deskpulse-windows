//! Setzt eine Mail so zusammen, wie sie hinausgeht.

use super::brief::{dateiname, leute, text, zerlegen};
use crate::{
    Ausgang, Erg,
    ews::schreiben::{html as neuer_text, kennung, sauber},
    jmap::{
        dav::{kopftext, verpackt},
        schreiben::{darueber, dateiart, vorspann},
    },
    zeit::{Zone, jetzt},
};
use base64::prelude::*;
use deskpulse_kern::{
    html,
    mail::{Antwort, Wer},
};
use serde_json::{Value, json};
use std::hash::{BuildHasher, RandomState};

/// Ein Teil mit Dateiname, im Text oder als Anhang.
struct Datei {
    name: String,
    art: String,
    /// Gesetzt heißt: steht im Text.
    cid: Option<String>,
    daten: Vec<u8>,
}

#[derive(Default)]
struct Alte {
    vorspann: String,
    html: String,
    dateien: Vec<Datei>,
    antwort_auf: String,
    kette: Vec<String>,
}

/// Was in einer Kennung oder Adresse nichts zu suchen hat, könnte die Kopfzeile beenden.
fn blank(t: &str) -> String {
    t.chars().filter(|c| c.is_ascii_graphic() && !"<>".contains(*c)).collect()
}

fn alte(roh: &[u8], art: Antwort, eingang: &str, zone: Zone) -> Erg<Alte> {
    let m = zerlegen(roh)?;
    let k = m.root().headers();
    let (ist_html, inhalt) = text(&m);
    let inhalt = if ist_html { inhalt } else { html::aus_text(&inhalt) };
    let cids = html::cids(&inhalt);
    let mut dateien = vec![];
    for p in m.root().parts().filter(|p| !p.is_multipart()) {
        let cid = p.content_id().filter(|c| cids.iter().any(|x| x == c)).map(blank);
        let nur_text = p.is_text() && (p.in_html_body() || p.in_text_body());
        if nur_text || (cid.is_none() && art != Antwort::Weiter) {
            continue;
        }
        let typ = p.content_type().map(|t| format!("{}/{}", blank(t.ctype()), blank(t.subtype().unwrap_or(""))));
        let typ = typ.filter(|t| !t.ends_with('/') && !t.contains(';'));
        let daten = p.nested().map_or_else(|| p.decoded().into_owned(), |n| n.raw().to_vec());
        dateien.push(Datei {
            name: dateiname(&p),
            art: typ.unwrap_or("application/octet-stream".into()).to_lowercase(),
            cid,
            daten,
        });
    }
    let je = |l: Vec<Wer>| -> Value { l.into_iter().map(|w| json!({"name": w.name, "email": w.adresse})).collect() };
    let fuer_vorspann = json!({
        "from": je(leute(k.from())), "to": je(leute(k.to())), "cc": je(leute(k.cc())),
        "subject": k.subject().unwrap_or(""), "receivedAt": eingang,
    });
    let nr = k.message_id().map(blank).unwrap_or_default();
    let mut kette: Vec<String> = k.references().map_or(vec![], |l| l.iter().map(blank).collect());
    if !nr.is_empty() {
        kette.push(nr.clone());
    }
    // Sehr lange Ketten: der Anfang und die letzten genügen zum Zuordnen.
    if kette.len() > 30 {
        kette.drain(1..kette.len() - 29);
    }
    Ok(Alte {
        vorspann: vorspann(&fuer_vorspann, zone),
        html: inhalt,
        dateien,
        antwort_auf: if art == Antwort::Weiter { String::new() } else { nr },
        kette,
    })
}

fn zufall() -> String {
    format!("{:016x}", RandomState::new().hash_one(std::time::SystemTime::now()))
}

/// `Mon, 28 Dec 2026 18:15:00 +0000`. In UTC, die Zeitzone des Absenders geht niemanden etwas an.
fn datum() -> String {
    let utc = jetzt(|_| 0);
    let (j, m, t) = utc.tag.teile();
    let tag = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"][utc.tag.wochentag()];
    format!("{tag}, {t:02} {} {j} {:02}:{:02}:00 +0000", super::MONATE[m as usize - 1], utc.minute / 60, utc.minute % 60)
}

fn wer(w: &Wer) -> String {
    let a = blank(&w.adresse);
    if w.name.is_empty() || w.name == w.adresse {
        return format!("<{a}>");
    }
    let n = kopftext(&w.name);
    let n = if n.starts_with("=?") { n } else { format!("\"{}\"", n.replace('\\', "").replace('"', "")) };
    format!("{n} <{a}>")
}

fn adressen(l: &[String]) -> String {
    l.iter().map(|a| format!("<{}>", blank(a))).collect::<Vec<_>>().join(",\r\n ")
}

fn teil(art: &str, t: &str) -> String {
    format!("Content-Type: {art}; charset=utf-8\r\nContent-Transfer-Encoding: base64\r\n\r\n{}", verpackt(t))
}

impl Datei {
    fn mime(&self, aus: &mut Vec<u8>) {
        let name = sauber(&self.name).replace(['\n', '\t', '\r'], " ");
        let einfach = name.is_ascii() && !name.contains(['"', '\\']);
        // Neue Programme lesen den zweiten Namen, sehr alte nur den ersten.
        let (n1, n2) = if einfach {
            (format!("\"{name}\""), String::new())
        } else {
            let je =
                |b: u8| if b.is_ascii_alphanumeric() || b"-._".contains(&b) { (b as char).into() } else { format!("%{b:02X}") };
            (format!("\"{}\"", kopftext(&name.replace(['"', '\\'], "_"))), name.bytes().map(je).collect::<String>())
        };
        let datei = if n2.is_empty() { format!("filename={n1}") } else { format!("filename*=utf-8''{n2}") };
        let (lage, cid) = match &self.cid {
            Some(c) => ("inline", format!("Content-ID: <{c}>\r\n")),
            None => ("attachment", String::new()),
        };
        let mail = self.art == "message/rfc822";
        // Eine angehängte Mail darf nicht noch einmal verpackt sein. Als bloße Datei darf sie es.
        let art = if mail && !self.daten.is_ascii() { "application/octet-stream" } else { &self.art };
        let weg = if art == "message/rfc822" { "7bit" } else { "base64" };
        aus.extend_from_slice(
            format!(
                "Content-Type: {art};\r\n name={n1}\r\n{cid}Content-Disposition: {lage};\r\n {datei}\r\nContent-Transfer-Encoding: {weg}\r\n\r\n"
            )
            .as_bytes(),
        );
        if weg == "7bit" {
            aus.extend_from_slice(&self.daten);
            aus.extend_from_slice(b"\r\n");
            return;
        }
        let b = BASE64_STANDARD.encode(&self.daten);
        for z in b.as_bytes().chunks(76) {
            aus.extend_from_slice(z);
            aus.extend_from_slice(b"\r\n");
        }
    }
}

fn buendel(art: &str, teile: &[Vec<u8>]) -> Vec<u8> {
    let g = format!("dp-{}", zufall());
    let mut aus = format!("Content-Type: multipart/{art};\r\n boundary=\"{g}\"\r\n\r\n").into_bytes();
    for t in teile {
        aus.extend_from_slice(format!("--{g}\r\n").as_bytes());
        aus.extend_from_slice(t);
        aus.extend_from_slice(b"\r\n");
    }
    aus.extend_from_slice(format!("--{g}--\r\n").as_bytes());
    aus
}

/// Die alte Mail als Rohtext und wann sie ankam.
pub(super) struct Auf<'a> {
    pub roh: &'a [u8],
    pub eingang: String,
}

/// Fertig zum Verschicken oder Ablegen. `bcc` steht nur in der eigenen Kopie.
pub(super) fn mime(a: &Ausgang, von: &Wer, auf: Option<&Auf>, bcc: bool, zone: Zone) -> Erg<Vec<u8>> {
    let alt = match (auf, &a.auf) {
        (Some(x), Some((_, art))) => alte(x.roh, *art, &x.eingang, zone)?,
        _ => Alte::default(),
    };
    let neu = neuer_text(a);
    let mut dateien: Vec<Datei> = vec![];
    for (name, daten) in &a.dateien {
        let c = kennung(name, daten);
        let cid = neu.contains(&c).then_some(c);
        dateien.push(Datei { name: name.clone(), art: dateiart(name).into(), cid, daten: daten.clone() });
    }
    dateien.extend(alt.dateien);
    let ganz = darueber(&(neu + &alt.vorspann), &alt.html);

    let domaene = von.adresse.rsplit_once('@').map_or("deskpulse", |(_, d)| d);
    let mut kopf = format!("From: {}\r\n", wer(von));
    let mut dazu = |name: &str, wert: String| {
        if !wert.is_empty() {
            kopf += &format!("{name}: {wert}\r\n");
        }
    };
    dazu("To", adressen(&a.an));
    dazu("Cc", adressen(&a.cc));
    if bcc {
        dazu("Bcc", adressen(&a.bcc));
    }
    dazu("Subject", kopftext(a.betreff.trim()));
    dazu("Date", datum());
    dazu("Message-ID", format!("<{}{}@{}>", zufall(), zufall(), blank(domaene)));
    if !alt.antwort_auf.is_empty() {
        dazu("In-Reply-To", format!("<{}>", alt.antwort_auf));
    }
    dazu("References", alt.kette.iter().map(|k| format!("<{k}>")).collect::<Vec<_>>().join("\r\n "));
    if a.wichtig {
        dazu("Importance", "high".into());
        dazu("X-Priority", "1".into());
    }
    if a.quittung {
        dazu("Disposition-Notification-To", format!("<{}>", blank(&von.adresse)));
    }
    dazu("MIME-Version", "1.0".into());

    let mut koerper =
        buendel("alternative", &[teil("text/plain", &html::als_text(&ganz)).into(), teil("text/html", &ganz).into()]);
    let (innen, aussen): (Vec<_>, Vec<_>) = dateien.iter().partition(|d| d.cid.is_some());
    for (art, welche) in [("related", innen), ("mixed", aussen)] {
        if !welche.is_empty() {
            let je = |d: &&Datei| {
                let mut v = vec![];
                d.mime(&mut v);
                v
            };
            let mut teile = vec![koerper];
            teile.extend(welche.iter().map(je));
            koerper = buendel(art, &teile);
        }
    }
    let mut aus = kopf.into_bytes();
    aus.extend(koerper);
    Ok(aus)
}

#[cfg(test)]
mod tests {
    use super::super::brief::{anhang, lesen};
    use super::*;
    use crate::zeit::berlin;
    use deskpulse_kern::mail::Inhalt;

    fn von() -> Wer {
        Wer { name: "Jörg \"Jo\" Beispiel".into(), adresse: "joerg@firma.example".into() }
    }

    #[test]
    fn hin_und_zurueck() {
        let a = Ausgang {
            an: vec!["jana@firma.example".into(), "tom@firma.example".into()],
            bcc: vec!["mia@firma.example".into()],
            betreff: "Grüße aus Köln, und zwar mit einem ziemlich langen Betreff 🍋 bis zum Ende".into(),
            text: "Hallo,\n.\nGrüße".into(),
            wichtig: true,
            quittung: true,
            dateien: vec![("Übersicht \"neu\".txt".into(), b"Inhalt \xc3\xbc".to_vec()), ("leer.txt".into(), vec![])],
            ..Ausgang::default()
        };
        let m = mime(&a, &von(), None, false, berlin).unwrap();
        assert!(m.is_ascii() && !String::from_utf8_lossy(&m).contains("mia@"), "Bcc darf niemand sehen");
        assert!(m.split(|b| *b == b'\n').all(|z| z.len() < 998 && (z.is_empty() || z.ends_with(b"\r"))));
        let b = lesen(&m, &[], "x").unwrap();
        assert_eq!((b.adresse.as_str(), b.an.len(), b.quittung), ("joerg@firma.example", 2, true));
        assert!(matches!(&b.inhalt, Inhalt::Html(t) if t.contains("Grüße")));
        let g = zerlegen(&m).unwrap();
        assert_eq!(g.root().headers().subject(), Some(a.betreff.as_str()));
        assert_eq!(leute(g.root().headers().from())[0].name, "Jörg \"Jo\" Beispiel");
        assert_eq!(b.anhaenge[0].name, "Übersicht \"neu\".txt");
        let nr = b.anhaenge[0].id.split_once('/').unwrap().0.parse().unwrap();
        assert_eq!(anhang(&m, nr).unwrap(), a.dateien[0].1);
        assert_eq!(b.anhaenge.len(), 2);
        let kopie = mime(&a, &von(), None, true, berlin).unwrap();
        assert_eq!(lesen(&kopie, &[], "x").unwrap().bcc.len(), 1);
    }

    #[test]
    fn antworten() {
        let roh = b"From: Jana <jana@firma.example>\r\nTo: x@firma.example\r\nSubject: Alt\r\nMessage-ID: <2@a>\r\nReferences: <0@a> <1@a>\r\n\
            Content-Type: multipart/mixed; boundary=g\r\n\r\n--g\r\nContent-Type: text/html\r\n\r\n<html><body><p>Frage</p></body></html>\r\n\
            --g\r\nContent-Type: application/pdf; name=a.pdf\r\n\r\nPDF\r\n--g--\r\n";
        let auf = Auf { roh, eingang: "2026-12-28T10:00:00Z".into() };
        let mit = |art| {
            let a = Ausgang {
                an: vec!["jana@firma.example".into()],
                text: "Neu".into(),
                auf: Some(("1".into(), art)),
                ..Ausgang::default()
            };
            mime(&a, &von(), Some(&auf), false, berlin).unwrap()
        };
        let (r, w) = (mit(Antwort::Absender), mit(Antwort::Weiter));
        let kopf = String::from_utf8_lossy(&r).into_owned();
        assert!(kopf.contains("In-Reply-To: <2@a>\r\nReferences: <0@a>\r\n <1@a>\r\n <2@a>\r\n"), "{kopf}");
        let b = lesen(&r, &[], "x").unwrap();
        let Inhalt::Html(t) = &b.inhalt else { panic!() };
        assert!(t.find("Neu") < t.find("Jana") && t.find("Jana") < t.find("Frage"), "{t}");
        assert!(b.anhaenge.is_empty(), "beim Antworten bleiben die Dateien weg");
        let b = lesen(&w, &[], "x").unwrap();
        assert_eq!(b.anhaenge[0].name, "a.pdf");
        assert!(!String::from_utf8_lossy(&w).contains("In-Reply-To"));
    }

    #[test]
    fn nichts_schmuggelt_eine_kopfzeile() {
        let a = Ausgang {
            an: vec!["a@b.example>\r\nBcc: <z@z.example".into()],
            betreff: "x\r\nBcc: z@z.example".into(),
            dateien: vec![("a\r\nX-Boese: 1.txt".into(), vec![1])],
            ..Ausgang::default()
        };
        let von = Wer { name: "a\r\nX-Boese: 1".into(), adresse: "a@b.example\r\nX-Boese: 1".into() };
        let m = String::from_utf8(mime(&a, &von, None, false, berlin).unwrap()).unwrap();
        assert!(!m.lines().any(|z| z.starts_with("Bcc") || z.starts_with("X-Boese")), "{m}");
    }
}
