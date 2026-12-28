//! Die Pulslinie als reine Geometrie. Zeichnen muss sie die Oberfläche.

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Zug {
    Auf(f32, f32),
    Zu(f32, f32),
    /// Bogen: erst der Stützpunkt, dann das Ziel.
    Bogen(f32, f32, f32, f32),
}

/// Der Tag auf einer Fläche von 800 × 96.
#[derive(Clone, Debug, PartialEq)]
pub struct Tageslinie {
    pub offen: Vec<Zug>,
    pub termine: Vec<Zug>,
    pub jetzt: (f32, f32),
}

pub const BREITE: f32 = 800.0;
pub const HOEHE: f32 = 96.0;
const GRUND: f32 = 66.0;

/// Links von jetzt ein Ausschlag je offener Sache, rechts ein Tisch je Termin.
/// Alle Zeiten in Stunden, etwa 9.5 für halb zehn.
pub fn tageslinie(von: f32, bis: f32, jetzt: f32, offen: &[f32], termine: &[(f32, f32)]) -> Tageslinie {
    let spanne = (bis - von).max(0.1);
    let x = |t: f32| ((t - von) / spanne).clamp(0.0, 1.0) * (BREITE - 8.0) + 4.0;
    let mitte = x(jetzt);

    let mut links = vec![Zug::Auf(4.0, GRUND)];
    let mut offen = offen.to_vec();
    offen.sort_by(f32::total_cmp);
    let mut ende = 4.0;
    for (i, t) in offen.iter().enumerate() {
        let hoch = if i % 2 == 0 { 52.0 } else { 32.0 };
        // Passt der Ausschlag nicht mehr vor jetzt, rückt er nach links oder entfällt.
        let start = x(*t).min(mitte - 34.0).max(ende);
        if start + 25.0 > mitte {
            break;
        }
        links.extend([
            Zug::Zu(start, GRUND),
            Zug::Zu(start + 9.0, GRUND - hoch),
            Zug::Zu(start + 18.0, GRUND + hoch * 0.38),
            Zug::Zu(start + 25.0, GRUND),
        ]);
        ende = start + 25.0;
    }
    links.push(Zug::Zu(mitte, GRUND));

    let mut rechts = vec![Zug::Auf(mitte, GRUND)];
    let mut termine = termine.to_vec();
    termine.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut ende = mitte;
    for (a, b) in termine {
        let (a, b) = (x(a).max(ende), x(b));
        if b - a < 20.0 {
            continue;
        }
        rechts.extend([
            Zug::Zu(a, GRUND),
            Zug::Zu(a, 39.0),
            Zug::Bogen(a, 30.0, a + 9.0, 30.0),
            Zug::Zu(b - 9.0, 30.0),
            Zug::Bogen(b, 30.0, b, 39.0),
            Zug::Zu(b, GRUND),
        ]);
        ende = b;
    }
    rechts.push(Zug::Zu(BREITE - 4.0, GRUND));
    Tageslinie { offen: links, termine: rechts, jetzt: (mitte, GRUND) }
}

/// Der Fortschritt: sieben Ausschläge auf 280 × 40.
pub fn fortschritt() -> Vec<(f32, f32)> {
    let mut punkte = vec![(3.0, 28.0)];
    for i in 0..7 {
        let x = 20.0 + i as f32 * 40.0;
        let h = if i % 2 == 0 { 25.0 } else { 15.0 };
        punkte.extend([(x - 10.0, 28.0), (x - 2.0, 28.0 - h), (x + 4.0, 28.0 + h * 0.38), (x + 10.0, 28.0)]);
    }
    punkte.push((277.0, 28.0));
    punkte
}

/// Der Anfang einer Linie bis zu diesem Anteil ihrer Länge.
pub fn bis_anteil(punkte: &[(f32, f32)], anteil: f32) -> Vec<(f32, f32)> {
    let laenge = |a: (f32, f32), b: (f32, f32)| (b.0 - a.0).hypot(b.1 - a.1);
    let ganz: f32 = punkte.windows(2).map(|p| laenge(p[0], p[1])).sum();
    let mut rest = ganz * anteil.clamp(0.0, 1.0);
    let mut teil: Vec<_> = punkte.first().copied().into_iter().collect();
    for p in punkte.windows(2) {
        let l = laenge(p[0], p[1]);
        if l >= rest {
            let f = if l > 0.0 { rest / l } else { 0.0 };
            teil.push((p[0].0 + (p[1].0 - p[0].0) * f, p[0].1 + (p[1].1 - p[0].1) * f));
            break;
        }
        rest -= l;
        teil.push(p[1]);
    }
    teil
}

