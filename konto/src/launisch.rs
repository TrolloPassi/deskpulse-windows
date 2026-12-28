//! Ein Server mit schlechter Laune: mal langsam, mal ohne Netz, mal lehnt er ab. Zum Prüfen, ob die App
//! dann noch stimmt. Derselbe Start bringt dieselben Launen.

use crate::{
    Abwesend, Ausgang, Brief, Eintrag, Erg, Fehler, Geteilt, Ordner, Person, Raum, Server, Spanne, Stueck, Treffer, Wache,
    termin::{Details, Tun},
};
use deskpulse_kern::{
    datum::Datum,
    frei::Zeitraum,
    mail::{Reihe, Tat},
    zufall::Zufall,
};
use std::{
    sync::atomic::{AtomicBool, Ordering::Relaxed},
    thread::sleep,
    time::Duration,
};

pub struct Launisch<S> {
    innen: S,
    zufall: Zufall,
    /// Statt Launen: Steht das auf wahr, antwortet er nicht.
    weg: Option<&'static AtomicBool>,
}

impl<S: Server> Launisch<S> {
    pub fn neu(innen: S, start: u64) -> Self {
        Self { innen, zufall: Zufall::neu(start), weg: None }
    }

    pub fn mit_schalter(innen: S, weg: &'static AtomicBool) -> Self {
        Self { innen, zufall: Zufall::neu(0), weg: Some(weg) }
    }

    fn laune(&mut self) -> Erg<()> {
        if let Some(weg) = self.weg {
            return if weg.load(Relaxed) { Err(Fehler::Netz("Der Server antwortet nicht.".into())) } else { Ok(()) };
        }
        let z = &mut self.zufall;
        sleep(Duration::from_millis(*z.eins(&[0, 0, 5, 30, 200])));
        match z.bis(100) {
            0..=5 => Err(Fehler::Netz("Die Verbindung brach ab.".into())),
            6..=8 => Err(Fehler::Antwort("Das war kein XML.".into())),
            9..=12 => {
                Err(Fehler::Abgelehnt("ErrorServerBusy".into(), "Zu viel zu tun für „Jana Weber“ <jana@firma.example>".into()))
            }
            13 => Err(Fehler::Anmeldung),
            _ => Ok(()),
        }
    }
}

impl<S: Server> Server for Launisch<S> {
    fn version(&self) -> String {
        self.innen.version()
    }
    fn rechner(&self) -> String {
        self.innen.rechner()
    }
    fn ordner(&mut self) -> Erg<Vec<Ordner>> {
        self.laune()?;
        self.innen.ordner()
    }
    fn geteilte(&mut self) -> Vec<Geteilt> {
        self.innen.geteilte()
    }
    fn anmeldung_fehlt(&self, adresse: &str) -> Option<crate::mehrere::Grund> {
        self.innen.anmeldung_fehlt(adresse)
    }
    fn neu_abgelehnt(&mut self) -> Vec<(String, crate::mehrere::Grund)> {
        self.innen.neu_abgelehnt()
    }
    fn ordner_von(&mut self, adresse: &str) -> Erg<Vec<Ordner>> {
        self.laune()?;
        self.innen.ordner_von(adresse)
    }
    fn ordner_anlegen(&mut self, eltern: Option<&str>, postfach: Option<&str>, name: &str) -> Erg<()> {
        self.laune()?;
        self.innen.ordner_anlegen(eltern, postfach, name)
    }
    fn ordner_umbenennen(&mut self, id: &str, name: &str) -> Erg<()> {
        self.laune()?;
        self.innen.ordner_umbenennen(id, name)
    }
    fn ordner_verschieben(&mut self, id: &str, ziel: &str) -> Erg<()> {
        self.laune()?;
        self.innen.ordner_verschieben(id, ziel)
    }
    fn ordner_loeschen(&mut self, id: &str) -> Erg<()> {
        self.laune()?;
        self.innen.ordner_loeschen(id)
    }
    fn alle_gelesen(&mut self, id: &str) -> Erg<()> {
        self.laune()?;
        self.innen.alle_gelesen(id)
    }
    fn ordner_leeren(&mut self, id: &str) -> Erg<()> {
        self.laune()?;
        self.innen.ordner_leeren(id)
    }
    fn kategorien(&mut self) -> Erg<Vec<(String, i32)>> {
        self.laune()?;
        self.innen.kategorien()
    }
    fn kategorie_neu(&mut self, name: &str, farbe: i32) -> Erg<()> {
        self.laune()?;
        self.innen.kategorie_neu(name, farbe)
    }
    fn mails(&mut self, ordner: &str, ab: usize, anzahl: usize) -> Erg<Stueck> {
        self.laune()?;
        self.innen.mails(ordner, ab, anzahl)
    }
    fn mails_sortiert(&mut self, ordner: &str, wie: Reihe, ab: usize, anzahl: usize) -> Erg<Stueck> {
        self.laune()?;
        self.innen.mails_sortiert(ordner, wie, ab, anzahl)
    }
    fn suchen(&mut self, text: &str, ordner: &[String], je: usize) -> Erg<Treffer> {
        self.laune()?;
        self.innen.suchen(text, ordner, je)
    }
    fn mail(&mut self, id: &str) -> Erg<Brief> {
        self.laune()?;
        self.innen.mail(id)
    }
    fn termine(&mut self, von: Datum, bis: Datum) -> Erg<Vec<Eintrag>> {
        self.laune()?;
        self.innen.termine(von, bis)
    }
    fn termine_von(&mut self, adresse: &str, von: Datum, bis: Datum) -> Erg<Vec<Eintrag>> {
        self.laune()?;
        self.innen.termine_von(adresse, von, bis)
    }
    fn termin(&mut self, id: &str) -> Erg<Details> {
        self.laune()?;
        self.innen.termin(id)
    }
    fn termin_tun(&mut self, was: &Tun) -> Erg<()> {
        self.laune()?;
        self.innen.termin_tun(was)
    }
    fn raeume(&mut self) -> Erg<Vec<Raum>> {
        self.laune()?;
        self.innen.raeume()
    }
    fn personen(&mut self, text: &str) -> Erg<Vec<Person>> {
        self.laune()?;
        self.innen.personen(text)
    }
    fn belegt(&mut self, raum: &Raum, von: Datum, bis: Datum) -> Erg<Vec<(Spanne, String)>> {
        self.laune()?;
        self.innen.belegt(raum, von, bis)
    }
    fn kollege(&mut self, adresse: &str) -> bool {
        self.innen.kollege(adresse)
    }

