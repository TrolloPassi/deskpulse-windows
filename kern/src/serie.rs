//! Termine, die sich wiederholen.

use crate::datum::{Datum, monat, wochentag};
use crate::{t, tf};

/// Die Zahl vorn heißt „alle n". Wochentage zählen ab Montag, 0 bis 6.
#[derive(Clone, Debug, PartialEq)]
pub enum Takt {
    Tage(u32),
    Wochen(u32, Vec<usize>),
    /// Am selben Tag im Monat. Gibt es ihn nicht, am letzten.
    Monate(u32, u32),
    /// Am ersten bis vierten oder letzten (5) Wochentag im Monat.
    MonateAm(u32, u32, usize),
    /// Monat und Tag.
    Jahre(u32, u32),
    /// Etwas, das diese App nicht selbst anlegt.
    Anders,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ende {
    Nie,
    Am(Datum),
    Nach(u32),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Serie {
    pub takt: Takt,
    pub ende: Ende,
}

/// Was man beim Anlegen wählen kann.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Art {
    Taeglich,
    Arbeitstage,
    Woechentlich,
    Monatlich,
    Jaehrlich,
}

impl Art {
    pub const ALLE: [Self; 5] = [Self::Taeglich, Self::Arbeitstage, Self::Woechentlich, Self::Monatlich, Self::Jaehrlich];

    pub fn name(self) -> &'static str {
        match self {
            Self::Taeglich => t!("Täglich"),
            Self::Arbeitstage => t!("Jeden Arbeitstag"),
            Self::Woechentlich => t!("Wöchentlich"),
            Self::Monatlich => t!("Monatlich"),
            Self::Jaehrlich => t!("Jährlich"),
        }
    }

    /// Wonach „alle wie viele" fragt. Nichts, wenn es nur einen Abstand gibt.
    pub fn einheit(self) -> Option<&'static str> {
        match self {
            Self::Taeglich => Some(t!("Alle wie viele Tage")),
            Self::Woechentlich => Some(t!("Alle wie viele Wochen")),
            Self::Monatlich => Some(t!("Alle wie viele Monate")),
            Self::Arbeitstage | Self::Jaehrlich => None,
        }
    }

    /// Eine Serie, die an diesem Tag beginnt. Oder der Satz, warum es so nicht geht.
    pub fn serie(self, beginn: Datum, alle: u32, bis: Option<Datum>) -> Result<Serie, &'static str> {
        let (_, monat, tag) = beginn.teile();
        if !(1..=99).contains(&alle) {
            return Err(t!("Der Abstand muss zwischen 1 und 99 liegen."));
        }
        if bis.is_some_and(|b| b < beginn) {
            return Err(t!("Die Serie endet vor dem ersten Termin."));
        }
        let takt = match self {
            Self::Taeglich => Takt::Tage(alle),
            Self::Arbeitstage if beginn.wochentag() > 4 => return Err(t!("Der erste Termin muss ein Arbeitstag sein.")),
            Self::Arbeitstage => Takt::Wochen(1, (0..5).collect()),
            Self::Woechentlich => Takt::Wochen(alle, vec![beginn.wochentag()]),
            Self::Monatlich => Takt::Monate(alle, tag),
            Self::Jaehrlich => Takt::Jahre(monat, tag),
        };
        Ok(Serie { takt, ende: bis.map_or(Ende::Nie, Ende::Am) })
    }
}

fn letzter(d: Datum) -> u32 {
    (d.monatsanfang().plus_monate(1) + -1).teile().2
}

fn aufzaehlen(teile: &[&str]) -> String {
    match teile {
        [] => String::new(),
        [einer] => (*einer).into(),
        [vorn @ .., hinten] => tf!("{} und {hinten}", vorn.join(", "); hinten),
    }
}

