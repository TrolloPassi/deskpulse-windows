//! Ist jemand gerade frei, und bis wann? Nur Zeiten, nie worum es in einem Termin geht.

use crate::datum::{Datum, Minute, uhr, wochentag};
use crate::{t, tf};

pub type Punkt = (Datum, Minute);

/// So weit schaut die App voraus. Damit fällt auch ein Urlaub auf.
pub const TAGE: i32 = 14;

/// Überschneidet sich etwas, gilt das Spätere in dieser Reihe.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Lage {
    Frei,
    Anderswo,
    Vorbehalt,
    Beschaeftigt,
    Abwesend,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Zeitraum {
    pub von: Punkt,
    pub bis: Punkt,
    pub lage: Lage,
}

fn lage_um(z: &[Zeitraum], p: Punkt) -> Lage {
    z.iter().filter(|z| z.von <= p && p < z.bis).map(|z| z.lage).max().unwrap_or(Lage::Frei)
}

/// Das Wichtigste, was jemand in dieser Zeit vorhat. `ohne` ist ein Termin, der gerade geändert wird und nicht zählt.
pub fn waehrend(z: &[Zeitraum], von: Punkt, bis: Punkt, ohne: Option<(Punkt, Punkt)>) -> Lage {
    let zaehlt = |z: &&Zeitraum| z.von < bis && z.bis > von && ohne != Some((z.von, z.bis));
    z.iter().filter(zaehlt).map(|z| z.lage).max().unwrap_or(Lage::Frei)
}

/// Die Lage jetzt und wann sie sich ändert. Termine direkt hintereinander zählen als einer.
pub fn stand(z: &[Zeitraum], jetzt: Punkt) -> (Lage, Option<Punkt>) {
    let lage = lage_um(z, jetzt);
    let bis = z.iter().flat_map(|z| [z.von, z.bis]).filter(|p| *p > jetzt && lage_um(z, *p) != lage).min();
    (lage, bis)
}

/// „Frei bis 15:00" oder „Abwesend bis einschließlich Freitag".
pub fn satz(z: &[Zeitraum], jetzt: Punkt) -> String {
    let (lage, bis) = stand(z, jetzt);
    let wort = match lage {
        Lage::Frei => t!("Frei"),
        Lage::Anderswo => t!("Arbeitet woanders"),
        Lage::Vorbehalt => t!("Mit Vorbehalt"),
        Lage::Beschaeftigt => t!("Beschäftigt"),
        Lage::Abwesend => t!("Abwesend"),
    };
    let heute = jetzt.0;
    let tag = |t: Datum| match t.0 - heute.0 {
        1 => t!("morgen").to_string(),
        2..=6 => wochentag(t.wochentag()).to_string(),
        _ => t.to_string(),
    };
    match bis {
        None if lage == Lage::Frei => tf!("Frei, die nächsten {TAGE} Tage ist nichts eingetragen"; TAGE),
        None => tf!("{wort}, mindestens die nächsten {TAGE} Tage"; wort, TAGE),
        Some((t, m)) if t == heute => tf!("{wort} bis {}", uhr(m); wort),
        Some((t, 0)) if t == heute + 1 => tf!("{wort} bis heute Abend"; wort),
        Some((t, 0)) => tf!("{wort} bis einschließlich {}", tag(t + -1); wort),
        Some((t, m)) => tf!("{wort} bis {}, {}", tag(t), uhr(m); wort),
    }
}

/// Wann es passt: werktags zwischen 8 und 18 Uhr, zur vollen oder halben Stunde, ab `ab` und höchstens `TAGE` weit.
/// `passt` sagt, ob von diesem bis zu jenem Punkt alle können.
pub fn freie_zeiten(ab: Punkt, dauer: Minute, hoechstens: usize, passt: impl Fn(Punkt, Punkt) -> bool) -> Vec<Punkt> {
    const TAG: (Minute, Minute) = (480, 1080);
    let mut aus = vec![];
    for tag in (0..TAGE).map(|n| ab.0 + n).filter(|t| t.wochentag() < 5) {
        let mut m = if tag == ab.0 { ab.1.div_ceil(30) * 30 } else { 0 }.max(TAG.0);
        // So lange Termine passen in keinen Arbeitstag.
        while dauer <= TAG.1 - TAG.0 && m + dauer <= TAG.1 && aus.len() < hoechstens {
            if passt((tag, m), (tag, m + dauer)) {
                aus.push((tag, m));
                // Der nächste Vorschlag liegt dahinter, nicht nur eine halbe Stunde weiter.
                m += dauer.div_ceil(30) * 30;
            } else {
                m += 30;
            }
        }
    }
    aus
}

/// Wann man eine Mail gern später schickt. Nur, was noch kommt.
pub fn sendezeiten((tag, m): Punkt) -> Vec<(&'static str, Punkt)> {
    let montag = tag.montag() + 7;
    let stunde = (m + 60).div_ceil(5) * 5;
    let mut aus = vec![(t!("In einer Stunde"), if stunde < 1440 { (tag, stunde) } else { (tag + 1, stunde - 1440) })];
    aus.extend((m < 17 * 60).then_some((t!("Heute Abend"), (tag, 18 * 60))));
    aus.push((t!("Morgen früh"), (tag + 1, 8 * 60)));
    // Sonst stünde sonntags zweimal dasselbe da.
    aus.extend((montag != tag + 1).then_some((t!("Montag früh"), (montag, 8 * 60))));
    aus
}

