//! Kalender und Raumbuchung. Links Monat und Kalender, in der Mitte die Tage, rechts der Termin.

mod termin;

use crate::stil::px;
use crate::{
    echt::{Auftrag, Draht},
    mail::Tun,
    stil::*,
    teile::*,
};
use deskpulse_kern::{
    brauche,
    datum::{Datum, Minute, monat, uhr, wochentag, wochentag_kurz},
    demo,
    einstellungen::{POSTFAECHER, mailadresse},
    kalender::{self, Buch, Kalender, Stand, Termin, anordnen},
    mail::Wer,
};
use deskpulse_kern::{t, tf};
use deskpulse_konto::{
    Fehler, anzeige,
    speicher::Speicher,
    termin::{Details, Planung},
    zeit,
};
use gpui_kit::{
    base::{
        Button, Scrollbar,
        input::{InputEvent, InputState},
    },
    prelude::*,
    *,
};
use std::{
    cell::Cell,
    collections::{HashMap, HashSet},
    ops::Range,
    rc::Rc,
    time::{Duration, Instant},
};
pub use termin::zusage_text;
use termin::{Formular, Gleich, Offen, Verlegung, Wahl};

/// Höhe einer Stunde.
const STUNDE: f32 = 52.;
const ACHSE: f32 = 52.;
/// Was der Raumplaner vom Tag zeigt.
const RAUMZEIT: Range<Minute> = 7 * 60..19 * 60;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ansicht {
    Tag,
    Arbeitswoche,
    Woche,
    Monat,
    Raeume,
}

const ANSICHTEN: [(Ansicht, &str); 5] = [
    (Ansicht::Tag, "Tag"),
    (Ansicht::Arbeitswoche, "Arbeitswoche"),
    (Ansicht::Woche, "Woche"),
    (Ansicht::Monat, "Monat"),
    (Ansicht::Raeume, "Räume"),
];

/// Ein Termin, der gerade mit der Maus gezogen wird.
#[derive(Clone)]
struct Zug {
    id: usize,
    titel: SharedString,
}

impl Render for Zug {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let s = Stil::von(cx);
        div()
            .px(px(ABSTAND_M))
            .py(px(8.))
            .rounded(px(ECKE_FIELD))
            .bg(s.solid)
            .text_color(s.on_solid)
            .schrift(SCHRIFT_SECONDARY)
            .child(self.titel.clone())
    }
}

fn merkdatei() -> Option<std::path::PathBuf> {
    Some(crate::system::ordner()?.join("raeume-aus.txt"))
}

/// Die ausgeschalteten Räume vom letzten Mal, einer je Zeile. Neue Räume sind an.
pub fn raeume_aus() -> HashSet<String> {
    let text = merkdatei().and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default();
    text.lines().map(str::to_string).collect()
}

/// Klappt es nicht, sind beim nächsten Start eben alle an.
fn raeume_merken(raeume: &[deskpulse_kern::kalender::Raum]) {
    let Some(p) = merkdatei() else { return };
    let aus: Vec<_> = raeume.iter().filter(|r| !r.an).map(|r| r.name.as_str()).collect();
    let _ = p.parent().map(std::fs::create_dir_all);
    let _ = std::fs::write(p, aus.join("\n"));
}

/// Mehr Räume zeigt und fragt die App nicht von selbst. Hat die Firma mehr, sucht sich jeder seine aus.
/// Sonst fragte jeder PC alle zwei Minuten nach jedem Raum im ganzen Haus.
const RAEUME: usize = 40;
/// So viele Treffer zeigt die Suche nach einem Raum.
const RAUMTREFFER: usize = 8;

type Raum = deskpulse_kern::kalender::Raum;

fn wahldatei() -> Option<std::path::PathBuf> {
    Some(crate::system::ordner()?.join("raeume-gewaehlt.txt"))
}

/// Welche Räume im Kalender stehen. Sind es zu viele für alle, kommen dahinter alle, aus denen sich wählen lässt.
pub fn raeume_waehlen(alle: Vec<Raum>) -> (Vec<Raum>, Vec<Raum>) {
    if alle.len() <= RAEUME {
        return (alle, vec![]);
    }
    let text = wahldatei().and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default();
    (gewaehlt(&alle, &text), alle)
}

/// Eine Adresse je Zeile, in der Reihenfolge, in der jemand sie dazuholte.
fn gewaehlt(alle: &[Raum], text: &str) -> Vec<Raum> {
    text.lines().filter_map(|a| alle.iter().find(|r| r.adresse.eq_ignore_ascii_case(a.trim()))).take(RAEUME).cloned().collect()
}

/// Alle Wörter müssen im Namen, in der Adresse oder bei Plätzen und Ort vorkommen.
fn raumsuche<'a>(alle: &'a [Raum], text: &str) -> Vec<&'a Raum> {
    let worte: Vec<String> = text.split_whitespace().map(str::to_lowercase).collect();
    if worte.is_empty() {
        return vec![];
    }
    let passt = |r: &&Raum| {
        let da = format!("{} {} {}", r.name, r.info, r.adresse).to_lowercase();
        worte.iter().all(|w| da.contains(w.as_str()))
    };
    alle.iter().filter(passt).take(RAUMTREFFER + 1).collect()
}

/// Diese Kalender von Kollegen hat jemand dazugeholt, auch für den nächsten Start.
pub struct Kollegen(pub Vec<String>);

impl EventEmitter<Kollegen> for KalenderSeite {}

/// Eine Mail an alle aus einem Termin, mit seinem Titel.
pub struct MailAn(pub Vec<Wer>, pub String);

impl EventEmitter<MailAn> for KalenderSeite {}

/// Titel und Inhalt für die Druckvorschau.
pub struct DruckAn(pub String, pub String);

impl EventEmitter<DruckAn> for KalenderSeite {}

/// Suchen im eigenen Kalender. Die Treffer stehen anstelle der Tage.
struct Suche {
    feld: Entity<InputState>,
    /// Wonach zuletzt gefragt wurde, und was dabei herauskam.
    text: String,
    treffer: Option<Result<Vec<Termin>, String>>,
    _abo: Subscription,
    _warten: Task<()>,
}

/// Mehr zeigt die Liste nicht, sonst wird sie zäh.
const TREFFER: usize = 200;

/// So viele Tage im Voraus kennt die App Erinnerungen.
const VORAUS: i32 = 14;

pub struct KalenderSeite {
    /// Eine Mailadresse, deren Kalender dazukommen soll.
    kollege: Entity<InputState>,
    kollege_fehler: Option<SharedString>,
    /// Alle Räume der Firma, wenn es zu viele für den Kalender sind. Sonst leer.
    alle_raeume: Vec<Raum>,
    /// Die Suche darin: links und im Termin.
    raumfeld: [Entity<InputState>; 2],
    _raumabos: [Subscription; 2],
    /// Wonach bei anderen schon gefragt ist, und warum es nicht ging.
    fremd_gefragt: HashSet<(String, Datum)>,
    fremd_fehler: HashMap<String, SharedString>,
    _abo: Subscription,
    buch: Buch,
    tag: Datum,
    /// Irgendein Tag im Monat, den der kleine Kalender zeigt.
    klein: Datum,
    ansicht: Ansicht,
    formular: Option<Formular>,
    rollen: ScrollHandle,
    pub fokus: FocusHandle,
    meldung: Option<SharedString>,
    /// Warum gerade nichts Neues kommt. Weg, sobald wieder etwas ankommt.
    ladefehler: Option<SharedString>,
    /// Die eigene Mailadresse.
    pub eigene: String,
    draht: Option<Draht>,
    /// Monate, nach denen der Server schon gefragt ist, und die, die da sind.
    gefragt: HashSet<Datum>,
    /// Wann zuletzt alles frisch geholt wurde.
    nachgesehen: Instant,
    da: HashSet<Datum>,
    /// Der angesehene Termin.
    offen: Option<Offen>,
    zug: Option<Verlegung>,
    /// Wo die Maus gedrückt wurde. Sobald gezogen wird: wie weit unter der Oberkante, in Punkten.
    griff: Rc<Cell<f32>>,
    /// Ein verschobener Termin, bei dem noch etwas zu klären ist.
    zeigen_mit_frage: Option<(Termin, Details, Box<Planung>)>,
    /// Ein angefangener Termin, den „Rückgängig“ noch zurückholt.
    verworfen: Option<Formular>,
    _verworfen_weg: Task<()>,
    /// Angefangene Nachrichten zu Einladungen, je Termin.
    notizen: HashMap<String, String>,
    _notiz: Option<Subscription>,
    menue: Option<Menue<Wahl>>,
    suche: Option<Suche>,
    /// Der Kalender der Demo. Mit einem Server bleibt er leer.
    speicher: Speicher,
    /// Beim nächsten Zeichnen geht der Fokus zurück in den Kalender.
    fokus_gleich: bool,
}

/// Der Name des Tages, in schmalen Spalten mit zwei Buchstaben.
fn tagname(tag: usize, kurz: bool) -> &'static str {
    if kurz { wochentag_kurz(tag) } else { wochentag(tag) }
}

