//! IMAP nach RFC 3501 und 9051: Befehle hinschicken, Antworten zerlegen.

use super::leitung::{Leitung, Schutz, Ziel};
use crate::{Erg, Fehler, netz::Geheim};
use base64::prelude::*;
use deskpulse_kern::{t, tf};

/// Ein Wert aus einer Antwort.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Wert {
    Nichts,
    /// Ohne Anführungszeichen: Zahlen, Fahnen, Namen wie `BODY[HEADER]`.
    Wort(String),
    Text(Vec<u8>),
    Liste(Vec<Wert>),
}

impl Wert {
    pub fn text(&self) -> String {
        match self {
            Self::Wort(w) => w.clone(),
            Self::Text(t) => String::from_utf8_lossy(t).into(),
            _ => String::new(),
        }
    }

    pub fn ist(&self, was: &str) -> bool {
        matches!(self, Self::Wort(w) if w.eq_ignore_ascii_case(was))
    }

    pub fn liste(&self) -> &[Wert] {
        if let Self::Liste(l) = self { l } else { &[] }
    }

    pub fn zahl(&self) -> Option<u32> {
        if let Self::Wort(w) = self { w.parse().ok() } else { None }
    }

    pub fn daten(&self) -> &[u8] {
        if let Self::Text(t) = self { t } else { &[] }
    }

    /// In einer Liste aus Name und Wert, wie bei FETCH.
    pub fn zu(&self, name: &str) -> &Wert {
        let l = self.liste();
        l.chunks_exact(2).find(|p| p[0].ist(name)).map_or(&Wert::Nichts, |p| &p[1])
    }
}

/// Tiefer verschachtelt ist keine echte Mail, und der Stapel ist endlich.
const TIEFE: usize = 60;

