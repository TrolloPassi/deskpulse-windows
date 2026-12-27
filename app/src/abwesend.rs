//! Die automatische Antwort, solange man weg ist.

use crate::stil::px;
use crate::{einstellungen::textfeld, feld, stil::*, teile::*};
use deskpulse_kern::{
    datum::{Datum, uhr, uhr_lesen},
    demo, html,
};
use deskpulse_kern::{t, tf};
use deskpulse_konto::{
    Abwesend, Aussen, Fehler,
    zeit::{self, Zeit},
};
use gpui_kit::{
    base::input::{InputAccessibility, InputEvent, InputState, TextareaState},
    prelude::*,
    *,
};

/// So soll es auf dem Server stehen.
pub struct AntwortSetzen(pub Abwesend);

impl EventEmitter<AntwortSetzen> for AbwesendKarte {}

#[derive(Clone, Copy, PartialEq)]
enum Wann {
    Aus,
    An,
    Zeitraum,
}

enum Stand {
    /// Noch nichts vom Server gehört.
    Leer,
    Da,
    Speichert,
    Gespeichert,
}

pub struct AbwesendKarte {
    /// Mit einem Server, auch einem erfundenen. Dann gilt die Uhr von diesem PC.
    echt: bool,
    /// Wie es auf dem Server steht.
    da: Abwesend,
    stand: Stand,
    fehler: Option<String>,
    wann: Wann,
    wer: Aussen,
    /// Tag und Uhrzeit, erst Beginn, dann Ende.
    zeiten: [Entity<InputState>; 4],
    innen: Entity<TextareaState>,
    aussen: Entity<TextareaState>,
    /// Jemand hat etwas geändert, das noch nicht gespeichert ist.
    offen: bool,
    /// Der Fehler kam beim Nachsehen, nicht beim Speichern.
    ladefehler: bool,
    /// Kam an, als gerade kein Fenster zur Hand war. Die Felder füllt das nächste Bild.
    fuellen: bool,
    _abos: Vec<Subscription>,
}

/// Der Text im Feld, wieder als HTML. Unverändert bleibt er genau so, wie ihn vielleicht Outlook gestaltet hat.
fn als_html(feld: &str, vorher: &str) -> String {
    if feld.trim() == html::als_text(vorher).trim() { vorher.into() } else { html::aus_text(feld.trim()) }
}

fn zeitpunkt(tag: &str, um: &str, heute: Datum, was: &str) -> Result<Zeit, String> {
    let tag = Datum::lesen(tag, heute).ok_or(tf!("Das Datum beim {was} passt nicht. Schreib es so: 24.12.2026."; was))?;
    let um = uhr_lesen(um).ok_or(tf!("Die Uhrzeit beim {was} passt nicht. Schreib sie so: 14:30."; was))?;
    Ok(Zeit::neu(tag, 0).plus(um.into()))
}

/// Ende nach Beginn, und das Ende noch nicht vorbei.
fn spanne(t: [&str; 4], jetzt: Zeit) -> Result<(Zeit, Zeit), String> {
    let von = zeitpunkt(t[0], t[1], jetzt.tag, t!("Beginn"))?;
    let bis = zeitpunkt(t[2], t[3], von.tag, t!("Ende"))?;
    match () {
        () if bis <= von => Err(t!("Das Ende liegt vor dem Beginn.").into()),
        () if bis <= jetzt => Err(t!("Das Ende ist schon vorbei.").into()),
        () => Ok((von, bis)),
    }
}

