//! Tickets aus Zammad: Ansichten, Liste und rechts das Ticket. Aufgebaut wie die Mails.
//!
//! `ticket` zeichnet das offene Ticket, `schreiben` die Antwort und das neue Ticket.

mod schreiben;
mod ticket;

use crate::stil::px;
use crate::{
    stil::*,
    teile::*,
    ticketdatei,
    ticketdraht::{Auftrag, Draht, Nachricht, Start, Tat, Zahlen},
};
use deskpulse_kern::{t, tf};
use deskpulse_konto::{
    zammad::{self, Aenderung, Datei, Folge, Lage, Sicht, Ticket, Tisch, Weg},
    zeit::{self, Zeit},
};
use futures::StreamExt as _;
use gpui_kit::{
    base::{
        Button, Scrollbar, VirtualListScrollHandle,
        input::{InputAccessibility, InputEvent, InputState},
        v_virtual_list,
    },
    prelude::*,
    *,
};
use schreiben::{Entwurf, Formular, Schreiben, Verworfen, Ziel};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    rc::Rc,
    time::Duration,
};
use ticket::{Blatt, Offen};

const ZEILE: f32 = 84.;
/// Ab dieser Breite passen die Details neben den Verlauf.
const DETAILS_AB: f32 = 1500.;
/// Beim Auffrischen holt die App höchstens so viele Seiten neu, der Rest bleibt stehen.
const FRISCH: usize = 4;
const TAKT: Duration = Duration::from_secs(120);
/// Erst fragen, wenn jemand kurz mit Tippen aufhört.
const TIPPEN: Duration = Duration::from_millis(350);

/// Was man anklicken kann, egal ob über Knopf, Taste oder Menü.
#[derive(Clone, PartialEq)]
enum Machen {
    Oeffnen(u64),
    Tat(u64, Tat),
    /// Wartet das Ticket danach, fragt die App erst, bis wann.
    Status(u64, u64),
    Schreiben(Weg),
    Neu,
    Titel,
    Verknuepfen,
    Zusammen,
    Zeit,
    Verlauf,
    Kunde,
    ImBrowser(u64),
    Kopieren(String),
    Abspalten(String, bool),
    /// Artikel und Datei. Gefährliches wird dabei nur gespeichert.
    DateiOeffnen(u64, Datei),
    DateiSpeichern(u64, Datei),
    Folge(Folge),
    Baustein(usize),
    Danach(Option<u64>),
    Auswaehlen(u64),
    /// Für alle ausgewählten, fragt vorher nach.
    Menge(Tat, SharedString),
    FormGruppe(u64),
    FormPrio(u64),
    FormBesitzer(u64),
}

#[derive(Clone, PartialEq)]
enum Stand {
    Verbindet,
    /// Es ist kein Zugang gespeichert.
    Ohne,
    Da,
    /// Der Grund und ob die App es von selbst wieder versucht.
    Getrennt(SharedString, bool),
}

#[derive(Clone)]
struct Meldung {
    text: SharedString,
    fehler: bool,
    /// Eine Datei, die man im Ordner zeigen kann.
    datei: Option<PathBuf>,
}

pub struct TicketSeite {
    pub fokus: FocusHandle,
    /// Ohne ist alles erfunden und nichts geht ins Netz.
    echt: bool,
    /// Aus heißt: nicht in der Leiste und keine Verbindung.
    an: bool,
    fenster: AnyWindowHandle,
    draht: Draht,
    stand: Stand,
    tisch: Tisch,
    zahlen: Zahlen,
    /// Wo Zammad im Browser liegt.
    seite: Option<String>,

    sicht: Sicht,
    /// Wohin es geht, wenn man die Suche leert.
    davor: Sicht,
    folge: Folge,
    liste: Vec<Ticket>,
    seiten: usize,
    alles: bool,
    laedt: bool,
    listenfehler: Option<SharedString>,
    suche: Entity<InputState>,
    rolle: VirtualListScrollHandle,
    hoehen: Rc<Vec<Size<Pixels>>>,
    /// Die Zeile, auf der die Tastatur steht.
    zeiger: Option<u64>,

    auswahl_an: bool,
    auswahl: Vec<u64>,
    /// Was mit den ausgewählten passieren soll, bis jemand zustimmt.
    mengenfrage: Option<(Tat, SharedString)>,

    offen: Option<Offen>,
    schreiben: Option<Schreiben>,
    formular: Option<Formular>,
    /// Angefangenes bleibt liegen, bis man zum Ticket zurückkommt. Je Weg getrennt, damit aus einer
    /// internen Notiz nie eine Mail wird.
    entwuerfe: HashMap<(u64, Weg), Entwurf>,

    glocken_an: bool,
    ansichten_an: bool,
    /// Dasselbe, wenn die Ansichten statt der Liste da stehen. Dort gehen sie nach der Wahl wieder zu.
    ansichten_kurz: bool,
    details_an: Option<bool>,
    menue: Option<Menue<Machen>>,
    meldung: Option<Meldung>,
    /// Verworfenes, das „Rückgängig“ zurückholt.
    verworfen: Option<Verworfen>,
    /// Ein angefangenes neues Ticket, während jemand woanders nachsieht.
    liegt: Vec<Formular>,
    /// So viele Änderungen sind noch unterwegs.
    laufen: usize,
    _verworfen_weg: Task<()>,
    /// Was gerade hinausgeht. Bis zur Antwort lässt es sich nicht noch einmal schicken.
    unterwegs: HashSet<(u64, Weg)>,
    /// Wohin gerade noch Dateien gelesen werden.
    liest: Vec<Ziel>,
    /// Für die Schalter beim Start: die wievielte Zeile sich öffnen soll und was danach.
    anfangs: Option<(usize, Option<Weg>)>,
    _abo: Subscription,
    _hoeren: Task<()>,
    _takt: Task<()>,
    _tippen: Task<()>,
}

impl MitMenue<Machen> for TicketSeite {
    fn menue(&mut self) -> &mut Option<Menue<Machen>> {
        &mut self.menue
    }
    fn menue_tun(&mut self, tun: Machen, window: &mut Window, cx: &mut Context<Self>) {
        self.machen(tun, window, cx);
    }
}

fn dateiname(p: &std::path::Path) -> String {
    p.file_name().map_or(String::new(), |n| n.to_string_lossy().into_owned())
}

fn jetzt() -> Zeit {
    zeit::jetzt(zeit::windows_zone)
}

/// Ab welcher Stelle der alten Liste beim Auffrischen etwas stehen bleibt. Was oben neu dazukam, hat ebenso viele
/// aus den frischen Seiten nach unten geschoben, die fehlten sonst.
fn rest_ab(alt: &[u64], neu: &[u64], frisch: usize) -> usize {
    let frisch = frisch.min(alt.len());
    let dazu = neu.iter().filter(|i| !alt[..frisch].contains(i)).count();
    frisch - dazu.min(frisch)
}

