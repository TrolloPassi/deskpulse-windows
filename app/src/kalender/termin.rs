//! Ein Termin: ansehen und beantworten im kleinen Fenster neben dem Klick, anlegen und ändern auf der rechten Seite.

use super::{KalenderSeite, MailAn};
use crate::stil::px;
use crate::{echt::Auftrag, feld, stil::*, teile::*};
use deskpulse_kern::{
    datum::{Datum, Minute, uhr, uhr_lesen, wochentag, wochentag_kurz},
    einstellungen,
    frei::{self, Lage, Zeitraum},
    kalender::{BELEGUNG, Raum, Stand, Termin},
    mail::{Wer, pfeil},
    serie::{Art as SerienArt, Ende, Takt},
    text::zeigbar,
};
use deskpulse_kern::{t, tf};
use deskpulse_konto::{
    Erg, Fehler, LEUTE_JE_FRAGE, Person,
    speicher::einfach,
    termin::{Details, Ergebnis, Frage, Gast, Planung, Rolle, Tun, Umfang, Versand, Zusage},
    zeit::Zeit,
};
use gpui_kit::{
    base::{
        Button,
        input::{InputAccessibility, InputEvent, InputState, MoveDown, MoveUp, Textarea, TextareaState},
    },
    prelude::*,
    *,
};
use std::{collections::HashMap, time::Duration};

/// Was man in den Menüs des Formulars wählt.
#[derive(Clone, Copy, PartialEq)]
pub enum Wahl {
    Erinnerung(Option<u32>),
    Zeigen(Lage),
    Privat(bool),
    Serie(Option<SerienArt>),
    /// Aus dem Rechtsklick auf einen Termin.
    Auf(usize, Gleich),
}

/// Was gleich nach dem Öffnen kommt, sobald die Einzelheiten da sind.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Gleich {
    Ansehen,
    Bearbeiten,
    Loeschen,
}

const ERINNERUNGEN: [(Option<u32>, &str); 9] = [
    (None, "Keine"),
    (Some(0), "Zum Beginn"),
    (Some(5), "5 Minuten vorher"),
    (Some(15), "15 Minuten vorher"),
    (Some(30), "30 Minuten vorher"),
    (Some(60), "1 Stunde vorher"),
    (Some(1080), "18 Stunden vorher"),
    (Some(1440), "1 Tag vorher"),
    (Some(10080), "1 Woche vorher"),
];
const ZEIGEN: [(Lage, &str); 5] = [
    (Lage::Frei, "Frei"),
    (Lage::Vorbehalt, "Mit Vorbehalt"),
    (Lage::Beschaeftigt, "Beschäftigt"),
    (Lage::Abwesend, "Abwesend"),
    (Lage::Anderswo, "Arbeitet woanders"),
];

type Punkte = Vec<(Wahl, String)>;

/// Was es bei „Erinnerung“ und „Anzeigen als“ zu wählen gibt.
fn wahlen() -> (Punkte, Punkte) {
    (
        ERINNERUNGEN.iter().map(|(m, t)| (Wahl::Erinnerung(*m), t!(*t).to_string())).collect(),
        ZEIGEN.iter().map(|(l, t)| (Wahl::Zeigen(*l), t!(*t).to_string())).collect(),
    )
}

fn erinnerung_text(m: Option<u32>) -> String {
    ERINNERUNGEN.iter().find(|(x, _)| *x == m).map_or_else(|| tf!("{} Minuten vorher", m.unwrap_or(0)), |(_, t)| t!(*t).into())
}

fn zeigen_text(l: Lage) -> &'static str {
    ZEIGEN.iter().find(|(x, _)| *x == l).map_or(t!("Beschäftigt"), |(_, t)| t!(*t))
}

/// Der Satz zu einem Fehler. Was nicht geht, steht schon ganz im Grund.
fn grund(f: &Fehler) -> String {
    if let Fehler::Fehlt(s) = f { s.clone() } else { f.text() }
}

/// Der angesehene Termin.
pub(super) struct Offen {
    pub termin: Termin,
    /// Hier wurde geklickt, daneben steht das kleine Fenster.
    ort: Point<Pixels>,
    details: Option<Result<Details, String>>,
    frage: Option<Nachfrage>,
    notiz: Entity<InputState>,
    /// An wen die Einladung noch gehen soll.
    weiter: Option<Entity<InputState>>,
    /// Tag, Beginn und Ende, die besser passen.
    vorschlag: Option<[Entity<InputState>; 3]>,
    laeuft: bool,
    fehler: Option<String>,
    gleich: Gleich,
}

impl Offen {
    /// Ob hier etwas steht, das ein Klick daneben kosten würde.
    fn getippt(&self, cx: &App) -> bool {
        let da = |e: &Entity<InputState>| !e.read(cx).value().trim().is_empty();
        // Die drei Felder für eine andere Zeit sind von Anfang an gefüllt.
        da(&self.notiz) || self.weiter.as_ref().is_some_and(da) || self.vorschlag.is_some()
    }
}

/// Was vor dem Absenden noch zu klären ist.
#[derive(Clone)]
enum Nachfrage {
    Loeschen,
    Antworten(Zusage),
    Verschieben(Box<Planung>),
}

/// Ein Termin, der gerade verschoben wird.
pub(super) struct Verlegung {
    pub termin: Termin,
    minuten: i64,
}

/// Für wann nach jemandem gefragt wurde und was dabei herauskam.
type Auskunft = (Datum, Datum, Option<Result<Vec<Zeitraum>, String>>);

pub(super) struct Formular {
    /// Leer bei einem neuen Termin.
    alt: Option<(Termin, Details)>,
    /// Aus dem Kalender eines anderen. Die Nummer des Kalenders kann sich ändern, solange das Formular offen ist.
    fremd: bool,
    titel: Entity<InputState>,
    ort: Entity<InputState>,
    tag: Entity<InputState>,
    von: Entity<InputState>,
    bis_tag: Entity<InputState>,
    bis: Entity<InputState>,
    text: Entity<TextareaState>,
    leute: Entity<InputState>,
    abstand: Entity<InputState>,
    serie_bis: Entity<InputState>,
    ganztags: bool,
    /// So lang ist der Termin, in Minuten. Rückt der Beginn, rückt das Ende mit.
    laenge: i64,
    kalender: usize,
    gaeste: Vec<Gast>,
    raeume: Vec<Wer>,
    zeigen: Lage,
    erinnerung: Option<u32>,
    privat: bool,
    serie: Option<SerienArt>,
    zeiten: HashMap<String, Auskunft>,
    treffer: Option<Result<Vec<Person>, String>>,
    /// Wen Eingabe aus den Vorschlägen nimmt. Die Pfeiltasten wandern.
    wahl: usize,
    fehler: Option<String>,
    /// Bei einer Serie: nur dieser oder alle?
    fragt: bool,
    laeuft: bool,
    /// Was gerade beim Server ist. Nur die Antwort darauf gehört hierher.
    sendet: Option<Tun>,
    /// Esc hat die Vorschläge zugemacht.
    zu: bool,
    /// Was dastand, als es aufging.
    anfang: String,
    _suche: Task<()>,
    _abos: Vec<Subscription>,
}

impl Formular {
    pub fn schluessel(&self) -> Option<&str> {
        self.alt.as_ref().map(|(t, _)| t.schluessel.as_str())
    }

    fn wert(e: &Entity<InputState>, cx: &App) -> String {
        e.read(cx).value().trim().to_string()
    }

    pub(super) fn raumadressen(&self) -> Vec<String> {
        self.raeume.iter().map(|w| w.adresse.clone()).collect()
    }

    /// Alles, was jemand eintragen kann, zum Vergleichen.
    fn inhalt(&self, cx: &App) -> String {
        let felder =
            [&self.titel, &self.ort, &self.tag, &self.von, &self.bis_tag, &self.bis, &self.leute, &self.serie_bis, &self.abstand];
        let felder = felder.map(|e| Self::wert(e, cx));
        let gaeste: Vec<_> = self.gaeste.iter().map(|g| (&g.wer.adresse, format!("{:?}", g.rolle))).collect();
        let raeume: Vec<_> = self.raeume.iter().map(|w| &w.adresse).collect();
        let wahl = (self.ganztags, self.zeigen, self.erinnerung, self.privat, self.serie, self.kalender);
        format!("{felder:?}{gaeste:?}{raeume:?}{wahl:?}{}", self.text.read(cx).value())
    }

    /// Das Feld, in dem die Tastatur steht, sonst der Titel.
    fn fokus(&self, zuletzt: Option<&FocusHandle>, cx: &App) -> FocusHandle {
        let felder = [&self.ort, &self.tag, &self.von, &self.bis_tag, &self.bis, &self.leute, &self.abstand, &self.serie_bis];
        let felder = felder.into_iter().map(|e| e.focus_handle(cx)).chain([self.text.focus_handle(cx)]);
        felder.into_iter().find(|f| Some(f) == zuletzt).unwrap_or_else(|| self.titel.focus_handle(cx))
    }

    fn beginn(&self, heute: Datum, cx: &App) -> Result<Zeit, String> {
        let tag = Datum::lesen(&Self::wert(&self.tag, cx), heute)
            .ok_or(t!("Das Datum beim Beginn passt nicht. Schreib es so: 24.12.2026."))?;
        if self.ganztags {
            return Ok(Zeit::neu(tag, 0));
        }
        let m = uhr_lesen(&Self::wert(&self.von, cx)).ok_or(t!("Der Beginn passt nicht. Schreib ihn so: 14:30."))?;
        Ok(Zeit::neu(tag, m).plus(0))
    }

    fn ende(&self, heute: Datum, cx: &App) -> Result<Zeit, String> {
        // Ohne Jahr zählt es ab dem Beginn.
        let ab = Datum::lesen(&Self::wert(&self.tag, cx), heute).unwrap_or(heute);
        let tag = Datum::lesen(&Self::wert(&self.bis_tag, cx), ab)
            .ok_or(t!("Das Datum beim Ende passt nicht. Schreib es so: 24.12.2026."))?;
        if self.ganztags {
            return Ok(Zeit::neu(tag + 1, 0));
        }
        let m = uhr_lesen(&Self::wert(&self.bis, cx)).ok_or(t!("Das Ende passt nicht. Schreib es so: 15:30."))?;
        Ok(Zeit::neu(tag, m).plus(0))
    }

    fn zeit(&self, heute: Datum, cx: &App) -> Result<(Zeit, Zeit), String> {
        Ok((self.beginn(heute, cx)?, self.ende(heute, cx)?))
    }

    /// Ein ganzer Tag zählt wie eine Stunde. Schaltet jemand zurück, bleibt es dabei.
    fn laenge_messen(&mut self, heute: Datum, cx: &App) {
        if let Ok((von, bis)) = self.zeit(heute, cx)
            && bis > von
        {
            self.laenge = if self.ganztags { von.bis(bis) - 1380 } else { von.bis(bis) };
        }
    }

    fn planung(&self, heute: Datum, cx: &App) -> Result<Planung, String> {
        let (von, bis) = self.zeit(heute, cx)?;
        let vorher = self.alt.as_ref().map(|(_, d)| &d.plan);
        let serie = match self.serie {
            None => vorher.and_then(|p| p.serie.clone()),
            Some(art) => {
                let alle = if art.einheit().is_some() { Self::wert(&self.abstand, cx) } else { "1".into() };
                let alle = alle.parse().map_err(|_| t!("Beim Wiederholen fehlt eine Zahl."))?;
                let ende = Self::wert(&self.serie_bis, cx);
                let ende = match ende.as_str() {
                    "" => None,
                    e => Some(Datum::lesen(e, von.tag).ok_or(t!("Das Ende der Serie passt nicht. Schreib es so: 24.12.2026."))?),
                };
                Some(art.serie(von.tag, alle, ende)?)
            }
        };
        let offen = Self::wert(&self.leute, cx);
        if !offen.is_empty() {
            return Err(tf!("„{offen}“ ist noch nicht eingeladen. Wähle jemanden aus oder leere das Feld."; offen));
        }
        let raum = |w: &Wer| {
            let schon = vorher.and_then(|p| p.gaeste.iter().find(|g| g.rolle == Rolle::Raum && g.wer.adresse == w.adresse));
            schon.cloned().unwrap_or_else(|| Gast::neu(w.clone(), Rolle::Raum))
        };
        let p = Planung {
            titel: Self::wert(&self.titel, cx),
            ort: Self::wert(&self.ort, cx),
            text: self.text.read(cx).value().trim_end().to_string(),
            von,
            bis,
            ganztags: self.ganztags,
            gaeste: self.gaeste.iter().cloned().chain(self.raeume.iter().map(raum)).collect(),
            zeigen: self.zeigen,
            erinnerung: self.erinnerung,
            privat: self.privat,
            serie,
            kalender: self.kalender,
            wo: String::new(),
        };
        p.pruefen()?;
        Ok(p)
    }
}

/// „Jana Weber, Tom Öztürk und 3 weitere"
fn namen(gaeste: &[Gast]) -> String {
    let n: Vec<String> = gaeste.iter().map(|g| zeigbar(g.wer.text())).collect();
    match n.len() {
        0 => t!("niemanden").into(),
        1 => n[0].clone(),
        l @ 2..=4 => tf!("{} und {}", n[..l - 1].join(", "), n[l - 1]),
        l => tf!("{} und {} weitere", n[..3].join(", "), l - 3),
    }
}

fn tag_text(d: Datum) -> String {
    format!("{}, {}", wochentag(d.wochentag()), d.lang())
}

