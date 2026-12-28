//! Server, Webseiten und Fernzugriff. Links alle Maschinen, rechts die Übersicht oder eine davon.

mod draht;
mod fern;
mod seiten;
mod sitzung;

use crate::einstellungen::haken;
use crate::stil::px;
use crate::{stil::*, system, teile::*};
use deskpulse_kern::{
    datum::{uhr, wochentag},
    sprache::liste,
    systeme::{
        Art as Sorte, Aufgabe, Farm, Maschine, Punkt as Messpunkt, Schnappschuss, Seite, Seitenstand, VOLL, bytes, prozent, seit,
        welle,
    },
    tag,
};
use deskpulse_kern::{t, tf};
use deskpulse_konto::{
    Fehler,
    proxmox::{Rahmen, Rechte, Schalten, Vertrauen, ortszeit},
    proxmox_probe,
    tresor::{self, Dienst},
    zeit,
};
use draht::{Auftrag, Ausgang, Lauf, Nachricht, Post, Quelle, Tat};
use futures::{StreamExt as _, channel::mpsc};
use gpui_kit::{
    base::{
        Button,
        input::{InputEvent, InputState},
    },
    prelude::*,
    *,
};
use std::{
    cell::Cell,
    collections::{HashMap, HashSet},
    rc::Rc,
    sync::mpsc::Sender,
    time::Duration,
};

#[derive(Clone, Copy, PartialEq)]
enum Reiter {
    Server,
    Fern,
    Seiten,
}

const REITER: [(Reiter, &str); 3] =
    [(Reiter::Server, "Server#mehrere"), (Reiter::Fern, "Fernzugriff"), (Reiter::Seiten, "Webseiten")];
const RAHMEN: [(Rahmen, &str); 4] =
    [(Rahmen::Stunde, "Stunde"), (Rahmen::Tag, "Tag"), (Rahmen::Woche, "Woche"), (Rahmen::Monat, "Monat")];

/// Verbindung und Kennung einer Maschine.
type Ort = (usize, String);

struct Verbindung {
    adresse: String,
    draht: Sender<Auftrag>,
    farm: Option<Farm>,
    /// Wann die Zahlen kamen.
    um: String,
    rechte: Rechte,
    fehler: Option<String>,
    /// So oft hintereinander kam keine Antwort.
    aussetzer: u32,
    vertrauen: Option<Vertrauen>,
    /// Von selbst fragt die App nicht weiter, etwa nach einer abgelehnten Anmeldung.
    halt: bool,
}

impl Verbindung {
    fn holen(&self, a: Auftrag) {
        // Schlägt nur fehl, wenn die App gerade zugeht.
        let _ = self.draht.send(a);
    }
}

/// Was in der Karte gerade gefragt wird.
#[derive(Clone, PartialEq)]
enum Frage {
    Schalten(Schalten),
    Backup,
    Neu,
    Zurueck(Schnappschuss),
    Loeschen(Schnappschuss),
}

pub struct SystemSeite {
    pub fokus: FocusHandle,
    /// Ohne ist alles erfunden und nichts geht ins Netz.
    echt: bool,
    /// Aus heißt: nicht in der Leiste und keine Verbindung.
    an: bool,
    reiter: Reiter,
    /// Zählt bei jedem Verbinden hoch. Post von früher zählt dann nicht mehr.
    runde: u64,
    verbindungen: Vec<Verbindung>,
    wahl: Option<Ort>,
    rahmen: Rahmen,
    verlauf: HashMap<(Ort, Rahmen), Result<Vec<Messpunkt>, String>>,
    snapshots: HashMap<Ort, Result<Vec<Schnappschuss>, String>>,
    ziele: HashMap<Ort, Vec<String>>,
    laeufe: HashMap<Ort, Lauf>,
    setzt_zurueck: HashSet<Ort>,
    /// Die Zugänge haben sich geändert, während eine Maschine zurückgesetzt wurde. Danach verbindet sie neu.
    neu_danach: bool,
    /// Hier steht, was beim Schließen passiert.
    gewarnt: Option<Ort>,
    frage: Option<Frage>,
    ziel: usize,
    notiz: Entity<InputState>,
    /// Der sichere Knopf einer Rückfrage und der, zu dem es danach zurückgeht.
    abbrechen: FocusHandle,
    davor: FocusHandle,
    /// Unter der Maus: welches Schaubild und der wievielte Punkt.
    zeiger: Option<(usize, usize)>,
    flaechen: Rc<[Cell<Bounds<Pixels>>; 2]>,
    rollen: ScrollHandle,
    /// Eine Rückfrage ging gerade auf und soll ganz zu sehen sein.
    hinrollen: Rc<Cell<bool>>,
    /// Seit dem letzten Nachsehen wurde gezeichnet, die Seite ist also zu sehen.
    gesehen: bool,
    fern: fern::Fern,
    /// Ein Menü ist offen und läge unter dem Bild des anderen PCs.
    pub verdeckt: bool,
    webseiten: seiten::Webseiten,
    melden: mpsc::UnboundedSender<Post>,
    _abos: Vec<Subscription>,
    _hoeren: Task<()>,
    _takt: Task<()>,
}

fn jetzt() -> i64 {
    std::time::UNIX_EPOCH.elapsed().map_or(0, |d| d.as_secs() as i64)
}

/// „Heute, 3:00", „Gestern, 3:00", „Montag 21.12., 3:00"
fn zeitpunkt(sekunden: i64) -> String {
    let z = ortszeit(sekunden, zeit::windows_zone);
    let tag = match zeit::heute(zeit::windows_zone).0 - z.tag.0 {
        0 => t!("Heute").to_string(),
        1 => t!("Gestern").to_string(),
        _ => format!("{} {}", wochentag(z.tag.wochentag()), z.tag.kurz()),
    };
    format!("{tag}, {}", uhr(z.minute))
}

impl SystemSeite {
    /// Für `--ansicht`: 0 Server, 1 Fernzugriff, 2 Webseiten.
    pub fn reiter_waehlen(&mut self, i: usize, cx: &mut Context<Self>) {
        if let Some(r) = REITER.get(i) {
            self.reiter = r.0;
            cx.notify();
        }
    }

    pub fn neu(echt: bool, an: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (melden, mut post) = mpsc::unbounded();
        let hoeren = cx.spawn(async move |this, cx| {
            while let Some(p) = post.next().await {
                if this.update(cx, |this, cx| this.angekommen(p, cx)).is_err() {
                    break;
                }
            }
        });
        let takt = cx.spawn(async move |this, cx| {
            for i in 1u64.. {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                if this.update(cx, |this, cx| this.nachsehen(i, cx)).is_err() {
                    break;
                }
            }
        });
        let notiz = eingabe(t!("Wofür?"), "", t!("Wofür? Zum Beispiel vor dem Update"), window, cx);
        let suche = eingabe(t!("Rechner suchen"), "", t!("Suchen"), window, cx);
        let abos = vec![
            cx.observe_window_activation(window, |this, window, _| {
                if window.is_window_active() {
                    this.fern_wieder_aktiv();
                }
            }),
            cx.subscribe_in(&notiz, window, |this, _, e, window, cx| {
                if matches!(e, InputEvent::PressEnter { .. }) {
                    this.snapshot_anlegen(window, cx);
                }
            }),
            cx.subscribe(&suche, |_, _, e, cx| {
                if matches!(e, InputEvent::Change) {
                    cx.notify();
                }
            }),
        ];
        let mut this = Self {
            fokus: cx.focus_handle().tab_stop(true),
            echt,
            an,
            reiter: Reiter::Server,
            runde: 0,
            verbindungen: vec![],
            wahl: None,
            rahmen: Rahmen::Stunde,
            verlauf: HashMap::new(),
            snapshots: HashMap::new(),
            ziele: HashMap::new(),
            laeufe: HashMap::new(),
            setzt_zurueck: HashSet::new(),
            neu_danach: false,
            gewarnt: None,
            frage: None,
            ziel: 0,
            notiz,
            abbrechen: cx.focus_handle().tab_stop(true),
            davor: cx.focus_handle().tab_stop(true),
            zeiger: None,
            flaechen: Rc::default(),
            rollen: ScrollHandle::new(),
            hinrollen: Rc::default(),
            gesehen: false,
            fern: fern::Fern::neu(echt, suche),
            verdeckt: false,
            webseiten: seiten::Webseiten::neu(echt, melden.clone()),
            melden,
            _abos: abos,
            _hoeren: hoeren,
            _takt: takt,
        };
        if an {
            this.webseiten.pruefen();
            this.verbinden(cx);
        }
        this
    }

    /// Ausgeschaltet fragt die Seite nichts im Netz, und offene Verbindungen zu anderen PCs enden.
    pub fn schalten(&mut self, an: bool, cx: &mut Context<Self>) {
        if self.an == an {
            return;
        }
        self.an = an;
        if an {
            self.webseiten.pruefen();
        } else {
            self.fern.alle_zu();
        }
        self.verbinden(cx);
    }

