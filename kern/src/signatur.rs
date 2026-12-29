//! Signaturen: mehrere mit Namen, gestaltet, mit Logo, und je Postfach eine Vorgabe.

use crate::{
    gestalt::{self, Link, Marke},
    html, t, tf,
};
use base64::prelude::*;
use serde_json::{Value, json};
use std::{ops::Range, sync::Arc};

/// So groß darf ein Logo höchstens sein. Es geht mit jeder Mail hinaus.
pub const LOGO: usize = 1 << 20;
/// Mehr passen nicht mehr ins Menü.
pub const VIELE: usize = 30;
/// So breit steht ein neues Logo in der Mail, wenn es nicht schmaler ist.
pub const LOGO_BREITE: u32 = 200;

/// Ein Bild in der Signatur. Im Text steht dafür sein Name in eckigen Klammern.
#[derive(Clone, Debug, PartialEq)]
pub struct Bild {
    pub name: String,
    pub daten: Arc<Vec<u8>>,
    /// So breit zeigt es die Mail.
    pub breite: Option<u32>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Signatur {
    /// Bleibt gleich, auch wenn sie anders heißt.
    pub nr: u32,
    pub name: String,
    pub text: String,
    pub gestalt: Vec<Marke>,
    pub links: Vec<Link>,
    pub bilder: Vec<Bild>,
}

/// Was unter neuen Mails und unter Antworten von allein steht.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Vorgabe {
    /// Die Adresse des Postfachs. Leer gilt für alle, die nichts Eigenes haben.
    pub postfach: String,
    pub neu: Option<u32>,
    pub antwort: Option<u32>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Signaturen {
    pub liste: Vec<Signatur>,
    pub vorgaben: Vec<Vorgabe>,
}

impl Signatur {
    /// Ohne leere Zeilen darum herum, so kommt sie in die Mail.
    pub fn fertig(&self) -> Signatur {
        let vorn = self.text.len() - self.text.trim_start().len();
        let bis = self.text.trim_end().len().max(vorn);
        let ort = |o: &Range<usize>| o.start.clamp(vorn, bis) - vorn..o.end.clamp(vorn, bis) - vorn;
        Signatur {
            text: self.text[vorn..bis].into(),
            gestalt: gestalt::ordnen(self.gestalt.iter().map(|m| Marke { ort: ort(&m.ort), stil: m.stil }).collect()),
            links: self
                .links
                .iter()
                .map(|l| Link { ort: ort(&l.ort), ziel: l.ziel.clone() })
                .filter(|l| !l.ort.is_empty())
                .collect(),
            // Gelöscht ist ein Logo, sobald sein Name nicht mehr dasteht.
            bilder: self.bilder.iter().filter(|b| self.text.contains(&gestalt::platzhalter(&b.name))).cloned().collect(),
            nr: self.nr,
            name: self.name.clone(),
        }
    }

    /// Ob dieser Text genau sie ist, ohne dass jemand daran geschrieben hat.
    pub fn ist(&self, text: &str) -> bool {
        self.fertig().text == text || self.finden(text) == Some(0..text.len())
    }

    /// Wo sie in dieser Mail steht. Ihre Bilder heißen dort nach dem Weiterschreiben anders.
    pub fn finden(&self, text: &str) -> Option<Range<usize>> {
        let f = self.fertig();
        let mut teile: Vec<&str> = vec![f.text.as_str()];
        for b in &f.bilder {
            let platz = gestalt::platzhalter(&b.name);
            teile = teile.into_iter().flat_map(|t| t.split(platz.as_str()).collect::<Vec<_>>()).collect();
        }
        if teile.iter().all(|t| t.trim().is_empty()) {
            return None;
        }
        let erster = teile[0];
        let mut ab = 0;
        while let Some(von) = text.get(ab..)?.find(erster).map(|i| ab + i) {
            let mut bis = von + erster.len();
            let passt = teile[1..].iter().all(|t| {
                let rest = &text[bis..];
                let Some(e) = rest.strip_prefix('[').and_then(|r| r.find(['[', ']', '\n']).filter(|e| r[*e..].starts_with(']')))
                else {
                    return false;
                };
                bis += e + 2;
                let da = text[bis..].starts_with(t);
                bis += t.len();
                da
            });
            // Nur ganze Zeilen: Eine kurze stünde sonst mitten in jedem Satz.
            let allein = (von == 0 || text[..von].ends_with('\n')) && (bis == text.len() || text[bis..].starts_with('\n'));
            if passt && allein {
                return Some(von..bis);
            }
            ab = von + text[von..].chars().next()?.len_utf8();
        }
        None
    }

