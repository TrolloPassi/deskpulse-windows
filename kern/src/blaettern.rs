//! Wie weit die Liste eines Ordners geladen ist. Der Server zählt nur Stellen, und die verrutschen, sobald
//! anderswo jemand Mails löscht oder neue kommen. Darum überlappen sich die Stücke.

use crate::{
    datum::Datum,
    mail::{Mail, Postfach, zeit},
};

/// So viele Mails kommen auf einmal.
pub const SEITE: usize = 100;
/// So viele davon holt das nächste Stück noch einmal. Fehlt davor auf dem Server etwas, fällt es so auf.
const UEBERLAPPT: usize = 20;

#[derive(Clone, Copy, Debug, Default)]
pub struct Geladen {
    pub bis: usize,
    /// Die älteste Mail, bis zu der nichts fehlt.
    zeit: Option<(Datum, u16)>,
    /// Der letzte Versuch ging schief. Erst nach dem nächsten Erfolg weiter, sonst fragt die Liste im Kreis.
    pub fehler: bool,
    pub laeuft: bool,
    pub alles: bool,
    /// Wo das Stück beginnt, auf das die Liste wartet.
    wartet: usize,
    /// Welches ältere Stück beim letzten Nachsehen dran war.
    runde: usize,
    /// Fing schon einmal von vorn an, weil auf dem Server zu viel fehlte.
    neu: bool,
}

impl Geladen {
    /// Ab wo das nächste Stück beginnt, wenn noch eins fehlt.
    pub fn weiter(&mut self, p: &Postfach, ordner: usize) -> Option<usize> {
        if self.laeuft || self.alles || self.fehler {
            return None;
        }
        self.laeuft = true;
        // Kamen oder gingen Mails, beginnt das nächste Stück auf dem Server woanders.
        self.bis = self.hier(p, ordner);
        if self.bis == 0 {
            // Ist alles Geladene gelöscht oder verschoben, beginnt die Liste von vorn.
            self.zeit = None;
        }
        self.wartet = if self.bis > 2 * UEBERLAPPT { self.bis - UEBERLAPPT } else { self.bis };
        Some(self.wartet)
    }

    /// Was beim Nachsehen noch einmal kommt: das neueste Stück und reihum ein älteres.
    pub fn nachsehen(&mut self) -> impl Iterator<Item = usize> + use<> {
        self.neu = false;
        self.runde += SEITE - UEBERLAPPT;
        if self.runde >= self.bis || self.laeuft {
            self.runde = 0;
        }
        [0, self.runde].into_iter().take(if self.runde > 0 { 2 } else { 1 })
    }

    fn hier(&self, p: &Postfach, ordner: usize) -> usize {
        self.zeit.map_or(0, |z| p.bis_hier(ordner, z))
    }

    fn erwartet(&self, ab: usize) -> bool {
        if ab > 0 { self.laeuft && ab == self.wartet } else { self.zeit.is_none() }
    }

    /// Ein Stück ist da. Nein heißt: Davor fehlt etwas, die Liste muss noch einmal von vorn anfangen.
    pub fn da(&mut self, p: &mut Postfach, ordner: usize, ab: usize, neue: Vec<Mail>, ende: bool) -> bool {
        let weiter = self.erwartet(ab);
        let vorher = (self.zeit, self.hier(p, ordner));
        self.fehler = false;
        let letzte = neue.last().map(zeit);
        // Das Stück fängt erst hinter dem an, was hier schon steht.
        let luecke = neue.first().map(zeit).is_none_or(|n| self.zeit.is_some_and(|z| n < z));
        if weiter && ab > 0 && ab < vorher.1 && luecke && !self.neu {
            *self = Self { neu: true, ..Self::default() };
            return false;
        }
        if weiter {
            (self.laeuft, self.alles) = (false, ende);
            self.zeit = self.zeit.into_iter().chain(letzte).min();
        } else if ab == 0 && !ende && !p.kennt(&neue) {
            // Seit dem letzten Mal kam mehr als ein ganzes Stück. Dahinter fehlt etwas.
            (self.zeit, self.alles) = (letzte, false);
        }
        p.einordnen(ordner, neue, ab == 0, ende);
        let bis = self.hier(p, ordner);
        // Kam nichts Neues, käme beim nächsten Mal dasselbe.
        self.alles |= weiter && self.zeit == vorher.0 && bis <= vorher.1;
        self.bis = bis.max(1);
        true
    }