impl KalenderSeite {
    pub fn neu(draht: Option<Draht>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let kollege = eingabe(t!("Kalender von Kollegen, Mailadresse"), "", t!("Mailadresse"), window, cx);
        let abo = cx.subscribe_in(&kollege, window, |this, _, e: &InputEvent, window, cx| match e {
            InputEvent::PressEnter { .. } => this.kollege_dazu(window, cx),
            InputEvent::Change if this.kollege_fehler.is_some() => {
                this.kollege_fehler = None;
                cx.notify();
            }
            _ => {}
        });
        let raumfeld: [_; 2] = std::array::from_fn(|_| eingabe(t!("Raum suchen"), "", t!("Name oder Ort"), window, cx));
        let raumabos = std::array::from_fn(|wo| {
            cx.subscribe_in(&raumfeld[wo], window, move |this, feld, e: &InputEvent, window, cx| match e {
                InputEvent::PressEnter { .. } => {
                    let text = feld.read(cx).value();
                    if let Some(a) = raumsuche(&this.alle_raeume, &text).first().map(|r| r.adresse.clone()) {
                        this.raum_nehmen(wo, &a, window, cx);
                    }
                }
                InputEvent::Change => cx.notify(),
                _ => {}
            })
        });
        let rollen = ScrollHandle::new();
        // Der Tag beginnt bei halb acht, nicht um Mitternacht.
        rollen.set_offset(point(px(0.), px(-7.5 * STUNDE)));
        let heute = if draht.is_some() { zeit::heute(zeit::windows_zone) } else { demo::HEUTE };
        let echt = draht.is_some();
        let mut this = Self {
            kollege,
            kollege_fehler: None,
            alle_raeume: vec![],
            raumfeld,
            _raumabos: raumabos,
            fremd_gefragt: HashSet::new(),
            fremd_fehler: HashMap::new(),
            _abo: abo,
            gefragt: HashSet::new(),
            nachgesehen: Instant::now(),
            da: HashSet::new(),
            offen: None,
            zug: None,
            griff: Rc::default(),
            zeigen_mit_frage: None,
            verworfen: None,
            _verworfen_weg: Task::ready(()),
            notizen: HashMap::new(),
            _notiz: None,
            menue: None,
            suche: None,
            speicher: if echt { Speicher::neu(heute) } else { Speicher::demo() },
            fokus_gleich: false,
            buch: if echt { Buch::vom_server(vec![], vec![]) } else { leer(demo::buch()) },
            draht,
            tag: heute,
            klein: heute,
            ansicht: Ansicht::Arbeitswoche,
            formular: None,
            rollen,
            fokus: cx.focus_handle().tab_stop(true),
            meldung: None,
            ladefehler: None,
            eigene: String::new(),
        };
        this.laden();
        this
    }

    /// In der Demo ist immer derselbe Tag.
    pub fn heute(&self) -> Datum {
        if self.draht.is_some() { zeit::heute(zeit::windows_zone) } else { demo::HEUTE }
    }

    fn jetzt(&self) -> Minute {
        if self.draht.is_some() { zeit::jetzt(zeit::windows_zone).minute } else { demo::JETZT }
    }

    // Vom Server

    pub fn verbunden(&mut self, buch: Buch, alle_raeume: Vec<Raum>, cx: &mut Context<Self>) {
        // Was an war, bleibt an, und was aus war, bleibt aus.
        let vorher: Vec<_> = self.buch.kalender.iter().map(|k| (k.adresse.clone(), k.an)).collect();
        (self.buch, self.alle_raeume) = (buch, alle_raeume);
        self.raeume_vom_formular();
        self.ladefehler = None;
        for k in &mut self.buch.kalender {
            k.an = vorher.iter().find(|(a, _)| *a == k.adresse).map_or(k.an, |(_, an)| *an);
        }
        self.fremd_gefragt.clear();
        self.fremd_fehler.clear();
        self.gefragt.clear();
        self.da.clear();
        self.laden();
        cx.notify();
    }

    /// Die Verbindung steht nicht oder ist weg.
    pub fn getrennt(&mut self, grund: String, cx: &mut Context<Self>) {
        self.ladefehler = Some(grund.into());
        cx.notify();
    }

    /// Die Monate, von denen gerade etwas zu sehen ist, und immer, was die Erinnerungen brauchen.
    fn monate(&self) -> Vec<Datum> {
        let (von, bis) = match self.ansicht {
            Ansicht::Tag | Ansicht::Raeume => (self.tag, self.tag),
            Ansicht::Arbeitswoche | Ansicht::Woche => (self.tag.montag(), self.tag.montag() + 6),
            Ansicht::Monat => (self.tag.monatsanfang().montag(), self.tag.monatsanfang().montag() + 41),
        };
        let mut aus = vec![self.heute().monatsanfang()];
        let bald = (self.heute() + VORAUS).monatsanfang();
        if bald != aus[0] {
            aus.push(bald);
        }
        let mut m = von.monatsanfang();
        while m <= bis {
            if !aus.contains(&m) {
                aus.push(m);
            }
            // Am Ende des Kalenders kommt keiner mehr.
            let n = m.plus_monate(1);
            if n <= m {
                break;
            }
            m = n;
        }
        aus
    }

    fn laden(&mut self) {
        for m in self.monate() {
            self.monat_laden(m);
        }
        let Some(d) = &self.draht else { return };
        for k in self.buch.kalender.iter().filter(|k| k.an && !k.adresse.is_empty()) {
            for m in self.monate() {
                if self.fremd_gefragt.insert((k.adresse.clone(), m)) {
                    d.holen(Auftrag::Fremd(k.adresse.clone(), m));
                }
            }
        }
    }

    pub fn fremd_da(&mut self, wer: &str, monat: Datum, erg: Result<Vec<Termin>, Fehler>, cx: &mut Context<Self>) {
        match erg {
            Ok(t) => {
                self.fremd_fehler.remove(wer);
                self.buch.fremd_setzen(wer, monat, t);
            }
            // Was schon dasteht, bleibt stehen.
            Err(f) => drop(self.fremd_fehler.insert(wer.into(), f.text().into())),
        }
        cx.notify();
    }

