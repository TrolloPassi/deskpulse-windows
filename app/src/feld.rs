//! Was in jedem Textfeld geht: das Menü auf Rechtsklick und die Rechtschreibprüfung.
//!
//! Das Wörterbuch kommt von Windows und liegt auf dem PC, nichts davon geht ins Netz. Es arbeitet in einem
//! eigenen Faden, damit das Tippen nie wartet. Was kein Wörterbuch findet, steht in `schreibhilfe.rs`.

use crate::{
    draussen,
    teile::{Punkt, zeichen},
};
use deskpulse_kern::{
    gestalt::{Marke, Stil, ordnen},
    schreibhilfe::{self, Sprache, Umfeld, Wort},
};
use deskpulse_kern::{t, tf};
use futures::{StreamExt as _, channel::mpsc};
use gpui_kit::{
    base::input::{
        Copy, Cut, InputBaseState, InputMode, InputModeKind, InputState, Paste, SelectAll, SpellChecker, TextDecoration,
        TextareaMode, TextareaState,
    },
    *,
};
use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    ops::Range,
    rc::Rc,
};
use windows::{
    Win32::{
        Globalization::{ISpellChecker, ISpellCheckerFactory, SpellCheckerFactory},
        System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree},
    },
    core::{HSTRING, PWSTR},
};

/// So viele Vorschläge stehen höchstens im Menü.
const VORSCHLAEGE: usize = 4;

#[derive(Clone, Debug, PartialEq)]
enum Urteil {
    /// Ist noch beim Wörterbuch.
    Offen,
    Gut,
    Falsch(Vec<String>),
}

type Schluessel = (Sprache, String, bool);

/// Eine Stelle im Text, an der etwas nicht stimmt.
#[derive(Clone, Debug, PartialEq)]
pub struct Stelle {
    pub ort: Range<usize>,
    /// Was das Wörterbuch nicht kennt, erklärt sich von selbst.
    pub grund: Option<String>,
    pub besser: Vec<String>,
    pub wichtig: bool,
    pub lernbar: bool,
}

/// Ein Textfeld, ein- oder mehrzeilig.
#[derive(Clone)]
pub enum Feld {
    Zeile(WeakEntity<InputState>),
    Text(WeakEntity<TextareaState>),
}

/// Damit ein Menü zu seinem Feld zurückfindet.
pub trait Feldart: InputModeKind + Sized {
    fn feld(e: WeakEntity<InputBaseState<Self>>) -> Feld;
}

impl Feldart for InputMode {
    fn feld(e: WeakEntity<InputBaseState<Self>>) -> Feld {
        Feld::Zeile(e)
    }
}

impl Feldart for TextareaMode {
    fn feld(e: WeakEntity<InputBaseState<Self>>) -> Feld {
        Feld::Text(e)
    }
}

macro_rules! je {
    ($feld:expr, $e:ident => $was:expr) => {
        match $feld {
            Feld::Zeile($e) => $e.upgrade().map(|$e| $was),
            Feld::Text($e) => $e.upgrade().map(|$e| $was),
        }
    };
}

/// Ein Feld, dessen Text geprüft wird.
struct Geprueft {
    feld: Feld,
    pruefer: Rc<Pruefer>,
}

type Oeffner = Rc<dyn Fn(Feld, Point<Pixels>, &mut Window, &mut App)>;

pub struct Schreibhilfe {
    an: Cell<bool>,
    urteile: RefCell<HashMap<Schluessel, Urteil>>,
    eigene: RefCell<HashSet<String>>,
    /// Vor- und Nachnamen aus dem Postfach.
    namen: RefCell<HashSet<String>>,
    /// Zählt mit, wenn sich an den Urteilen etwas ändert.
    stand: Cell<u64>,
    hin: std::sync::mpsc::Sender<Vec<Schluessel>>,
    felder: RefCell<Vec<Geprueft>>,
    oeffnen: RefCell<Option<Oeffner>>,
    lernen: RefCell<Option<Rc<dyn Fn(String, &mut App)>>>,
    _hoeren: Task<()>,
}

impl Global for Schreibhilfe {}