impl AbwesendKarte {
    pub fn neu(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let zeiten = [
            eingabe(t!("Abwesend ab, Datum"), "", "24.12.2026", window, cx),
            eingabe(t!("Abwesend ab, Uhrzeit"), "", "14:00", window, cx),
            eingabe(t!("Abwesend bis, Datum"), "", "4.1.2027", window, cx),
            eingabe(t!("Abwesend bis, Uhrzeit"), "", "8:00", window, cx),
        ];
        let mut text = |name: &'static str, platzhalter: &'static str| {
            cx.new(|cx| {
                let mut t = TextareaState::new(window, cx).placeholder(platzhalter);
                t.set_accessibility(InputAccessibility::new(Some(Role::MultilineTextInput)).with_label(Some(name.into())));
                feld::mit_menue(&mut t, cx);
                t
            })
        };
        let innen = text(t!("Antwort an Kollegen"), t!("Ich bin bis 4. Januar weg. In dringenden Fällen hilft …"));
        let aussen = text(t!("Antwort an andere"), t!("Ich bin gerade nicht da und melde mich danach."));
        for t in [&innen, &aussen] {
            feld::pruefen(t, cx);
        }
        let getippt = |this: &mut Self, e: &InputEvent, cx: &mut Context<Self>| {
            // Was die App selbst einträgt, ist keine Änderung.
            if matches!(e, InputEvent::Change) && !this.fuellen {
                this.angefasst(cx);
            }
        };
        let mut abos: Vec<_> = zeiten.iter().map(|z| cx.subscribe(z, move |this, _, e, cx| getippt(this, e, cx))).collect();
        abos.extend([&innen, &aussen].map(|t| cx.subscribe(t, move |this, _, e, cx| getippt(this, e, cx))));
        Self {
            echt: false,
            da: Abwesend::default(),
            // In der Demo ist alles schon da.
            stand: Stand::Da,
            fehler: None,
            wann: Wann::Aus,
            wer: Aussen::Niemand,
            zeiten,
            innen,
            aussen,
            offen: false,
            ladefehler: false,
            fuellen: true,
            _abos: abos,
        }
    }

    pub fn mit_server(&mut self) {
        (self.echt, self.stand) = (true, Stand::Leer);
    }

    /// Ob etwas geändert und noch nicht gespeichert ist.
    pub fn offen(&self) -> bool {
        self.offen || matches!(self.stand, Stand::Speichert)
    }

    pub fn vor_dem_schliessen(&mut self, cx: &mut Context<Self>) {
        let t =
            t!("Die automatische Antwort ist noch nicht gespeichert. Schließt du DeskPulse noch einmal, ist die Änderung weg.");
        self.fehler = Some(t.into());
        cx.notify();
    }

    fn jetzt(&self) -> Zeit {
        if self.echt { zeit::jetzt(zeit::windows_zone) } else { Zeit::neu(demo::HEUTE, demo::JETZT) }
    }

    fn angefasst(&mut self, cx: &mut Context<Self>) {
        self.offen = true;
        (self.fehler, self.ladefehler) = (None, false);
        if matches!(self.stand, Stand::Gespeichert) {
            self.stand = Stand::Da;
        }
        cx.notify();
    }

    /// Antwort vom Server. Was jemand gerade tippt, überschreibt sie nie.
    pub fn da(&mut self, erg: Result<Abwesend, Fehler>, geaendert: bool, cx: &mut Context<Self>) {
        // Die Mails können sie auch ausschalten. Nur auf das eigene Speichern wartet die Karte.
        let eigene = geaendert && matches!(self.stand, Stand::Speichert);
        match erg {
            Ok(a) if eigene => {
                (self.da, self.fehler) = (a, None);
                // Wer inzwischen weitergetippt hat, muss noch einmal speichern.
                self.stand = if self.offen { Stand::Da } else { Stand::Gespeichert };
                self.fuellen = !self.offen;
            }
            Err(f) if eigene => (self.fehler, self.stand, self.offen) = (Some(f.text()), Stand::Da, true),
            // Die Antwort auf das Speichern kommt gleich noch.
            _ if matches!(self.stand, Stand::Speichert) => {}
            Ok(a) => {
                if std::mem::take(&mut self.ladefehler) {
                    self.fehler = None;
                }
                let anders = a != self.da || matches!(self.stand, Stand::Leer);
                if anders {
                    self.da = a;
                    self.stand = Stand::Da;
                    self.fuellen = !self.offen;
                }
            }
            Err(f) if self.fehler.is_none() => (self.fehler, self.ladefehler) = (Some(f.text()), true),
            Err(_) => {}
        }
        cx.notify();
    }

