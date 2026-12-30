//! Die Bausteine aus DESIGN.md.

use crate::stil::px;
use crate::stil::*;
use deskpulse_kern::linie::{self, Zug};
use deskpulse_kern::t;
use gpui_kit::{
    base::{
        Button,
        input::{Input, InputAccessibility, InputState},
    },
    prelude::*,
    *,
};

/// Der Fokusring: 2 px in `accent` mit 2 px Abstand, nur bei Bedienung mit der Tastatur.
pub fn ring(s: StyleRefinement, innen: Hsla, farbe: Hsla) -> StyleRefinement {
    s.shadow(ringschatten(innen, farbe))
}

pub fn ringschatten(innen: Hsla, farbe: Hsla) -> Vec<BoxShadow> {
    let schatten = |farbe, breit| BoxShadow {
        color: farbe,
        offset: point(px(0.), px(0.)),
        blur_radius: px(0.),
        spread_radius: px(breit),
        inset: false,
    };
    vec![schatten(farbe, 4.), schatten(innen, 2.)]
}

#[derive(Clone, Copy, PartialEq)]
pub enum Art {
    Ruhig,
    /// Nur Text, bis die Maus darüber ist. Für alles neben dem wichtigsten Knopf.
    Schlicht,
    Voll,
    Riskant,
    /// Der gewählte Teil einer Auswahl. Voll ist schon der wichtigste Knopf.
    Gewaehlt,
}

pub fn knopf(id: impl Into<ElementId>, text: impl Into<SharedString>, art: Art, cx: &App) -> Button {
    let s = Stil::von(cx);
    let text = text.into();
    let (grund, drueber, schrift) = match art {
        Art::Ruhig => (s.hauch(0.16), s.hauch(0.24), s.ink),
        Art::Schlicht => (transparent_black(), s.hauch(0.16), s.ink),
        Art::Gewaehlt if s.kontrast => (s.solid, s.solid, s.on_solid),
        Art::Gewaehlt => (s.hauch(0.32), s.hauch(0.32), s.ink),
        Art::Voll if s.kontrast => (s.solid, s.solid, s.on_solid),
        Art::Voll => (s.solid, s.solid.opacity(0.88), s.on_solid),
        Art::Riskant => (s.pulse, s.pulse.opacity(0.88), s.on_pulse),
    };
    let (innen, aussen) = (s.surface, s.accent);
    Button::new(id)
        .accessibility_label(text.clone())
        .schrift(SCHRIFT_BUTTON)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .h(px(36.))
        .px(px(18.))
        .rounded_full()
        .bg(grund)
        .text_color(schrift)
        .when(s.kontrast && art != Art::Schlicht, |b| b.border_1().border_color(s.ink))
        .drueber(s, move |b| b.bg(drueber))
        .active(|b| b.opacity(0.8))
        .focus_visible(move |b| ring(b, innen, aussen))
        .child(text)
}

pub trait TastenBleiben {
    /// Ein Mausklick lässt die Tastatur, wo sie ist. Sonst wirkten Entf und Pfeile danach nicht mehr in der Liste,
    /// und Eingabe drückte denselben Knopf noch einmal. Mit Tab ist er weiter zu erreichen.
    fn tasten_bleiben(self) -> Self;
}

impl TastenBleiben for Button {
    fn tasten_bleiben(self) -> Self {
        self.on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
    }
}

pub fn symbol(name: &str, aktiv: bool, farbe: Hsla) -> Svg {
    svg().path(if aktiv { format!("{name}-aktiv") } else { name.into() }).size(px(24.)).flex_none().text_color(farbe)
}

pub fn karte(id: &'static str, titel: impl Into<SharedString>, cx: &App) -> Stateful<Div> {
    let s = Stil::von(cx);
    let titel = titel.into();
    div()
        .id(id)
        .role(Role::Group)
        .aria_label(titel.clone())
        .flex()
        .flex_col()
        .gap(px(14.))
        .p(px(ABSTAND_XL))
        .rounded(px(ECKE_CARD))
        .bg(s.surface)
        .when(s.kontrast, |d| d.border_1().border_color(s.ink))
        .child(ueberschrift((id, 0usize), titel, SCHRIFT_CARD_TITLE, 2))
}

