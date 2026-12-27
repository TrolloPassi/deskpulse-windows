//! Was die App für eine Fehlermeldung mitschreibt: welche Funktion wann lief und welche Art Fehler kam.
//! Nie Betreffe, Namen, Adressen oder Suchwörter. Darum nimmt `zeile` nur Wörter, die fest im Programm stehen.

use crate::datum::Datum;
use crate::{t, tf};

/// So viele Tage bleibt ein Protokoll liegen, heute zählt mit.
pub const TAGE: i32 = 7;
/// So viele Zeilen gehen höchstens in eine Meldung, die neuesten.
pub const ZEILEN: usize = 200;

/// Jeder Tag hat seine eigene Datei. Nach Namen sortiert sind sie auch nach Zeit sortiert.
pub fn dateiname(tag: Datum) -> String {
    let (j, m, t) = tag.teile();
    format!("{j:04}-{m:02}-{t:02}.txt")
}

/// Ist die Datei ein Protokoll, das weg kann? Fremde Dateien nie.
pub fn abgelaufen(name: &str, heute: Datum) -> bool {
    let zahlen: Option<Vec<i32>> = name.strip_suffix(".txt").map(|n| n.split('-').map_while(|z| z.parse().ok()).collect());
    let Some([j, m, t]) = zahlen.as_deref() else { return false };
    let tag = Datum::neu(*j, *m as u32, *t as u32).filter(|d| dateiname(*d) == name);
    tag.is_some_and(|d| d + TAGE <= heute)
}

/// `sekunde` zählt ab Mitternacht.
pub fn zeile(tag: Datum, sekunde: u32, bereich: &'static str, was: &'static str, dazu: Option<&Dazu>) -> String {
    let (_, m, t) = tag.teile();
    let (h, min, s) = (sekunde / 3600, sekunde / 60 % 60, sekunde % 60);
    let dazu = dazu.map_or(String::new(), |d| format!(" ({})", d.0));
    format!("{t:02}.{m:02}. {h:02}:{min:02}:{s:02}  {bereich}: {was}{dazu}")
}

/// Was hinter einer Zeile in Klammern stehen darf.
#[derive(Clone, Debug, PartialEq)]
pub struct Dazu(String);

impl Dazu {
    pub fn zahl(n: usize) -> Self {
        Self(n.to_string())
    }

    pub fn wort(w: &'static str) -> Self {
        Self(w.into())
    }

    /// Die Stelle im Programm, an der es abstürzte.
    pub fn stelle(datei: &'static str, zeile: u32) -> Self {
        Self(format!("{}:{zeile}", datei.rsplit(['/', '\\']).next().unwrap_or("")))
    }

    /// Die Art des Fehlers und das Kürzel vom Server. Der Wortlaut nie, darin stehen manchmal Namen.
    pub fn fehler(art: &'static str, kuerzel: &str) -> Self {
        let echt = kuerzel.starts_with("Error") && kuerzel.len() <= 60 && kuerzel.bytes().all(|b| b.is_ascii_alphabetic());
        Self(if echt { format!("{art}, {kuerzel}") } else { art.into() })
    }
}

/// Die neuesten Zeilen. Gleiches direkt hintereinander steht nur einmal da, mit Anzahl.
pub fn kuerzen(text: &str, hoechstens: usize) -> String {
    let mut aus: Vec<(&str, usize)> = vec![];
    let was = |z: &str| z.split_once("  ").map_or(String::new(), |(_, w)| w.to_string());
    for z in text.lines().filter(|z| !z.trim().is_empty()) {
        match aus.last_mut() {
            Some((alt, n)) if was(alt) == was(z) => (*alt, *n) = (z, *n + 1),
            _ => aus.push((z, 1)),
        }
    }
    let ab = aus.len().saturating_sub(hoechstens);
    aus[ab..].iter().map(|(z, n)| if *n > 1 { format!("{z}, {n}-mal\n") } else { format!("{z}\n") }).collect()
}

/// Die ganze Meldung, so wie sie jemand vor dem Abschicken sieht.
pub fn bericht(was: &str, technik: &[(&str, String)], protokoll: Option<&str>) -> String {
    let was = if was.trim().is_empty() { t!("(Nichts dazu geschrieben)") } else { was.trim() };
    let technik: String = technik.iter().map(|(n, w)| format!("{n}: {w}\n")).collect();
    let mut aus = tf!("Was ging schief?\n{was}\n\nTechnik\n{technik}"; was, technik);
    if let Some(p) = protokoll {
        let p = kuerzen(p, ZEILEN);
        aus += t!("\nProtokoll\n");
        aus += if p.is_empty() { t!("(Leer)\n") } else { &p };
    }
    aus
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(t: u32) -> Datum {
        Datum::neu(2026, 12, t).unwrap()
    }

    #[test]
    fn dateien() {
        assert_eq!(dateiname(d(3)), "2026-12-03.txt");
        assert!(!abgelaufen("2026-12-23.txt", d(23)) && !abgelaufen("2026-12-17.txt", d(23)));
        assert!(abgelaufen("2026-12-16.txt", d(23)) && abgelaufen("2025-01-01.txt", d(23)));
        for fremd in
            ["einstellungen.json", "2020-1-1.txt", "2020-01-01.txt.txt", "2020-13-01.txt", "2020-01.txt", "x-y-z.txt", ""]
        {
            assert!(!abgelaufen(fremd, d(23)), "{fremd}");
        }
    }

    #[test]
    fn zeilen() {
        assert_eq!(zeile(d(3), 8 * 3600 + 65, "Mails", "Löschen", Some(&Dazu::zahl(3))), "03.12. 08:01:05  Mails: Löschen (3)");
        assert_eq!(zeile(d(3), 0, "App", "Start", None), "03.12. 00:00:00  App: Start");
    }

    #[test]
    fn vom_server_nur_das_kuerzel() {
        assert_eq!(Dazu::fehler("abgelehnt", "ErrorItemNotFound"), Dazu("abgelehnt, ErrorItemNotFound".into()));
        for k in ["", "jana@firma.example", "Error Jana Weber", "Kündigung", "Error<x>", &format!("Error{}", "a".repeat(80))] {
            assert_eq!(Dazu::fehler("abgelehnt", k), Dazu("abgelehnt".into()), "{k}");
        }
        assert_eq!(Dazu::stelle(r"C:\Users\jana\app\src\mail.rs", 7), Dazu("mail.rs:7".into()));
    }

    #[test]
    fn gleiches_zusammen_und_nur_das_neueste() {
        let t = "1.  A: x\n2.  A: x\n\n3.  B: y\n4.  A: x\n";
        assert_eq!(kuerzen(t, 9), "2.  A: x, 2-mal\n3.  B: y\n4.  A: x\n");
        assert_eq!(kuerzen(t, 1), "4.  A: x\n");
        assert_eq!(kuerzen("", 9), "");
    }

    #[test]
    fn meldung() {
        let b = bericht(" Knopf tut nichts \n", &[("DeskPulse", "0.1.0".into())], Some("1.  A: x"));
        assert_eq!(b, "Was ging schief?\nKnopf tut nichts\n\nTechnik\nDeskPulse: 0.1.0\n\nProtokoll\n1.  A: x\n");
        assert!(!bericht("", &[], None).contains("Protokoll"));
    }
}
