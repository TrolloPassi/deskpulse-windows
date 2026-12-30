//! Eine Mail in ihrem eigenen Fenster. So bleibt sie neben der Antwort oder dem Kalender stehen.
//!
//! Das Fenster zeigt nur. Antworten, Drucken und Anhänge erledigt das Hauptfenster, dort liegt auch die Verbindung.

use crate::{
    Befehl, Zurueck, datei, draussen,
    mail::{BILDER_AUS, MailSeite, Tun, bild},
    nutzer, protokoll,
    stil::{px, *},
    system,
    teile::*,
    web::{Browser, Meldung, Seite},
};
use deskpulse_kern::{
    farbe::Farbe,
    html::{self, Blatt},
    mail::{Antwort, Inhalt, Mail},
    schutz,
};
use deskpulse_kern::{t, tf};
use futures::{StreamExt as _, channel::mpsc};
use gpui_kit::{
    base::{
        Button, Theme,
        text::{TextView, TextViewStyle},
    },
    prelude::*,
    *,
};
use windows::Win32::Foundation::RECT;

struct Web {
    browser: Browser,
    zeigt: Blatt,
    laedt: bool,
    _hoeren: Task<()>,
}

pub struct Mailfenster {
    mail: Mail,
    /// Aus dem Junk-Ordner: nur Text, nichts lässt sich öffnen.
    junk: bool,
    eigene: Vec<String>,
    bilder: bool,
    /// Kein WebView2 oder nicht gewünscht.
    nur_text: bool,
    web: Option<Web>,
    link: Option<String>,
    /// Was das Hauptfenster zu einem Anhang sagt.
    hinweis: Option<SharedString>,
    fragt: bool,
    haupt: WeakEntity<MailSeite>,
    hauptfenster: AnyWindowHandle,
    fokus: FocusHandle,
    _hoeren: Option<Subscription>,
}

/// Öffnet die Mail neben dem Hauptfenster, etwas versetzt.
pub fn oeffnen(mail: Mail, junk: bool, eigene: Vec<String>, haupt: &Entity<MailSeite>, window: &Window, cx: &mut App) {
    // Der virtuelle Nutzer soll niemandem Fenster auf den Schirm stellen.
    if nutzer::laeuft() {
        return;
    }
    let (optionen, beiseite) = daneben(mail.betreff.clone().into(), window, cx);
    let (haupt, hauptfenster) = (haupt.clone(), window.window_handle());
    gpui_kit::open_window(optionen, cx, move |window, cx| {
        if let Some(hwnd) = system::fenster(window).filter(|_| beiseite) {
            system::beiseite(hwnd);
        }
        cx.new(|cx| {
            let fokus = cx.focus_handle();
            fokus.focus(window, cx);
            let _hoeren = Some(cx.observe(&haupt, |this: &mut Mailfenster, haupt, cx| this.nachziehen(&haupt, cx)));
            Mailfenster {
                mail,
                junk,
                eigene,
                bilder: false,
                nur_text: junk,
                web: None,
                link: None,
                hinweis: None,
                fragt: false,
                haupt: haupt.downgrade(),
                hauptfenster,
                fokus,
                _hoeren,
            }
        })
    })
    .detach();
}

/// Etwas versetzt neben dem Hauptfenster. Dahinter, ob ein Testfenster vom Schirm muss.
pub fn daneben(titel: SharedString, window: &Window, cx: &App) -> (WindowOptions, bool) {
    let test = draussen::gesperrt();
    let (breite, hoehe) = (gpui_kit::px(820.), gpui_kit::px(760.));
    let mut ort = window.bounds().origin + point(gpui_kit::px(60.), gpui_kit::px(60.));
    // Ganz auf dem Schirm, auch wenn das Hauptfenster am Rand steht.
    if let Some(b) = window.display(cx).map(|d| d.visible_bounds()) {
        ort.x = ort.x.min(b.right() - breite).max(b.left());
        ort.y = ort.y.min(b.bottom() - hoehe).max(b.top());
    }
    // Den einzigen Bildschirm braucht der Mensch am PC selbst.
    let beiseite = test && cx.displays().len() < 2;
    let optionen = WindowOptions {
        // Ein Testfenster nimmt niemandem die Tastatur weg.
        focus: !test,
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(ort, size(breite, hoehe)))),
        display_id: window.display(cx).map(|d| d.id()),
        titlebar: Some(TitlebarOptions { title: Some(titel), ..Default::default() }),
        window_min_size: Some(size(gpui_kit::px(420.), gpui_kit::px(320.))),
        ..Default::default()
    };
    (optionen, beiseite)
}