    fn felder_fuellen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.wann = match (self.da.gilt(self.jetzt()), self.da.zeit) {
            (false, _) => Wann::Aus,
            (true, None) => Wann::An,
            (true, Some(_)) => Wann::Zeitraum,
        };
        self.wer = self.da.wer;
        let jetzt = self.jetzt();
        let (von, bis) =
            self.da.zeit.filter(|_| self.wann == Wann::Zeitraum).unwrap_or((jetzt, Zeit::neu(jetzt.tag + 7, 8 * 60)));
        let werte = [von.tag.to_string(), uhr(von.minute), bis.tag.to_string(), uhr(bis.minute)];
        for (feld, wert) in self.zeiten.iter().zip(werte) {
            feld.update(cx, |e, cx| e.set_value(wert, window, cx));
        }
        for (feld, text) in [(&self.innen, &self.da.innen), (&self.aussen, &self.da.aussen)] {
            let text = html::als_text(text);
            feld.update(cx, |e, cx| e.set_value(text, window, cx));
        }
        // Die Felder melden ihre Änderung erst nach diesem Durchgang.
        let ich = cx.entity().downgrade();
        window.defer(cx, move |_, cx| {
            let _ = ich.update(cx, |this, _| this.fuellen = false);
        });
    }

    fn speichern(&mut self, cx: &mut Context<Self>) {
        match self.lesen(cx) {
            Ok(a) => {
                (self.fehler, self.ladefehler, self.offen) = (None, false, false);
                self.stand = Stand::Speichert;
                cx.emit(AntwortSetzen(a));
            }
            Err(f) => self.fehler = Some(f),
        }
        cx.notify();
    }

    fn lesen(&self, cx: &App) -> Result<Abwesend, String> {
        let (innen, aussen) = (self.innen.read(cx).value().to_string(), self.aussen.read(cx).value().to_string());
        let zeit = if self.wann == Wann::Zeitraum {
            let t = self.zeiten.each_ref().map(|z| z.read(cx).value().to_string());
            Some(spanne(t.each_ref().map(|t| t.as_str()), self.jetzt())?)
        } else {
            None
        };
        if self.wann != Wann::Aus && innen.trim().is_empty() {
            return Err(t!("Schreib noch, was deine Kollegen lesen sollen.").into());
        }
        if self.wann != Wann::Aus && self.wer != Aussen::Niemand && aussen.trim().is_empty() {
            return Err(t!("Schreib noch, was andere lesen sollen.").into());
        }
        Ok(Abwesend {
            an: self.wann != Wann::Aus,
            zeit,
            innen: als_html(&innen, &self.da.innen),
            aussen: als_html(&aussen, &self.da.aussen),
            wer: self.wer,
        })
    }

    fn reihe<W: Copy + PartialEq + 'static>(
        &self,
        id: &'static str,
        name: &'static str,
        jetzt: W,
        werte: &[(W, &'static str)],
        setzen: fn(&mut Self, W),
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        div().id(id).role(Role::RadioGroup).aria_label(name).flex().flex_wrap().gap(px(ABSTAND_S)).children(
            werte.iter().enumerate().map(|(i, &(w, text))| {
                let an = w == jetzt;
                knopf((id, i), text, if an { Art::Gewaehlt } else { Art::Ruhig }, cx)
                    .role(Role::RadioButton)
                    .aria_toggled(if an { Toggled::True } else { Toggled::False })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        setzen(this, w);
                        this.angefasst(cx);
                    }))
            }),
        )
    }
}

