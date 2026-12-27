//! Tage und Uhrzeiten, ohne Zeitzonen. Mehr braucht die Anzeige nicht.

use crate::{sprache::englisch, t, tf};
use std::{fmt, ops::Add};

/// Tage seit dem 1.1.1970.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize)]
pub struct Datum(pub i32);

/// Minuten seit Mitternacht.
pub type Minute = u16;
pub const TAG_ENDE: Minute = 24 * 60;

pub const WOCHENTAGE: [&str; 7] = ["Montag", "Dienstag", "Mittwoch", "Donnerstag", "Freitag", "Samstag", "Sonntag"];
pub const MONATE: [&str; 12] =
    ["Januar", "Februar", "März", "April", "Mai", "Juni", "Juli", "August", "September", "Oktober", "November", "Dezember"];

const MONATE_GANZ: [&str; 12] =
    ["january", "february", "march", "april", "may", "june", "july", "august", "september", "october", "november", "december"];
const MONATE_KURZ: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/// Der Name in der eingestellten Sprache. 0 ist Montag.
pub fn wochentag(i: usize) -> &'static str {
    t!(WOCHENTAGE[i])
}

/// „Mo" oder „Mon".
pub fn wochentag_kurz(i: usize) -> &'static str {
    &wochentag(i)[..if englisch() { 3 } else { 2 }]
}

/// Der Name in der eingestellten Sprache. 1 ist Januar.
pub fn monat(m: u32) -> &'static str {
    t!(MONATE[m as usize - 1])
}

impl Datum {
    /// `None`, wenn es den Tag nicht gibt.
    pub fn neu(jahr: i32, monat: u32, tag: u32) -> Option<Self> {
        if !(1600..=9999).contains(&jahr) || !(1..=12).contains(&monat) || tag == 0 {
            return None;
        }
        let d = Self(tage(jahr, monat as i32, tag as i32));
        (d.teile() == (jahr, monat, tag)).then_some(d)
    }

    /// Jahr, Monat und Tag.
    pub fn teile(self) -> (i32, u32, u32) {
        // Verfahren von Howard Hinnant, das Jahr beginnt darin im März.
        let z = self.0 + 719_468;
        let aera = z.div_euclid(146_097);
        let doe = z.rem_euclid(146_097);
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let monat = if mp < 10 { mp + 3 } else { mp - 9 };
        (yoe + aera * 400 + i32::from(monat <= 2), monat as u32, (doy - (153 * mp + 2) / 5 + 1) as u32)
    }

    /// 0 ist Montag.
    pub fn wochentag(self) -> usize {
        (self.0 + 3).rem_euclid(7) as usize
    }

    pub fn montag(self) -> Self {
        self + -(self.wochentag() as i32)
    }

    pub fn monatsanfang(self) -> Self {
        self + (1 - self.teile().2 as i32)
    }

    /// Derselbe Tag in einem anderen Monat, höchstens dessen letzter.
    pub fn plus_monate(self, n: i32) -> Self {
        let (j, m, t) = self.teile();
        let zahl = j * 12 + m as i32 - 1 + n;
        let (j, m) = (zahl.div_euclid(12), zahl.rem_euclid(12) as u32 + 1);
        (28..=t.max(28)).rev().find_map(|x| Self::neu(j, m, x.min(t))).unwrap_or(self)
    }

    /// Kalenderwoche nach ISO, wie in Deutschland üblich.
    pub fn woche(self) -> u32 {
        let donnerstag = self.montag() + 3;
        ((donnerstag.0 - tage(donnerstag.teile().0, 1, 1)) / 7 + 1) as u32
    }

    /// „23. Dezember 2026"
    pub fn lang(self) -> String {
        let (j, m, t) = self.teile();
        tf!("{t}. {} {j}", monat(m); t, j)
    }

    /// „23.12." oder „23 Dec".
    pub fn kurz(self) -> String {
        let (_, m, t) = self.teile();
        if englisch() { format!("{t} {}", MONATE_KURZ[m as usize - 1]) } else { format!("{t}.{m}.") }
    }

    /// „2026-12-23"
    pub fn iso(self) -> String {
        let (j, m, t) = self.teile();
        format!("{j}-{m:02}-{t:02}")
    }

    pub fn monat_name(self) -> String {
        let (j, m, _) = self.teile();
        format!("{} {j}", monat(m))
    }