    fn json(&self) -> Value {
        let bild = |b: &Bild| json!({"name": b.name, "daten": BASE64_STANDARD.encode(&*b.daten), "breite": b.breite});
        json!({
            "nr": self.nr, "name": self.name, "text": self.text, "gestalt": self.gestalt, "links": self.links,
            "bilder": self.bilder.iter().map(bild).collect::<Vec<_>>(),
        })
    }

    fn lesen(v: &Value) -> Option<Self> {
        let text = v["text"].as_str()?.to_string();
        // Eine Stelle mitten im Zeichen brächte die App später zum Absturz.
        let gut = |o: &Range<usize>| o.start < o.end && text.get(o.clone()).is_some();
        let feld = |v: &Value| v.as_array().cloned().unwrap_or_default();
        let gestalt = feld(&v["gestalt"]).into_iter().filter_map(|m| serde_json::from_value::<Marke>(m).ok());
        let links = feld(&v["links"]).into_iter().filter_map(|l| serde_json::from_value::<Link>(l).ok());
        let bild = |b: &Value| {
            let daten = BASE64_STANDARD.decode(b["daten"].as_str()?).ok().filter(|d| d.len() <= LOGO)?;
            let breite = b["breite"].as_u64().and_then(|b| u32::try_from(b).ok()).filter(|b| (1..=2000).contains(b));
            Some(Bild { name: b["name"].as_str()?.into(), daten: Arc::new(daten), breite })
        };
        Some(Self {
            nr: u32::try_from(v["nr"].as_u64()?).ok()?,
            name: v["name"].as_str()?.into(),
            gestalt: gestalt::ordnen(gestalt.filter(|m| gut(&m.ort)).collect()),
            links: links.filter(|l| gut(&l.ort) && gestalt::ziel(&l.ziel).is_some()).collect(),
            bilder: feld(&v["bilder"]).iter().filter_map(bild).collect(),
            text,
        })
    }
}

impl Signaturen {
    pub fn json(&self) -> Value {
        let vorgabe = |v: &Vorgabe| json!({"postfach": v.postfach, "neu": v.neu, "antwort": v.antwort});
        json!({
            "liste": self.liste.iter().map(Signatur::json).collect::<Vec<_>>(),
            "vorgaben": self.vorgaben.iter().map(vorgabe).collect::<Vec<_>>(),
        })
    }

    /// `v` ist die ganze Datei der Einstellungen. Bis 1.3.0 gab es darin genau eine Signatur, nur Text. Die bleibt.
    pub fn lesen(v: &Value) -> Self {
        let Some(neu) = v["signaturen"].as_object() else { return Self::von_frueher(v) };
        let mut aus = Self::default();
        for s in neu.get("liste").and_then(Value::as_array).into_iter().flatten().filter_map(Signatur::lesen) {
            if aus.eine(s.nr).is_none() && aus.liste.len() < VIELE {
                aus.liste.push(s);
            }
        }
        for v in neu.get("vorgaben").and_then(Value::as_array).into_iter().flatten() {
            let Some(postfach) = v["postfach"].as_str().map(str::to_lowercase) else { continue };
            let nr = |w: &Value| w.as_u64().and_then(|n| u32::try_from(n).ok()).filter(|n| aus.eine(*n).is_some());
            let neu = Vorgabe { postfach, neu: nr(&v["neu"]), antwort: nr(&v["antwort"]) };
            if !aus.vorgaben.iter().any(|a| a.postfach == neu.postfach) {
                aus.vorgaben.push(neu);
            }
        }
        aus
    }

    fn von_frueher(v: &Value) -> Self {
        let Some(text) = v["signatur"].as_str().filter(|t| !t.trim().is_empty()) else { return Self::default() };
        let nr = |feld: &str| v[feld].as_bool().unwrap_or(true).then_some(1);
        Self {
            liste: vec![Signatur { nr: 1, name: t!("Meine Signatur").into(), text: text.into(), ..Signatur::default() }],
            vorgaben: vec![Vorgabe { postfach: String::new(), neu: nr("signatur_neu"), antwort: nr("signatur_antwort") }],
        }
    }

