//! Eine Sitzung auf einem anderen Windows-PC, über FreeRDP. Kennt weder Fenster noch Oberfläche.
//!
//! Jede Sitzung hat einen eigenen Faden. Was dort passiert, meldet sie über `Melden`, aus genau diesem Faden.
//! Dieselbe Brücke zu FreeRDP (`bruecke/deskrdp.c`) benutzt DeskPulse auf iPhone und iPad.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError, mpsc};

/// Ist FreeRDP mit drin?
pub const DA: bool = cfg!(mit_rdp);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grund {
    /// Ganz normal beendet, hier oder am anderen PC.
    Ende,
    Anmeldung,
    NichtErreichbar,
    /// Das Zertifikat wurde nicht bestätigt.
    NichtVertraut,
    /// Das Konto darf sich nicht anmelden.
    Gesperrt,
    Abgebrochen,
    Sonst,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Ton {
    #[default]
    Hier,
    Dort,
    Aus,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ausschnitt {
    pub x: u32,
    pub y: u32,
    pub b: u32,
    pub h: u32,
}

#[derive(Debug)]
pub enum Meldung {
    /// Verbunden, oder der Schreibtisch hat eine neue Größe.
    Groesse(u32, u32),
    Bild(Ausschnitt),
    /// Mauszeiger als BGRA.
    Zeiger {
        punkte: Vec<u8>,
        breite: u32,
        hoehe: u32,
        x: u32,
        y: u32,
    },
    /// Der Zeiger ist weg oder wieder der normale Pfeil.
    Pfeil {
        sichtbar: bool,
    },
    /// Windows kennt das Zertifikat nicht. Die Sitzung wartet auf die Antwort. Ohne Antwort heißt es nein.
    Vertrauen {
        abdruck: String,
        antwort: mpsc::Sender<bool>,
    },
    /// Am anderen PC wurde Text kopiert.
    Kopiert(String),
    /// Dort wird eingefügt, was hier kopiert ist. Antwort mit [`Sitzung::einfuegen`].
    WillEinfuegen,
    /// Das Letzte, was eine Sitzung meldet. Dazu die Nummer von FreeRDP.
    Zu(Grund, u32),
}

pub type Melden = Box<dyn Fn(Meldung) + Send + Sync>;

/// Wohin und womit. Das Passwort bleibt nur, bis die Sitzung läuft.
pub struct Ziel {
    pub host: String,
    pub port: u16,
    pub benutzer: String,
    pub domaene: String,
    pub passwort: String,
    pub ordner: String,
    pub breite: u32,
    pub hoehe: u32,
    /// Größe von Schrift und Knöpfen in Prozent.
    pub massstab: u32,
    pub ton: Ton,
    pub tastatur: u32,
}

impl Drop for Ziel {
    fn drop(&mut self) {
        // SAFETY: Nullen sind gültiges UTF-8.
        for b in unsafe { self.passwort.as_bytes_mut() } {
            // SAFETY: `b` ist ein gültiger Platz. So lässt der Compiler das Löschen nicht weg.
            unsafe { std::ptr::write_volatile(b, 0) };
        }
    }
}

/// Trennt `FIRMA\jana`. Ein Name mit @ bleibt ganz.
pub fn benutzer_teilen(name: &str) -> (&str, &str) {
    name.split_once('\\').unwrap_or(("", name))
}

/// Das ganze Bild als BGRA, Zeile für Zeile ohne Lücken.
#[derive(Default)]
pub struct Bild {
    pub breite: u32,
    pub hoehe: u32,
    pub punkte: Vec<u8>,
}

impl Bild {
    /// Dieselbe Größe meldet Windows öfter. Das alte Bild bleibt dann stehen, sonst wäre es schwarz, bis sich etwas bewegt.
    #[cfg_attr(not(any(mit_rdp, test)), allow(dead_code))]
    fn anlegen(&mut self, breite: u32, hoehe: u32) {
        if (self.breite, self.hoehe) != (breite, hoehe) {
            *self = Self { breite, hoehe, punkte: vec![0; breite as usize * hoehe as usize * 4] };
        }
    }

    /// Übernimmt einen Ausschnitt aus einem Bild derselben Größe. Was übersteht, fällt weg.
    #[cfg_attr(not(any(mit_rdp, test)), allow(dead_code))]
    fn uebernehmen(&mut self, quelle: &[u8], schritt: usize, a: Ausschnitt) -> Option<Ausschnitt> {
        let b = a.b.min(self.breite.saturating_sub(a.x));
        let h = a.h.min(self.hoehe.saturating_sub(a.y));
        if b == 0 || h == 0 {
            return None;
        }
        let (links, lang, zeile) = (a.x as usize * 4, b as usize * 4, self.breite as usize * 4);
        for y in a.y as usize..(a.y + h) as usize {
            let von = quelle.get(y * schritt + links..)?.get(..lang)?;
            self.punkte[y * zeile + links..][..lang].copy_from_slice(von);
        }
        Some(Ausschnitt { b, h, ..a })
    }
}

fn auf<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(mit_rdp)]
mod draht;

/// Eine laufende Sitzung. Geht sie zu Ende, wird sie getrennt.
pub struct Sitzung {
    bild: Arc<Mutex<Bild>>,
    #[cfg(mit_rdp)]
    draht: Arc<draht::Draht>,
}

/// Maustasten und Rad, wie Windows sie überträgt.
pub mod maus {
    pub const BEWEGT: u16 = 0x0800;
    pub const GEDRUECKT: u16 = 0x8000;
    pub const LINKS: u16 = 0x1000;
    pub const RECHTS: u16 = 0x2000;
    pub const MITTE: u16 = 0x4000;
    const RAD: u16 = 0x0200;
    const RAD_QUER: u16 = 0x0400;

    /// 120 ist eine Raste. Große Sprünge kommen als mehrere.
    pub fn rad(mut weit: i32, quer: bool) -> Vec<u16> {
        let art = if quer { RAD_QUER } else { RAD };
        let mut aus = vec![];
        while weit != 0 && aus.len() < 16 {
            let stueck = weit.clamp(-0xFF, 0xFF);
            // Neun Bit mit Vorzeichen, Bit 8 ist das Vorzeichen.
            aus.push(art | (stueck as u16 & 0x1FF));
            weit -= stueck;
        }
        aus
    }
}

impl Sitzung {
    #[cfg(mit_rdp)]
    pub fn neu(ziel: Ziel, melden: Melden) -> Option<Self> {
        let bild = Arc::new(Mutex::new(Bild::default()));
        Some(Self { draht: draht::Draht::neu(ziel, melden, bild.clone())?, bild })
    }

    #[cfg(not(mit_rdp))]
    pub fn neu(_: Ziel, _: Melden) -> Option<Self> {
        None
    }

    pub fn mit_bild<T>(&self, f: impl FnOnce(&Bild) -> T) -> T {
        f(&auf(&self.bild))
    }
}

macro_rules! befehle {
    ($($(#[$doc:meta])* $name:ident($($wert:ident: $art:ty),*);)*) => {
        impl Sitzung {
            $($(#[$doc])* pub fn $name(&self, $($wert: $art),*) {
                #[cfg(mit_rdp)]
                self.draht.$name($($wert),*);
                #[cfg(not(mit_rdp))]
                let _ = ($($wert,)*);
            })*
        }
    };
}

befehle! {
    trennen();
    maus(art: u16, x: u16, y: u16);
    /// Die Daumentasten: 1 oder 2, dazu `maus::GEDRUECKT`.
    daumen(art: u16, x: u16, y: u16);
    /// Nach ihrer Lage auf der Tastatur. 0x100 steht für die erweiterten Tasten.
    taste(lage: u32, unten: bool, nochmal: bool);
    /// Lässt dort alle Tasten los und gleicht die Feststelltasten ab: 1 Rollen, 2 Num, 4 Feststellen.
    tasten_los(fest: u16);
    /// Hier wurde Text kopiert. Der Inhalt geht erst hinaus, wenn der andere PC danach fragt.
    kopiert();
    einfuegen(text: Option<&str>);
    groesse(breite: u32, hoehe: u32);
    /// Verdeckt schickt der andere PC keine Bilder. Die Sitzung läuft dort weiter.
    sichtbar(an: bool);
}

impl Drop for Sitzung {
    fn drop(&mut self) {
        self.trennen();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn namen() {
        assert_eq!(benutzer_teilen("NORDWIND\\jana"), ("NORDWIND", "jana"));
        assert_eq!(benutzer_teilen("jana@nordwind.example"), ("", "jana@nordwind.example"));
        assert_eq!(benutzer_teilen(""), ("", ""));
    }

    #[test]
    fn bild_uebernimmt_nur_den_ausschnitt() {
        let mut b = Bild::default();
        b.anlegen(4, 3);
        // Die Quelle hat am Ende jeder Zeile eine Lücke.
        let quelle = vec![7; 20 * 3];
        let a = |x, y, b, h| Ausschnitt { x, y, b, h };
        assert_eq!(b.uebernehmen(&quelle, 20, a(1, 1, 2, 1)), Some(a(1, 1, 2, 1)));
        assert_eq!(b.punkte.iter().filter(|p| **p == 7).count(), 8);
        assert_eq!(b.punkte[(4 + 1) * 4], 7);
        assert_eq!(b.uebernehmen(&quelle, 20, a(3, 2, 9, 9)), Some(a(3, 2, 1, 1)));
        assert_eq!(b.uebernehmen(&quelle, 20, a(4, 0, 1, 1)), None);
        assert_eq!(b.uebernehmen(&quelle[..10], 20, a(0, 0, 4, 1)), None);
        let vorher = b.punkte.clone();
        b.anlegen(4, 3);
        assert_eq!(b.punkte, vorher);
        b.anlegen(3, 3);
        assert_eq!(b.punkte, vec![0; 36]);
    }

    #[test]
    fn rad_in_neun_bit() {
        assert_eq!(maus::rad(120, false), [0x0278]);
        assert_eq!(maus::rad(-120, false), [0x0388]);
        assert_eq!(maus::rad(120, true), [0x0478]);
        assert_eq!(maus::rad(300, false), [0x02FF, 0x022D]);
        assert!(maus::rad(0, false).is_empty());
        assert_eq!(maus::rad(i32::MIN, false).len(), 16);
    }
}