/// Eine Überschrift, die auch der Vorleser als solche erkennt.
pub fn ueberschrift(id: impl Into<ElementId>, text: impl Into<SharedString>, art: Schrift, stufe: usize) -> Stateful<Div> {
    let text = text.into();
    div().id(id).role(Role::Heading).aria_level(stufe).aria_label(text.clone()).schrift(art).child(text)
}

/// Text, den auch der Vorleser kennt. Ohne Rolle sieht er ihn nicht.
pub fn satz(id: impl Into<ElementId>, text: impl Into<SharedString>, art: Schrift, farbe: Hsla) -> Stateful<Div> {
    let text = text.into();
    div().id(id).role(Role::Label).aria_value(text.clone()).schrift(art).text_color(farbe).child(text)
}

pub fn strich(breite: f32) -> PathBuilder {
    PathBuilder::stroke(px(0.)).with_style(PathStyle::Stroke(StrokeOptions {
        line_width: breite,
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        ..Default::default()
    }))
}

pub fn malen(pfad: PathBuilder, farbe: Hsla, window: &mut Window) {
    if let Ok(pfad) = pfad.build() {
        window.paint_path(pfad, farbe);
    }
}

/// Der Tag im Kopf, so breit wie der Platz.
pub fn tageslinie(l: linie::Tageslinie, ruhig: Hsla, pulse: Hsla, jetzt: Hsla) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |b, _, window, _| {
            let mass = b.size.width / px(linie::BREITE);
            // Die Höhe folgt der Breite, aber nur bis zum Platz, der da ist.
            let hoch = mass.min(b.size.height / px(linie::HOEHE));
            let p = |x: f32, y: f32| b.origin + point(px(x * mass), px(y * hoch));
            for (zuege, farbe, breite) in [(&l.termine, ruhig, 5.), (&l.offen, pulse, 7.)] {
                let mut pfad = strich(breite * hoch.clamp(0.6, 1.1));
                for z in zuege {
                    match *z {
                        Zug::Auf(x, y) => pfad.move_to(p(x, y)),
                        Zug::Zu(x, y) => pfad.line_to(p(x, y)),
                        Zug::Bogen(sx, sy, x, y) => pfad.curve_to(p(x, y), p(sx, sy)),
                    }
                }
                malen(pfad, farbe, window);
            }
            let r = px(9. * hoch.clamp(0.6, 1.1));
            let m = p(l.jetzt.0, l.jetzt.1);
            window.paint_quad(fill(Bounds::new(m - point(r, r), size(r * 2., r * 2.)), jetzt).corner_radii(r));
        },
    )
    .size_full()
}

/// Fortschritt als Pulslinie mit sieben Ausschlägen.
pub fn fortschritt(anteil: f32, grund: Hsla, farbe: Hsla) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |b, _, window, _| {
            let mass = b.size.width / px(280.);
            let ganz = linie::fortschritt();
            for (punkte, farbe) in [(ganz.clone(), grund), (linie::bis_anteil(&ganz, anteil), farbe)] {
                let mut pfad = strich(5.);
                for (i, (x, y)) in punkte.into_iter().enumerate() {
                    let p = b.origin + point(px(x * mass), px(y));
                    if i == 0 { pfad.move_to(p) } else { pfad.line_to(p) }
                }
                malen(pfad, farbe, window);
            }
        },
    )
    .w_full()
    .h(px(40.))
}