impl Mailfenster {
    /// Beim Doppelklick war der Text vielleicht noch unterwegs.
    fn nachziehen(&mut self, haupt: &Entity<MailSeite>, cx: &mut Context<Self>) {
        let haupt = haupt.read(cx);
        let sagt = haupt.sagt().filter(|_| self.fragt);
        let fehlt = matches!(self.mail.inhalt, Inhalt::Fehlt);
        let da = haupt.mail_mit(&self.mail.id).filter(|m| fehlt && !matches!(m.inhalt, Inhalt::Fehlt)).cloned();
        if sagt.is_none() && da.is_none() {
            return;
        }
        if let Some(t) = sagt {
            (self.hinweis, self.fragt) = (Some(t), false);
        }
        if let Some(m) = da {
            self.mail = m;
        }
        cx.notify();
    }

    /// Das macht das Hauptfenster, es kommt dafür nach vorn.
    fn drueben(&self, tun: Tun, cx: &mut Context<Self>) {
        let (haupt, id, fenster) = (self.haupt.clone(), self.mail.id.clone(), self.hauptfenster);
        cx.defer(move |cx| {
            let _ = fenster.update(cx, |_, window, cx| {
                window.dispatch_action(Box::new(crate::Bereich(1)), cx);
                let _ = haupt.update(cx, |h, cx| h.aus_fenster(&id, tun, window, cx));
                if !draussen::gesperrt() {
                    window.activate_window();
                }
            });
        });
    }