    /// Die Zugänge haben sich geändert: neu aus dem Tresor lesen und verbinden.
    pub fn verbinden(&mut self, cx: &mut Context<Self>) {
        // Mitten im Zurücksetzen wartet das neue Verbinden, sonst warnte beim Schließen niemand mehr.
        self.neu_danach = self.setzt_gerade_zurueck();
        if self.neu_danach {
            return;
        }
        // Erst jetzt: Post mit alter Runde wird verworfen, auch die vom laufenden Zurücksetzen.
        self.runde += 1;
        let quellen: Vec<(String, Quelle)> = if !self.an {
            vec![]
        } else if self.echt {
            tresor::alle(Dienst::Proxmox).into_iter().map(|z| (z.adresse.clone(), Quelle::Echt(z))).collect()
        } else {
            vec![("nord.example".into(), Quelle::Demo)]
        };
        let quellen = quellen.into_iter().enumerate();
        // Die alten Fäden enden, sobald ihr Sender weg ist.
        self.verbindungen = quellen
            .map(|(i, (adresse, quelle))| {
                let draht = draht::starten(quelle, self.runde, i, self.melden.clone());
                let v = Verbindung {
                    adresse,
                    draht,
                    farm: None,
                    um: String::new(),
                    rechte: Rechte::ALLE,
                    fehler: None,
                    aussetzer: 0,
                    vertrauen: None,
                    halt: false,
                };
                v.holen(Auftrag::Stand);
                v
            })
            .collect();
        self.wahl = None;
        self.frage = None;
        self.verlauf.clear();
        self.snapshots.clear();
        self.ziele.clear();
        self.laeufe.clear();
        cx.notify();
    }

    /// Was gerade jemanden braucht, als kurze Sätze für die Startseite.
    pub fn probleme(&self) -> Vec<String> {
        if !self.an {
            return vec![];
        }
        let mut aus: Vec<String> = vec![];
        for v in &self.verbindungen {
            match &v.vertrauen {
                Some(Vertrauen::Geaendert { .. }) => aus.push(tf!("{}: anderes Zertifikat als bisher", v.adresse)),
                _ if v.fehler.is_some() => aus.push(tf!("{} ist nicht erreichbar", v.adresse)),
                _ => {}
            }
            if v.fehler.is_none() {
                aus.extend(v.farm.iter().flat_map(Farm::warnungen).map(|(titel, _)| titel));
            }
        }
        aus.extend(self.webseiten.probleme(jetzt()));
        aus
    }