/// Kleinkram zeichnet das System, siehe DESIGN.md.
pub mod zeichen {
    pub const NEU: &str = "\u{E710}";
    pub const LOESCHEN: &str = "\u{E74D}";
    pub const ARCHIV: &str = "\u{E7B8}";
    pub const VERSCHIEBEN: &str = "\u{E8DE}";
    pub const ANTWORT: &str = "\u{E97A}";
    pub const ALLE: &str = "\u{E8C2}";
    pub const WEITER: &str = "\u{E89C}";
    pub const GELESEN: &str = "\u{E8C3}";
    pub const UNGELESEN: &str = "\u{E715}";
    pub const FAHNE: &str = "\u{E7C1}";
    pub const FAHNE_VOLL: &str = "\u{EB4B}";
    pub const ANHANG: &str = "\u{E723}";
    pub const ORDNER: &str = "\u{E8B7}";
    pub const EINGANG: &str = "\u{E715}";
    pub const STIFT: &str = "\u{E70F}";
    pub const SENDEN: &str = "\u{E724}";
    pub const JUNK: &str = "\u{E8F8}";
    pub const AUF: &str = "\u{E70D}";
    pub const ZU: &str = "\u{E76C}";
    pub const LINKS: &str = "\u{E76B}";
    pub const RECHTS: &str = "\u{E76C}";
    pub const HAKEN: &str = "\u{E73E}";
    pub const LEUTE: &str = "\u{E716}";
    pub const AUSSCHNEIDEN: &str = "\u{E8C6}";
    pub const EINFUEGEN: &str = "\u{E77F}";
    pub const RECHTSCHREIBUNG: &str = "\u{F87B}";
    pub const KOPIEREN: &str = "\u{E8C8}";
    pub const SCHLOSS: &str = "\u{E72E}";
    pub const TELEFON: &str = "\u{E717}";
    pub const NETZ: &str = "\u{E774}";
    pub const SPRECHEN: &str = "\u{E8BD}";
    pub const PERSON: &str = "\u{E77B}";
    pub const UHR: &str = "\u{E823}";
    pub const MEHR: &str = "\u{E712}";
    pub const SORTIEREN: &str = "\u{E8CB}";
    pub const DICHTE: &str = "\u{E8FD}";
    pub const FILTER: &str = "\u{E71C}";
    pub const GLOCKE: &str = "\u{EA8F}";
    pub const AUSWAHL: &str = "\u{E762}";
    pub const KASTEN: &str = "\u{E739}";
    pub const KASTEN_AN: &str = "\u{E73A}";
    pub const FETT: &str = "\u{E8DD}";
    pub const KURSIV: &str = "\u{E8DB}";
    pub const UNTERSTRICHEN: &str = "\u{E8DC}";
    pub const LISTE: &str = "\u{E8FD}";
    /// Gibt es in der Schrift von Windows nicht, darum zeichnet es `kleinzeichen` selbst.
    pub const NUMMERN: &str = "123";
    pub const FARBE: &str = "\u{E790}";
    pub const SCHRIFT: &str = "\u{E8D2}";
    pub const WICHTIG: &str = "\u{E8C9}";
    pub const BLITZ: &str = "\u{E945}";
    pub const VERKNUEPFEN: &str = "\u{E71B}";
    pub const ZUSAMMEN: &str = "\u{EA3C}";
    pub const VERLAUF: &str = "\u{E81C}";
    pub const OEFFNEN: &str = "\u{E8A7}";
    pub const ANDOCKEN: &str = "\u{E944}";
    pub const SPEICHERN: &str = "\u{E74E}";
    pub const KAEFER: &str = "\u{EBE8}";
    pub const DRUCKEN: &str = "\u{E749}";
    pub const LUPE: &str = "\u{E721}";
    pub const WEG: &str = "\u{E711}";
    pub const SEITE: &str = "\u{E90D}";
    /// Hält in einem Menü den Platz frei.
    pub const LEER: &str = "";
    pub const BILD: &str = "\u{E8B9}";
    pub const SIGNATUR: &str = "\u{E76D}";
    pub const KATEGORIE: &str = "\u{E8EC}";
}

