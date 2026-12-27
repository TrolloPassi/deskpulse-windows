//! Was im Suchfeld steht. Neben Wörtern gibt es von:, betreff:, mit:anhang, ab:, bis: und in:ordner.
//! Auf Englisch from:, subject:, has:attachment, since:, until: und in:folder. Beides geht immer.
//! Alles steht als Text im Feld. So ist zu sehen, wonach gesucht wird, und mit Entf ist es wieder weg.

use crate::{datum::Datum, mail::Mail};

pub const ANHANG: &str = "mit:anhang";
pub const HIER: &str = "in:ordner";
/// So beginnt, was den Zeitraum eingrenzt.
pub const ZEIT: [&str; 5] = ["ab:", "seit:", "bis:", "since:", "until:"];

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Frage {
    /// Klein geschrieben, wie alles hier.
    pub worte: Vec<String>,
    pub von: Vec<String>,
    pub betreff: Vec<String>,
    pub anhang: bool,
    /// Nur im offenen Ordner.
    pub hier: bool,
    /// Beide Tage gehören dazu.
    pub ab: Option<Datum>,
    pub bis: Option<Datum>,
}

/// Trennt an Leerzeichen, aber nicht in Anführungszeichen.
fn stuecke(text: &str) -> Vec<String> {
    let mut aus = vec![String::new()];
    let mut drin = false;
    for c in text.chars() {
        match c {
            '"' | '„' | '“' | '”' => drin = !drin,
            c if c.is_whitespace() && !drin => aus.push(String::new()),
            c => aus.last_mut().expect("nie leer").push(c),
        }
    }
    aus.retain(|s| !s.is_empty());
    aus
}

/// Ohne Jahr ist der letzte solche Tag gemeint, nicht der nächste: Mails liegen in der Vergangenheit.
fn tag(text: &str, heute: Datum) -> Option<Datum> {
    let d = Datum::lesen(text, heute)?;
    if d <= heute || text.trim_end_matches('.').split(['.', '-']).count() > 2 {
        return Some(d);
    }
    let (j, m, t) = d.teile();
    Datum::neu(j - 1, m, t)
}

impl Frage {
    pub fn lesen(text: &str, heute: Datum) -> Self {
        let mut f = Self::default();
        for s in stuecke(&text.to_lowercase()) {
            let (was, wert) = s.split_once(':').unwrap_or(("", &s));
            match was {
                "von" | "from" | "betreff" | "subject" if wert.is_empty() => {}
                "von" | "from" => f.von.push(wert.into()),
                "betreff" | "subject" => f.betreff.push(wert.into()),
                "mit" | "has" if wert.starts_with("anh") || wert.starts_with("att") => f.anhang = true,
                "in" if wert == "ordner" || wert == "folder" => f.hier = true,
                "ab" | "seit" | "since" => f.ab = tag(wert, heute).or(f.ab),
                "bis" | "until" => f.bis = tag(wert, heute).or(f.bis),
                _ => f.worte.push(s),
            }
        }
        f
    }

    /// Noch nichts da, wonach sich suchen lässt.
    pub fn leer(&self) -> bool {
        *self == Self { hier: self.hier, ..Self::default() }
    }

    /// Das prüft die App auch bei Treffern vom Server.
    pub fn rahmen(&self, m: &Mail, offener: usize) -> bool {
        (!self.anhang || m.anhang || !m.anhaenge.is_empty())
            && (!self.hier || m.ordner == offener)
            && self.ab.is_none_or(|d| m.tag >= d)
            && self.bis.is_none_or(|d| m.tag <= d)
    }

    /// Passt eine schon geladene Mail? `alles` ist ihr Text, klein geschrieben.
    pub fn passt(&self, m: &Mail, alles: &str) -> bool {
        let von = || format!("{} {}", m.von, m.adresse).to_lowercase();
        let betreff = || m.betreff.to_lowercase();
        self.worte.iter().all(|w| alles.contains(w.as_str()))
            && (self.von.is_empty() || self.von.iter().all(|w| von().contains(w.as_str())))
            && (self.betreff.is_empty() || self.betreff.iter().all(|w| betreff().contains(w.as_str())))
    }
}

/// Nimmt alle Angaben mit diesen Namen aus dem Text und hängt die neue an.
pub fn setzen(text: &str, weg: &[&str], neu: &str) -> String {
    let mut drin = false;
    let bleibt = text.split(|c: char| {
        drin ^= c == '"';
        c.is_whitespace() && !drin
    });
    let bleibt = bleibt.filter(|s| !s.is_empty() && !weg.iter().any(|w| s.to_lowercase().starts_with(w)));
    bleibt.chain((!neu.is_empty()).then_some(neu)).collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frage_lesen() {
        let heute = Datum::neu(2026, 12, 26).unwrap();
        let d = |j, m, t| Datum::neu(j, m, t);
        let l = |t: &str| Frage::lesen(t, heute);
        let f = l(r#"Rechnung VON:"Jana Weber" mit:Anhang ab:1.12. bis:24.12.2026 betreff:drucker in:ordner"#);
        assert_eq!(f.worte, ["rechnung"]);
        assert_eq!((f.von[0].as_str(), f.betreff[0].as_str()), ("jana weber", "drucker"));
        assert!(f.anhang && f.hier && !f.leer());
        assert_eq!((f.ab, f.bis), (d(2026, 12, 1), d(2026, 12, 24)));
        // Im Januar ist mit dem 20.12. der letzte gemeint.
        assert_eq!(Frage::lesen("ab:20.1.", Datum::neu(2026, 1, 10).unwrap()).ab, d(2025, 1, 20));
        assert_eq!(l("ab:1.2.").ab, d(2026, 2, 1));
        // Halb getippt sucht nach nichts, statt alles zu zeigen.
        assert!(l("von: ").leer() && l("ab:1").leer() && l("").leer() && l("in:ordner").leer());
        let e = l(r#"from:"Jana Weber" has:attachment since:2026-12-01 until:2026-12-24 subject:printer in:folder"#);
        assert_eq!((e.von[0].as_str(), e.betreff[0].as_str(), e.worte.len()), ("jana weber", "printer", 0));
        assert!(e.anhang && e.hier && (e.ab, e.bis) == (f.ab, f.bis));
        // Fremde Doppelpunkte sind einfach Wörter.
        assert_eq!(l("re:zeit http://x mit:jana").worte, ["re:zeit", "http://x", "mit:jana"]);
    }

    #[test]
    fn angaben_setzen() {
        assert_eq!(setzen("haus ab:1.1.2026 bis:2.2.2026", &["ab:", "seit:", "bis:"], "ab:5.5.2026"), "haus ab:5.5.2026");
        assert_eq!(setzen(r#"von:"a b" MIT:anhang"#, &["mit:anhang"], ""), r#"von:"a b""#);
        assert_eq!(setzen("", &[], ANHANG), ANHANG);
    }
}
