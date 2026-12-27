//! Andere Rechner öffnen, mit den Programmen von Windows. Passwörter kennt die App dafür nicht.

use crate::t;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Art {
    #[default]
    Rdp,
    Ssh,
}

impl Art {
    pub fn name(self) -> &'static str {
        match self {
            Self::Rdp => t!("Remotedesktop"),
            Self::Ssh => "SSH",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Rechner {
    pub nr: u64,
    #[serde(default)]
    pub name: String,
    /// Mit oder ohne Port, etwa `buero.firma.example:3390`.
    pub adresse: String,
    #[serde(default)]
    pub benutzer: String,
    #[serde(default)]
    pub art: Art,
    #[serde(default)]
    pub gruppe: String,
    /// Fingerabdruck des Zertifikats, dem beim ersten Verbinden vertraut wurde.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub abdruck: Option<String>,
}

/// Was Windows starten soll. Jedes Argument steht einzeln, eine Shell ist nie dazwischen.
#[derive(Clone, Debug, PartialEq)]
pub enum Aufruf {
    /// Inhalt der Datei für `mstsc.exe`. Ihr Pfad ist das einzige Argument.
    Rdp(String),
    /// Argumente für `ssh.exe`.
    Ssh(Vec<String>),
}

/// Name und Port. Erlaubt ist nur, was in einem Servernamen stehen darf.
fn ziel(adresse: &str) -> Result<(&str, Option<u16>), &'static str> {
    let falsch = t!("Die Adresse passt nicht. Schreib sie so: buero.firma.example");
    let (host, port) = match adresse.split_once(':') {
        Some((h, p)) => {
            let gut = !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit());
            (h, Some(p.parse().ok().filter(|p| gut && *p > 0).ok_or(t!("Der Port passt nicht. Er liegt zwischen 1 und 65535."))?))
        }
        None => (adresse, None),
    };
    let gut = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_');
    let teile = host.split('.').all(|t| !t.is_empty() && !t.starts_with('-'));
    if host.is_empty() || host.len() > 253 || !host.chars().all(gut) || !teile {
        return Err(falsch);
    }
    Ok((host, port))
}

fn benutzer(name: &str) -> Result<(), &'static str> {
    let gut = |c: char| c.is_alphanumeric() || matches!(c, '.' | '-' | '_' | '@' | '\\' | '+');
    let teile = name.split(['\\', '@']).all(|t| !t.is_empty() && !t.starts_with('-'));
    if name.len() > 256 || !name.chars().all(gut) || !name.is_empty() && !teile {
        return Err(t!(
            "Der Benutzer passt nicht. Leerzeichen und Anführungszeichen gehen nicht, und er darf nicht mit - beginnen."
        ));
    }
    Ok(())
}

/// Nimmt neue Rechner in die Liste auf. Was es dort schon gibt, bleibt, wie es ist. Zurück kommt, wie viele neu sind.
pub fn dazu(liste: &mut Vec<Rechner>, neue: Vec<Rechner>) -> usize {
    let vorher = liste.len();
    for r in neue {
        let gleich =
            |a: &Rechner| (a.adresse.to_lowercase(), a.art) == (r.adresse.to_lowercase(), r.art) && a.titel() == r.titel();
        if !liste.iter().any(gleich) {
            let nr = liste.iter().map(|r| r.nr).max().unwrap_or(0) + 1;
            liste.push(Rechner { nr, ..r });
        }
    }
    liste.len() - vorher
}

impl Rechner {
    pub fn titel(&self) -> &str {
        if self.name.is_empty() { &self.adresse } else { &self.name }
    }