    fn kollege_dazu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.kollege.read(cx).value().to_string();
        let voll = self.buch.kalender.iter().filter(|k| k.von_hand).count() >= POSTFAECHER;
        self.kollege_fehler = match mailadresse(&text) {
            None => Some(t!("Schreib die ganze Mailadresse.").into()),
            Some(_) if self.buch.kalender.is_empty() => Some(t!("Dein Kalender ist noch nicht verbunden.").into()),
            Some(a) if a.eq_ignore_ascii_case(&self.eigene) => Some(t!("Dein eigener Kalender steht schon da.").into()),
            Some(_) if voll => Some(t!("Mehr als 20 gehen nicht.").into()),
            Some(a) => {
                self.buch.kalender_dazu(Kalender::fremd(a.clone(), a, true));
                self.kollege.update(cx, |e, cx| e.set_value("", window, cx));
                self.kollegen_merken(cx);
                self.laden();
                None
            }
        };
        cx.notify();
    }

    fn kollegen_merken(&self, cx: &mut Context<Self>) {
        cx.emit(Kollegen(self.buch.kalender.iter().filter(|k| k.von_hand).map(|k| k.adresse.clone()).collect()));
    }

    fn monat_laden(&mut self, m: Datum) {
        // Ohne eigenen Kalender steht die Verbindung noch nicht.
        if self.buch.kalender.is_empty() || !self.gefragt.insert(m) {
            return;
        }
        if let Some(d) = &self.draht {
            d.holen(Auftrag::Monat(m));
            let raeume: Vec<_> = self.buch.raeume.iter().map(|r| r.adresse.clone()).collect();
            if !raeume.is_empty() {
                d.holen(Auftrag::Belegt(raeume, m));
            }
            return;
        }
        let ende = m.plus_monate(1);
        let termine = self
            .speicher
            .liste(m, ende)
            .into_iter()
            .flat_map(|(kalender, e)| anzeige::termine(vec![e], m, ende).into_iter().map(move |t| Termin { kalender, ..t }));
        self.buch.monat_setzen(m, termine.collect());
        self.da.insert(m);
    }

    /// Beim Wechsel hierher. Wer hin und her springt, löst nicht jedes Mal Fragen aus.
    pub fn nachsehen_wenn_alt(&mut self) {
        if self.draht.is_some() && self.nachgesehen.elapsed() > Duration::from_secs(90) {
            self.nachsehen();
        }
    }

    pub fn nachsehen(&mut self) {
        self.nachgesehen = Instant::now();
        // Was gerade nicht zu sehen ist, wird beim nächsten Blättern frisch geholt.
        self.gefragt.clear();
        self.fremd_gefragt.clear();
        self.laden();
    }

    pub fn termine_da(&mut self, monat: Datum, erg: Result<Vec<Termin>, Fehler>, cx: &mut Context<Self>) {
        match erg {
            Ok(t) => {
                crate::mess::notiz("termine", t.len());
                self.buch.monat_setzen(monat, t);
                self.da.insert(monat);
                self.ladefehler = None;
            }
            Err(f) => {
                self.gefragt.remove(&monat);
                self.ladefehler = Some(f.text().into());
            }
        }
        cx.notify();
    }

    /// `netz`: Es lag nur an der Leitung. Was dasteht, gilt dann weiter.
    pub fn belegung_da(&mut self, raum: &str, monat: Datum, zeiten: Option<Vec<Termin>>, netz: bool, cx: &mut Context<Self>) {
        // Inzwischen hat ihn vielleicht jemand herausgenommen.
        let Some(raum) = self.buch.raeume.iter().position(|r| r.adresse == raum) else { return };
        if netz && self.buch.stand(raum, monat) == deskpulse_kern::kalender::Stand::Bekannt {
            return;
        }
        crate::mess::notiz(if zeiten.is_some() { "belegt" } else { "belegt-unbekannt" }, zeiten.as_ref().map_or(0, Vec::len));
        self.buch.belegung_setzen(raum, monat, zeiten);
        cx.notify();
    }

    /// Einer aus der langen Liste kommt in den Kalender. Seine Belegung holt die App gleich.
    fn raum_dazu(&mut self, adresse: &str) {
        if self.buch.raeume.iter().any(|r| r.adresse.eq_ignore_ascii_case(adresse)) {
            return;
        }
        let Some(r) = self.alle_raeume.iter().find(|r| r.adresse.eq_ignore_ascii_case(adresse)).cloned() else { return };
        if let Some(d) = &self.draht {
            self.gefragt.iter().for_each(|m| d.holen(Auftrag::Belegt(vec![r.adresse.clone()], *m)));
        }
        self.buch.raum_dazu(r);
    }

    /// Räume, die im offenen Termin stehen, gehören auch dann in die Auswahl, wenn sie sonst niemand braucht.
    fn raeume_vom_formular(&mut self) {
        for a in self.formular.as_ref().map_or(vec![], |f| f.raumadressen()) {
            self.raum_dazu(&a);
        }
    }

    /// Klappt es nicht, muss man sie beim nächsten Start eben noch einmal suchen.
    fn wahl_merken(&self) {
        let Some(p) = wahldatei().filter(|_| !self.alle_raeume.is_empty()) else { return };
        let alle: Vec<_> = self.buch.raeume.iter().map(|r| r.adresse.as_str()).collect();
        let _ = p.parent().map(std::fs::create_dir_all);
        let _ = std::fs::write(p, alle.join("\n"));
    }

    /// Ein Treffer der Suche. Im Termin ist er damit auch gebucht.
    fn raum_nehmen(&mut self, wo: usize, adresse: &str, window: &mut Window, cx: &mut Context<Self>) {
        let da = |b: &Buch| b.raeume.iter().position(|r| r.adresse.eq_ignore_ascii_case(adresse));
        if da(&self.buch).is_none() && self.buch.raeume.len() >= RAEUME {
            self.meldung = Some(t!("Mehr als 40 Räume gehen nicht. Nimm erst einen heraus.").into());
            return cx.notify();
        }
        self.raum_dazu(adresse);
        self.wahl_merken();
        self.raumfeld[wo].update(cx, |e, cx| e.set_value("", window, cx));
        if wo == 1
            && let Some(i) = da(&self.buch)
            && !self.formular.as_ref().is_some_and(|f| f.raumadressen().iter().any(|a| a.eq_ignore_ascii_case(adresse)))
        {
            self.raum_umschalten(i, window, cx);
        }
        cx.notify();
    }

    /// Das Feld und darunter, was passt. Nur wenn die Firma mehr Räume hat, als in den Kalender passen.
    fn raumsuche_zeigen(&self, wo: usize, s: Stil, window: &Window, cx: &mut Context<Self>) -> Option<Div> {
        if self.alle_raeume.is_empty() {
            return None;
        }
        let text = self.raumfeld[wo].read(cx).value().to_string();
        let mut treffer = raumsuche(&self.alle_raeume, &text);
        let mehr = treffer.len() > RAUMTREFFER;
        treffer.truncate(RAUMTREFFER);
        let hinweis = match (text.trim().is_empty(), treffer.is_empty(), mehr) {
            (true, ..) => Some(tf!("Hier gibt es {} Räume. Such die, die du brauchst.", self.alle_raeume.len())),
            (_, true, _) => Some(t!("Kein Raum passt dazu.").to_string()),
            (.., true) => Some(t!("Es gibt noch mehr. Schreib etwas genauer.").to_string()),
            _ => None,
        };
        let zeilen: Vec<_> = treffer
            .into_iter()
            .enumerate()
            .map(|(i, r)| {
                let da = self.buch.raeume.iter().any(|x| x.adresse == r.adresse);
                let (adresse, name) = (r.adresse.clone(), [r.name.as_str(), &r.info].join(", "));
                self.haken((["raumsuche", "raumsuche-termin"][wo], i), name.trim_end_matches(", "), da, s.absender(&r.name), s)
                    .on_click(cx.listener(move |this, _, window, cx| this.raum_nehmen(wo, &adresse, window, cx)))
            })
            .collect();
        Some(
            div()
                .flex()
                .flex_col()
                .flex_none()
                .gap(px(ABSTAND_XS))
                .child(eingabefeld(&self.raumfeld[wo], window, cx).when(wo == 0, |d| d.bg(s.ground)))
                .children(zeilen)
                .children(hinweis.map(|h| satz(["raumsuche-hinweis", "raumsuche-termin-hinweis"][wo], h, SCHRIFT_SMALL, s.soft))),
        )
    }

    /// Nichts, solange der heutige Monat noch nicht da ist.
    pub fn termine_heute(&self) -> Option<Vec<Termin>> {
        self.da
            .contains(&self.heute().monatsanfang())
            .then(|| self.buch.meine(self.heute()).into_iter().filter(|t| !t.ganztags).cloned().collect())
    }

    /// Für die Erinnerungen: auch die nächsten Tage, soweit sie schon da sind.
    pub fn termine_bald(&self) -> Vec<Termin> {
        (0..=VORAUS).flat_map(|n| self.buch.meine(self.heute() + n)).cloned().collect()
    }

    /// Welche Räume gerade frei sind, für die Startseite.
    pub fn raeume_jetzt(&self) -> brauche::Raeume {
        brauche::raeume(&self.buch, self.heute(), self.jetzt())
    }

    /// Heute, als Tag oder im Raumplaner.
    pub fn heute_zeigen(&mut self, raeume: bool, cx: &mut Context<Self>) {
        self.ansicht = if raeume { Ansicht::Raeume } else { Ansicht::Tag };
        self.gehe_zu(self.heute(), cx);
    }

    pub fn ansicht_waehlen(&mut self, i: usize, cx: &mut Context<Self>) {
        if let Some((a, _)) = ANSICHTEN.get(i) {
            self.ansicht = *a;
            self.suche = None;
            self.laden();
            cx.notify();
        }
    }

    fn gehe_zu(&mut self, tag: Datum, cx: &mut Context<Self>) {
        self.tag = tag;
        self.klein = tag;
        self.suche = None;
        self.laden();
        cx.notify();
    }

    fn blaettern(&mut self, n: i32, cx: &mut Context<Self>) {
        let ziel = match self.ansicht {
            Ansicht::Tag | Ansicht::Raeume => self.tag + n,
            Ansicht::Arbeitswoche | Ansicht::Woche => self.tag + 7 * n,
            Ansicht::Monat => self.tag.plus_monate(n),
        };
        self.gehe_zu(ziel, cx);
    }

    pub fn tun(&mut self, tun: Tun, window: &mut Window, cx: &mut Context<Self>) {
        if tun == Tun::Drucken {
            return self.drucken(cx);
        }
        if tun == Tun::Neu {
            // Heute die nächste halbe Stunde, sonst läge der neue Termin schon in der Vergangenheit.
            let von = if self.tag == self.heute() { ((self.jetzt() / 30 + 1) * 30).min(23 * 60) } else { 14 * 60 };
            self.anlegen(self.tag, von, 60, "", window, cx);
        }
    }

    fn drucken(&mut self, cx: &mut Context<Self>) {
        let tage = match self.ansicht {
            Ansicht::Tag | Ansicht::Raeume => (self.tag, 1),
            Ansicht::Arbeitswoche => (self.tag.montag(), 5),
            Ansicht::Woche => (self.tag.montag(), 7),
            Ansicht::Monat => (self.tag.monatsanfang(), self.tag.monatsanfang().plus_monate(1).0 - self.tag.monatsanfang().0),
        };
        let teile: Vec<(String, Vec<Termin>)> = if self.ansicht == Ansicht::Raeume {
            let raeume = self.buch.raeume.iter();
            raeume.map(|r| (r.name.clone(), self.buch.im_raum(r, self.tag).into_iter().cloned().collect())).collect()
        } else {
            let tag = |i| {
                let t = tage.0 + i;
                (format!("{}, {}", wochentag(t.wochentag()), t.lang()), self.buch.am(t).into_iter().cloned().collect())
            };
            (0..tage.1).map(tag).collect()
        };
        cx.emit(DruckAn(self.titel(), kalender::zum_drucken(&teile)));
    }

    /// Öffnet die Suche oder holt die Tastatur wieder hinein.
    pub fn suchen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.suche.is_none() {
            let feld = eingabe(t!("Im Kalender suchen"), "", t!("Titel oder Ort"), window, cx);
            let abo = cx.subscribe_in(&feld, window, |this, _, e: &InputEvent, _, cx| {
                if matches!(e, InputEvent::Change) {
                    this.gesucht_wird(cx);
                }
            });
            self.suche = Some(Suche { feld, text: String::new(), treffer: None, _abo: abo, _warten: Task::ready(()) });
        }
        if let Some(x) = &self.suche {
            x.feld.focus_handle(cx).focus(window, cx);
        }
        cx.notify();
    }

    fn gesucht_wird(&mut self, cx: &mut Context<Self>) {
        let heute = self.heute();
        let Some(x) = &mut self.suche else { return };
        let text = x.feld.read(cx).value().trim().to_string();
        if text == x.text {
            return;
        }
        (x.text, x.treffer) = (text.clone(), None);
        x._warten = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(std::time::Duration::from_millis(500)).await;
            // Ein einzelner Buchstabe steht fast überall.
            if text.chars().count() > 1 {
                let _ = this.update(cx, |this, cx| this.fragen(deskpulse_konto::termin::Frage::Suche(text, heute), cx));
            }
        });
        cx.notify();
    }

    /// Nach einer Änderung stimmen die Treffer vielleicht nicht mehr.
    fn suche_neu(&mut self, cx: &mut Context<Self>) {
        if let Some(x) = self.suche.as_ref().filter(|x| x.treffer.is_some()) {
            self.fragen(deskpulse_konto::termin::Frage::Suche(x.text.clone(), self.heute()), cx);
        }
    }

    fn suche_da(&mut self, text: &str, erg: Result<Vec<Termin>, String>) {
        if let Some(x) = self.suche.as_mut().filter(|x| x.text == text) {
            x.treffer = Some(erg);
        }
    }

    fn suche_zeigen(&self, x: &Suche, s: Stil, window: &Window, cx: &mut Context<Self>) -> Div {
        let heute = self.heute();
        let hinweis = match &x.treffer {
            None if x.text.chars().count() < 2 => t!("Sucht ein halbes Jahr zurück und ein Jahr voraus.").to_string(),
            None => t!("Suche läuft.").into(),
            Some(Err(f)) => f.clone(),
            Some(Ok(t)) if t.is_empty() => t!("Nichts gefunden, ein halbes Jahr zurück und ein Jahr voraus.").into(),
            Some(Ok(t)) if t.len() > TREFFER => tf!("{} Treffer, hier die ersten {TREFFER}.", t.len(); TREFFER),
            Some(Ok(t)) if t.len() == 1 => t!("Ein Treffer").into(),
            Some(Ok(t)) => tf!("{} Treffer", t.len()),
        };
        // Was kommt, steht oben. Vergangenes danach, das jüngste zuerst.
        let alle = x.treffer.as_ref().and_then(|t| t.as_ref().ok()).map_or(&[][..], |t| t.as_slice());
        let (alt, neu) = alle.split_at(alle.partition_point(|t| t.tag < heute));
        let zeile = |(i, t): (usize, &Termin), cx: &mut Context<Self>| {
            let wann = format!("{} {}, {}", wochentag_kurz(t.tag.wochentag()), t.tag, t.spanne());
            let termin = t.clone();
            Button::new(("treffer", i))
                .accessibility_label(format!("{}, {wann}, {}", t.titel, t.ort))
                .w_full()
                .flex()
                .flex_none()
                .items_center()
                .justify_start()
                .gap(px(ABSTAND_M))
                .px(px(ABSTAND_M))
                .py(px(8.))
                .rounded(px(ECKE_FIELD))
                .schrift(SCHRIFT_BODY)
                .text_color(s.ink)
                .drueber(s, move |b| b.bg(s.hauch(0.16)))
                .focus_visible(move |b| ring(b, s.ground, s.accent))
                .child(div().w(px(230.)).flex_none().text_color(s.soft).child(wann))
                .child(div().flex_1().min_w_0().truncate().child(t.titel.clone()))
                .child(div().max_w(px(200.)).truncate().text_color(s.soft).child(t.ort.clone()))
                .on_click(cx.listener(move |this, _, window, cx| this.ansehen(termin.clone(), Gleich::Ansehen, window, cx)))
        };
        let folge: Vec<_> = neu.iter().chain(alt.iter().rev()).take(TREFFER).enumerate().map(|z| zeile(z, cx)).collect();
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap(px(ABSTAND_S))
            .px(px(ABSTAND_L))
            .child(div().flex().flex_none().gap(px(ABSTAND_S)).child(eingabefeld(&x.feld, window, cx).flex_1()).child(
                knopf("suche-zu", t!("Schließen"), Art::Ruhig, cx).on_click(cx.listener(|this, _, window, cx| {
                    this.suche = None;
                    this.fokus.focus(window, cx);
                    cx.notify();
                })),
            ))
            .child(satz("suche-stand", hinweis, SCHRIFT_SECONDARY, s.soft).flex_none())
            .child(div().id("treffer").flex_1().min_h_0().overflow_y_scroll().pb(px(ABSTAND_M)).children(folge))
    }

    fn oeffnen(&mut self, id: usize, gleich: Gleich, window: &mut Window, cx: &mut Context<Self>) {
        let Some(t) = self.buch.termin(id).cloned() else { return };
        // Hinter der Belegung eines Raums steckt vielleicht der eigene Termin.
        let mein = self.buch.raum_von(&t).and_then(|r| {
            let eigene = self.buch.eigene(t.tag);
            eigene.into_iter().find(|m| (m.von, m.bis) == (t.von, t.bis) && r.in_ort(&m.ort)).cloned()
        });
        self.ansehen(mein.unwrap_or(t), gleich, window, cx);
    }

    fn taste(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let m = e.keystroke.modifiers;
        if m.control || m.alt || m.platform {
            return;
        }
        match e.keystroke.key.as_str() {
            "left" => self.gehe_zu(self.tag + -1, cx),
            "right" => self.gehe_zu(self.tag + 1, cx),
            "up" if self.ansicht == Ansicht::Monat => self.gehe_zu(self.tag + -7, cx),
            "down" if self.ansicht == Ansicht::Monat => self.gehe_zu(self.tag + 7, cx),
            "pageup" => self.blaettern(-1, cx),
            "pagedown" => self.blaettern(1, cx),
            "home" => self.gehe_zu(self.heute(), cx),
            // Auf einem Termin öffnet die Eingabetaste den Termin.
            "enter" if self.fokus.is_focused(window) => self.anlegen(self.tag, 14 * 60, 60, "", window, cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    fn farbe(kalender: usize, s: Stil) -> Hsla {
        // Koralle heißt „braucht dich“, darum sind die Feiertage grau.
        [s.accent, s.good, s.soft][kalender % 3]
    }

    /// Nach einer neuen Schriftgröße steht oben noch dieselbe Uhrzeit.
    pub fn groesse_neu(&self, faktor: f32) {
        self.rollen.set_offset(self.rollen.offset() * faktor);
    }

    // Anzeige

    fn titel(&self) -> String {
        let (von, bis) = match self.ansicht {
            Ansicht::Tag | Ansicht::Raeume => {
                return format!("{}, {}", wochentag(self.tag.wochentag()), self.tag.lang());
            }
            Ansicht::Monat => return self.tag.monat_name(),
            Ansicht::Arbeitswoche => (self.tag.montag(), self.tag.montag() + 4),
            Ansicht::Woche => (self.tag.montag(), self.tag.montag() + 6),
        };
        let ((j, m, t), (j2, m2, _)) = (von.teile(), bis.teile());
        if (j, m) == (j2, m2) {
            tf!("{t}. bis {}", bis.lang(); t)
        } else if j == j2 {
            tf!("{t}. {} bis {}", monat(m), bis.lang(); t)
        } else {
            tf!("{} bis {}", von.lang(), bis.lang())
        }
    }

    fn band(&self, breite: Pixels, s: Stil, cx: &mut Context<Self>) -> Stateful<Div> {
        let eng = breite < px(860.);
        let schreibt = self.formular.is_some() || self.offen.is_some();
        let auf_kopf = |b: Button| {
            if s.kontrast {
                return b;
            }
            b.bg(s.hero_ink.opacity(0.14))
                .text_color(s.hero_ink)
                .drueber(s, move |b| b.bg(s.hero_ink.opacity(0.24)))
                .focus_visible(move |b| ring(b, s.hero, s.hero_ink))
        };
        div()
            .id("band")
            .role(Role::Toolbar)
            .aria_label(t!("Kalender"))
            .flex()
            .flex_none()
            .flex_wrap()
            .items_center()
            .gap(px(4.))
            .min_h(px(52.))
            .px(px(ABSTAND_M))
            .child(
                kopf_knopf("neu", zeichen::NEU, t!("Neuer Termin"), t!("Strg+N"), breite >= px(620.), cx)
                    .when(!schreibt, |b| {
                        let (grund, schrift) = if s.kontrast { (s.solid, s.on_solid) } else { (s.hero_ink, s.hero) };
                        b.bg(grund).text_color(schrift).drueber(s, move |b| b.bg(grund.opacity(0.88)))
                    })
                    .on_click(cx.listener(|this, _, window, cx| this.tun(Tun::Neu, window, cx))),
            )
            .child(trenner(s).bg(s.hero_line.opacity(0.5)))
            .child(
                auf_kopf(knopf("heute", t!("Heute"), Art::Ruhig, cx).tasten_bleiben())
                    .on_click(cx.listener(|this, _, _, cx| this.gehe_zu(this.heute(), cx))),
            )
            .child(
                kopf_knopf("vorher", zeichen::LINKS, t!("Zurück#blaettern"), t!("Bild auf"), false, cx)
                    .on_click(cx.listener(|this, _, _, cx| this.blaettern(-1, cx))),
            )
            .child(
                kopf_knopf("nachher", zeichen::RECHTS, t!("Weiter"), t!("Bild ab"), false, cx)
                    .on_click(cx.listener(|this, _, _, cx| this.blaettern(1, cx))),
            )
            .child(
                kopf_knopf("kalender-suchen", zeichen::LUPE, t!("Suchen"), t!("Strg+F"), false, cx)
                    .on_click(cx.listener(|this, _, window, cx| this.suchen(window, cx))),
            )
            .child(
                kopf_knopf("kalender-drucken", zeichen::DRUCKEN, t!("Drucken"), t!("Strg+P"), false, cx)
                    .on_click(cx.listener(|this, _, _, cx| this.drucken(cx))),
            )
            .when(!eng, |d| d.child(div().flex_1()))
            .child(
                div()
                    .id("ansichten")
                    .role(Role::RadioGroup)
                    .aria_label(t!("Ansicht"))
                    .flex()
                    .flex_none()
                    .p(px(3.))
                    .rounded_full()
                    .map(|d| if s.kontrast { d.border_1().border_color(s.ink) } else { d.bg(s.hero_ink.opacity(0.14)) })
                    .children(deskpulse_kern::sprache::liste(&ANSICHTEN).iter().enumerate().map(|(i, &(a, name))| {
                        let an = self.ansicht == a;
                        Button::new(("ansicht", i))
                            .accessibility_label(name)
                            .role(Role::RadioButton)
                            .aria_toggled(if an { Toggled::True } else { Toggled::False })
                            .h(px(30.))
                            .px(px(if eng { 9. } else { 13. }))
                            .flex()
                            .items_center()
                            .rounded_full()
                            .schrift(Schrift { staerke: if an { 600. } else { 400. }, ..SCHRIFT_SECONDARY })
                            .text_color(s.hero_ink)
                            .when(an, |b| {
                                if s.kontrast { b.bg(s.solid).text_color(s.on_solid) } else { b.bg(s.hero_ink.opacity(0.26)) }
                            })
                            .when(!an && !s.kontrast, |b| b.drueber(s, move |b| b.bg(s.hero_ink.opacity(0.10))))
                            .focus_visible(move |b| ring(b, s.hero, s.hero_ink))
                            .child(name)
                            .tasten_bleiben()
                            .on_click(cx.listener(move |this, _, _, cx| this.ansicht_waehlen(i, cx)))
                    })),
            )
    }

    fn seite(&self, s: Stil, window: &Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let erster = self.klein.monatsanfang().montag();
        let monat = self.klein.teile().1;
        let kopf = |t: &'static str| div().w(px(28.)).text_center().text_color(s.soft).child(t);
        div()
            .id("kalenderseite")
            .h_full()
            .overflow_y_scroll()
            .p(px(ABSTAND_M))
            .rounded(px(ECKE_ROW))
            .bg(s.surface)
            .when(s.kontrast, |d| d.border_1().border_color(s.ink))
            .flex()
            .flex_col()
            .gap(px(ABSTAND_XS))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .child(satz("kleiner-monat", self.klein.monat_name(), SCHRIFT_HEADLINE, s.ink).flex_1())
                    .child(band_knopf("monat-vor", zeichen::LINKS, t!("Voriger Monat"), "", false, cx).on_click(cx.listener(
                        |this, _, _, cx| {
                            this.klein = this.klein.plus_monate(-1);
                            cx.notify();
                        },
                    )))
                    .child(band_knopf("monat-nach", zeichen::RECHTS, t!("Nächster Monat"), "", false, cx).on_click(cx.listener(
                        |this, _, _, cx| {
                            this.klein = this.klein.plus_monate(1);
                            cx.notify();
                        },
                    ))),
            )
            .child(
                div()
                    .flex()
                    .flex_none()
                    .justify_between()
                    .schrift(SCHRIFT_SMALL)
                    .children(std::array::from_fn::<_, 7, _>(|i| kopf(&wochentag(i)[..2]))),
            )
            .children((0..6).map(|w| {
                div().flex().flex_none().justify_between().children((0..7).map(|t| {
                    let tag = erster + (w * 7 + t);
                    let (heute, an) = (tag == self.heute(), tag == self.tag);
                    div()
                        .id(("klein", (w * 7 + t) as usize))
                        .role(Role::Button)
                        .aria_label(tag.lang())
                        .aria_selected(an)
                        .size(px(28.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded_full()
                        .schrift(if heute { Schrift { staerke: 600., ..SCHRIFT_SMALL } } else { SCHRIFT_SMALL })
                        .text_color(match (heute, tag.teile().1 == monat) {
                            (true, _) => s.on_solid,
                            (_, true) => s.ink,
                            _ => s.soft.opacity(if s.kontrast { 1. } else { 0.7 }),
                        })
                        .map(|d| match (heute, an) {
                            (true, _) => d.bg(s.solid),
                            (_, true) => d.bg(s.hauch(0.24)).when(s.kontrast, |d| d.border_1().border_color(s.ink)),
                            _ => d.drueber(s, |d| d.bg(s.hauch(0.12))),
                        })
                        .child(tag.teile().2.to_string())
                        .on_click(cx.listener(move |this, _, _, cx| this.gehe_zu(tag, cx)))
                }))
            }))
            .child(ueberschrift("kalender", t!("Kalender#mehrere"), SCHRIFT_HEADLINE, 2).mt(px(ABSTAND_L)))
            .children(self.buch.kalender.iter().enumerate().map(|(i, k)| {
                let haken = self.haken(("kalender", i), &k.name, k.an, self.kalenderfarbe(i, s), s).on_click(cx.listener(
                    move |this, _, _, cx| {
                        this.buch.kalender[i].an ^= true;
                        this.laden();
                        cx.notify();
                    },
                ));
                let fehler = self.fremd_fehler.get(&k.adresse).filter(|_| k.an).cloned();
                div()
                    .flex()
                    .flex_col()
                    .flex_none()
                    .child(div().flex().items_center().child(haken.flex_1().min_w_0()).when(k.von_hand, |d| {
                        let name = tf!("{} entfernen", k.name);
                        d.child(self.weg_knopf(("kalender-weg", i), name, cx).on_click(cx.listener(move |this, _, _, cx| {
                            this.buch.kalender_weg(i);
                            this.offen = None;
                            this.fremd_gefragt.clear();
                            this.kollegen_merken(cx);
                            this.laden();
                            cx.notify();
                        })))
                    }))
                    .children(fehler.map(|f| satz(("kalender-fehlt", i), f, SCHRIFT_SMALL, s.alert).px(px(ABSTAND_S))))
            }))
            .when(self.buch.vom_server, |d| {
                d.child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_none()
                        .gap(px(ABSTAND_XS))
                        .pt(px(ABSTAND_XS))
                        .child(
                            div()
                                .px(px(ABSTAND_S))
                                .schrift(SCHRIFT_SMALL)
                                .text_color(s.soft)
                                .child(t!("Kalender von Kollegen dazuholen")),
                        )
                        .child(eingabefeld(&self.kollege, window, cx).bg(s.ground))
                        .children(self.kollege_fehler.clone().map(|f| satz("kollege-fehler", f, SCHRIFT_SMALL, s.alert))),
                )
            })
            .child(ueberschrift("raeume", t!("Räume gerade"), SCHRIFT_HEADLINE, 2).mt(px(ABSTAND_L)))
            .children(self.raumsuche_zeigen(0, s, window, cx))
            .children(self.buch.raeume.iter().enumerate().map(|(i, r)| {
                let (h, m) = (self.heute(), self.jetzt());
                let jetzt = self.buch.belegt_bis(r, h, m);
                let naechster = self.buch.im_raum(r, self.heute()).into_iter().find(|t| t.von > self.jetzt()).map(|t| t.von);
                let (text, farbe) = match (jetzt, naechster) {
                    _ if self.buch.stand(i, self.heute()) == Stand::Laedt => (t!("lädt").into(), s.soft),
                    _ if self.buch.stand(i, self.heute()) == Stand::Unbekannt => (t!("nicht bekannt").into(), s.soft),
                    (Some(bis), _) => (tf!("belegt bis {}", uhr(bis)), s.alert),
                    (_, Some(v)) => (tf!("frei bis {}", uhr(v)), s.good),
                    _ => (t!("frei").into(), s.good),
                };
                let stand = div().flex_none().text_color(farbe).child(text.clone());
                // Mit Haken stehen seine Termine im Kalender. In der Demo stehen gebuchte Räume ohnehin im eigenen.
                if self.buch.vom_server {
                    let haken = self
                        .haken(("raumkalender", i), &r.name, r.an, s.absender(&r.name), s)
                        .accessibility_label(format!("{}, {text}", r.name))
                        .child(div().flex_1())
                        .child(stand)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.buch.raeume[i].an ^= true;
                            raeume_merken(&this.buch.raeume);
                            cx.notify();
                        }));
                    let name = tf!("{} entfernen", r.name);
                    return div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .child(haken.flex_1().min_w_0())
                        .when(!self.alle_raeume.is_empty(), |d| {
                            d.child(self.weg_knopf(("raum-weg", i), name, cx).on_click(cx.listener(move |this, _, _, cx| {
                                this.buch.raum_weg(i);
                                this.offen = None;
                                this.wahl_merken();
                                cx.notify();
                            })))
                        })
                        .into_any_element();
                }
                div()
                    .id(("raumstand", i))
                    .role(Role::Label)
                    .aria_value(format!("{}, {text}", r.name))
                    .flex()
                    .flex_none()
                    .items_center()
                    .h(px(28.))
                    .px(px(ABSTAND_S))
                    .schrift(SCHRIFT_SECONDARY)
                    .child(div().flex_1().child(r.name.clone()))
                    .child(stand)
                    .into_any_element()
            }))
    }

    fn weg_knopf(&self, id: (&'static str, usize), name: String, cx: &mut Context<Self>) -> Button {
        knopf(id, "", Art::Ruhig, cx)
            .tasten_bleiben()
            .accessibility_label(name)
            .size(px(28.))
            .px(px(0.))
            .child(kleinzeichen(zeichen::WEG, 10.))
            .tooltip(kurzhilfe(t!("Entfernen")))
    }

    /// Ein Kalender zum Ein- und Ausschalten, in seiner Farbe.
    fn haken(&self, id: (&'static str, usize), name: &str, an: bool, farbe: Hsla, s: Stil) -> Button {
        // Eigene Farben gibt es dort nicht, sonst wäre das Kästchen unsichtbar.
        let farbe = if s.kontrast { s.accent } else { farbe };
        Button::new(id)
            .accessibility_label(name.to_string())
            .role(Role::CheckBox)
            .aria_toggled(if an { Toggled::True } else { Toggled::False })
            .flex()
            .flex_none()
            .items_center()
            .justify_start()
            .gap(px(10.))
            .h(px(32.))
            .px(px(ABSTAND_S))
            .rounded(px(9.))
            .schrift(SCHRIFT_SECONDARY)
            .drueber(s, move |b| b.bg(s.hauch(0.10)))
            .focus_visible(move |b| ring(b, s.ground, s.accent))
            .child(
                div()
                    .size(px(18.))
                    .flex_none()
                    .rounded(px(6.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .border_2()
                    .border_color(farbe)
                    .when(an, |d| d.bg(farbe).text_color(s.ground).child(kleinzeichen(zeichen::HAKEN, 11.))),
            )
            .child(div().min_w_0().truncate().child(name.to_string()))
    }

    fn kalenderfarbe(&self, i: usize, s: Stil) -> Hsla {
        let fremd = self.buch.kalender.get(i).filter(|k| !k.adresse.is_empty());
        fremd.map_or_else(|| Self::farbe(i, s), |k| s.absender(&k.adresse))
    }

    fn farbe_von(&self, t: &Termin, s: Stil) -> Hsla {
        self.buch.raum_von(t).map_or_else(|| self.kalenderfarbe(t.kalender, s), |r| s.absender(&r.name))
    }

    /// Ein Termin als Block, in den Tagen und im Raumplaner.
    fn block(&self, t: &Termin, ort: &'static str, s: Stil, cx: &mut Context<Self>) -> Stateful<Div> {
        let id = t.id;
        let farbe = self.farbe_von(t, s);
        let zug = Zug { id, titel: t.titel.clone().into() };
        let (gedrueckt, griff) = (self.griff.clone(), self.griff.clone());
        let gewaehlt =
            self.formular.as_ref().and_then(|f| f.schluessel()).or(self.offen.as_ref().map(|o| o.termin.schluessel.as_str()));
        let offen = !t.schluessel.is_empty() && gewaehlt == Some(t.schluessel.as_str());
        let zieht = self.zug.as_ref().is_some_and(|z| z.termin.schluessel == t.schluessel);
        let mehr = match (t.offen, t.serie) {
            (true, _) => t!(", noch nicht beantwortet"),
            (_, true) => t!(", Serie"),
            _ => "",
        };
        let wo = if t.ort.is_empty() { String::new() } else { format!(", {}", t.ort) };
        div()
            .id((ort, id))
            .role(Role::Button)
            .aria_label(format!("{}, {}{wo}{mehr}", t.titel, t.spanne()))
            .tab_index(0)
            // Beim Ziehen muss die Zeile darunter die Maus sehen.
            .when(!cx.has_active_drag(), |d| d.block_mouse_except_scroll())
            .cursor_pointer()
            .overflow_hidden()
            .px(px(8.))
            .rounded(px(9.))
            .schrift(SCHRIFT_SMALL)
            .text_color(s.ink)
            // Erst der Grund, sonst scheinen die Linien durch.
            .bg(if s.kontrast { s.ground } else { s.ground.blend(farbe.opacity(if offen { 0.45 } else { 0.24 })) })
            .when(s.kontrast, |d| d.border_1().border_color(s.ink))
            .drueber(s, move |d| if s.kontrast { d } else { d.bg(s.ground.blend(farbe.opacity(0.36))) })
            .focus_visible(move |d| ring(d, s.ground, s.accent))
            .on_click(cx.listener(move |this, e: &ClickEvent, window, cx| {
                let gleich = if e.click_count() == 2 { Gleich::Bearbeiten } else { Gleich::Ansehen };
                this.oeffnen(id, gleich, window, cx);
                cx.stop_propagation();
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                    this.termin_menue(id, e.position, window, cx);
                    cx.stop_propagation();
                }),
            )
            // Neben dem kleinen Fenster oder dem Menü wäre die Kurzhilfe nur im Weg.
            .when(self.offen.is_none() && self.menue.is_none(), |d| {
                d.tooltip(kurzhilfe(format!("{}, {}{wo}{mehr}", t.titel, t.spanne())))
            })
            // Eine Einladung ohne Antwort ist gestrichelt, wie ein Bleistifteintrag.
            .when(t.offen, |d| d.border_1().border_dashed().border_color(if s.kontrast { s.ink } else { farbe }))
            .when(zieht, |d| d.opacity(0.5))
            .when(!self.buch.nur_ansehen(t) && self.zug.is_none(), |d| {
                d.on_mouse_down(MouseButton::Left, move |e, _, _| gedrueckt.set(e.position.y.into())).on_drag(
                    zug,
                    move |z, wo, window, cx| {
                        // GPUI merkt das Ziehen erst nach einem Stück Weg, das zählt nicht mit.
                        let weg = f32::from(window.mouse_position().y) - griff.get();
                        griff.set(f32::from(wo.y) - weg);
                        cx.new(|_| z.clone())
                    },
                )
            })
    }

    fn tage(&self, tage: Vec<Datum>, spalte: f32, s: Stil, cx: &mut Context<Self>) -> AnyElement {
        let linie = s.hairline;
        let ganztags = tage.iter().any(|t| self.buch.am(*t).iter().any(|t| t.ganztags));
        let einzeln = tage.len() == 1;
        // „Donnerstag“ mit Zahl davor braucht so viel Platz.
        let kurz = spalte < 112.;
        let kopf = div().flex().flex_none().pl(px(ACHSE)).pr(px(ABSTAND_M)).children(tage.iter().enumerate().map(|(i, &tag)| {
            let heute = tag == self.heute();
            div()
                .id(("tag", i))
                .role(Role::ColumnHeader)
                .aria_label(format!("{}, {}", wochentag(tag.wochentag()), tag.lang()))
                .flex_1()
                .min_w_0()
                .flex()
                .items_center()
                .gap(px(6.))
                .px(px(ABSTAND_S))
                .pb(px(6.))
                .schrift(SCHRIFT_SECONDARY)
                .text_color(if tag == self.tag || heute { s.ink } else { s.soft })
                .child(
                    div()
                        .size(px(28.))
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded_full()
                        .schrift(SCHRIFT_HEADLINE)
                        .when(heute, |d| d.bg(s.solid).text_color(s.on_solid))
                        .child(tag.teile().2.to_string()),
                )
                .child(div().truncate().child(tagname(tag.wochentag(), kurz)))
                .when(!einzeln, |d| {
                    d.on_click(cx.listener(move |this, _, _, cx| {
                        this.ansicht = Ansicht::Tag;
                        this.gehe_zu(tag, cx);
                    }))
                })
        }));
        let oben = div().flex().flex_none().pl(px(ACHSE)).pr(px(ABSTAND_M)).children(tage.iter().map(|&tag| {
            let liste: Vec<Termin> = self.buch.am(tag).into_iter().filter(|t| t.ganztags).cloned().collect();
            div()
                .flex_1()
                .min_w_0()
                .px(px(3.))
                .pb(px(6.))
                .flex()
                .flex_col()
                .gap(px(3.))
                .children(liste.iter().map(|t| self.block(t, "ganztags", s, cx).py(px(4.)).truncate().child(t.titel.clone())))
        }));
        let achse = div().w(px(ACHSE)).flex_none().relative().children((1..24).map(|h| {
            div()
                .absolute()
                .top(px(h as f32 * STUNDE - 8.))
                .right(px(ABSTAND_S))
                .schrift(SCHRIFT_SMALL)
                .text_color(s.soft)
                .child(format!("{h}:00"))
        }));
        let spalten = tage.iter().enumerate().map(|(n, &tag)| {
            let liste: Vec<Termin> = self.buch.am(tag).into_iter().filter(|t| !t.ganztags).cloned().collect();
            let plaetze = anordnen(&liste.iter().collect::<Vec<_>>());
            div()
                .relative()
                .flex_1()
                .min_w_0()
                .h_full()
                .border_l_1()
                .border_color(linie)
                .when(tag.wochentag() > 4, |d| d.bg(s.hauch(0.04)))
                .children((0..48).map(|h| {
                    let von = h as Minute * 30;
                    div()
                        .id(("halb", n * 48 + h))
                        .h(px(STUNDE / 2.))
                        .when(h % 2 == 0, |d| d.border_t_1().border_color(linie))
                        .drueber(s, |d| d.bg(s.hauch(0.08)))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.tag = tag;
                            this.anlegen(tag, von, 60, "", window, cx);
                        }))
                        .drag_over::<Zug>(move |d, _, _, _| d.bg(s.hauch(0.32)))
                        .on_drop(cx.listener(move |this, z: &Zug, _, cx| {
                            // Er rückt so weit wie die Maus, nicht mit der Oberkante unter sie.
                            let Some(t) = this.buch.termin(z.id) else { return };
                            let feld = (i64::from(t.von) + (this.griff.get() / massstab() / STUNDE * 60.) as i64).clamp(0, 1439)
                                / 30
                                * 30;
                            let minuten = if t.ganztags { 0 } else { i64::from(von) - feld };
                            this.verlegen(z.id, tag, minuten, cx);
                        }))
                }))
                .children(plaetze.into_iter().filter_map(|p| {
                    let t = liste.iter().find(|t| t.id == p.id)?;
                    let hoch = (p.bis - p.von) as f32 / 60. * STUNDE;
                    // So breit ist der Platz für Text. Wo nur Punkte stünden, bleibt der Block leer, die Kurzhilfe sagt den Rest.
                    let breit = spalte / p.spuren as f32 - 24.;
                    let mit_zeit = hoch >= 40. && breit >= 30.;
                    let zeilen = ((hoch - 10.) / 16.) as usize - usize::from(mit_zeit);
                    let titel = if breit < 26. { vec![] } else { titelzeilen(&t.titel, breit, zeilen) };
                    Some(
                        div()
                            .absolute()
                            .top(px(p.von as f32 / 60. * STUNDE + 1.))
                            .h(px(hoch - 2.))
                            .left(relative(p.spur as f32 / p.spuren as f32))
                            .w(relative(1. / p.spuren as f32))
                            .px(px(3.))
                            .child(
                                self.block(t, "termin", s, cx)
                                    .size_full()
                                    .py(px(4.))
                                    .child(
                                        div()
                                            .schrift(Schrift { staerke: 600., ..SCHRIFT_SMALL })
                                            .children(titel.into_iter().map(|z| div().truncate().child(z))),
                                    )
                                    .when(mit_zeit, |d| {
                                        // Vom Ende blieben sonst nur Punkte. Wie lang es dauert, zeigt schon die Höhe.
                                        let ort = match t.ort.as_str() {
                                            _ if breit < 84. => uhr(t.von),
                                            "" => t.spanne(),
                                            ort => format!("{}, {ort}", t.spanne()),
                                        };
                                        d.child(div().truncate().text_color(s.soft).child(ort))
                                    }),
                            ),
                    )
                }))
                .when(tag == self.heute(), |d| {
                    d.child(
                        div()
                            .absolute()
                            .left_0()
                            .right_0()
                            .top(px(self.jetzt() as f32 / 60. * STUNDE - 1.))
                            .h(px(2.))
                            .bg(s.pulse)
                            .child(div().absolute().left(px(-4.)).top(px(-3.)).size(px(8.)).rounded_full().bg(s.pulse)),
                    )
                })
        });
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(kopf)
            .when(ganztags, |d| d.child(oben))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .border_t_1()
                    .border_color(linie)
                    .child(div().id("stunden").size_full().overflow_y_scroll().track_scroll(&self.rollen).child(
                        div().h(px(24. * STUNDE)).flex().pr(px(ABSTAND_M)).child(achse).children(spalten.collect::<Vec<_>>()),
                    ))
                    .child(div().absolute().inset_0().child(Scrollbar::vertical(&self.rollen))),
            )
            .into_any_element()
    }

    fn monat(&self, kurz: bool, hoch: f32, s: Stil, cx: &mut Context<Self>) -> AnyElement {
        let erster = self.tag.monatsanfang().montag();
        let monat = self.tag.teile().1;
        // Meist reichen fünf Wochen.
        let wochen = if (erster + 35).teile().1 == monat { 6 } else { 5 };
        // Nur so viele Termine, wie ganz hineinpassen.
        let platz = ((hoch / wochen as f32 - 29.) / 23.).max(0.) as usize;
        div()
            .size_full()
            .flex()
            .flex_col()
            .px(px(ABSTAND_M))
            .pb(px(ABSTAND_S))
            .child(div().flex().flex_none().pb(px(6.)).children([0, 1, 2, 3, 4, 5, 6].map(|t| {
                div().flex_1().min_w_0().px(px(8.)).schrift(SCHRIFT_SMALL).text_color(s.soft).truncate().child(tagname(t, kurz))
            })))
            .children((0..wochen).map(|w| {
                div().flex_1().min_h_0().flex().children((0..7).map(|t| {
                    let tag = erster + (w * 7 + t);
                    let liste: Vec<Termin> = self.buch.am(tag).into_iter().cloned().collect();
                    let (mehr, heute) = (liste.len().saturating_sub(platz), tag == self.heute());
                    div()
                        .id(("monatstag", (w * 7 + t) as usize))
                        .role(Role::Button)
                        .aria_label(tf!("{}, {} Termine", tag.lang(), liste.len()))
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .overflow_hidden()
                        .p(px(4.))
                        .flex()
                        .flex_col()
                        .gap(px(3.))
                        .border_t_1()
                        .border_l_1()
                        .border_color(s.hairline)
                        .when(tag == self.tag, |d| d.bg(s.hauch(0.10)))
                        .drueber(s, |d| d.bg(s.hauch(0.08)))
                        .drag_over::<Zug>(move |d, _, _, _| d.bg(s.hauch(0.32)))
                        .on_drop(cx.listener(move |this, z: &Zug, _, cx| {
                            this.verlegen(z.id, tag, 0, cx);
                        }))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.ansicht = Ansicht::Tag;
                            this.gehe_zu(tag, cx);
                        }))
                        .child(
                            div()
                                .flex()
                                .flex_none()
                                .items_center()
                                .justify_between()
                                .child(
                                    div()
                                        .size(px(24.))
                                        .flex_none()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .rounded_full()
                                        .schrift(SCHRIFT_SMALL)
                                        .text_color(if tag.teile().1 == monat { s.ink } else { s.soft })
                                        .when(heute, |d| d.bg(s.solid).text_color(s.on_solid))
                                        .child(tag.teile().2.to_string()),
                                )
                                // Neben der Zahl ist immer Platz, unter den Terminen nicht.
                                .when(mehr > 0, |d| {
                                    let text = if kurz { format!("+{mehr}") } else { tf!("noch {mehr}"; mehr) };
                                    d.child(div().pr(px(4.)).truncate().schrift(SCHRIFT_SMALL).text_color(s.soft).child(text))
                                }),
                        )
                        .children(liste.iter().take(platz).map(|t| {
                            // Schmal passt nur eins von beiden, da sagt der Titel mehr.
                            let zeit = if t.ganztags || kurz { String::new() } else { format!("{} ", uhr(t.von)) };
                            self.block(t, "im-monat", s, cx).flex_none().py(px(2.)).truncate().child(format!("{zeit}{}", t.titel))
                        }))
                }))
            }))
            .into_any_element()
    }

    /// Alle Räume untereinander, der Tag quer. Ein Klick in eine Lücke bucht.
    fn raumplaner(&self, breit: f32, s: Stil, cx: &mut Context<Self>) -> AnyElement {
        let dauer = (RAUMZEIT.end - RAUMZEIT.start) as f32;
        let anteil = |m: Minute| (m.clamp(RAUMZEIT.start, RAUMZEIT.end) - RAUMZEIT.start) as f32 / dauer;
        let stunden = (RAUMZEIT.end - RAUMZEIT.start) as usize / 60;
        let tag = self.tag;
        // Schmal gehört der Platz den Zeiten.
        let eng = breit < 560.;
        let name = if eng { 104. } else { 170. };
        let breit = breit - name;
        let hilfe = match self.buch.raeume.is_empty() && !self.alle_raeume.is_empty() {
            true => t!("Such unter „Räume gerade“ die Räume, die du brauchst. Dann stehen sie hier."),
            false => t!("Klick in eine Lücke, um den Raum zu buchen."),
        };
        let kopf = div().flex().flex_none().pl(px(name)).pb(px(4.)).children((0..stunden).map(|h| {
            // Zwei Ziffern brauchen Luft, sonst steht nur jede zweite Stunde da.
            let zeigen = breit / stunden as f32 >= 22. || h % 2 == 0;
            let h = RAUMZEIT.start / 60 + h as Minute;
            let feld = div().flex_1().min_w_0().whitespace_nowrap().schrift(SCHRIFT_SMALL).text_color(s.soft);
            feld.when(zeigen, |d| d.child(format!("{h}")))
        }));
        div()
            .id("raumplaner")
            .size_full()
            .overflow_y_scroll()
            .px(px(ABSTAND_L))
            .pb(px(ABSTAND_L))
            .flex()
            .flex_col()
            .gap(px(ABSTAND_S))
            .child(kopf)
            .children(self.buch.raeume.iter().enumerate().map(|(r, raum)| {
                let belegt: Vec<Termin> = self.buch.im_raum(raum, tag).into_iter().cloned().collect();
                let info = match self.buch.stand(r, tag) {
                    Stand::Bekannt => raum.info.clone(),
                    Stand::Laedt => t!("Wird geladen").into(),
                    Stand::Unbekannt => t!("Belegung nicht bekannt").into(),
                };
                div()
                    .id(("raum", r))
                    .role(Role::Group)
                    .aria_label(format!("{}, {info}", raum.name))
                    .flex()
                    .flex_none()
                    .items_center()
                    .h(px(72.))
                    .rounded(px(ECKE_ROW))
                    .bg(s.surface)
                    .when(s.kontrast, |d| d.border_1().border_color(s.ink))
                    .child(
                        div()
                            .w(px(name))
                            .flex_none()
                            .px(px(if eng { ABSTAND_M } else { ABSTAND_L }))
                            .child(div().schrift(SCHRIFT_HEADLINE).truncate().child(raum.name.clone()))
                            .child(div().schrift(SCHRIFT_SMALL).text_color(s.soft).truncate().child(info)),
                    )
                    .child(
                        div()
                            .relative()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .flex()
                            .children((0..stunden * 2).map(|h| {
                                let von = RAUMZEIT.start + h as Minute * 30;
                                let belegt = |bis| self.buch.belegt(raum, (tag, von), (tag, bis), None).is_some();
                                let frei = self.buch.stand(r, tag) == Stand::Bekannt && !belegt(von + 30);
                                // Eine Stunde, außer es ist vorher schon wieder belegt.
                                let dauer = if belegt(von + 60) { 30 } else { 60 };
                                let name = raum.name.clone();
                                div()
                                    .id(("frei", r * 100 + h))
                                    .flex_1()
                                    .h_full()
                                    .when(h % 2 == 0, |d| d.border_l_1().border_color(s.hairline))
                                    .when(frei, |d| {
                                        d.role(Role::Button)
                                            .aria_label(tf!("{name}, {} frei, buchen", uhr(von); name))
                                            .cursor_pointer()
                                            .drueber(s, |d| d.bg(s.hauch(0.24)))
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                this.anlegen(tag, von, dauer, &name, window, cx);
                                            }))
                                    })
                            }))
                            .children(belegt.iter().filter(|t| anteil(t.von) < anteil(t.bis)).map(|t| {
                                div()
                                    .absolute()
                                    .top(px(8.))
                                    .bottom(px(8.))
                                    .left(relative(anteil(t.von)))
                                    .w(relative(anteil(t.bis) - anteil(t.von)))
                                    .px(px(2.))
                                    .child(self.block(t, "belegt", s, cx).size_full().py(px(6.)).when(
                                        (anteil(t.bis) - anteil(t.von)) * breit >= 44.,
                                        |d| {
                                            d.child(
                                                div()
                                                    .schrift(Schrift { staerke: 600., ..SCHRIFT_SMALL })
                                                    .truncate()
                                                    .child(t.titel.clone()),
                                            )
                                            .child(
                                                div().truncate().text_color(s.soft).child(
                                                    if (anteil(t.bis) - anteil(t.von)) * breit < 104. {
                                                        uhr(t.von)
                                                    } else {
                                                        t.spanne()
                                                    },
                                                ),
                                            )
                                        },
                                    ))
                            }))
                            .when(tag == self.heute(), |d| {
                                let x = relative(anteil(self.jetzt()));
                                d.child(div().absolute().top_0().bottom_0().left(x).w(px(2.)).bg(s.pulse))
                            }),
                    )
            }))
            .child(satz("raumhilfe", hilfe, SCHRIFT_SECONDARY, s.soft).mt(px(ABSTAND_S)))
            .into_any_element()
    }
}