/// Tag und Uhrzeit in zwei Zeilen, auch über mehrere Tage.
fn vorschlag_lesen([tag, von, bis]: &[Entity<InputState>; 3], bisher: (Zeit, Zeit), cx: &App) -> Result<(Zeit, Zeit), String> {
    let wert = |e: &Entity<InputState>| e.read(cx).value().to_string();
    let tag = Datum::lesen(&wert(tag), bisher.0.tag).ok_or(t!("Der Tag passt nicht. Schreib ihn so: 28.12.2026."))?;
    let zeit = |e| uhr_lesen(&wert(e)).ok_or(t!("Die Uhrzeit passt nicht. Schreib sie so: 8:00."));
    let (von, bis) = (zeit(von)?, zeit(bis)?);
    if bis <= von {
        return Err(t!("Das Ende liegt vor dem Beginn.").into());
    }
    let neu = (Zeit::neu(tag, von), Zeit::neu(tag, bis));
    if neu == bisher { Err(t!("Das ist die Zeit von jetzt. Trag eine andere ein.").into()) } else { Ok(neu) }
}

fn wann_text(von: Zeit, bis: Zeit, ganztags: bool) -> (String, String) {
    if ganztags {
        let letzter = bis.tag + -1;
        return if letzter <= von.tag {
            (tag_text(von.tag), t!("ganztägig").into())
        } else {
            (tag_text(von.tag), tf!("ganztägig bis {}", tag_text(letzter)))
        };
    }
    if von.tag == bis.tag || (bis.minute == 0 && bis.tag == von.tag + 1) {
        let ende: Minute = if bis.tag == von.tag { bis.minute } else { 1440 };
        return (tag_text(von.tag), tf!("{} bis {}", uhr(von.minute), uhr(ende)));
    }
    (tag_text(von.tag), tf!("{} bis {}, {}", uhr(von.minute), tag_text(bis.tag), uhr(bis.minute)))
}

pub fn zusage_text(z: Zusage) -> &'static str {
    match z {
        Zusage::Offen => t!("keine Antwort"),
        Zusage::Ja => t!("zugesagt"),
        Zusage::Vorbehalt => t!("mit Vorbehalt"),
        Zusage::Nein => t!("abgelehnt"),
    }
}

fn zusage_farbe(z: Zusage, s: Stil) -> Hsla {
    match z {
        Zusage::Offen => s.soft,
        Zusage::Ja => s.good,
        Zusage::Vorbehalt => s.ink,
        Zusage::Nein => s.alert,
    }
}

fn adresse_gut(a: &str) -> bool {
    let mut t = a.split('@');
    let (vorn, hinten, mehr) = (t.next().unwrap_or(""), t.next().unwrap_or(""), t.next());
    mehr.is_none() && !vorn.is_empty() && hinten.contains('.') && !a.chars().any(|c| c.is_whitespace() || "<>\"".contains(c))
}

fn punkt(z: Zeit) -> frei::Punkt {
    (z.tag, z.minute)
}

impl MitMenue<Wahl> for KalenderSeite {
    fn menue(&mut self) -> &mut Option<Menue<Wahl>> {
        &mut self.menue
    }

    fn menue_tun(&mut self, tun: Wahl, window: &mut Window, cx: &mut Context<Self>) {
        if let Wahl::Auf(id, gleich) = tun {
            return self.oeffnen(id, gleich, window, cx);
        }
        if self.formular.is_none() {
            return self.schnell_aendern(tun, cx);
        }
        if let Some(f) = &mut self.formular {
            match tun {
                Wahl::Erinnerung(m) => f.erinnerung = m,
                Wahl::Zeigen(l) => f.zeigen = l,
                Wahl::Privat(an) => f.privat = an,
                Wahl::Serie(a) => f.serie = a,
                Wahl::Auf(..) => {}
            }
            f.fehler = None;
        }
        cx.notify();
    }
}

impl KalenderSeite {
    /// Geht an den Server. In der Demo ist die Antwort sofort da.
    pub(super) fn fragen(&mut self, f: Frage, cx: &mut Context<Self>) {
        match &self.draht {
            Some(d) => d.holen(Auftrag::Termin(f)),
            None => {
                let e = f.ausfuehren(&mut self.speicher, None);
                self.ergebnis(e, cx);
            }
        }
    }

    pub fn ergebnis(&mut self, e: Ergebnis, cx: &mut Context<Self>) {
        match e {
            Ergebnis::Offen(id, erg) => self.details_da(&id, erg, cx),
            Ergebnis::Getan(tun, erg) => self.getan(&tun, erg, cx),
            Ergebnis::Suche(text, erg) => self.suche_da(&text, erg.map_err(|f| grund(&f))),
            Ergebnis::Zeiten(alle, von, bis) => {
                for (adresse, z) in alle {
                    if let Some(a) =
                        self.formular.as_mut().and_then(|f| f.zeiten.get_mut(&adresse)).filter(|a| (a.0, a.1) == (von, bis))
                    {
                        a.2 = Some(z);
                    }
                }
            }
            Ergebnis::Leute(text, erg) => {
                if let Some(f) = self.formular.as_mut().filter(|f| Formular::wert(&f.leute, cx) == text) {
                    f.treffer = Some(erg.map_err(|f| grund(&f)));
                }
            }
        }
        cx.notify();
    }

    /// Es hat sich etwas geändert, alles Geholte gilt als alt.
    pub fn neu_laden(&mut self) {
        self.gefragt.clear();
        self.fremd_gefragt.clear();
        self.laden();
    }

    /// Der Knopf, der die Tastatur hatte, ist gleich weg. Ohne das liefen Entf und Pfeile danach ins Leere.
    fn tasten_zurueck(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.fokus_hier(window.focused(cx).as_ref(), cx).focus(window, cx);
        cx.notify();
    }

    pub fn fokus_hier(&self, zuletzt: Option<&FocusHandle>, cx: &App) -> FocusHandle {
        self.formular.as_ref().map_or_else(|| self.fokus.clone(), |f| f.fokus(zuletzt, cx))
    }

    pub fn etwas_offen(&self) -> bool {
        self.formular.is_some()
    }

    /// Ob im Formular etwas steht, das sonst nirgends steht.
    pub fn angefangen(&self, cx: &App) -> bool {
        self.formular.as_ref().is_some_and(|f| f.laeuft || f.inhalt(cx) != f.anfang)
    }

    /// Eine Nachricht, Adresse oder andere Zeit im kleinen Fenster, noch nicht abgeschickt.
    pub fn getippt(&self, cx: &App) -> bool {
        self.offen.as_ref().is_some_and(|o| o.getippt(cx))
    }

    pub fn sagen(&mut self, text: &'static str, cx: &mut Context<Self>) {
        self.meldung = Some(text.into());
        cx.notify();
    }

    /// Räumt das Formular weg. Angefangenes lässt sich noch zurückholen. Solange der Server daran arbeitet,
    /// bleibt es stehen, sonst wäre bei einem Fehler alles weg.
    fn formular_weg(&mut self, cx: &mut Context<Self>) -> bool {
        if self.formular.as_ref().is_some_and(|f| f.laeuft) {
            return false;
        }
        let angefangen = self.angefangen(cx);
        if let Some(f) = self.formular.take().filter(|_| angefangen) {
            self.verworfen = Some(f);
            self._verworfen_weg = cx.spawn(async move |this, cx| {
                cx.background_executor().timer(Duration::from_secs(120)).await;
                let _ = this.update(cx, |this, cx| {
                    this.verworfen = None;
                    cx.notify();
                });
            });
        }
        true
    }