/// Was an einem Tag zwischen zwei Uhrzeiten zu zeichnen ist: Anfang und Ende als Anteil von 0 bis 1.
pub fn balken(z: &[Zeitraum], tag: Datum, ab: Minute, ende: Minute) -> Vec<(f32, f32, Lage)> {
    let laenge = f32::from(ende - ab);
    let minute = |(t, m): Punkt| match t.0 - tag.0 {
        ..0 => ab,
        0 => m.clamp(ab, ende),
        _ => ende,
    };
    let mut aus: Vec<_> = z.iter().filter(|z| z.lage != Lage::Frei).map(|z| (minute(z.von), minute(z.bis), z.lage)).collect();
    aus.retain(|(a, b, _)| a < b);
    // Das Wichtigere liegt oben.
    aus.sort_by_key(|(a, _, l)| (*l, *a));
    aus.into_iter().map(|(a, b, l)| (f32::from(a - ab) / laenge, f32::from(b - ab) / laenge, l)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use Lage::*;

    /// Ein Mittwoch.
    fn t(n: i32) -> Datum {
        Datum::neu(2026, 12, 23).unwrap() + n
    }

    fn z(von: Punkt, bis: Punkt, lage: Lage) -> Zeitraum {
        Zeitraum { von, bis, lage }
    }

    #[test]
    fn bis_wann() {
        let tag = [z((t(0), 600), (t(0), 660), Beschaeftigt), z((t(0), 660), (t(0), 720), Beschaeftigt)];
        assert_eq!(satz(&tag, (t(0), 540)), "Frei bis 10:00");
        assert_eq!(satz(&tag, (t(0), 600)), "Beschäftigt bis 12:00", "zwei Termine hintereinander");
        assert_eq!(satz(&tag, (t(0), 720)), "Frei, die nächsten 14 Tage ist nichts eingetragen");
        assert_eq!(satz(&[z((t(1), 540), (t(1), 600), Vorbehalt)], (t(0), 0)), "Frei bis morgen, 9:00");
        assert_eq!(satz(&[z((t(5), 540), (t(5), 600), Vorbehalt)], (t(0), 0)), "Frei bis Montag, 9:00");
    }

    #[test]
    fn spaeter_senden() {
        let namen = |p| sendezeiten(p).into_iter().map(|(n, _)| n).collect::<Vec<_>>();

        assert_eq!(namen((t(0), 600)), ["In einer Stunde", "Heute Abend", "Morgen früh", "Montag früh"]);
        assert_eq!(sendezeiten((t(0), 602))[0].1, (t(0), 665));
        assert_eq!(sendezeiten((t(0), 1430))[0].1, (t(1), 50));
        assert_eq!(sendezeiten((t(0), 600))[3].1, (t(5), 480));
        assert_eq!(namen((t(4), 1100)), ["In einer Stunde", "Morgen früh"], "Sonntagabend");
    }

    #[test]
    fn wann_es_allen_passt() {
        let jana = [z((t(0), 480), (t(0), 1020), Beschaeftigt)];
        let tom = [z((t(1), 0), (t(2), 0), Abwesend), z((t(2), 480), (t(2), 600), Vorbehalt)];
        let passt = |a, b| [&jana[..], &tom[..]].iter().all(|l| waehrend(l, a, b, None) <= Anderswo);
        // Mittwoch 17 Uhr, Donnerstag ist Tom weg, Freitag erst ab zehn, dann kommt das Wochenende.
        assert_eq!(freie_zeiten((t(0), 610), 60, 3, passt), [(t(0), 1020), (t(2), 600), (t(2), 660)]);
        assert_eq!(freie_zeiten((t(2), 1021), 60, 1, passt), [(t(5), 480)]);
        assert!(freie_zeiten((t(0), 0), 60, 3, |_, _| false).is_empty());
        assert!(freie_zeiten((t(0), 0), 700, 3, |_, _| true).is_empty(), "länger als ein Arbeitstag");
    }

    #[test]
    fn in_einer_zeit() {
        let l = [z((t(0), 600), (t(0), 660), Beschaeftigt), z((t(0), 640), (t(0), 720), Vorbehalt)];
        let f = |a, b, ohne| waehrend(&l, (t(0), a), (t(0), b), ohne);
        assert_eq!((f(540, 600, None), f(590, 610, None), f(660, 700, None)), (Frei, Beschaeftigt, Vorbehalt));
        assert_eq!(f(600, 630, Some(((t(0), 600), (t(0), 660)))), Frei, "der eigene Termin zählt nicht");
    }

    #[test]
    fn urlaub_und_ueberschneidung() {
        let urlaub = z((t(-3), 0), (t(3), 0), Abwesend);
        assert_eq!(satz(std::slice::from_ref(&urlaub), (t(0), 700)), "Abwesend bis einschließlich Freitag");
        assert_eq!(satz(&[z((t(0), 0), (t(1), 0), Anderswo)], (t(0), 700)), "Arbeitet woanders bis heute Abend");
        assert_eq!(satz(&[z((t(0), 0), (t(12), 0), Abwesend)], (t(0), 700)), "Abwesend bis einschließlich 3.1.2027");
        let beides = [urlaub, z((t(0), 600), (t(0), 660), Beschaeftigt)];
        assert_eq!(stand(&beides, (t(0), 610)), (Abwesend, Some((t(3), 0))));
    }

    #[test]
    fn im_balken() {
        let l = [
            z((t(-1), 0), (t(0), 480), Abwesend),
            z((t(0), 720), (t(0), 1440), Beschaeftigt),
            z((t(1), 0), (t(2), 0), Beschaeftigt),
            z((t(0), 600), (t(0), 660), Frei),
        ];
        assert_eq!(balken(&l, t(0), 420, 1140), [(300. / 720., 1., Beschaeftigt), (0., 60. / 720., Abwesend)]);
    }
}