pub fn einrichten(cx: &mut App) {
    let (hin, fragen) = std::sync::mpsc::channel::<Vec<Schluessel>>();
    let (zurueck, mut antworten) = mpsc::unbounded();
    std::thread::spawn(move || {
        let buch = Woerterbuch::neu();
        while let Ok(mut fragen_jetzt) = fragen.recv() {
            // Was inzwischen dazukam, geht gleich mit.
            fragen_jetzt.extend(fragen.try_iter().flatten());
            for stapel in fragen_jetzt.chunks(40) {
                let fertig: Vec<_> = stapel.iter().map(|s| (s.clone(), buch.urteil(s))).collect();
                if zurueck.unbounded_send(fertig).is_err() {
                    return;
                }
            }
        }
    });
    let hoeren = cx.spawn(async move |cx| {
        while let Some(fertig) = antworten.next().await {
            cx.update(|cx| {
                let h = cx.global::<Schreibhilfe>();
                let neues = fertig.iter().any(|(_, u)| matches!(u, Urteil::Falsch(_)));
                h.urteile.borrow_mut().extend(fertig);
                if neues {
                    auffrischen(cx);
                }
            });
        }
    });
    cx.set_global(Schreibhilfe {
        an: Cell::new(true),
        urteile: RefCell::default(),
        eigene: RefCell::default(),
        namen: RefCell::default(),
        stand: Cell::new(0),
        hin,
        felder: RefCell::default(),
        oeffnen: RefCell::default(),
        lernen: RefCell::default(),
        _hoeren: hoeren,
    });
}

/// Wer das Menü zeichnet, und wer sich gelernte Wörter merkt. Beides macht das Fenster.
pub fn anmelden(
    oeffnen: impl Fn(Feld, Point<Pixels>, &mut Window, &mut App) + 'static,
    lernen: impl Fn(String, &mut App) + 'static,
    cx: &App,
) {
    let h = cx.global::<Schreibhilfe>();
    *h.oeffnen.borrow_mut() = Some(Rc::new(oeffnen));
    *h.lernen.borrow_mut() = Some(Rc::new(lernen));
}

/// Aus den Einstellungen: ob geprüft wird, und welche Wörter jemand selbst dazugelernt hat.
pub fn einstellen(an: bool, eigene: &[String], cx: &mut App) {
    let h = cx.global::<Schreibhilfe>();
    let eigene: HashSet<String> = eigene.iter().map(|w| w.to_lowercase()).collect();
    if h.an.get() == an && *h.eigene.borrow() == eigene {
        return;
    }
    h.an.set(an);
    *h.eigene.borrow_mut() = eigene;
    auffrischen(cx);
}

/// Namen von Leuten, mit denen man schreibt. Sie sind nie falsch geschrieben.
pub fn namen_dazu<'a>(leute: impl Iterator<Item = &'a str>, cx: &mut App) {
    let h = cx.global::<Schreibhilfe>();
    let vorher = h.namen.borrow().len();
    h.namen.borrow_mut().extend(leute.flat_map(schreibhilfe::namensteile).filter(|n| n.chars().count() > 1));
    if h.namen.borrow().len() != vorher {
        auffrischen(cx);
    }
}

/// Alle Felder sollen neu nachsehen. Das Textfeld merkt sich sonst, was es bei diesem Text fand.
fn auffrischen(cx: &mut App) {
    let h = cx.global::<Schreibhilfe>();
    h.stand.set(h.stand.get() + 1);
    h.felder.borrow_mut().retain(|g| match &g.feld {
        Feld::Zeile(e) => e.upgrade().is_some(),
        Feld::Text(e) => e.upgrade().is_some(),
    });
    let felder: Vec<_> = h.felder.borrow().iter().map(|g| (g.feld.clone(), g.pruefer.clone())).collect();
    // Vielleicht ist gerade ein Feld in Arbeit.
    cx.defer(move |cx| {
        for (feld, p) in felder {
            let p: Rc<dyn SpellChecker> = p;
            let _ = match feld {
                Feld::Zeile(e) => e.update(cx, |f, cx| f.set_spell_checker(Some(p), cx)),
                Feld::Text(e) => e.update(cx, |f, cx| f.set_spell_checker(Some(p), cx)),
            };
        }
        cx.refresh_windows();
    });
}