/// Teil eines Befehls.
pub(super) enum Arg<'a> {
    Roh(&'a str),
    /// Fremder Text. Geht nie als Teil des Befehls durch.
    Text(&'a str),
    Daten(&'a [u8]),
}

/// Was auf einen Befehl kam: alles ohne Marke und der Text der letzten Zeile.
#[derive(Debug, Default)]
pub(super) struct Antwort {
    pub zeilen: Vec<Vec<Wert>>,
    /// Was in eckigen Klammern stand, auch in `* OK`.
    pub codes: Vec<String>,
}

pub(super) struct Sprache {
    leitung: Leitung,
    nr: u32,
    pub kann: Vec<String>,
    /// Der Wortlaut vom letzten Nein.
    nein: String,
}

/// `[COPYUID 1 2 3] Fertig` in Code und Satz.
fn code(rest: &str) -> (String, &str) {
    let rest = rest.trim_start();
    match rest.strip_prefix('[').and_then(|r| r.split_once(']')) {
        Some((c, satz)) => (c.into(), satz.trim()),
        None => (String::new(), rest),
    }
}

/// Der Satz des Servers, gekürzt und ohne Steuerzeichen.
pub(super) fn satz(t: &str) -> String {
    t.chars().filter(|c| !c.is_control()).take(200).collect()
}

fn nein(rest: &str) -> Fehler {
    let (c, s) = code(rest);
    let c = c.to_ascii_uppercase();
    let grund = match c.split(' ').next().unwrap_or("") {
        "AUTHENTICATIONFAILED" | "AUTHORIZATIONFAILED" | "EXPIRED" => return Fehler::Anmeldung,
        "UNAVAILABLE" | "INUSE" | "LIMIT" | "SERVERBUG" => {
            return Fehler::Netz(tf!("Der Server ist gerade überlastet. {}", satz(s)));
        }
        "OVERQUOTA" => t!("Dein Postfach ist voll."),
        "ALREADYEXISTS" => t!("Diesen Namen gibt es dort schon."),
        "NONEXISTENT" | "TRYCREATE" => t!("Das gibt es auf dem Server nicht mehr."),
        "NOPERM" => t!("Dafür fehlt dem Konto das Recht."),
        _ => return Fehler::Abgelehnt("NO".into(), satz(s)),
    };
    Fehler::Fehlt(grund.into())
}

struct Leser<'a> {
    l: &'a mut Leitung,
    zeile: Vec<u8>,
    i: usize,
}

fn kaputt() -> Fehler {
    Fehler::Antwort(t!("eine IMAP-Zeile, die nicht aufgeht").into())
}

impl Leser<'_> {
    fn werte(&mut self, tiefe: usize) -> Erg<Vec<Wert>> {
        if tiefe > TIEFE {
            return Err(kaputt());
        }
        let mut aus = vec![];
        loop {
            match self.zeile.get(self.i) {
                None if tiefe == 0 => return Ok(aus),
                None => return Err(kaputt()),
                Some(b' ') => self.i += 1,
                Some(b')') if tiefe > 0 => {
                    self.i += 1;
                    return Ok(aus);
                }
                Some(b'(') => {
                    self.i += 1;
                    aus.push(Wert::Liste(self.werte(tiefe + 1)?));
                }
                Some(b'"') => aus.push(Wert::Text(self.in_zeichen()?)),
                Some(b'{') => aus.push(Wert::Text(self.am_stueck()?)),
                Some(_) => aus.push(self.wort()),
            }
        }
    }

    fn in_zeichen(&mut self) -> Erg<Vec<u8>> {
        let mut aus = vec![];
        self.i += 1;
        loop {
            match self.zeile.get(self.i).ok_or_else(kaputt)? {
                b'"' => {
                    self.i += 1;
                    return Ok(aus);
                }
                b'\\' => {
                    aus.push(*self.zeile.get(self.i + 1).ok_or_else(kaputt)?);
                    self.i += 2;
                }
                b => {
                    aus.push(*b);
                    self.i += 1;
                }
            }
        }
    }

    /// `{12}` am Ende der Zeile: Danach kommen so viele Bytes, dann geht die Zeile weiter.
    fn am_stueck(&mut self) -> Erg<Vec<u8>> {
        let n = std::str::from_utf8(&self.zeile[self.i + 1..]).ok().and_then(|t| t.strip_suffix('}'));
        let n = n.and_then(|t| t.trim_end_matches('+').parse().ok()).ok_or_else(kaputt)?;
        let daten = self.l.genau(n)?;
        self.zeile = self.l.zeile()?;
        self.i = 0;
        Ok(daten)
    }

    fn wort(&mut self) -> Wert {
        let (ab, mut klammer) = (self.i, 0usize);
        while let Some(b) = self.zeile.get(self.i) {
            match b {
                b'[' => klammer += 1,
                b']' => klammer = klammer.saturating_sub(1),
                b' ' | b'(' | b')' if klammer == 0 => break,
                _ => {}
            }
            self.i += 1;
        }
        // Eine schließende Klammer ganz außen gehört nirgends hin.
        if self.i == ab {
            self.i += 1;
        }
        let w = String::from_utf8_lossy(&self.zeile[ab..self.i]);
        if w.eq_ignore_ascii_case("NIL") { Wert::Nichts } else { Wert::Wort(w.into()) }
    }
}

/// Passt der Text zwischen Anführungszeichen?
fn einfach(t: &str) -> bool {
    t.len() < 500 && t.bytes().all(|b| (0x20..0x7F).contains(&b))
}

fn in_anfuehrung(t: &str) -> String {
    format!("\"{}\"", t.replace('\\', "\\\\").replace('"', "\\\""))
}

/// Name und Passwort für AUTH PLAIN, bei IMAP und SMTP gleich.
pub(super) fn plain(name: &str, geheim: &Geheim) -> String {
    BASE64_STANDARD.encode(format!("\0{name}\0{}", geheim.als_text()))
}