    pub fn eine(&self, nr: u32) -> Option<&Signatur> {
        self.liste.iter().find(|s| s.nr == nr)
    }

    pub fn eine_mut(&mut self, nr: u32) -> Option<&mut Signatur> {
        self.liste.iter_mut().find(|s| s.nr == nr)
    }

    /// Was für dieses Postfach gilt.
    pub fn vorgabe(&self, postfach: &str) -> Vorgabe {
        let eigen = self.vorgaben.iter().find(|v| !v.postfach.is_empty() && v.postfach.eq_ignore_ascii_case(postfach));
        eigen.or_else(|| self.vorgaben.iter().find(|v| v.postfach.is_empty())).cloned().unwrap_or_default()
    }

    /// Was unter einer neuen Mail oder einer Antwort aus diesem Postfach von allein steht.
    pub fn von_allein(&self, postfach: &str, antwort: bool) -> Option<&Signatur> {
        let v = self.vorgabe(postfach);
        self.eine(if antwort { v.antwort } else { v.neu }?)
    }

    /// Welche in dieser Mail steht, und wo. Von zweien, die passen, die längere.
    pub fn wo(&self, text: &str) -> Option<(Range<usize>, u32)> {
        let da = self.liste.iter().filter_map(|s| Some((s.finden(text)?, s.nr)));
        da.max_by_key(|(o, nr)| (o.len(), std::cmp::Reverse(*nr)))
    }

    pub fn vorgeben(&mut self, postfach: &str, antwort: bool, nr: Option<u32>) {
        let mut v = Vorgabe { postfach: postfach.to_lowercase(), ..self.vorgabe(postfach) };
        *(if antwort { &mut v.antwort } else { &mut v.neu }) = nr;
        self.vorgaben.retain(|a| a.postfach != v.postfach);
        self.vorgaben.push(v);
    }

    /// Nimmt eine Signatur dazu und sagt ihre Nummer. Gibt es den Namen schon, bekommt sie eine Zahl dahinter.
    /// Die allererste steht gleich unter allen Mails.
    pub fn dazu(&mut self, mut s: Signatur) -> Option<u32> {
        if self.liste.len() >= VIELE {
            return None;
        }
        let name = if s.name.trim().is_empty() { t!("Signatur").to_string() } else { s.name.trim().to_string() };
        let frei = |n: &String| !self.liste.iter().any(|s| s.name.eq_ignore_ascii_case(n));
        s.name = std::iter::once(name.clone()).chain((2..).map(|i| format!("{name} {i}"))).find(frei)?;
        s.nr = self.liste.iter().map(|s| s.nr).max().unwrap_or(0).checked_add(1)?;
        let nr = s.nr;
        if self.liste.is_empty() {
            self.vorgaben = vec![Vorgabe { postfach: String::new(), neu: Some(nr), antwort: Some(nr) }];
        }
        self.liste.push(s);
        Some(nr)
    }

    pub fn weg(&mut self, nr: u32) {
        self.liste.retain(|s| s.nr != nr);
        for v in &mut self.vorgaben {
            v.neu = v.neu.filter(|n| *n != nr);
            v.antwort = v.antwort.filter(|n| *n != nr);
        }
    }
}

/// Was eine Signatur in diesem Text ersetzt, und was davor und dahinter noch an Abstand kommt.
/// Darüber bleibt Platz zum Schreiben, darunter steht, worauf man antwortet.
pub fn platz(text: &str) -> (Range<usize>, &'static str, &'static str) {
    match text.find("\n________________________________\n") {
        Some(i) => (text[..i].trim_end().len()..i, "\n\n", "\n\n"),
        None => (text.trim_end().len()..text.len(), "\n\n", ""),
    }
}

/// Der Name für das nächste Logo in dieser Signatur.
pub fn logoname(bilder: &[Bild], art: &str) -> String {
    let art = if art.eq_ignore_ascii_case("jpg") { "jpeg" } else { art };
    let name = |i: usize| if i == 1 { format!("Logo.{art}") } else { format!("Logo {i}.{art}") };
    (1..).map(name).find(|n| !bilder.iter().any(|b| b.name == *n)).unwrap_or_default()
}

/// Welche Art Bild das ist, an den ersten Bytes erkannt. Nur, was jedes Mailprogramm zeigt.
pub fn bildart(daten: &[u8]) -> Option<&'static str> {
    match daten {
        [0x89, b'P', b'N', b'G', ..] => Some("png"),
        [0xFF, 0xD8, 0xFF, ..] => Some("jpeg"),
        [b'G', b'I', b'F', b'8', ..] => Some("gif"),
        _ => None,
    }
}

