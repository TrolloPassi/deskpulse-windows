//! Zufall, der sich mit derselben Startzahl genau wiederholt. Nur zum Prüfen, nie für Geheimnisse.

#[derive(Clone, Debug)]
pub struct Zufall(u64);

impl Zufall {
    pub fn neu(start: u64) -> Self {
        Self(start)
    }

    pub fn zahl(&mut self) -> u64 {
        // SplitMix64
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let z = (self.0 ^ (self.0 >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        let z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Von 0 bis unter `n`. Bei 0 kommt 0.
    pub fn bis(&mut self, n: usize) -> usize {
        (self.zahl() % n.max(1) as u64) as usize
    }

    /// In so viel Prozent der Fälle ja.
    pub fn prozent(&mut self, p: usize) -> bool {
        self.bis(100) < p
    }

    pub fn eins<'a, T>(&mut self, l: &'a [T]) -> &'a T {
        &l[self.bis(l.len())]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wiederholt_sich_und_bleibt_im_rahmen() {
        let folge = |s| {
            let mut z = Zufall::neu(s);
            (0..200).map(|_| z.bis(7)).collect::<Vec<_>>()
        };
        assert_eq!(folge(5), folge(5));
        assert_ne!(folge(5), folge(6));
        assert!((0..7).all(|n| folge(5).contains(&n)) && folge(5).iter().all(|n| *n < 7));
    }
}