/// Gibt einem Feld das Menü auf Rechtsklick.
pub fn mit_menue<M: Feldart>(f: &mut InputBaseState<M>, cx: &Context<InputBaseState<M>>) {
    let feld = M::feld(cx.weak_entity());
    f.on_context_menu(Rc::new(move |_, _, ort, window, cx| {
        let oeffnen = cx.global::<Schreibhilfe>().oeffnen.borrow().clone();
        if let Some(o) = oeffnen {
            o(feld.clone(), ort, window, cx);
        }
    }));
}

/// Was im Feld fett, kursiv oder unterstrichen ist. Beim Tippen wandert es mit.
pub fn gestalt(f: &TextareaState) -> Vec<Marke> {
    let art = |h: &HighlightStyle| match h {
        HighlightStyle { font_weight: Some(_), .. } => Stil::Fett,
        HighlightStyle { font_style: Some(_), .. } => Stil::Kursiv,
        HighlightStyle { background_color: Some(_), .. } => Stil::Gross,
        HighlightStyle { fade_out: Some(_), .. } => Stil::Klein,
        // Welche es ist, sagt der Farbton. Die Helligkeit hängt vom Aussehen ab.
        HighlightStyle { color: Some(f), .. } if f.h < 0.2 => Stil::Rot,
        HighlightStyle { color: Some(f), .. } if f.h < 0.5 => Stil::Gruen,
        HighlightStyle { color: Some(_), .. } => Stil::Blau,
        _ => Stil::Unterstrichen,
    };
    ordnen(f.decorations().iter().map(|d| Marke { ort: d.range.clone(), stil: art(&d.style) }).collect())
}

/// Größer oder kleiner schreiben kann das Feld nicht, darum sind solche Stellen hinterlegt oder blasser.
pub fn gestalten(f: &mut TextareaState, marken: &[Marke], cx: &mut Context<TextareaState>) {
    let s = *cx.global::<crate::stil::Stil>();
    let farbe = |ton: f32| HighlightStyle {
        color: Some(hsla(ton, 0.75, if s.ground.l < 0.5 { 0.72 } else { 0.32 }, 1.)),
        ..Default::default()
    };
    let wie = |art: Stil| match art {
        Stil::Rot => farbe(0.),
        Stil::Gruen => farbe(0.35),
        Stil::Blau => farbe(0.6),
        Stil::Gross => HighlightStyle { background_color: Some(s.hauch(0.16)), ..Default::default() },
        Stil::Klein => HighlightStyle { fade_out: Some(0.3), ..Default::default() },
        Stil::Fett => HighlightStyle { font_weight: Some(FontWeight::BOLD), ..Default::default() },
        Stil::Kursiv => HighlightStyle { font_style: Some(FontStyle::Italic), ..Default::default() },
        Stil::Unterstrichen => {
            HighlightStyle { underline: Some(UnderlineStyle { thickness: px(1.), ..Default::default() }), ..Default::default() }
        }
    };
    f.set_decorations(marken.iter().map(|m| TextDecoration::new(m.ort.clone(), wie(m.stil))).collect(), cx);
}

/// Prüft ab jetzt die Rechtschreibung in diesem Feld.
pub fn pruefen<M: Feldart>(e: &Entity<InputBaseState<M>>, cx: &mut App) {
    let pruefer = Rc::new(Pruefer::default());
    let p: Rc<dyn SpellChecker> = pruefer.clone();
    e.update(cx, |f, cx| f.set_spell_checker(Some(p), cx));
    cx.global::<Schreibhilfe>().felder.borrow_mut().push(Geprueft { feld: M::feld(e.downgrade()), pruefer });
}

/// Sagt der Prüfung, an wen die Mail geht und welche Signatur darunter steht.
pub fn umfeld(feld: &Feld, neu: Umfeld, cx: &mut App) {
    let Some(p) = feld.pruefer(cx) else { return };
    if *p.umfeld.borrow() != neu {
        *p.umfeld.borrow_mut() = neu;
        p.zuletzt.take();
        auffrischen(cx);
    }
}

