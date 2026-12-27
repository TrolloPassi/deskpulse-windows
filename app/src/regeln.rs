//! Die Karten „Regeln“ und „Kategorien“ in den Einstellungen. Neue Regeln entstehen im Rechtsklick auf eine Mail.

use crate::{
    echt::{RegelTat, Stand},
    stil::px,
    stil::*,
    teile::*,
};
use deskpulse_kern::{t, tf};
use deskpulse_konto::Fehler;
use gpui_kit::{
    base::input::{InputEvent, InputState},
    prelude::*,
    *,
};

/// Bitte an den Server: ohne Tat nur nachsehen.
pub struct RegelnHolen(pub Option<RegelTat>);

impl EventEmitter<RegelnHolen> for RegelKarte {}

pub struct RegelKarte {
    /// Der Knopf „Löschen“ ist gleich weg. Ohne neuen Fokus wirkte danach keine Taste.
    fokus: FocusHandle,
    /// Was der Server zuletzt nannte, je Regel fertig in Worten.
    da: Option<(Vec<Zeile>, bool)>,
    fehler: Option<SharedString>,
    /// Bei welcher Regel gerade die Rückfrage steht.
    fragt: Option<String>,
    laeuft: bool,
}

struct Zeile {
    id: String,
    name: SharedString,
    text: SharedString,
}

impl RegelKarte {
    pub fn neu(cx: &mut Context<Self>) -> Self {
        Self { fokus: cx.focus_handle(), da: None, fehler: None, fragt: None, laeuft: false }
    }

    /// `namen`: wie die Ordner heißen.
    pub fn da(&mut self, erg: Result<Stand, Fehler>, namen: &dyn Fn(usize) -> Option<String>, cx: &mut Context<Self>) {
        self.laeuft = false;
        match erg {
            Ok((liste, outlook)) => {
                let zeile = |(ordner, r): (Option<usize>, deskpulse_konto::Regel)| {
                    let wann = if r.wenn.is_empty() { t!("Alle Mails").into() } else { tf!("Mails {}", r.wenn) };
                    let ziel = r.nach.as_ref().map(|_| match ordner.and_then(namen) {
                        Some(n) => tf!("nach „{n}“"; n),
                        None => t!("in einen Ordner, den es hier nicht gibt").into(),
                    });
                    let tut = ziel.into_iter().chain((!r.tut.is_empty()).then_some(r.tut)).collect::<Vec<_>>().join(", ");
                    let aus = if r.an { "" } else { t!(" (aus)") };
                    Zeile { id: r.id, name: format!("{}{aus}", r.name).into(), text: format!("{wann}: {tut}").into() }
                };
                self.da = Some((liste.into_iter().map(zeile).collect(), outlook));
                (self.fehler, self.fragt) = (None, None);
            }
            Err(f) => self.fehler = Some(f.text().into()),
        }
        cx.notify();
    }
}

impl Render for RegelKarte {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let s = Stil::von(cx);
        let klein = |id: &'static str, t: SharedString, f: Hsla| satz(id, t, SCHRIFT_SECONDARY, f);
        let karte = karte("regeln", t!("Regeln"), cx).track_focus(&self.fokus);
        let Some((liste, outlook)) = &self.da else {
            let text = self.fehler.clone().unwrap_or(t!("Geht, sobald dein Postfach verbunden ist.").into());
            return karte.child(satz("regeln-leer", text, SCHRIFT_BODY, s.soft));
        };
        let hinweis = if *outlook {
            t!("Diese Regeln verwaltet Outlook. Ändern kannst du sie nur dort.")
        } else {
            t!(
                "Eine neue legst du mit Rechtsklick auf eine Mail an: „Immer verschieben …“. Sie gilt auch, wenn DeskPulse zu ist."
            )
        };
        let zeilen: Vec<_> = liste
            .iter()
            .enumerate()
            .map(|(i, r)| {
                let fragt = self.fragt.as_ref() == Some(&r.id);
                let id = r.id.clone();
                div()
                    .flex()
                    .items_center()
                    .gap(px(ABSTAND_S))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(satz(("regel-name", i), r.name.clone(), SCHRIFT_BODY, s.ink).truncate())
                            .child(satz(("regel-text", i), r.text.clone(), SCHRIFT_SECONDARY, s.soft)),
                    )
                    .when(!outlook && !self.laeuft, |d| {
                        d.child(
                            knopf(
                                ("regel-weg", i),
                                if fragt { t!("Wirklich löschen") } else { t!("Löschen") },
                                if fragt { Art::Riskant } else { Art::Ruhig },
                                cx,
                            )
                            .on_click(cx.listener(move |this, _, window, cx| {
                                if fragt {
                                    this.fokus.focus(window, cx);
                                    this.laeuft = true;
                                    cx.emit(RegelnHolen(Some(RegelTat::Weg(id.clone()))));
                                }
                                this.fragt = (!fragt).then(|| id.clone());
                                cx.notify();
                            })),
                        )
                    })
            })
            .collect();
        karte
            .children(zeilen)
            .when(liste.is_empty(), |d| d.child(satz("regeln-keine", t!("Noch keine Regeln."), SCHRIFT_BODY, s.ink)))
            .when(self.laeuft, |d| d.child(klein("regeln-laeuft", t!("Wird geändert.").into(), s.soft)))
            .children(self.fehler.clone().map(|f| klein("regeln-fehler", f, s.alert)))
            .child(klein("regeln-hinweis", hinweis.into(), s.soft))
    }
}