/// So breit ist das Bild in Punkten.
pub fn bildbreite(d: &[u8]) -> Option<u32> {
    match bildart(d)? {
        "png" => gestalt::png_breite(d),
        "gif" => Some(u16::from_le_bytes(d.get(6..8)?.try_into().ok()?).into()),
        _ => {
            let mut i = 2;
            loop {
                let (&[0xFF, art], lang) = (d.get(i..i + 2)?, d.get(i + 2..i + 4)?) else {
                    return None;
                };
                let lang = u16::from_be_bytes(lang.try_into().ok()?) as usize;
                // Die Maße stehen im Rahmen, den es in mehreren Sorten gibt.
                if matches!(art, 0xC0..=0xCF) && !matches!(art, 0xC4 | 0xC8 | 0xCC) {
                    return Some(u16::from_be_bytes(d.get(i + 7..i + 9)?.try_into().ok()?).into());
                }
                i += 2 + lang.max(2);
            }
        }
    }
}

/// Outlook schreibt seine Dateien je nach Alter in UTF-8, UTF-16 oder der alten Tabelle von Windows.
fn entziffern(d: &[u8]) -> String {
    let weit = |b: fn([u8; 2]) -> u16| {
        let zeichen: Vec<u16> = d[2..].as_chunks::<2>().0.iter().map(|p| b(*p)).collect();
        String::from_utf16_lossy(&zeichen)
    };
    match d {
        [0xFF, 0xFE, ..] => return weit(u16::from_le_bytes),
        [0xFE, 0xFF, ..] => return weit(u16::from_be_bytes),
        _ => {}
    }
    if let Ok(t) = std::str::from_utf8(d.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(d)) {
        return t.into();
    }
    const OBEN: [char; 32] = [
        '€', ' ', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', ' ', 'Ž', ' ', ' ', '‘', '’', '“', '”', '•', '–', '—',
        '˜', '™', 'š', '›', 'œ', ' ', 'ž', 'Ÿ',
    ];
    d.iter().map(|b| if (0x80..0xA0).contains(b) { OBEN[usize::from(b - 0x80)] } else { char::from(*b) }).collect()
}

/// Eine Signatur, wie Outlook sie auf dem PC liegen hat. `holen` liest ein Bild, das daneben liegt.
/// Zurück kommt auch, wie viele Bilder fehlen.
pub fn aus_outlook(name: &str, datei: &[u8], mut holen: impl FnMut(&str) -> Option<Vec<u8>>) -> (Signatur, usize) {
    let roh = html::absatz_als_zeile(&entziffern(datei));
    let mut fehlen = 0;
    let roh = html::bildquellen(&roh, |q| {
        let klein = q.to_ascii_lowercase();
        if klein.starts_with("data:image/") {
            return None;
        }
        // Nie aus dem Netz, und nichts, was woanders auf dem PC liegt.
        let hier = !q.contains(':') && !q.starts_with(['/', '\\']) && !q.split(['/', '\\']).any(|t| t == "..");
        let da = hier.then(|| holen(&html::entprozent(q))).flatten().filter(|d| d.len() <= LOGO);
        let Some((d, art)) = da.and_then(|d| bildart(&d).map(|a| (d, a))) else {
            fehlen += 1;
            return None;
        };
        Some(format!("data:image/{art};base64,{}", BASE64_STANDARD.encode(d)))
    });
    let heisst = |i: usize, art: &str| if i == 0 { format!("Logo.{art}") } else { format!("Logo {}.{art}", i + 1) };
    let g = html::gelesen(&roh, true, &heisst);
    let bilder = html::bilder_im_text(&roh)
        .into_iter()
        .enumerate()
        .filter_map(|(i, (art, daten))| {
            let (name, daten) = (heisst(i, art), BASE64_STANDARD.decode(daten.trim()).ok()?);
            let breite = g.breiten.iter().find(|(n, _)| *n == name).map(|(_, b)| *b);
            Some(Bild { breite: breite.or_else(|| bildbreite(&daten)), daten: Arc::new(daten), name })
        })
        .collect();
    (Signatur { nr: 0, name: name.into(), text: g.text, gestalt: g.marken, links: g.links, bilder }.fertig(), fehlen)
}