impl TicketSeite {
    pub fn neu(echt: bool, an: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let suche = cx.new(|cx| {
            let mut s = InputState::new(window, cx).placeholder(t!("Nummer, Kunde oder Wort"));
            s.set_accessibility(InputAccessibility::new(Some(Role::SearchInput)).with_label(Some(t!("Tickets suchen").into())));
            crate::feld::mit_menue(&mut s, cx);
            s
        });
        let abo = cx.subscribe_in(&suche, window, |this, suche, e, window, cx| match e {
            InputEvent::Change => {
                let wort = suche.read(cx).value().trim().to_string();
                this.gesucht(wort, window, cx);
            }
            InputEvent::PressEnter { .. } => this.fokus.focus(window, cx),
            _ => {}
        });
        let takt = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(TAKT).await;
                if this.update(cx, |this, cx| this.nachsehen(cx)).is_err() {
                    break;
                }
            }
        });
        let fenster = window.window_handle();
        let (draht, hoeren) = Self::leitung(echt, an, fenster, cx);
        Self {
            fokus: cx.focus_handle().tab_stop(true),
            echt,
            an,
            fenster,
            draht,
            stand: if an { Stand::Verbindet } else { Stand::Ohne },
            tisch: Tisch::default(),
            zahlen: Zahlen { uebersichten: vec![], glocken: vec![], meine: 0 },
            seite: None,
            sicht: Sicht::Offene,
            davor: Sicht::Offene,
            folge: Folge::Geaendert,
            liste: vec![],
            seiten: 0,
            alles: false,
            laedt: false,
            listenfehler: None,
            suche,
            rolle: VirtualListScrollHandle::new(),
            hoehen: Rc::default(),
            zeiger: None,
            auswahl_an: false,
            auswahl: vec![],
            mengenfrage: None,
            offen: None,
            schreiben: None,
            formular: None,
            entwuerfe: HashMap::new(),
            glocken_an: false,
            ansichten_an: true,
            ansichten_kurz: false,
            details_an: None,
            menue: None,
            meldung: None,
            verworfen: None,
            liegt: vec![],
            laufen: 0,
            _verworfen_weg: Task::ready(()),
            unterwegs: HashSet::new(),
            liest: vec![],
            anfangs: None,
            _abo: abo,
            _hoeren: hoeren,
            _takt: takt,
            _tippen: Task::ready(()),
        }
    }

    fn leitung(echt: bool, an: bool, fenster: AnyWindowHandle, cx: &mut Context<Self>) -> (Draht, Task<()>) {
        let (draht, mut post) = Draht::neu(echt);
        if an {
            draht.holen(Auftrag::Verbinden);
        }
        let hoeren = cx.spawn(async move |this, cx| {
            while let Some(n) = post.next().await {
                let da = fenster.update(cx, |_, window, cx| this.update(cx, |this, cx| this.nachricht(n, window, cx)));
                if !matches!(da, Ok(Ok(()))) {
                    break;
                }
            }
        });
        (draht, hoeren)
    }

    /// Die Zugänge haben sich geändert: neu aus dem Tresor lesen und verbinden.
    pub fn verbinden(&mut self, cx: &mut Context<Self>) {
        if self.echt && self.an {
            self.neu_verbinden(cx);
        }
    }

    /// Ausgeschaltet fragt die Seite nichts im Netz. Angefangenes bleibt.
    pub fn schalten(&mut self, an: bool, cx: &mut Context<Self>) {
        if self.an != an {
            self.an = an;
            self.neu_verbinden(cx);
        }
    }

    fn neu_verbinden(&mut self, cx: &mut Context<Self>) {
        // Eine laufende Anfrage gehört noch zum alten Zugang. Ihre Antwort hört niemand mehr.
        (self.draht, self._hoeren) = Self::leitung(self.echt, self.an, self.fenster, cx);
        self.stand = if self.an { Stand::Verbindet } else { Stand::Ohne };
        self.unterbrochen();
        cx.notify();
    }

    /// Wie viele meiner Tickets offen sind. Nichts, solange es niemand weiß.
    pub fn offene(&self) -> Option<usize> {
        (self.stand == Stand::Da).then_some(self.zahlen.meine)
    }

    /// Öffnet beim Start die wievielte Zeile, sobald die Liste da ist.
    pub fn anfangs(&mut self, zeile: usize, antworten: bool) {
        self.anfangs = Some((zeile, antworten.then_some(Weg::Mail)));
    }

    /// Schaut nach, was sich getan hat.
    fn nachsehen(&mut self, cx: &mut Context<Self>) {
        match self.stand {
            Stand::Da => self.auffrischen(),
            Stand::Getrennt(_, true) => {
                self.draht.holen(Auftrag::Verbinden);
            }
            _ => {}
        }
        // Auch ohne Neues ist alles wieder zwei Minuten älter.
        cx.notify();
    }

    fn auffrischen(&self) {
        let bis = self.seiten.clamp(1, FRISCH);
        self.draht.holen(Auftrag::Liste { sicht: self.sicht.clone(), folge: self.folge, ab: 0, bis });
        self.draht.holen(Auftrag::Zahlen);
        if let Some(o) = &self.offen {
            self.draht.holen(Auftrag::Ticket(o.ticket.id));
        }
    }

    // Vom Server

    fn nachricht(&mut self, n: Nachricht, window: &mut Window, cx: &mut Context<Self>) {
        match n {
            // Wer nur das Token tauscht, behält, was er angefangen hat. Kommt ein anderes Zammad, räumt `verbunden` auf.
            Nachricht::Ohne => self.stand = Stand::Ohne,
            Nachricht::Verbunden(start) => self.verbunden(*start, window, cx),
            Nachricht::Getrennt(grund, wieder) => self.stand = Stand::Getrennt(grund.into(), wieder),
            Nachricht::Zahlen(z) => self.zahlen = z,
            Nachricht::Liste { sicht, folge, ab, bis, erg } => {
                if (&sicht, folge) == (&self.sicht, self.folge) {
                    self.liste_da(ab, bis, erg, window, cx);
                }
            }
            Nachricht::Ticket(id, erg) => self.ticket_da(id, erg, cx),
            Nachricht::Mehr(id, erg) => self.mehr_da(id, erg, window, cx),
            Nachricht::Leute(wort, erg) => self.leute_da(&wort, erg, cx),
            Nachricht::Suchen(wort, erg) => {
                if let Some(Blatt::Suche { wort: w, treffer, .. }) = self.blatt() {
                    if *w == wort {
                        *treffer = Some(erg);
                    }
                }
            }
            Nachricht::VomKunden(id, erg) => {
                if let Some(o) = self.offen.as_mut().filter(|o| o.ticket.kunde_id == id) {
                    if let Some(Blatt::Kunde(l)) = &mut o.blatt {
                        *l = Some(erg);
                    }
                }
            }
            Nachricht::Verlauf(id, erg) => {
                if let Some(o) = self.offen.as_mut().filter(|o| o.ticket.id == id) {
                    if let Some(Blatt::Verlauf(l)) = &mut o.blatt {
                        *l = Some(erg);
                    }
                }
            }
            Nachricht::Datei(name, erg, gewaehlt) => self.datei_da(&name, erg, gewaehlt, cx),
            Nachricht::Getan { ids, tat, offen, fehler } => self.getan(&ids, tat, offen, fehler, window, cx),
            Nachricht::Geschrieben(id, weg, erg) => self.geschrieben(id, weg, erg, window, cx),
            Nachricht::Angelegt(erg) => self.angelegt(erg, window, cx),
            Nachricht::GlockenAus(erg) => match erg {
                Ok(()) => self.zahlen.glocken.iter_mut().for_each(|g| g.gesehen = true),
                Err(f) => self.klagen(f, cx),
            },
        }
        cx.notify();
    }

    fn leeren(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        (self.offen, self.schreiben, self.formular) = (None, None, None);
        (self.auswahl, self.auswahl_an, self.mengenfrage) = (vec![], false, None);
        self.entwuerfe.clear();
        self.unterwegs.clear();
        (self.verworfen, self.liegt, self.laufen) = (None, vec![], 0);
        self.liste.clear();
        self.zeiger = None;
        self.suche.update(cx, |s, cx| s.set_value("", window, cx));
        self.geaendert();
    }

    fn verbunden(&mut self, start: Start, window: &mut Window, cx: &mut Context<Self>) {
        // Ein anderes Zammad: Nichts von vorher gilt noch.
        let fremd = self.seite != start.seite || self.tisch.ich.id != start.tisch.ich.id;
        if fremd {
            self.leeren(window, cx);
        }
        (self.tisch, self.zahlen, self.seite, self.stand) = (start.tisch, start.zahlen, start.seite, Stand::Da);
        if fremd {
            let meine = self.zahlen.uebersichten.iter().find(|u| u.meine);
            self.sicht = meine.map_or(Sicht::Offene, |u| Sicht::Uebersicht(u.link.clone()));
            self.liste_neu(cx);
        } else {
            self.auffrischen();
        }
        if let Some(f) = &mut self.formular {
            f.vorgaben(&self.tisch);
        }
    }

    fn liste_da(
        &mut self,
        ab: usize,
        bis: usize,
        erg: Result<(Vec<Ticket>, bool), String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.laedt = false;
        let (neue, ende) = match erg {
            Ok(x) => x,
            Err(f) => {
                self.listenfehler = Some(f.into());
                return;
            }
        };
        self.listenfehler = None;
        if ab == 0 {
            // Beim Auffrischen bleibt stehen, was weiter unten schon geladen war.
            let rest = if bis < self.seiten && !ende {
                let ids = |l: &[Ticket]| l.iter().map(|t| t.id).collect::<Vec<_>>();
                let ab = rest_ab(&ids(&self.liste), &ids(&neue), bis * zammad::SEITE);
                self.liste.split_off(ab)
            } else {
                vec![]
            };
            if bis >= self.seiten || ende {
                (self.seiten, self.alles) = (bis, ende);
            }
            self.liste = neue;
            self.dazu(rest);
            // Was nicht mehr dasteht, hat vielleicht jemand anderes übernommen. Das ändert niemand aus Versehen mit.
            let vorher = self.auswahl.len();
            self.auswahl.retain(|a| self.liste.iter().any(|t| t.id == *a));
            if self.auswahl.len() < vorher {
                self.mengenfrage = None;
                let text = tf!("{} nicht mehr in der Liste und darum abgewählt.", tickets(vorher - self.auswahl.len()));
                self.sagen(text, cx);
            }
        } else if ab == self.seiten {
            let vorher = self.liste.len();
            self.dazu(neue);
            // Kam nichts Neues, kennt der Server keine Seiten.
            (self.seiten, self.alles) = (bis, ende || self.liste.len() == vorher);
        }
        self.folge.ordnen(&mut self.liste);
        self.geaendert();
        if let Some((zeile, weg)) = self.anfangs.take_if(|_| !self.liste.is_empty()) {
            if let Some(id) = self.liste.get(zeile).map(|t| t.id) {
                self.oeffnen(id, window, cx);
                if let Some(weg) = weg {
                    self.schreiben_beginnen(weg, window, cx);
                }
            }
        }
    }

    fn dazu(&mut self, neue: Vec<Ticket>) {
        for t in neue {
            if !self.liste.iter().any(|a| a.id == t.id) {
                self.liste.push(t);
            }
        }
    }

    fn datei_da(&mut self, name: &str, erg: Result<PathBuf, String>, gewaehlt: bool, cx: &mut Context<Self>) {
        let (text, datei) = match erg {
            Err(f) => return self.klagen(f, cx),
            Ok(p) if gewaehlt => (tf!("„{name}“ ist gespeichert."; name), p),
            // Es zählt, wie sie auf der Platte heißt.
            Ok(p) if ticketdatei::riskant(name) || ticketdatei::riskant(&dateiname(&p)) => {
                (tf!("„{name}“ ist nur gespeichert. Das kann ein Programm sein, darum öffnet DeskPulse es nicht."; name), p)
            }
            Ok(p) => {
                crate::draussen::oeffnen(&p, cx);
                (tf!("„{name}“ wird geöffnet."; name), p)
            }
        };
        self.meldung = Some(Meldung { text: text.into(), fehler: false, datei: Some(datei) });
    }

    fn getan(
        &mut self,
        ids: &[u64],
        tat: Tat,
        nicht: Vec<u64>,
        fehler: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.laufen = self.laufen.saturating_sub(1);
        let gut = ids.len() - nicht.len();
        let viele = ids.len() > 1;
        let offen = self.offen.as_mut().filter(|o| !viele && ids.contains(&o.ticket.id));
        match (&fehler, offen) {
            (Some(f), Some(o)) => {
                o.laeuft.retain(|(t, _)| *t != tat);
                o.fehler = Some(f.clone().into());
                // Was jemand getippt hat, soll nach einem Fehler nicht weg sein.
                let feld = match &tat {
                    Tat::Tag(t, true) => Some((o.tag.clone(), t.clone())),
                    Tat::PunktDazu(t) => Some((o.punkt.clone(), t.clone())),
                    _ => None,
                };
                if let Some((e, t)) = feld.filter(|(e, _)| e.read(cx).value().is_empty()) {
                    e.update(cx, |e, cx| e.set_value(t, window, cx));
                }
            }
            (Some(f), None) if viele => {
                // Nur die übrigen sind wieder ausgewählt, sonst liefe ein Makro bei den fertigen noch einmal.
                if self.auswahl.is_empty() {
                    self.auswahl = nicht.into_iter().filter(|i| self.liste.iter().any(|t| t.id == *i)).collect();
                    self.auswahl_an = !self.auswahl.is_empty();
                }
                self.klagen(tf!("{gut} von {} geändert. {f}", ids.len(); gut, f), cx);
            }
            (Some(f), None) => self.klagen(f.clone(), cx),
            (None, Some(o)) => {
                // Bis der neue Stand da ist, zeigt die Auswahl weiter das Neue.
                for l in o.laeuft.iter_mut().filter(|(t, _)| *t == tat) {
                    l.1 = true;
                }
                self.sagen(t!("Gespeichert."), cx);
            }
            (None, None) => {
                self.sagen(if viele { tf!("{gut} Tickets geändert."; gut) } else { t!("Gespeichert.").into() }, cx);
            }
        }
        if let (Tat::Zusammen(_, ziel), None) = (&tat, &fehler) {
            // Wer inzwischen woanders ist, bleibt dort.
            if self.formular.is_none() && self.offen_id().is_some_and(|i| ids.contains(&i)) {
                self.oeffnen(*ziel, window, cx);
            }
            self.sagen(t!("Zusammengeführt. Alles steht jetzt in dem anderen Ticket."), cx);
        }
        self.auffrischen();
    }

    // Bedienen

    fn sagen(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.meldung = Some(Meldung { text: text.into(), fehler: false, datei: None });
        cx.notify();
    }

    fn klagen(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.meldung = Some(Meldung { text: text.into(), fehler: true, datei: None });
        cx.notify();
    }

    /// Auch nach einer neuen Schriftgröße: Die Liste kennt die Höhen im Voraus.
    pub fn hoehen_setzen(&mut self, cx: &mut Context<Self>) {
        self.geaendert();
        cx.notify();
    }

    fn geaendert(&mut self) {
        self.hoehen = Rc::new(vec![size(px(0.), px(ZEILE)); self.liste.len()]);
    }

    fn liste_neu(&mut self, cx: &mut Context<Self>) {
        self.liste.clear();
        // Ausgewähltes, das niemand mehr sieht, ändert auch niemand.
        (self.auswahl, self.mengenfrage) = (vec![], None);
        (self.seiten, self.alles, self.laedt, self.listenfehler) = (0, false, true, None);
        self.geaendert();
        self.draht.holen(Auftrag::Liste { sicht: self.sicht.clone(), folge: self.folge, ab: 0, bis: 1 });
        self.rolle.scroll_to_item(0, ScrollStrategy::Top);
        cx.notify();
    }

    fn weiter_laden(&mut self) {
        if self.stand == Stand::Da && !self.laedt && !self.alles && self.listenfehler.is_none() && self.seiten > 0 {
            self.laedt = true;
            let ab = self.seiten;
            self.draht.holen(Auftrag::Liste { sicht: self.sicht.clone(), folge: self.folge, ab, bis: ab + 1 });
        }
    }

    fn ansehen(&mut self, sicht: Sicht, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.sicht, Sicht::Suche(_)) {
            self.davor = sicht.clone();
            // Das Leeren der Suche meldet sich selbst und nimmt dann diese Ansicht.
            self.suche.update(cx, |s, cx| s.set_value("", window, cx));
        }
        self.sicht = sicht;
        self.ansichten_kurz = false;
        self.platz_fuer_liste(window, cx);
        self.liste_neu(cx);
    }

    /// Im schmalen Fenster steht ein offenes Ticket anstelle der Liste. Wer sucht, will die Liste sehen.
    fn platz_fuer_liste(&mut self, window: &Window, cx: &mut Context<Self>) {
        if masse(window.viewport_size().width) >= 860. || self.formular.as_ref().is_some_and(Formular::laeuft) {
            return;
        }
        self.formular_weglegen(cx);
        self.entwurf_merken(cx);
        (self.schreiben, self.offen, self.glocken_an) = (None, None, false);
    }

    fn gesucht(&mut self, wort: String, window: &mut Window, cx: &mut Context<Self>) {
        self._tippen = Task::ready(());
        if wort.is_empty() {
            if matches!(self.sicht, Sicht::Suche(_)) {
                self.sicht = self.davor.clone();
                self.liste_neu(cx);
            }
            return;
        }
        if self.sicht == Sicht::Suche(wort.clone()) || self.stand != Stand::Da {
            return;
        }
        self._tippen = cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(TIPPEN).await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.platz_fuer_liste(window, cx);
                if !matches!(this.sicht, Sicht::Suche(_)) {
                    this.davor = this.sicht.clone();
                }
                this.sicht = Sicht::Suche(wort);
                this.ansichten_kurz = false;
                this.liste_neu(cx);
            });
        });
    }

    pub fn etwas_offen(&self) -> bool {
        let angefangen =
            self.schreiben.is_some() || self.formular.is_some() || !self.liegt.is_empty() || !self.entwuerfe.is_empty();
        angefangen || !self.unterwegs.is_empty() || self.laufen > 0
    }

    /// Was beim Schließen verloren ginge.
    pub fn geht_verloren(&self, cx: &App) -> Option<String> {
        let formular = !self.liegt.is_empty() || self.formular.as_ref().is_some_and(|f| f.angefangen(cx));
        let hier = self.schreiben.as_ref().and_then(|x| x.angefangen(cx));
        let nummer = hier.or_else(|| self.entwuerfe.values().next().map(|e| e.nummer.clone()));
        Some(match () {
            () if !self.unterwegs.is_empty() || self.formular.as_ref().is_some_and(Formular::laeuft) => {
                t!("Hier wird gerade noch etwas gesendet.").into()
            }
            () if self.laufen > 0 => t!("Hier werden gerade noch Tickets geändert.").into(),
            () if formular => t!("Das neue Ticket ist noch nicht angelegt.").into(),
            () => tf!("Dein Text in #{} ist noch nicht gesendet.", nummer?),
        })
    }

    /// Sagt es und zeigt, wo es liegt.
    pub fn vor_dem_schliessen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.entwurf_merken(cx);
        let Some(text) = self.geht_verloren(cx) else { return };
        if self.formular.is_none() && self.schreiben.is_none() && self.stand == Stand::Da {
            if !self.liegt.is_empty() {
                self.formular_auf(None, window, cx);
            } else if let Some((ticket, weg)) = self.entwuerfe.keys().next().copied() {
                self.oeffnen(ticket, window, cx);
                self.schreiben_beginnen(weg, window, cx);
            }
        }
        self.klagen(tf!("{text} Schließt du DeskPulse noch einmal, ist es weg."; text), cx);
    }

    pub fn suchen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.suche.update(cx, |s, cx| s.focus(window, cx));
    }

    /// Strg+N und Strg+R, dieselben Kürzel wie bei den Mails.
    pub fn neues(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.machen(Machen::Neu, window, cx);
    }

    pub fn antworten(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.offen.is_some() {
            self.machen(Machen::Schreiben(Weg::Mail), window, cx);
        }
    }

    /// Esc: immer nur das Oberste.
    pub fn schliessen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.menue_zu(window, cx) {
            return;
        }
        cx.notify();
        // Im Suchfeld leert Esc zuerst die Suche.
        if self.suche.focus_handle(cx).is_focused(window) && !self.suche.read(cx).value().is_empty() {
            return self.suche.clone().update(cx, |s, cx| s.set_value("", window, cx));
        }
        if self.mengenfrage.take().is_some() || std::mem::take(&mut self.ansichten_kurz) {
        } else if self.formular.as_mut().is_some_and(Formular::frage_weg) {
            return self.fokus_hier(None, cx).focus(window, cx);
        } else if self.formular.is_some() {
            return self.formular_zu(window, cx);
        } else if self.glocken_an {
            self.glocken_an = false;
        } else if self.schreiben.is_some() {
            return self.schreiben_zu(window, cx);
        } else if self.offen.as_mut().is_some_and(|o| o.blatt.take().is_some()) {
        } else if self.auswahl_an {
            (self.auswahl_an, self.auswahl) = (false, vec![]);
        } else {
            self.offen = None;
        }
        self.fokus.focus(window, cx);
    }

    fn tun(&mut self, id: u64, tat: Tat, cx: &mut Context<Self>) {
        self.meldung = None;
        if let Some(o) = self.offen.as_mut().filter(|o| o.ticket.id == id) {
            (o.fehler, o.ladefehler) = (None, false);
            o.laeuft.push((tat.clone(), false));
        }
        self.laufen += 1;
        self.draht.holen(Auftrag::Tun(vec![id], tat));
        cx.notify();
    }

    fn machen(&mut self, m: Machen, window: &mut Window, cx: &mut Context<Self>) {
        if self.stand != Stand::Da {
            return;
        }
        match m {
            Machen::Oeffnen(id) => self.oeffnen(id, window, cx),
            Machen::Tat(id, tat) => self.tun(id, tat, cx),
            Machen::Status(id, status) => {
                if self.tisch.status.iter().any(|w| w.id == status && w.wartet()) {
                    self.warten_fragen(status, window, cx);
                } else {
                    self.tun(id, Tat::Aendern(Aenderung::Status(status, None)), cx);
                }
            }
            Machen::Schreiben(weg) => self.schreiben_beginnen(weg, window, cx),
            Machen::Neu => self.formular_auf(None, window, cx),
            Machen::Abspalten(text, intern) => self.formular_auf(Some((text, intern)), window, cx),
            Machen::Titel | Machen::Verknuepfen | Machen::Zusammen | Machen::Zeit | Machen::Verlauf | Machen::Kunde => {
                self.blatt_auf(&m, window, cx);
            }
            Machen::ImBrowser(id) => {
                if let Some(s) = &self.seite {
                    crate::draussen::im_browser(&format!("{s}/#ticket/zoom/{id}"), cx);
                }
            }
            Machen::Kopieren(text) => {
                crate::draussen::kopieren(text, cx);
                self.sagen(t!("Kopiert."), cx);
            }
            Machen::DateiOeffnen(artikel, d) => {
                if let Some(o) = &self.offen {
                    self.draht.holen(Auftrag::Datei(o.ticket.id, artikel, d.clone(), None));
                    self.sagen(tf!("„{}“ wird geladen.", d.name), cx);
                }
            }
            Machen::DateiSpeichern(artikel, d) => self.datei_speichern(artikel, d, window, cx),
            Machen::Folge(f) => {
                self.folge = f;
                self.liste_neu(cx);
            }
            Machen::Baustein(i) => self.baustein(i, window, cx),
            Machen::Danach(status) => {
                if let Some(x) = &mut self.schreiben {
                    x.danach = status;
                }
            }
            Machen::Auswaehlen(id) => self.auswaehlen(id),
            Machen::Menge(tat, text) => self.mengenfrage = Some((tat, text)),
            Machen::FormGruppe(id) => self.formular_setzen(|f| f.gruppe = id),
            Machen::FormPrio(id) => self.formular_setzen(|f| f.prio = id),
            Machen::FormBesitzer(id) => self.formular_setzen(|f| f.besitzer = id),
        }
        cx.notify();
    }

    fn datei_speichern(&mut self, artikel: u64, d: Datei, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ticket) = self.offen.as_ref().map(|o| o.ticket.id) else { return };
        let ordner = std::env::var_os("USERPROFILE").map(|p| PathBuf::from(p).join(t!("Downloads"))).unwrap_or_default();
        let wahl = crate::draussen::speicherort(&ordner, &ticketdatei::saubern(&d.name), cx);
        cx.spawn_in(window, async move |this, cx| {
            if let Some(pfad) = wahl.await {
                let _ = this.update_in(cx, |this, _, cx| {
                    this.sagen(tf!("„{}“ wird geladen.", d.name), cx);
                    this.draht.holen(Auftrag::Datei(ticket, artikel, d, Some(pfad)));
                });
            }
        })
        .detach();
    }

    fn auswaehlen(&mut self, id: u64) {
        self.auswahl_an = true;
        self.mengenfrage = None;
        match self.auswahl.iter().position(|a| *a == id) {
            Some(i) => {
                self.auswahl.remove(i);
            }
            None => self.auswahl.push(id),
        }
    }

    /// Umschalt und Klick: alles von der letzten Zeile bis hier.
    fn auswaehlen_bis(&mut self, von: Option<u64>, bis: u64) {
        (self.auswahl_an, self.mengenfrage) = (true, None);
        let stelle = |id: u64| self.liste.iter().position(|t| t.id == id);
        let Some(b) = stelle(bis) else { return };
        let a = von.and_then(stelle).unwrap_or(b);
        for t in &self.liste[a.min(b)..=a.max(b)] {
            if !self.auswahl.contains(&t.id) {
                self.auswahl.push(t.id);
            }
        }
    }

    fn menge_tun(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((tat, _)) = self.mengenfrage.take() {
            // Die Auswahl ist damit verbraucht, ein zweiter Klick macht nichts doppelt.
            let ids = std::mem::take(&mut self.auswahl);
            self.auswahl_an = false;
            self.sagen(tf!("{} werden geändert.", tickets(ids.len())), cx);
            self.laufen += 1;
            self.draht.holen(Auftrag::Tun(ids, tat));
        }
        self.fokus.focus(window, cx);
    }

    fn stelle(&self) -> Option<usize> {
        let z = self.zeiger?;
        self.liste.iter().position(|t| t.id == z)
    }

    fn taste(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let m = e.keystroke.modifiers;
        let key = e.keystroke.key.as_str();
        let stelle = self.stelle();
        if m.shift && key == "f10" || key == "menu" {
            if let Some((i, t)) = stelle.and_then(|i| Some((i, self.liste.get(i)?.id))) {
                let rand = self.rolle.base_handle().bounds();
                let y = self.rolle.base_handle().bounds_for_item(i).map_or(rand.top(), |b| b.top());
                self.zeilenmenue(t, point(rand.left() + px(40.), y.max(rand.top()) + px(40.)), window, cx);
            }
            return cx.stop_propagation();
        }
        if m.control || m.alt || m.platform {
            return;
        }
        let Some(letzte) = self.liste.len().checked_sub(1) else { return };
        let i = stelle.unwrap_or(0);
        let ziel = match key {
            "home" => 0,
            "end" => letzte,
            // Ohne Auswahl geht es beim ersten Ticket los.
            _ if stelle.is_none() && ["down", "up", "enter", "space"].contains(&key) => 0,
            "down" => (i + 1).min(letzte),
            "up" => i.saturating_sub(1),
            "pagedown" => (i + 8).min(letzte),
            "pageup" => i.saturating_sub(8),
            "space" if self.auswahl_an => {
                self.auswaehlen(self.liste[i].id);
                cx.notify();
                return cx.stop_propagation();
            }
            "enter" | "space" => i,
            _ => return,
        };
        let id = self.liste[ziel].id;
        self.zeiger = Some(id);
        self.rolle.scroll_to_item(ziel, ScrollStrategy::Center);
        if !self.auswahl_an || key == "enter" {
            self.oeffnen(id, window, cx);
        }
        cx.stop_propagation();
        cx.notify();
    }

    fn zeilenmenue(&mut self, id: u64, ort: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(t) = self.liste.iter().find(|t| t.id == id) else { return };
        let mut p = vec![Punkt::neu(zeichen::OEFFNEN, t!("Öffnen"), t!("Eingabe"), Machen::Oeffnen(id))];
        let ich = self.tisch.ich.id;
        let status = |name: &str, bis| self.tisch.status_id(name).map(|s| Tat::Aendern(Aenderung::Status(s, bis)));
        if t.besitzer != ich {
            p.push(Punkt::neu(zeichen::PERSON, t!("Übernehmen"), "", Machen::Tat(id, Tat::Aendern(Aenderung::Besitzer(ich)))));
        }
        if t.lage != Lage::Geloest {
            if let Some(tat) = status("closed", None) {
                p.push(Punkt::neu(zeichen::HAKEN, t!("Schließen"), "", Machen::Tat(id, tat)));
            }
            if let Some(tat) = status("pending reminder", Some(zammad::morgen(jetzt()))) {
                p.push(Punkt::neu(zeichen::UHR, t!("Bis morgen 8 Uhr warten"), "", Machen::Tat(id, tat)));
            }
        }
        let an = self.auswahl.contains(&id);
        p.push(Punkt::neu(
            zeichen::AUSWAHL,
            if an { t!("Nicht mehr auswählen") } else { t!("Auswählen") },
            t!("Strg+Klick"),
            Machen::Auswaehlen(id),
        ));
        p.push(Punkt::neu(zeichen::KOPIEREN, t!("Nummer kopieren"), "", Machen::Kopieren(t.schild())));
        if self.seite.is_some() {
            p.push(Punkt::neu(zeichen::NETZ, t!("In Zammad öffnen"), "", Machen::ImBrowser(id)));
        }
        self.menue_auf(ort, p, window, cx);
    }

    // Anzeige

    fn klick(m: Machen, cx: &mut Context<Self>) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static + use<> {
        let ich = cx.entity().downgrade();
        move |_, window, cx| {
            let _ = ich.update(cx, |this, cx| this.machen(m.clone(), window, cx));
        }
    }

    /// Öffnet beim Klick ein Menü, direkt am Knopf.
    fn klick_menue(
        punkte: impl Fn(&Self) -> Vec<Punkt<Machen>> + 'static,
        cx: &mut Context<Self>,
    ) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        let ich = cx.entity().downgrade();
        move |e, window, cx| {
            let _ = ich.update(cx, |this, cx| {
                let p = punkte(this);
                if !p.is_empty() {
                    this.menue_auf(e.position() + point(px(0.), px(4.)), p, window, cx);
                }
            });
        }
    }

    /// Ein Feld mit einer Auswahl dahinter: Name, Wert und Pfeil.
    fn waehler(
        &self,
        id: &'static str,
        name: &'static str,
        wert: impl Into<SharedString>,
        laeuft: bool,
        punkte: impl Fn(&Self) -> Vec<Punkt<Machen>> + 'static,
        cx: &mut Context<Self>,
    ) -> Button {
        let s = Stil::von(cx);
        let wert = wert.into();
        Button::new(id)
            .accessibility_label(format!("{name}: {wert}{}", if laeuft { t!(", wird gespeichert") } else { "" }))
            .flex()
            .flex_none()
            .max_w(px(260.))
            .items_center()
            .gap(px(ABSTAND_S))
            .h(px(36.))
            .px(px(ABSTAND_M))
            .rounded(px(ECKE_FIELD))
            .bg(s.ground)
            .schrift(SCHRIFT_SECONDARY)
            .text_color(s.ink)
            .when(s.kontrast, |b| b.border_1().border_color(s.ink))
            .drueber(s, move |b| b.bg(s.hauch(0.16)))
            .focus_visible(move |b| ring(b, s.surface, s.accent))
            .child(div().flex_none().schrift(SCHRIFT_SMALL).text_color(s.soft).child(name))
            .child(div().min_w_0().truncate().when(laeuft, |d| d.opacity(0.6)).child(wert))
            .child(kleinzeichen(if laeuft { zeichen::UHR } else { zeichen::AUF }, 10.).text_color(s.soft))
            .on_click(Self::klick_menue(punkte, cx))
    }

    fn band(&self, lang: bool, eng: bool, s: Stil, window: &Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let da = self.stand == Stand::Da;
        let offen = da && self.offen.is_some() && self.formular.is_none();
        let ungesehen = self.zahlen.glocken.iter().filter(|g| !g.gesehen).count();
        let schreibt = self.schreiben.is_some() || self.formular.is_some();
        let an = move |b: Button, an: bool| b.when(an && !s.kontrast, |b| b.bg(s.hero_ink.opacity(0.24)));
        div()
            .id("band")
            .role(Role::Toolbar)
            .aria_label("Tickets")
            .flex()
            .flex_none()
            .items_center()
            .gap(px(2.))
            .h(px(52.))
            .px(px(ABSTAND_M))
            .when(da, |d| {
                d.child(kopf_knopf("ansichten-an", zeichen::FILTER, t!("Ansichten"), "", false, cx).on_click(cx.listener(
                    |this, _, window, cx| {
                        let an = if dreispaltig(window) { &mut this.ansichten_an } else { &mut this.ansichten_kurz };
                        *an = !*an;
                        cx.notify();
                    },
                )))
                .child(
                    kopf_knopf("neu", zeichen::NEU, t!("Neues Ticket"), t!("Strg+N"), !eng, cx)
                        // Während man schreibt, ist „Senden“ der wichtigste Knopf.
                        .when(!schreibt, |b| {
                            let (grund, schrift) = if s.kontrast { (s.solid, s.on_solid) } else { (s.hero_ink, s.hero) };
                            b.bg(grund).text_color(schrift).drueber(s, move |b| b.bg(grund.opacity(0.88)))
                        })
                        .on_click(Self::klick(Machen::Neu, cx)),
                )
            })
            .when(offen, |d| {
                d.child(trenner(s).bg(s.hero_line.opacity(0.5)))
                    .child(
                        kopf_knopf("antworten", zeichen::ANTWORT, t!("Antworten"), t!("Strg+R"), lang, cx)
                            .on_click(Self::klick(Machen::Schreiben(Weg::Mail), cx)),
                    )
                    .child(
                        kopf_knopf("notiz", zeichen::SCHLOSS, t!("Interne Notiz"), "", lang, cx)
                            .on_click(Self::klick(Machen::Schreiben(Weg::Intern), cx)),
                    )
                    .child(
                        kopf_knopf("mehr", zeichen::MEHR, t!("Mehr"), "", false, cx)
                            .on_click(Self::klick_menue(Self::mehr_punkte, cx)),
                    )
            })
            .when(da, |d| {
                let name: &'static str = if ungesehen > 0 { t!("Neuigkeiten, es gibt neue") } else { t!("Neuigkeiten") };
                d.child(trenner(s).bg(s.hero_line.opacity(0.5)))
                    .child(an(kopf_knopf("auswahl", zeichen::AUSWAHL, t!("Auswählen"), "", false, cx), self.auswahl_an).on_click(
                        cx.listener(|this, _, _, cx| {
                            this.auswahl_an = !this.auswahl_an;
                            (this.auswahl, this.mengenfrage) = (vec![], None);
                            cx.notify();
                        }),
                    ))
                    .child(
                        an(kopf_knopf("glocken", zeichen::GLOCKE, name, "", false, cx), self.glocken_an)
                            .when(ungesehen > 0, |b| b.child(div().schrift(SCHRIFT_SECONDARY).child(ungesehen.to_string())))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.glocken_an = !this.glocken_an;
                                this.ansichten_kurz = false;
                                cx.notify();
                            })),
                    )
            })
            .child(div().flex_1())
            .when(da, |d| d.child(eingabefeld(&self.suche, window, cx).bg(s.ground).w(px(if eng { 150. } else { 280. }))))
    }

    fn ansichten(&self, s: Stil, cx: &mut Context<Self>) -> Stateful<Div> {
        let mut l = vec![(SharedString::from(t!("Alle offenen")), Sicht::Offene, None)];
        l.extend(
            self.zahlen.uebersichten.iter().map(|u| (u.name.clone().into(), Sicht::Uebersicht(u.link.clone()), Some(u.anzahl))),
        );
        l.push((t!("Gelöste").into(), Sicht::Geloeste, None));
        div()
            .id("ansichten")
            .role(Role::Navigation)
            .aria_label(t!("Ansichten"))
            .h_full()
            .flex()
            .flex_col()
            .gap(px(2.))
            .p(px(ABSTAND_S))
            .rounded(px(ECKE_ROW))
            .bg(s.surface)
            .when(s.kontrast, |d| d.border_1().border_color(s.ink))
            .overflow_y_scroll()
            .children(l.into_iter().enumerate().map(|(i, (name, sicht, anzahl))| {
                let an = self.sicht == sicht;
                let farbe = if an && s.kontrast { s.on_solid } else { s.ink };
                Button::new(("ansicht", i))
                    .accessibility_label(match anzahl {
                        Some(n) => format!("{name}, {}", tickets(n)),
                        None => name.to_string(),
                    })
                    .aria_selected(an)
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(ABSTAND_S))
                    .h(px(36.))
                    .px(px(ABSTAND_M))
                    .rounded(px(ECKE_FIELD))
                    .schrift(Schrift { staerke: if an { 600. } else { 400. }, ..SCHRIFT_SECONDARY })
                    .text_color(farbe)
                    .when(an, |b| b.bg(if s.kontrast { s.solid } else { s.hauch(0.24) }))
                    .when(!an, |b| b.drueber(s, move |b| b.bg(s.hauch(0.12))))
                    .focus_visible(move |b| ring(b, s.surface, s.accent))
                    .child(div().flex_1().min_w_0().truncate().child(name))
                    .children(anzahl.filter(|n| *n > 0).map(|n| {
                        div().flex_none().schrift(SCHRIFT_SMALL).text_color(if an { farbe } else { s.soft }).child(n.to_string())
                    }))
                    .on_click(cx.listener(move |this, _, window, cx| this.ansehen(sicht.clone(), window, cx)))
            }))
    }

    fn sicht_name(&self) -> SharedString {
        match &self.sicht {
            Sicht::Offene => t!("Alle offenen").into(),
            Sicht::Geloeste => t!("Gelöste").into(),
            Sicht::Suche(_) => t!("Treffer").into(),
            Sicht::Uebersicht(l) => {
                self.zahlen.uebersichten.iter().find(|u| u.link == *l).map_or("Tickets".into(), |u| u.name.clone().into())
            }
        }
    }

    fn zeile(&self, i: usize, s: Stil, cx: &mut Context<Self>) -> AnyElement {
        let Some(t) = self.liste.get(i) else { return div().into_any_element() };
        let id = t.id;
        let j = jetzt();
        let gewaehlt = if self.auswahl_an { self.zeiger == Some(id) } else { self.offen_id() == Some(id) };
        let markiert = self.auswahl.contains(&id);
        let umkehr = gewaehlt && s.kontrast;
        let (ink, soft, alert) = if umkehr { (s.on_solid, s.on_solid, s.on_solid) } else { (s.ink, s.soft, s.alert) };
        let alt = t.geaendert.map_or(String::new(), |g| zammad::alter(j, g));
        let (status, wer) = (self.tisch.status_name(t), self.tisch.besitzer(t.besitzer));
        let frist = t.frist.filter(|_| t.lage != Lage::Geloest).map(|f| zammad::frist(j, f));
        let dringend = self.tisch.dringend(t);
        let von = [t.von(), t.schild()].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join(", ");
        let vorlesen = [
            t.titel.clone(),
            von.clone(),
            status.clone(),
            if t.vergeben() { tf!("bei {wer}"; wer) } else { t!("nicht zugewiesen").into() },
            if dringend { tf!("Priorität {}", self.tisch.prio_name(t.prio)) } else { String::new() },
            frist.as_ref().map_or(String::new(), |f| f.0.clone()),
            if alt.is_empty() { String::new() } else { tf!("geändert {alt}"; alt) },
            if markiert { t!("ausgewählt").into() } else { String::new() },
        ];
        let vorlesen = vorlesen.into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join(", ");
        let offen = t.lage != Lage::Geloest;
        div()
            .id(("ticket", id))
            .role(Role::ListBoxOption)
            .aria_label(vorlesen)
            .aria_selected(if self.auswahl_an { markiert } else { gewaehlt })
            .when(gewaehlt, |d| d.aria_active_descendant())
            .h(px(ZEILE))
            .w_full()
            .px(px(ABSTAND_S))
            .py(px(2.))
            .child(
                div()
                    .id("flaeche")
                    .relative()
                    .size_full()
                    .pl(px(62.))
                    .pr(px(ABSTAND_M))
                    .py(px(9.))
                    .rounded(px(ECKE_ROW))
                    .overflow_hidden()
                    .map(|d| match (gewaehlt, s.kontrast) {
                        (true, true) => d.bg(s.solid),
                        (true, false) => d.bg(s.hauch(0.24)),
                        _ => d.drueber(s, |d| d.bg(s.hauch(0.12))),
                    })
                    .child(if self.auswahl_an {
                        kleinzeichen(if markiert { zeichen::KASTEN_AN } else { zeichen::KASTEN }, 20.)
                            .text_color(if markiert && !umkehr { s.accent } else { soft })
                            .absolute()
                            .left(px(22.))
                            .top(px(20.))
                    } else {
                        kreis(if t.kunde.is_empty() { &t.titel } else { &t.kunde }, 36., s).absolute().left(px(14.)).top(px(13.))
                    })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(ABSTAND_S))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .schrift(if offen { SCHRIFT_HEADLINE } else { SCHRIFT_BODY })
                                    .text_color(ink)
                                    .child(t.titel.clone()),
                            )
                            .child(div().flex_none().schrift(SCHRIFT_SMALL).text_color(soft).child(alt)),
                    )
                    .child(div().truncate().schrift(SCHRIFT_SECONDARY).text_color(ink).child(von))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(ABSTAND_S))
                            .schrift(SCHRIFT_SMALL)
                            .text_color(soft)
                            .when(self.entwuerfe.keys().any(|(t, _)| *t == id), |d| {
                                d.child(div().flex_none().text_color(alert).font_weight(FontWeight(600.)).child(t!("Entwurf")))
                            })
                            .child(div().flex_1().min_w_0().truncate().child(if t.vergeben() {
                                format!("{status}, {wer}")
                            } else {
                                tf!("{status}, nicht zugewiesen"; status)
                            }))
                            .children(frist.map(|(text, spaet)| {
                                div()
                                    .flex()
                                    .flex_none()
                                    .items_center()
                                    .gap(px(4.))
                                    .when(spaet, |d| d.text_color(alert).font_weight(FontWeight(600.)))
                                    .child(kleinzeichen(zeichen::UHR, 11.))
                                    .child(text)
                            }))
                            .when(dringend, |d| {
                                d.child(
                                    div()
                                        .flex()
                                        .flex_none()
                                        .items_center()
                                        .gap(px(3.))
                                        .text_color(alert)
                                        .font_weight(FontWeight(600.))
                                        .child(kleinzeichen(zeichen::WICHTIG, 11.))
                                        .child(self.tisch.prio_name(t.prio)),
                                )
                            }),
                    ),
            )
            .on_click(cx.listener(move |this, e: &ClickEvent, window, cx| {
                this.fokus.focus(window, cx);
                let vorher = this.zeiger.replace(id);
                let m = e.modifiers();
                // Wie in Outlook gehört das offene Ticket schon zur Auswahl.
                if (m.control || m.shift) && !this.auswahl_an {
                    this.auswahl =
                        this.offen_id().filter(|o| *o != id && this.liste.iter().any(|t| t.id == *o)).into_iter().collect();
                }
                if m.shift {
                    this.auswaehlen_bis(vorher, id);
                    cx.notify();
                } else if this.auswahl_an || m.control {
                    this.auswaehlen(id);
                    cx.notify();
                } else {
                    this.oeffnen(id, window, cx);
                }
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                    this.fokus.focus(window, cx);
                    this.zeiger = Some(id);
                    if !this.auswahl_an && this.offen_id() != Some(id) {
                        this.oeffnen(id, window, cx);
                    }
                    this.zeilenmenue(id, e.position, window, cx);
                }),
            )
            .into_any_element()
    }

    fn spalte(&self, s: Stil, cx: &mut Context<Self>) -> Div {
        let leer = self.liste.is_empty();
        let text = match (&self.sicht, self.laedt) {
            (Sicht::Suche(_), true) => t!("Wird gesucht."),
            (_, true) => t!("Tickets werden geladen."),
            (Sicht::Suche(_), _) => t!("Nichts gefunden. Versuch ein anderes Wort."),
            _ => t!("Hier wartet gerade nichts."),
        };
        div()
            .flex()
            .flex_col()
            .h_full()
            .child(
                div()
                    .px(px(ABSTAND_L))
                    .py(px(ABSTAND_S))
                    .flex()
                    .items_center()
                    .gap(px(ABSTAND_S))
                    .child(ueberschrift("tickets", self.sicht_name(), SCHRIFT_SECTION, 1).flex_1().min_w_0().truncate())
                    .child(
                        Button::new("folge")
                            .accessibility_label(tf!("Sortieren: {}", self.folge.name()))
                            .flex()
                            .flex_none()
                            .items_center()
                            .gap(px(6.))
                            .h(px(30.))
                            .px(px(10.))
                            .rounded_full()
                            .schrift(SCHRIFT_SMALL)
                            .text_color(s.soft)
                            .drueber(s, move |b| b.bg(s.hauch(0.16)))
                            .focus_visible(move |b| ring(b, s.ground, s.accent))
                            .child(self.folge.name())
                            .child(kleinzeichen(zeichen::AUF, 9.))
                            .on_click(Self::klick_menue(
                                |this| {
                                    Folge::ALLE.map(|f| Punkt::neu(haken(f == this.folge), f.name(), "", Machen::Folge(f))).into()
                                },
                                cx,
                            )),
                    ),
            )
            .children(self.listenfehler.clone().map(|f| {
                div()
                    .px(px(ABSTAND_L))
                    .pb(px(ABSTAND_S))
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap(px(ABSTAND_S))
                    .child(satz("listenfehler", f, SCHRIFT_SECONDARY, s.alert))
                    .child(knopf("liste-nochmal", t!("Nochmal versuchen"), Art::Ruhig, cx).on_click(cx.listener(
                        |this, _, _, cx| {
                            if this.liste.is_empty() {
                                this.liste_neu(cx);
                            } else {
                                this.listenfehler = None;
                                this.auffrischen();
                            }
                        },
                    )))
            }))
            .child(if leer {
                div()
                    .id("leer")
                    .flex_1()
                    .track_focus(&self.fokus)
                    .px(px(ABSTAND_L))
                    .when(self.listenfehler.is_none(), |d| d.child(satz("nichts", text, SCHRIFT_BODY, s.soft)))
                    .into_any_element()
            } else {
                div()
                    .id("liste")
                    .role(Role::ListBox)
                    .aria_label("Tickets")
                    .track_focus(&self.fokus)
                    .on_key_down(cx.listener(Self::taste))
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .mb(px(4.))
                    .rounded(px(ECKE_FIELD))
                    .focus_visible(move |d| ring(d, s.ground, s.accent))
                    .child(
                        v_virtual_list(cx.entity(), "zeilen", self.hoehen.clone(), move |this, bereich, _, cx| {
                            // Kurz vor dem Ende schon das nächste Stück holen.
                            if bereich.end + 15 > this.liste.len() {
                                this.weiter_laden();
                            }
                            bereich.map(|z| this.zeile(z, s, cx)).collect::<Vec<_>>()
                        })
                        .track_scroll(&self.rolle),
                    )
                    .child(div().absolute().inset_0().child(Scrollbar::vertical(&self.rolle)))
                    .into_any_element()
            })
            .when(self.auswahl_an, |d| d.child(self.mengenleiste(s, cx)))
    }

    /// Leiste für mehrere Tickets. Gefragt wird in ihr selbst.
    fn mengenleiste(&self, s: Stil, cx: &mut Context<Self>) -> Div {
        let n = self.auswahl.len();
        let karte = div()
            .flex_none()
            .mx(px(ABSTAND_S))
            .mb(px(ABSTAND_S))
            .p(px(ABSTAND_M))
            .flex()
            .flex_col()
            .gap(px(ABSTAND_S))
            .rounded(px(ECKE_ROW))
            .bg(s.surface)
            .when(s.kontrast, |d| d.border_1().border_color(s.ink));
        if let Some((_, text)) = &self.mengenfrage {
            return karte.child(satz("mengenfrage", tf!("{}: {text}?", tickets(n); text), SCHRIFT_HEADLINE, s.ink)).child(
                div()
                    .flex()
                    .gap(px(ABSTAND_S))
                    .child(knopf("menge-nein", t!("Zurück"), Art::Ruhig, cx).on_click(cx.listener(|this, _, window, cx| {
                        this.mengenfrage = None;
                        this.fokus.focus(window, cx);
                        cx.notify();
                    })))
                    .child(
                        knopf("menge-ja", t!("Ändern"), Art::Gewaehlt, cx)
                            .on_click(cx.listener(|this, _, window, cx| this.menge_tun(window, cx))),
                    ),
            );
        }
        let text = if n == 0 { t!("Klick Tickets an.").into() } else { tf!("{n} ausgewählt"; n) };
        let menge = |t: Tat, text: String| Machen::Menge(t, text.into());
        karte.child(satz("ausgewaehlt", text, SCHRIFT_HEADLINE, s.ink)).when(n > 0, |d| {
            d.child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(ABSTAND_XS))
                    .child(knopf("m-status", t!("Status"), Art::Ruhig, cx).on_click(Self::klick_menue(
                        move |this| {
                            this.tisch
                                .waehlbar(0)
                                .map(|w| {
                                    let bis = w.wartet().then(|| zammad::morgen(jetzt()));
                                    let name = if bis.is_some() { tf!("{}, bis morgen 8 Uhr", w.deutsch()) } else { w.deutsch() };
                                    let tat = Tat::Aendern(Aenderung::Status(w.id, bis));
                                    Punkt::neu(
                                        zeichen::LEER,
                                        name.clone(),
                                        "",
                                        menge(tat, tf!("Status auf „{name}“ setzen"; name)),
                                    )
                                })
                                .collect()
                        },
                        cx,
                    )))
                    .child(knopf("m-wer", t!("Bearbeiter"), Art::Ruhig, cx).on_click(Self::klick_menue(
                        move |this| {
                            this.leute_punkte(0, move |id, name| {
                                menge(Tat::Aendern(Aenderung::Besitzer(id)), tf!("Bearbeiter auf „{name}“ setzen"; name))
                            })
                        },
                        cx,
                    )))
                    .child(knopf("m-prio", t!("Priorität"), Art::Ruhig, cx).on_click(Self::klick_menue(
                        move |this| {
                            this.tisch
                                .prios
                                .iter()
                                .map(|w| {
                                    let text = tf!("Priorität auf „{}“ setzen", w.deutsch());
                                    Punkt::neu(zeichen::LEER, w.deutsch(), "", menge(Tat::Aendern(Aenderung::Prio(w.id)), text))
                                })
                                .collect()
                        },
                        cx,
                    )))
                    .when(!self.tisch.makros.is_empty(), |d| {
                        d.child(knopf("m-makro", t!("Makro"), Art::Ruhig, cx).on_click(Self::klick_menue(
                            move |this| {
                                this.tisch
                                    .makros
                                    .iter()
                                    .map(|w| {
                                        let text = tf!("Makro „{}“ ausführen", w.deutsch());
                                        Punkt::neu(zeichen::BLITZ, w.deutsch(), "", menge(Tat::Makro(w.id), text))
                                    })
                                    .collect()
                            },
                            cx,
                        )))
                    }),
            )
        })
    }

    /// Alle im Team, ich zuerst.
    fn leute_punkte(&self, jetzt: u64, m: impl Fn(u64, &str) -> Machen) -> Vec<Punkt<Machen>> {
        let ich = self.tisch.ich.id;
        let mut l = vec![Punkt::neu(haken(jetzt <= 1), t!("Niemand"), "", m(1, t!("Niemand")))];
        let mut team: Vec<_> = self.tisch.team.iter().collect();
        team.sort_by_key(|p| p.id != ich);
        l.extend(team.into_iter().map(|p| {
            let name = if p.id == ich { format!("{} (ich)", p.name) } else { p.name.clone() };
            Punkt::neu(haken(p.id == jetzt), name, "", m(p.id, &p.name))
        }));
        l
    }

    fn glocken_flaeche(&self, schmal: bool, s: Stil, cx: &mut Context<Self>) -> Stateful<Div> {
        let j = jetzt();
        let neue = self.zahlen.glocken.iter().any(|g| !g.gesehen);
        div()
            .id("neuigkeiten")
            .size_full()
            .overflow_y_scroll()
            .px(px(ABSTAND_XL))
            .pt(px(ABSTAND_S))
            .pb(px(ABSTAND_L))
            .flex()
            .flex_col()
            .gap(px(ABSTAND_S))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(ABSTAND_S))
                    .max_w(px(720.))
                    .when(schmal, |d| {
                        d.child(
                            band_knopf("zurueck", zeichen::LINKS, t!("Zurück zur Liste"), t!("Esc"), false, cx)
                                .on_click(cx.listener(|this, _, window, cx| this.schliessen(window, cx))),
                        )
                    })
                    .child(ueberschrift("neuigkeiten-titel", t!("Neuigkeiten"), SCHRIFT_SECTION, 1).flex_1())
                    .when(neue, |d| {
                        d.child(
                            knopf("alle-gelesen", t!("Alle gelesen"), Art::Ruhig, cx)
                                .on_click(cx.listener(|this, _, _, _| this.draht.holen(Auftrag::GlockenAus))),
                        )
                    }),
            )
            .when(self.zahlen.glocken.is_empty(), |d| {
                d.child(satz("ruhe", t!("Nichts Neues. Hier steht, was sich an deinen Tickets tut."), SCHRIFT_BODY, s.soft))
            })
            .children(self.zahlen.glocken.iter().take(60).enumerate().map(|(i, g)| {
                let titel = self.liste.iter().find(|t| t.id == g.ticket).map_or(tf!("Ticket {}", g.ticket), |t| t.titel.clone());
                let alt = g.zeit.map_or(String::new(), |z| zammad::alter(j, z));
                let id = g.ticket;
                Button::new(("glocke", i))
                    .accessibility_label(format!("{}{}, {titel}, {alt}", if g.gesehen { "" } else { t!("Neu, ") }, g.text))
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(ABSTAND_M))
                    .max_w(px(720.))
                    .min_h(px(52.))
                    .px(px(ABSTAND_L))
                    .py(px(ABSTAND_S))
                    .rounded(px(ECKE_ROW))
                    .bg(s.surface)
                    .when(s.kontrast, |b| b.border_1().border_color(s.ink))
                    .drueber(s, move |b| b.bg(s.hauch(0.16)))
                    .focus_visible(move |b| ring(b, s.ground, s.accent))
                    .child(div().size(px(8.)).flex_none().rounded_full().bg(if g.gesehen {
                        transparent_black()
                    } else {
                        s.accent
                    }))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(div().schrift(SCHRIFT_HEADLINE).text_color(s.ink).child(g.text))
                            .child(div().truncate().schrift(SCHRIFT_SECONDARY).text_color(s.soft).child(titel)),
                    )
                    .child(div().flex_none().schrift(SCHRIFT_SMALL).text_color(s.soft).child(alt))
                    .on_click(cx.listener(move |this, _, window, cx| this.oeffnen(id, window, cx)))
            }))
    }

    fn statuszeile(&self, s: Stil, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let mehr = if self.alles || self.liste.is_empty() { "" } else { t!(", weitere folgen") };
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(ABSTAND_L))
            .h(px(32.))
            .px(px(ABSTAND_L))
            .border_t_1()
            .border_color(s.hairline)
            .child(satz("anzahl", tf!("Tickets: {}{mehr}", self.liste.len(); mehr), SCHRIFT_SMALL, s.soft).flex_none())
            .children(self.verworfen.as_ref().map(|_| {
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(ABSTAND_S))
                    .child(satz("verworfen", t!("Verworfen."), SCHRIFT_SMALL, s.ink))
                    .child(
                        Button::new("ticket-rueck")
                            .accessibility_label(t!("Rückgängig"))
                            .flex_none()
                            .px(px(8.))
                            .py(px(2.))
                            .rounded(px(8.))
                            .schrift(Schrift { staerke: 600., ..SCHRIFT_SMALL })
                            .text_color(s.accent)
                            .drueber(s, move |b| b.bg(s.hauch(0.16)))
                            .focus_visible(move |b| ring(b, s.ground, s.accent))
                            .child(t!("Rückgängig"))
                            .on_click(cx.listener(|this, _, window, cx| this.zurueckholen(window, cx))),
                    )
            }))
            .children(self.meldung.clone().map(|m| {
                div()
                    .flex()
                    .min_w_0()
                    .items_center()
                    .gap(px(ABSTAND_S))
                    .child(satz("meldung", m.text, SCHRIFT_SMALL, if m.fehler { s.alert } else { s.ink }).truncate())
                    .children(m.datei.map(|p| {
                        Button::new("ordner-zeigen")
                            .accessibility_label(t!("Ordner zeigen"))
                            .flex_none()
                            .px(px(8.))
                            .py(px(2.))
                            .rounded(px(8.))
                            .schrift(Schrift { staerke: 600., ..SCHRIFT_SMALL })
                            .text_color(s.accent)
                            .drueber(s, move |b| b.bg(s.hauch(0.16)))
                            .focus_visible(move |b| ring(b, s.ground, s.accent))
                            .child(t!("Ordner zeigen"))
                            .on_click(cx.listener(move |_, _, _, cx| cx.reveal_path(&p)))
                    }))
            }))
    }

    /// Ohne Verbindung steht hier nur, woran es liegt.
    fn ruhig(&self, s: Stil, cx: &mut Context<Self>) -> Div {
        let (text, farbe) = match &self.stand {
            Stand::Ohne => (t!("Verbinde Zammad in den Einstellungen.").into(), s.soft),
            Stand::Getrennt(grund, _) => (grund.clone(), s.alert),
            _ => (t!("Ich verbinde mich mit Zammad.").into(), s.soft),
        };
        div()
            .flex_1()
            .px(px(ABSTAND_PAGE))
            .pt(px(ABSTAND_L))
            .flex()
            .flex_col()
            .items_start()
            .gap(px(ABSTAND_M))
            .child(ueberschrift("tickets", "Tickets", SCHRIFT_TITLE, 1))
            .child(satz("stand", text, SCHRIFT_BODY, farbe))
            .when(matches!(self.stand, Stand::Getrennt(..)), |d| {
                d.child(knopf("nochmal", t!("Nochmal versuchen"), Art::Voll, cx).on_click(cx.listener(|this, _, _, cx| {
                    this.stand = Stand::Verbindet;
                    this.draht.holen(Auftrag::Verbinden);
                    cx.notify();
                })))
            })
    }
}