type Gemerkt = (u64, String, Rc<[Stelle]>);

#[derive(Default)]
struct Pruefer {
    umfeld: RefCell<Umfeld>,
    zuletzt: RefCell<Option<Gemerkt>>,
}

impl Pruefer {
    fn stellen(&self, text: &str, cx: &App) -> Rc<[Stelle]> {
        let h = cx.global::<Schreibhilfe>();
        if !h.an.get() {
            return Rc::new([]);
        }
        if let Some((stand, t, s)) = &*self.zuletzt.borrow()
            && *stand == h.stand.get()
            && t == text
        {
            return s.clone();
        }
        let s: Rc<[Stelle]> = h.suchen(text, &self.umfeld.borrow()).into();
        *self.zuletzt.borrow_mut() = Some((h.stand.get(), text.into(), s.clone()));
        s
    }
}

impl SpellChecker for Pruefer {
    fn misspelled_words(&self, text: &str, cx: &App) -> Vec<Range<usize>> {
        self.stellen(text, cx).iter().map(|s| s.ort.clone()).collect()
    }

    /// Die Vorschläge stehen in unserem eigenen Menü.
    fn guesses(&self, _: &str, _: &App) -> Vec<SharedString> {
        vec![]
    }

    fn learn(&self, wort: &str, cx: &mut App) {
        merken(wort.into(), cx);
    }
}

fn merken(wort: String, cx: &mut App) {
    let lernen = cx.global::<Schreibhilfe>().lernen.borrow().clone();
    if let Some(l) = lernen {
        l(wort, cx);
    }
}

impl Schreibhilfe {
    fn suchen(&self, text: &str, u: &Umfeld) -> Vec<Stelle> {
        let hier: HashSet<String> = u.an.iter().flat_map(|a| schreibhilfe::namensteile(a)).collect();
        let voll = Umfeld { namen: self.namen.borrow().clone(), ..u.clone() };
        let mut aus: Vec<Stelle> = schreibhilfe::regeln(text, &voll)
            .into_iter()
            .map(|f| Stelle { ort: f.ort, grund: Some(f.grund), besser: f.besser, wichtig: f.wichtig, lernbar: false })
            .collect();
        let (mut urteile, eigene) = (self.urteile.borrow_mut(), self.eigene.borrow());
        let mut offen = vec![];
        // Je Zeile: wie viele Wörter, und welche davon falsch sind.
        let mut zeilen: HashMap<usize, (usize, Vec<Stelle>)> = HashMap::new();
        let (mut zeile, mut bis) = (0, 0);
        for w in schreibhilfe::woerter(text, &u.signatur) {
            zeile += text[bis..w.ort.start].matches('\n').count();
            bis = w.ort.start;
            let z = zeilen.entry(zeile).or_default();
            z.0 += 1;
            if bekannt(&w, &eigene, &voll.namen, &hier) {
                continue;
            }
            let s = (w.sprache, w.text, w.punkt);
            match urteile.get(&s) {
                Some(Urteil::Falsch(besser)) => {
                    z.1.push(Stelle { ort: w.ort, grund: None, besser: besser.clone(), wichtig: false, lernbar: true })
                }
                Some(_) => {}
                None => {
                    urteile.insert(s.clone(), Urteil::Offen);
                    offen.push(s);
                }
            }
        }
        if !offen.is_empty() {
            let _ = self.hin.send(offen);
        }
        for (n, falsch) in zeilen.into_values() {
            // Kennt das Wörterbuch kaum ein Wort, ist es eine andere Sprache oder Programmtext.
            if n < 5 || falsch.len() * 2 <= n {
                aus.extend(falsch);
            }
        }
        aus.sort_by_key(|s| (s.ort.start, s.lernbar));
        let mut ende = 0;
        aus.retain(|s| {
            let frei = s.ort.start >= ende;
            if frei {
                ende = s.ort.end;
            }
            frei
        });
        aus
    }
}