impl Sprache {
    /// Verbindet und schützt die Leitung, meldet aber noch niemanden an.
    pub fn neu(z: &Ziel) -> Erg<Self> {
        let mut s = Self { leitung: Leitung::neu(z)?, nr: 0, kann: vec![], nein: String::new() };
        s.gruss()?;
        if z.schutz == Schutz::Danach {
            if !s.hat("STARTTLS") {
                return Err(Fehler::Unsicher(t!("Der Server bietet keine Verschlüsselung an.").into()));
            }
            s.tun("STARTTLS")?;
            s.leitung.schuetzen(&z.host)?;
            // Was vorher offen kam, gilt nicht.
            s.kann.clear();
            s.koennen()?;
        }
        Ok(s)
    }

    #[cfg(test)]
    pub fn probe(l: Leitung) -> Self {
        Self { leitung: l, nr: 0, kann: vec![], nein: String::new() }
    }

    fn gruss(&mut self) -> Erg<()> {
        let z = self.leitung.zeile()?;
        let z = String::from_utf8_lossy(&z).into_owned();
        match z.split_once(' ') {
            Some(("*", r)) if r.to_ascii_uppercase().starts_with("OK") => {}
            Some(("*", r)) if r.to_ascii_uppercase().starts_with("BYE") => {
                return Err(Fehler::Netz(tf!("Der Server ist gerade überlastet. {}", satz(&r[3..]))));
            }
            _ => return Err(Fehler::Fehlt(t!("Unter dieser Adresse gibt es kein IMAP.").into())),
        }
        self.koennen()
    }

    fn koennen(&mut self) -> Erg<()> {
        self.tun("CAPABILITY").map(|_| ())
    }

    pub fn hat(&self, was: &str) -> bool {
        self.kann.iter().any(|k| k.eq_ignore_ascii_case(was))
    }

    pub fn anmelden(&mut self, name: &str, geheim: &Geheim) -> Erg<()> {
        if self.hat("AUTH=PLAIN") {
            self.nr += 1;
            let marke = format!("a{}", self.nr);
            self.leitung.schreiben(format!("{marke} AUTHENTICATE PLAIN\r\n").as_bytes())?;
            if self.weiter(&marke)? {
                self.leitung.schreiben((plain(name, geheim) + "\r\n").as_bytes())?;
            }
            self.lesen(&marke)
        } else if self.hat("LOGINDISABLED") {
            return Err(Fehler::Fehlt(t!("Der Server nimmt keine Anmeldung mit Passwort an.").into()));
        } else {
            self.befehl(&[Arg::Roh("LOGIN "), Arg::Text(name), Arg::Roh(" "), Arg::Text(&geheim.als_text())])
        }
        // Manche nennen beim Nein keinen Grund. Hier gibt es nur einen.
        .map_err(|f| if matches!(f, Fehler::Abgelehnt(..)) { Fehler::Anmeldung } else { f })?;
        // Nach der Anmeldung kann der Server oft mehr.
        self.kann.clear();
        self.koennen()
    }

    /// Mit einem Zugriff vom Anbieter statt mit einem Passwort. `beweis` kommt aus `ausweis::xoauth2`.
    pub fn vorzeigen(&mut self, beweis: &str) -> Erg<()> {
        self.nr += 1;
        let marke = format!("a{}", self.nr);
        self.leitung.schreiben(format!("{marke} AUTHENTICATE XOAUTH2\r\n").as_bytes())?;
        if self.weiter(&marke)? {
            self.leitung.schreiben(format!("{beweis}\r\n").as_bytes())?;
            // Beim Nein kommt erst der Grund als Rückfrage. Darauf gehört eine leere Zeile.
            if self.weiter(&marke)? {
                self.leitung.schreiben(b"\r\n")?;
            }
        }
        // Der Wortlaut soll mit, sonst weiß niemand, ob das Konto falsch ist oder IMAP aus.
        self.lesen(&marke).map_err(|f| match f {
            Fehler::Abgelehnt(..) | Fehler::Anmeldung => Fehler::Abgelehnt("NO".into(), std::mem::take(&mut self.nein)),
            f => f,
        })?;
        self.kann.clear();
        self.koennen()
    }

    pub fn tun(&mut self, was: &str) -> Erg<Antwort> {
        self.befehl(&[Arg::Roh(was)])
    }