/// Der Titel in Zeilen, gebrochen nur zwischen Wörtern. Was nicht passt, endet auf Punkte statt mitten im Wort.
fn titelzeilen(titel: &str, breit: f32, zeilen: usize) -> Vec<String> {
    // So breit ist ein Buchstabe in dieser Schrift ungefähr, eher etwas mehr.
    let passt = (breit / 7.).max(1.) as usize;
    let mut aus: Vec<String> = vec![];
    for wort in titel.split_whitespace() {
        let voll = aus.len() >= zeilen.max(1);
        match aus.last_mut() {
            Some(z) if voll || z.chars().count() + 1 + wort.chars().count() <= passt => {
                z.push(' ');
                z.push_str(wort);
            }
            _ => aus.push(wort.into()),
        }
    }
    aus
}

/// Die Termine der Demo kommen aus dem Speicher, wie sonst vom Server.
fn leer(b: Buch) -> Buch {
    Buch::neu(b.kalender, b.raeume, vec![])
}

impl Render for KalenderSeite {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let s = Stil::von(cx);
        let breite = window.viewport_size().width;
        self.nachholen(window, cx);
        // Schmal nimmt der Termin den ganzen Platz. Sonst schwebt er neben dem Klick, das Formular steht rechts.
        let schmal = breite < px(860.);
        let formular = self.rechts(schmal, s, window, cx);
        let karte = if schmal { None } else { self.karte_zeigen(s, window, cx) };
        let montag = self.tag.montag();
        let mit_seite = breite >= px(if formular.is_some() { 1400. } else { 1000. });
        let neben = if mit_seite { 250. } else { 0. } + if formular.is_some() { 340. } else { 0. };
        // Schmal zählt jeder Punkt, da stimmt es genauer.
        let spalte = |tage: f32| (masse(breite) - neben - if schmal { 140. } else { 170. }) / tage;
        let mitte = (!schmal || formular.is_none()).then(|| match self.ansicht {
            _ if self.suche.is_some() => {
                self.suche.as_ref().map_or(div(), |x| self.suche_zeigen(x, s, window, cx)).into_any_element()
            }
            Ansicht::Tag => self.tage(vec![self.tag], spalte(1.), s, cx),
            Ansicht::Arbeitswoche => self.tage((0..5).map(|i| montag + i).collect(), spalte(5.), s, cx),
            Ansicht::Woche => self.tage((0..7).map(|i| montag + i).collect(), spalte(7.), s, cx),
            Ansicht::Monat => self.monat(
                spalte(7.) < 112.,
                masse(window.viewport_size().height) - if breite < px(560.) { 194. } else { 170. },
                s,
                cx,
            ),
            Ansicht::Raeume => self.raumplaner(masse(breite) - neben - 128., s, cx),
        });
        let seite = mit_seite.then(|| self.seite(s, window, cx));
        let titel = if self.suche.is_some() { t!("Suche").into() } else { self.titel() };
        let woche = match self.ansicht {
            _ if self.suche.is_some() => String::new(),
            Ansicht::Monat => String::new(),
            // Sonst reicht es nicht für das ganze Datum.
            _ if breite < px(560.) => String::new(),
            _ => tf!("Woche {}", self.tag.woche()),
        };
        let laedt = self.draht.is_some() && self.monate().iter().any(|m| self.gefragt.contains(m) && !self.da.contains(m));
        let woche = if laedt { tf!("{woche}  Termine werden geladen."; woche).trim_start().to_string() } else { woche };
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(kopf(self.band(breite, s, cx), s))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .pt(px(ABSTAND_M))
                    .flex()
                    .children(seite.map(|d| div().w(px(260.)).h_full().flex_none().pl(px(ABSTAND_M)).pb(px(ABSTAND_M)).child(d)))
                    .children(mitte.map(|m| {
                        div()
                            .id("kalendermitte")
                            .role(Role::Group)
                            .aria_label(self.titel())
                            .track_focus(&self.fokus)
                            .on_key_down(cx.listener(Self::taste))
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .flex()
                            .flex_col()
                            .rounded(px(ECKE_FIELD))
                            .focus_visible(move |d| ring(d, s.ground, s.accent))
                            .child(
                                div()
                                    .flex()
                                    .flex_none()
                                    .items_baseline()
                                    .gap(px(ABSTAND_M))
                                    .px(px(ABSTAND_L))
                                    .pb(px(ABSTAND_M))
                                    .child(ueberschrift("zeitraum", titel, SCHRIFT_SECTION, 1).truncate())
                                    .child(satz("kw", woche, SCHRIFT_SECONDARY, s.soft).flex_none()),
                            )
                            .child(div().flex_1().min_h_0().child(m))
                    }))
                    .children(formular.map(|d| {
                        if schmal {
                            d.flex_1().min_w_0()
                        } else {
                            d.w(px(340.)).flex_none().border_l_1().border_color(s.hairline)
                        }
                    })),
            )
            .children(self.verworfen.as_ref().map(|_| {
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(ABSTAND_S))
                    .h(px(32.))
                    .px(px(ABSTAND_L))
                    .border_t_1()
                    .border_color(s.hairline)
                    .child(satz("termin-verworfen", t!("Termin verworfen."), SCHRIFT_SMALL, s.ink))
                    .child(
                        Button::new("termin-rueck")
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
            .children(self.meldung.clone().or_else(|| self.ladefehler.clone()).map(|m| {
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .h(px(32.))
                    .px(px(ABSTAND_L))
                    .border_t_1()
                    .border_color(s.hairline)
                    .child(satz("kalendermeldung", m, SCHRIFT_SMALL, s.ink))
            }))
            .children(karte)
            .children(self.menue_zeichnen(cx))
    }
}

#[cfg(test)]
mod tests {
    use super::titelzeilen;

    #[test]
    fn titel_bricht_nur_zwischen_woertern() {
        assert_eq!(titelzeilen("Planung Januar", 56., 3), ["Planung", "Januar"]);
        assert_eq!(titelzeilen("Planung Januar", 200., 3), ["Planung Januar"]);
        assert_eq!(titelzeilen("Rückruf Mia Köhler", 50., 1), ["Rückruf Mia Köhler"]);
        assert_eq!(titelzeilen("Eins zwei drei vier", 30., 2), ["Eins", "zwei drei vier"]);
        assert_eq!(titelzeilen("Bewerbungsgespräch", -9., 0), ["Bewerbungsgespräch"]);
        assert!(titelzeilen("  ", 50., 2).is_empty());
    }
}

#[cfg(test)]
mod raumwahl {
    // Nicht alles: GPUI hat ein eigenes `test`, das ruft sich hier endlos selbst auf.
    use super::{RAEUME, RAUMTREFFER, Raum, gewaehlt, raeume_waehlen, raumsuche};

    fn raum(i: usize) -> Raum {
        let info = if i % 2 == 0 { "8 Plätze, Hamburg" } else { "4 Plätze, München" };
        Raum { name: format!("Raum {i}"), info: info.into(), adresse: format!("raum{i}@firma.example"), an: true }
    }

    #[test]
    fn viele_raeume_zur_auswahl() {
        let wenige: Vec<_> = (0..RAEUME).map(raum).collect();
        let (da, alle) = raeume_waehlen(wenige);
        assert_eq!((da.len(), alle.len()), (RAEUME, 0));
        let alle: Vec<_> = (0..3000).map(raum).collect();
        let namen = |r: &[Raum]| r.iter().map(|r| r.name.clone()).collect::<Vec<_>>();
        // Was es nicht mehr gibt, fällt weg.
        assert_eq!(
            namen(&gewaehlt(&alle, "Raum7@firma.example\nweg@firma.example\nraum2@firma.example\n")),
            ["Raum 7", "Raum 2"]
        );
        let viele: String = alle.iter().map(|r| r.adresse.clone() + "\n").collect();
        assert_eq!(gewaehlt(&alle, &viele).len(), RAEUME);
        assert!(raumsuche(&alle, "  ").is_empty());
        assert_eq!(raumsuche(&alle, "2998 hamb")[0].name, "Raum 2998");
        assert!(raumsuche(&alle, "2998 münchen").is_empty());
        assert_eq!(raumsuche(&alle, "raum").len(), RAUMTREFFER + 1);
    }
}