impl Serie {
    fn passt(&self, beginn: Datum, d: Datum) -> bool {
        let monate = |d: Datum| {
            let (j, m, _) = d.teile();
            j * 12 + m as i32
        };
        let (_, m, t) = d.teile();
        let reihe = |n: u32| (monate(d) - monate(beginn)) % n.max(1) as i32 == 0;
        match &self.takt {
            Takt::Tage(n) => (d.0 - beginn.0) % (*n).max(1) as i32 == 0,
            Takt::Wochen(n, tage) => {
                (d.montag().0 - beginn.montag().0) / 7 % (*n).max(1) as i32 == 0 && tage.contains(&d.wochentag())
            }
            Takt::Monate(n, tag) => reihe(*n) && t == (*tag).min(letzter(d)),
            Takt::MonateAm(n, wie, w) => {
                let hier = if *wie == 5 { t + 7 > letzter(d) } else { (t - 1) / 7 + 1 == *wie };
                reihe(*n) && d.wochentag() == *w && hier
            }
            Takt::Jahre(monat, tag) => m == *monat && t == (*tag).min(letzter(d)),
            Takt::Anders => d == beginn,
        }
    }

    /// Der erste Tag ab `frueh`, an dem die Serie beginnen kann, sodass `tag` dazugehört.
    pub fn anfang(&self, frueh: Datum, tag: Datum) -> Datum {
        (frueh.0..tag.0).map(Datum).find(|d| self.passt(*d, *d) && self.passt(*d, tag)).unwrap_or(tag)
    }

    /// Die Tage der Serie von `ab` bis vor `ende`.
    pub fn tage(&self, beginn: Datum, ab: Datum, ende: Datum) -> Vec<Datum> {
        let schluss = match self.ende {
            Ende::Am(d) => ende.min(d + 1),
            _ => ende,
        };
        let grenze = if let Ende::Nach(n) = self.ende { n as usize } else { usize::MAX };
        (beginn.0..schluss.0).map(Datum).filter(|d| self.passt(beginn, *d)).take(grenze).filter(|d| *d >= ab).collect()
    }