/// Ist Platz für Ansichten, Liste und Ticket nebeneinander?
fn dreispaltig(window: &Window) -> bool {
    window.viewport_size().width >= px(1080.)
}

fn haken(an: bool) -> &'static str {
    if an { zeichen::HAKEN } else { zeichen::LEER }
}

fn tickets(n: usize) -> String {
    if n == 1 { t!("1 Ticket").into() } else { tf!("{n} Tickets"; n) }
}

/// Die Anfangsbuchstaben auf der Farbe des Namens, wie bei den Mails.
fn kreis(name: &str, groesse: f32, s: Stil) -> Div {
    div()
        .size(px(groesse))
        .flex_none()
        .rounded_full()
        .bg(s.absender(name))
        .text_color(if s.kontrast { s.ink } else { white() })
        .when(s.kontrast, |d| d.border_1().border_color(s.ink))
        .flex()
        .items_center()
        .justify_center()
        .schrift(Schrift { groesse: groesse * 0.36, zeile: groesse, staerke: 600., breit: false })
        .child(deskpulse_kern::text::kuerzel(name))
}

impl Render for TicketSeite {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let s = Stil::von(cx);
        let breite = masse(window.viewport_size().width);
        let (dreispaltig, schmal) = (dreispaltig(window), breite < 860.);
        let (ansichten_breit, liste_breit) = if breite >= 1600. { (232., 420.) } else { (204., 350.) };
        let band = self.band(breite >= 1240., breite < 700., s, window, cx);
        let seite = div().size_full().flex().flex_col().child(kopf(band, s));
        if self.stand != Stand::Da {
            let unten = self.meldung.is_some().then(|| self.statuszeile(s, cx));
            return seite.track_focus(&self.fokus).child(self.ruhig(s, cx)).children(unten);
        }
        let rechts = self.offen.is_some() || self.formular.is_some() || self.glocken_an;
        // Sind keine drei Spalten da, stehen die Ansichten anstelle der Liste.
        let ansichten = if dreispaltig { self.ansichten_an } else { self.ansichten_kurz };
        let details = breite >= DETAILS_AB;
        let inhalt = div()
            .flex_1()
            .min_h_0()
            .flex()
            .drag_over::<ExternalPaths>(move |d, _, _, _| d.bg(s.hauch(0.24)))
            .on_drop(cx.listener(|this, p: &ExternalPaths, window, cx| this.fallen(p.paths(), window, cx)))
            .capture_action(cx.listener(|this, _: &gpui_kit::base::input::Paste, window, cx| {
                if this.einfuegen(window, cx) {
                    cx.stop_propagation();
                }
            }))
            .pt(px(ABSTAND_M))
            .when(ansichten, |d| {
                d.child(
                    div()
                        .map(|d| if schmal { d.flex_1().pr(px(ABSTAND_M)) } else { d.w(px(ansichten_breit)).flex_none() })
                        .h_full()
                        .pl(px(ABSTAND_M))
                        .pb(px(ABSTAND_M))
                        .child(self.ansichten(s, cx).w_full()),
                )
            })
            .when((dreispaltig || !ansichten) && !(schmal && rechts), |d| {
                d.child(self.spalte(s, cx).map(|d| if schmal { d.flex_1().min_w_0() } else { d.w(px(liste_breit)).flex_none() }))
            })
            .when(!schmal || (rechts && !ansichten), |d| {
                let flaeche = if let Some(f) = &self.formular {
                    self.formular_flaeche(f, s, window, cx).into_any_element()
                } else if self.glocken_an {
                    self.glocken_flaeche(schmal, s, cx).into_any_element()
                } else if let Some(o) = &self.offen {
                    self.ticket_flaeche(o, schmal, details, s, window, cx).into_any_element()
                } else {
                    div()
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(satz("nichts-offen", t!("Wähl links ein Ticket aus."), SCHRIFT_BODY, s.soft))
                        .into_any_element()
                };
                d.child(div().flex_1().min_w_0().h_full().child(flaeche))
            });
        seite.child(inhalt).child(self.statuszeile(s, cx)).children(self.menue_zeichnen(cx))
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn auffrischen_laesst_nichts_aus() {
        use super::rest_ab;
        // Oben kam 9 dazu und schob 4 aus den frischen Seiten.
        assert_eq!(rest_ab(&[1, 2, 3, 4, 5, 6], &[9, 1, 2, 3], 4), 3);
        assert_eq!(rest_ab(&[1, 2, 3, 4, 5, 6], &[4, 1, 2, 3], 4), 4);
        assert_eq!((rest_ab(&[1, 2], &[7, 8, 9, 1], 4), rest_ab(&[], &[1], 4)), (0, 0));
    }
}