    /// Esc.
    pub fn schliessen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let offen = match self.reiter {
            Reiter::Fern => self.fern.schliessen(),
            Reiter::Seiten => self.webseiten.schliessen(),
            Reiter::Server => match self.frage.take() {
                Some(_) => {
                    self.davor.focus(window, cx);
                    return cx.notify();
                }
                None => self.wahl.take().is_some(),
            },
        };
        if offen {
            self.fokus.focus(window, cx);
        }
        cx.notify();
    }

    fn angekommen(&mut self, p: Post, cx: &mut Context<Self>) {
        if let Nachricht::Seiten(l) = p.was {
            self.webseiten.angekommen(l);
            return cx.notify();
        }
        let Some(v) = self.verbindungen.get_mut(p.von).filter(|_| p.runde == self.runde) else { return };
        let ort = |id: String| (p.von, id);
        match p.was {
            Nachricht::Stand(Ok(farm)) => {
                let erste = v.farm.is_none();
                v.um = uhr(zeit::jetzt(zeit::windows_zone).minute);
                (v.fehler, v.vertrauen, v.halt, v.aussetzer) = (None, None, false, 0);
                if erste {
                    for m in farm.server.iter().filter(|m| m.laeuft) {
                        v.holen(Auftrag::Verlauf(m.clone(), Rahmen::Stunde));
                    }
                }
                let weg = self.wahl.as_ref().is_some_and(|w| w.0 == p.von && farm.maschine(&w.1).is_none());
                v.farm = Some(farm);
                if weg {
                    (self.wahl, self.frage) = (None, None);
                }
            }
            Nachricht::Stand(Err(f)) => {
                crate::protokoll::fehler(t!("Systeme"), t!("Stand holen"), &f);
                v.halt = !matches!(f, Fehler::Netz(_) | Fehler::Antwort(_) | Fehler::Abgelehnt(..));
                v.aussetzer += 1;
                // Ein einzelner Aussetzer ist noch keine Meldung wert, solange Zahlen dastehen.
                if v.halt || v.farm.is_none() || v.aussetzer > 1 {
                    v.fehler = Some(f.text());
                }
            }
            Nachricht::Vertrauen(n) => {
                v.halt = true;
                v.fehler = None;
                v.vertrauen = Some(n);
            }
            Nachricht::Rechte(r) => v.rechte = r,
            Nachricht::Verlauf(id, rahmen, erg) => {
                let neu = erg.map_err(|f| f.text());
                let platz = self.verlauf.entry((ort(id), rahmen)).or_insert(Ok(vec![]));
                // Ein Aussetzer löscht nicht, was schon da ist.
                if neu.is_ok() || platz.as_ref().is_ok_and(Vec::is_empty) || platz.is_err() {
                    *platz = neu;
                }
            }
            Nachricht::Snapshots(id, erg) => {
                self.snapshots.insert(ort(id), erg.map_err(|f| f.text()));
            }
            Nachricht::Ziele(server, erg) => {
                self.ziele.insert(ort(server), erg.unwrap_or_default());
            }
            Nachricht::Lauf(id, l) => {
                if l.ausgang == Ausgang::Fehler {
                    crate::protokoll::schlug_fehl(t!("Systeme"), t!("Maschine schalten"));
                }
                if l.ausgang == Ausgang::Fertig {
                    let (id, seit) = (ort(id.clone()), l.seit);
                    cx.spawn(async move |this, cx| {
                        cx.background_executor().timer(Duration::from_secs(8)).await;
                        let _ = this.update(cx, |this, cx| {
                            this.laeufe.retain(|k, l| *k != id || l.seit != seit);
                            cx.notify();
                        });
                    })
                    .detach();
                }
                self.laeufe.insert(ort(id), l);
            }
            Nachricht::Seiten(_) => {}
        }
        if self.neu_danach && !self.setzt_gerade_zurueck() {
            self.verbinden(cx);
        }
        cx.notify();
    }

    /// Jede Sekunde. Fragt oft, solange jemand hinsieht, sonst einmal je Minute.
    fn nachsehen(&mut self, sekunde: u64, cx: &mut Context<Self>) {
        if self.laeufe.values().any(|l| l.ausgang == Ausgang::Laeuft) {
            cx.notify();
        }
        if self.an && sekunde.is_multiple_of(60) {
            self.webseiten.pruefen();
        }
        if !(sekunde.is_multiple_of(60) || sekunde.is_multiple_of(10) && self.gesehen) {
            return;
        }
        for (i, v) in self.verbindungen.iter().enumerate().filter(|(_, v)| !v.halt) {
            v.holen(Auftrag::Stand);
            let Some(farm) = v.farm.as_ref().filter(|_| self.gesehen) else { continue };
            if sekunde.is_multiple_of(60) {
                for m in farm.server.iter().filter(|m| m.laeuft) {
                    v.holen(Auftrag::Verlauf(m.clone(), Rahmen::Stunde));
                }
            }
            if let Some(m) = self.wahl.as_ref().filter(|w| w.0 == i).and_then(|w| farm.maschine(&w.1))
                && sekunde.is_multiple_of(30)
            {
                v.holen(Auftrag::Verlauf(m.clone(), self.rahmen));
            }
        }
        self.gesehen = false;
    }

    fn waehlen(&mut self, wahl: Option<Ort>, cx: &mut Context<Self>) {
        (self.frage, self.zeiger) = (None, None);
        self.rollen.set_offset(Point::default());
        self.wahl = wahl;
        if let Some((v, m)) = self.gewaehlt() {
            v.holen(Auftrag::Verlauf(m.clone(), self.rahmen));
            if m.art != Sorte::Server {
                v.holen(Auftrag::Snapshots(m.clone()));
                v.holen(Auftrag::Ziele(m.server.clone()));
            }
        }
        cx.notify();
    }

    fn gewaehlt(&self) -> Option<(&Verbindung, &Maschine)> {
        let (i, id) = self.wahl.as_ref()?;
        let v = self.verbindungen.get(*i)?;
        Some((v, v.farm.as_ref()?.maschine(id)?))
    }

    /// Eine Maschine, die gerade zurückgesetzt wird, startet nur wieder, solange die App offen ist.
    pub fn setzt_gerade_zurueck(&self) -> bool {
        self.setzt_zurueck.iter().any(|o| self.beschaeftigt(o))
    }

    pub fn vor_dem_schliessen(&mut self, cx: &mut Context<Self>) {
        let Some(ort) = self.setzt_zurueck.iter().find(|o| self.beschaeftigt(o)).cloned() else { return };
        self.gewarnt = Some(ort.clone());
        (self.reiter, self.wahl) = (Reiter::Server, Some(ort));
        cx.notify();
    }

    fn beschaeftigt(&self, ort: &Ort) -> bool {
        self.laeufe.get(ort).is_some_and(|l| l.ausgang == Ausgang::Laeuft)
    }

    fn fragen(&mut self, f: Frage, window: &mut Window, cx: &mut Context<Self>) {
        self.ziel = 0;
        if f == Frage::Backup
            && let Some((v, m)) = self.gewaehlt()
        {
            // Vielleicht läuft sie inzwischen auf einem anderen Server.
            v.holen(Auftrag::Ziele(m.server.clone()));
        }
        if f == Frage::Neu {
            self.notiz.update(cx, |n, cx| {
                n.set_value("", window, cx);
                n.focus(window, cx);
            });
        } else {
            // Der sichere Knopf bekommt den Fokus, nicht der riskante.
            self.abbrechen.focus(window, cx);
        }
        self.hinrollen.set(true);
        self.frage = Some(f);
        cx.notify();
    }

    fn tun(&mut self, tat: Tat, window: &mut Window, cx: &mut Context<Self>) {
        self.frage = None;
        // Oben steht, wie es läuft.
        self.rollen.set_offset(Point::default());
        self.davor.focus(window, cx);
        let Some(ort) = self.wahl.clone().filter(|o| !self.beschaeftigt(o)) else { return };
        let mut zurueck = false;
        if let Some((v, m)) = self.gewaehlt() {
            crate::protokoll::notiz("Systeme", "Maschine schalten");
            zurueck = matches!(tat, Tat::Zurueck(_));
            v.holen(Auftrag::Tun(m.clone(), tat));
        }
        // Bis die erste Antwort kommt, sind die Knöpfe schon zu.
        let l =
            Lauf { text: t!("Wird gesendet").into(), ausgang: Ausgang::Laeuft, anteil: None, seit: std::time::Instant::now() };
        if zurueck {
            self.setzt_zurueck.insert(ort.clone());
        } else {
            self.setzt_zurueck.remove(&ort);
        }
        self.laeufe.insert(ort, l);
        cx.notify();
    }

    /// Was der virtuelle Nutzer hier gezielt tut. Nur bei erfundenen Maschinen.
    pub fn griff(&mut self, n: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.echt {
            return;
        }
        let ziel = self.wahl.clone().filter(|_| !n.is_multiple_of(5));
        let Some(ort) = ziel.filter(|_| self.gewaehlt().is_some()) else {
            let alle: Vec<Ort> = self
                .verbindungen
                .iter()
                .enumerate()
                .filter_map(|(i, v)| Some((i, v.farm.as_ref()?)))
                .flat_map(|(i, f)| f.server.iter().chain(&f.gaeste).map(move |m| (i, m.id.clone())))
                .collect();
            return self.waehlen(alle.get(n % alle.len().max(1)).cloned(), cx);
        };
        if self.beschaeftigt(&ort) {
            return;
        }
        let tat = match self.frage.clone() {
            Some(Frage::Schalten(was)) => Tat::Schalten(was),
            Some(Frage::Zurueck(x)) => Tat::Zurueck(x.name),
            Some(Frage::Loeschen(x)) => Tat::Loeschen(x.name),
            Some(Frage::Neu) => Tat::Snapshot("vor dem Update".into()),
            Some(Frage::Backup) => {
                self.frage = None;
                return cx.notify();
            }
            None => {
                let snapshot = self.snapshots.get(&ort).and_then(|l| l.as_ref().ok()?.first().cloned());
                let laeuft = self.gewaehlt().is_some_and(|(_, m)| m.laeuft);
                let server = self.gewaehlt().is_some_and(|(_, m)| m.art == Sorte::Server);
                let frage = match (n / 5 % 7, snapshot) {
                    (0, Some(x)) if !server => Frage::Zurueck(x),
                    (1, Some(x)) if !server => Frage::Loeschen(x),
                    (2, _) if !server => Frage::Neu,
                    (3, _) if !server => Frage::Backup,
                    (4, _) if laeuft => Frage::Schalten(Schalten::Herunterfahren),
                    (_, _) if laeuft => Frage::Schalten(Schalten::NeuStarten),
                    _ if !server => return self.tun(Tat::Schalten(Schalten::Starten), window, cx),
                    _ => return,
                };
                return self.fragen(frage, window, cx);
            }
        };
        self.tun(tat, window, cx);
    }

    fn snapshot_anlegen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.frage == Some(Frage::Neu) {
            let text = self.notiz.read(cx).value().trim().to_string();
            self.tun(Tat::Snapshot(text), window, cx);
        }
    }

    /// Eine Auswahl aus wenigen, nebeneinander.
    fn auswahl<T: Copy + PartialEq + 'static>(
        &self,
        id: &'static str,
        name: &'static str,
        werte: &[(T, &'static str)],
        an: T,
        tun: fn(&mut Self, T, &mut Window, &mut Context<Self>),
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let s = Stil::von(cx);
        div()
            .id(id)
            .role(Role::RadioGroup)
            .aria_label(name)
            .flex()
            .flex_none()
            .p(px(3.))
            .rounded_full()
            .map(|d| if s.kontrast { d.border_1().border_color(s.ink) } else { d.bg(s.hauch(0.12)) })
            .children(werte.iter().enumerate().map(|(i, &(wert, text))| {
                let an = wert == an;
                Button::new((id, i))
                    .accessibility_label(text)
                    .role(Role::RadioButton)
                    .aria_toggled(if an { Toggled::True } else { Toggled::False })
                    .h(px(30.))
                    .px(px(13.))
                    .flex()
                    .items_center()
                    .rounded_full()
                    .schrift(Schrift { staerke: if an { 600. } else { 400. }, ..SCHRIFT_SECONDARY })
                    .text_color(if an && s.kontrast { s.on_solid } else { s.ink })
                    .when(an, |b| b.bg(if s.kontrast { s.solid } else { s.hauch(0.32) }))
                    .when(!an, |b| b.drueber(s, move |b| b.bg(s.hauch(0.16))))
                    .focus_visible(move |b| ring(b, s.ground, s.accent))
                    .child(text)
                    .on_click(cx.listener(move |this, _, window, cx| tun(this, wert, window, cx)))
            }))
    }

    // MARK: Liste

    fn liste(&self, breit: bool, s: Stil, cx: &mut Context<Self>) -> Div {
        let mehrere = self.verbindungen.len() > 1;
        let uebersicht = self.wahl.is_none();
        div()
            .flex()
            .flex_col()
            .gap(px(2.))
            .when(breit, |d| {
                d.child(
                    self.zeile("uebersicht".into(), t!("Übersicht, alle Server").into(), uebersicht, 0, s)
                        .child(div().flex_1().schrift(SCHRIFT_HEADLINE).child(t!("Übersicht")))
                        .on_click(cx.listener(|this, _, _, cx| this.waehlen(None, cx))),
                )
            })
            .children(self.verbindungen.iter().enumerate().flat_map(|(i, v)| {
                let mut aus: Vec<AnyElement> = vec![];
                if mehrere {
                    let t = satz(("verbindung", i), v.adresse.clone(), SCHRIFT_SMALL, s.soft);
                    aus.push(t.px(px(ABSTAND_M)).pt(px(ABSTAND_L)).into_any_element());
                }
                let Some(farm) = &v.farm else { return aus };
                for m in &farm.server {
                    aus.push(self.maschinenzeile(i, m, 0, s, cx));
                    aus.extend(farm.gaeste.iter().filter(|g| g.server == m.server).map(|g| self.maschinenzeile(i, g, 1, s, cx)));
                }
                let da: HashSet<&str> = farm.server.iter().map(|m| m.server.as_str()).collect();
                aus.extend(farm.gaeste.iter().filter(|g| !da.contains(&*g.server)).map(|g| self.maschinenzeile(i, g, 0, s, cx)));
                aus
            }))
    }

    fn zeile(&self, id: ElementId, name: SharedString, an: bool, tiefe: usize, s: Stil) -> Button {
        let farbe = if an && s.kontrast { s.on_solid } else { s.ink };
        Button::new(id)
            .accessibility_label(name)
            .aria_selected(an)
            .flex()
            .flex_none()
            .items_center()
            .justify_start()
            .gap(px(ABSTAND_M))
            .min_h(px(46.))
            .py(px(5.))
            .pl(px(ABSTAND_M + 14. * tiefe as f32))
            .pr(px(ABSTAND_M))
            .rounded(px(ECKE_FIELD))
            .text_color(farbe)
            .when(an, |b| b.bg(if s.kontrast { s.solid } else { s.hauch(0.16) }))
            .when(!an, |b| b.drueber(s, move |b| b.bg(s.hauch(0.10))))
            .focus_visible(move |b| ring(b, s.ground, s.accent))
    }

    fn maschinenzeile(&self, i: usize, m: &Maschine, tiefe: usize, s: Stil, cx: &mut Context<Self>) -> AnyElement {
        let ort = (i, m.id.clone());
        let an = self.wahl.as_ref() == Some(&ort);
        let lauf = self.laeufe.get(&ort).filter(|l| l.ausgang == Ausgang::Laeuft);
        let unten = lauf.map_or_else(
            || match (m.laeuft, m.art) {
                (false, Sorte::Server) => "Offline".into(),
                (false, _) => tf!("{}, aus", m.sorte()),
                _ => m.sorte(),
            },
            |l| l.text.clone(),
        );
        let werte = tf!("Prozessor {}, Arbeitsspeicher {}", prozent(m.cpu), prozent(m.ram_anteil()));
        let name = format!("{}, {}{}", m.name, unten, if m.laeuft { format!(", {werte}") } else { String::new() });
        let leise = if an && s.kontrast { s.on_solid } else { s.soft };
        let grund = if an && s.kontrast { s.on_solid } else { s.ink };
        let ruft = !m.laeuft && m.art == Sorte::Server;
        self.zeile(ElementId::Name(format!("maschine-{i}-{}", m.id).into()), name.into(), an, tiefe, s)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_left()
                    .child(
                        div()
                            .schrift(if m.art == Sorte::Server { SCHRIFT_HEADLINE } else { SCHRIFT_BODY })
                            .truncate()
                            .child(m.name.clone()),
                    )
                    .child(
                        div()
                            .schrift(SCHRIFT_SMALL)
                            .text_color(if ruft && !an { s.alert } else { leise })
                            .truncate()
                            .child(unten),
                    ),
            )
            .when(m.laeuft, |b| {
                b.child(messer("CPU", m.cpu, false, grund, leise, s)).child(messer("RAM", m.ram_anteil(), true, grund, leise, s))
            })
            .on_click(cx.listener(move |this, _, _, cx| this.waehlen(Some(ort.clone()), cx)))
            .into_any_element()
    }

    // MARK: Übersicht

    /// Hinweise, die über allem stehen: fehlende Zugänge, Zertifikate, Fehler.
    fn hinweise(&self, s: Stil, cx: &mut Context<Self>) -> Vec<AnyElement> {
        if self.verbindungen.is_empty() {
            let t = t!("Verbinde Proxmox in den Einstellungen.");
            let u = t!("Fernzugriff und Webseiten gehen auch ohne.");
            return vec![
                tafel(("ohne", 0), t!("Noch kein Server"), cx)
                    .child(satz("ohne-text", t, SCHRIFT_BODY, s.ink))
                    .child(satz("ohne-rest", u, SCHRIFT_BODY, s.soft))
                    .into_any_element(),
            ];
        }
        let mut aus = vec![];
        for (i, v) in self.verbindungen.iter().enumerate() {
            if let Some(n) = &v.vertrauen {
                aus.push(self.zertifikat(i, &v.adresse, n, s, cx));
            } else if let Some(f) = &v.fehler {
                let stand = if v.farm.is_some() { tf!("Die Zahlen sind von {}.", v.um) } else { String::new() };
                aus.push(
                    tafel(("getrennt", i), tf!("{} antwortet nicht wie erwartet", v.adresse), cx)
                        .child(satz(("grund", i), f.clone(), SCHRIFT_BODY, s.alert))
                        .when(!stand.is_empty(), |d| d.child(satz(("von", i), stand, SCHRIFT_SECONDARY, s.soft)))
                        .child(div().flex().child(knopf(("nochmal", i), t!("Nochmal versuchen"), Art::Ruhig, cx).on_click(
                            cx.listener(move |this, _, _, cx| {
                                if let Some(v) = this.verbindungen.get_mut(i) {
                                    (v.fehler, v.halt) = (None, false);
                                    v.holen(Auftrag::Stand);
                                }
                                cx.notify();
                            }),
                        )))
                        .into_any_element(),
                );
            } else if v.farm.is_none() {
                aus.push(satz(("laedt", i), tf!("Verbinde mit {}.", v.adresse), SCHRIFT_BODY, s.soft).into_any_element());
            }
            for (j, (titel, text)) in v.farm.iter().flat_map(Farm::warnungen).enumerate() {
                aus.push(
                    div()
                        .id(ElementId::Name(format!("warnung-{i}-{j}").into()))
                        .role(Role::Group)
                        .aria_label(format!("{titel}. {text}"))
                        .flex()
                        .items_center()
                        .gap(px(ABSTAND_L))
                        .px(px(ABSTAND_XL))
                        .py(px(ABSTAND_L))
                        .rounded(px(ECKE_ROW))
                        .bg(s.surface)
                        .when(s.kontrast, |d| d.border_1().border_color(s.ink))
                        .child(kleinzeichen("\u{E7BA}", 22.).text_color(s.alert))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(div().schrift(SCHRIFT_HEADLINE).child(titel))
                                .child(div().schrift(SCHRIFT_SECONDARY).text_color(s.soft).child(text)),
                        )
                        .into_any_element(),
                );
            }
        }
        aus
    }

    /// Der Server hat sein Zertifikat selbst ausgestellt oder zeigt plötzlich ein anderes.
    fn zertifikat(&self, i: usize, adresse: &str, v: &Vertrauen, s: Stil, cx: &mut Context<Self>) -> AnyElement {
        let (titel, text, alt, neu, knopftext) = match v {
            Vertrauen::Geaendert { alt, neu } => (
                tf!("Achtung, {adresse} hat sich geändert"; adresse),
                t!(
                    "Er zeigt ein anderes Zertifikat als beim letzten Mal. Hast du dort nichts erneuert, verbinde dich nicht. Dein Zugang wurde nicht gesendet."
                ),
                Some(alt.clone()),
                neu.clone(),
                t!("Trotzdem vertrauen"),
            ),
            Vertrauen::Unbekannt(neu) => (
                tf!("Ist das {adresse}?"; adresse),
                t!(
                    "Windows kennt das Zertifikat nicht, bei Proxmox ist das normal. Vergleiche den Fingerabdruck mit dem in Proxmox unter Knoten, System, Zertifikate. Dein Zugang geht erst danach raus."
                ),
                None,
                neu.clone(),
                t!("Vertrauen"),
            ),
            _ => return div().into_any_element(),
        };
        let riskant = alt.is_some();
        let abdruck = |id: &'static str, name: &'static str, t: String| {
            div()
                .child(div().schrift(SCHRIFT_SMALL).text_color(s.soft).child(name))
                .child(satz((id, i), t.replace(':', " "), SCHRIFT_SECONDARY, s.ink).font_family("Consolas").max_w(px(400.)))
        };
        let ja = neu.clone();
        tafel(("zertifikat", i), titel, cx)
            .child(satz(("zertifikat-text", i), text, SCHRIFT_BODY, s.soft).max_w(px(720.)))
            .children(alt.map(|t| abdruck("abdruck-alt", t!("Bisher"), t)))
            .child(abdruck("abdruck-neu", if riskant { t!("Jetzt") } else { t!("Fingerabdruck") }, neu))
            .child(div().flex().child(
                knopf(("vertrauen", i), knopftext, if riskant { Art::Riskant } else { Art::Voll }, cx).on_click(cx.listener(
                    move |this, _, _, cx| {
                        if let Some(v) = this.verbindungen.get_mut(i) {
                            v.vertrauen = None;
                            v.holen(Auftrag::Vertrauen(ja.clone()));
                        }
                        cx.notify();
                    },
                )),
            ))
            .into_any_element()
    }

    fn uebersicht(&self, breite: f32, breit: bool, s: Stil, cx: &mut Context<Self>) -> Div {
        let farmen: Vec<(usize, &Farm)> =
            self.verbindungen.iter().enumerate().filter_map(|(i, v)| Some((i, v.farm.as_ref()?))).collect();
        let server: Vec<(usize, &Maschine)> = farmen.iter().flat_map(|(i, f)| f.server.iter().map(|m| (*i, m))).collect();
        let speicher: Vec<&Maschine> = farmen.iter().flat_map(|(_, f)| &f.speicher).collect();
        let mut backups: Vec<&Aufgabe> = farmen.iter().flat_map(|(_, f)| f.backups()).collect();
        let mut aufgaben: Vec<&Aufgabe> = farmen.iter().flat_map(|(_, f)| f.aufgaben.iter().filter(|a| !a.backup())).collect();
        for l in [&mut backups, &mut aufgaben] {
            l.sort_by_key(|a| -a.beginn);
        }
        let zwei = breite >= 640.;
        let da = !farmen.is_empty();
        let spalten = ((breite / 300.) as usize).clamp(1, server.len().max(1)) as u16;
        div()
            .flex()
            .flex_col()
            .gap(px(ABSTAND_L))
            .children(self.hinweise(s, cx))
            .when(!server.is_empty(), |d| {
                d.child(
                    div()
                        .grid()
                        .grid_cols(spalten)
                        .gap(px(ABSTAND_M))
                        .children(server.iter().map(|(i, m)| self.serverkarte(*i, m, s, cx))),
                )
            })
            // Neben der Übersicht steht die Liste nur, wenn Platz ist.
            .when(da && !breit, |d| {
                d.child(
                    div()
                        .child(ueberschrift("alle-maschinen", t!("Maschinen"), SCHRIFT_CARD_TITLE, 2).pb(px(ABSTAND_S)))
                        .child(self.liste(breit, s, cx)),
                )
            })
            .when(!speicher.is_empty(), |d| {
                d.child(tafel(("speicher", 0), t!("Speicher"), cx).children(speicher.iter().enumerate().map(|(i, m)| {
                    let name = if server.len() > 1 { tf!("{} auf {}", m.name, m.server) } else { m.name.clone() };
                    let belegt = if m.laeuft {
                        tf!("{} von {}", bytes(m.platte), bytes(m.platte_max))
                    } else {
                        t!("Nicht verfügbar").into()
                    };
                    div()
                        .id(("speicher-zeile", i))
                        .role(Role::ListItem)
                        .aria_label(format!("{name}, {belegt}, {}", prozent(m.platte_anteil())))
                        .flex()
                        .flex_col()
                        .gap(px(ABSTAND_S))
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .gap_x(px(ABSTAND_M))
                                .child(div().flex_1().min_w(px(120.)).schrift(SCHRIFT_HEADLINE).truncate().child(name))
                                .child(div().text_color(s.soft).child(belegt))
                                .child(div().w(px(48.)).text_right().child(prozent(m.platte_anteil()))),
                        )
                        .child(balken(m.platte_anteil(), 8., false, s))
                })))
            })
            .when(da, |d| {
                d.child(
                    div()
                        .flex()
                        .when(!zwei, |d| d.flex_col())
                        .items_start()
                        .gap(px(ABSTAND_L))
                        .child(aufgabenkarte(
                            "backups",
                            t!("Backups"),
                            t!("In den letzten Aufgaben steht kein Backup."),
                            &backups,
                            s,
                            cx,
                        ))
                        .child(aufgabenkarte("aufgaben", t!("Aufgaben"), t!("Gerade nichts."), &aufgaben, s, cx)),
                )
            })
    }

    /// Ein Server mit seiner eigenen Pulslinie: der Prozessor in der letzten Stunde.
    fn serverkarte(&self, i: usize, m: &Maschine, s: Stil, cx: &mut Context<Self>) -> Button {
        let ort = (i, m.id.clone());
        let werte: Vec<f64> = match self.verlauf.get(&(ort.clone(), Rahmen::Stunde)) {
            Some(Ok(v)) if m.laeuft => v.iter().filter_map(|p| p.cpu).collect(),
            _ => vec![],
        };
        let unten = if m.laeuft { tf!("Läuft seit {}", seit(m.laufzeit)) } else { "Offline".into() };
        let name = if m.laeuft {
            let (c, r, p) = (prozent(m.cpu), prozent(m.ram_anteil()), prozent(m.platte_anteil()));
            tf!("{}, {unten}, Prozessor {c}, Arbeitsspeicher {r}, Platte {p}", m.name; unten, c, r, p)
        } else {
            tf!("{}, offline", m.name)
        };
        let farbe = if m.laeuft && m.cpu < VOLL { s.hero_line } else { s.pulse };
        let teil = |name: &'static str, wert: f64| {
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(
                    div()
                        .flex()
                        .justify_between()
                        .schrift(SCHRIFT_SECONDARY)
                        .child(div().text_color(s.hero_soft).child(name))
                        .child(prozent(wert)),
                )
                .child(spur(wert, 6., s.hero_ink.opacity(0.2), if wert >= VOLL { s.pulse } else { s.hero_ink }, s))
        };
        Button::new(ElementId::Name(format!("server-{i}-{}", m.id).into()))
            .accessibility_label(name)
            .flex()
            .flex_col()
            .items_stretch()
            .justify_start()
            .min_w_0()
            .p(px(18.))
            .rounded(px(ECKE_CARD))
            .overflow_hidden()
            .bg(s.hero)
            .text_color(s.hero_ink)
            .when(s.kontrast, |b| b.border_1().border_color(s.ink))
            .when(!s.kontrast, |b| b.drueber(s, move |b| b.bg(s.hero.blend(s.hero_ink.opacity(0.06)))))
            .focus_visible(move |b| ring(b, s.ground, s.accent))
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .justify_between()
                    .gap(px(ABSTAND_M))
                    .child(div().min_w_0().truncate().schrift(SCHRIFT_CARD_TITLE).child(m.name.clone()))
                    .when(m.laeuft, |d| d.child(div().flex_none().schrift(SCHRIFT_SECTION).child(prozent(m.cpu)))),
            )
            .child(
                div()
                    .flex()
                    .justify_between()
                    .gap(px(ABSTAND_M))
                    .schrift(SCHRIFT_SECONDARY)
                    .text_color(s.hero_soft)
                    .child(div().min_w_0().truncate().child(unten))
                    .when(m.laeuft, |d| d.child(div().flex_none().child(t!("Prozessor")))),
            )
            .child(div().h(px(48.)).my(px(ABSTAND_M)).mx(px(-18.)).child(pulslinie(werte, farbe)))
            .when(m.laeuft, |b| {
                b.child(
                    div()
                        .flex()
                        .gap(px(ABSTAND_L))
                        .child(teil("RAM", m.ram_anteil()))
                        .child(teil(t!("Platte"), m.platte_anteil())),
                )
            })
            .on_click(cx.listener(move |this, _, _, cx| this.waehlen(Some(ort.clone()), cx)))
    }

    // MARK: Eine Maschine

    fn einzeln(
        &self,
        ort: &Ort,
        v: &Verbindung,
        m: &Maschine,
        breite: f32,
        schmal: bool,
        s: Stil,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let leer = vec![];
        let (punkte, fehler) = match self.verlauf.get(&(ort.clone(), self.rahmen)) {
            Some(Ok(p)) => (p, None),
            Some(Err(f)) => (&leer, Some(f.clone())),
            None => (&leer, None),
        };
        let reihe = |f: fn(&Messpunkt) -> Option<f64>| -> Vec<(i64, f64)> {
            punkte.iter().filter_map(|p| Some((p.zeit, f(p)?))).collect()
        };
        let kerne = tf!("{} Kerne", m.kerne as i64);
        let ram = tf!("{} von {}", bytes(m.ram), bytes(m.ram_max));
        div()
            .flex()
            .flex_col()
            .gap(px(ABSTAND_L))
            .when(schmal, |d| {
                d.child(div().flex().child(
                    band_knopf("zurueck", zeichen::LINKS, t!("Alle Systeme"), t!("Esc"), true, cx).on_click(cx.listener(
                        |this, _, window, cx| {
                            this.waehlen(None, cx);
                            this.fokus.focus(window, cx);
                        },
                    )),
                ))
            })
            .child(div().child(ueberschrift("maschine", m.name.clone(), SCHRIFT_SECTION, 2).truncate()).child(satz(
                "maschine-zustand",
                m.zustand(),
                SCHRIFT_BODY,
                s.soft,
            )))
            .child(self.steuern(ort, v, m, s, cx))
            .child(div().flex().child(self.auswahl(
                "rahmen",
                t!("Zeitraum"),
                &liste(&RAHMEN),
                self.rahmen,
                |this, r, _, cx| {
                    (this.rahmen, this.zeiger) = (r, None);
                    if let Some((v, m)) = this.gewaehlt() {
                        v.holen(Auftrag::Verlauf(m.clone(), r));
                    }
                    cx.notify();
                },
                cx,
            )))
            .children(fehler.map(|f| satz("verlauf-fehler", f, SCHRIFT_SECONDARY, s.alert)))
            .child(
                div()
                    .flex()
                    .when(breite < 640., |d| d.flex_col())
                    .gap(px(ABSTAND_L))
                    .child(self.schaubild(0, t!("Prozessor"), m.cpu, kerne, reihe(|p| p.cpu), s, cx))
                    .child(self.schaubild(1, t!("Arbeitsspeicher"), m.ram_anteil(), ram, reihe(|p| p.ram), s, cx)),
            )
            // Bei VMs weiß Proxmox nicht, was auf der Platte belegt ist.
            .when(m.platte > 0. && m.platte_max > 0., |d| {
                let text = tf!("{} von {}", bytes(m.platte), bytes(m.platte_max));
                d.child(
                    tafel(("platte", 0), t!("Festplatte"), cx)
                        .child(satz("platte-text", format!("{text}, {}", prozent(m.platte_anteil())), SCHRIFT_BODY, s.soft))
                        .child(balken(m.platte_anteil(), 10., false, s)),
                )
            })
            .when(m.art != Sorte::Server && (v.rechte.snapshot || v.rechte.zurueck), |d| {
                d.child(self.snapshotkarte(ort, v, s, window, cx))
            })
    }

    fn rueckfrage(
        &self,
        titel: SharedString,
        text: String,
        ja: &'static str,
        tat: Tat,
        s: Stil,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .id("rueckfrage")
            .relative()
            .child(self.ins_bild())
            .role(Role::Group)
            .aria_label(titel.clone())
            .flex()
            .flex_col()
            .gap(px(ABSTAND_M))
            .child(ueberschrift("rueckfrage-titel", titel, SCHRIFT_CARD_TITLE, 3))
            .child(satz("rueckfrage-text", text, SCHRIFT_BODY, s.soft).max_w(px(640.)))
            .child(
                div().flex().flex_wrap().gap(px(10.)).child(self.nein(cx)).child(
                    knopf("ja", ja, Art::Riskant, cx)
                        .on_click(cx.listener(move |this, _, window, cx| this.tun(tat.clone(), window, cx))),
                ),
            )
            .with_animation("aufklappen", FEDER_MORPH.animation(), |d, stand| d.opacity(stand.clamp(0.0, 1.0)))
            .into_any_element()
    }

    /// Unsichtbar in einer Rückfrage: rollt sie ins Bild, wenn sie unter dem Rand aufgeht.
    fn ins_bild(&self) -> impl IntoElement {
        let (rollen, hin) = (self.rollen.clone(), self.hinrollen.clone());
        canvas(
            move |b, window, _| {
                let fehlt = b.bottom() + px(ABSTAND_XL) - rollen.bounds().bottom();
                if hin.replace(false) && fehlt > px(0.) {
                    rollen.set_offset(rollen.offset() - point(px(0.), fehlt));
                    window.request_animation_frame();
                }
            },
            |_, _, _, _| (),
        )
        .absolute()
        .inset_0()
    }

    fn nein(&self, cx: &mut Context<Self>) -> Button {
        knopf("nein", t!("Abbrechen"), Art::Ruhig, cx)
            .track_focus(&self.abbrechen)
            .on_click(cx.listener(|this, _, window, cx| this.schliessen(window, cx)))
    }

    /// Was so ein Schalten für andere bedeutet.
    fn folge(&self, v: &Verbindung, m: &Maschine, was: Schalten) -> String {
        if m.art == Sorte::Server {
            let n = v.farm.as_ref().map_or(0, |f| f.gaeste.iter().filter(|g| g.server == m.server && g.laeuft).count());
            let alle = match n {
                0 => t!("Darauf läuft gerade nichts.").to_string(),
                1 => t!("1 laufende Maschine wird dabei beendet.").into(),
                n => tf!("{n} laufende Maschinen werden dabei beendet."; n),
            };
            return match was {
                Schalten::NeuStarten => tf!("{alle} Bis der Server wieder da ist, dauert es einige Minuten."; alle),
                _ => tf!("{alle} Wieder einschalten kannst du den Server nur vor Ort."; alle),
            };
        }
        match was {
            Schalten::Ausschalten => {
                t!("Das wirkt wie Stecker ziehen. Ungespeichertes geht verloren, im schlimmsten Fall werden Daten beschädigt.")
                    .into()
            }
            _ => t!("Alles, was darauf läuft, ist so lange nicht erreichbar.").into(),
        }
    }

    /// Knöpfe zum Steuern. Was etwas unterbricht, fragt vorher nach.
    fn steuern(&self, ort: &Ort, v: &Verbindung, m: &Maschine, s: Stil, cx: &mut Context<Self>) -> AnyElement {
        let (server, r) = (m.art == Sorte::Server, v.rechte);
        let karte = tafel(("steuern", 0), t!("Steuern"), cx);
        if r.nur_ansehen() {
            let t = t!("Dieser Zugang darf nur ansehen. Zum Steuern braucht das Token in Proxmox mehr Rechte.");
            return karte.child(satz("nur-ansehen", t, SCHRIFT_BODY, s.soft)).into_any_element();
        }
        let zu = self.beschaeftigt(ort);
        let schalten = if server { r.server } else { r.schalten };
        let inhalt = match &self.frage {
            Some(Frage::Schalten(was)) => {
                let name = match was {
                    Schalten::Starten => t!("Starten"),
                    Schalten::Herunterfahren => t!("Herunterfahren"),
                    Schalten::NeuStarten => t!("Neu starten"),
                    Schalten::Ausschalten => t!("Sofort ausschalten"),
                };
                let titel = format!("{} {}?", m.name, name.to_lowercase());
                self.rueckfrage(titel.into(), self.folge(v, m, *was), name, Tat::Schalten(*was), s, cx)
            }
            Some(Frage::Backup) => self.backupwahl(ort.0, m, s, cx),
            _ => {
                let mut knoepfe: Vec<Button> = vec![];
                let mut hat_davor = false;
                let mut dazu = |id: &'static str, text: &'static str, art: Art, f: Option<Frage>| {
                    let b = knopf(id, text, art, cx).disabled(zu).when(zu, |b| b.opacity(0.45));
                    // Hierher kommt der Fokus nach einer Rückfrage zurück. „Starten“ fragt nicht, und Eingabe drückte es sofort.
                    let b = if !hat_davor && f.is_some() { b.track_focus(&self.davor) } else { b };
                    hat_davor |= f.is_some();
                    knoepfe.push(b.on_click(cx.listener(move |this, _, window, cx| match f.clone() {
                        Some(f) => this.fragen(f, window, cx),
                        None => this.tun(Tat::Schalten(Schalten::Starten), window, cx),
                    })));
                };
                if m.laeuft && schalten {
                    dazu("neustart", t!("Neu starten"), Art::Ruhig, Some(Frage::Schalten(Schalten::NeuStarten)));
                    dazu("herunter", t!("Herunterfahren"), Art::Ruhig, Some(Frage::Schalten(Schalten::Herunterfahren)));
                } else if !server && schalten {
                    dazu("starten", t!("Starten"), Art::Voll, None);
                }
                if !server && r.backup {
                    dazu("backup", t!("Backup"), Art::Ruhig, Some(Frage::Backup));
                }
                if !server && m.laeuft && schalten {
                    dazu("ausschalten", t!("Ausschalten"), Art::Ruhig, Some(Frage::Schalten(Schalten::Ausschalten)));
                }
                let reihe = div().flex().flex_wrap().gap(px(10.)).children(knoepfe);
                if hat_davor { reihe.into_any_element() } else { reihe.track_focus(&self.davor).into_any_element() }
            }
        };
        karte
            .child(inhalt)
            .when(server && !m.laeuft, |d| {
                d.child(satz("aus", t!("Der Server ist aus. Einschalten geht nur vor Ort."), SCHRIFT_BODY, s.soft))
            })
            .when(server && m.laeuft && !schalten, |d| {
                d.child(satz("nicht-schalten", t!("Diesen Server darf der Zugang nicht schalten."), SCHRIFT_BODY, s.soft))
            })
            .children(self.laeufe.get(ort).map(|l| laufanzeige(l, s)))
            .when(self.gewarnt.as_ref() == Some(ort) && self.beschaeftigt(ort), |d| {
                let t = t!("Schließt du DeskPulse jetzt, startet die Maschine danach nicht von selbst.");
                d.child(satz("zu-warnung", t, SCHRIFT_BODY, s.alert))
            })
            .into_any_element()
    }

    fn backupwahl(&self, i: usize, m: &Maschine, s: Stil, cx: &mut Context<Self>) -> AnyElement {
        let ziele = self.ziele.get(&(i, m.server.clone()));
        let leer = vec![];
        let liste = ziele.unwrap_or(&leer);
        let wahl = self.ziel.min(liste.len().saturating_sub(1));
        let text = match ziele {
            None => t!("Ich suche die Speicher."),
            Some(l) if l.is_empty() => {
                t!("Auf diesem Server gibt es keinen Speicher für Backups, oder der Zugang sieht ihn nicht.")
            }
            _ => t!("Die Maschine läuft weiter. Ältere Backups bleiben."),
        };
        let ziel = liste.get(wahl).cloned();
        div()
            .flex()
            .flex_col()
            .gap(px(ABSTAND_M))
            .relative()
            .child(self.ins_bild())
            .child(ueberschrift("backup-titel", t!("Wohin mit dem Backup?"), SCHRIFT_CARD_TITLE, 3))
            .child(satz("backup-text", text, SCHRIFT_BODY, s.soft))
            .child(
                div()
                    .id("ziele")
                    .role(Role::RadioGroup)
                    .aria_label(t!("Speicher"))
                    .flex()
                    .flex_wrap()
                    .gap(px(ABSTAND_S))
                    .children(liste.iter().enumerate().map(|(j, z)| {
                        let an = j == wahl;
                        knopf(("ziel", j), z.clone(), if an { Art::Gewaehlt } else { Art::Ruhig }, cx)
                            .role(Role::RadioButton)
                            .aria_toggled(if an { Toggled::True } else { Toggled::False })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.ziel = j;
                                cx.notify();
                            }))
                    })),
            )
            .child(div().flex().flex_wrap().gap(px(10.)).child(self.nein(cx)).children(ziel.map(|z| {
                knopf("sichern", t!("Backup starten"), Art::Voll, cx)
                    .on_click(cx.listener(move |this, _, window, cx| this.tun(Tat::Backup(z.clone()), window, cx)))
            })))
            .with_animation("aufklappen", FEDER_MORPH.animation(), |d, stand| d.opacity(stand.clamp(0.0, 1.0)))
            .into_any_element()
    }

    fn snapshotkarte(&self, ort: &Ort, v: &Verbindung, s: Stil, window: &Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let zu = self.beschaeftigt(ort);
        let r = v.rechte;
        let karte = tafel(("snapshots", 0), "Snapshots", cx);
        let karte = if self.frage == Some(Frage::Neu) {
            karte.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(ABSTAND_M))
                    .relative()
                    .child(self.ins_bild())
                    .child(satz("snapshot-text", t!("Merkt sich den Stand, ohne den Arbeitsspeicher."), SCHRIFT_BODY, s.soft))
                    .child(eingabefeld(&self.notiz, window, cx).bg(s.ground).max_w(px(460.)))
                    .child(
                        div().flex().flex_wrap().gap(px(10.)).child(self.nein(cx)).child(
                            knopf("snapshot-ja", t!("Snapshot erstellen"), Art::Voll, cx)
                                .on_click(cx.listener(|this, _, window, cx| this.snapshot_anlegen(window, cx))),
                        ),
                    ),
            )
        } else if r.snapshot {
            karte.child(
                div().flex().child(
                    knopf("snapshot-neu", t!("Snapshot erstellen"), Art::Ruhig, cx)
                        .disabled(zu)
                        .when(zu, |b| b.opacity(0.45))
                        .on_click(cx.listener(|this, _, window, cx| this.fragen(Frage::Neu, window, cx))),
                ),
            )
        } else {
            karte
        };
        let l = match self.snapshots.get(ort) {
            None => return karte.child(satz("snapshots-laedt", t!("Wird geladen."), SCHRIFT_BODY, s.soft)),
            Some(Err(f)) => return karte.child(satz("snapshots-fehler", f.clone(), SCHRIFT_BODY, s.alert)),
            Some(Ok(l)) => l,
        };
        karte
            .when(l.is_empty(), |d| {
                let t = t!("Noch keiner da. Mit einem Snapshot kannst du später zum heutigen Stand zurück.");
                d.child(satz("snapshots-leer", t, SCHRIFT_BODY, s.soft))
            })
            .children(l.iter().enumerate().map(|(i, x)| {
                let wann = zeitpunkt(x.zeit);
                match &self.frage {
                    Some(Frage::Zurueck(f)) if f == x => {
                        let t = tf!("Alles, was seit dem Stand „{wann}“ dazugekommen ist, geht verloren. Das lässt sich nicht rückgängig machen."; wann);
                        return self.rueckfrage(t!("Zurücksetzen?").into(), t, t!("Zurücksetzen"), Tat::Zurueck(x.name.clone()), s, cx);
                    }
                    Some(Frage::Loeschen(f)) if f == x => {
                        let t = tf!("Danach kannst du nicht mehr zum Stand „{wann}“ zurück. Die Maschine selbst bleibt, wie sie ist."; wann);
                        return self.rueckfrage(t!("Snapshot löschen?").into(), t, t!("Löschen"), Tat::Loeschen(x.name.clone()), s, cx);
                    }
                    _ => {}
                }
                let titel = if x.notiz.is_empty() { x.name.clone() } else { x.notiz.clone() };
                let tun = |id: &'static str, text: &'static str, f: Frage| {
                    knopf((id, i), text, Art::Ruhig, cx)
                        .accessibility_label(format!("{text}: {titel}"))
                        .disabled(zu)
                        .when(zu, |b| b.opacity(0.45))
                        .on_click(cx.listener(move |this, _, window, cx| this.fragen(f.clone(), window, cx)))
                };
                div()
                    .id(("snapshot", i))
                    .role(Role::ListItem)
                    .aria_label(format!("{titel}, {wann}"))
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(ABSTAND_S))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(180.))
                            .child(div().schrift(SCHRIFT_HEADLINE).truncate().child(titel.clone()))
                            .child(div().schrift(SCHRIFT_SECONDARY).text_color(s.soft).child(wann)),
                    )
                    .when(r.zurueck, |d| d.child(tun("zurueck-zu", t!("Zurücksetzen"), Frage::Zurueck(x.clone()))))
                    .when(r.snapshot, |d| d.child(tun("snapshot-weg", t!("Löschen"), Frage::Loeschen(x.clone()))))
                    .into_any_element()
            }))
    }

    /// Ein Verlauf mit Achsen. Unter der Maus stehen Zeit und Wert dieses Punkts.
    #[allow(clippy::too_many_arguments)]
    fn schaubild(
        &self,
        nr: usize,
        name: &'static str,
        wert: f64,
        detail: String,
        werte: Vec<(i64, f64)>,
        s: Stil,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let nah = self.zeiger.filter(|z| z.0 == nr).and_then(|z| Some((z.1, *werte.get(z.1)?)));
        let (rechts, gross) = nah.map_or((detail, prozent(wert)), |(_, (t, w))| (zeitpunkt(t), prozent(w)));
        let hoch = werte.iter().map(|w| w.1).fold(0., f64::max);
        let (von, bis) = (werte.first().map_or(0, |w| w.0), werte.last().map_or(0, |w| w.0));
        let vorlesen = if werte.is_empty() {
            t!("Noch kein Verlauf").to_string()
        } else {
            tf!("Verlauf von {} bis {}, höchstens {}", zeitpunkt(von), zeitpunkt(bis), prozent(hoch))
        };
        let x = move |t: i64| if bis > von { (t - von) as f32 / (bis - von) as f32 } else { 0. };
        let orte: Rc<Vec<f32>> = Rc::new(werte.iter().map(|w| x(w.0)).collect());
        let punkte: Vec<(f32, f32)> = werte.iter().map(|w| (x(w.0), 1. - w.1 as f32)).collect();
        let marke = nah.and_then(|(i, _)| punkte.get(i).copied());
        let (flaechen, wo) = (self.flaechen.clone(), self.flaechen.clone());
        let achse = |t: &'static str| div().schrift(SCHRIFT_SMALL).text_color(s.soft).child(t);
        let leer = punkte.len() < 2;
        tafel((name, nr), name, cx)
            .flex_1()
            .min_w_0()
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .justify_between()
                    .gap(px(ABSTAND_S))
                    .child(satz(("wert", nr), gross, SCHRIFT_SECTION, s.ink))
                    .child(satz(("detail", nr), rechts, SCHRIFT_SECONDARY, s.soft).min_w_0().truncate()),
            )
            .child(
                div()
                    .flex()
                    .gap(px(ABSTAND_S))
                    .h(px(130.))
                    .child(
                        div()
                            .w(px(38.))
                            .flex_none()
                            .flex()
                            .flex_col()
                            .justify_between()
                            .text_right()
                            .children(["100 %", "50 %", "0 %"].map(achse)),
                    )
                    .child(
                        div()
                            .id(("flaeche", nr))
                            .role(Role::Image)
                            .aria_label(vorlesen)
                            .relative()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .py(px(8.))
                            .on_mouse_move(cx.listener(move |this, e: &MouseMoveEvent, _, cx| {
                                let b = wo[nr].get();
                                let anteil = (e.position.x - b.origin.x) / b.size.width.max(px(1.));
                                let i = (0..orte.len())
                                    .min_by(|a, b| (orte[*a] - anteil).abs().total_cmp(&(orte[*b] - anteil).abs()));
                                let neu = i.map(|i| (nr, i));
                                if this.zeiger != neu {
                                    this.zeiger = neu;
                                    cx.notify();
                                }
                            }))
                            .on_hover(cx.listener(move |this, drin: &bool, _, cx| {
                                if !drin && this.zeiger.is_some_and(|z| z.0 == nr) {
                                    this.zeiger = None;
                                    cx.notify();
                                }
                            }))
                            .child(
                                canvas(
                                    move |b, _, _| flaechen[nr].set(b),
                                    move |b, _, window, _| zeichnen(b, &punkte, marke, s, window),
                                )
                                .size_full(),
                            )
                            .when(leer, |d| {
                                d.child(
                                    div()
                                        .absolute()
                                        .inset_0()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .schrift(SCHRIFT_SECONDARY)
                                        .text_color(s.soft)
                                        .child(t!("Noch kein Verlauf")),
                                )
                            }),
                    ),
            )
            .when(!leer, |d| {
                d.child(
                    div()
                        .flex()
                        .justify_between()
                        .pl(px(46.))
                        .schrift(SCHRIFT_SMALL)
                        .text_color(s.soft)
                        .child(zeitpunkt(von))
                        .child(zeitpunkt(bis)),
                )
            })
    }

    fn server(&mut self, breite: f32, s: Stil, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let da = self.verbindungen.iter().any(|v| v.farm.is_some());
        let breit = breite >= 860. && da;
        let rechts = if breit { breite - 340. - ABSTAND_L } else { breite };
        let einzeln =
            self.gewaehlt().zip(self.wahl.as_ref()).map(|((v, m), ort)| self.einzeln(ort, v, m, rechts, !breit, s, window, cx));
        let allein = einzeln.is_some();
        let inhalt = einzeln.unwrap_or_else(|| self.uebersicht(rechts, breit, s, cx));
        let rollen = |id: &'static str| div().id(id).h_full().overflow_y_scroll().pb(px(ABSTAND_PAGE));
        if breit {
            return div()
                .size_full()
                .flex()
                .gap(px(ABSTAND_L))
                .child(
                    rollen("maschinen")
                        .role(Role::Group)
                        .aria_label(t!("Maschinen"))
                        .w(px(340.))
                        .flex_none()
                        .px(px(4.))
                        .pt(px(4.))
                        .child(self.liste(breit, s, cx)),
                )
                .child(
                    rollen(if allein { "maschine-rollen" } else { "uebersicht-rollen" })
                        .track_scroll(&self.rollen)
                        .flex_1()
                        .min_w_0()
                        .px(px(4.))
                        .pt(px(4.))
                        .child(inhalt),
                )
                .into_any_element();
        }
        rollen(if allein { "maschine-rollen" } else { "uebersicht-rollen" })
            .track_scroll(&self.rollen)
            .px(px(4.))
            .pt(px(4.))
            .child(inhalt)
            .into_any_element()
    }
}