fn bekannt(w: &Wort, eigene: &HashSet<String>, namen: &HashSet<String>, hier: &HashSet<String>) -> bool {
    let klein = w.text.to_lowercase();
    if eigene.contains(&klein) {
        return true;
    }
    let kennt = |n: &str| namen.contains(n) || hier.contains(n);
    let gross = w.text.starts_with(char::is_uppercase);
    // Auch „Janas Auto“ und „Weber-Müller“.
    gross && (kennt(&klein) || klein.strip_suffix('s').is_some_and(kennt) || (klein.contains('-') && klein.split('-').all(kennt)))
}

/// Die Stellen im Text dieses Feldes, die auffallen.
pub fn stellen(feld: &Feld, cx: &App) -> Rc<[Stelle]> {
    match (feld.pruefer(cx), feld.text(cx)) {
        (Some(p), Some(t)) => p.stellen(&t, cx),
        _ => Rc::new([]),
    }
}

/// Was man im Menü eines Feldes tun kann.
#[derive(Clone, Debug, PartialEq)]
pub enum FeldTun {
    /// Stelle, was dort steht, und was stattdessen hin soll.
    Ersetzen(Range<usize>, String, String),
    Lernen(String),
    Ausschneiden,
    Kopieren,
    Einfuegen,
    Alles,
}

/// Überschrift und Zeilen für das Menü, mit den Vorschlägen für diese Stelle zuerst.
pub fn punkte(feld: &Feld, stelle: Option<&Stelle>, cx: &App) -> (Option<SharedString>, Vec<Punkt<FeldTun>>) {
    let mut aus = vec![];
    let mut kopf = None;
    if let Some(s) = stelle
        && let Some(alt) = feld.text(cx).and_then(|t| t.get(s.ort.clone()).map(String::from))
    {
        kopf = s
            .grund
            .clone()
            .or_else(|| s.besser.is_empty().then(|| tf!("„{alt}“ steht nicht im Wörterbuch."; alt)))
            .map(Into::into);
        aus.extend(
            s.besser
                .iter()
                .map(|b| Punkt::neu(zeichen::STIFT, b.clone(), "", FeldTun::Ersetzen(s.ort.clone(), alt.clone(), b.clone()))),
        );
        if s.lernbar {
            aus.push(Punkt::neu(zeichen::NEU, t!("Wort merken"), "", FeldTun::Lernen(alt)));
        }
    }
    let (gewaehlt, geheim) = feld.zustand(cx);
    if gewaehlt && !geheim {
        aus.push(Punkt::neu(zeichen::AUSSCHNEIDEN, t!("Ausschneiden"), t!("Strg+X"), FeldTun::Ausschneiden));
        aus.push(Punkt::neu(zeichen::KOPIEREN, t!("Kopieren"), t!("Strg+C"), FeldTun::Kopieren));
    }
    aus.push(Punkt::neu(zeichen::EINFUEGEN, t!("Einfügen"), t!("Strg+V"), FeldTun::Einfuegen));
    aus.push(Punkt::neu(zeichen::LEER, t!("Alles markieren"), t!("Strg+A"), FeldTun::Alles));
    (kopf, aus)
}

/// Ruft im Feld auf, was gewählt wurde. Der Fokus ist da schon zurück.
pub fn tun(feld: &Feld, tun: FeldTun, window: &mut Window, cx: &mut App) {
    match tun {
        FeldTun::Ersetzen(ort, alt, neu) => {
            // Zwischen Rechtsklick und Wahl kann sich der Text nicht ändern, eine alte Stelle wäre aber schlimm.
            if feld.text(cx).is_some_and(|t| t.get(ort.clone()) == Some(alt.as_str())) {
                feld.ersetzen(ort, neu, window, cx);
            }
        }
        FeldTun::Lernen(wort) => merken(wort, cx),
        // Die Zwischenablage gehört dem Menschen am PC, nicht dem virtuellen Nutzer.
        FeldTun::Ausschneiden | FeldTun::Kopieren | FeldTun::Einfuegen if draussen::gesperrt() => {}
        FeldTun::Ausschneiden => window.dispatch_action(Box::new(Cut), cx),
        FeldTun::Kopieren => window.dispatch_action(Box::new(Copy), cx),
        FeldTun::Einfuegen => window.dispatch_action(Box::new(Paste), cx),
        FeldTun::Alles => window.dispatch_action(Box::new(SelectAll), cx),
    }
}

