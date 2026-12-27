//! Kategorien aus Outlook: ihr Name und die Farbe, die sie dort haben.

use crate::farbe::Farbe;
use std::{collections::BTreeSet, sync::Mutex};

/// Jeder Name liegt nur einmal im Speicher und bleibt dort, darum lässt sie sich einfach kopieren.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Kategorie(&'static str);

impl Kategorie {
    pub fn neu(name: &str) -> Self {
        static ALLE: Mutex<BTreeSet<&'static str>> = Mutex::new(BTreeSet::new());
        let mut alle = ALLE.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(da) = alle.get(name) {
            return Self(da);
        }
        let neu: &'static str = Box::leak(name.into());
        alle.insert(neu);
        Self(neu)
    }

    pub fn name(self) -> &'static str {
        self.0
    }

    /// Groß und klein ist dieselbe, wie in Outlook.
    pub fn ist(self, name: &str) -> bool {
        self.0.to_lowercase() == name.to_lowercase()
    }

    pub fn in_liste(self, liste: &[String]) -> bool {
        liste.iter().any(|k| self.ist(k))
    }

    /// Dazu oder weg, die anderen bleiben.
    pub fn anwenden(self, an: bool, liste: &mut Vec<String>) {
        if !an {
            liste.retain(|k| !self.ist(k));
        } else if !self.in_liste(liste) {
            liste.push(self.0.into());
        }
    }
}

/// Die 25 Farben von Outlook, wie Microsoft sie in [MS-OXOCFG] 2.2.5.2.2 beschreibt. -1 heißt ohne Farbe.
pub fn farbe(nummer: i32) -> Option<Farbe> {
    const FARBEN: [u32; 25] = [
        0xD6252E, 0xF06C15, 0xFFCA4C, 0xFFFE3D, 0x4AB63F, 0x40BD95, 0x859A52, 0x3267B8, 0x613DB4, 0xA34E78, 0xC4CCDD, 0x8C9CBD,
        0xC4C4C4, 0xA5A5A5, 0x1C1C1C, 0xAF1E25, 0xB14F0D, 0xAB7B05, 0x999400, 0x35792B, 0x2E7D64, 0x5F6C3A, 0x2A5191, 0x50328F,
        0x82375F,
    ];
    FARBEN.get(usize::try_from(nummer).ok()?).map(|f| Farbe::hex(*f))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dazu_und_weg() {
        let k = Kategorie::neu("Übergabe");
        assert_eq!(k, Kategorie::neu(&String::from("Übergabe")));
        let mut l = vec!["Rechnung".to_string()];
        k.anwenden(true, &mut l);
        Kategorie::neu("ÜBERGABE").anwenden(true, &mut l);
        assert_eq!(l, ["Rechnung", "Übergabe"]);
        Kategorie::neu("rechnung").anwenden(false, &mut l);
        assert_eq!(l, ["Übergabe"]);
    }

    #[test]
    fn farben() {
        assert_eq!(farbe(0), Some(Farbe::hex(0xD6252E)));
        assert_eq!(farbe(24), Some(Farbe::hex(0x82375F)));
        assert!(farbe(-1).is_none() && farbe(25).is_none());
    }
}