    /// „Alle 2 Wochen am Mittwoch, bis 3.2.2027"
    pub fn text(&self) -> String {
        let alle = |n: u32, einer: &str, viele: &str| if n < 2 { einer.to_string() } else { tf!("Alle {n} {viele}"; n, viele) };
        let wann = match &self.takt {
            Takt::Tage(n) => alle(*n, t!("Jeden Tag"), t!("Tage")),
            Takt::Wochen(1, t) if *t == [0, 1, 2, 3, 4] => t!("Jeden Arbeitstag").into(),
            Takt::Wochen(n, t) => {
                let namen: Vec<&str> = t.iter().filter(|t| **t < 7).map(|t| wochentag(*t)).collect();
                tf!("{} am {}", alle(*n, t!("Jede Woche"), t!("Wochen")), aufzaehlen(&namen))
            }
            Takt::Monate(n, t) => tf!("{} am {t}.", alle(*n, t!("Jeden Monat"), t!("Monate")); t),
            Takt::MonateAm(n, wie, w) => {
                let wie = ["ersten", "zweiten", "dritten", "vierten"].get(*wie as usize - 1).unwrap_or(&"letzten");
                let (wie, tag) = (t!(wie), if *w < 7 { wochentag(*w) } else { t!("Tag") });
                tf!("{} am {wie} {}", alle(*n, t!("Jeden Monat"), t!("Monate")), tag; wie)
            }
            Takt::Jahre(m, t) => tf!("Jedes Jahr am {t}. {}", if (1..=12).contains(m) { monat(*m) } else { "" }; t),
            Takt::Anders => t!("Wiederholt sich").into(),
        };
        match self.ende {
            Ende::Nie => wann,
            Ende::Am(d) => tf!("{wann}, bis {d}"; wann, d),
            Ende::Nach(1) => tf!("{wann}, einmal"; wann),
            Ende::Nach(n) => tf!("{wann}, {n}-mal"; wann, n),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(j: i32, m: u32, t: u32) -> Datum {
        Datum::neu(j, m, t).unwrap()
    }

    fn tage(art: Art, beginn: Datum, alle: u32, bis: Option<Datum>, ab: Datum, ende: Datum) -> Vec<String> {
        art.serie(beginn, alle, bis).unwrap().tage(beginn, ab, ende).iter().map(ToString::to_string).collect()
    }

    #[test]
    fn tage_der_serie() {
        let mi = d(2026, 12, 23);
        let ende = d(2027, 2, 1);
        assert_eq!(tage(Art::Woechentlich, mi, 2, None, mi, ende), ["23.12.2026", "6.1.2027", "20.1.2027"]);
        assert_eq!(tage(Art::Taeglich, mi, 1, Some(mi + 1), mi, ende), ["23.12.2026", "24.12.2026"]);
        assert_eq!(tage(Art::Arbeitstage, mi, 1, None, mi, mi + 6), ["23.12.2026", "24.12.2026", "25.12.2026", "28.12.2026"]);
        // Mitten in der Serie zählt der Abstand trotzdem vom Anfang.
        assert_eq!(tage(Art::Woechentlich, mi, 2, None, d(2027, 1, 1), d(2027, 1, 14)), ["6.1.2027"]);
        assert_eq!(
            tage(Art::Monatlich, d(2026, 12, 31), 1, None, d(2027, 1, 1), d(2027, 4, 1)),
            ["31.1.2027", "28.2.2027", "31.3.2027"]
        );
        assert_eq!(tage(Art::Jaehrlich, d(2024, 2, 29), 1, None, d(2025, 1, 1), d(2026, 1, 1)), ["28.2.2025"]);
    }

    #[test]
    fn andere_serien() {
        let s = |takt, ende| Serie { takt, ende };
        let b = d(2026, 12, 8);
        let z = s(Takt::MonateAm(1, 2, 1), Ende::Nach(2));
        assert_eq!(z.tage(b, b, d(2027, 6, 1)), [b, d(2027, 1, 12)]);
        assert_eq!(z.text(), "Jeden Monat am zweiten Dienstag, 2-mal");
        let l = s(Takt::MonateAm(1, 5, 4), Ende::Nie);
        assert_eq!(l.tage(d(2027, 1, 29), d(2027, 1, 1), d(2027, 3, 1)), [d(2027, 1, 29), d(2027, 2, 26)]);
        assert_eq!(l.text(), "Jeden Monat am letzten Freitag");
    }

    #[test]
    fn texte() {
        let mi = d(2026, 12, 23);
        let t = |a: Art, n, bis| a.serie(mi, n, bis).unwrap().text();
        assert_eq!(t(Art::Woechentlich, 1, Some(d(2027, 2, 3))), "Jede Woche am Mittwoch, bis 3.2.2027");
        assert_eq!(t(Art::Taeglich, 3, None), "Alle 3 Tage");
        assert_eq!(t(Art::Arbeitstage, 1, None), "Jeden Arbeitstag");
        assert_eq!(t(Art::Jaehrlich, 1, None), "Jedes Jahr am 23. Dezember");
        let s = Serie { takt: Takt::Wochen(1, vec![0, 2, 4]), ende: Ende::Nie };
        assert_eq!(s.text(), "Jede Woche am Montag, Mittwoch und Freitag");
    }

    #[test]
    fn neuer_takt() {
        let mo = d(2026, 12, 7);
        // Aus „jeden Montag“ wird jeder zweite Dienstag. Der geöffnete Tag bleibt dabei, auch wenn er mittendrin liegt.
        let s = Art::Woechentlich.serie(d(2026, 12, 29), 2, None).unwrap();
        assert_eq!(s.anfang(mo, d(2026, 12, 29)), d(2026, 12, 15));
        assert!(s.tage(d(2026, 12, 15), mo, d(2027, 1, 1)).contains(&d(2026, 12, 29)));
        assert_eq!(Art::Taeglich.serie(mo, 1, None).unwrap().anfang(mo, mo + 9), mo);
        assert_eq!(Art::Monatlich.serie(d(2027, 1, 31), 1, None).unwrap().anfang(mo, d(2027, 1, 31)), d(2026, 12, 31));
        // Liegt der Tag vor der alten Serie, beginnt sie eben früher.
        assert_eq!(Art::Taeglich.serie(mo + -3, 1, None).unwrap().anfang(mo, mo + -3), mo + -3);
    }

    #[test]
    fn geht_nicht() {
        let sa = d(2026, 12, 26);
        assert!(Art::Arbeitstage.serie(sa, 1, None).is_err());
        assert!(Art::Taeglich.serie(sa, 0, None).is_err());
        assert!(Art::Taeglich.serie(sa, 1, Some(sa + -1)).is_err());
    }
}