pub fn hinein(feld: &Feld, window: &mut Window, cx: &mut App) {
    je!(feld, e => e.update(cx, |f, cx| f.focus(window, cx)));
}

/// Das Feld mit dem Fokus, wenn es geprüft wird.
pub fn aktives(window: &Window, cx: &App) -> Option<Feld> {
    let felder = cx.global::<Schreibhilfe>().felder.borrow();
    felder.iter().map(|g| &g.feld).find(|f| f.hat_fokus(window, cx)).cloned()
}

/// Führt zur nächsten Stelle hinter dem Zeiger, am Ende wieder von vorn.
pub fn naechste(feld: &Feld, window: &mut Window, cx: &mut App) -> Option<Stelle> {
    let alle = stellen(feld, cx);
    let ab = feld.zeiger(cx)?;
    let s = alle.iter().find(|s| s.ort.end > ab).or(alle.first())?.clone();
    feld.waehlen(s.ort.clone(), window, cx);
    Some(s)
}

impl Feld {
    fn kennung(&self) -> EntityId {
        match self {
            Self::Zeile(e) => e.entity_id(),
            Self::Text(e) => e.entity_id(),
        }
    }

    fn pruefer(&self, cx: &App) -> Option<Rc<Pruefer>> {
        let felder = cx.global::<Schreibhilfe>().felder.borrow();
        felder.iter().find(|g| g.feld.kennung() == self.kennung()).map(|g| g.pruefer.clone())
    }

    fn text(&self, cx: &App) -> Option<String> {
        je!(self, e => e.read(cx).value().to_string())
    }

    fn hat_fokus(&self, window: &Window, cx: &App) -> bool {
        je!(self, e => e.focus_handle(cx).is_focused(window)).unwrap_or(false)
    }

    /// Ist etwas markiert, und ist es ein Passwort?
    fn zustand(&self, cx: &App) -> (bool, bool) {
        je!(self, e => {
            let p = e.read(cx);
            (!p.selected_range().is_empty(), p.presentation().is_masked())
        })
        .unwrap_or_default()
    }

    fn zeiger(&self, cx: &App) -> Option<usize> {
        je!(self, e => e.read(cx).cursor())
    }

    /// Worauf der Rechtsklick traf.
    pub fn getroffen(&self, cx: &App) -> Option<Stelle> {
        let ort = je!(self, e => e.read(cx).context_menu_offset())??;
        stellen(self, cx).iter().find(|s| s.ort.start <= ort && ort <= s.ort.end).cloned()
    }

    fn waehlen(&self, ort: Range<usize>, window: &mut Window, cx: &mut App) {
        je!(self, e => e.update(cx, |f, cx| {
            f.focus(window, cx);
            f.set_selected_range(ort, cx);
        }));
    }

    fn ersetzen(&self, ort: Range<usize>, neu: String, window: &mut Window, cx: &mut App) {
        je!(self, e => e.update(cx, |f, cx| {
            f.focus(window, cx);
            f.set_selected_range(ort, cx);
            f.replace(neu, window, cx);
        }));
    }

    /// Links unter der Stelle, wenn sie zu sehen ist.
    pub fn platz(&self, ort: &Range<usize>, cx: &App) -> Option<Point<Pixels>> {
        je!(self, e => e.read(cx).range_to_bounds(ort)).flatten().map(|b| b.bottom_left())
    }
}

/// Das Wörterbuch von Windows. Lebt nur in seinem Faden.
struct Woerterbuch {
    deutsch: Option<ISpellChecker>,
    englisch: Option<ISpellChecker>,
}