    fn zu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Erst das WebView2, dann das Fenster, in dem es liegt.
        self.web = None;
        window.defer(cx, |window, _| window.remove_window());
    }

    fn blatt(&self, s: Stil) -> Option<Blatt> {
        if self.nur_text || s.kontrast || !matches!(self.mail.inhalt, Inhalt::Html(_)) {
            return None;
        }
        let dunkel = s.ground.l < 0.5;
        let f = |hell: u32, x: Hsla| if dunkel { in_farbe(x) } else { Farbe::hex(hell) };
        Some(Blatt {
            dunkel,
            grund: f(0xFFFFFF, s.ground),
            schrift: f(0x10162E, s.ink),
            link: f(0x2337A6, s.hero_line),
            bilder: self.bilder,
        })
    }

    fn web_laden(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(blatt) = self.blatt(Stil::von(cx)) else { return self.web = None };
        if self.web.as_ref().is_some_and(|w| w.zeigt == blatt) {
            return;
        }
        let Inhalt::Html(quelle) = &self.mail.inhalt else { return };
        let seite = Seite {
            html: html::seite(quelle, &blatt),
            grund: blatt.grund,
            eigenes_dunkel: blatt.dunkel && html::eigenes_dunkel(quelle),
            bilder: blatt.bilder,
            breite: html::breite(quelle),
        };
        if let Some(w) = &mut self.web {
            (w.zeigt, w.laedt) = (blatt, true);
            if w.browser.laden(seite).is_err() {
                (self.web, self.nur_text) = (None, true);
            }
            return cx.notify();
        }
        let Some(hwnd) = system::fenster(window) else { return };
        let (sender, mut empfang) = mpsc::unbounded();
        let hoeren = cx.spawn_in(window, async move |this, cx| {
            while let Some(m) = empfang.next().await {
                let _ = this.update_in(cx, |this, window, cx| this.gemeldet(m, window, cx));
            }
        });
        self.web = Some(Web { browser: Browser::neu(hwnd, seite, sender), zeigt: blatt, laedt: true, _hoeren: hoeren });
        cx.notify();
    }

    fn gemeldet(&mut self, m: Meldung, window: &mut Window, cx: &mut Context<Self>) {
        match m {
            Meldung::Fertig => {
                if let Some(w) = &mut self.web {
                    w.laedt = false;
                }
            }
            Meldung::Fehler(_) | Meldung::Weg => {
                protokoll::notiz("Mails", "WebView2 im eigenen Fenster ausgefallen");
                (self.web, self.nur_text) = (None, true);
            }
            Meldung::Hinaus { vor: true } => window.focus_next(cx),
            Meldung::Hinaus { vor: false } => window.focus_prev(cx),
            Meldung::Taste(taste) => {
                self.fokus.focus(window, cx);
                window.defer(cx, move |window, cx| {
                    if let Ok(k) = Keystroke::parse(taste) {
                        window.dispatch_keystroke(k, cx);
                    }
                });
            }
            Meldung::Zurueck => self.zurueck(window, cx),
            Meldung::Link(ziel) => self.link_geklickt(ziel, cx),
            Meldung::Bereich(_) | Meldung::Pdf(_) | Meldung::Gedruckt(_) => {}
        }
        cx.notify();
    }

    /// Esc schließt erst die Frage zum Link, dann das Fenster.
    fn zurueck(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.link.take().is_none() {
            self.zu(window, cx);
        }
        cx.notify();
    }

    fn link_geklickt(&mut self, ziel: String, cx: &mut Context<Self>) {
        self.hinweis = None;
        if self.junk {
            self.hinweis = Some(t!("Links aus dem Junk-Ordner bleiben zu.").into());
        } else if html::mailto(&ziel).is_some() {
            let haupt = self.haupt.clone();
            let _ = self.hauptfenster.update(cx, |_, window, cx| {
                window.dispatch_action(Box::new(crate::Bereich(1)), cx);
                haupt.update(cx, |h, cx| h.link_geklickt(ziel, window, cx))
            });
        } else if deskpulse_kern::text::host(&ziel).is_some() {
            self.link = Some(ziel);
        } else {
            self.hinweis = Some(t!("Dieser Link führt nicht ins Netz und bleibt zu.").into());
        }
        cx.notify();
    }

    fn linkzeile(&self, ziel: &str, s: Stil, cx: &mut Context<Self>) -> Div {
        let host = deskpulse_kern::text::host(ziel).unwrap_or_default();
        let quelle = if let Inhalt::Html(h) = &self.mail.inhalt { Some(h.as_str()) } else { None };
        let (auf, kopie) = (ziel.to_string(), ziel.to_string());
        let weg = |this: &mut Self, cx: &mut Context<Self>| {
            this.link = None;
            cx.notify();
        };
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(ABSTAND_S))
            .p(px(ABSTAND_M))
            .rounded(px(ECKE_FIELD))
            .bg(s.ground)
            .when(s.kontrast, |d| d.border_1().border_color(s.ink))
            .child(
                div()
                    .flex_1()
                    .min_w(px(300.))
                    .child(satz("link-host", tf!("Der Link führt zu {host}"; host), SCHRIFT_HEADLINE, s.ink))
                    .child(satz("link-ziel", ziel.to_string(), SCHRIFT_SMALL, s.soft).truncate())
                    .children(
                        schutz::link(ziel, quelle).map(|w| satz("link-warnung", tf!("Vorsicht: {w}"; w), SCHRIFT_BODY, s.alert)),
                    ),
            )
            .child(knopf("link-zu", t!("Schließen"), Art::Ruhig, cx).on_click(cx.listener(move |this, _, _, cx| weg(this, cx))))
            .child(knopf("link-kopieren", t!("Kopieren"), Art::Ruhig, cx).on_click(cx.listener(move |this, _, _, cx| {
                draussen::kopieren(kopie.clone(), cx);
                weg(this, cx);
            })))
            .child(knopf("link-auf", t!("Öffnen"), Art::Ruhig, cx).on_click(cx.listener(move |this, _, _, cx| {
                draussen::im_browser(&auf, cx);
                weg(this, cx);
            })))
    }

    fn kopf(&self, s: Stil, cx: &mut Context<Self>) -> Div {
        let m = &self.mail;
        let von = if m.adresse.is_empty() { m.von.clone() } else { format!("{} <{}>", m.von, m.adresse) };
        let leute = |id: &'static str, vorne: &str, l: &[deskpulse_kern::mail::Wer]| {
            let namen = l.iter().map(|w| if w.name.is_empty() { &w.adresse } else { &w.name }.as_str()).collect::<Vec<_>>();
            (!l.is_empty()).then(|| satz(id, format!("{vorne} {}", namen.join(", ")), SCHRIFT_SECONDARY, s.soft).truncate())
        };
        let warnung = [
            m.gefaelscht.then(|| {
                t!("Die Prüfung im Mailserver ist fehlgeschlagen. Vielleicht kommt die Mail von jemand anderem.").to_string()
            }),
            schutz::absender(&m.von, &m.adresse, &schutz::mit_kollege(self.eigene.clone(), &m.adresse, m.innen)),
        ];
        let gesperrt = !self.bilder && self.blatt(s).is_some() && matches!(&m.inhalt, Inhalt::Html(h) if html::bilder_im_netz(h));
        let tu = |id, z, name, taste, tun: Tun, cx: &mut Context<Self>| {
            band_knopf(id, z, name, taste, true, cx)
                .bg(s.hauch(0.16))
                .drueber(s, move |b| b.bg(s.hauch(0.24)))
                .on_click(cx.listener(move |this, _, _, cx| this.drueben(tun, cx)))
        };
        div()
            .flex()
            .flex_col()
            .flex_none()
            .gap(px(ABSTAND_S))
            .m(px(ABSTAND_M))
            .px(px(ABSTAND_L))
            .py(px(ABSTAND_M))
            .rounded(px(ECKE_ROW))
            .bg(s.surface)
            .when(s.kontrast, |d| d.border_1().border_color(s.ink))
            .child(ueberschrift("betreff", m.betreff.clone(), SCHRIFT_SECTION, 1))
            .child(
                div()
                    .flex()
                    .gap(px(ABSTAND_M))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(satz("absender", von, SCHRIFT_HEADLINE, s.ink).truncate())
                            .children(leute("an", t!("An"), &m.an))
                            .children(leute("cc", t!("Cc"), &m.cc)),
                    )
                    .child(satz("wann", format!("{}, {}", m.tag, m.uhr), SCHRIFT_SECONDARY, s.soft).flex_none()),
            )
            .children(
                warnung
                    .into_iter()
                    .flatten()
                    .enumerate()
                    .map(|(i, w)| satz(("warnung", i), tf!("Vorsicht: {w}"; w), SCHRIFT_BODY, s.alert)),
            )
            .when(!m.anhaenge.is_empty(), |d| {
                d.child(div().flex().flex_wrap().gap(px(ABSTAND_S)).children(m.anhaenge.iter().enumerate().map(|(i, a)| {
                    let anhang = a.clone();
                    Button::new(("anhang", i))
                        .accessibility_label(tf!("Anhang {}, {}, öffnen", a.name, a.groesse()))
                        .flex()
                        .items_center()
                        .gap(px(ABSTAND_S))
                        .max_w(px(260.))
                        .h(px(32.))
                        .px(px(10.))
                        .rounded(px(ECKE_FIELD))
                        .bg(s.ground)
                        .when(s.kontrast, |d| d.border_1().border_color(s.ink))
                        .drueber(s, move |b| b.bg(s.hauch(0.16)))
                        .focus_visible(move |b| ring(b, s.surface, s.accent))
                        .child(match datei::bild(&a.name) {
                            Some(b) => b.into_any_element(),
                            None => kleinzeichen(zeichen::ANHANG, 16.).into_any_element(),
                        })
                        .child(div().min_w_0().truncate().schrift(SCHRIFT_SECONDARY).text_color(s.ink).child(a.name.clone()))
                        .child(div().flex_none().schrift(SCHRIFT_SMALL).text_color(s.soft).child(a.groesse()))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            (this.hinweis, this.fragt) = (None, true);
                            let (haupt, a) = (this.haupt.clone(), anhang.clone());
                            cx.defer(move |cx| {
                                let _ = haupt.update(cx, |h, cx| h.anhang_zeigen(a, cx));
                            });
                            cx.notify();
                        }))
                })))
            })
            .children(self.hinweis.clone().map(|h| satz("hinweis", h, SCHRIFT_SECONDARY, s.ink)))
            .children(self.link.as_ref().map(|l| self.linkzeile(l, s, cx)))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(ABSTAND_XS))
                    .child(tu("antworten", zeichen::ANTWORT, t!("Antworten"), t!("Strg+R"), Tun::Antwort(Antwort::Absender), cx))
                    .child(tu(
                        "allen",
                        zeichen::ALLE,
                        t!("Allen antworten"),
                        t!("Strg+Umschalt+R"),
                        Tun::Antwort(Antwort::Alle),
                        cx,
                    ))
                    .child(tu("weiter", zeichen::WEITER, t!("Weiterleiten"), t!("Strg+F"), Tun::Antwort(Antwort::Weiter), cx))
                    .child(tu("drucken", zeichen::DRUCKEN, t!("Drucken"), t!("Strg+P"), Tun::Drucken, cx)),
            )
            .when(gesperrt, |d| {
                d.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(ABSTAND_M))
                        .child(satz("gesperrt", t!(BILDER_AUS), SCHRIFT_SMALL, s.soft).flex_1().min_w_0())
                        .child(knopf("bilder", t!("Bilder laden"), Art::Ruhig, cx).h(px(30.)).px(px(14.)).on_click(cx.listener(
                            |this, _, _, cx| {
                                this.bilder = true;
                                cx.notify();
                            },
                        ))),
                )
            })
    }

    fn text(&self, cx: &mut Context<Self>) -> AnyElement {
        let quelle = match &self.mail.inhalt {
            Inhalt::Text(t) => html::aus_text(t),
            Inhalt::Html(h) => html::vereinfachen(h),
            Inhalt::Fehlt => html::aus_text(t!("Mail wird geladen.")),
            Inhalt::Fehler(f) => html::aus_text(f),
        };
        let hier = cx.entity().downgrade();
        let sicht = TextView::html("mail", quelle)
            .style(TextViewStyle::from_theme(&Theme::global(cx)))
            .selectable(true)
            .scrollable(true)
            .on_link_click(move |ziel, klick, _, cx| {
                let rechts = matches!(klick, ClickEvent::Mouse(k) if k.up.button == MouseButton::Right);
                if !rechts {
                    let _ = hier.update(cx, |this, cx| this.link_geklickt(ziel.to_string(), cx));
                }
            })
            .image_source(|adresse| bild(adresse));
        div().flex_1().min_h_0().w_full().px(px(ABSTAND_M + ABSTAND_L)).child(sicht).into_any_element()
    }
}