/// Eine nummerierte Liste, in einem Feld von 16 mal 16. Die Zeilen liegen wie bei den Punkten daneben.
fn nummern(groesse: f32) -> Div {
    let malen = move |b: Bounds<Pixels>, (): (), window: &mut Window, _: &mut App| {
        let farbe = window.text_style().color;
        let e = groesse / 16.;
        let zuege: [&[(f32, f32)]; 6] = [
            &[(6.5, 3.), (15.5, 3.)],
            &[(6.5, 8.), (15.5, 8.)],
            &[(6.5, 13.), (15.5, 13.)],
            &[(1.2, 1.9), (2.5, 0.8), (2.5, 4.8)],
            &[(0.9, 6.6), (1.9, 5.9), (3.2, 6.3), (3.2, 7.3), (0.9, 9.9), (3.6, 9.9)],
            &[(0.9, 11.2), (3.3, 11.2), (2., 12.8), (3.4, 13.6), (2.9, 15.1), (0.9, 15.)],
        ];
        for z in zuege {
            let mut pfad = strich(e * massstab());
            for (i, (x, y)) in z.iter().enumerate() {
                let p = b.origin + point(px(x * e), px(y * e));
                if i == 0 { pfad.move_to(p) } else { pfad.line_to(p) }
            }
            crate::teile::malen(pfad, farbe, window);
        }
    };
    div().flex_none().size(px(groesse)).child(canvas(|_, _, _| (), malen).size_full())
}

pub fn kleinzeichen(z: &'static str, groesse: f32) -> Div {
    if z == zeichen::NUMMERN {
        return nummern(groesse);
    }
    // Windows 10 kennt „Segoe Fluent Icons" noch nicht.
    let mut d = div().flex_none().font_family("Segoe Fluent Icons").text_size(px(groesse)).line_height(px(groesse + 2.));
    d.text_style().font_fallbacks = Some(FontFallbacks::from_fonts(vec!["Segoe MDL2 Assets".into()]));
    d.child(z)
}

struct Kurzhilfe(SharedString);

impl Render for Kurzhilfe {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let s = Stil::von(cx);
        div().px(px(10.)).py(px(6.)).rounded(px(8.)).bg(s.ink).text_color(s.ground).schrift(SCHRIFT_SMALL).child(self.0.clone())
    }
}

pub fn kurzhilfe(text: impl Into<SharedString>) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    let text = text.into();
    move |_, cx| cx.new(|_| Kurzhilfe(text.clone())).into()
}

/// Ein Knopf im Band oben. Wird es eng, bleibt nur das Zeichen, der Name steht in der Kurzhilfe.
pub fn band_knopf(id: &'static str, z: &'static str, name: &'static str, taste: &'static str, lang: bool, cx: &App) -> Button {
    let s = Stil::von(cx);
    let hilfe: SharedString = if taste.is_empty() { name.into() } else { format!("{name} ({taste})").into() };
    Button::new(id)
        .accessibility_label(name)
        .schrift(SCHRIFT_SECONDARY)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .gap(px(7.))
        .h(px(36.))
        .min_w(px(36.))
        .px(px(if lang { 11. } else { 9. }))
        .rounded(px(ECKE_FIELD))
        .text_color(s.ink)
        .drueber(s, move |b| b.bg(s.hauch(0.16)))
        .active(|b| b.opacity(0.7))
        .focus_visible(move |b| ring(b, s.ground, s.accent))
        .child(kleinzeichen(z, 16.))
        .when(lang, |b| b.child(name))
        .tooltip(kurzhilfe(hilfe))
        .tasten_bleiben()
}

/// Ein Knopf in einer Werkzeugleiste: flach, nur was an ist hat eine Fläche.
pub fn leisten_knopf(
    id: &'static str,
    z: &'static str,
    name: &'static str,
    taste: &'static str,
    lang: bool,
    an: bool,
    cx: &App,
) -> Button {
    let s = Stil::von(cx);
    let (grund, schrift) = match (an, s.kontrast) {
        (true, true) => (s.solid, s.on_solid),
        (true, false) => (s.hauch(0.24), s.ink),
        _ => (transparent_black(), s.ink),
    };
    band_knopf(id, z, name, taste, lang, cx)
        .rounded(px(8.))
        .bg(grund)
        .text_color(schrift)
        .drueber(s, move |b| if an { b.opacity(0.88) } else { b.bg(s.hauch(0.16)) })
        .focus_visible(move |b| ring(b, s.surface, s.accent))
}