impl Woerterbuch {
    fn neu() -> Self {
        let fabrik: Option<ISpellCheckerFactory> = unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            CoCreateInstance(&SpellCheckerFactory, None, CLSCTX_ALL).ok()
        };
        let holen = |sprachen: &[&str]| {
            let f = fabrik.as_ref()?;
            sprachen.iter().find_map(|s| unsafe {
                let s = HSTRING::from(*s);
                f.IsSupported(&s).ok()?.as_bool().then(|| f.CreateSpellChecker(&s).ok())?
            })
        };
        Self { deutsch: holen(&["de-DE", "de-AT", "de-CH"]), englisch: holen(&["en-US", "en-GB"]) }
    }

    fn urteil(&self, (sprache, wort, punkt): &Schluessel) -> Urteil {
        let (haupt, neben) = match sprache {
            Sprache::Deutsch => (&self.deutsch, &self.englisch),
            Sprache::Englisch => (&self.englisch, &self.deutsch),
        };
        // Fehlt die Sprache auf diesem PC, ist nichts falsch.
        let Some(haupt) = haupt else { return Urteil::Gut };
        if richtig(haupt, wort) || (*punkt && richtig(haupt, &format!("{wort}."))) {
            return Urteil::Gut;
        }
        // „Deployment“ mitten im deutschen Satz ist kein Fehler. Kurze Wörter gleichen sich zu oft zufällig.
        if wort.chars().count() > 4 && neben.as_ref().is_some_and(|n| richtig(n, wort)) {
            return Urteil::Gut;
        }
        if let Some(b) = schreibhilfe::getrennt(wort) {
            return Urteil::Falsch(vec![b]);
        }
        Urteil::Falsch(vorschlaege(haupt, wort).unwrap_or_default())
    }
}

fn richtig(buch: &ISpellChecker, wort: &str) -> bool {
    // Antwortet Windows nicht, streicht die App lieber nichts an.
    unsafe {
        buch.Check(&HSTRING::from(wort)).is_ok_and(|e| {
            let mut f = None;
            e.Next(&mut f).is_err() || f.is_none()
        })
    }
}

fn vorschlaege(buch: &ISpellChecker, wort: &str) -> windows::core::Result<Vec<String>> {
    let liste = unsafe { buch.Suggest(&HSTRING::from(wort))? };
    let mut aus = vec![];
    while aus.len() < VORSCHLAEGE {
        let mut s = [PWSTR::null()];
        let mut n = 0;
        let _ = unsafe { liste.Next(&mut s, Some(&mut n)) };
        if n == 0 || s[0].is_null() {
            break;
        }
        let t = unsafe { s[0].to_string() };
        unsafe { CoTaskMemFree(Some(s[0].0.cast())) };
        aus.extend(t.ok().filter(|t| t != wort && !aus.contains(t)));
    }
    Ok(aus)
}

#[cfg(test)]
mod tests {
    use super::{Sprache, Urteil, VORSCHLAEGE, Woerterbuch};

    /// Prüft mit dem echten Wörterbuch dieses PCs. Fehlt ihm eine Sprache, gibt es nichts zu prüfen.
    #[test]
    fn woerterbuch_von_windows() {
        let b = Woerterbuch::neu();
        if b.deutsch.is_none() || b.englisch.is_none() {
            return;
        }
        let u = |w: &str| b.urteil(&(Sprache::Deutsch, w.into(), false));
        for w in ["Serverraumschlüssel", "Deployment", "Meeting", "E-Mail-Adresse", "geht's", "Freitagnachmittag", "Backup"] {
            assert_eq!(u(w), Urteil::Gut, "{w}");
        }
        for (falsch, besser) in [
            ("nähmlich", "nämlich"),
            ("garnicht", "gar nicht"),
            ("Vorraus", "Voraus"),
            ("termin", "Termin"),
            ("ausversehen", "aus Versehen"),
            ("Standart", "Standard"),
            ("daß", "dass"),
        ] {
            assert!(
                matches!(u(falsch), Urteil::Falsch(v) if v.first().is_some_and(|x| x == besser) && v.len() <= VORSCHLAEGE),
                "{falsch}"
            );
        }
        assert_eq!(b.urteil(&(Sprache::Deutsch, "ggf".into(), true)), Urteil::Gut);
        assert!(matches!(b.urteil(&(Sprache::Englisch, "recieve".into(), false)), Urteil::Falsch(v) if v[0] == "receive"));
        // Unsinn und sehr Langes bringen es nicht aus der Ruhe.
        for w in [String::new(), "ä".repeat(3000), "\u{301}".into(), "a\0b".into()] {
            u(&w);
        }
    }
}