    fn raeume_je_frage(&self) -> usize {
        self.innen.raeume_je_frage()
    }
    fn zeiten(&mut self, adresse: &str, von: Datum, bis: Datum) -> Erg<Vec<Zeitraum>> {
        self.laune()?;
        self.innen.zeiten(adresse, von, bis)
    }
    fn mail_datei(&mut self, id: &str) -> Erg<Vec<u8>> {
        self.laune()?;
        self.innen.mail_datei(id)
    }
    fn anhang(&mut self, id: &str) -> Erg<Vec<u8>> {
        self.laune()?;
        self.innen.anhang(id)
    }
    fn aendern(&mut self, id: &str, tat: Tat, ziel: &str) -> Erg<Option<String>> {
        self.laune()?;
        self.innen.aendern(id, tat, ziel)
    }
    /// Auch mitten in einer Anfrage klappt manches und anderes nicht.
    fn aendern_viele(&mut self, ids: &[String], tat: Tat, ziel: &str) -> Vec<Erg<Option<String>>> {
        ids.iter().map(|id| self.aendern(id, tat, ziel)).collect()
    }
    fn senden(&mut self, mail: &Ausgang) -> Erg<()> {
        self.laune()?;
        self.innen.senden(mail)
    }
    fn entwurf(&mut self, mail: &Ausgang) -> Erg<()> {
        self.laune()?;
        self.innen.entwurf(mail)
    }
    fn aufgaben(&mut self) -> Erg<Vec<crate::Aufgabe>> {
        self.laune()?;
        self.innen.aufgaben()
    }
    fn aufgabe_tun(&mut self, tat: &crate::AufgabeTat) -> Erg<()> {
        self.laune()?;
        self.innen.aufgabe_tun(tat)
    }
    fn kontakte(&mut self) -> Erg<Vec<crate::Kontakt>> {
        self.laune()?;
        self.innen.kontakte()
    }
    fn kontakt_tun(&mut self, tat: &crate::KontaktTat) -> Erg<()> {
        self.laune()?;
        self.innen.kontakt_tun(tat)
    }
    fn regeln(&mut self) -> Erg<crate::Regeln> {
        self.laune()?;
        self.innen.regeln()
    }
    fn regel_neu(&mut self, von: &str, ordner: &str) -> Erg<()> {
        self.laune()?;
        self.innen.regel_neu(von, ordner)
    }
    fn regel_weg(&mut self, id: &str) -> Erg<()> {
        self.laune()?;
        self.innen.regel_weg(id)
    }
    fn abwesend(&mut self) -> Erg<Abwesend> {
        self.laune()?;
        self.innen.abwesend()
    }
    fn abwesend_setzen(&mut self, a: &Abwesend) -> Erg<()> {
        self.laune()?;
        self.innen.abwesend_setzen(a)
    }
    fn wache(&self) -> Option<Wache> {
        self.innen.wache()
    }
    fn wache_geteilt(&self, adresse: &str, ordner: crate::ews::GeteilteOrdner) -> Option<Wache> {
        self.innen.wache_geteilt(adresse, ordner)
    }
}