    pub fn gescheitert(&mut self, ab: usize) {
        if self.erwartet(ab) {
            (self.laeuft, self.fehler) = (false, true);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        demo,
        mail::{Art, Konto, Ordner},
        zufall::Zufall,
    };

    struct Versuch {
        server: Vec<Mail>,
        p: Postfach,
        g: Geladen,
        anfragen: usize,
    }

    impl Versuch {
        fn neu(anzahl: usize) -> Self {
            let konto = Konto { name: "Pascal".into(), adresse: "pascal@firma.example".into(), zu: false };
            let ordner = Ordner { konto: 0, name: "Eingang".into(), art: Art::Eingang, tiefe: 0, zu: false };
            let p = Postfach::vom_server(vec![konto], vec![ordner], vec![(anzahl, 0)], demo::HEUTE);
            let vorlage = demo::postfach(1).mail(0).unwrap().clone();
            // Immer drei aus derselben Minute.
            let m = |i: usize| Mail {
                id: format!("m{i}"),
                ordner: 0,
                tag: demo::HEUTE + -(i as i32 / 9),
                uhr: format!("{}:00", 20 - i % 9 / 3),
                ..vorlage.clone()
            };
            Self { server: (0..anzahl).map(m).collect(), p, g: Geladen::default(), anfragen: 0 }
        }

        fn holen(&mut self, ab: usize) {
            self.anfragen += 1;
            let stueck: Vec<Mail> = self.server.iter().skip(ab).take(SEITE).cloned().collect();
            let ende = ab + SEITE >= self.server.len();
            self.g.da(&mut self.p, 0, ab, stueck, ende);
        }

        fn weiter(&mut self) -> bool {
            let Some(ab) = self.g.weiter(&self.p, 0) else { return false };
            self.holen(ab);
            true
        }

        fn nachsehen(&mut self) {
            for ab in self.g.nachsehen() {
                self.holen(ab);
            }
        }

        fn ids(&self) -> Vec<String> {
            let mut l: Vec<String> =
                (0..).map_while(|i| self.p.mail(i)).filter(|m| m.ordner == 0).map(|m| m.id.clone()).collect();
            l.sort();
            l
        }

        fn gleich(&self) -> bool {
            let mut l: Vec<String> = self.server.iter().map(|m| m.id.clone()).collect();
            l.sort();
            l == self.ids()
        }
    }

    #[test]
    fn jede_groesse_laedt_ganz() {
        for n in [0, 1, 20, 40, 41, 99, 100, 101, 120, 180, 181, 200, 300, 555] {
            let mut v = Versuch::neu(n);
            while v.weiter() {
                assert!(v.anfragen <= n / 80 + 2, "{n}: hört nicht auf");
            }
            assert!(v.g.alles && v.gleich(), "{n}");
        }
    }

    #[test]
    fn anderswo_geloescht() {
        for weg in [5, 40, 90] {
            let mut v = Versuch::neu(400);
            v.weiter();
            v.weiter();
            v.server.drain(80..80 + weg);
            while v.weiter() {
                assert!(v.anfragen < 20, "{weg}: hört nicht auf");
            }
            // Was mitten drin fehlt, findet spätestens das Nachsehen.
            (0..8).for_each(|_| v.nachsehen());
            assert!(v.gleich(), "{weg}");
        }
    }

    #[test]
    fn am_ende_wie_der_server() {
        for start in 0..400 {
            let mut z = Zufall::neu(start);
            let mut v = Versuch::neu(z.bis(600));
            for n in 0..z.bis(25) {
                match z.bis(4) {
                    0 | 1 => _ = v.weiter(),
                    2 => v.nachsehen(),
                    _ if z.prozent(60) => {
                        let von = z.bis(v.server.len());
                        let bis = (von + z.bis(60)).min(v.server.len());
                        v.server.drain(von..bis);
                    }
                    _ => {
                        let vorlage = Versuch::neu(1).server.remove(0);
                        for i in 0..z.bis(30) {
                            v.server.insert(0, Mail { id: format!("n{n}-{i}"), uhr: format!("21:{n:02}"), ..vorlage.clone() });
                        }
                    }
                }
            }
            for _ in 0..12 {
                v.nachsehen();
                let schon = v.anfragen;
                while v.weiter() {
                    assert!(v.anfragen < schon + 30, "{start}: hört nicht auf");
                }
            }
            assert!(v.gleich(), "{start}: {} statt {}", v.ids().len(), v.server.len());
        }
    }
}