impl Render for Mailfenster {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let s = Stil::von(cx);
        datei::schaerfe(window.scale_factor());
        let blatt = self.blatt(s);
        if blatt != self.web.as_ref().map(|w| w.zeigt) {
            cx.defer_in(window, |this, window, cx| this.web_laden(window, cx));
        }
        let flaeche = match (&self.web, blatt) {
            (Some(w), Some(_)) => webflaeche(w.browser.clone(), !w.laedt),
            (None, Some(_)) => div().flex_1().into_any_element(),
            _ => self.text(cx),
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(s.ground)
            .text_color(s.ink)
            .schrift(SCHRIFT_BODY)
            .track_focus(&self.fokus)
            .on_action(cx.listener(|this, Befehl(tun): &Befehl, _, cx| {
                if matches!(tun, Tun::Antwort(_) | Tun::Drucken) {
                    this.drueben(*tun, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &Zurueck, window, cx| this.zurueck(window, cx)))
            .on_key_down(cx.listener(|this, e: &KeyDownEvent, window, cx| {
                if e.keystroke.key == "escape" || e.keystroke.modifiers.control && e.keystroke.key == "w" {
                    this.zurueck(window, cx);
                    cx.stop_propagation();
                }
            }))
            .child(self.kopf(s, cx))
            .child(flaeche)
    }
}

/// Der Platz für ein WebView2. Es liegt über allem, was wir zeichnen, und zieht mit dem Fenster mit.
fn webflaeche(browser: Browser, sichtbar: bool) -> AnyElement {
    let messen = move |b: Bounds<Pixels>, window: &mut Window, cx: &mut App| {
        let f = window.scale_factor();
        let r = |x: Pixels| (x.as_f32() * f).round() as i32;
        let platz = RECT { left: r(b.left()), top: r(b.top()), right: r(b.right()), bottom: r(b.bottom()) };
        // Erst nach dem Zeichnen: SetBounds kann Nachrichten an unser Fenster schicken.
        cx.defer(move |_| {
            browser.platzieren(platz, f * massstab());
            browser.zeigen(sichtbar);
        });
    };
    let flaeche = canvas(messen, |_, _, _, _| ()).size_full();
    div()
        .id("web")
        .role(Role::Group)
        .aria_label(t!("Mail im Original"))
        .flex_1()
        .min_h_0()
        .w_full()
        .child(flaeche)
        .into_any_element()
}