/// Bitte an den Server: eine neue Kategorie mit dieser Farbe.
pub struct KategorieNeu(pub String, pub i32);

impl EventEmitter<KategorieNeu> for KategorieKarte {}

/// So viele Farben hat Outlook.
const FARBEN: i32 = 25;

pub struct KategorieKarte {
    /// Alle aus Outlook. Ohne Verbindung keine.
    pub liste: Option<Vec<(String, i32)>>,
    name: Entity<InputState>,
    fehler: Option<SharedString>,
    laeuft: bool,
    leeren: bool,
    _abo: Subscription,
}

impl KategorieKarte {
    pub fn neu(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let name = eingabe(t!("Neue Kategorie"), "", t!("Neue Kategorie"), window, cx);
        let abo = cx.subscribe(&name, |this, _, e: &InputEvent, cx| {
            if matches!(e, InputEvent::PressEnter { .. }) {
                this.anlegen(cx);
            }
        });
        Self { liste: None, name, fehler: None, laeuft: false, leeren: false, _abo: abo }
    }

    fn anlegen(&mut self, cx: &mut Context<Self>) {
        let Some(liste) = self.liste.as_ref().filter(|_| !self.laeuft) else { return };
        let name = self.name.read(cx).value().trim().to_string();
        // An einer Mail trennt das Komma mehrere Kategorien.
        self.fehler = if name.is_empty() {
            Some(t!("Schreib erst einen Namen.").into())
        } else if name.contains([',', ';']) {
            Some(t!("Komma und Strichpunkt gehen im Namen nicht.").into())
        } else if name.chars().count() > 100 {
            Some(t!("Der Name ist zu lang.").into())
        } else {
            None
        };
        if self.fehler.is_none() {
            // Die Farbe, die es am seltensten gibt. In Outlook lässt sie sich ändern.
            let farbe = (0..FARBEN).min_by_key(|f| liste.iter().filter(|(_, n)| n == f).count()).unwrap_or(0);
            self.laeuft = true;
            cx.emit(KategorieNeu(name, farbe));
        }
        cx.notify();
    }

    pub fn da(&mut self, name: &str, farbe: i32, erg: Result<(), Fehler>, cx: &mut Context<Self>) {
        self.laeuft = false;
        match erg {
            Ok(()) => {
                self.liste.get_or_insert_default().push((name.into(), farbe));
                (self.fehler, self.leeren) = (None, true);
            }
            Err(f) => self.fehler = Some(f.text().into()),
        }
        cx.notify();
    }
}

impl Render for KategorieKarte {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let s = Stil::von(cx);
        if std::mem::take(&mut self.leeren) {
            self.name.update(cx, |n, cx| n.set_value("", window, cx));
        }
        let karte = karte("kategorien", t!("Kategorien"), cx);
        let Some(liste) = &self.liste else {
            return karte.child(satz("kategorien-leer", t!("Geht, sobald dein Postfach verbunden ist."), SCHRIFT_BODY, s.soft));
        };
        let punkte = liste.iter().enumerate().map(|(i, (n, f))| {
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(div().size(px(10.)).flex_none().rounded(px(3.)).bg(s.kategorie(n, Some(*f))))
                .child(satz(("kategorie", i), n.clone(), SCHRIFT_SECONDARY, s.ink))
        });
        karte
            .when(!liste.is_empty(), |d| d.child(div().flex().flex_wrap().gap(px(ABSTAND_M)).children(punkte)))
            .child(
                div().flex().gap(px(ABSTAND_S)).child(eingabefeld(&self.name, window, cx).bg(s.ground).flex_1().min_w_0()).child(
                    knopf("kategorie-neu", t!("Anlegen"), Art::Ruhig, cx)
                        .on_click(cx.listener(|this, _, _, cx| this.anlegen(cx))),
                ),
            )
            .when(self.laeuft, |d| d.child(satz("kategorie-laeuft", t!("Wird angelegt."), SCHRIFT_SECONDARY, s.soft)))
            .children(self.fehler.clone().map(|f| satz("kategorie-fehler", f, SCHRIFT_SECONDARY, s.alert)))
    }
}