/// Eine Karte, deren Name auch mehrmals vorkommen darf.
fn tafel(id: (&'static str, usize), titel: impl Into<SharedString>, cx: &App) -> Stateful<Div> {
    let s = Stil::von(cx);
    let titel = titel.into();
    div()
        .id(id)
        .role(Role::Group)
        .aria_label(titel.clone())
        .flex()
        .flex_col()
        .gap(px(ABSTAND_M))
        .p(px(ABSTAND_XL))
        .rounded(px(ECKE_CARD))
        .bg(s.surface)
        .when(s.kontrast, |d| d.border_1().border_color(s.ink))
        .child(ueberschrift(ElementId::Name(format!("{}-{}-titel", id.0, id.1).into()), titel, SCHRIFT_CARD_TITLE, 2))
}

fn aufgabenkarte(id: &'static str, titel: &'static str, leer: &'static str, l: &[&Aufgabe], s: Stil, cx: &App) -> Stateful<Div> {
    tafel((id, 0), titel, cx)
        .flex_1()
        .min_w_0()
        .w_full()
        .when(l.is_empty(), |d| d.child(satz((id, 1usize), leer, SCHRIFT_BODY, s.soft)))
        .children(l.iter().take(6).enumerate().map(|(i, a)| {
            let (z, farbe) = match (a.laeuft(), a.gut()) {
                (true, _) => ("\u{E895}", s.accent),
                (_, true) => ("\u{E73E}", s.good),
                _ => ("\u{E711}", s.alert),
            };
            let (name, wann) = (format!("{}, {}", a.name(), a.server), zeitpunkt(a.beginn));
            div()
                .id(ElementId::Name(format!("{id}-{i}").into()))
                .role(Role::ListItem)
                .aria_label(format!("{name}, {wann}, {}", a.ergebnis()))
                .flex()
                .items_center()
                .gap(px(ABSTAND_M))
                .child(kleinzeichen(z, 16.).text_color(farbe))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(div().truncate().child(name))
                        .child(div().schrift(SCHRIFT_SECONDARY).text_color(s.soft).truncate().child(wann)),
                )
                .child(
                    div()
                        .max_w(relative(0.5))
                        .schrift(SCHRIFT_SECONDARY)
                        .text_right()
                        .text_color(if a.gut() { s.soft } else { s.alert })
                        .child(a.ergebnis()),
                )
        }))
}