    pub fn befehl(&mut self, teile: &[Arg]) -> Erg<Antwort> {
        self.nr += 1;
        let marke = format!("a{}", self.nr);
        let mut puffer = format!("{marke} ").into_bytes();
        for t in teile {
            let daten = match t {
                Arg::Roh(r) => {
                    puffer.extend_from_slice(r.as_bytes());
                    continue;
                }
                Arg::Text(t) if einfach(t) => {
                    puffer.extend_from_slice(in_anfuehrung(t).as_bytes());
                    continue;
                }
                Arg::Text(t) => t.as_bytes(),
                Arg::Daten(d) => d,
            };
            puffer.extend_from_slice(format!("{{{}}}\r\n", daten.len()).as_bytes());
            self.leitung.schreiben(&std::mem::take(&mut puffer))?;
            if !self.weiter(&marke)? {
                // Der Server will die Daten nicht und hat schon gesagt, warum.
                return self.lesen(&marke);
            }
            puffer.extend_from_slice(daten);
        }
        puffer.extend_from_slice(b"\r\n");
        self.leitung.schreiben(&puffer)?;
        self.lesen(&marke)
    }

    /// Wartet auf das `+`. Bei einem Nein steht es danach wieder zum Lesen bereit.
    fn weiter(&mut self, marke: &str) -> Erg<bool> {
        loop {
            let z = self.leitung.zeile()?;
            if z.first() == Some(&b'+') {
                return Ok(true);
            }
            if z.starts_with(marke.as_bytes()) {
                self.leitung.zurueck(&z);
                return Ok(false);
            }
            // Anderes kündigt der Server nur an, zum Beispiel eine neue Mail.
        }
    }

    fn lesen(&mut self, marke: &str) -> Erg<Antwort> {
        let mut a = Antwort::default();
        loop {
            let z = self.leitung.zeile()?;
            if let Some(rest) = z.strip_prefix(marke.as_bytes()).filter(|r| r.first() == Some(&b' ')) {
                let rest = String::from_utf8_lossy(rest).trim().to_string();
                let (wie, rest) = rest.split_once(' ').unwrap_or((&rest, ""));
                return match wie.to_ascii_uppercase().as_str() {
                    "OK" => {
                        self.merken(&mut a, code(rest).0);
                        Ok(a)
                    }
                    "NO" => {
                        self.nein = satz(rest);
                        Err(nein(rest))
                    }
                    _ => Err(Fehler::Antwort(tf!("Der Server versteht einen Befehl nicht. {}", satz(rest)))),
                };
            }
            self.ohne_marke(z, &mut a)?;
        }
    }

    fn merken(&mut self, a: &mut Antwort, c: String) {
        if let Some(k) = c.to_ascii_uppercase().strip_prefix("CAPABILITY ") {
            self.kann = k.split_ascii_whitespace().map(String::from).collect();
        }
        if !c.is_empty() {
            a.codes.push(c);
        }
    }

    fn ohne_marke(&mut self, z: Vec<u8>, a: &mut Antwort) -> Erg<()> {
        let Some(rest) = z.strip_prefix(b"* ") else { return Ok(()) };
        // Diese Zeilen sind Sätze, keine Listen.
        let anfang = String::from_utf8_lossy(&rest[..rest.len().min(4)]).to_ascii_uppercase();
        if ["OK ", "NO ", "BAD "].iter().any(|w| anfang.starts_with(w)) {
            let t = String::from_utf8_lossy(rest).into_owned();
            let c = code(t.split_once(' ').map_or("", |(_, r)| r)).0;
            self.merken(a, c);
            return Ok(());
        }
        if anfang.starts_with("BYE") {
            return Err(Fehler::Netz(t!("Der Server hat die Verbindung beendet.").into()));
        }
        let mut l = Leser { zeile: rest.to_vec(), i: 0, l: &mut self.leitung };
        let w = l.werte(0)?;
        if w.first().is_some_and(|w| w.ist("CAPABILITY")) {
            self.kann = w[1..].iter().map(|w| w.text().to_ascii_uppercase()).collect();
        }
        a.zeilen.push(w);
        Ok(())
    }

