//! Das Formular für einen eigenen Kontakt. Es steht im Adressbuch.

use crate::{stil::px, stil::*, teile::*};
use deskpulse_kern::t;
use deskpulse_konto::{Fehler, Kontakt, KontaktTat};
use gpui_kit::{
    base::input::{InputEvent, InputState},
    prelude::*,
    *,
};

pub enum KontaktTun {
    Tat(KontaktTat),
    Zu,
}

impl EventEmitter<KontaktTun> for KontaktForm {}

const NAMEN: [&str; 5] = ["Name", "Mailadresse", "Firma", "Telefon", "Handy"];

pub struct KontaktForm {
    /// Nichts bei einem neuen.
    alt: Option<Kontakt>,
    felder: [Entity<InputState>; 5],
    fehler: Option<SharedString>,
    fragt: bool,
    laeuft: bool,
    _abos: Vec<Subscription>,
}

impl KontaktForm {
    pub fn neu(alt: Option<Kontakt>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let k = alt.clone().unwrap_or_default();
        let werte = [k.name, k.adresse, k.firma, k.telefon, k.handy];
        let felder = std::array::from_fn(|i| eingabe(t!(NAMEN[i]), &werte[i], "", window, cx));
        let abo = |f: &Entity<InputState>, cx: &mut Context<Self>| {
            cx.subscribe(f, |this, _, e: &InputEvent, cx| {
                if matches!(e, InputEvent::PressEnter { .. }) {
                    this.sichern(cx);
                }
            })
        };
        let abos = felder.iter().map(|f| abo(f, cx)).collect();
        felder[0].focus_handle(cx).focus(window, cx);
        Self { alt, felder, fehler: None, fragt: false, laeuft: false, _abos: abos }
    }

    /// Ob etwas dasteht, das noch nirgends gespeichert ist.
    pub fn angefangen(&self, cx: &App) -> bool {
        let k = self.alt.clone().unwrap_or_default();
        let alt = [k.name, k.adresse, k.firma, k.telefon, k.handy];
        self.felder.iter().zip(alt).any(|(f, a)| f.read(cx).value().trim() != a.trim())
    }

    pub fn fokus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.felder[0].focus_handle(cx).focus(window, cx);
    }

    fn sichern(&mut self, cx: &mut Context<Self>) {
        if self.laeuft {
            return;
        }
        let w = |i: usize| self.felder[i].read(cx).value().trim().to_string();
        let neu = Kontakt { id: String::new(), name: w(0), adresse: w(1), firma: w(2), telefon: w(3), handy: w(4) };
        self.fehler = None;
        if neu.name.is_empty() {
            self.fehler = Some(t!("Der Name fehlt noch.").into());
        } else if !neu.adresse.is_empty() && deskpulse_kern::einstellungen::mailadresse(&neu.adresse).is_none() {
            self.fehler = Some(t!("Die Mailadresse stimmt noch nicht.").into());
        } else {
            self.laeuft = true;
            cx.emit(KontaktTun::Tat(match self.alt.clone() {
                Some(alt) => KontaktTat::Aendern { neu: Kontakt { id: alt.id.clone(), ..neu }, alt },
                None => KontaktTat::Neu(neu),
            }));
        }
        cx.notify();
    }

    pub fn ging_nicht(&mut self, f: &Fehler, cx: &mut Context<Self>) {
        (self.laeuft, self.fragt, self.fehler) = (false, false, Some(f.text().into()));
        cx.notify();
    }
}

impl Render for KontaktForm {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let s = Stil::von(cx);
        let titel = if self.alt.is_some() { t!("Kontakt bearbeiten") } else { t!("Neuer Kontakt") };
        let id = self.alt.as_ref().map(|a| a.id.clone());
        let fragt = self.fragt;
        karte("kontakt", titel, cx)
            .max_w(px(560.))
            .children(NAMEN.iter().zip(&self.felder).map(|(n, f)| feld_auf_karte(t!(*n), f, s, window, cx)))
            .children(self.fehler.clone().map(|f| satz("kontakt-fehler", f, SCHRIFT_SECONDARY, s.alert)))
            .when(self.laeuft, |d| d.child(satz("kontakt-laeuft", t!("Wird gespeichert."), SCHRIFT_SECONDARY, s.soft)))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(ABSTAND_S))
                    .child(
                        knopf("kontakt-sichern", t!("Speichern"), Art::Voll, cx)
                            .on_click(cx.listener(|this, _, _, cx| this.sichern(cx))),
                    )
                    .child(
                        knopf("kontakt-zu", t!("Abbrechen"), Art::Ruhig, cx)
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(KontaktTun::Zu))),
                    )
                    .children(id.map(|id| {
                        let (text, art) =
                            if fragt { (t!("Wirklich löschen"), Art::Riskant) } else { (t!("Löschen"), Art::Ruhig) };
                        knopf("kontakt-weg", text, art, cx).on_click(cx.listener(move |this, _, _, cx| {
                            if this.laeuft {
                                return;
                            }
                            if fragt {
                                this.laeuft = true;
                                cx.emit(KontaktTun::Tat(KontaktTat::Weg(id.clone())));
                            }
                            this.fragt = !fragt;
                            cx.notify();
                        }))
                    })),
            )
    }
}

fn feld_auf_karte(name: &'static str, f: &Entity<InputState>, s: Stil, window: &Window, cx: &App) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(ABSTAND_XS))
        .child(div().schrift(SCHRIFT_SMALL).text_color(s.soft).child(name))
        .child(eingabefeld(f, window, cx).bg(s.ground))
}