/// Der Satz nach dem Übernehmen aus Outlook.
pub fn uebernommen(viele: usize, fehlen: usize) -> String {
    let mut satz = match viele {
        0 => return t!("In Outlook auf diesem PC liegt keine neue Signatur.").into(),
        1 => t!("Eine Signatur übernommen.").to_string(),
        n => tf!("{n} Signaturen übernommen."; n),
    };
    if fehlen > 0 {
        satz += " ";
        satz += t!("Manche Bilder ließen sich nicht mitnehmen, füg sie von Hand ein.");
    }
    satz
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gestalt::Stil;

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\x01\x90\0\0\0\x40";

    fn firma() -> Signatur {
        let text = "Viele Grüße\nPascal Beispiel\nfirma.example\n[Logo.png]";
        let ab = |t: &str| text.find(t).unwrap()..text.find(t).unwrap() + t.len();
        Signatur {
            nr: 4,
            name: "Firma".into(),
            text: text.into(),
            gestalt: vec![Marke { ort: ab("Pascal Beispiel"), stil: Stil::Fett }],
            links: vec![Link { ort: ab("firma.example"), ziel: "https://firma.example".into() }],
            bilder: vec![Bild { name: "Logo.png".into(), daten: Arc::new(PNG.to_vec()), breite: Some(160) }],
        }
    }

    #[test]
    fn die_alte_bleibt() {
        let v = json!({"signatur": "Viele Grüße\nPascal\n", "signatur_neu": true, "signatur_antwort": false});
        let s = Signaturen::lesen(&v);
        assert_eq!(s.liste.len(), 1);
        assert_eq!(s.von_allein("pascal@firma.example", false).unwrap().text, "Viele Grüße\nPascal\n");
        assert_eq!(s.von_allein("pascal@firma.example", true), None);
        // Fehlen die Haken, galten sie als gesetzt.
        assert!(Signaturen::lesen(&json!({"signatur": "x"})).von_allein("", true).is_some());
        assert_eq!(Signaturen::lesen(&json!({"signatur": " \n"})), Signaturen::default());
        // Wer danach alle löscht, bekommt die alte nicht zurück.
        assert_eq!(Signaturen::lesen(&json!({"signatur": "x", "signaturen": {"liste": []}})), Signaturen::default());
    }

    #[test]
    fn hin_und_zurueck() {
        let mut s = Signaturen { liste: vec![firma()], vorgaben: vec![] };
        s.vorgeben("Support@Firma.example", true, Some(4));
        assert_eq!(Signaturen::lesen(&json!({"signaturen": s.json()})), s);
    }

    #[test]
    fn kaputtes_schadet_nicht() {
        let liste = json!([
            7, {"nr": 1}, {"nr": 1, "name": "a", "text": "aüb", "gestalt": [{"ort": {"start": 2, "end": 3}, "stil": "Fett"},
            {"ort": {"start": 0, "end": 99}, "stil": "Fett"}, 5], "links": [{"ort": {"start": 0, "end": 1}, "ziel": "file://x"}],
            "bilder": [{"name": "Logo.png", "daten": "%%"}]}, {"nr": 1, "name": "doppelt", "text": "x"}
        ]);
        let s = Signaturen::lesen(
            &json!({"signaturen": {"liste": liste, "vorgaben": [{"postfach": "", "neu": 9, "antwort": 1}, 3]}}),
        );
        assert_eq!(s.liste, [Signatur { nr: 1, name: "a".into(), text: "aüb".into(), ..Signatur::default() }]);
        assert_eq!(s.vorgaben, [Vorgabe { postfach: String::new(), neu: None, antwort: Some(1) }]);
    }

    #[test]
    fn je_postfach() {
        let mut s = Signaturen::default();
        let a = s.dazu(Signatur { name: "Firma".into(), ..Signatur::default() }).unwrap();
        let b = s.dazu(Signatur { name: "firma".into(), ..Signatur::default() }).unwrap();
        assert_eq!(s.eine(b).unwrap().name, "firma 2");
        let von = |s: &Signaturen, p: &str, antwort| s.von_allein(p, antwort).map(|s| s.nr);
        assert_eq!((von(&s, "x@firma.example", false), von(&s, "", true)), (Some(a), Some(a)), "die erste gilt gleich überall");
        s.vorgeben("Support@firma.example", false, Some(b));
        assert_eq!((von(&s, "support@FIRMA.example", false), von(&s, "support@firma.example", true)), (Some(b), Some(a)));
        s.vorgeben("", true, None);
        assert_eq!((von(&s, "pascal@firma.example", true), von(&s, "support@firma.example", true)), (None, Some(a)));
        s.weg(b);
        assert_eq!(von(&s, "support@firma.example", false), None);
        assert_eq!(von(&s, "pascal@firma.example", false), Some(a));
        for _ in 0..VIELE {
            s.dazu(Signatur::default());
        }
        assert_eq!(s.liste.len(), VIELE);
    }

    #[test]
    fn ohne_rand_und_wiederfinden() {
        let mut s = firma();
        s.text = format!("\n\n{} \n", s.text);
        s.gestalt[0].ort = s.gestalt[0].ort.start + 2..s.gestalt[0].ort.end + 2;
        s.links[0].ort = s.links[0].ort.start + 2..s.links[0].ort.end + 2;
        assert_eq!(s.fertig(), firma());
        s.text = "Nur Text".into();
        assert!(s.fertig().bilder.is_empty(), "das Logo steht nicht mehr da");

        let mail = "Hallo Jana,\n\nViele Grüße\nPascal Beispiel\nfirma.example\n[Bild 3.png]\n\nAlt";
        let ort = firma().finden(mail).unwrap();
        assert_eq!(&mail[ort], "Viele Grüße\nPascal Beispiel\nfirma.example\n[Bild 3.png]");
        for nicht in [
            "",
            "Viele Grüße",
            "Viele Grüße\nPascal Beispiel\nfirma.example\n",
            "Viele Grüße\nPascal Beispiel\nfirma.example\n[Bild\n]",
        ] {
            assert_eq!(firma().finden(nicht), None, "{nicht}");
        }
        assert_eq!(Signatur::default().finden("x"), None);
        let kurz = Signatur { text: "P".into(), ..Signatur::default() };
        assert_eq!(kurz.finden("Projekt P\nPlan\nP\nEnde"), Some(15..16));
        assert_eq!(kurz.finden("Projekt P"), None);
        let bild = Signatur { text: "[Logo.png]".into(), ..firma() };
        assert!(bild.ist("[Logo.png]") && !bild.ist("[Logo.png]x") && firma().ist(&firma().text) && !firma().ist("Viele Grüße"));
    }

    #[test]
    fn wohin_sie_kommt() {
        let mit = |t: &str| {
            let (o, davor, danach) = platz(t);
            format!("{}{davor}S{danach}{}", &t[..o.start], &t[o.end..])
        };
        assert_eq!(mit(""), "\n\nS");
        assert_eq!(mit("Bitte um Angebot\n"), "Bitte um Angebot\n\nS");
        let alt = "\n________________________________\nVon: Jana";
        assert_eq!(mit(&format!("\n\n{alt}")), format!("\n\nS\n\n{alt}"));
        assert_eq!(mit(&format!("Hallo\n\n{alt}")), format!("Hallo\n\nS\n\n{alt}"));
        // Hin und her gewechselt wächst der Abstand nicht.
        assert_eq!(mit(&mit(alt).replace('S', "")), mit(alt));
        assert_eq!(mit(&mit("").replace('S', "")), mit(""));
    }

    #[test]
    fn aus_outlook_mit_logo() {
        // So legt Word sie ab: jede Zeile ein Absatz, das Bild einmal für Word und einmal für alle anderen.
        let h = "<html><head><meta charset=windows-1252><style>p.MsoNormal{margin:0cm}</style></head><body>\r\n\
            <p class=MsoNormal><span style='font-size:11.0pt'>Viele Gr\u{fc}\u{df}e<o:p></o:p></span></p>\r\n\
            <p class=MsoNormal><o:p>&nbsp;</o:p></p>\r\n\
            <p class=MsoNormal><b><span style='color:#C00000'>Pascal\r\nBeispiel</span></b><o:p></o:p></p>\r\n\
            <p class=MsoNormal><a href=\"https://firma.example/\">Unsere Seite</a>, <a href=\"mailto:pascal@firma.example\">pascal@firma.example</a></p>\r\n\
            <p class=MsoNormal><!--[if gte vml 1]><v:shape><v:imagedata src=\"Firma-Dateien/image002.png\"/></v:shape><![endif]-->\
            <![if !vml]><img border=0 width=200 height=32 src=\"Meine%20Firma-Dateien/image001.png\"><![endif]></p></body></html>";
        let bytes: Vec<u8> = h.chars().map(|c| c as u8).collect();
        let mut gefragt = vec![];
        let (s, fehlen) = aus_outlook("Firma", &bytes, |q| {
            gefragt.push(q.to_string());
            Some(PNG.to_vec())
        });
        assert_eq!(s.text, "Viele Grüße\n\nPascal Beispiel\nUnsere Seite, pascal@firma.example\n[Logo.png]");
        assert_eq!((gefragt, fehlen), (vec!["Meine Firma-Dateien/image001.png".to_string()], 0));
        assert_eq!(
            s.gestalt.iter().map(|m| (m.stil, &s.text[m.ort.clone()])).collect::<Vec<_>>(),
            [(Stil::Fett, "Pascal Beispiel"), (Stil::Rot, "Pascal Beispiel")]
        );
        let links: Vec<_> = s.links.iter().map(|l| (&s.text[l.ort.clone()], l.ziel.as_str())).collect();
        assert_eq!(links, [("Unsere Seite", "https://firma.example/"), ("pascal@firma.example", "mailto:pascal@firma.example")]);
        assert_eq!((s.bilder[0].breite, &s.bilder[0].daten[..]), (Some(200), PNG));
    }

    #[test]
    fn aus_outlook_nur_von_hier() {
        let lies = |h: &str, da: Option<&[u8]>| {
            let mut gefragt = 0;
            let (s, fehlen) = aus_outlook("x", h.as_bytes(), |_| {
                gefragt += 1;
                da.map(<[u8]>::to_vec)
            });
            (s.bilder.len(), fehlen, gefragt)
        };
        for q in ["https://boese.example/x.png", "../../geheim.png", "C:/x.png", "//server/x.png", "file:///c:/x.png"] {
            assert_eq!(lies(&format!("a<img src=\"{q}\">"), Some(PNG)), (0, 1, 0), "{q}");
        }
        assert_eq!(lies("a<img src='x.png'>", None), (0, 1, 1));
        assert_eq!(lies("a<img src='x.png'>", Some(b"MZ kein Bild")), (0, 1, 1));
        // UTF-16 und Tabellen zur Anordnung.
        let weit: Vec<u8> = [0xFEFF].into_iter().chain("<p>Grüße 🌿</p>".encode_utf16()).flat_map(u16::to_le_bytes).collect();
        assert_eq!(aus_outlook("x", &weit, |_| None).0.text, "Grüße 🌿");
        let t = "<table><tr><td><p>Pascal</p></td><td><p>Firma</p></td></tr><tr><td><p>Telefon</p></td></tr></table>";
        let t = aus_outlook("x", t.as_bytes(), |_| None).0.text;
        assert_eq!(t.split_whitespace().collect::<Vec<_>>(), ["Pascal", "Firma", "Telefon"], "{t:?}");
    }

    #[test]
    fn masse_der_bilder() {
        assert_eq!((bildart(PNG), bildbreite(PNG)), (Some("png"), Some(400)));
        assert_eq!(bildbreite(b"GIF89a\x2C\x01\x10\0"), Some(300));
        let jpeg = b"\xFF\xD8\xFF\xE0\0\x04ab\xFF\xC0\0\x11\x08\0\x40\x01\x2C\x03";
        assert_eq!((bildart(jpeg), bildbreite(jpeg)), (Some("jpeg"), Some(300)));
        for kaputt in [&b""[..], b"\xFF\xD8\xFF", b"\xFF\xD8\xFF\xE0\0\0", b"GIF8", b"<svg>"] {
            assert_eq!(bildbreite(kaputt), None);
        }
        let logo = |n: &str| Bild { name: n.into(), daten: Arc::default(), breite: None };
        assert_eq!(logoname(&[logo("Logo.png")], "png"), "Logo 2.png");
        assert_eq!(logoname(&[], "jpg"), "Logo.jpeg");
    }
}
