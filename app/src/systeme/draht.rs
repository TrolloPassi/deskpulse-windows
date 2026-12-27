//! Spricht im Hintergrund mit Proxmox und den Webseiten, damit das Fenster nie wartet.
//! Je Zugang läuft ein eigener Faden: Ein Server, der nicht antwortet, hält die anderen nicht auf.

use deskpulse_kern::systeme::{Farm, Maschine, Punkt, Schnappschuss, Seite, Seitenstand, geschafft};
use deskpulse_kern::{t, tf};
use deskpulse_konto::{
    Erg, Fehler,
    proxmox::{self, Client, Rahmen, Rechte, Schalten, Vertrauen},
    proxmox_probe::{self, Probe},
    seiten,
    tresor::Zugang,
    zeit,
};
use futures::channel::mpsc::UnboundedSender;
use std::{
    collections::HashMap,
    sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel},
    time::{Duration, Instant},
};

#[derive(Clone, Debug, PartialEq)]
pub enum Tat {
    Schalten(Schalten),
    /// Auf diesen Speicher.
    Backup(String),
    /// Mit dieser Notiz.
    Snapshot(String),
    /// Zurück zum Snapshot mit diesem Namen.
    Zurueck(String),
    Loeschen(String),
}

impl Tat {
    /// Was währenddessen und danach da steht.
    fn worte(&self) -> (&'static str, &'static str) {
        match self {
            Self::Schalten(Schalten::Starten) => (t!("Startet"), t!("Läuft")),
            Self::Schalten(Schalten::Herunterfahren) => (t!("Fährt herunter"), t!("Ist aus")),
            Self::Schalten(Schalten::NeuStarten) => (t!("Startet neu"), t!("Neu gestartet")),
            Self::Schalten(Schalten::Ausschalten) => (t!("Wird ausgeschaltet"), t!("Ist aus")),
            Self::Backup(_) => (t!("Backup läuft"), t!("Backup ist fertig")),
            Self::Snapshot(_) => (t!("Snapshot wird erstellt"), t!("Snapshot ist fertig")),
            Self::Zurueck(_) => (t!("Wird zurückgesetzt"), t!("Zurückgesetzt")),
            Self::Loeschen(_) => (t!("Snapshot wird gelöscht"), t!("Snapshot ist gelöscht")),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Auftrag {
    /// Alles noch einmal holen. Verbindet, wenn es noch keine Verbindung gibt.
    Stand,
    /// Jemand hat diesen Fingerabdruck gesehen und ja gesagt.
    Vertrauen(String),
    Verlauf(Maschine, Rahmen),
    Snapshots(Maschine),
    /// Wohin dieser Server Backups legen kann.
    Ziele(String),
    Tun(Maschine, Tat),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ausgang {
    Laeuft,
    /// Der Server hat es angenommen. Das Ende sieht die App nicht.
    Angenommen,
    Fertig,
    Fehler,
}

/// Eine laufende oder gerade beendete Aktion an einer Maschine.
#[derive(Clone, Debug)]
pub struct Lauf {
    pub text: String,
    pub ausgang: Ausgang,
    pub anteil: Option<f32>,
    pub seit: Instant,
}

pub enum Nachricht {
    Stand(Erg<Farm>),
    /// Das Zertifikat braucht ein Ja. Es ging nichts Geheimes hinaus.
    Vertrauen(Vertrauen),
    Rechte(Rechte),
    Verlauf(String, Rahmen, Erg<Vec<Punkt>>),
    Snapshots(String, Erg<Vec<Schnappschuss>>),
    Ziele(String, Erg<Vec<String>>),
    Lauf(String, Lauf),
    Seiten(Vec<(Seite, Seitenstand)>),
}

/// Von welcher Verbindung etwas kommt. Alte nach einem Wechsel erkennt die App an der Runde.
pub struct Post {
    pub runde: u64,
    pub von: usize,
    pub was: Nachricht,
}

#[derive(Clone)]
pub enum Quelle {
    Echt(Zugang),
    Demo,
}

impl Quelle {
    fn client(&self) -> Erg<Client> {
        match self {
            Self::Echt(z) => Client::verbinden(z),
            Self::Demo => Ok(Client::mit(Box::new(Probe::default()), "")),
        }
    }

    /// Wie oft eine laufende Aufgabe nachgefragt wird.
    fn takt(&self) -> Duration {
        Duration::from_millis(if matches!(self, Self::Demo) { 300 } else { 1500 })
    }
}

/// Endet, sobald der zurückgegebene Sender weg ist.
pub fn starten(quelle: Quelle, runde: u64, von: usize, melden: UnboundedSender<Post>) -> Sender<Auftrag> {
    let (hin, auftraege) = channel();
    std::thread::spawn(move || {
        let sagen = move |was| melden.unbounded_send(Post { runde, von, was }).is_ok();
        Faden { quelle, client: None, laeufe: vec![], frisch: HashMap::new(), sagen: Box::new(sagen) }.arbeiten(&auftraege);
    });
    hin
}

struct Laufend {
    m: Maschine,
    tat: Tat,
    id: String,
    text: &'static str,
    seit: Instant,
    aussetzer: u32,
    anteil: Option<f32>,
    /// Bis hierher ist das Protokoll gelesen.
    zeile: usize,
    /// Nach dem Zurücksetzen startet die Maschine wieder.
    startet: bool,
}

struct Faden {
    quelle: Quelle,
    client: Option<Client>,
    laeufe: Vec<Laufend>,
    /// Gerade geschaltet. Die Übersicht von Proxmox hinkt ein paar Sekunden hinterher.
    frisch: HashMap<String, Instant>,
    sagen: Box<dyn Fn(Nachricht) -> bool>,
}

impl Faden {
    fn arbeiten(&mut self, auftraege: &Receiver<Auftrag>) {
        let mut offen: Vec<Auftrag> = vec![];
        let mut geschaut = Instant::now();
        loop {
            if offen.is_empty() {
                let r = if self.laeufe.is_empty() {
                    auftraege.recv().map_err(|_| RecvTimeoutError::Disconnected)
                } else {
                    auftraege.recv_timeout(self.quelle.takt().saturating_sub(geschaut.elapsed()))
                };
                match r {
                    Ok(a) => offen.push(a),
                    Err(RecvTimeoutError::Timeout) => {}
                    // Was läuft, wird noch zu Ende gebracht: Nach dem Zurücksetzen soll die Maschine wieder starten.
                    Err(RecvTimeoutError::Disconnected) if self.laeufe.is_empty() => return,
                    Err(RecvTimeoutError::Disconnected) => {
                        std::thread::sleep(self.quelle.takt().saturating_sub(geschaut.elapsed()));
                    }
                }
            }
            for a in auftraege.try_iter() {
                // Wer schnell durch die Maschinen klickt, wartet nur auf die letzte. Taten gehen nie verloren.
                if matches!(a, Auftrag::Tun(..)) || !offen.contains(&a) {
                    offen.push(a);
                }
            }
            // Was jemand angeklickt hat, kommt vor dem Nachsehen.
            let i = offen.iter().position(|a| matches!(a, Auftrag::Tun(..))).unwrap_or(0);
            let da = if offen.is_empty() { true } else { self.erledigen(offen.remove(i)) };
            if !da {
                return;
            }
            if !self.laeufe.is_empty() && geschaut.elapsed() >= self.quelle.takt() {
                self.nachfragen();
                geschaut = Instant::now();
            }
        }
    }

    fn sagen(&self, n: Nachricht) -> bool {
        (self.sagen)(n)
    }

    /// Verbindet, falls nötig. Prüft dabei das Zertifikat, bevor das Token hinausgeht.
    fn verbunden(&mut self) -> Erg<&mut Client> {
        if self.client.is_none() {
            let mut c = self.quelle.client()?;
            // Kennt der Server die Frage nicht, zeigt die App alles und der Server lehnt notfalls ab.
            let rechte = match c.rechte() {
                Err(f @ (Fehler::Anmeldung | Fehler::Unsicher(_) | Fehler::Netz(_))) => return Err(f),
                r => r.unwrap_or(Rechte::ALLE),
            };
            self.sagen(Nachricht::Rechte(rechte));
            self.client = Some(c);
        }
        self.client.as_mut().ok_or(Fehler::Netz(t!("Nicht verbunden.").into()))
    }

    fn erledigen(&mut self, a: Auftrag) -> bool {
        match a {
            Auftrag::Stand => self.stand(),
            Auftrag::Vertrauen(abdruck) => {
                if let Quelle::Echt(z) = &self.quelle
                    && let Err(f) = proxmox::bestaetigen(&z.adresse, &abdruck)
                {
                    return self.sagen(Nachricht::Stand(Err(f)));
                }
                self.client = None;
                self.stand()
            }
            Auftrag::Verlauf(m, rahmen) => {
                let erg = self.verbunden().and_then(|c| c.verlauf(&m, rahmen));
                self.sagen(Nachricht::Verlauf(m.id, rahmen, erg))
            }
            Auftrag::Snapshots(m) => self.snapshots(&m),
            Auftrag::Ziele(server) => {
                let erg = self.verbunden().and_then(|c| c.backupziele(&server));
                self.sagen(Nachricht::Ziele(server, erg))
            }
            Auftrag::Tun(m, tat) => self.tun(m, tat),
        }
    }

    fn snapshots(&mut self, m: &Maschine) -> bool {
        let erg = self.verbunden().and_then(|c| c.snapshots(m));
        self.sagen(Nachricht::Snapshots(m.id.clone(), erg))
    }

    fn stand(&mut self) -> bool {
        let mut erg = self.verbunden().and_then(|c| c.farm());
        if let Err(Fehler::Unsicher(_)) = &erg {
            // Neu verbinden darf nur, wer das Zertifikat noch einmal geprüft hat.
            self.client = None;
            if let Quelle::Echt(z) = &self.quelle {
                match proxmox::vertrauen(&z.adresse) {
                    Ok(v @ (Vertrauen::Unbekannt(_) | Vertrauen::Geaendert { .. })) => {
                        return self.sagen(Nachricht::Vertrauen(v));
                    }
                    Ok(_) => {}
                    Err(f) => erg = Err(f),
                }
            }
        }
        if let (Ok(farm), Some(c)) = (&mut erg, &mut self.client) {
            self.frisch.retain(|_, seit| seit.elapsed() < Duration::from_secs(40));
            for (id, seit) in &self.frisch {
                let Some(m) = farm.gaeste.iter_mut().find(|m| m.id == *id) else { continue };
                match c.laeuft(m) {
                    Ok(an) if an != m.laeuft => {
                        m.laeuft = an;
                        (m.cpu, m.ram) = (0., 0.);
                        m.laufzeit = if an { seit.elapsed().as_secs_f64() } else { 0. };
                    }
                    _ => {}
                }
            }
        }
        self.sagen(Nachricht::Stand(erg))
    }

    fn lauf(&self, id: &str, text: impl Into<String>, ausgang: Ausgang, seit: Instant, anteil: Option<f32>) -> bool {
        self.sagen(Nachricht::Lauf(id.into(), Lauf { text: text.into(), ausgang, anteil, seit }))
    }

    fn tun(&mut self, m: Maschine, tat: Tat) -> bool {
        let seit = Instant::now();
        // An einer Maschine läuft immer nur eins.
        if self.laeufe.iter().any(|l| l.m.id == m.id) {
            return true;
        }
        let text = tat.worte().0;
        self.lauf(&m.id, text, Ausgang::Laeuft, seit, None);
        let erg = self.verbunden().and_then(|c| match &tat {
            Tat::Schalten(s) => c.schalten(&m, *s),
            Tat::Backup(ziel) => c.backup(&m, ziel).map(Some),
            Tat::Snapshot(notiz) => {
                let sekunde = std::time::UNIX_EPOCH.elapsed().map_or(0, |d| d.as_secs() % 60) as u32;
                c.snapshot(&m, zeit::jetzt(zeit::windows_zone), sekunde, notiz).map(Some)
            }
            Tat::Zurueck(name) => c.zuruecksetzen(&m, name).map(Some),
            Tat::Loeschen(name) => c.snapshot_loeschen(&m, name).map(Some),
        });
        match erg {
            Ok(Some(id)) => {
                self.laeufe.push(Laufend { m, tat, id, text, seit, aussetzer: 0, anteil: None, zeile: 0, startet: false });
                true
            }
            // Ein Server nennt keine Aufgabe. Mehr als „angenommen" weiß die App dann nicht.
            Ok(None) => {
                let t = match tat {
                    Tat::Schalten(Schalten::NeuStarten) => t!("Angenommen. Der Server startet jetzt neu."),
                    _ => t!("Angenommen. Der Server fährt jetzt herunter."),
                };
                self.lauf(&m.id, t, Ausgang::Angenommen, seit, None)
            }
            Err(f @ Fehler::Netz(_)) => {
                self.lauf(&m.id, tf!("{} Ob es geklappt hat, zeigt Proxmox.", f.text()), Ausgang::Fehler, seit, None)
            }
            Err(f) => self.lauf(&m.id, f.text(), Ausgang::Fehler, seit, None),
        }
    }

    /// Fragt jede laufende Aufgabe nach ihrem Stand. Fertig ist nur, was der Server so nennt.
    fn nachfragen(&mut self) {
        for mut l in std::mem::take(&mut self.laeufe) {
            let Ok(c) = self.verbunden() else {
                if let Some(l) = self.aussetzer(l) {
                    self.laeufe.push(l);
                }
                continue;
            };
            match c.ergebnis(&l.m.server, &l.id) {
                Err(_) => {
                    if let Some(l) = self.aussetzer(l) {
                        self.laeufe.push(l);
                    }
                }
                Ok(None) => {
                    l.aussetzer = 0;
                    if matches!(l.tat, Tat::Backup(_))
                        && let Ok((teil, zeile)) = c.fortschritt(&l.m.server, &l.id, l.zeile)
                    {
                        l.zeile = zeile;
                        l.anteil = teil.or(l.anteil);
                    }
                    self.lauf(&l.m.id, l.text, Ausgang::Laeuft, l.seit, l.anteil);
                    self.laeufe.push(l);
                }
                Ok(Some(stand)) => self.zu_ende(l, &stand),
            }
        }
    }

    /// Ein kurzer Aussetzer bricht nichts ab, die Aufgabe läuft in Proxmox ja weiter.
    fn aussetzer(&self, mut l: Laufend) -> Option<Laufend> {
        l.aussetzer += 1;
        // Nach dem Zurücksetzen muss die App die Maschine wieder starten, da lohnt es sich zu warten.
        if l.aussetzer <= if matches!(l.tat, Tat::Zurueck(_)) { 60 } else { 5 } {
            return Some(l);
        }
        let t = t!("Die Verbindung ist abgerissen. Ob es geklappt hat, zeigt Proxmox.");
        self.lauf(&l.m.id, t, Ausgang::Fehler, l.seit, None);
        None
    }

    fn zu_ende(&mut self, mut l: Laufend, stand: &str) {
        self.frisch.insert(l.m.id.clone(), Instant::now());
        let gut = geschafft(stand);
        // Ohne gesicherten Arbeitsspeicher ist eine VM danach aus. Lief sie vorher, startet sie wieder.
        if gut
            && l.m.laeuft
            && !l.startet
            && matches!(l.tat, Tat::Zurueck(_))
            && let Some(c) = &mut self.client
            && let laeuft = c.laeuft(&l.m)
            && laeuft != Ok(true)
        {
            // Antwortet der Server gerade nicht, sieht sie gleich noch einmal nach. Sonst bliebe die Maschine aus.
            if laeuft.is_err() {
                if let Some(l) = self.aussetzer(l) {
                    self.laeufe.push(l);
                }
                return;
            }
            match c.schalten(&l.m, Schalten::Starten) {
                Ok(Some(id)) => {
                    (l.id, l.text, l.startet) = (id, t!("Zurückgesetzt, startet wieder"), true);
                    self.laeufe.push(l);
                }
                r => {
                    let warum = r.err().map_or(String::new(), |f| format!(" {}", f.text()));
                    self.lauf(
                        &l.m.id,
                        tf!("Zurückgesetzt, aber der Start ging nicht.{warum}"; warum),
                        Ausgang::Fehler,
                        l.seit,
                        None,
                    );
                    self.stand();
                }
            }
            return;
        }
        if matches!(l.tat, Tat::Snapshot(_) | Tat::Loeschen(_)) {
            self.snapshots(&l.m);
        }
        self.stand();
        let fertig = l.tat.worte().1;
        if !gut {
            let davor = if l.startet { t!("Zurückgesetzt, aber der Start ging nicht") } else { t!("Hat nicht geklappt") };
            self.lauf(&l.m.id, format!("{davor}: {stand}"), Ausgang::Fehler, l.seit, None);
        } else if l.id.split(':').nth(5).is_some_and(|art| art.starts_with("ha")) {
            // Bei Hochverfügbarkeit ist damit nur der Wunsch notiert, geschaltet wird gleich danach.
            self.lauf(&l.m.id, t!("An die Hochverfügbarkeit übergeben, das dauert noch kurz"), Ausgang::Fertig, l.seit, Some(1.));
        } else if stand == "OK" {
            self.lauf(&l.m.id, fertig, Ausgang::Fertig, l.seit, Some(1.));
        } else {
            self.lauf(&l.m.id, tf!("{fertig}, mit Warnungen"; fertig), Ausgang::Fertig, l.seit, Some(1.));
        }
    }
}

/// Sieht nach den Webseiten, höchstens acht auf einmal.
pub fn seiten_starten(echt: bool, melden: UnboundedSender<Post>) -> Sender<Vec<Seite>> {
    let (hin, listen) = channel::<Vec<Seite>>();
    std::thread::spawn(move || {
        while let Ok(mut l) = listen.recv() {
            // Nur die neueste Liste zählt.
            while let Ok(neu) = listen.try_recv() {
                l = neu;
            }
            let da = if echt {
                l.chunks(8)
                    .flat_map(|teil| {
                        std::thread::scope(|s| {
                            let faeden: Vec<_> = teil.iter().map(|x| (x, s.spawn(|| seiten::pruefen(x)))).collect();
                            faeden.into_iter().filter_map(|(x, f)| Some((x.clone(), f.join().ok()??))).collect::<Vec<_>>()
                        })
                    })
                    .collect()
            } else {
                let jetzt = std::time::UNIX_EPOCH.elapsed().map_or(0, |d| d.as_secs() as i64);
                l.into_iter().map(|x| (x.clone(), proxmox_probe::seitenstand(&x, jetzt))).collect()
            };
            if melden.unbounded_send(Post { runde: 0, von: 0, was: Nachricht::Seiten(da) }).is_err() {
                return;
            }
        }
    });
    hin
}

#[cfg(test)]
mod tests {
    use super::{Auftrag, Ausgang, Lauf, Nachricht, Post, Quelle, Tat, starten};
    use deskpulse_kern::systeme::Farm;
    use deskpulse_konto::proxmox::Schalten;
    use futures::{StreamExt, channel::mpsc::unbounded, executor::block_on};
    use std::time::Instant;

    fn aufbau() -> (std::sync::mpsc::Sender<Auftrag>, impl FnMut() -> Nachricht) {
        let (melden, mut post) = unbounded();
        let hin = starten(Quelle::Demo, 1, 0, melden);
        (hin, move || block_on(post.next()).map(|p: Post| p.was).unwrap())
    }

    fn farm(naechste: &mut impl FnMut() -> Nachricht) -> Farm {
        loop {
            if let Nachricht::Stand(f) = naechste() {
                return f.unwrap();
            }
        }
    }

    fn bis_ende(naechste: &mut impl FnMut() -> Nachricht) -> (Vec<Lauf>, Option<Farm>) {
        let (mut laeufe, mut stand) = (vec![], None);
        loop {
            match naechste() {
                Nachricht::Stand(f) => stand = f.ok(),
                Nachricht::Lauf(_, l) => {
                    laeufe.push(l.clone());
                    if l.ausgang != Ausgang::Laeuft {
                        return (laeufe, stand);
                    }
                }
                _ => {}
            }
        }
    }

    #[test]
    fn fertig_erst_wenn_es_so_ist() {
        let (hin, mut naechste) = aufbau();
        hin.send(Auftrag::Stand).unwrap();
        let m = farm(&mut naechste).gaeste.into_iter().find(|m| m.name == "wiki").unwrap();
        let seit = Instant::now();
        hin.send(Auftrag::Tun(m.clone(), Tat::Schalten(Schalten::Ausschalten))).unwrap();
        let (l, stand) = bis_ende(&mut naechste);
        assert!(seit.elapsed().as_millis() >= 1500 && l.len() > 2);
        assert_eq!((l.last().unwrap().text.as_str(), l.last().unwrap().ausgang), ("Ist aus", Ausgang::Fertig));
        // Der neue Stand kommt vor dem „fertig".
        assert!(!stand.unwrap().maschine(&m.id).unwrap().laeuft);
    }

    #[test]
    fn zuruecksetzen_startet_wieder() {
        let (hin, mut naechste) = aufbau();
        hin.send(Auftrag::Stand).unwrap();
        let m = farm(&mut naechste).gaeste.into_iter().find(|m| m.name == "tickets").unwrap();
        hin.send(Auftrag::Tun(m.clone(), Tat::Zurueck("vor-update".into()))).unwrap();
        let (l, stand) = bis_ende(&mut naechste);
        assert!(l.iter().any(|l| l.text == "Zurückgesetzt, startet wieder"));
        assert_eq!(l.last().unwrap().text, "Zurückgesetzt");
        assert!(stand.unwrap().maschine(&m.id).unwrap().laeuft);
    }

    #[test]
    fn unmoegliches_gibt_einen_satz() {
        let (hin, mut naechste) = aufbau();
        hin.send(Auftrag::Stand).unwrap();
        let s = farm(&mut naechste).server.remove(0);
        hin.send(Auftrag::Tun(s.clone(), Tat::Schalten(Schalten::Starten))).unwrap();
        assert_eq!(bis_ende(&mut naechste).0.last().unwrap().ausgang, Ausgang::Fehler);
        hin.send(Auftrag::Tun(s, Tat::Schalten(Schalten::NeuStarten))).unwrap();
        assert_eq!(bis_ende(&mut naechste).0.last().unwrap().ausgang, Ausgang::Angenommen);
    }
}