/// Der Stand einer Aktion. Eine Linie gibt es nur, wenn der Server sagt, wie weit er ist.
fn laufanzeige(l: &Lauf, s: Stil) -> Stateful<Div> {
    let laeuft = l.ausgang == Ausgang::Laeuft;
    let (z, farbe) = match l.ausgang {
        Ausgang::Laeuft => ("\u{E895}", s.soft),
        Ausgang::Angenommen => ("\u{E946}", s.soft),
        Ausgang::Fertig => ("\u{E73E}", s.good),
        Ausgang::Fehler => ("\u{E711}", s.alert),
    };
    let zeit = if laeuft { tf!(", seit {}", tag::dauer(l.seit.elapsed())) } else { String::new() };
    let anteil = l.anteil.filter(|_| laeuft);
    let text = anteil.map_or(l.text.clone(), |a| format!("{}, {}", l.text, prozent(a.into())));
    div()
        .id("lauf")
        .role(Role::Status)
        .aria_label(text.clone())
        .flex()
        .flex_col()
        .gap(px(ABSTAND_S))
        .children(anteil.map(|a| {
            div()
                .id("lauf-linie")
                .role(Role::ProgressIndicator)
                .aria_label(t!("Fortschritt"))
                .aria_numeric_value((a * 100.).round() as f64)
                .aria_min_numeric_value(0.)
                .aria_max_numeric_value(100.)
                .max_w(px(360.))
                .flex()
                .child(fortschritt(a, s.accent.opacity(0.28), s.pulse))
        }))
        .child(
            div().flex().items_center().gap(px(ABSTAND_S)).child(kleinzeichen(z, 16.).text_color(farbe)).child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_color(if l.ausgang == Ausgang::Fehler { s.alert } else { s.ink })
                    .child(format!("{text}{zeit}")),
            ),
        )
}