impl Render for AbwesendKarte {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.fuellen {
            self.felder_fuellen(window, cx);
        }
        let s = Stil::von(cx);
        let an = self.wann != Wann::Aus;
        let karte = karte("abwesenheit", t!("Automatische Antwort"), cx);
        if matches!(self.stand, Stand::Leer) {
            let text = self.fehler.clone().unwrap_or(t!("Geht, sobald dein Postfach verbunden ist.").into());
            return karte.child(satz("abwesend-leer", text, SCHRIFT_BODY, s.soft));
        }
        let zeile = |name: &'static str, i: usize, cx: &App| {
            div()
                .flex()
                .items_center()
                .gap(px(ABSTAND_S))
                .child(div().w(px(40.)).flex_none().schrift(SCHRIFT_SECONDARY).text_color(s.soft).child(name))
                .child(eingabefeld(&self.zeiten[i], window, cx).bg(s.ground).flex_1().min_w_0())
                .child(eingabefeld(&self.zeiten[i + 1], window, cx).bg(s.ground).w(px(88.)).flex_none())
        };
        let text = |name: &'static str, t: &Entity<TextareaState>, cx: &App| {
            let aktiv = t.focus_handle(cx).is_focused(window);
            div()
                .flex()
                .flex_col()
                .gap(px(ABSTAND_S))
                .child(div().schrift(SCHRIFT_SECONDARY).text_color(s.soft).child(name))
                .child(textfeld(t, 110., aktiv, s))
        };
        let speichert = matches!(self.stand, Stand::Speichert);
        karte
            .child(self.reihe(
                "abwesend-wann",
                t!("Automatische Antwort"),
                self.wann,
                &[(Wann::Aus, t!("Aus")), (Wann::An, t!("An")), (Wann::Zeitraum, t!("Zeitraum"))],
                |k, w| k.wann = w,
                cx,
            ))
            .when(self.wann == Wann::Zeitraum, |d| d.child(zeile(t!("Von"), 0, cx)).child(zeile(t!("Bis"), 2, cx)))
            .when(an, |d| {
                d.child(text(t!("Das lesen Kollegen"), &self.innen, cx))
                    .child(div().schrift(SCHRIFT_SECONDARY).text_color(s.soft).child(t!("Antwort auch nach außerhalb")))
                    .child(self.reihe(
                        "abwesend-wer",
                        t!("Antwort auch nach außerhalb"),
                        self.wer,
                        &[(Aussen::Niemand, t!("Nein")), (Aussen::Bekannte, t!("Meine Kontakte")), (Aussen::Alle, t!("Alle"))],
                        |k, w| k.wer = w,
                        cx,
                    ))
                    .when(self.wer != Aussen::Niemand, |d| d.child(text(t!("Das lesen andere"), &self.aussen, cx)))
            })
            .children(self.fehler.clone().map(|f| satz("abwesend-fehler", f, SCHRIFT_SECONDARY, s.alert)))
            .when(speichert, |d| d.child(satz("abwesend-laeuft", t!("Wird gespeichert."), SCHRIFT_SECONDARY, s.soft)))
            .when(matches!(self.stand, Stand::Gespeichert), |d| {
                let t = if self.da.an {
                    t!("Gespeichert, die Antwort ist eingestellt.")
                } else {
                    t!("Gespeichert, es geht keine Antwort hinaus.")
                };
                d.child(satz("abwesend-gespeichert", t, SCHRIFT_SECONDARY, s.good))
            })
            .when(self.offen && !speichert, |d| {
                d.child(
                    div().flex().child(
                        knopf("abwesend-speichern", t!("Speichern"), Art::Voll, cx)
                            .on_click(cx.listener(|this, _, _, cx| this.speichern(cx))),
                    ),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    // Einzeln, sonst käme das `test` von GPUI mit.
    use super::{Datum, Zeit, als_html, html, spanne};

    #[test]
    fn zeitraum() {
        let jetzt = Zeit::neu(Datum::neu(2026, 12, 24).unwrap(), 600);
        assert!(spanne(["24.12.", "9", "4.1.27", "8:00"], jetzt).is_ok());
        for (t, f) in [
            (["24.12.", "14", "24.12.", "14"], "vor dem"),
            (["1.12.", "9", "24.12.", "10"], "vorbei"),
            (["x", "9", "24.12.", "10"], "Datum beim Beginn"),
            (["1.12.", "9", "24.12.", "25"], "Uhrzeit beim Ende"),
        ] {
            assert!(spanne(t, jetzt).unwrap_err().contains(f), "{t:?}");
        }
    }

    #[test]
    fn text_bleibt_was_er_war() {
        let outlook = "<html><body><p><b>Weg</b> bis Montag</p></body></html>";
        assert_eq!(als_html(&html::als_text(outlook), outlook), outlook);
        let t = "Hallo,\n\nich bin <weg>.\nGruß";
        assert_eq!(html::als_text(&als_html(t, outlook)), t);
        assert_eq!(als_html("", ""), "");
    }
}