/// Derselbe Knopf auf dem farbigen Kopf.
pub fn kopf_knopf(id: &'static str, z: &'static str, name: &'static str, taste: &'static str, lang: bool, cx: &App) -> Button {
    let s = Stil::von(cx);
    let b = band_knopf(id, z, name, taste, lang, cx).text_color(s.hero_ink);
    if s.kontrast {
        return b;
    }
    b.drueber(s, move |b| b.bg(s.hero_ink.opacity(0.16))).focus_visible(move |b| ring(b, s.hero, s.hero_ink))
}

/// Der farbige Kopf eines Bereichs, mit seiner Knopfzeile darin.
pub fn kopf(band: impl IntoElement, s: Stil) -> Div {
    div()
        .flex_none()
        .pt(px(32.))
        .pb(px(6.))
        .rounded_b(px(ECKE_CARD))
        .bg(s.hero)
        .when(s.kontrast, |d| d.border_1().border_color(s.ink))
        .child(band)
}

/// Die Unterteilung eines Bereichs, auf dem farbigen Kopf.
pub fn kopf_reiter<V: 'static, T: Copy + PartialEq + 'static>(
    id: &'static str,
    name: &'static str,
    werte: &[(T, &'static str)],
    an: T,
    tun: fn(&mut V, T, &mut Window, &mut Context<V>),
    cx: &mut Context<V>,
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
        .map(|d| if s.kontrast { d.border_1().border_color(s.ink) } else { d.bg(s.hero_ink.opacity(0.14)) })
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
                .text_color(if an && s.kontrast { s.on_solid } else { s.hero_ink })
                .when(an, |b| b.bg(if s.kontrast { s.solid } else { s.hero_ink.opacity(0.26) }))
                .when(!an && !s.kontrast, |b| b.drueber(s, move |b| b.bg(s.hero_ink.opacity(0.10))))
                .focus_visible(move |b| ring(b, s.hero, s.hero_ink))
                .child(text)
                .on_click(cx.listener(move |this, _, window, cx| tun(this, wert, window, cx)))
        }))
}

/// Der Kopf eines Bereichs mit seinem Namen und seiner Unterteilung.
pub fn kopf_titel(name: &'static str, id: &'static str, reiter: impl IntoElement, s: Stil) -> Div {
    kopf(
        div()
            .flex()
            .flex_none()
            .flex_wrap()
            .items_center()
            .min_h(px(52.))
            .px(px(ABSTAND_L))
            .gap_x(px(ABSTAND_XL))
            .gap_y(px(ABSTAND_S))
            .child(ueberschrift(id, name, SCHRIFT_SECTION, 1).text_color(if s.kontrast { s.ink } else { s.hero_ink }))
            .child(reiter),
        s,
    )
}

pub fn trenner(s: Stil) -> Div {
    div().flex_none().w(px(1.)).h(px(20.)).mx(px(4.)).bg(s.hairline)
}

/// Ein Eingabefeld mit dem Namen darüber.
pub fn feld(name: &'static str, eingabe: &Entity<InputState>, window: &Window, cx: &App) -> Div {
    let s = Stil::von(cx);
    div()
        .flex()
        .flex_col()
        .gap(px(ABSTAND_XS))
        .when(!name.is_empty(), |d| d.child(div().schrift(SCHRIFT_SMALL).text_color(s.soft).child(name)))
        .child(eingabefeld(eingabe, window, cx))
}

pub fn eingabefeld(eingabe: &Entity<InputState>, window: &Window, cx: &App) -> Div {
    let s = Stil::von(cx);
    let aktiv = eingabe.focus_handle(cx).is_focused(window);
    div()
        .h(px(36.))
        .flex()
        .items_center()
        .px(px(ABSTAND_M))
        .rounded(px(ECKE_FIELD))
        .bg(s.surface)
        .schrift(SCHRIFT_BODY)
        .when(s.kontrast, |d| d.border_1().border_color(s.ink))
        .when(aktiv, |d| d.shadow(ringschatten(s.ground, s.accent)))
        .child(div().flex_1().min_w_0().child(Input::new(eingabe)))
}