fn spur(anteil: f64, hoch: f32, grund: Hsla, farbe: Hsla, s: Stil) -> Div {
    let grund = if s.kontrast { transparent_black() } else { grund };
    div()
        .w_full()
        .h(px(hoch))
        .rounded_full()
        .bg(grund)
        .when(s.kontrast, |d| d.border_1().border_color(farbe))
        .child(div().h_full().rounded_full().bg(farbe).w(relative(anteil.clamp(0., 1.) as f32)))
}

fn balken(anteil: f64, hoch: f32, ruhig: bool, s: Stil) -> Div {
    spur(anteil, hoch, s.ink.opacity(0.1), if !ruhig && anteil >= VOLL { s.pulse } else { s.accent }, s)
}

/// Voller Arbeitsspeicher ist bei VMs normal, er dient dort als Zwischenspeicher. Darum `ruhig`.
fn messer(name: &'static str, wert: f64, ruhig: bool, farbe: Hsla, leise: Hsla, s: Stil) -> Div {
    let voll = !ruhig && wert >= VOLL;
    let linie = if s.kontrast {
        farbe
    } else if voll {
        s.pulse
    } else {
        s.accent
    };
    div()
        .w(px(54.))
        .flex_none()
        .flex()
        .flex_col()
        .gap(px(4.))
        .child(
            div()
                .flex()
                .justify_between()
                .schrift(Schrift { groesse: 11., zeile: 14., ..SCHRIFT_SMALL })
                .child(div().text_color(leise).child(name))
                .child(div().text_color(farbe).child(format!("{}", (wert * 100.).round() as i64))),
        )
        .child(spur(wert, 4., s.ink.opacity(0.1), linie, s))
}

