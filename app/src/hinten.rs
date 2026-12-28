//! Eine zweite Leitung für alles, worauf niemand wartet: Mails, die gleich jemand liest, und das Lager auf diesem PC.
//! Bei IMAP kommt sonst alles nacheinander, und ein Klick stünde hinter einer langen Liste an.

use crate::echt::Nachricht;
use deskpulse_kern::mail::Inhalt;
use deskpulse_konto::{
    Brief, Erg, Fehler, Ordner, Stueck, Zweite,
    lager::{Bedarf, LISTE, Quelle},
    ruhe,
};
use futures::channel::mpsc::UnboundedSender;
use std::{
    collections::HashMap,
    sync::mpsc::{Receiver, RecvTimeoutError, Sender, TryRecvError, channel},
    time::{Duration, Instant},
};

/// So oft meldet sich eine ruhige Leitung. Manche Anbieter schließen sie nach wenigen Minuten.
pub const WACHHALTEN: Duration = Duration::from_secs(60);

/// So viele Mails kommen auf einmal. Danach sieht der Faden nach, ob inzwischen etwas dringender ist.
const PAKET: usize = 8;
/// Bleibt eine Mail aus, darf sie danach noch einmal gefragt werden.
const NOCHMAL: Duration = Duration::from_secs(30);
/// Größere Mails holt erst, wer sie liest.
const ZU_GROSS: usize = 2 << 20;

enum Auftrag {
    /// Wie die Oberfläche die Mail nennt, und wie der Server.
    Voraus(Vec<(String, String)>),
    Lager(Bedarf),
}

pub enum Geliefert {
    Ordner(Erg<Vec<Ordner>>),
    Liste(Erg<Stueck>),
    Mails(HashMap<String, Erg<Brief>>),
}

pub struct Hinten {
    hin: Sender<Auftrag>,
    her: Receiver<(Bedarf, Geliefert, Duration)>,
    /// Darauf wartet das Lager gerade.
    gefragt: Option<Bedarf>,
    unterwegs: HashMap<String, Instant>,
}

/// Ob eine Mail vorab in die Oberfläche darf. Eine Einladung kann jemand inzwischen woanders beantworten.
pub fn taugt(b: &Brief) -> bool {
    let (Inhalt::Html(t) | Inhalt::Text(t)) = &b.inhalt else { return false };
    t.len() < ZU_GROSS && b.einladung.is_none()
}

impl Hinten {
    pub fn neu(zweite: Zweite, melden: UnboundedSender<Nachricht>) -> Self {
        let (hin, auftraege) = channel();
        let (antworten, her) = channel();
        // Stolpert er, ist die Leitung zu, und alles geht wieder über die erste.
        std::thread::spawn(move || arbeiten(zweite, &auftraege, &antworten, &melden));
        Self { hin, her, gefragt: None, unterwegs: HashMap::new() }
    }

    /// Falsch, wenn es die Leitung nicht mehr gibt.
    pub fn voraus(&mut self, mails: Vec<(String, String)>) -> bool {
        self.unterwegs.retain(|_, seit| seit.elapsed() < NOCHMAL);
        let neu: Vec<_> =
            mails.into_iter().filter(|(id, _)| self.unterwegs.insert(id.clone(), Instant::now()).is_none()).collect();
        neu.is_empty() || self.hin.send(Auftrag::Voraus(neu)).is_ok()
    }

