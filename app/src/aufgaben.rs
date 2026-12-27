//! Die Karte „Aufgaben“ auf der Startseite. Es sind dieselben wie in Outlook.

use crate::{stil::px, stil::*, teile::*};
use deskpulse_kern::{brauche::faellig, datum::Datum, text::zeigbar};
use deskpulse_kern::{t, tf};
use deskpulse_konto::{Aufgabe, AufgabeTat, Fehler};
use gpui_kit::{
    base::{
        Button,
        input::{InputEvent, InputState},
    },
    prelude::*,
    *,
};

/// Bitte an den Server: ohne Tat nur nachsehen.
pub struct AufgabenHolen(pub Option<AufgabeTat>);

impl EventEmitter<AufgabenHolen> for AufgabenKarte {}

/// So viele stehen da, bevor man die anderen aufklappt.
const ZUERST: usize = 8;

pub struct AufgabenKarte {
    liste: Option<Vec<Aufgabe>>,
    pub heute: Datum,
    name: Entity<InputState>,
    /// Welcher Tag gewählt ist, nach `tage`.
    wann: usize,
    alle: bool,
    fehler: Option<SharedString>,
    laeuft: bool,
    /// Der Text, der gerade zum Server ging und danach aus dem Feld soll.
    leeren: Option<String>,
    /// Zuletzt abgehakt, zum Zurückholen.
    abgehakt: Option<(String, SharedString)>,
    /// Die abgehakte Zeile ist gleich weg. Ohne neuen Fokus wirkte danach keine Taste.
    fokus: FocusHandle,
    _abo: Subscription,
}

impl AufgabenKarte {
    pub fn neu(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let name = eingabe(t!("Neue Aufgabe"), "", t!("Neue Aufgabe"), window, cx);
        let abo = cx.subscribe(&name, |this, _, e: &InputEvent, cx| match e {
            InputEvent::PressEnter { .. } => this.anlegen(cx),
            // Erst mit einem Text geht es um den Tag.
            InputEvent::Change => cx.notify(),
            _ => {}
        });
        Self {
            liste: None,
            heute: Datum::default(),
            name,
            wann: 0,
            alle: false,
            fehler: None,
            laeuft: false,
            leeren: None,
            abgehakt: None,
            fokus: cx.focus_handle(),
            _abo: abo,
        }
    }