fn pulslinie(werte: Vec<f64>, farbe: Hsla) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |b, _, window, _| {
            let punkte = welle(&werte);
            let innen = Bounds::new(b.origin + point(px(0.), px(4.)), size(b.size.width, b.size.height - px(8.)));
            strecke(innen, &punkte, 3.5, farbe, window);
        },
    )
    .size_full()
}

fn auf(b: Bounds<Pixels>, (x, y): (f32, f32)) -> Point<Pixels> {
    b.origin + point(b.size.width * x, b.size.height * y)
}

fn strecke(b: Bounds<Pixels>, punkte: &[(f32, f32)], breite: f32, farbe: Hsla, window: &mut Window) {
    let mut pfad = PathBuilder::stroke(px(0.)).with_style(PathStyle::Stroke(StrokeOptions {
        line_width: breite,
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        ..Default::default()
    }));
    for (i, p) in punkte.iter().enumerate() {
        if i == 0 { pfad.move_to(auf(b, *p)) } else { pfad.line_to(auf(b, *p)) }
    }
    if let Ok(p) = pfad.build() {
        window.paint_path(p, farbe);
    }
}

fn zeichnen(b: Bounds<Pixels>, punkte: &[(f32, f32)], marke: Option<(f32, f32)>, s: Stil, window: &mut Window) {
    let strich = |y: f32| Bounds::new(auf(b, (0., y)), size(b.size.width, px(1.)));
    for y in [0., 0.5, 1.] {
        window.paint_quad(fill(strich(y), s.hairline));
    }
    let (Some(erster), Some(letzter), true) = (punkte.first(), punkte.last(), punkte.len() > 1) else { return };
    if !s.kontrast {
        let mut pfad = PathBuilder::fill();
        pfad.move_to(auf(b, (erster.0, 1.)));
        for p in punkte {
            pfad.line_to(auf(b, *p));
        }
        pfad.line_to(auf(b, (letzter.0, 1.)));
        pfad.close();
        if let Ok(p) = pfad.build() {
            window.paint_path(p, s.accent.opacity(0.16));
        }
    }
    strecke(b, punkte, 2.5, s.accent, window);
    if let Some(m) = marke {
        window.paint_quad(fill(Bounds::new(auf(b, (m.0, 0.)), size(px(1.), b.size.height)), s.soft));
        let r = px(5.);
        window.paint_quad(fill(Bounds::new(auf(b, m) - point(r, r), size(r * 2., r * 2.)), s.accent).corner_radii(r));
    }
}

