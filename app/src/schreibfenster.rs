//! Eine Mail schreiben in ihrem eigenen Fenster. So bleiben Liste, Kalender und die Mail, um die es geht, daneben frei.
//!
//! Geschrieben wird hier, gesendet und gesichert drüben im Hauptfenster: Dort liegt die Bedenkzeit, und nur dort
//! weiß die App, was beim Schließen noch zum Server muss.

use crate::{
    Befehl, Bereich, Rechtschreibung, Zurueck, datei, draussen,
    feld::{self, Feld, FeldTun},
    mail::{Bausteine, MailSeite, Tun, Umzug},
    mailfenster,
    stil::*,
    system,
    teile::*,
};
use deskpulse_kern::{gestalt, mail::Postfach};
use gpui_kit::{prelude::*, *};
use std::{cell::RefCell, rc::Rc};

pub struct Schreibfenster {
    seite: Entity<MailSeite>,
    haupt: WeakEntity<MailSeite>,
    hauptfenster: AnyWindowHandle,
    titel: SharedString,
    feld: Option<Feld>,
    feldmenue: Option<Menue<FeldTun>>,
    _abos: Vec<Subscription>,
}

pub fn oeffnen(klein: Postfach, u: Umzug, haupt: &Entity<MailSeite>, window: &Window, cx: &mut App) {
    let (optionen, beiseite) = mailfenster::daneben(u.titel().into(), window, cx);
    let (haupt, hauptfenster) = (haupt.clone(), window.window_handle());
    // Geht das Fenster nicht auf, darf das Geschriebene nicht mit ihm verschwinden.
    let u = Rc::new(RefCell::new(Some(u)));
    let (mit, zurueck, ziel) = (u.clone(), haupt.downgrade(), hauptfenster);
    let auf = gpui_kit::open_window(optionen, cx, move |window, cx| {
        if let Some(hwnd) = system::fenster(window).filter(|_| beiseite) {
            system::beiseite(hwnd);
        }
        cx.new(|cx| Schreibfenster::neu(klein, mit.take(), &haupt, hauptfenster, window, cx))
    });
    cx.spawn(async move |cx| {
        if auf.await.is_err()
            && let Some(u) = u.take()
        {
            let _ = ziel.update(cx, |_, window, cx| zurueck.update(cx, |h, cx| h.doch_hier(u, window, cx)));
        }
    })
    .detach();
}

