//! SMTP: eine fertige Mail an den eigenen Mailserver geben. Der stellt sie zu.

use super::{
    leitung::{Leitung, Schutz, Ziel},
    sprache::{plain, satz},
};
use crate::{Erg, Fehler, netz::Geheim};
use base64::prelude::*;
use deskpulse_kern::{t, tf};
use std::time::Duration;

pub(super) struct Post {
    leitung: Leitung,
    kann: Vec<String>,
}

type Zeile = (u32, String);

fn nein((nr, text): &Zeile) -> Fehler {
    match nr {
        421 | 450..=452 | 454 => Fehler::Netz(tf!("Der Server ist gerade überlastet. {}", satz(text))),
        552 => Fehler::Fehlt(t!("Das ist größer, als der Server erlaubt.").into()),
        _ => Fehler::Fehlt(tf!("Der Server sagt: {}", satz(text))),
    }
}

impl Post {
    pub fn neu(z: &Ziel) -> Erg<Self> {
        let mut p = Self { leitung: Leitung::neu(z)?, kann: vec![] };
        p.soll(&[220])?;
        p.vorstellen()?;
        if z.schutz == Schutz::Danach {
            if !p.kann.iter().any(|k| k == "STARTTLS") {
                return Err(Fehler::Unsicher(t!("Der Server bietet keine Verschlüsselung an.").into()));
            }
            p.schreiben("STARTTLS")?;
            p.soll(&[220])?;
            p.leitung.schuetzen(&z.host)?;
            p.vorstellen()?;
        }
        Ok(p)
    }

    /// Ohne den Namen des PCs, der stünde sonst in jeder Mail.
    fn vorstellen(&mut self) -> Erg<()> {
        self.schreiben("EHLO [127.0.0.1]")?;
        let (_, text) = self.soll(&[250])?;
        self.kann = text.lines().skip(1).map(|z| z.trim().to_ascii_uppercase()).collect();
        Ok(())
    }

    fn schreiben(&mut self, zeile: &str) -> Erg<()> {
        self.leitung.schreiben(format!("{zeile}\r\n").as_bytes())
    }

    fn antwort(&mut self) -> Erg<Zeile> {
        let mut text = String::new();
        loop {
            let z = String::from_utf8_lossy(&self.leitung.zeile()?).into_owned();
            let kein = || Fehler::Fehlt(t!("Unter dieser Adresse gibt es kein SMTP.").into());
            let nr = z.get(..3).and_then(|n| n.parse().ok()).ok_or_else(kein)?;
            if text.len() < 64 << 10 {
                text += z.get(4..).unwrap_or("");
                text.push('\n');
            }
            if z.as_bytes().get(3) != Some(&b'-') {
                return Ok((nr, text));
            }
        }
    }

    fn soll(&mut self, gut: &[u32]) -> Erg<Zeile> {
        let a = self.antwort()?;
        if gut.contains(&a.0) { Ok(a) } else { Err(nein(&a)) }
    }

    pub fn anmelden(&mut self, name: &str, geheim: &Geheim) -> Erg<()> {
        let wege = self.kann.iter().find_map(|k| k.strip_prefix("AUTH ")).unwrap_or("").to_string();
        let kann = |w: &str| wege.split(' ').any(|x| x == w);
        if kann("PLAIN") {
            self.schreiben(&format!("AUTH PLAIN {}", plain(name, geheim)))?;
        } else if kann("LOGIN") {
            self.schreiben("AUTH LOGIN")?;
            self.soll(&[334])?;
            self.schreiben(&BASE64_STANDARD.encode(name))?;
            self.soll(&[334])?;
            self.schreiben(&BASE64_STANDARD.encode(geheim.als_text()))?;
        } else {
            return Err(Fehler::Fehlt(t!("Der Server nimmt keine Anmeldung mit Passwort an.").into()));
        }
        match self.antwort()? {
            (235, _) => Ok(()),
            (530..=538, _) => Err(Fehler::Anmeldung),
            a => Err(nein(&a)),
        }
    }

    /// Wie `Sprache::vorzeigen`.
    pub fn vorzeigen(&mut self, beweis: &str) -> Erg<()> {
        self.schreiben(&format!("AUTH XOAUTH2 {beweis}"))?;
        let mut a = self.antwort()?;
        if a.0 == 334 {
            self.schreiben("")?;
            a = self.antwort()?;
        }
        match a {
            (235, _) => Ok(()),
            (nr @ 530..=538, text) => Err(Fehler::Abgelehnt(nr.to_string(), satz(&text))),
            a => Err(nein(&a)),
        }
    }