    /// Name und Port, geprüft.
    pub fn ziel(&self) -> Result<(&str, Option<u16>), &'static str> {
        ziel(&self.adresse)
    }

    /// Ohne Leerzeichen am Rand, so wie es gespeichert wird.
    pub fn sauber(mut self) -> Result<Self, String> {
        for t in [&mut self.name, &mut self.adresse, &mut self.benutzer, &mut self.gruppe] {
            *t = t.trim().to_string();
        }
        if [&self.name, &self.gruppe].iter().any(|t| t.chars().any(char::is_control)) {
            return Err(t!("Name und Gruppe gehören in eine Zeile.").into());
        }
        self.aufruf()?;
        Ok(self)
    }

    /// Prüft jedes Mal neu, denn die Liste liegt in einer Datei.
    pub fn aufruf(&self) -> Result<Aufruf, &'static str> {
        let (host, port) = ziel(&self.adresse)?;
        benutzer(&self.benutzer)?;
        Ok(match self.art {
            Art::Rdp => {
                let mut zeilen = vec![
                    format!("full address:s:{host}:{}", port.unwrap_or(3389)),
                    // Fragen, wenn Windows den Rechner nicht sicher erkennt.
                    "authentication level:i:2".into(),
                    "enablecredsspsupport:i:1".into(),
                    "screen mode id:i:2".into(),
                    "smart sizing:i:1".into(),
                    // Laufwerke und Drucker bleiben hier.
                    "drivestoredirect:s:".into(),
                    "redirectprinters:i:0".into(),
                    "redirectclipboard:i:1".into(),
                ];
                if !self.benutzer.is_empty() {
                    zeilen.push(format!("username:s:{}", self.benutzer));
                }
                Aufruf::Rdp(zeilen.join("\r\n") + "\r\n")
            }
            Art::Ssh => {
                let mut worte: Vec<String> = vec![];
                if let Some(p) = port {
                    worte.extend(["-p".into(), p.to_string()]);
                }
                if !self.benutzer.is_empty() {
                    worte.extend(["-l".into(), self.benutzer.clone()]);
                }
                worte.extend(["--".into(), host.into()]);
                Aufruf::Ssh(worte)
            }
        })
    }

    /// Alle Wörter müssen irgendwo vorkommen.
    pub fn passt(&self, suche: &str) -> bool {
        let alles = [&*self.name, &self.adresse, &self.benutzer, &self.gruppe, self.art.name()].join(" ").to_lowercase();
        suche.to_lowercase().split_whitespace().all(|w| alles.contains(w))
    }
}