    /// Die Antwort auf genau diese Bedarf und wie lange sie brauchte. Beim ersten Mal geht die Bedarf hinaus.
    /// `Err`, wenn es die Leitung nicht mehr gibt.
    pub fn fragen(&mut self, frage: &Bedarf) -> Result<Option<(Geliefert, Duration)>, ()> {
        loop {
            match self.her.try_recv() {
                Ok((f, a, d)) => {
                    let gemeint = self.gefragt.as_ref() == Some(&f);
                    if gemeint {
                        self.gefragt = None;
                    }
                    if gemeint && f == *frage {
                        return Ok(Some((a, d)));
                    }
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => return Err(()),
            }
        }
        if self.gefragt.as_ref() != Some(frage) {
            self.gefragt = Some(frage.clone());
            self.hin.send(Auftrag::Lager(frage.clone())).map_err(|_| ())?;
        }
        Ok(None)
    }
}

fn arbeiten(
    zweite: Zweite,
    auftraege: &Receiver<Auftrag>,
    antworten: &Sender<(Bedarf, Geliefert, Duration)>,
    melden: &UnboundedSender<Nachricht>,
) {
    let Ok(mut server) = zweite() else { return };
    // Das Neueste hinten: Wer weiterblättert, will nicht erst auf die Seite davor warten.
    let mut voraus: Vec<(String, String)> = vec![];
    let mut lager: Option<Bedarf> = None;
    loop {
        if voraus.is_empty() && lager.is_none() {
            match auftraege.recv_timeout(WACHHALTEN) {
                Ok(a) => einsortieren(a, &mut voraus, &mut lager),
                Err(RecvTimeoutError::Timeout) => {
                    if ruhe::rest().is_zero() {
                        server.wachhalten();
                    }
                    continue;
                }
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
        loop {
            match auftraege.try_recv() {
                Ok(a) => einsortieren(a, &mut voraus, &mut lager),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => return,
            }
        }
        if !voraus.is_empty() {
            let teil = voraus.split_off(voraus.len().saturating_sub(PAKET));
            let namen: Vec<String> = teil.iter().rev().map(|(_, n)| n.clone()).collect();
            for ((id, _), r) in teil.into_iter().rev().zip(server.mehrere(&namen)) {
                match r {
                    Ok(b) if taugt(&b) => {
                        if melden.unbounded_send(Nachricht::Voraus(id, Box::new(b))).is_err() {
                            return;
                        }
                    }
                    // Ein falsches Passwort meldet die erste Leitung. Hier versucht es niemand noch einmal.
                    Err(Fehler::Anmeldung) => return,
                    _ => {}
                }
            }
            continue;
        }
        let Some(f) = lager.take() else { continue };
        let los = Instant::now();
        let a = match &f {
            Bedarf::Ordner => Geliefert::Ordner(server.ordner()),
            Bedarf::Liste(o, ab) => Geliefert::Liste(server.mails(o, *ab, LISTE)),
            Bedarf::Mails(ids) => Geliefert::Mails(ids.iter().cloned().zip(server.mehrere(ids)).collect()),
        };
        if antworten.send((f, a, los.elapsed())).is_err() {
            return;
        }
    }
}

fn einsortieren(a: Auftrag, voraus: &mut Vec<(String, String)>, lager: &mut Option<Bedarf>) {
    match a {
        // Die erste davon ist die wichtigste, sie kommt nach ganz hinten.
        Auftrag::Voraus(m) => voraus.extend(m.into_iter().rev()),
        Auftrag::Lager(f) => *lager = Some(f),
    }
}

/// Schon Geholtes für einen Schritt des Lagers. Was fehlt, zählt wie eine Mail, die gerade nicht kommt.
pub struct Geholt<'a> {
    pub liste: Option<Erg<Stueck>>,
    pub mails: &'a mut HashMap<String, Erg<Brief>>,
}

fn nicht_da() -> Fehler {
    Fehler::Netz(String::new())
}

impl Quelle for Geholt<'_> {
    fn kategorien(&mut self) -> Erg<Vec<(String, i32)>> {
        Err(nicht_da())
    }
    fn liste(&mut self, _: &str, _: usize) -> Erg<Stueck> {
        self.liste.take().unwrap_or_else(|| Err(nicht_da()))
    }
    fn eine(&mut self, id: &str) -> Erg<Brief> {
        self.mails.remove(id).unwrap_or_else(|| Err(nicht_da()))
    }
}