    /// Versteht „23.12.2026", „23.12.26" und „23.12.". Ohne Jahr gilt das von `heute`.
    /// Liegt der Tag darin schon länger als einen Monat zurück, ist der nächste gemeint.
    pub fn lesen(text: &str, heute: Self) -> Option<Self> {
        let klein = text.to_lowercase();
        let ziffern = |s: &str| !s.is_empty() && s.len() <= 4 && s.bytes().all(|b| b.is_ascii_digit());
        if let [j, m, t] = klein.trim().split('-').collect::<Vec<_>>()[..]
            && j.len() == 4
            && [j, m, t].into_iter().all(ziffern)
        {
            return Self::neu(j.parse().ok()?, m.parse().ok()?, t.parse().ok()?);
        }
        // „24 Dec 2026", „December 24, 2026", „24. Dezember"
        let worte: Vec<&str> = klein.split([' ', ',', '.']).filter(|w| !w.is_empty()).collect();
        let name = worte.iter().take(2).position(|w| w.len() >= 3 && monat_lesen(w).is_some());
        if let Some(i) = name.filter(|_| worte.len() <= 3) {
            let zahlen: Vec<&str> = worte.iter().enumerate().filter(|(k, _)| *k != i).map(|(_, w)| *w).collect();
            if zahlen.is_empty() || !zahlen.iter().all(|z| ziffern(z)) {
                return None;
            }
            return Self::lesen(&format!("{}.{}.{}", zahlen[0], monat_lesen(worte[i])?, zahlen.get(1).unwrap_or(&"")), heute);
        }
        let teile: Vec<&str> = text.trim().trim_end_matches('.').split('.').map(str::trim).collect();
        let (t, m, j) = match teile[..] {
            [t, m] => {
                let jahr = heute.teile().0;
                let tag = Self::neu(jahr, m.parse().ok()?, t.parse().ok()?);
                (t, m, jahr + i32::from(tag.is_some_and(|d| d + 31 < heute)))
            }
            [t, m, j] => (t, m, j.parse::<i32>().ok().map(|x| if j.len() == 2 { 2000 + x } else { x })?),
            _ => return None,
        };
        Self::neu(j, m.parse().ok()?, t.parse().ok()?)
    }
}

/// Deutsch oder englisch, ganz oder ab drei Buchstaben.
fn monat_lesen(klein: &str) -> Option<usize> {
    let passt = |m: &str| m.to_lowercase().starts_with(klein);
    let da = MONATE.iter().position(|m| passt(m));
    let da = da.or_else(|| MONATE_GANZ.iter().position(|m| passt(m)));
    da.map(|i| i + 1)
}

fn tage(j: i32, m: i32, t: i32) -> i32 {
    let j = if m <= 2 { j - 1 } else { j };
    let aera = j.div_euclid(400);
    let yoe = j.rem_euclid(400);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + t - 1;
    aera * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}

impl Add<i32> for Datum {
    type Output = Self;
    fn add(self, tage: i32) -> Self {
        Self(self.0 + tage)
    }
}

impl fmt::Display for Datum {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let (j, m, t) = self.teile();
        if englisch() { write!(f, "{} {j}", self.kurz()) } else { write!(f, "{t}.{m}.{j}") }
    }
}

pub fn uhr(m: Minute) -> String {
    format!("{}:{:02}", m / 60, m % 60)
}