impl Schreibfenster {
    fn neu(
        klein: Postfach,
        u: Option<Umzug>,
        haupt: &Entity<MailSeite>,
        hauptfenster: AnyWindowHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let seite = cx.new(|cx| MailSeite::neu(klein, None, window, cx));
        if let Some(u) = u {
            seite.update(cx, |s, cx| s.einziehen(u, haupt, hauptfenster, window, cx));
        }
        let drueben = haupt.downgrade();
        let abos = vec![
            cx.observe(&seite, |_, _, cx| cx.notify()),
            cx.observe(haupt, |this, _, cx| {
                // Nicht gleich: Das Hauptfenster ist vielleicht noch in Arbeit.
                let seite = this.seite.clone();
                cx.defer(move |cx| seite.update(cx, |s, cx| s.alte_nachziehen(cx)));
            }),
            // Einen neuen Textbaustein merkt sich das Hauptfenster für alle.
            cx.subscribe(&seite, move |_, _, b: &Bausteine, cx| {
                let (b, drueben) = (b.0.clone(), drueben.clone());
                cx.defer(move |cx| drop(drueben.update(cx, |_, cx| cx.emit(Bausteine(b)))));
            }),
        ];
        let id = window.window_handle().window_id();
        let ich = cx.weak_entity();
        let menue = move |f: Feld, ort: Point<Pixels>, window: &mut Window, cx: &mut App| {
            let stelle = f.getroffen(cx);
            let _ = ich.update(cx, |this, cx| this.feldmenue_auf(f, stelle, ort, window, cx));
        };
        feld::nebenan(id, Some(Rc::new(menue)), cx);
        cx.on_release(move |_, cx| feld::nebenan(id, None, cx)).detach();
        let ich = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            // Angefangenes geht erst ins Hauptfenster. Danach geht dieses von selbst zu.
            ich.update(cx, |this, cx| {
                let leer = this.seite.read(cx).fenstertitel(cx).is_none();
                if !leer {
                    this.seite.update(cx, |s, cx| s.schreiben_beenden(window, cx));
                }
                leer
            })
            .unwrap_or(true)
        });
        Self {
            seite,
            haupt: haupt.downgrade(),
            hauptfenster,
            titel: SharedString::default(),
            feld: None,
            feldmenue: None,
            _abos: abos,
        }
    }

    fn feldmenue_auf(
        &mut self,
        f: Feld,
        stelle: Option<feld::Stelle>,
        ort: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (kopf, punkte) = feld::punkte(&f, stelle.as_ref(), cx);
        self.feld = Some(f);
        self.menue_auf(ort, punkte, window, cx);
        if let Some(m) = &mut self.feldmenue {
            m.kopf = kopf;
        }
    }

    /// Zur nächsten Stelle, an der die Rechtschreibung etwas hat.
    fn naechste_stelle(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(f) = feld::aktives(window, cx).or_else(|| self.seite.read(cx).textfeld()) else { return };
        self.menue_zu(window, cx);
        let Some(s) = feld::naechste(&f, window, cx) else { return };
        // Erst nach dem nächsten Bild steht fest, wo die Stelle liegt.
        cx.on_next_frame(window, move |this, window, cx| {
            let ort = f.platz(&s.ort, cx).unwrap_or_else(|| window.mouse_position());
            this.feldmenue_auf(f, Some(s), ort, window, cx);
        });
    }

    /// Von den Kürzeln gilt hier nur, was zum Schreiben passt. Strg+N beginnt drüben eine weitere Mail.
    fn befehl(&mut self, tun: Tun, window: &mut Window, cx: &mut Context<Self>) {
        match tun {
            Tun::Gelesen(false) => {
                let unterstrichen = Tun::Gestalten(gestalt::Stil::Unterstrichen);
                self.seite.update(cx, |s, cx| s.tun(unterstrichen, window, cx));
            }
            Tun::Neu => {
                let (haupt, fenster) = (self.haupt.clone(), self.hauptfenster);
                cx.defer(move |cx| {
                    let _ = fenster.update(cx, |_, window, cx| {
                        window.dispatch_action(Box::new(Bereich(1)), cx);
                        let _ = haupt.update(cx, |h, cx| h.kuerzel(Tun::Neu, window, cx));
                        if !draussen::gesperrt() {
                            window.activate_window();
                        }
                    });
                });
            }
            _ => {}
        }
    }
}

impl MitMenue<FeldTun> for Schreibfenster {
    fn menue(&mut self) -> &mut Option<Menue<FeldTun>> {
        &mut self.feldmenue
    }
    fn menue_tun(&mut self, tun: FeldTun, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(f) = self.feld.take() {
            window.defer(cx, move |window, cx| feld::tun(&f, tun, window, cx));
        }
    }
}

impl Render for Schreibfenster {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        datei::schaerfe(window.scale_factor());
        // Was unter der Maus liegt, soll auch hier aufleuchten.
        let maus = window.is_window_hovered() || draussen::gesperrt();
        if Stil::von(cx).maus != maus {
            cx.global_mut::<Stil>().maus = maus;
        }
        let s = Stil::von(cx);
        if let Some(t) = self.seite.read(cx).fenstertitel(cx).filter(|t| *t != self.titel) {
            window.set_window_title(&t);
            self.titel = t;
        }
        div()
            .size_full()
            .relative()
            .bg(s.ground)
            .text_color(s.ink)
            .schrift(SCHRIFT_BODY)
            .on_action(cx.listener(|this, Befehl(tun): &Befehl, window, cx| this.befehl(*tun, window, cx)))
            .on_action(cx.listener(|this, _: &Rechtschreibung, window, cx| this.naechste_stelle(window, cx)))
            .on_action(cx.listener(|this, _: &Zurueck, window, cx| {
                if !this.menue_zu(window, cx) {
                    this.seite.update(cx, |s, cx| s.schliessen(window, cx));
                }
            }))
            .on_key_down(cx.listener(|this, e: &KeyDownEvent, window, cx| {
                if e.keystroke.modifiers.control && e.keystroke.key == "w" {
                    this.seite.update(cx, |s, cx| s.schreiben_beenden(window, cx));
                    cx.stop_propagation();
                }
            }))
            .child(self.seite.clone())
            .children(self.menue_zeichnen(cx))
    }
}