    pub(super) fn zurueckholen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(f) = self.verworfen.take() else { return };
        if !self.formular_weg(cx) {
            self.verworfen = Some(f);
            return;
        }
        f.fokus(None, cx).focus(window, cx);
        self.offen = None;
        self.meldung = None;
        // Antworten, die inzwischen kamen, hörte hier niemand.
        let mut f = f;
        f.zeiten.retain(|_, z| z.2.is_some());
        self.formular = Some(f);
        self.raeume_vom_formular();
        self.nach_zeiten_sehen(cx);
        cx.notify();
    }

    // Ansehen

    pub(super) fn ansehen(&mut self, t: Termin, gleich: Gleich, window: &mut Window, cx: &mut Context<Self>) {
        if !self.formular_weg(cx) {
            return;
        }
        self.meldung = None;
        let id = t.schluessel.clone();
        // Ein Klick daneben soll nicht wegwerfen, was schon dasteht.
        let schon = self.notizen.get(&id).cloned().unwrap_or_default();
        let notiz = eingabe(t!("Nachricht zur Antwort"), &schon, t!("Nachricht dazu, wenn du magst"), window, cx);
        let von = id.clone();
        self._notiz = Some(cx.subscribe(&notiz, move |this, n, e: &InputEvent, cx| {
            if matches!(e, InputEvent::Change) {
                this.notizen.insert(von.clone(), n.read(cx).value().to_string());
            }
        }));
        self.offen = Some(Offen {
            termin: t,
            ort: window.mouse_position(),
            details: None,
            frage: None,
            notiz,
            weiter: None,
            vorschlag: None,
            laeuft: false,
            fehler: None,
            gleich,
        });
        if !id.is_empty() {
            self.fragen(Frage::Oeffnen(id), cx);
        }
        cx.notify();
    }

    fn details_da(&mut self, id: &str, erg: Erg<Details>, cx: &mut Context<Self>) {
        crate::mess::notiz(if erg.is_ok() { "termin" } else { "termin-fehler" }, 1);
        if self.zug.as_ref().is_some_and(|z| z.termin.schluessel == id) {
            return self.weiterziehen(erg, cx);
        }
        if let Some(o) = self.offen.as_mut().filter(|o| o.termin.schluessel == id) {
            o.details = Some(erg.map_err(|f| grund(&f)));
        }
    }

    /// „Anzeigen als“ und Erinnerung gelten nur für einen selbst. Sie ändern sich gleich, ohne Formular und ohne Post.
    fn schnell_aendern(&mut self, was: Wahl, cx: &mut Context<Self>) {
        let Some(o) = self.offen.as_mut().filter(|o| !o.laeuft) else { return };
        let Some(Ok(d)) = &o.details else { return };
        let mut neu = d.plan.clone();
        match was {
            Wahl::Erinnerung(m) => neu.erinnerung = m,
            Wahl::Zeigen(l) => neu.zeigen = l,
            Wahl::Privat(an) => neu.privat = an,
            Wahl::Serie(_) | Wahl::Auf(..) => return,
        }
        if neu == d.plan {
            return;
        }
        let id = o.termin.schluessel.clone();
        let tun = Tun::Aendern { id, umfang: Umfang::Dieser, vorher: d.plan.clone().into(), neu: neu.into() };
        (o.laeuft, o.fehler) = (true, None);
        self.tun_senden(tun, cx);
    }

    /// Doppelklick und Rechtsklick wollen gleich weiter. Darf man nicht, bleibt der Termin einfach offen.
    fn gleich_weiter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(o) = self.offen.as_mut().filter(|o| o.gleich != Gleich::Ansehen) else { return };
        let Some(Ok(d)) = &o.details else { return };
        let gleich = std::mem::replace(&mut o.gleich, Gleich::Ansehen);
        let fremd = self.buch.nur_ansehen(&o.termin);
        let frei = !fremd || d.plan.gaeste.is_empty();
        match gleich {
            Gleich::Bearbeiten if frei && d.darf_aendern && (d.ich_leite || fremd) => self.bearbeiten(window, cx),
            Gleich::Loeschen if frei && d.darf_loeschen => o.frage = Some(Nachfrage::Loeschen),
            _ => {}
        }
    }

    /// Rechtsklick auf einen Termin.
    pub(super) fn termin_menue(&mut self, id: usize, ort: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(t) = self.buch.termin(id) else { return };
        let mut p = vec![Punkt::neu(zeichen::OEFFNEN, t!("Öffnen"), t!("Eingabe"), Wahl::Auf(id, Gleich::Ansehen))];
        if !t.schluessel.is_empty() {
            p.push(Punkt::neu(zeichen::STIFT, t!("Bearbeiten"), t!("Doppelklick"), Wahl::Auf(id, Gleich::Bearbeiten)));
            p.push(Punkt::neu(zeichen::LOESCHEN, t!("Löschen …"), "", Wahl::Auf(id, Gleich::Loeschen)));
        }
        self.menue_auf(ort, p, window, cx);
    }

    fn tun_senden(&mut self, tun: Tun, cx: &mut Context<Self>) {
        self.fragen(Frage::Tun(tun), cx);
        cx.notify();
    }

    /// Erst hier gilt etwas als gesichert: Der Server hat es bestätigt.
    fn getan(&mut self, tun: &Tun, erg: Erg<()>, cx: &mut Context<Self>) {
        crate::mess::notiz(if erg.is_ok() { "getan" } else { "getan-fehler" }, 1);
        self.zug = None;
        let formular = self.formular.as_ref().is_some_and(|f| f.laeuft && f.sendet.as_ref() == Some(tun));
        let id = match tun {
            Tun::Anlegen(_) => None,
            Tun::Aendern { id, .. } | Tun::Loeschen { id, .. } | Tun::Antworten { id, .. } | Tun::Weiterleiten { id, .. } => {
                Some(id)
            }
        };
        let offen = self.offen.as_ref().is_some_and(|o| o.laeuft && Some(&o.termin.schluessel) == id);
        let serie = offen && matches!(self.offen.as_ref().and_then(|o| o.details.as_ref()), Some(Ok(d)) if d.in_serie);
        match erg {
            Ok(()) => {
                if let Some(id) = id {
                    self.notizen.remove(id);
                }
                if formular {
                    self.formular = None;
                }
                if offen {
                    self.offen = None;
                }
                self.fokus_gleich |= formular || offen;
                let demo = if self.draht.is_none() { t!(" Die Demo verschickt nichts wirklich.") } else { "" };
                self.meldung = Some(
                    match tun {
                        Tun::Anlegen(p) if p.gaeste.is_empty() => t!("Termin gesichert.").into(),
                        Tun::Anlegen(p) => tf!("Termin gesichert, Einladung an {} gesendet.{demo}", namen(&p.gaeste); demo),
                        Tun::Aendern { vorher, neu, .. } => match neu.versand(Some(vorher)) {
                            Versand::Niemand if serie && !formular => t!("Nur für diesen Tag gesichert, nicht für die Serie.").into(),
                            Versand::Niemand => t!("Änderung gesichert.").into(),
                            _ => tf!("Änderung gesichert und gesendet.{demo}"; demo),
                        },
                        Tun::Loeschen { absagen: true, .. } => tf!("Absage gesendet, Termin gelöscht.{demo}"; demo),
                        Tun::Loeschen { .. } => t!("Termin gelöscht.").into(),
                        Tun::Weiterleiten { an, .. } => tf!("Einladung weitergeleitet an {}.{demo}", an.join(", "); demo),
                        Tun::Antworten { zusage, vorschlag: Some((von, bis)), .. } => {
                            let (tag, zeit) = wann_text(*von, *bis, false);
                            tf!("Antwort gesendet: {}. Dein Vorschlag: {tag}, {zeit}.{demo}", zusage_text(*zusage); tag, zeit, demo)
                        }
                        Tun::Antworten { zusage, .. } => tf!("Antwort gesendet: {}.{demo}", zusage_text(*zusage); demo),
                    }
                    .into(),
                );
                // Sonst wäre der neue Termin in einem ausgeblendeten Kalender verschwunden.
                if let Tun::Anlegen(p) = tun
                    && let Some(k) = self.buch.kalender.iter_mut().find(|k| !p.wo.is_empty() && k.adresse == p.wo)
                {
                    k.an = true;
                }
                self.neu_laden();
                self.suche_neu(cx);
                if let Tun::Anlegen(p) | Tun::Aendern { neu: p, .. } = tun {
                    // Am Wochenende wäre er in der Arbeitswoche nicht zu sehen.
                    if self.ansicht == super::Ansicht::Arbeitswoche && p.von.tag.wochentag() > 4 {
                        self.ansicht = super::Ansicht::Woche;
                    }
                    self.gehe_zu(p.von.tag, cx);
                }
            }
            Err(f) => {
                let text = grund(&f);
                if let Some(f) = self.formular.as_mut().filter(|_| formular) {
                    (f.laeuft, f.fragt, f.fehler) = (false, false, Some(text));
                } else if let Some(o) = self.offen.as_mut().filter(|_| offen) {
                    (o.laeuft, o.frage, o.fehler) = (false, None, Some(text));
                } else {
                    self.meldung = Some(text.into());
                }
                // Vielleicht sieht es dort anders aus als hier.
                self.gefragt.clear();
                self.fremd_gefragt.clear();
                self.laden();
            }
        }
    }

    // Verschieben

    pub(super) fn verlegen(&mut self, id: usize, tag: Datum, minuten: i64, cx: &mut Context<Self>) {
        let Some(t) = self.buch.termin(id).filter(|t| !self.buch.nur_ansehen(t)).cloned() else { return };
        let minuten = i64::from(tag.0 - t.tag.0) * 1440 + minuten;
        if minuten == 0 || self.zug.is_some() {
            return;
        }
        if !self.formular_weg(cx) {
            return;
        }
        self.offen = None;
        self.meldung = Some(t!("Wird verschoben.").into());
        let id = t.schluessel.clone();
        self.zug = Some(Verlegung { termin: t, minuten });
        self.fragen(Frage::Oeffnen(id), cx);
        cx.notify();
    }

    /// Jetzt ist bekannt, wer dabei ist. Geht Post hinaus oder ist es eine Serie, fragt die App vorher.
    fn weiterziehen(&mut self, erg: Erg<Details>, cx: &mut Context<Self>) {
        let Some(z) = self.zug.take() else { return };
        self.meldung = None;
        let d = match erg {
            Ok(d) => d,
            Err(f) => return self.meldung = Some(grund(&f).into()),
        };
        if !d.ich_leite {
            let wer = d.organisator.as_ref().map_or(t!("Jemand anderes").into(), |w| zeigbar(w.text()));
            self.meldung = Some(tf!("{wer} hat den Termin angesetzt. Verschieben kannst du ihn nicht."; wer).into());
            return;
        }
        let mut neu = d.plan.clone();
        (neu.von, neu.bis) = (neu.von.plus(z.minuten), neu.bis.plus(z.minuten));
        if let Some(text) = self.raum_im_weg(&neu, Some((&z.termin, &d.plan))) {
            self.meldung = Some(text.into());
            return;
        }
        if d.in_serie || neu.versand(Some(&d.plan)) != Versand::Niemand {
            self.zeigen_mit_frage = Some((z.termin, d, Box::new(neu)));
            return;
        }
        let tun =
            Tun::Aendern { id: z.termin.schluessel.clone(), umfang: Umfang::Dieser, vorher: d.plan.into(), neu: neu.into() };
        self.zug = Some(z);
        self.meldung = Some(t!("Wird verschoben.").into());
        self.tun_senden(tun, cx);
    }

    /// Das Feld für die Nachricht braucht ein Fenster, das gibt es erst beim Zeichnen.
    pub(super) fn nachholen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((termin, d, neu)) = self.zeigen_mit_frage.take() {
            let notiz = eingabe(t!("Nachricht zur Antwort"), "", "", window, cx);
            self.offen = Some(Offen {
                termin,
                ort: window.mouse_position(),
                details: Some(Ok(d)),
                frage: Some(Nachfrage::Verschieben(neu)),
                notiz,
                weiter: None,
                vorschlag: None,
                laeuft: false,
                fehler: None,
                gleich: Gleich::Ansehen,
            });
        }
        self.gleich_weiter(window, cx);
        if std::mem::take(&mut self.fokus_gleich) {
            self.fokus.focus(window, cx);
        }
    }

    /// Der erste gebuchte Raum, der dann schon weg ist.
    fn raum_im_weg(&self, neu: &Planung, alt: Option<(&Termin, &Planung)>) -> Option<String> {
        self.buch.raeume.iter().enumerate().filter(|(_, r)| neu.hat_raum(&r.adresse)).find_map(|(i, r)| {
            let mein = alt.filter(|(_, p)| p.hat_raum(&r.adresse)).map(|(t, _)| t);
            // Kommt die Belegung gerade erst vom Server, weiß noch niemand, ob er frei ist.
            let monat = neu.von.tag.monatsanfang();
            let schon = alt.is_some_and(|(_, p)| p.hat_raum(&r.adresse) && (p.von, p.bis) == (neu.von, neu.bis));
            if !schon && self.gefragt.contains(&monat) && self.buch.stand(i, neu.von.tag) == Stand::Laedt {
                return Some(tf!("Ob {} frei ist, kommt gerade vom Server. Versuch es gleich noch einmal.", r.name));
            }
            // Wer nur den Text ändert, bucht nichts neu.
            if schon {
                return None;
            }
            let t = self.buch.belegt(r, punkt(neu.von), punkt(neu.bis), mein)?;
            Some(tf!("{} ist dann belegt: {}, {}.", r.name, t.titel, t.spanne()))
        })
    }

    // Formular

    pub fn anlegen(&mut self, tag: Datum, von: Minute, dauer: Minute, raum: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.draht.is_some() && self.buch.kalender.is_empty() {
            self.meldung = Some(t!("Dein Kalender ist noch nicht verbunden.").into());
            return cx.notify();
        }
        let von = Zeit::neu(tag, von);
        let mut p = einfach("", raum, von, von.plus(dauer.into()));
        p.ganztags = false;
        if let Some(r) = self.buch.raeume.iter().find(|r| r.name == raum) {
            p.gaeste.push(Gast::neu(Wer { name: r.name.clone(), adresse: r.adresse.clone() }, Rolle::Raum));
        }
        self.formular_auf(None, p, window, cx);
    }

    fn bearbeiten(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(o) = &self.offen else { return };
        let Some(Ok(d)) = o.details.clone() else { return };
        let p = d.plan.clone();
        self.formular_auf(Some((o.termin.clone(), d)), p, window, cx);
    }

    fn formular_auf(&mut self, alt: Option<(Termin, Details)>, p: Planung, window: &mut Window, cx: &mut Context<Self>) {
        if !self.formular_weg(cx) {
            return;
        }
        // Ganztägiges hat keine Uhrzeit. Schaltet man um, steht etwas Brauchbares da.
        let (von, bis) = if p.ganztags { (9 * 60, 10 * 60) } else { (p.von.minute, p.bis.minute) };
        let bis_tag = if p.ganztags { p.bis.tag + -1 } else { p.bis.tag };
        let titel = eingabe(t!("Titel"), &p.titel, t!("Worum geht es?"), window, cx);
        let ort = eingabe(t!("Ort"), &p.ort, t!("Raum oder Adresse"), window, cx);
        let tag = eingabe(t!("Datum, Beginn"), &p.von.tag.to_string(), "24.12.2026", window, cx);
        let von = eingabe(t!("Uhrzeit, Beginn"), &uhr(von), "14:00", window, cx);
        let bis_tag = eingabe(t!("Datum, Ende"), &bis_tag.to_string(), "24.12.2026", window, cx);
        let bis = eingabe(t!("Uhrzeit, Ende"), &uhr(bis), "15:00", window, cx);
        let leute = eingabe(t!("Leute einladen"), "", t!("Name oder Mailadresse"), window, cx);
        // Bei einer Serie steht da, was jetzt gilt. Sonst fiele ihr Ende beim Ändern unbemerkt weg.
        let takt = p.serie.as_ref().map(|s| &s.takt);
        let alle = takt.map_or(1, |t| if let Takt::Tage(n) | Takt::Wochen(n, _) | Takt::Monate(n, _) = t { *n } else { 1 });
        let ende =
            p.serie.as_ref().map_or(String::new(), |s| if let Ende::Am(d) = s.ende { d.to_string() } else { String::new() });
        let abstand = eingabe(t!("Abstand"), &alle.to_string(), "1", window, cx);
        let serie_bis = eingabe(t!("Letzter Termin"), &ende, t!("ohne Ende"), window, cx);
        let text = cx.new(|cx| {
            let mut t = TextareaState::new(window, cx).default_value(p.text.clone());
            t.set_accessibility(InputAccessibility::new(Some(Role::MultilineTextInput)).with_label(Some(t!("Text").into())));
            feld::mit_menue(&mut t, cx);
            t
        });
        feld::pruefen(&text, cx);
        feld::pruefen(&titel, cx);
        let mut abos: Vec<Subscription> = [&titel, &ort, &tag, &von, &bis_tag, &bis, &abstand, &serie_bis]
            .into_iter()
            .enumerate()
            .map(|(i, e)| {
                cx.subscribe_in(e, window, move |this, _, ereignis, window, cx| match ereignis {
                    InputEvent::Change => this.feld_geaendert(i, window, cx),
                    InputEvent::PressEnter { .. } => this.eingabetaste(cx),
                    _ => {}
                })
            })
            .collect();
        abos.push(cx.subscribe_in(&leute, window, |this, _, ereignis, window, cx| match ereignis {
            InputEvent::Change => this.leute_suchen(window, cx),
            InputEvent::PressEnter { .. } => this.leute_nehmen(None, window, cx),
            _ => {}
        }));
        abos.push(cx.observe(&text, |_, _, cx| cx.notify()));
        titel.update(cx, |x, cx| x.focus(window, cx));
        self.meldung = None;
        self.offen = None;
        let (raeume, gaeste): (Vec<Gast>, Vec<Gast>) = p.gaeste.into_iter().partition(|g| g.rolle == Rolle::Raum);
        self.formular = Some(Formular {
            fremd: alt.as_ref().is_some_and(|(t, _)| self.buch.nur_ansehen(t)),
            alt,
            titel,
            ort,
            tag,
            von,
            bis_tag,
            bis,
            text,
            leute,
            abstand,
            serie_bis,
            ganztags: p.ganztags,
            laenge: if p.ganztags { i64::from(p.bis.tag.0 - p.von.tag.0 - 1) * 1440 + 60 } else { p.von.bis(p.bis) },
            kalender: p.kalender,
            gaeste,
            raeume: raeume.into_iter().map(|g| g.wer).collect(),
            zeigen: p.zeigen,
            erinnerung: p.erinnerung,
            privat: p.privat,
            serie: None,
            zeiten: HashMap::new(),
            treffer: None,
            wahl: 0,
            fehler: None,
            fragt: false,
            laeuft: false,
            sendet: None,
            zu: false,
            anfang: String::new(),
            _suche: Task::ready(()),
            _abos: abos,
        });
        if let Some(f) = &mut self.formular {
            f.anfang = f.inhalt(cx);
        }
        self.raeume_vom_formular();
        self.nach_zeiten_sehen(cx);
        cx.notify();
    }

    /// Eingabe sichert nur, was keine Post auslöst. Einladungen brauchen den Klick auf „Senden".
    fn eingabetaste(&mut self, cx: &mut Context<Self>) {
        let heute = self.heute();
        let Some(f) = &self.formular else { return };
        let vorher = f.alt.as_ref().map(|(_, d)| &d.plan);
        if f.planung(heute, cx).map_or(true, |p| p.versand(vorher) == Versand::Niemand) {
            self.sichern(cx);
        }
    }

    fn feld_geaendert(&mut self, feld: usize, window: &mut Window, cx: &mut Context<Self>) {
        let heute = self.heute();
        let Some(f) = &mut self.formular else { return };
        f.fehler = None;
        f.fragt = false;
        match feld {
            // Der Beginn rückt, das Ende rückt mit.
            2 | 3 => {
                if let Ok(von) = f.beginn(heute, cx) {
                    let bis = von.plus(f.laenge);
                    f.bis_tag.update(cx, |e, cx| e.set_value(bis.tag.to_string(), window, cx));
                    if !f.ganztags {
                        f.bis.update(cx, |e, cx| e.set_value(uhr(bis.minute), window, cx));
                    }
                }
            }
            4 | 5 => {
                f.laenge_messen(heute, cx);
            }
            _ => {}
        }
        if (2..=5).contains(&feld) {
            self.nach_zeiten_sehen(cx);
        }
        cx.notify();
    }

    /// Fragt nach, ob Räume und Leute dann Zeit haben.
    fn nach_zeiten_sehen(&mut self, cx: &mut Context<Self>) {
        let heute = self.heute();
        let Some(f) = &mut self.formular else { return };
        let Ok((von, bis)) = f.zeit(heute, cx) else { return };
        // Mehr als zwei Monate am Stück gibt Exchange nicht heraus.
        if bis <= von || bis.tag.0 + 1 - von.tag.0 > 60 {
            return;
        }
        // Gleich so weit, dass sich darin auch eine andere Zeit finden lässt.
        let ende = (bis.tag + 1).max(von.tag + frei::TAGE);
        let neu: Vec<String> = f
            .gaeste
            .iter()
            .map(|g| g.wer.adresse.clone())
            .filter(|a| f.zeiten.get(a).is_none_or(|z| z.0 > von.tag || z.1 < bis.tag + 1))
            .collect();
        for a in &neu {
            f.zeiten.insert(a.clone(), (von.tag, ende, None));
        }
        for m in [von.tag.monatsanfang(), bis.tag.monatsanfang(), ende.monatsanfang()] {
            self.monat_laden(m);
        }
        // Bei einer großen Besprechung nicht jeden einzeln.
        for l in neu.chunks(LEUTE_JE_FRAGE) {
            self.fragen(Frage::Zeiten(l.to_vec(), von.tag, ende), cx);
        }
    }

    fn leute_suchen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let echt = self.draht.is_some();
        let Some(f) = &mut self.formular else { return };
        f.fehler = None;
        f.treffer = None;
        f.wahl = 0;
        f.zu = false;
        f._suche = Task::ready(());
        cx.notify();
        let text = Formular::wert(&f.leute, cx);
        // Ein einzelner Buchstabe passt auf fast alle.
        if text.chars().count() < 2 {
            return;
        }
        if !echt {
            return self.fragen(Frage::Leute(text), cx);
        }
        // Erst fragen, wenn jemand kurz mit Tippen aufhört.
        f._suche = cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(250)).await;
            let _ = this.update_in(cx, |this, _, cx| this.fragen(Frage::Leute(text), cx));
        });
    }

    /// Die im Adressbuch, die noch nicht dabei sind.
    fn vorschlaege(f: &Formular) -> Vec<&Person> {
        let Some(Ok(l)) = &f.treffer else { return vec![] };
        l.iter()
            .filter(|p| p.adresse.contains('@') && !f.gaeste.iter().any(|g| g.wer.adresse.eq_ignore_ascii_case(&p.adresse)))
            .take(6)
            .collect()
    }

    /// Pfeil hoch oder runter bei „Leute einladen“. Sagt, ob dort Vorschläge stehen.
    fn vorschlag_pfeil(&mut self, runter: bool, window: &Window, cx: &mut Context<Self>) -> bool {
        let Some(f) = &mut self.formular else { return false };
        let anzahl = Self::vorschlaege(f).len();
        if anzahl == 0 || !f.leute.focus_handle(cx).is_focused(window) {
            return false;
        }
        f.wahl = pfeil(f.wahl, runter, anzahl);
        cx.notify();
        true
    }

    /// Nimmt den angeklickten Vorschlag, sonst die getippten Adressen, sonst den gewählten Vorschlag.
    fn leute_nehmen(&mut self, wer: Option<Wer>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(f) = &mut self.formular else { return };
        let text = Formular::wert(&f.leute, cx);
        let getippt: Vec<&str> = text.split([';', ',']).map(str::trim).filter(|t| !t.is_empty()).collect();
        let neu: Vec<Wer> = if let Some(w) = wer {
            vec![w]
        } else if !getippt.is_empty() && getippt.iter().all(|a| adresse_gut(a)) {
            getippt.into_iter().map(|a| Wer { name: String::new(), adresse: a.into() }).collect()
        } else if let Some(p) = Self::vorschlaege(f).get(f.wahl) {
            vec![Wer { name: p.name.clone(), adresse: p.adresse.clone() }]
        } else {
            if !text.is_empty() {
                f.fehler = Some(t!("Niemand gefunden. Schreib die ganze Mailadresse.").into());
            }
            return cx.notify();
        };
        for w in neu {
            if !f.gaeste.iter().any(|g| g.wer.adresse.eq_ignore_ascii_case(&w.adresse)) {
                f.gaeste.push(Gast::neu(w, Rolle::Muss));
            }
        }
        f.treffer = None;
        f.fehler = None;
        f.leute.update(cx, |e, cx| {
            e.set_value("", window, cx);
            e.focus(window, cx);
        });
        self.nach_zeiten_sehen(cx);
        cx.notify();
    }

    /// Der Raum kommt dazu oder fällt weg, auch im Ort.
    pub(super) fn raum_umschalten(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(f), Some(r)) = (&mut self.formular, self.buch.raeume.get(i)) else { return };
        let ort = Formular::wert(&f.ort, cx);
        let mut teile: Vec<&str> = ort.split(';').map(str::trim).filter(|t| !t.is_empty() && *t != r.name).collect();
        if let Some(n) = f.raeume.iter().position(|w| w.adresse.eq_ignore_ascii_case(&r.adresse)) {
            f.raeume.remove(n);
        } else {
            f.raeume.push(Wer { name: r.name.clone(), adresse: r.adresse.clone() });
            teile.push(&r.name);
        }
        let neu = teile.join("; ");
        f.fehler = None;
        f.ort.update(cx, |e, cx| e.set_value(neu, window, cx));
        cx.notify();
    }

    /// Was im Formular steht, wenn es so hinausgehen darf. Gilt auch nach der Frage zur Serie: Bis zur Antwort
    /// lässt sich noch alles ändern.
    fn geprueft(&self, f: &Formular, heute: Datum, cx: &App) -> Result<Planung, String> {
        let mut p = f.planung(heute, cx)?;
        let alt = f.alt.as_ref();
        if self.buch.vom_server && alt.is_none() {
            p.wo = self.buch.kalender.get(f.kalender).map_or(String::new(), |k| k.adresse.clone());
        }
        if let Some(text) = self.raum_im_weg(&p, alt.map(|(t, d)| (t, &d.plan))) {
            return Err(text);
        }
        // Eine Einladung aus dem Kalender eines anderen ginge in dessen Namen hinaus.
        if (f.fremd || !p.wo.is_empty()) && !p.gaeste.is_empty() {
            return Err(t!("Einladen geht hier nicht, das macht, wem der Kalender gehört.").into());
        }
        Ok(p)
    }

    fn sichern(&mut self, cx: &mut Context<Self>) {
        let heute = self.heute();
        let Some(f) = self.formular.as_ref().filter(|f| !f.laeuft) else { return };
        let alt = f.alt.as_ref();
        let ergebnis = self.geprueft(f, heute, cx);
        let fragt = alt.is_some_and(|(_, d)| d.in_serie);
        let anlegen = alt.is_none();
        let Some(f) = &mut self.formular else { return };
        match ergebnis {
            Err(text) => f.fehler = Some(text),
            Ok(_) if fragt => f.fragt = true,
            Ok(p) if anlegen => {
                let tun = Tun::Anlegen(p.into());
                (f.laeuft, f.fehler, f.sendet) = (true, None, Some(tun.clone()));
                self.tun_senden(tun, cx);
            }
            Ok(_) => self.aendern(Umfang::Dieser, cx),
        }
        cx.notify();
    }

    fn aendern(&mut self, umfang: Umfang, cx: &mut Context<Self>) {
        let heute = self.heute();
        let Some(f) = self.formular.as_ref().filter(|f| !f.laeuft) else { return };
        let ergebnis = self.geprueft(f, heute, cx);
        let Some(f) = &mut self.formular else { return };
        match (ergebnis, &f.alt) {
            (Ok(neu), Some((t, d))) => {
                let tun = Tun::Aendern { id: t.schluessel.clone(), umfang, vorher: d.plan.clone().into(), neu: neu.into() };
                (f.laeuft, f.fehler, f.sendet) = (true, None, Some(tun.clone()));
                self.tun_senden(tun, cx);
            }
            (Err(text), _) => (f.fehler, f.fragt) = (Some(text), false),
            _ => {}
        }
        cx.notify();
    }

    /// Schließt, was rechts offen ist: erst die Rückfrage, dann den Rest.
    pub fn schliessen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.menue_zu(window, cx) {
            return;
        }
        match (&mut self.formular, &mut self.offen) {
            (Some(f), _) if f.treffer.is_some() => (f.treffer, f.zu) = (None, true),
            (Some(f), _) if f.fragt => {
                f.fragt = false;
                self.tasten_zurueck(window, cx);
            }
            (Some(f), _) if f.laeuft => {}
            (_, Some(o)) if o.frage.is_some() && !o.laeuft => {
                o.frage = None;
                self.tasten_zurueck(window, cx);
            }
            (None, None) if self.suche.take().is_some() => self.fokus.focus(window, cx),
            (None, None) => {}
            _ => {
                self.formular_weg(cx);
                self.offen = None;
                self.fokus.focus(window, cx);
            }
        }
        cx.notify();
    }

    // Anzeige

    /// Die rechte Seite, wenn dort etwas steht.
    pub(super) fn rechts(&self, schmal: bool, s: Stil, window: &Window, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        match (&self.formular, &self.offen) {
            (Some(f), _) => Some(self.formular_zeigen(f, s, window, cx)),
            (_, Some(o)) if schmal => Some(self.offen_zeigen(o, s, window, cx)),
            _ => None,
        }
    }

    /// Der angeklickte Termin in einem kleinen Fenster gleich daneben, wie in Outlook. Der Kalender bleibt dabei stehen.
    pub(super) fn karte_zeigen(&self, s: Stil, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let o = self.offen.as_ref().filter(|_| self.formular.is_none())?;
        let blatt = self
            .offen_zeigen(o, s, window, cx)
            .h_auto()
            .w(px(360.))
            .max_h((window.viewport_size().height - px(24.)).min(px(600.)))
            .p(px(ABSTAND_L))
            .rounded(px(ECKE_ROW))
            .bg(s.ground)
            .border_1()
            .border_color(if s.kontrast { s.ink } else { s.hairline })
            .shadow(schatten())
            .occlude()
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                // Was läuft oder schon getippt ist, geht nicht durch einen Klick daneben verloren.
                let menue = this.menue.is_some();
                if !menue && this.offen.as_ref().is_some_and(|o| !o.laeuft && !o.getippt(cx)) {
                    this.offen = None;
                    cx.notify();
                }
            }));
        // Rechts vom Klick, und wenn dort kein Platz ist, links davon. Der Termin selbst soll zu sehen bleiben.
        let rechts = o.ort.x + px(12. + 360. + 12.) <= window.viewport_size().width;
        let ort = point(if rechts { o.ort.x + px(12.) } else { o.ort.x - px(12. + 360.) }, o.ort.y - px(24.));
        Some(deferred(anchored().position(ort).snap_to_window_with_margin(px(12.)).child(blatt)).into_any_element())
    }

    fn blatt(id: &'static str, rolle: Role) -> Stateful<Div> {
        div()
            .id(id)
            .role(rolle)
            .aria_label(t!("Termin"))
            .h_full()
            .overflow_y_scroll()
            .px(px(ABSTAND_XL))
            .pb(px(ABSTAND_XL))
            .flex()
            .flex_col()
            .gap(px(ABSTAND_M))
    }

    fn offen_zeigen(&self, o: &Offen, s: Stil, window: &Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let t = &o.termin;
        let z = |(tag, minute): frei::Punkt| Zeit::neu(tag, minute);
        let (tag, zeit) =
            if t.kalender == BELEGUNG { (tag_text(t.tag), t.spanne()) } else { wann_text(z(t.ganz.0), z(t.ganz.1), t.ganztags) };
        let zeile = |id: &'static str, text: String, farbe: Hsla| satz(id, text, SCHRIFT_BODY, farbe).flex_none();
        let mut d = Self::blatt("ansehen", Role::Group)
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_start()
                    .gap(px(ABSTAND_S))
                    .child(ueberschrift("termin", t.titel.clone(), SCHRIFT_SECTION, 1).flex_1().min_w_0())
                    .child(
                        knopf("termin-zu", "", Art::Ruhig, cx)
                            .accessibility_label(t!("Schließen"))
                            .size(px(28.))
                            .px(px(0.))
                            .flex_none()
                            .child(kleinzeichen(zeichen::WEG, 10.))
                            .tooltip(kurzhilfe(t!("Schließen")))
                            .on_click(cx.listener(|this, _, window, cx| this.schliessen(window, cx))),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_none()
                    .gap(px(2.))
                    .child(zeile("termin-tag", tag, s.ink))
                    .child(zeile("termin-zeit", zeit, s.ink))
                    .when(!t.ort.is_empty(), |d| d.child(zeile("termin-ort", t.ort.clone(), s.soft))),
            );
        d = match &o.details {
            _ if t.kalender == BELEGUNG => d.child(zeile(
                "termin-fremd",
                t!("So steht es im Kalender des Raums. Mehr zeigt der Server nicht.").into(),
                s.soft,
            )),
            // Ohne Freigabe weiß der Server nur, wann jemand beschäftigt ist.
            None | Some(Err(_)) if self.buch.nur_ansehen(t) && (t.schluessel.is_empty() || o.details.is_some()) => {
                let wem = self.wem(t);
                d.child(zeile("termin-kollege", tf!("Aus dem Kalender von {wem}, nur zum Ansehen."; wem), s.soft))
            }
            None => d.child(zeile("termin-laedt", t!("Einzelheiten werden geladen.").into(), s.soft)),
            Some(Err(text)) => d.child(zeile("termin-fehlt", text.clone(), s.alert)),
            Some(Ok(e)) => self.einzelheiten(d, o, e, s, window, cx),
        };
        // Beim Vorschlag steht der Fehler gleich bei den Feldern, hier unten sähe man ihn nicht.
        d.children(o.fehler.clone().filter(|_| o.vorschlag.is_none()).map(|t| zeile("termin-fehler", t, s.alert)))
    }

    /// Andere sehen von einem privaten Termin nur, dass die Zeit belegt ist.
    fn privat_haken(&self, an: bool, s: Stil, cx: &mut Context<Self>) -> Button {
        self.haken(("privat", 0), t!("Privat"), an, s.accent, s)
            .tooltip(kurzhilfe(t!("Andere sehen dann nur, dass du belegt bist")))
            .on_click(cx.listener(move |this, _, window, cx| this.menue_tun(Wahl::Privat(!an), window, cx)))
    }

    /// Wessen Kalender das ist.
    fn wem(&self, t: &Termin) -> &str {
        self.buch.kalender.get(t.kalender).map_or("", |k| k.name.as_str())
    }

    fn einzelheiten(
        &self,
        d: Stateful<Div>,
        o: &Offen,
        e: &Details,
        s: Stil,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let p = &e.plan;
        let fremd = self.buch.nur_ansehen(&o.termin);
        let klein = |id: &'static str, text: String| satz(id, text, SCHRIFT_SECONDARY, s.soft).flex_none();
        let serie = e.in_serie.then(|| p.serie.as_ref().map_or(t!("Einer aus einer Serie").into(), |s| s.text()));
        let organisator = e.organisator.as_ref().map_or(t!("Der Organisator").into(), |w| zeigbar(w.text()));
        let d = d
            .children(serie.map(|t| klein("termin-serie", t)))
            .when(e.abgesagt, |d| {
                d.child(
                    satz("termin-abgesagt", tf!("{organisator} hat den Termin abgesagt."; organisator), SCHRIFT_BODY, s.alert)
                        .flex_none(),
                )
            })
            .when(!e.ich_leite, |d| d.child(klein("termin-organisator", tf!("Eingeladen von {organisator}"; organisator))))
            .when(!p.text.is_empty(), |d| {
                d.child(satz("termin-text", p.text.clone(), SCHRIFT_BODY, s.ink).flex_none().whitespace_normal())
            })
            .when(!p.gaeste.is_empty(), |d| {
                d.child(ueberschrift("gaeste", t!("Eingeladen"), SCHRIFT_HEADLINE, 2).flex_none().mt(px(ABSTAND_S))).children(
                    p.gaeste.iter().enumerate().map(|(i, g)| {
                        let name = zeigbar(g.wer.text());
                        let rolle = match g.rolle {
                            Rolle::Muss => "",
                            Rolle::Kann => t!("kann dabei sein"),
                            Rolle::Raum => t!("Raum"),
                        };
                        let antwort = match (g.rolle, g.zusage) {
                            // Räume antworten von selbst.
                            (Rolle::Raum, Zusage::Ja) => t!("gebucht"),
                            (_, z) => zusage_text(z),
                        };
                        // Von anderen Gästen nennt Exchange nur dem Organisator die Antwort.
                        let antwort = if e.ich_leite || g.zusage != Zusage::Offen { antwort } else { "" };
                        div()
                            .id(("gast", i))
                            .role(Role::Label)
                            .aria_value(
                                [name.as_str(), rolle, antwort]
                                    .iter()
                                    .filter(|t| !t.is_empty())
                                    .copied()
                                    .collect::<Vec<_>>()
                                    .join(", "),
                            )
                            .flex()
                            .flex_none()
                            .items_center()
                            .gap(px(ABSTAND_S))
                            .schrift(SCHRIFT_SECONDARY)
                            .child(div().flex_1().min_w_0().child(div().truncate().child(name)).when(!rolle.is_empty(), |d| {
                                d.child(div().schrift(SCHRIFT_SMALL).text_color(s.soft).child(rolle))
                            }))
                            .child(div().flex_none().text_color(zusage_farbe(g.zusage, s)).child(antwort))
                    }),
                )
            })
            .when(fremd, |d| d.child(klein("termin-wessen", tf!("Aus dem Kalender von {}.", self.wem(&o.termin)))));
        let nur_ich = |d: Stateful<Div>, cx: &mut Context<Self>| {
            let (erinnerungen, lagen) = wahlen();
            let (jetzt_e, jetzt_z) = (Wahl::Erinnerung(p.erinnerung), Wahl::Zeigen(p.zeigen));
            d.child(self.auswahl("zeigen", t!("Anzeigen als"), zeigen_text(p.zeigen).into(), lagen, jetzt_z, s, cx))
                .child(self.auswahl("erinnerung", t!("Erinnerung"), erinnerung_text(p.erinnerung), erinnerungen, jetzt_e, s, cx))
                .child(self.privat_haken(p.privat, s, cx))
        };
        // Räume lesen keine Post.
        let leute: Vec<Wer> = (p.gaeste.iter().filter(|g| g.rolle != Rolle::Raum).map(|g| &g.wer))
            .chain(e.organisator.iter().filter(|_| !e.ich_leite))
            .filter(|w| w.adresse.contains('@'))
            .cloned()
            .collect();
        let betreff = p.titel.clone();
        let schreiben = (!leute.is_empty() && !e.abgesagt && o.frage.is_none() && !o.laeuft).then(|| {
            knopf("allen-schreiben", t!("Mail an alle"), Art::Ruhig, cx).on_click(cx.listener(move |this, _, _, cx| {
                this.offen = None;
                cx.emit(MailAn(leute.clone(), betreff.clone()));
                cx.notify();
            }))
        });
        if o.laeuft {
            return d.child(satz("termin-laeuft", t!("Wird gesendet."), SCHRIFT_BODY, s.ink).flex_none());
        }
        if let Some(n) = &o.frage {
            return d.child(self.nachfrage(n, e, s, cx));
        }
        let loeschen = |text: &'static str, cx: &mut Context<Self>| {
            knopf("termin-loeschen", text, Art::Ruhig, cx).on_click(cx.listener(|this, _, _, cx| {
                this.nachfragen(Nachfrage::Loeschen, cx);
            }))
        };
        let reihe = || div().flex().flex_none().flex_wrap().gap(px(ABSTAND_S));
        if let Some(f) = &o.weiter {
            return d
                .child(ueberschrift("weiter", t!("Weiterleiten"), SCHRIFT_HEADLINE, 2).flex_none().mt(px(ABSTAND_S)))
                .child(feld(t!("An"), f, window, cx).flex_none())
                .child(feld("", &o.notiz, window, cx).flex_none())
                .when(e.in_serie, |d| d.child(klein("weiter-serie", t!("Es geht nur um diesen einen Termin der Serie.").into())))
                .child(
                    reihe()
                        .child(
                            knopf("weiter-senden", t!("Senden"), Art::Voll, cx)
                                .on_click(cx.listener(|this, _, _, cx| this.weiter_senden(cx))),
                        )
                        .child(
                            knopf("weiter-zu", t!("Abbrechen"), Art::Ruhig, cx)
                                .on_click(cx.listener(|this, _, window, cx| this.weiterleiten(window, cx))),
                        ),
                );
        }
        let weiterleiten = |cx: &mut Context<Self>| {
            knopf("termin-weiter", t!("Weiterleiten"), Art::Ruhig, cx)
                .on_click(cx.listener(|this, _, window, cx| this.weiterleiten(window, cx)))
        };
        if fremd && (!p.gaeste.is_empty() || !(e.darf_aendern || e.darf_loeschen)) {
            // Sonst ginge Post im Namen eines anderen hinaus.
            let text = if p.gaeste.is_empty() || !e.darf_aendern {
                t!("Du darfst ihn ansehen, aber nicht ändern.")
            } else {
                t!("Termine mit Gästen ändert nur, wem der Kalender gehört.")
            };
            return d.child(klein("termin-nur-ansehen", text.into()));
        }
        if e.ich_leite || fremd {
            let weg = if p.gaeste.is_empty() { t!("Löschen") } else { t!("Absagen#leiter") };
            let d = if fremd { d } else { nur_ich(d, cx) };
            let d = d.children(e.nur_lesen.map(|t| klein("termin-nur-lesen", t.into())));
            return d.child(
                reihe()
                    .when(e.darf_aendern, |d| {
                        d.child(
                            knopf("termin-aendern", t!("Bearbeiten"), Art::Voll, cx)
                                .on_click(cx.listener(|this, _, window, cx| this.bearbeiten(window, cx))),
                        )
                    })
                    .children(schreiben)
                    .when(!fremd && !e.abgesagt && e.nur_lesen.is_none(), |d| d.child(weiterleiten(cx)))
                    .when(e.darf_loeschen, |d| d.child(loeschen(weg, cx))),
            );
        }
        if e.abgesagt {
            return d.child(reihe().child(loeschen(t!("Entfernen"), cx)));
        }
        let antwort = |id: &'static str, text: &'static str, z: Zusage, cx: &mut Context<Self>| {
            let art = if e.meine == z {
                Art::Gewaehlt
            } else if e.meine == Zusage::Offen && z == Zusage::Ja {
                Art::Voll
            } else {
                Art::Ruhig
            };
            knopf(id, text, art, cx).on_click(cx.listener(move |this, _, _, cx| this.antworten(z, cx)))
        };
        let stand = match e.meine {
            Zusage::Offen => tf!("Deine Antwort geht gleich an {organisator}."; organisator),
            z => tf!("Du hast geantwortet: {}. Eine neue Antwort geht gleich an {organisator}.", zusage_text(z); organisator),
        };
        let d = d
            .child(ueberschrift("antwort", t!("Deine Antwort"), SCHRIFT_HEADLINE, 2).flex_none().mt(px(ABSTAND_S)))
            .child(feld("", &o.notiz, window, cx).flex_none())
            .children(o.vorschlag.as_ref().map(|[tag, von, bis]| {
                div()
                    .flex()
                    .flex_none()
                    .gap(px(ABSTAND_S))
                    .child(feld(t!("Besser am"), tag, window, cx).flex_1())
                    .child(feld(t!("Von"), von, window, cx).w(px(76.)))
                    .child(feld(t!("Bis"), bis, window, cx).w(px(76.)))
            }))
            .children(
                o.fehler
                    .clone()
                    .filter(|_| o.vorschlag.is_some())
                    .map(|t| satz("vorschlag-fehler", t, SCHRIFT_SECONDARY, s.alert).flex_none()),
            )
            .child(
                reihe()
                    .when(o.vorschlag.is_none(), |d| d.child(antwort("zusagen", t!("Zusagen"), Zusage::Ja, cx)))
                    .child(antwort("vorbehalt", t!("Mit Vorbehalt"), Zusage::Vorbehalt, cx))
                    .child(antwort("ablehnen", t!("Ablehnen"), Zusage::Nein, cx)),
            )
            .child(
                reihe().child(
                    knopf(
                        "vorschlagen",
                        if o.vorschlag.is_some() { t!("Doch keine andere Zeit") } else { t!("Andere Zeit vorschlagen") },
                        Art::Ruhig,
                        cx,
                    )
                    .on_click(cx.listener(|this, _, window, cx| this.vorschlagen(window, cx))),
                ),
            )
            .child(klein("antwort-an", stand));
        nur_ich(d, cx).child(reihe().children(schreiben).child(weiterleiten(cx)).child(loeschen(t!("Nur bei mir entfernen"), cx)))
    }

    fn vorschlagen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(o) = &mut self.offen else { return };
        let Some(Ok(d)) = &o.details else { return };
        (o.weiter, o.fehler) = (None, None);
        o.vorschlag = if o.vorschlag.is_some() {
            None
        } else {
            let (von, bis) = (d.plan.von, d.plan.bis);
            let mut f = |name: &'static str, wert: String| eingabe(name, &wert, "", window, cx);
            Some([f(t!("Vorschlag, Tag"), von.tag.to_string()), f(t!("Von"), uhr(von.minute)), f(t!("Bis"), uhr(bis.minute))])
        };
        cx.notify();
    }

    fn weiterleiten(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(o) = &mut self.offen else { return };
        (o.vorschlag, o.fehler) = (None, None);
        o.weiter =
            if o.weiter.is_some() { None } else { Some(eingabe(t!("Weiterleiten an"), "", t!("Mailadresse"), window, cx)) };
        if let Some(f) = &o.weiter {
            f.focus_handle(cx).focus(window, cx);
        }
        cx.notify();
    }

    fn weiter_senden(&mut self, cx: &mut Context<Self>) {
        let Some(o) = self.offen.as_mut().filter(|o| !o.laeuft) else { return };
        let Some(feld) = &o.weiter else { return };
        let text = feld.read(cx).value().to_string();
        let an: Option<Vec<String>> =
            text.split([',', ';']).filter(|t| !t.trim().is_empty()).map(einstellungen::mailadresse).collect();
        let Some(an) = an.filter(|a| !a.is_empty()) else {
            o.fehler = Some(t!("Schreib die ganze Mailadresse, mehrere mit Komma.").into());
            return cx.notify();
        };
        let text = o.notiz.read(cx).value().trim().to_string();
        let tun = Tun::Weiterleiten { id: o.termin.schluessel.clone(), an, text };
        (o.laeuft, o.fehler) = (true, None);
        self.tun_senden(tun, cx);
    }

    fn nachfragen(&mut self, n: Nachfrage, cx: &mut Context<Self>) {
        if let Some(o) = &mut self.offen {
            (o.frage, o.fehler) = (Some(n), None);
        }
        cx.notify();
    }

    fn antworten(&mut self, z: Zusage, cx: &mut Context<Self>) {
        let Some(Ok(d)) = self.offen.as_ref().and_then(|o| o.details.as_ref()) else { return };
        // Eine andere Zeit gilt immer nur für den einen Tag.
        if d.in_serie && self.offen.as_ref().is_some_and(|o| o.vorschlag.is_none()) {
            self.nachfragen(Nachfrage::Antworten(z), cx);
        } else {
            self.geklaert(Nachfrage::Antworten(z), Umfang::Dieser, cx);
        }
    }

    /// Alles ist beantwortet, jetzt geht es los.
    fn geklaert(&mut self, n: Nachfrage, umfang: Umfang, cx: &mut Context<Self>) {
        let Some(o) = self.offen.as_mut().filter(|o| !o.laeuft) else { return };
        let Some(Ok(d)) = &o.details else { return };
        let id = o.termin.schluessel.clone();
        let tun = match n {
            Nachfrage::Loeschen => Tun::Loeschen { id, umfang, absagen: d.ich_leite && !d.plan.gaeste.is_empty() },
            Nachfrage::Antworten(zusage) => {
                let vorschlag = match o.vorschlag.as_ref().map(|f| vorschlag_lesen(f, (d.plan.von, d.plan.bis), cx)).transpose() {
                    Ok(v) => v,
                    Err(f) => {
                        (o.fehler, o.frage) = (Some(f), None);
                        return cx.notify();
                    }
                };
                Tun::Antworten { id, umfang, zusage, text: o.notiz.read(cx).value().trim().to_string(), vorschlag }
            }
            Nachfrage::Verschieben(neu) => Tun::Aendern { id, umfang, vorher: d.plan.clone().into(), neu },
        };
        (o.laeuft, o.fehler) = (true, None);
        self.tun_senden(tun, cx);
    }

    /// Was der virtuelle Nutzer hier gezielt tut. Nur, wofür gerade auch ein Knopf dasteht.
    pub fn griff(&mut self, n: usize, window: &mut Window, cx: &mut Context<Self>) {
        let gewaehlt = [Umfang::Dieser, Umfang::Alle][n % 2];
        if self.formular.is_some() {
            return if n.is_multiple_of(3) { self.aendern(gewaehlt, cx) } else { self.sichern(cx) };
        }
        let Some((o, d)) = self.offen.as_ref().and_then(|o| Some((o, o.details.as_ref()?.as_ref().ok()?))) else {
            let heute = self.heute();
            let eigene: Vec<usize> = (-7..14).flat_map(|d| self.buch.eigene(heute + d)).map(|t| t.id).collect();
            return match eigene.get(n % eigene.len().max(1)) {
                Some(id) => self.oeffnen(*id, [Gleich::Ansehen, Gleich::Bearbeiten, Gleich::Loeschen][n / 7 % 3], window, cx),
                None => self.gehe_zu(heute, cx),
            };
        };
        let fremd = self.buch.nur_ansehen(&o.termin);
        if o.laeuft || fremd {
            self.schliessen(window, cx);
        } else if let Some(f) = o.frage.clone() {
            self.geklaert(f, if d.in_serie { gewaehlt } else { Umfang::Dieser }, cx);
        } else if let Some(feld) = o.weiter.clone() {
            // Manchmal bleibt es leer, dann muss die App das sagen.
            if !n.is_multiple_of(5) {
                feld.update(cx, |e, cx| e.set_value("jana@firma.example, tim@firma.example", window, cx));
            }
            self.weiter_senden(cx);
        } else if !d.ich_leite && !d.abgesagt {
            match n % 5 {
                3 => self.vorschlagen(window, cx),
                4 => self.weiterleiten(window, cx),
                n => self.antworten([Zusage::Ja, Zusage::Vorbehalt, Zusage::Nein][n], cx),
            }
        } else if n.is_multiple_of(4) && !d.abgesagt {
            self.weiterleiten(window, cx);
        } else if d.ich_leite && d.darf_aendern {
            self.bearbeiten(window, cx);
        } else if d.darf_loeschen {
            self.nachfragen(Nachfrage::Loeschen, cx);
        }
    }

    fn nachfrage(&self, n: &Nachfrage, e: &Details, s: Stil, cx: &mut Context<Self>) -> Stateful<Div> {
        let p = &e.plan;
        let post = !p.gaeste.is_empty();
        let organisator = e.organisator.as_ref().map_or(t!("Der Organisator").into(), |w| zeigbar(w.text()));
        let (titel, mut text, knopftext, art) = match n {
            Nachfrage::Loeschen if !e.ich_leite => (
                t!("Termin entfernen?"),
                if e.abgesagt {
                    t!("Er ist ohnehin abgesagt.").into()
                } else {
                    tf!("Er verschwindet nur bei dir. {organisator} erfährt davon nichts."; organisator)
                },
                t!("Entfernen"),
                Art::Riskant,
            ),
            Nachfrage::Loeschen if post => {
                (t!("Termin absagen?"), tf!("Die Absage geht an {}.", namen(&p.gaeste)), t!("Absage senden"), Art::Riskant)
            }
            Nachfrage::Loeschen if !e.in_den_korb => {
                (t!("Termin löschen?"), t!("Vielleicht lässt er sich nicht zurückholen.").into(), t!("Löschen"), Art::Riskant)
            }
            Nachfrage::Loeschen => {
                (t!("Termin löschen?"), t!("Er liegt dann bei den gelöschten Elementen.").into(), t!("Löschen"), Art::Riskant)
            }
            Nachfrage::Antworten(Zusage::Nein) => {
                (t!("Ablehnen?"), tf!("Die Antwort geht an {organisator}."; organisator), t!("Ablehnen"), Art::Voll)
            }
            Nachfrage::Antworten(_) => {
                (t!("Antworten?"), tf!("Die Antwort geht an {organisator}."; organisator), t!("Senden"), Art::Voll)
            }
            Nachfrage::Verschieben(neu) => {
                let (tag, zeit) = wann_text(neu.von, neu.bis, neu.ganztags);
                let an = if post { tf!(" Die Änderung geht an {}.", namen(&p.gaeste)) } else { String::new() };
                (
                    t!("Termin verschieben?"),
                    tf!("Neu: {tag}, {zeit}.{an}"; tag, zeit, an),
                    if post { t!("Senden") } else { t!("Verschieben") },
                    Art::Voll,
                )
            }
        };
        let anderer_tag = matches!(n, Nachfrage::Verschieben(neu) if neu.von.tag != p.von.tag);
        if e.in_serie {
            text += if anderer_tag {
                t!(" Auf einen anderen Tag kommt nur dieser eine Termin der Serie.")
            } else if matches!(n, Nachfrage::Verschieben(_)) {
                t!(" Bei „Ganze Serie“ können einzeln geänderte Termine auf die Zeit der Serie zurückfallen.")
            } else {
                t!(" Er gehört zu einer Serie. Nur diesen einen oder alle?")
            };
        }
        let los = |id: &'static str, text: SharedString, art: Art, umfang: Umfang, cx: &mut Context<Self>| {
            let n = n.clone();
            knopf(id, text, art, cx).on_click(cx.listener(move |this, _, _, cx| this.geklaert(n.clone(), umfang, cx)))
        };
        let zurueck = if matches!(n, Nachfrage::Loeschen) { t!("Behalten") } else { t!("Abbrechen") };
        let knoepfe = div().flex().flex_wrap().gap(px(ABSTAND_S));
        let knoepfe = if e.in_serie && !anderer_tag {
            let wort = |w: &str| SharedString::from(if post && e.ich_leite { tf!("{w}, senden"; w) } else { w.into() });
            knoepfe.child(los("nur-dieser", wort(t!("Nur dieser")), art, Umfang::Dieser, cx)).child(los(
                "alle-termine",
                wort(t!("Ganze Serie")),
                Art::Ruhig,
                Umfang::Alle,
                cx,
            ))
        } else {
            knoepfe.child(los("wirklich", knopftext.into(), art, Umfang::Dieser, cx))
        };
        karte("termin-frage", titel, cx)
            .flex_none()
            .p(px(ABSTAND_L))
            .child(satz("termin-fragetext", text, SCHRIFT_BODY, s.soft))
            .child(knoepfe.child(knopf("doch-nicht", zurueck, Art::Ruhig, cx).on_click(cx.listener(|this, _, window, cx| {
                if let Some(o) = &mut this.offen {
                    o.frage = None;
                }
                this.tasten_zurueck(window, cx);
            }))))
    }

    /// Ein Feld mit fester Auswahl. Öffnet ein Menü.
    fn auswahl(
        &self,
        id: &'static str,
        name: &'static str,
        wert: String,
        punkte: Vec<(Wahl, String)>,
        jetzt: Wahl,
        s: Stil,
        cx: &mut Context<Self>,
    ) -> Button {
        Button::new(id)
            .accessibility_label(format!("{name}: {wert}"))
            .flex()
            .flex_none()
            .items_center()
            .justify_start()
            .gap(px(ABSTAND_S))
            .h(px(36.))
            .px(px(ABSTAND_M))
            .rounded(px(ECKE_FIELD))
            .bg(s.surface)
            .schrift(SCHRIFT_SECONDARY)
            .text_color(s.ink)
            .when(s.kontrast, |b| b.border_1().border_color(s.ink))
            .drueber(s, move |b| b.bg(s.hauch(0.16)))
            .focus_visible(move |b| ring(b, s.ground, s.accent))
            .child(div().flex_none().text_color(s.soft).child(name))
            .child(div().flex_1().min_w_0().truncate().child(wert))
            .child(kleinzeichen(zeichen::AUF, 11.))
            .on_click(cx.listener(move |this, e: &ClickEvent, window, cx| {
                let punkte = punkte
                    .iter()
                    .map(|(w, t)| Punkt::neu(if *w == jetzt { zeichen::HAKEN } else { "" }, t.clone(), "", *w))
                    .collect();
                this.menue_auf(e.position(), punkte, window, cx);
            }))
    }

    fn formular_zeigen(&self, f: &Formular, s: Stil, window: &Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let heute = self.heute();
        let zeit = f.zeit(heute, cx).ok().filter(|(von, bis)| von < bis);
        let plan = f.planung(heute, cx).ok();
        let vorher = f.alt.as_ref().map(|(_, d)| &d.plan);
        let gast_da = !f.gaeste.is_empty() || !f.raeume.is_empty();
        let versand = plan.as_ref().map_or(if gast_da { Versand::Alle } else { Versand::Niemand }, |p| p.versand(vorher));
        let in_serie = f.alt.as_ref().is_some_and(|(_, d)| d.in_serie);
        let zeile = |name: &'static str, tag: &Entity<InputState>, uhrzeit: &Entity<InputState>, cx: &App| {
            div()
                .flex()
                .flex_none()
                .gap(px(ABSTAND_S))
                .child(feld(name, tag, window, cx).flex_1().min_w_0())
                .when(!f.ganztags, |d| d.child(feld(t!("Uhrzeit"), uhrzeit, window, cx).w(px(84.)).flex_none()))
        };
        let jetzt = vorher.and_then(|p| p.serie.as_ref()).map_or(t!("Einer aus einer Serie").into(), |s| s.text());
        let (serie_wert, ohne) = if in_serie { (jetzt, t!("Wie bisher")) } else { (t!("Nie").into(), t!("Nie")) };
        let serie_wert = f.serie.map_or(serie_wert, |a| a.name().into());
        let serie_punkte = std::iter::once((Wahl::Serie(None), ohne.to_string()))
            .chain(SerienArt::ALLE.iter().map(|a| (Wahl::Serie(Some(*a)), a.name().to_string())))
            .collect();
        let mut d = Self::blatt("felder", Role::Group)
            .child(
                ueberschrift(
                    "termin",
                    if f.alt.is_some() { t!("Termin ändern") } else { t!("Neuer Termin") },
                    SCHRIFT_SECTION,
                    1,
                )
                .flex_none(),
            )
            .child(feld(t!("Titel"), &f.titel, window, cx).flex_none())
            .child(zeile(t!("Beginn"), &f.tag, &f.von, cx))
            .child(zeile(t!("Ende"), &f.bis_tag, &f.bis, cx))
            .child(
                div().flex().flex_none().child(
                    knopf("ganztags", t!("Ganztägig"), if f.ganztags { Art::Gewaehlt } else { Art::Ruhig }, cx)
                        .role(Role::Switch)
                        .aria_toggled(if f.ganztags { Toggled::True } else { Toggled::False })
                        .on_click(cx.listener(|this, _, window, cx| {
                            let heute = this.heute();
                            if let Some(f) = &mut this.formular {
                                let bis = f.zeit(heute, cx).ok();
                                f.ganztags ^= true;
                                f.fehler = None;
                                // Bis Mitternacht heißt: Der Tag danach gehört nicht mehr dazu.
                                if let Some((von, bis)) = bis.filter(|(v, b)| f.ganztags && b.minute == 0 && b.tag > v.tag) {
                                    let tag = (bis.tag + -1).max(von.tag).to_string();
                                    f.bis_tag.update(cx, |e, cx| e.set_value(tag, window, cx));
                                }
                                // 15 Minuten vor einem ganzen Tag ist kurz vor Mitternacht. Wie Outlook dann 18 Stunden.
                                f.erinnerung = match (f.ganztags, f.erinnerung) {
                                    (true, Some(15)) => Some(1080),
                                    (false, Some(1080)) => Some(15),
                                    (_, m) => m,
                                };
                                f.laenge_messen(heute, cx);
                            }
                            this.nach_zeiten_sehen(cx);
                            cx.notify();
                        })),
                ),
            );
        d = d.child(self.auswahl("wiederholen", t!("Wiederholen"), serie_wert, serie_punkte, Wahl::Serie(f.serie), s, cx));
        if let Some(art) = f.serie {
            d = d.child(
                div()
                    .flex()
                    .flex_none()
                    .gap(px(ABSTAND_S))
                    .when_some(art.einheit(), |d, name| d.child(feld(name, &f.abstand, window, cx).flex_1().min_w_0()))
                    .child(feld(t!("Letzter Termin"), &f.serie_bis, window, cx).flex_1().min_w_0()),
            );
        }
        // Ob man bei anderen eintragen darf, sagt der Server erst beim Sichern. Umziehen kann ein Termin dort nicht.
        if (!self.buch.vom_server || f.alt.is_none()) && self.buch.kalender.len() > 1 {
            d = d.child(
                div()
                    .flex()
                    .flex_col()
                    .flex_none()
                    .gap(px(ABSTAND_XS))
                    .child(div().schrift(SCHRIFT_SMALL).text_color(s.soft).child(t!("Kalender")))
                    .child(
                        div()
                            .id("kalenderwahl")
                            .role(Role::RadioGroup)
                            .aria_label(t!("Kalender"))
                            .flex()
                            .flex_none()
                            .flex_wrap()
                            .gap(px(ABSTAND_S))
                            .children(self.buch.kalender.iter().enumerate().map(|(i, k)| {
                                let an = f.kalender == i;
                                knopf(("in-kalender", i), k.name.clone(), if an { Art::Gewaehlt } else { Art::Ruhig }, cx)
                                    .role(Role::RadioButton)
                                    .aria_toggled(if an { Toggled::True } else { Toggled::False })
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if let Some(f) = &mut this.formular {
                                            f.kalender = i;
                                        }
                                        cx.notify();
                                    }))
                            })),
                    ),
            );
        }
        let d = self.leute_zeigen(d, f, zeit, s, window, cx).children(self.freie_zeiten_zeigen(f, zeit, s, cx));
        let d = d.child(feld(t!("Ort"), &f.ort, window, cx).flex_none());
        let d = self.raeume_zeigen(d.children(self.raumsuche_zeigen(1, s, window, cx)), f, zeit, s, cx);
        let text_an = f.text.focus_handle(cx).is_focused(window);
        let (erinnerungen, lagen) = wahlen();
        let d = d
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_none()
                    .gap(px(ABSTAND_XS))
                    .child(div().schrift(SCHRIFT_SMALL).text_color(s.soft).child(t!("Text")))
                    .child(
                        div()
                            .h(px(110.))
                            .p(px(ABSTAND_M))
                            .rounded(px(ECKE_FIELD))
                            .bg(s.surface)
                            .schrift(SCHRIFT_BODY)
                            .when(s.kontrast, |d| d.border_1().border_color(s.ink))
                            .when(text_an, |d| d.shadow(ringschatten(s.ground, s.accent)))
                            .child(div().size_full().child(Textarea::new(&f.text))),
                    ),
            )
            .child(self.auswahl(
                "erinnerung",
                t!("Erinnerung"),
                erinnerung_text(f.erinnerung),
                erinnerungen,
                Wahl::Erinnerung(f.erinnerung),
                s,
                cx,
            ))
            .child(self.auswahl("zeigen", t!("Anzeigen als"), zeigen_text(f.zeigen).into(), lagen, Wahl::Zeigen(f.zeigen), s, cx))
            .child(self.privat_haken(f.privat, s, cx));
        // Die Knöpfe bleiben stehen, auch wenn die Felder nicht ganz auf die Seite passen.
        div()
            .id("formular")
            .role(Role::Form)
            .aria_label(t!("Termin"))
            .h_full()
            .flex()
            .flex_col()
            .child(d.h_auto().flex_1().min_h_0())
            .child(self.absenden(f, versand, vorher, plan.as_ref(), s, cx).px(px(ABSTAND_XL)).pt(px(ABSTAND_M)).pb(px(ABSTAND_L)))
    }

    /// Unten im Formular: was passiert, und die Knöpfe dafür.
    fn absenden(
        &self,
        f: &Formular,
        versand: Versand,
        vorher: Option<&Planung>,
        plan: Option<&Planung>,
        s: Stil,
        cx: &mut Context<Self>,
    ) -> Div {
        let post = versand != Versand::Niemand;
        let wer = |p: &Planung| {
            // Auch wer wegfällt, erfährt es.
            let mut alle = p.gaeste.clone();
            alle.extend(
                vorher
                    .map_or(vec![], |v| v.gaeste.clone())
                    .into_iter()
                    .filter(|g| !p.gaeste.iter().any(|h| h.wer.adresse.eq_ignore_ascii_case(&g.wer.adresse))),
            );
            namen(&alle)
        };
        let hinweis = match versand {
            Versand::Niemand => None,
            Versand::Geaenderte => Some(t!("Post bekommt nur, wer dazukommt oder wegfällt.").to_string()),
            Versand::Alle => {
                let was = if vorher.is_some_and(|v| !v.gaeste.is_empty()) { t!("Die Änderung") } else { t!("Die Einladung") };
                plan.map(|p| tf!("{was} geht an {}.", wer(p); was))
            }
        };
        let was = if post { t!("Senden") } else { t!("Sichern") };
        let unten = div()
            .flex()
            .flex_col()
            .flex_none()
            .gap(px(ABSTAND_M))
            .children(f.fehler.clone().map(|t| satz("terminfehler", t, SCHRIFT_SECONDARY, s.alert)))
            .children(hinweis.map(|t| satz("terminpost", t, SCHRIFT_SECONDARY, s.soft)));
        if f.laeuft {
            return unten.child(satz(
                "termin-laeuft",
                if post { t!("Wird gesendet.") } else { t!("Wird gesichert.") },
                SCHRIFT_BODY,
                s.ink,
            ));
        }
        if f.fragt {
            let zurueck = knopf("doch-nicht", t!("Zurück"), Art::Ruhig, cx).on_click(cx.listener(|this, _, window, cx| {
                if let Some(f) = &mut this.formular {
                    f.fragt = false;
                }
                this.tasten_zurueck(window, cx);
            }));
            let anderer_tag = plan.zip(vorher).is_some_and(|(p, v)| p.von.tag != v.von.tag);
            let zeit_neu = plan.zip(vorher).is_some_and(|(p, v)| (p.von, p.bis) != (v.von, v.bis));
            let takt = plan.zip(vorher).filter(|(p, v)| p.takt_neu(v)).and_then(|(p, _)| p.serie.as_ref());
            if let Some(serie) = takt {
                let text = tf!(
                    "Neu: {}. Das gilt für die ganze Serie, auch für vergangene Termine. Einzeln geänderte fallen auf die Serie zurück.",
                    serie.text()
                );
                return unten.child(
                    karte("serie-frage", t!("Ganze Serie ändern?"), cx)
                        .p(px(ABSTAND_L))
                        .child(satz("serie-fragetext", text, SCHRIFT_BODY, s.soft))
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .gap(px(ABSTAND_S))
                                .child(
                                    knopf("alle-termine", if post { t!("Ändern, senden") } else { t!("Ändern") }, Art::Voll, cx)
                                        .on_click(cx.listener(|this, _, _, cx| this.aendern(Umfang::Alle, cx))),
                                )
                                .child(zurueck),
                        ),
                );
            }
            let text = if anderer_tag {
                t!("Auf einen anderen Tag kommt nur dieser eine Termin der Serie.")
            } else if zeit_neu {
                t!("Bei „Ganze Serie“ können einzeln geänderte Termine auf die Zeit der Serie zurückfallen.")
            } else {
                t!("Der Termin gehört zu einer Serie.")
            };
            let wort = |w: &str| if post { tf!("{w}, senden"; w) } else { w.to_string() };
            return unten.child(
                karte("serie-frage", t!("Nur dieser oder alle?"), cx)
                    .p(px(ABSTAND_L))
                    .child(satz("serie-fragetext", text, SCHRIFT_BODY, s.soft))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap(px(ABSTAND_S))
                            .child(
                                knopf("nur-dieser", wort(t!("Nur dieser")), Art::Voll, cx)
                                    .on_click(cx.listener(|this, _, _, cx| this.aendern(Umfang::Dieser, cx))),
                            )
                            .when(!anderer_tag, |d| {
                                d.child(
                                    knopf("alle-termine", wort(t!("Ganze Serie")), Art::Ruhig, cx)
                                        .on_click(cx.listener(|this, _, _, cx| this.aendern(Umfang::Alle, cx))),
                                )
                            })
                            .child(zurueck),
                    ),
            );
        }
        unten.child(
            div()
                .flex()
                .gap(px(ABSTAND_S))
                .child(knopf("termin-weg", t!("Abbrechen"), Art::Ruhig, cx).flex_1().on_click(cx.listener(
                    |this, _, window, cx| {
                        if this.formular_weg(cx) {
                            this.fokus.focus(window, cx);
                        }
                        cx.notify();
                    },
                )))
                .child(
                    knopf("termin-sichern", was, Art::Voll, cx).flex_1().on_click(cx.listener(|this, _, _, cx| this.sichern(cx))),
                ),
        )
    }

    fn leute_zeigen(
        &self,
        d: Stateful<Div>,
        f: &Formular,
        zeit: Option<(Zeit, Zeit)>,
        s: Stil,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let vorschlaege = Self::vorschlaege(f);
        let sucht = Formular::wert(&f.leute, cx).chars().count() >= 2;
        let leer = match &f.treffer {
            _ if !sucht || f.zu || !vorschlaege.is_empty() => None,
            None => Some(t!("Wird gesucht.").to_string()),
            Some(Err(t)) => Some(t.clone()),
            Some(Ok(_)) => Some(t!("Niemand gefunden. Mit Eingabe nimmst du eine ganze Mailadresse.").into()),
        };
        let eigene = f.alt.as_ref().map(|(_, d)| (punkt(d.plan.von), punkt(d.plan.bis)));
        let leute = feld(t!("Leute einladen"), &f.leute, window, cx)
            .flex_none()
            .capture_action(cx.listener(|this, _: &MoveDown, window, cx| {
                if this.vorschlag_pfeil(true, window, cx) {
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|this, _: &MoveUp, window, cx| {
                if this.vorschlag_pfeil(false, window, cx) {
                    cx.stop_propagation();
                }
            }));
        d.child(leute)
            .children(leer.map(|t| satz("leute-leer", t, SCHRIFT_SMALL, s.soft).flex_none()))
            .when(!vorschlaege.is_empty(), |d| {
                d.child(
                    div()
                        .id("vorschlaege")
                        .role(Role::ListBox)
                        .aria_label(t!("Aus dem Adressbuch"))
                        .flex()
                        .flex_col()
                        .flex_none()
                        .p(px(ABSTAND_XS))
                        .rounded(px(ECKE_FIELD))
                        .bg(s.surface)
                        .when(s.kontrast, |d| d.border_1().border_color(s.ink))
                        .children(vorschlaege.into_iter().enumerate().map(|(i, p)| {
                            let wer = Wer { name: p.name.clone(), adresse: p.adresse.clone() };
                            let mehr = if p.abteilung.is_empty() {
                                p.adresse.clone()
                            } else {
                                format!("{}, {}", p.abteilung, p.adresse)
                            };
                            Button::new(("vorschlag", i))
                                .accessibility_label(tf!("{}, {mehr}, einladen", p.name; mehr))
                                .role(Role::ListBoxOption)
                                .aria_selected(i == f.wahl)
                                .when(i == f.wahl, |b| b.bg(s.hauch(0.16)))
                                .when(i == f.wahl && s.kontrast, |b| b.border_1().border_color(s.ink))
                                .flex()
                                .flex_none()
                                .items_center()
                                .justify_start()
                                .h(px(42.))
                                .px(px(ABSTAND_S))
                                .rounded(px(9.))
                                .drueber(s, move |b| b.bg(s.hauch(0.24)))
                                .focus_visible(move |b| ring(b, s.surface, s.accent))
                                .child(
                                    div()
                                        .min_w_0()
                                        .child(div().schrift(SCHRIFT_SECONDARY).truncate().child(zeigbar(&p.name)))
                                        .child(div().schrift(SCHRIFT_SMALL).text_color(s.soft).truncate().child(mehr)),
                                )
                                .on_click(
                                    cx.listener(move |this, _, window, cx| this.leute_nehmen(Some(wer.clone()), window, cx)),
                                )
                        })),
                )
            })
            .children(f.gaeste.iter().enumerate().map(|(i, g)| {
                let (name, wer) = (zeigbar(g.wer.text()), g.wer.adresse.clone());
                let (stand, farbe) = match f.zeiten.get(&g.wer.adresse).map(|z| &z.2).zip(zeit) {
                    None => (String::new(), s.soft),
                    Some((None, _)) => (t!("wird nachgesehen").into(), s.soft),
                    Some((Some(Err(t)), _)) => (t.clone(), s.soft),
                    Some((Some(Ok(z)), (von, bis))) => match frei::waehrend(z, punkt(von), punkt(bis), eigene) {
                        Lage::Frei => (t!("frei").into(), s.good),
                        Lage::Anderswo => (t!("arbeitet woanders").into(), s.ink),
                        Lage::Vorbehalt => (t!("vielleicht beschäftigt").into(), s.ink),
                        Lage::Beschaeftigt => (t!("beschäftigt").into(), s.alert),
                        Lage::Abwesend => (t!("abwesend").into(), s.alert),
                    },
                };
                let kann = g.rolle == Rolle::Kann;
                div()
                    .id(("eingeladen", i))
                    .role(Role::Group)
                    .aria_label(format!("{name}, {stand}"))
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(ABSTAND_XS))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(div().schrift(SCHRIFT_SECONDARY).truncate().child(name.clone()))
                            .child(satz(("gaststand", i), stand, SCHRIFT_SMALL, farbe).truncate()),
                    )
                    .child(
                        Button::new(("kann", i))
                            .accessibility_label(tf!("{name} kann dabei sein, muss aber nicht"; name))
                            .role(Role::CheckBox)
                            .aria_toggled(if kann { Toggled::True } else { Toggled::False })
                            .flex()
                            .flex_none()
                            .items_center()
                            .h(px(30.))
                            .px(px(ABSTAND_S))
                            .rounded(px(9.))
                            .schrift(SCHRIFT_SMALL)
                            .text_color(if kann { s.ink } else { s.soft })
                            .drueber(s, move |b| b.bg(s.hauch(0.16)))
                            .focus_visible(move |b| ring(b, s.ground, s.accent))
                            .child(if kann { t!("kann") } else { t!("muss") })
                            .tooltip(kurzhilfe(t!("Muss oder kann dabei sein")))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(g) = this.formular.as_mut().and_then(|f| f.gaeste.get_mut(i)) {
                                    g.rolle = if g.rolle == Rolle::Kann { Rolle::Muss } else { Rolle::Kann };
                                }
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new(("ausladen", i))
                            .tasten_bleiben()
                            .accessibility_label(tf!("{name} nicht einladen"; name))
                            .flex()
                            .flex_none()
                            .items_center()
                            .justify_center()
                            .size(px(30.))
                            .rounded(px(9.))
                            .text_color(s.soft)
                            .drueber(s, move |b| b.bg(s.hauch(0.16)))
                            .focus_visible(move |b| ring(b, s.ground, s.accent))
                            .child(kleinzeichen("\u{E711}", 12.))
                            .tooltip(kurzhilfe(t!("Nicht einladen")))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(f) =
                                    this.formular.as_mut().filter(|f| f.gaeste.get(i).is_some_and(|g| g.wer.adresse == wer))
                                {
                                    f.gaeste.remove(i);
                                    f.fehler = None;
                                }
                                cx.notify();
                            })),
                    )
            }))
    }

    /// Bis zu drei Zeiten, zu denen alle können, die müssen, man selbst und die gewählten Räume.
    /// Nichts, solange noch jemand fehlt oder niemand eingeladen ist.
    fn freie_zeiten(&self, f: &Formular, zeit: Option<(Zeit, Zeit)>) -> Option<Vec<frei::Punkt>> {
        let (von, bis) = zeit.filter(|(von, bis)| bis > von)?;
        // Was länger als ein Arbeitstag dauert, passt nie zwischen 8 und 18 Uhr. Dann sagt die Zeile nichts.
        let dauer = u16::try_from(von.bis(bis)).ok().filter(|d| !f.ganztags && *d <= 600)?;
        let muss = f.gaeste.iter().filter(|g| g.rolle == Rolle::Muss).map(|g| f.zeiten.get(&g.wer.adresse));
        let mut leute = vec![];
        for a in muss {
            match a?.2.as_ref()? {
                Ok(z) => leute.push(z),
                // Von wem nichts zu sehen ist, der sagt eben ab.
                Err(_) => {}
            }
        }
        if leute.is_empty() {
            return None;
        }
        let eigene = f.alt.as_ref().map(|(t, d)| (t, (punkt(d.plan.von), punkt(d.plan.bis))));
        let ich = |a: frei::Punkt, b: frei::Punkt| {
            let stoert = |t: &&Termin| {
                !t.ganztags && t.von < b.1 && t.bis > a.1 && eigene.is_none_or(|(m, _)| m.schluessel != t.schluessel)
            };
            !self.buch.meine(a.0).iter().any(stoert)
        };
        // Weiß der Server es noch nicht oder nie, wird der Raum nicht als frei ausgegeben.
        let raum = |i: usize, r: &Raum, a: frei::Punkt, b: frei::Punkt| {
            let mein = f.alt.as_ref().filter(|(_, d)| d.plan.hat_raum(&r.adresse)).map(|(t, _)| t);
            self.buch.stand(i, a.0) == Stand::Bekannt && self.buch.belegt(r, a, b, mein).is_none()
        };
        let jetzt = (self.heute(), self.jetzt());
        let ab = (von.tag, 0).max(jetzt);
        Some(frei::freie_zeiten(ab, dauer, 3, |a, b| {
            leute.iter().all(|z| frei::waehrend(z, a, b, eigene.map(|(_, e)| e)) <= Lage::Anderswo)
                && ich(a, b)
                && (self.buch.raeume.iter().enumerate())
                    .filter(|(_, r)| f.raeume.iter().any(|w| w.adresse == r.adresse))
                    .all(|(i, r)| raum(i, r, a, b))
        }))
    }

    /// Setzt den Beginn, das Ende rückt mit.
    fn zeit_nehmen(&mut self, (tag, m): frei::Punkt, window: &mut Window, cx: &mut Context<Self>) {
        let Some(f) = &self.formular else { return };
        f.tag.update(cx, |e, cx| e.set_value(tag.to_string(), window, cx));
        f.von.update(cx, |e, cx| e.set_value(uhr(m), window, cx));
        self.feld_geaendert(3, window, cx);
        // Links steht dann auch, was an dem Tag sonst los ist.
        self.gehe_zu(tag, cx);
    }

    fn freie_zeiten_zeigen(&self, f: &Formular, zeit: Option<(Zeit, Zeit)>, s: Stil, cx: &mut Context<Self>) -> Option<Div> {
        let l = self.freie_zeiten(f, zeit)?;
        let jetzt = zeit.map(|(von, _)| punkt(von));
        let text = if l.is_empty() { t!("In den nächsten zwei Wochen passt es nie allen.") } else { t!("Da können alle") };
        Some(
            div()
                .flex()
                .flex_col()
                .flex_none()
                .gap(px(ABSTAND_XS))
                .child(satz("freie-zeiten", text, SCHRIFT_SMALL, s.soft))
                .child(div().flex().flex_wrap().gap(px(ABSTAND_XS)).children(l.into_iter().enumerate().map(|(i, p)| {
                    let name = format!("{} {}, {}", wochentag_kurz(p.0.wochentag()), p.0.kurz(), uhr(p.1));
                    knopf(("freie-zeit", i), name, if jetzt == Some(p) { Art::Gewaehlt } else { Art::Ruhig }, cx)
                        .h(px(30.))
                        .px(px(ABSTAND_M))
                        .on_click(cx.listener(move |this, _, window, cx| this.zeit_nehmen(p, window, cx)))
                }))),
        )
    }

    /// Wie es um einen Raum in dieser Zeit steht. „Frei" nur, wenn der Server es weiß.
    fn raum_stand(&self, i: usize, r: &Raum, f: &Formular, zeit: Option<(Zeit, Zeit)>, s: Stil) -> (String, Hsla) {
        let Some((von, bis)) = zeit else { return (String::new(), s.soft) };
        let mein = f.alt.as_ref().filter(|(_, d)| d.plan.hat_raum(&r.adresse)).map(|(t, _)| t);
        let staende = [self.buch.stand(i, von.tag), self.buch.stand(i, bis.plus(-1).tag)];
        if let Some(t) = self.buch.belegt(r, punkt(von), punkt(bis), mein) {
            (tf!("belegt, {}", t.spanne()), s.alert)
        } else if staende.contains(&Stand::Unbekannt) {
            (t!("nicht bekannt").into(), s.soft)
        } else if staende.contains(&Stand::Laedt) {
            (t!("wird nachgesehen").into(), s.soft)
        } else {
            (t!("frei").into(), s.good)
        }
    }

    fn raeume_zeigen(
        &self,
        d: Stateful<Div>,
        f: &Formular,
        zeit: Option<(Zeit, Zeit)>,
        s: Stil,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        if self.buch.raeume.is_empty() {
            return d;
        }
        // Der gebuchte zuerst, dann die freien.
        let da = |r: &Raum| f.raeume.iter().any(|w| w.adresse.eq_ignore_ascii_case(&r.adresse));
        let mut raeume: Vec<_> =
            self.buch.raeume.iter().enumerate().map(|(i, r)| (i, r, da(r), self.raum_stand(i, r, f, zeit, s))).collect();
        raeume.sort_by_key(|(_, _, an, (stand, _))| (!an, stand != t!("frei")));
        d.child(
            div()
                .id("raumwahl")
                .role(Role::Group)
                .aria_label(t!("Raum buchen"))
                .flex()
                .flex_col()
                .flex_none()
                .gap(px(ABSTAND_XS))
                // Große Häuser haben viele Räume, der Rest des Formulars soll erreichbar bleiben.
                .max_h(px(240.))
                .overflow_y_scroll()
                .children(raeume.into_iter().map(|(i, r, an, (stand, farbe))| {
                    Button::new(("raumwahl", i))
                        .accessibility_label(
                            [r.name.as_str(), &r.info, &stand]
                                .iter()
                                .filter(|t| !t.is_empty())
                                .copied()
                                .collect::<Vec<_>>()
                                .join(", "),
                        )
                        .role(Role::CheckBox)
                        .aria_toggled(if an { Toggled::True } else { Toggled::False })
                        .flex()
                        .flex_none()
                        .items_center()
                        .justify_start()
                        .gap(px(ABSTAND_S))
                        .h(px(44.))
                        .px(px(ABSTAND_M))
                        .rounded(px(ECKE_FIELD))
                        .bg(if an { s.hauch(0.24) } else { s.surface })
                        .when(s.kontrast, |b| b.border_1().border_color(if an { s.accent } else { s.ink }))
                        .drueber(s, move |b| b.bg(s.hauch(0.16)))
                        .focus_visible(move |b| ring(b, s.ground, s.accent))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(div().schrift(SCHRIFT_SECONDARY).truncate().child(r.name.clone()))
                                .when(!r.info.is_empty(), |d| {
                                    d.child(div().schrift(SCHRIFT_SMALL).text_color(s.soft).truncate().child(r.info.clone()))
                                }),
                        )
                        .child(div().flex_none().schrift(SCHRIFT_SMALL).text_color(farbe).child(stand))
                        .when(an, |b| b.child(kleinzeichen(zeichen::HAKEN, 13.)))
                        .on_click(cx.listener(move |this, _, window, cx| this.raum_umschalten(i, window, cx)))
                })),
        )
        .when(f.serie.is_some() && !f.raeume.is_empty(), |d| {
            d.child(
                satz(
                    "raum-serie",
                    t!("Geprüft ist nur der erste Termin. Der Raum antwortet für jeden einzeln."),
                    SCHRIFT_SMALL,
                    s.soft,
                )
                .flex_none(),
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{adresse_gut, wann_text};
    use deskpulse_kern::{datum::Datum, demo::HEUTE};
    use deskpulse_konto::zeit::Zeit;

    #[test]
    fn wann() {
        let z = |n: i32, m| Zeit::neu(Datum(HEUTE.0 + n), m);
        let f = |a, b, g| wann_text(a, b, g).1;
        assert_eq!(f(z(0, 600), z(0, 660), false), "10:00 bis 11:00");
        assert_eq!(f(z(0, 1320), z(1, 0), false), "22:00 bis 24:00");
        assert_eq!(f(z(0, 1320), z(1, 60), false), "22:00 bis Donnerstag, 24. Dezember 2026, 1:00");
        assert_eq!(f(z(0, 0), z(1, 0), true), "ganztägig");
        assert_eq!(f(z(0, 0), z(3, 0), true), "ganztägig bis Freitag, 25. Dezember 2026");
    }

    #[test]
    fn adressen() {
        assert!(adresse_gut("jana@firma.example"));
        for a in ["jana", "@firma.example", "a@b", "a b@firma.example", "a@b@c.example", "<a@b.example>", ""] {
            assert!(!adresse_gut(a), "{a}");
        }
    }
}