    /// An alle oder an niemanden: Nimmt der Server eine Adresse nicht, geht nichts hinaus.
    pub fn senden(&mut self, von: &str, an: &[String], mail: &[u8]) -> Erg<()> {
        let gross = if self.kann.iter().any(|k| k.starts_with("SIZE")) { format!(" SIZE={}", mail.len()) } else { String::new() };
        self.schreiben(&format!("MAIL FROM:<{}>{gross}", adresse(von)?))?;
        self.soll(&[250]).map_err(|f| match f {
            Fehler::Fehlt(_) if gross.is_empty() => Fehler::Fehlt(t!("Mit diesem Absender darfst du nicht senden.").into()),
            f => f,
        })?;
        for a in an {
            self.schreiben(&format!("RCPT TO:<{}>", adresse(a)?))?;
            let r = self.antwort()?;
            if !matches!(r.0, 250 | 251) {
                let grund = satz(&r.1);
                return Err(Fehler::Fehlt(tf!("Der Server nimmt {a} nicht an. Es ging nichts hinaus. {grund}"; a, grund)));
            }
        }
        self.schreiben("DATA")?;
        self.soll(&[354])?;
        self.leitung.schreiben(&mit_punkten(mail))?;
        // Bei großen Mails prüft der Server oft erst auf Viren.
        self.leitung.geduld(Duration::from_secs(300))?;
        self.soll(&[250])?;
        // Ab hier ist sie angenommen. Der Abschied zählt nicht mehr.
        let _ = self.schreiben("QUIT");
        Ok(())
    }
}

/// Nur was sicher in spitze Klammern passt. Sonst könnte in der Adresse ein zweiter Befehl stecken.
fn adresse(a: &str) -> Erg<&str> {
    let a = a.trim();
    let gut = a.contains('@') && a.len() < 255 && a.bytes().all(|b| b.is_ascii_graphic() && !b"<>()\\,;:\"".contains(&b));
    if gut { Ok(a) } else { Err(Fehler::Fehlt(tf!("Die Adresse {} stimmt nicht. Es ging nichts hinaus.", satz(a)))) }
}

/// Ein einzelner Punkt beendet die Mail, also bekommt jeder am Anfang einer Zeile noch einen.
fn mit_punkten(mail: &[u8]) -> Vec<u8> {
    let mut aus = Vec::with_capacity(mail.len() + 64);
    let mut vorn = true;
    for b in mail {
        if vorn && *b == b'.' {
            aus.push(b'.');
        }
        aus.push(*b);
        vorn = *b == b'\n';
    }
    if !aus.ends_with(b"\r\n") {
        aus.extend_from_slice(b"\r\n");
    }
    aus.extend_from_slice(b".\r\n");
    aus
}

#[cfg(test)]
mod tests {
    use super::super::sprache::tests::Band;
    use super::*;
    use std::{cell::RefCell, io::Cursor, rc::Rc};

    fn post(text: &str) -> (Post, Rc<RefCell<Vec<u8>>>) {
        let g = Rc::new(RefCell::new(vec![]));
        (Post { leitung: Leitung::probe(Band(Cursor::new(text.into()), g.clone())), kann: vec![] }, g)
    }

    fn gefragt(g: &Rc<RefCell<Vec<u8>>>) -> String {
        String::from_utf8(g.borrow().clone()).unwrap()
    }

    #[test]
    fn senden() {
        let (mut p, g) = post(
            "250-mail\r\n250-SIZE 100\r\n250 AUTH LOGIN PLAIN\r\n235 ok\r\n250 ok\r\n250 ok\r\n250 ok\r\n354 los\r\n250 da\r\n",
        );
        p.vorstellen().unwrap();
        p.anmelden("a", &Geheim::neu("b".encode_utf16().collect())).unwrap();
        p.senden("a@b.example", &["c@d.example".into(), "e@f.example".into()], b"X: 1\r\n\r\n.punkt\r\n..\r\n").unwrap();
        let g = gefragt(&g);
        assert!(g.contains("AUTH PLAIN AGEAYg==\r\nMAIL FROM:<a@b.example> SIZE=20\r\nRCPT TO:<c@d.example>\r\n"), "{g}");
        assert!(g.contains("DATA\r\nX: 1\r\n\r\n..punkt\r\n...\r\n.\r\nQUIT"), "{g}");
    }

    #[test]
    fn eine_falsche_adresse_haelt_alles_an() {
        let (mut p, g) = post("250 ok\r\n250 ok\r\n550 kenne ich nicht\r\n");
        let r = p.senden("a@b.example", &["c@d.example".into(), "x@d.example".into()], b"x");
        assert!(matches!(r, Err(Fehler::Fehlt(t)) if t.contains("x@d.example") && t.contains("kenne ich nicht")));
        assert!(!gefragt(&g).contains("DATA"));
        let (mut p, g) = post("250 ok\r\n250 ok\r\n");
        assert!(p.senden("a@b.example", &["c@d.example>\r\nRCPT TO:<z@z.example".into()], b"x").is_err());
        assert!(!gefragt(&g).contains("RCPT"));
    }

    #[test]
    fn vorzeigen() {
        let (mut p, g) = post("235 ok\r\n334 eyJ9\r\n535 nein\r\n");
        p.vorzeigen("YWJj").unwrap();
        assert_eq!(p.vorzeigen("YWJj"), Err(Fehler::Abgelehnt("535".into(), "nein".into())));
        assert_eq!(gefragt(&g), "AUTH XOAUTH2 YWJj\r\nAUTH XOAUTH2 YWJj\r\n\r\n");
    }

    #[test]
    fn falsches_passwort() {
        let (mut p, _) = post("535 nein\r\n");
        p.kann = vec!["AUTH PLAIN".into()];
        assert_eq!(p.anmelden("a", &Geheim::neu(vec![])), Err(Fehler::Anmeldung));
        let (mut p, g) = post("");
        assert!(matches!(p.anmelden("a", &Geheim::neu(vec![])), Err(Fehler::Fehlt(_))));
        assert!(g.borrow().is_empty());
    }
}