    /// Wartet mit IDLE höchstens so lange, bis sich im offenen Ordner etwas tut.
    pub fn lauschen(&mut self, hoechstens: std::time::Duration, bereit: &mut dyn FnMut() -> bool) -> Erg<Lauschen> {
        self.nr += 1;
        let marke = format!("a{}", self.nr);
        self.leitung.schreiben(format!("{marke} IDLE\r\n").as_bytes())?;
        if !self.weiter(&marke)? {
            self.lesen(&marke)?;
            return Err(Fehler::Fehlt(t!("Der Server meldet nichts von sich aus.").into()));
        }
        if !bereit() {
            return Ok(Lauschen::Schluss);
        }
        self.leitung.geduld(hoechstens)?;
        let mut a = Antwort::default();
        let mut neues = Lauschen::Still;
        while let Some(z) = self.leitung.zeile_oder_nichts()? {
            self.ohne_marke(z, &mut a)?;
            // „Noch da“ sagt der Server als Satz, alles andere ist eine Änderung.
            if !a.zeilen.is_empty() {
                neues = Lauschen::Neues;
                break;
            }
        }
        self.leitung.geduld(super::leitung::ANTWORT)?;
        self.leitung.schreiben(b"DONE\r\n")?;
        // Kam gerade noch etwas, gehört es dazu.
        if !self.lesen(&marke)?.zeilen.is_empty() {
            neues = Lauschen::Neues;
        }
        Ok(neues)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Lauschen {
    Still,
    Neues,
    /// Niemand hört mehr zu.
    Schluss,
}

/// Ordnernamen stehen in einer eigenen Schreibweise: `Entw&APw-rfe`.
pub(super) fn lesbar(name: &str) -> String {
    let (mut aus, mut rest) = (String::new(), name);
    while let Some(i) = rest.find('&') {
        aus.push_str(&rest[..i]);
        let Some(j) = rest[i..].find('-') else { return name.into() };
        let innen = &rest[i + 1..i + j];
        if innen.is_empty() {
            aus.push('&');
        } else {
            let Ok(b) = BASE64_STANDARD_NO_PAD.decode(innen.replace(',', "/")) else { return name.into() };
            let zwei: Vec<u16> = b.chunks_exact(2).map(|z| u16::from_be_bytes([z[0], z[1]])).collect();
            aus.push_str(&String::from_utf16_lossy(&zwei));
        }
        rest = &rest[i + j + 1..];
    }
    aus + rest
}

pub(super) fn verpackt(name: &str) -> String {
    let (mut aus, mut fremd) = (String::new(), Vec::<u8>::new());
    let leeren = |aus: &mut String, fremd: &mut Vec<u8>| {
        if !fremd.is_empty() {
            *aus += &format!("&{}-", BASE64_STANDARD_NO_PAD.encode(&*fremd).replace('/', ","));
            fremd.clear();
        }
    };
    for c in name.chars() {
        if (' '..='~').contains(&c) {
            leeren(&mut aus, &mut fremd);
            aus.push(c);
            if c == '&' {
                aus.push('-');
            }
        } else {
            fremd.extend(c.encode_utf16(&mut [0; 2]).iter().flat_map(|z| z.to_be_bytes()));
        }
    }
    leeren(&mut aus, &mut fremd);
    aus
}

/// `1,2,3,7` wird zu `1:3,7`.
pub(super) fn bereiche(uids: &[u32]) -> String {
    let mut s = uids.to_vec();
    s.sort_unstable();
    s.dedup();
    let mut aus: Vec<(u32, u32)> = vec![];
    for u in s {
        match aus.last_mut() {
            Some((_, bis)) if bis.checked_add(1) == Some(u) => *bis = u,
            _ => aus.push((u, u)),
        }
    }
    aus.iter().map(|(a, b)| if a == b { a.to_string() } else { format!("{a}:{b}") }).collect::<Vec<_>>().join(",")
}

/// Das Gegenteil, in der Reihenfolge des Servers. Mehr als `hoechstens` ist kein ehrlicher Bereich.
pub(super) fn einzeln(t: &str, hoechstens: usize) -> Vec<u32> {
    let mut aus = vec![];
    for teil in t.split(',') {
        let (a, b) = teil.split_once(':').unwrap_or((teil, teil));
        let (Ok(a), Ok(b)) = (a.parse::<u32>(), b.parse::<u32>()) else { return vec![] };
        if (a.max(b) - a.min(b)) as usize >= hoechstens.saturating_sub(aus.len()).max(1) {
            return vec![];
        }
        aus.extend(a.min(b)..=a.max(b));
    }
    aus
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use std::{
        cell::RefCell,
        io::{Read, Write},
        rc::Rc,
    };

    /// Ein Server vom Band: Seine Zeilen stehen schon fest, was die App schreibt, wird gemerkt.
    pub struct Band(pub std::io::Cursor<Vec<u8>>, pub Rc<RefCell<Vec<u8>>>);

    impl Read for Band {
        fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
            // Kleine Stücke, wie im echten Netz.
            let n = b.len().min(7);
            self.0.read(&mut b[..n])
        }
    }

    impl Write for Band {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            self.1.borrow_mut().extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    pub fn band(text: &str) -> (Sprache, Rc<RefCell<Vec<u8>>>) {
        let g = Rc::new(RefCell::new(vec![]));
        (Sprache::probe(Leitung::probe(Band(std::io::Cursor::new(text.as_bytes().to_vec()), g.clone()))), g)
    }

    fn w(t: &str) -> Wert {
        Wert::Wort(t.into())
    }

    #[test]
    fn antworten() {
        let (mut s, g) = band(
            "* 2 FETCH (UID 7 FLAGS (\\Seen $Forwarded) BODY[HEADER.FIELDS (FROM \"X\")] {9}\r\nA: (b\r\n\r\n X NIL \"a\\\"b\")\r\n* OK [UIDVALIDITY 9] gut\r\na1 OK [COPYUID 9 1:2 5,6] fertig\r\n",
        );
        let a = s.tun("UID FETCH 7 (FLAGS)").unwrap();
        let m = &a.zeilen[0][2];
        assert_eq!(m.zu("UID").zahl(), Some(7));
        assert_eq!(m.zu("FLAGS").liste(), [w("\\Seen"), w("$Forwarded")]);
        assert_eq!(m.zu("BODY[HEADER.FIELDS (FROM \"X\")]").daten(), b"A: (b\r\n\r\n");
        assert_eq!(a.codes, ["UIDVALIDITY 9", "COPYUID 9 1:2 5,6"]);
        assert_eq!(g.borrow().as_slice(), b"a1 UID FETCH 7 (FLAGS)\r\n");
    }

    #[test]
    fn kaputte_antworten() {
        for t in ["* 1 FETCH (A (B\r\n", "* 1 FETCH (\"x\r\n", "* 1 FETCH ({99999999999}\r\n", "* 1 FETCH ({x}\r\n", "", "* 1"] {
            assert!(band(t).0.tun("NOOP").is_err(), "{t}");
        }
        let tief = format!("* 1 FETCH {}\r\n", "(".repeat(100_000));
        assert!(band(&tief).0.tun("NOOP").is_err(), "darf nicht den Stapel sprengen");
        assert!(band("* 1 FETCH )) x\r\na1 OK\r\n").0.tun("NOOP").is_ok());
    }

    #[test]
    fn fehler_in_worten() {
        let f = |t: &str| band(&format!("a1 {t}\r\n")).0.tun("X").unwrap_err();
        assert_eq!(f("NO [AUTHENTICATIONFAILED] nein"), Fehler::Anmeldung);
        assert!(matches!(f("NO [OVERQUOTA] x"), Fehler::Fehlt(_)));
        assert!(matches!(f("NO [UNAVAILABLE] x"), Fehler::Netz(_)));
        assert_eq!(f("NO kaputt"), Fehler::Abgelehnt("NO".into(), "kaputt".into()));
        assert!(matches!(f("BAD x"), Fehler::Antwort(_)));
    }

    #[test]
    fn fremder_text_wird_nie_zum_befehl() {
        let (mut s, g) = band("+ ja\r\na1 OK\r\na2 OK\r\n");
        s.befehl(&[Arg::Roh("CREATE "), Arg::Text("a\r\na9 DELETE INBOX")]).unwrap();
        s.befehl(&[Arg::Roh("CREATE "), Arg::Text("a\"b\\")]).unwrap();
        let g = String::from_utf8(g.borrow().clone()).unwrap();
        assert_eq!(g, "a1 CREATE {18}\r\na\r\na9 DELETE INBOX\r\na2 CREATE \"a\\\"b\\\\\"\r\n");
    }

    #[test]
    fn anmelden() {
        let geheim = |t: &str| Geheim::neu(t.encode_utf16().collect());
        let (mut s, g) = band("+ \r\na1 OK [CAPABILITY IMAP4rev1 MOVE] da\r\n* CAPABILITY IMAP4rev1 UIDPLUS\r\na2 OK\r\n");
        s.kann = vec!["AUTH=PLAIN".into()];
        s.anmelden("jana@firma.example", &geheim("gehüim")).unwrap();
        assert!(s.hat("uidplus") && !s.hat("AUTH=PLAIN"));
        let g = String::from_utf8(g.borrow().clone()).unwrap();
        let b = BASE64_STANDARD.decode(g.lines().nth(1).unwrap()).unwrap();
        assert_eq!(b, "\0jana@firma.example\0gehüim".as_bytes());
        // Ohne Grund ist es trotzdem die Anmeldung.
        let (mut s, _) = band("a1 NO LOGIN failed\r\n");
        assert_eq!(s.anmelden("x", &geheim("y")).unwrap_err(), Fehler::Anmeldung);
        let (mut s, g) = band("");
        s.kann = vec!["LOGINDISABLED".into()];
        assert!(matches!(s.anmelden("x", &geheim("y")), Err(Fehler::Fehlt(_))));
        assert!(g.borrow().is_empty(), "das Passwort bleibt hier");
    }

    #[test]
    fn vorzeigen() {
        let (mut s, g) = band("+ \r\n* CAPABILITY IMAP4rev1\r\na1 OK\r\n* CAPABILITY IMAP4rev1 IDLE\r\na2 OK\r\n");
        s.vorzeigen("YWJj").unwrap();
        assert!(s.hat("IDLE"));
        assert!(String::from_utf8_lossy(&g.borrow()).starts_with("a1 AUTHENTICATE XOAUTH2\r\nYWJj\r\n"));
        let (mut s, g) = band("+ \r\n+ eyJzdGF0dXMiOiI0MDAifQ==\r\na1 NO nein\r\n");
        assert_eq!(s.vorzeigen("YWJj").unwrap_err(), Fehler::Abgelehnt("NO".into(), "nein".into()));
        assert!(String::from_utf8_lossy(&g.borrow()).ends_with("YWJj\r\n\r\n"));
    }

    #[test]
    fn ordnernamen() {
        for (roh, gut) in
            [("Entw&APw-rfe", "Entwürfe"), ("A &- B", "A & B"), ("&2D3cSw-", "👋"), ("INBOX", "INBOX"), ("&-&APY-", "&ö")]
        {
            assert_eq!(lesbar(roh), gut);
            assert_eq!(verpackt(gut), roh);
        }
        assert_eq!(lesbar("a&b"), "a&b");
        assert_eq!(lesbar("&!!-"), "&!!-");
    }

    #[test]
    fn mengen() {
        assert_eq!(bereiche(&[7, 1, 3, 2, 2, u32::MAX]), format!("1:3,7,{}", u32::MAX));
        assert_eq!(einzeln("5,7:9", 10), [5, 7, 8, 9]);
        assert!(einzeln("1:4294967295", 10).is_empty() && einzeln("x", 10).is_empty());
    }
}