pub fn eingabe<V: 'static>(
    name: &'static str,
    wert: &str,
    platzhalter: &'static str,
    window: &mut Window,
    cx: &mut Context<V>,
) -> Entity<InputState> {
    let wert = wert.to_string();
    cx.new(|cx| {
        let mut e = InputState::new(window, cx).placeholder(platzhalter).default_value(wert);
        crate::feld::mit_menue(&mut e, cx);
        e.set_accessibility(InputAccessibility::new(Some(Role::TextInput)).with_label(Some(name.into())));
        e
    })
}

/// Ein Feld für etwas Geheimes. Was darin steht, sieht auch der Vorleser nicht.
pub fn geheimfeld<V: 'static>(name: &'static str, window: &mut Window, cx: &mut Context<V>) -> Entity<InputState> {
    cx.new(|cx| {
        let mut e = InputState::new(window, cx).masked(true);
        let zugaenglich = InputAccessibility::new(Some(Role::PasswordInput)).with_label(Some(name.into()));
        e.set_accessibility(zugaenglich.with_value_exposed(false));
        crate::feld::mit_menue(&mut e, cx);
        e
    })
}

/// Das kleine Quadrat einer Kategorie.
pub fn farbpunkt(farbe: Hsla) -> Div {
    div().size(px(9.)).flex_none().rounded(px(3.)).bg(farbe)
}

/// Eine Zeile in einem Menü.
#[derive(Clone)]
pub struct Punkt<A> {
    pub zeichen: &'static str,
    pub text: SharedString,
    pub taste: &'static str,
    pub tiefe: usize,
    /// Ein Farbpunkt vor dem Text.
    pub farbe: Option<Hsla>,
    pub tun: A,
}

impl<A> Punkt<A> {
    pub fn neu(zeichen: &'static str, text: impl Into<SharedString>, taste: &'static str, tun: A) -> Self {
        Self { zeichen, text: text.into(), taste, tiefe: 0, farbe: None, tun }
    }
}

/// Nur für das, was wirklich über der Seite schwebt.
pub fn schatten() -> Vec<BoxShadow> {
    vec![BoxShadow {
        color: black().opacity(0.18),
        offset: point(px(0.), px(8.)),
        blur_radius: px(24.),
        spread_radius: px(0.),
        inset: false,
    }]
}

/// Das Menü auf Rechtsklick. Pfeile, Eingabe und Esc gehen auch.
pub struct Menue<A> {
    pub ort: Point<Pixels>,
    /// Ein Satz über den Zeilen, der sagt, worum es geht.
    pub kopf: Option<SharedString>,
    pub punkte: Vec<Punkt<A>>,
    wahl: usize,
    fokus: FocusHandle,
    davor: Option<FocusHandle>,
    rollen: ScrollHandle,
}

/// Eine Ansicht, die ein Menü zeigen kann.
pub trait MitMenue<A: Clone + 'static>: Sized + 'static {
    fn menue(&mut self) -> &mut Option<Menue<A>>;
    fn menue_tun(&mut self, tun: A, window: &mut Window, cx: &mut Context<Self>);

    fn menue_auf(&mut self, ort: Point<Pixels>, punkte: Vec<Punkt<A>>, window: &mut Window, cx: &mut Context<Self>) {
        let davor = window.focused(cx);
        let fokus = cx.focus_handle();
        fokus.focus(window, cx);
        // Nach einem Rechtsklick nimmt sich die Liste darunter die Tastatur sonst gleich wieder.
        let noch = fokus.clone();
        window.defer(cx, move |window, cx| noch.focus(window, cx));
        *self.menue() = Some(Menue { ort, kopf: None, punkte, wahl: 0, fokus, davor, rollen: ScrollHandle::new() });
        cx.notify();
    }

    /// Schließt das Menü. Sagt, ob eins offen war.
    fn menue_zu(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(m) = self.menue().take() else { return false };
        if let Some(f) = m.davor {
            f.focus(window, cx);
        }
        cx.notify();
        true
    }