/// Die passenden Rechner nach Gruppen. Ohne Gruppe kommt zuletzt.
pub fn gruppen<'a>(liste: &'a [Rechner], suche: &str) -> Vec<(&'a str, Vec<&'a Rechner>)> {
    let mut da: Vec<_> = liste.iter().filter(|r| r.passt(suche)).collect();
    da.sort_by_cached_key(|r| (r.gruppe.is_empty(), r.gruppe.to_lowercase(), r.titel().to_lowercase(), r.nr));
    let mut aus: Vec<(&str, Vec<&Rechner>)> = vec![];
    for r in da {
        match aus.last_mut() {
            Some((g, l)) if g.to_lowercase() == r.gruppe.to_lowercase() => l.push(r),
            _ => aus.push((&r.gruppe, vec![r])),
        }
    }
    aus
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn import_verdoppelt_nichts() {
        let r = |name: &str, adresse: &str| Rechner { name: name.into(), adresse: adresse.into(), ..Default::default() };
        let mut l = vec![Rechner { nr: 7, benutzer: "jana".into(), ..r("Wiki", "wiki.example") }];
        assert_eq!(dazu(&mut l, vec![r("Wiki", "WIKI.example"), r("Lager", "lager.example"), r("Lager", "lager.example")]), 1);
        assert_eq!(l.iter().map(|r| r.nr).collect::<Vec<_>>(), [7, 8]);
        assert_eq!(l[0].benutzer, "jana");
        assert_eq!(dazu(&mut l, vec![r("Lager", "lager.example")]), 0);
    }

    fn r(art: Art, adresse: &str, benutzer: &str) -> Rechner {
        Rechner { art, adresse: adresse.into(), benutzer: benutzer.into(), ..Default::default() }
    }

    #[test]
    fn ssh_bekommt_jedes_wort_einzeln() {
        let a = r(Art::Ssh, "wiki.firma.example:2222", "jana").aufruf();
        assert_eq!(a, Ok(Aufruf::Ssh(["-p", "2222", "-l", "jana", "--", "wiki.firma.example"].map(String::from).into())));
        assert_eq!(r(Art::Ssh, "wiki", "").aufruf(), Ok(Aufruf::Ssh(vec!["--".into(), "wiki".into()])));
    }

    #[test]
    fn rdp_ohne_passwort() {
        let Ok(Aufruf::Rdp(t)) = r(Art::Rdp, "buero.firma.example", "FIRMA\\jana").aufruf() else { panic!() };
        assert!(t.starts_with("full address:s:buero.firma.example:3389\r\n") && t.ends_with("username:s:FIRMA\\jana\r\n"), "{t}");
        assert!(!t.contains("password"));
        assert_eq!(t.lines().count(), 9);
    }

    #[test]
    fn boeses_kommt_nicht_durch() {
        for a in [
            "",
            "-oProxyCommand=calc",
            "-v",
            "a b",
            "a\"b",
            "a'b",
            "a\nb",
            "a\r\nalternate shell:s:x",
            "a;b",
            "a&b",
            "a|b",
            "a%b",
            "a$b",
            "a/b",
            "a\\b",
            "a@b",
            "a:",
            "a:0",
            "a:99999",
            "a:+22",
            "a:22:22",
            "a..b",
            ".a",
            "a.-b",
            "ü.example",
            "a\0",
            "[::1]",
        ] {
            for art in [Art::Ssh, Art::Rdp] {
                assert!(r(art, a, "jana").aufruf().is_err(), "{a:?}");
            }
        }
        for b in ["-oX", "a b", "a\"", "a'", "a\nb", "a`b", "$(x)", "a;b", "a%h", "FIRMA\\-x", "\\x", "a\0", "a\u{2028}b"] {
            for art in [Art::Ssh, Art::Rdp] {
                assert!(r(art, "wiki", b).aufruf().is_err(), "{b:?}");
            }
        }
        for b in ["", "jana", "jana.weber@firma.example", "FIRMA\\jörg", "svc_x-1"] {
            assert!(r(Art::Ssh, "wiki", b).aufruf().is_ok(), "{b:?}");
        }
    }

    #[test]
    fn sauber_schneidet_nur_den_rand() {
        let g = Rechner { name: " Büro ".into(), ..r(Art::Rdp, " buero ", " jana ") }.sauber().unwrap();
        assert_eq!((g.name.as_str(), g.adresse.as_str(), g.benutzer.as_str()), ("Büro", "buero", "jana"));
        assert!(Rechner { name: "a\nb".into(), ..r(Art::Rdp, "buero", "") }.sauber().is_err());
    }

    #[test]
    fn suchen_und_gruppen() {
        let n = |nr, name: &str, gruppe: &str| Rechner {
            nr,
            name: name.into(),
            gruppe: gruppe.into(),
            ..r(Art::Ssh, "x.example", "")
        };
        let l = [n(1, "Zeta", ""), n(2, "Wiki", "Lager"), n(3, "Alpha", "büro"), n(4, "beta", "Büro")];
        let g: Vec<_> =
            gruppen(&l, "").iter().map(|(g, l)| (g.to_string(), l.iter().map(|r| r.nr).collect::<Vec<_>>())).collect();
        assert_eq!(g, [("büro".into(), vec![3, 4]), ("Lager".into(), vec![2]), (String::new(), vec![1])]);
        assert_eq!(gruppen(&l, "BÜRO ssh").len(), 1);
        assert!(gruppen(&l, "gibtesnicht").is_empty());
    }
}