/// Versteht „14:30", „14.30", „1430", „14" und „9". 24:00 ist das Ende des Tages.
pub fn uhr_lesen(text: &str) -> Option<Minute> {
    let klein = text.trim().to_lowercase();
    let (text, plus) = match (klein.strip_suffix("am"), klein.strip_suffix("pm")) {
        (Some(t), _) => (t, Some(0)),
        (_, Some(t)) => (t, Some(12 * 60)),
        _ => (klein.trim_end_matches("uhr"), None),
    };
    let text = text.trim();
    if text.is_empty() || !text.chars().all(|c| c.is_ascii_digit() || c == ':' || c == '.') {
        return None;
    }
    let (h, m) = match text.split_once([':', '.']) {
        Some((h, m)) if m.len() == 2 => (h, m),
        Some(_) => return None,
        None if text.len() > 2 => text.split_at(text.len() - 2),
        None => (text, "0"),
    };
    let (h, m): (Minute, Minute) = (h.parse().ok()?, m.parse().ok()?);
    if let Some(plus) = plus {
        return ((1..=12).contains(&h) && m < 60).then(|| h % 12 * 60 + m + plus);
    }
    (h < 24 && m < 60 || h == 24 && m == 0).then(|| h * 60 + m)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(j: i32, m: u32, t: u32) -> Datum {
        Datum::neu(j, m, t).unwrap()
    }

    #[test]
    fn hin_und_zurueck() {
        assert_eq!(d(1970, 1, 1).0, 0);
        for i in (-100_000..100_000).step_by(37) {
            let (j, m, t) = Datum(i).teile();
            assert_eq!(Datum::neu(j, m, t), Some(Datum(i)));
        }
    }

    #[test]
    fn tage_die_es_nicht_gibt() {
        for (j, m, t) in [(2026, 2, 29), (2026, 13, 1), (2026, 0, 1), (2026, 4, 31), (2026, 1, 0), (2026, 1, 4_000_000_000)] {
            assert_eq!(Datum::neu(j, m, t), None);
        }
        assert!(Datum::neu(2028, 2, 29).is_some());
    }

    #[test]
    fn wochentag_und_kalenderwoche() {
        assert_eq!(WOCHENTAGE[d(2026, 12, 23).wochentag()], "Mittwoch");
        assert_eq!(d(2026, 12, 23).woche(), 52);
        assert_eq!(d(2027, 1, 1).woche(), 53);
        assert_eq!(d(2024, 12, 30).woche(), 1);
    }

    #[test]
    fn monate_blaettern() {
        assert_eq!(d(2027, 1, 31).plus_monate(1), d(2027, 2, 28));
        assert_eq!(d(2026, 1, 15).plus_monate(-1), d(2025, 12, 15));
        assert_eq!(d(2026, 12, 5).plus_monate(13), d(2028, 1, 5));
    }

    #[test]
    fn englische_eingaben() {
        let heute = d(2026, 12, 23);
        for t in ["24 Dec 2026", "24 Dec", "Dec 24", "December 24, 2026", "2026-12-24", "24. Dezember", "24 dez 26"] {
            assert_eq!(Datum::lesen(t, heute), Some(d(2026, 12, 24)), "{t}");
        }
        for t in ["Dec", "24 Dec 2026 5", "2026-12", "12/24/2026", "24 De", "0 Dec", "24 Decx"] {
            assert_eq!(Datum::lesen(t, heute), None, "{t}");
        }
        let u = |t: &str| uhr_lesen(t);
        assert_eq!([u("2:30 pm"), u("12am"), u("12 PM"), u("9 am")], [Some(870), Some(0), Some(720), Some(540)]);
        assert_eq!([u("13 pm"), u("0 am"), u("pm")], [None; 3]);
    }

    #[test]
    fn eingaben() {
        let heute = d(2026, 12, 23);
        assert_eq!(Datum::lesen("24.12.", heute), Some(d(2026, 12, 24)));
        assert_eq!(Datum::lesen("3.1.", d(2026, 12, 25)), Some(d(2027, 1, 3)));
        assert_eq!(Datum::lesen("28.12.", d(2027, 1, 3)), Some(d(2027, 12, 28)));
        assert_eq!(Datum::lesen("1.8.", d(2026, 12, 25)), Some(d(2027, 8, 1)));
        assert_eq!(Datum::lesen("1.12.", d(2026, 12, 25)), Some(d(2026, 12, 1)));
        assert_eq!(Datum::lesen(" 1.2.27 ", heute), Some(d(2027, 2, 1)));
        for falsch in ["", "morgen", "31.2.2027", "1.2.3.4", "."] {
            assert_eq!(Datum::lesen(falsch, heute), None, "{falsch}");
        }
        for (text, m) in
            [("14:30", 870), ("14.30", 870), ("1430", 870), ("930", 570), ("9", 540), ("9 Uhr", 540), ("24:00", 1440)]
        {
            assert_eq!(uhr_lesen(text), Some(m), "{text}");
        }
        for falsch in ["", "25", "9:7", "9:60", "ä", "99999999", "24:01", ":", "ab"] {
            assert_eq!(uhr_lesen(falsch), None, "{falsch}");
        }
    }
}