impl Render for SystemSeite {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.gesehen = true;
        let s = Stil::von(cx);
        let fenster = masse(window.viewport_size().width);
        let rand = if fenster < 760. { ABSTAND_L } else { ABSTAND_PAGE };
        let breite = fenster - if fenster < 760. { 64. } else { 96. } - 2. * rand;
        if self.reiter != Reiter::Fern {
            self.fern_verstecken();
        }
        let inhalt = match self.reiter {
            Reiter::Server => self.server(breite, s, window, cx),
            Reiter::Fern => self.fern_zeigen(breite, s, window, cx),
            Reiter::Seiten => self.seiten_zeigen(breite, s, window, cx),
        };
        let reiter = kopf_reiter(
            "reiter",
            t!("Ansicht"),
            &liste(&REITER),
            self.reiter,
            |this: &mut Self, r, _, cx| {
                this.reiter = r;
                this.rollen.set_offset(Point::default());
                cx.notify();
            },
            cx,
        );
        div()
            .track_focus(&self.fokus)
            .size_full()
            .flex()
            .flex_col()
            .gap(px(ABSTAND_M))
            .child(kopf_titel(t!("Systeme"), "systeme", reiter, s))
            .child(div().flex_1().min_h_0().px(px(rand - 4.)).child(inhalt))
    }
}