    fn tage(&self) -> [(&'static str, Option<Datum>); 4] {
        let montag = Datum(self.heute.0 + 7 - self.heute.wochentag() as i32);
        [
            (t!("Ohne Tag"), None),
            (t!("Heute"), Some(self.heute)),
            (t!("Morgen"), Some(Datum(self.heute.0 + 1))),
            (t!("Nächsten Montag"), Some(montag)),
        ]
    }

    fn anlegen(&mut self, cx: &mut Context<Self>) {
        let titel = self.name.read(cx).value().trim().to_string();
        if self.laeuft || self.liste.is_none() || titel.is_empty() {
            return;
        }
        if titel.chars().count() > 255 {
            self.fehler = Some(t!("Das ist zu lang für eine Aufgabe.").into());
        } else {
            (self.laeuft, self.fehler) = (true, None);
            cx.emit(AufgabenHolen(Some(AufgabeTat::Neu(titel, self.tage()[self.wann].1))));
        }
        cx.notify();
    }

    fn abhaken(&mut self, id: String, titel: SharedString, ja: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.laeuft {
            return;
        }
        (self.laeuft, self.fehler) = (true, None);
        self.fokus.focus(window, cx);
        // Klappt es nicht, bringt die Antwort sie wieder.
        self.liste.iter_mut().for_each(|l| l.retain(|a| a.id != id));
        self.abgehakt = ja.then(|| (id.clone(), titel));
        cx.emit(AufgabenHolen(Some(AufgabeTat::Erledigt(id, ja))));
        cx.notify();
    }

    pub fn da(
        &mut self,
        getan: Option<(AufgabeTat, Result<(), Fehler>)>,
        liste: Result<Vec<Aufgabe>, Fehler>,
        cx: &mut Context<Self>,
    ) {
        if let Some((tat, erg)) = getan {
            self.laeuft = false;
            match (tat, erg) {
                (AufgabeTat::Neu(titel, _), Ok(())) => self.leeren = Some(titel),
                (AufgabeTat::Erledigt(..), Ok(())) => {}
                (t, Err(f)) => {
                    if matches!(t, AufgabeTat::Erledigt(..)) {
                        self.abgehakt = None;
                    }
                    self.fehler = Some(f.text().into());
                }
            }
        }
        match liste {
            // Was hier gerade unterwegs ist, kennt diese Liste noch nicht.
            Ok(l) if !self.laeuft => self.liste = Some(l),
            Err(f) if self.liste.is_some() && self.fehler.is_none() => self.fehler = Some(f.text().into()),
            _ => {}
        }
        cx.notify();
    }

    fn zeile(&self, i: usize, a: &Aufgabe, s: Stil, cx: &mut Context<Self>) -> Div {
        let titel: SharedString = if a.titel.is_empty() { t!("Ohne Titel").into() } else { zeigbar(&a.titel).into() };
        let (wann, dringend) = a.faellig.map_or((String::new(), false), |t| faellig(t, self.heute));
        let text = [wann.as_str(), if a.serie { t!("wiederholt sich") } else { "" }];
        let text = text.into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join(", ");
        let (id, name) = (a.id.clone(), titel.clone());
        div().flex().child(
            Button::new(("aufgabe", i))
                .accessibility_label([titel.as_ref(), &text].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join(", "))
                .role(Role::CheckBox)
                .aria_toggled(Toggled::False)
                .flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .justify_start()
                .text_left()
                .gap(px(ABSTAND_M))
                .min_h(px(44.))
                .py(px(ABSTAND_S))
                .px(px(ABSTAND_M))
                .rounded(px(ECKE_FIELD))
                .text_color(s.ink)
                .drueber(s, move |b| b.bg(s.hauch(0.10)))
                .active(|b| b.opacity(0.8))
                .focus_visible(move |b| ring(b, s.surface, s.accent))
                .child(div().size(px(20.)).flex_none().rounded(px(6.)).border_2().border_color(s.soft))
                .child(div().flex_1().min_w_0().truncate().schrift(SCHRIFT_BODY).child(titel))
                .when(!text.is_empty(), |b| {
                    b.child(
                        div()
                            .flex_none()
                            .schrift(SCHRIFT_SECONDARY)
                            .text_color(if dringend { s.alert } else { s.soft })
                            .child(text),
                    )
                })
                .on_click(cx.listener(move |this, _, window, cx| this.abhaken(id.clone(), name.clone(), true, window, cx))),
        )
    }
}

impl Render for AufgabenKarte {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let s = Stil::von(cx);
        if let Some(titel) = self.leeren.take() {
            // Wer inzwischen weitertippte, behält, was dazukam.
            let jetzt = self.name.read(cx).value();
            let rest = jetzt.trim_start().strip_prefix(titel.as_str()).map(|r| r.trim_start().to_string());
            if let Some(rest) = rest {
                if rest.is_empty() {
                    self.wann = 0;
                }
                self.name.update(cx, |n, cx| n.set_value(rest, window, cx));
            }
        }
        // Kennt der Server keine Aufgaben, fehlt die Karte.
        let Some(liste) = &self.liste else { return div().into_any_element() };
        let zeigt = if self.alle { liste.len() } else { ZUERST };
        let zeilen: Vec<_> = liste.iter().take(zeigt).enumerate().map(|(i, a)| self.zeile(i, a, s, cx)).collect();
        let mehr = liste.len().saturating_sub(zeigt);
        let schreibt = !self.name.read(cx).value().trim().is_empty();
        let tage = self.tage().into_iter().enumerate().map(|(i, (name, _))| {
            let an = i == self.wann;
            knopf(("aufgabe-tag", i), name, if an { Art::Gewaehlt } else { Art::Ruhig }, cx)
                .role(Role::RadioButton)
                .aria_toggled(if an { Toggled::True } else { Toggled::False })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.wann = i;
                    cx.notify();
                }))
        });
        let tage: Vec<_> = tage.collect();
        karte("aufgaben", t!("Aufgaben"), cx)
            .track_focus(&self.fokus)
            .when(liste.is_empty() && self.abgehakt.is_none(), |d| {
                d.child(satz("aufgaben-leer", t!("Keine offenen Aufgaben."), SCHRIFT_BODY, s.soft))
            })
            .when(!zeilen.is_empty(), |d| d.child(div().flex().flex_col().mx(px(-ABSTAND_M)).children(zeilen)))
            .when(mehr > 0, |d| {
                d.child(div().flex().child(knopf("aufgaben-alle", tf!("{mehr} weitere zeigen"; mehr), Art::Ruhig, cx).on_click(
                    cx.listener(|this, _, _, cx| {
                        this.alle = true;
                        cx.notify();
                    }),
                )))
            })
            .children(self.abgehakt.clone().map(|(id, titel)| {
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(ABSTAND_S))
                    .child(satz("abgehakt", tf!("Erledigt: {titel}"; titel), SCHRIFT_SECONDARY, s.soft).min_w_0().truncate())
                    .child(knopf("abgehakt-zurueck", t!("Rückgängig"), Art::Ruhig, cx).on_click(
                        cx.listener(move |this, _, window, cx| this.abhaken(id.clone(), titel.clone(), false, window, cx)),
                    ))
            }))
            .child(
                div().flex().gap(px(ABSTAND_S)).child(eingabefeld(&self.name, window, cx).bg(s.ground).flex_1().min_w_0()).child(
                    knopf("aufgabe-neu", t!("Anlegen"), Art::Ruhig, cx).on_click(cx.listener(|this, _, _, cx| this.anlegen(cx))),
                ),
            )
            .when(schreibt, |d| {
                d.child(
                    div()
                        .id("aufgabe-tage")
                        .role(Role::RadioGroup)
                        .aria_label(t!("Bis wann"))
                        .flex()
                        .flex_wrap()
                        .gap(px(ABSTAND_S))
                        .children(tage),
                )
            })
            .children(self.fehler.clone().map(|f| satz("aufgaben-fehler", f, SCHRIFT_SECONDARY, s.alert)))
            .into_any_element()
    }
}