/// Die Linie beim ersten Start: eben, mit einem Ausschlag an jeder Stelle. Die Stellen sind Anteile der Breite, die
/// Ausschläge bleiben gleich breit, egal wie groß das Fenster ist. Oben ist unter null.
pub fn puls(breite: f32, schlaege: &[(f32, f32)]) -> Vec<(f32, f32)> {
    let mut punkte = vec![(0.0, 0.0)];
    for (wo, hoch) in schlaege {
        let x = wo * breite;
        // Im schmalen Fenster fiele er sonst auf den Nachbarn.
        if x - 26.0 > punkte[punkte.len() - 1].0 {
            punkte.extend([(x - 24.0, 0.0), (x - 8.0, -hoch), (x + 8.0, hoch * 0.4), (x + 18.0, 0.0)]);
        }
    }
    punkte.push((breite.max(punkte[punkte.len() - 1].0), 0.0));
    punkte
}

/// Das Stück zwischen zwei Stellen. Die Punkte müssen von links nach rechts laufen.
pub fn ausschnitt(punkte: &[(f32, f32)], von: f32, bis: f32) -> Vec<(f32, f32)> {
    let mut teil = vec![];
    for p in punkte.windows(2) {
        let ((ax, ay), (bx, by)) = (p[0], p[1]);
        let (a, b) = (ax.max(von), bx.min(bis));
        if a >= b {
            continue;
        }
        let y = |x: f32| if x == bx { by } else { ay + (by - ay) * (x - ax) / (bx - ax) };
        if teil.is_empty() {
            teil.push((a, y(a)));
        }
        teil.push((b, y(b)));
    }
    teil
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn erster_start() {
        for breite in [200.0, 480.0, 1240.0, 3840.0] {
            let l = puls(breite, &[(0.14, 46.0), (0.36, 30.0), (0.6, 38.0), (0.84, 58.0)]);
            assert!(l.windows(2).all(|p| p[0].0 <= p[1].0), "{breite}: {l:?}");
            assert_eq!((l[0], l[l.len() - 1]), ((0.0, 0.0), (breite, 0.0)));
            assert_eq!(ausschnitt(&l, 0.0, breite), l);
        }
        let l = [(0.0, 0.0), (10.0, 20.0), (20.0, 0.0)];
        assert_eq!(ausschnitt(&l, 5.0, 15.0), [(5.0, 10.0), (10.0, 20.0), (15.0, 10.0)]);
        // Das Licht beginnt und endet außerhalb.
        assert!(ausschnitt(&l, -9.0, 0.0).is_empty() && ausschnitt(&l, 20.0, 30.0).is_empty());
        assert_eq!(ausschnitt(&l, -9.0, 5.0), [(0.0, 0.0), (5.0, 10.0)]);
    }

    fn xs(z: &[Zug]) -> Vec<f32> {
        z.iter()
            .map(|z| match *z {
                Zug::Auf(x, _) | Zug::Zu(x, _) | Zug::Bogen(_, _, x, _) => x,
            })
            .collect()
    }

    #[test]
    fn linie_laeuft_nie_zurueck_und_bleibt_im_bild() {
        for jetzt in [5.0, 6.1, 13.0, 19.9, 23.0] {
            let l = tageslinie(6.0, 20.0, jetzt, &[9.2, 9.25, 19.0, 7.0], &[(15.0, 16.0), (9.0, 10.0), (15.5, 17.0)]);
            for z in [&l.offen, &l.termine] {
                let x = xs(z);
                assert!(x.windows(2).all(|p| p[0] <= p[1]), "{jetzt}: {x:?}");
                assert!(x.iter().all(|x| (4.0..=796.0).contains(x)), "{jetzt}: {x:?}");
            }
        }
    }

    #[test]
    fn jede_offene_sache_wird_ein_ausschlag() {
        let l = tageslinie(6.0, 20.0, 13.0, &[9.0, 11.0], &[]);
        assert_eq!(l.offen.len(), 1 + 2 * 4 + 1);
        assert_eq!(l.termine.len(), 2);
    }

    #[test]
    fn anteil_schneidet_die_linie() {
        let p = [(0.0, 0.0), (10.0, 0.0), (10.0, 10.0)];
        assert_eq!(bis_anteil(&p, 0.75), vec![(0.0, 0.0), (10.0, 0.0), (10.0, 5.0)]);
        assert_eq!(bis_anteil(&p, 7.0).last(), Some(&(10.0, 10.0)));
        assert!(bis_anteil(&[], 0.5).is_empty());
    }
}