    fn menue_waehlen(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let tun = self.menue().as_ref().and_then(|m| m.punkte.get(i)).map(|p| p.tun.clone());
        self.menue_zu(window, cx);
        if let Some(tun) = tun {
            self.menue_tun(tun, window, cx);
        }
    }

    fn menue_taste(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(m) = self.menue() else { return };
        let n = m.punkte.len().max(1);
        match e.keystroke.key.as_str() {
            "down" => m.wahl = (m.wahl + 1) % n,
            "up" => m.wahl = (m.wahl + n - 1) % n,
            "home" => m.wahl = 0,
            "end" => m.wahl = n - 1,
            "enter" | "space" => {
                let i = m.wahl;
                self.menue_waehlen(i, window, cx);
            }
            "tab" => {
                self.menue_zu(window, cx);
            }
            _ => return,
        }
        // Lange Menüs rollen mit.
        if let Some(m) = self.menue() {
            m.rollen.scroll_to_item(m.wahl + usize::from(m.kopf.is_some()));
        }
        cx.stop_propagation();
        cx.notify();
    }

    fn menue_zeichnen(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let s = Stil::von(cx);
        let m = self.menue().as_ref()?;
        let (ort, wahl, punkte, fokus, rollen) = (m.ort, m.wahl, m.punkte.clone(), m.fokus.clone(), m.rollen.clone());
        let kopf = m.kopf.clone();
        let blatt = div()
            .id("menue")
            .role(Role::Menu)
            .aria_label(t!("Menü"))
            .track_focus(&fokus)
            .on_key_down(cx.listener(Self::menue_taste))
            .on_mouse_down_out(cx.listener(|this, _, window, cx| {
                this.menue_zu(window, cx);
            }))
            .occlude()
            .min_w(px(220.))
            .max_h(px(480.))
            .overflow_y_scroll()
            .track_scroll(&rollen)
            .p(px(6.))
            .flex()
            .flex_col()
            .rounded(px(14.))
            .bg(s.ground)
            .border_1()
            .border_color(if s.kontrast { s.ink } else { s.hairline })
            // Das Menü schwebt wirklich, darum hier ein Schatten.
            .shadow(schatten())
            .schrift(SCHRIFT_SECONDARY)
            .children(kopf.map(|t| {
                satz("menue-kopf", t, SCHRIFT_SECONDARY, s.soft).max_w(px(300.)).flex_none().px(px(10.)).pt(px(6.)).pb(px(8.))
            }))
            .children(punkte.into_iter().enumerate().map(|(i, p)| {
                let an = i == wahl;
                let farbe = if an && s.kontrast { s.on_solid } else { s.ink };
                div()
                    .id(("punkt", i))
                    .role(Role::MenuItem)
                    .aria_label(p.text.clone())
                    .when(an, |d| d.aria_active_descendant())
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(10.))
                    .h(px(34.))
                    .pl(px(10. + 14. * p.tiefe as f32))
                    .pr(px(10.))
                    .rounded(px(9.))
                    .text_color(farbe)
                    .when(an, |d| d.bg(if s.kontrast { s.solid } else { s.hauch(0.16) }))
                    .on_mouse_move(cx.listener(move |this, _, _, cx| {
                        if let Some(m) = this.menue().as_mut().filter(|m| m.wahl != i) {
                            m.wahl = i;
                            cx.notify();
                        }
                    }))
                    .on_click(cx.listener(move |this, _, window, cx| this.menue_waehlen(i, window, cx)))
                    .child(kleinzeichen(p.zeichen, 15.).w(px(17.)).flex_none())
                    .children(p.farbe.map(farbpunkt))
                    .child(div().flex_1().child(p.text))
                    .when(!p.taste.is_empty(), |d| {
                        d.child(div().pl(px(18.)).text_color(if an { farbe } else { s.soft }).child(p.taste))
                    })
            }));
        Some(
            deferred(anchored().position(ort).snap_to_window_with_margin(px(8.)).child(blatt))
                .with_priority(1)
                .into_any_element(),
        )
    }
}
