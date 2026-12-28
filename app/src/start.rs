//! Die Startseite. In der Demo der erfundene Tag, mit echtem Postfach, was dich gerade braucht.

use crate::stil::px;
use crate::{aufgaben::AufgabenKarte, stil::*, teile::*};
use deskpulse_kern::{
    brauche::{self, Moment, Raeume, Sache, Spaeter, Ziel, moment},
    datum::{Datum, Minute, monat, uhr, wochentag},
    demo,
    kalender::Termin,
    linie,
    tag::{self, Tag},
};
use deskpulse_kern::{t, tf};
use gpui_kit::{
    base::{Button, Scrollbar, ScrollbarAxis},
    prelude::*,
    *,
};
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

const BACKUP: Duration = Duration::from_secs(12);

enum Backup {
    Bereit,
    // Die Aufgabe lebt, solange sie hier steht.
    Laeuft(Instant, #[allow(dead_code)] Task<()>),
    Fertig,
}

/// Was die Startseite über den echten Tag weiß.
pub struct Lage {
    pub heute: Datum,
    pub jetzt: Minute,
    /// Das Postfach ist noch nicht da. Dann darf nirgends „Alles ruhig" stehen.
    pub laedt: bool,
    /// Alles, auch was gerade zurückgestellt ist. Das Wichtigste zuerst.
    pub sachen: Vec<Sache>,
    /// Ohne Kalender steht hier auch nichts darüber.
    pub nur_mails: bool,
    /// Nichts, solange der Kalender nicht geladen ist.
    pub termine: Option<Vec<Termin>>,
    pub raeume: Raeume,
}

/// Jemand hat eine Zeile angeklickt.
pub struct Gehe(pub Ziel);

impl EventEmitter<Gehe> for Start {}

/// Eine Sache bis dahin zurückstellen.
#[derive(Clone)]
pub struct Zurueckstellen(Sache, Moment);

/// So viele freie Räume stehen einzeln da.
const RAEUME: usize = 6;

const UHR: &str = "\u{E823}";
const ORT: &str = "\u{E707}";

pub struct Start {
    tag: Tag,
    fragt: bool,
    neu_gestartet: bool,
    /// Die Demo zeigt Webserver und Backup nur, wenn Systeme an sind.
    systeme: bool,
    backup: Backup,
    knopf: FocusHandle,
    abbrechen: FocusHandle,
    rollen: ScrollHandle,
    /// Mit echtem Postfach. Dann fehlt alles Erfundene.
    lage: Option<Lage>,
    spaeter: Spaeter,
    /// Wo „Später" steht. Ohne gilt es, bis die App zugeht.
    spaeter_datei: Option<PathBuf>,
    menue: Option<Menue<Zurueckstellen>>,
    fokus: FocusHandle,
    pub aufgaben: Entity<AufgabenKarte>,
}

impl MitMenue<Zurueckstellen> for Start {
    fn menue(&mut self) -> &mut Option<Menue<Zurueckstellen>> {
        &mut self.menue
    }

    fn menue_tun(&mut self, Zurueckstellen(sache, bis): Zurueckstellen, window: &mut Window, cx: &mut Context<Self>) {
        let jetzt = self.lage.as_ref().map_or(0, |l| moment(l.heute, l.jetzt));
        self.spaeter.zurueckstellen(&sache, bis, jetzt);
        self.spaeter_sichern();
        // Der Knopf, an dem das Menü hing, ist gleich weg.
        self.fokus.focus(window, cx);
        self.tag_rechnen();
        cx.notify();
    }
}

impl Start {
    pub fn neu(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self {
            tag: demo::arbeit(),
            fragt: false,
            neu_gestartet: false,
            systeme: true,
            backup: Backup::Bereit,
            knopf: cx.focus_handle(),
            abbrechen: cx.focus_handle(),
            rollen: ScrollHandle::new(),
            lage: None,
            spaeter: Spaeter::default(),
            spaeter_datei: None,
            menue: None,
            fokus: cx.focus_handle(),
            aufgaben: cx.new(|cx| AufgabenKarte::neu(window, cx)),
        }
    }

    pub fn systeme_zeigen(&mut self, an: bool, cx: &mut Context<Self>) {
        if self.systeme != an {
            self.systeme = an;
            cx.notify();
        }
    }

    /// Merkt sich „Später" in dieser Datei, auch über den nächsten Start.
    pub fn spaeter_in(&mut self, datei: PathBuf) {
        self.spaeter = Spaeter::laden(&datei);
        self.spaeter_datei = Some(datei);
    }

    fn spaeter_sichern(&self) {
        if let Some(d) = &self.spaeter_datei {
            // Klappt es nicht, steht die Sache nach dem nächsten Start eben wieder da.
            let _ = self.spaeter.sichern(d);
        }
    }

    pub fn echt(&mut self, lage: Lage, cx: &mut Context<Self>) {
        self.aufgaben.update(cx, |a, _| a.heute = lage.heute);
        self.lage = Some(lage);
        self.tag_rechnen();
        cx.notify();
    }

    /// Der Kopf zeigt, was in der Karte darunter steht. Zurückgestelltes fehlt in beiden.
    fn tag_rechnen(&mut self) {
        let Some(l) = &self.lage else { return };
        let stunde = |m: Minute| f32::from(m) / 60.;
        let (_, m, t) = l.heute.teile();
        let sache = |x: &Sache| tag::Sache {
            titel: x.titel.clone(),
            wo: String::new(),
            stand: String::new(),
            dringend: x.dringend,
            seit: x.seit.map_or(stunde(l.jetzt), |m| ((m - moment(l.heute, 0)).max(0) as f32) / 60.),
        };
        self.tag = Tag {
            datum: tf!("{}, {t}. {}", wochentag(l.heute.wochentag()), monat(m); t),
            jetzt: stunde(l.jetzt),
            // Termine haben in der Linie schon ihren Tisch.
            sachen: self.dran().0.into_iter().filter(|x| x.ziel != Ziel::Kalender).map(sache).collect(),
            termine: l
                .termine
                .iter()
                .flatten()
                .map(|t| tag::Termin { titel: t.titel.clone(), von: stunde(t.von), bis: stunde(t.bis) })
                .collect(),
        };
    }

    /// Was gerade dran ist und wie viel ruht.
    fn dran(&self) -> (Vec<&Sache>, usize) {
        let Some(l) = &self.lage else { return (vec![], 0) };
        let jetzt = moment(l.heute, l.jetzt);
        let dran: Vec<&Sache> = l.sachen.iter().filter(|s| !self.spaeter.ruht(s, jetzt)).collect();
        let ruht = l.sachen.len() - dran.len();
        (dran, ruht)
    }

    /// Esc: erst das Menü, dann die Rückfrage.
    pub fn schliessen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.menue_zu(window, cx) {
            self.frage_schliessen(window, cx);
        }
    }

    pub fn fragen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.fragt = true;
        // Der sichere Knopf bekommt den Fokus, nicht der riskante.
        self.abbrechen.focus(window, cx);
        cx.notify();
    }

    /// Schließt eine offene Rückfrage. Sagt, ob eine offen war.
    pub fn frage_schliessen(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let war_offen = std::mem::take(&mut self.fragt);
        if war_offen {
            self.knopf.focus(window, cx);
            cx.notify();
        }
        war_offen
    }

    pub fn backup(&mut self, cx: &mut Context<Self>) {
        // Ohne Bewegung reicht ein Schritt je Sekunde.
        let takt = Duration::from_millis(if cx.reduce_motion() { 1000 } else { 33 });
        let lauf = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(takt).await;
                let weiter = this.update(cx, |this, cx| {
                    cx.notify();
                    if matches!(this.backup, Backup::Laeuft(seit, _) if seit.elapsed() >= BACKUP) {
                        this.backup = Backup::Fertig;
                    }
                    matches!(this.backup, Backup::Laeuft(..))
                });
                if !weiter.unwrap_or(false) {
                    break;
                }
            }
        });
        self.backup = Backup::Laeuft(Instant::now(), lauf);
        cx.notify();
    }

    fn kopf(&self, s: Stil, breite: f32) -> impl IntoElement {
        let t = &self.tag;
        let offen: Vec<f32> = t.sachen.iter().map(|x| x.seit).collect();
        let termine: Vec<(f32, f32)> = t.termine.iter().map(|x| (x.von, x.bis)).collect();
        let l = linie::tageslinie(6.0, 20.0, t.jetzt, &offen, &termine);
        let vorlesen = t.termine.iter().fold(
            tf!("Der Tag als Pulslinie. {} offen.", offen.len()),
            |v, x| tf!("{v} {} von {} bis {}.", x.titel, tag::uhrzeit(x.von), tag::uhrzeit(x.bis); v),
        );
        div()
            .flex()
            .flex_col()
            .flex_none()
            .pt(px(40.))
            .px(px(ABSTAND_PAGE))
            .pb(px(18.))
            .rounded_b(px(ECKE_HERO))
            .bg(s.hero)
            .text_color(s.hero_ink)
            .when(s.kontrast, |d| d.border_1().border_color(s.ink))
            .child(satz("datum", t.datum.clone(), SCHRIFT_BODY, s.hero_soft))
            .child(
                ueberschrift(
                    "titel",
                    match &self.lage {
                        None => t.ueberschrift(),
                        Some(l) if l.laedt => t!("Dein Tag").into(),
                        Some(_) => brauche::ueberschrift(self.dran().0.len()),
                    },
                    SCHRIFT_DISPLAY,
                    1,
                )
                .mt(px(18.)),
            )
            .child(satz(
                "untertitel",
                match &self.lage {
                    Some(l) if l.nur_mails => String::new(),
                    Some(l) if l.termine.is_none() => t!("Termine sind noch nicht geladen").into(),
                    _ => t.unterzeile(),
                },
                SCHRIFT_BODY,
                s.hero_soft,
            ))
            .child(
                div()
                    .id("tageslinie")
                    .role(Role::Image)
                    .aria_label(vorlesen)
                    .mt(px(ABSTAND_M))
                    .w_full()
                    .h(px((breite * 0.065).clamp(48., 80.)))
                    .flex()
                    .child(tageslinie(l, s.hero_line, s.pulse, s.hero_ink)),
            )
    }

    /// Eine Zeile, die irgendwohin führt.
    fn zeile(&self, id: (&'static str, usize), vorlesen: String, ziel: Ziel, s: Stil, cx: &mut Context<Self>) -> Button {
        Button::new(id)
            .accessibility_label(vorlesen)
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
            .on_click(cx.listener(move |_, _, _, cx| cx.emit(Gehe(ziel.clone()))))
    }

    /// Titel, darunter die Einzelheiten.
    fn zwei(titel: &str, text: &str, farbe: Hsla, s: Stil) -> Div {
        div()
            .flex_1()
            .min_w_0()
            .child(div().schrift(SCHRIFT_HEADLINE).text_color(farbe).truncate().child(titel.to_string()))
            .child(div().schrift(SCHRIFT_SECONDARY).text_color(s.soft).truncate().child(text.to_string()))
    }

    fn rechts(wert: String, s: Stil) -> Div {
        div().flex_none().schrift(SCHRIFT_SECONDARY).text_color(s.soft).child(wert)
    }

    /// Was dich gerade braucht.
    fn sachen(&self, laedt: bool, schmal: bool, s: Stil, cx: &mut Context<Self>) -> AnyElement {
        let (dran, ruht) = self.dran();
        let dran: Vec<Sache> = dran.into_iter().cloned().collect();
        let leer = match (dran.is_empty(), laedt) {
            (false, false) => None,
            (_, true) => Some(t!("Ich suche dein Postfach.")),
            (true, _) => Some(t!("Gerade ist nichts offen. Neues steht hier von selbst.")),
        };
        karte("sachen", t!("Was dich gerade braucht"), cx)
            .children(leer.map(|t| satz("sachen-leer", t, SCHRIFT_BODY, s.soft)))
            .when(!dran.is_empty(), |d| {
                d.child(div().id("sachenliste").role(Role::List).flex().flex_col().mx(px(-ABSTAND_M)).children(
                    dran.into_iter().enumerate().map(|(i, x)| {
                        let zeichen = match x.ziel {
                            Ziel::Ungelesene => symbol("mail", false, s.soft).into_any_element(),
                            Ziel::Mail(_) | Ziel::Posteingang => div()
                                .w(px(24.))
                                .flex()
                                .justify_center()
                                .text_color(s.soft)
                                .child(kleinzeichen(zeichen::FAHNE_VOLL, 17.))
                                .into_any_element(),
                            Ziel::Kalender | Ziel::Raeume => symbol("calendar", false, s.soft).into_any_element(),
                            Ziel::Tickets => symbol("tickets", false, s.soft).into_any_element(),
                            Ziel::Systeme => symbol("systems", false, s.alert).into_any_element(),
                            Ziel::Mails => symbol("mail", false, s.alert).into_any_element(),
                            Ziel::Einstellungen => symbol("settings", false, s.alert).into_any_element(),
                        };
                        let vorlesen =
                            [&x.titel, &x.text, &x.wert].into_iter().filter(|t| !t.is_empty()).cloned().collect::<Vec<_>>();
                        let sache = x.clone();
                        div()
                            .id(("sache", i))
                            .role(Role::ListItem)
                            .flex()
                            .items_center()
                            .gap(px(ABSTAND_XS))
                            .child(
                                self.zeile(("sache-auf", i), vorlesen.join(", "), x.ziel.clone(), s, cx)
                                    .child(zeichen)
                                    .child(Self::zwei(&x.titel, &x.text, if x.dringend { s.alert } else { s.ink }, s))
                                    .when(!x.wert.is_empty(), |b| b.child(Self::rechts(x.wert.clone(), s))),
                            )
                            .child(
                                Button::new(("sache-spaeter", i))
                                    .accessibility_label(tf!("{} zurückstellen", x.titel))
                                    .flex()
                                    .flex_none()
                                    .items_center()
                                    .gap(px(6.))
                                    .h(px(36.))
                                    .px(px(10.))
                                    .rounded(px(ECKE_FIELD))
                                    .schrift(SCHRIFT_SECONDARY)
                                    .text_color(s.soft)
                                    .drueber(s, move |b| b.bg(s.hauch(0.16)).text_color(s.ink))
                                    .active(|b| b.opacity(0.7))
                                    .focus_visible(move |b| ring(b, s.surface, s.accent))
                                    .child(kleinzeichen(UHR, 15.))
                                    .when(!schmal, |b| b.child(t!("Später")))
                                    // Sonst läge die Kurzhilfe auf dem Menü.
                                    .when(schmal && self.menue.is_none(), |b| b.tooltip(kurzhilfe(t!("Später"))))
                                    .on_click(cx.listener(move |this, e: &ClickEvent, window, cx| {
                                        let Some(l) = &this.lage else { return };
                                        let punkte = brauche::auswahl(l.heute, l.jetzt)
                                            .into_iter()
                                            .map(|(name, bis)| Punkt::neu(UHR, name, "", Zurueckstellen(sache.clone(), bis)))
                                            .collect();
                                        this.menue_auf(e.position(), punkte, window, cx);
                                    })),
                            )
                    }),
                ))
            })
            .when(ruht > 0, |d| {
                let text =
                    if ruht == 1 { t!("1 Sache zurückgestellt").into() } else { tf!("{ruht} Sachen zurückgestellt"; ruht) };
                d.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap(px(ABSTAND_S))
                        .child(satz("ruht", text, SCHRIFT_SECONDARY, s.soft))
                        .child(knopf("zurueckholen", t!("Wieder zeigen"), Art::Ruhig, cx).on_click(cx.listener(
                            |this, _, window, cx| {
                                this.spaeter.alles_zurueck();
                                this.spaeter_sichern();
                                this.fokus.focus(window, cx);
                                this.tag_rechnen();
                                cx.notify();
                            },
                        ))),
                )
            })
            .into_any_element()
    }

    /// Die Termine von heute. Beim nächsten steht, wie lange es noch dauert.
    fn heute(&self, l: &Lage, s: Stil, cx: &mut Context<Self>) -> AnyElement {
        let termine = l.termine.as_deref().unwrap_or_default();
        let naechster = brauche::naechster(termine, l.jetzt).map(|t| t.id);
        let leer = match &l.termine {
            None => Some(t!("Noch nicht geladen.")),
            Some(t) if t.is_empty() => Some(t!("Keine Termine mit Uhrzeit.")),
            _ => None,
        };
        karte("heute", t!("Heute"), cx)
            .children(leer.map(|t| satz("heute-leer", t, SCHRIFT_BODY, s.soft)))
            .when(!termine.is_empty(), |d| {
                d.child(div().id("heuteliste").role(Role::List).flex().flex_col().mx(px(-ABSTAND_M)).children(
                    termine.iter().enumerate().map(|(i, t)| {
                        let vorbei = t.bis <= l.jetzt;
                        let ort = if t.ort.is_empty() { String::new() } else { format!(", {}", t.ort) };
                        let text = format!("{}{ort}", t.spanne());
                        let wert = match brauche::bis_dahin(t, l.jetzt) {
                            Some(w) if Some(t.id) == naechster => w,
                            None => t!("Vorbei").into(),
                            _ => String::new(),
                        };
                        let vorlesen = format!("{}, {text}{}{wert}", t.titel, if wert.is_empty() { "" } else { ", " });
                        div().id(("heute-termin", i)).role(Role::ListItem).flex().child(
                            self.zeile(("heute-auf", i), vorlesen, Ziel::Kalender, s, cx)
                                .child(Self::zwei(&t.titel, &text, if vorbei { s.soft } else { s.ink }, s))
                                .when(!wert.is_empty(), |b| b.child(Self::rechts(wert.clone(), s))),
                        )
                    }),
                ))
            })
            .into_any_element()
    }

    /// Räume, in die man jetzt gehen kann. Ohne Räume auf dem Server fehlt die Karte.
    fn raeume(&self, l: &Lage, s: Stil, cx: &mut Context<Self>) -> Option<AnyElement> {
        let r = &l.raeume;
        if r.gesamt == 0 {
            return None;
        }
        let unbekannt = match r.unbekannt {
            0 => None,
            n if n == r.gesamt => Some(t!("Der Server sagt nicht, welche Räume frei sind.").to_string()),
            1 => Some(t!("Bei einem Raum ist es nicht bekannt.").into()),
            n => Some(tf!("Bei {n} Räumen ist es nicht bekannt."; n)),
        };
        let leer = match (r.frei.is_empty(), r.laedt) {
            (true, true) => Some(t!("Ich frage die Räume.")),
            (true, false) if r.unbekannt < r.gesamt => Some(t!("Gerade ist kein Raum frei.")),
            _ => None,
        };
        Some(
            karte("raeume", t!("Jetzt frei"), cx)
                .children(leer.map(|t| satz("raeume-leer", t, SCHRIFT_BODY, s.soft)))
                .when(!r.frei.is_empty(), |d| {
                    d.child(div().id("raumliste").role(Role::List).flex().flex_col().mx(px(-ABSTAND_M)).children(
                        r.frei.iter().take(RAEUME).enumerate().map(|(i, (name, bis))| {
                            let wert = bis.map_or(t!("den Rest des Tages").into(), |b| tf!("bis {}", uhr(b)));
                            div().id(("raum", i)).role(Role::ListItem).flex().child(
                                self.zeile(("raum-auf", i), tf!("{name}, frei {wert}"; name, wert), Ziel::Raeume, s, cx)
                                    .child(
                                        div().w(px(24.)).flex().justify_center().text_color(s.soft).child(kleinzeichen(ORT, 16.)),
                                    )
                                    .child(div().flex_1().min_w_0().truncate().schrift(SCHRIFT_HEADLINE).child(name.clone()))
                                    .child(Self::rechts(wert, s)),
                            )
                        }),
                    ))
                })
                .children(unbekannt.map(|t| satz("raeume-unbekannt", t, SCHRIFT_SECONDARY, s.soft)))
                .when(r.frei.len() > RAEUME, |d| {
                    let text = tf!("Alle {} freien Räume", r.frei.len());
                    d.child(
                        div().flex().child(
                            knopf("raeume-alle", text, Art::Ruhig, cx)
                                .on_click(cx.listener(|_, _, _, cx| cx.emit(Gehe(Ziel::Raeume)))),
                        ),
                    )
                })
                .into_any_element(),
        )
    }

    fn offen(&self, s: Stil, cx: &App) -> impl IntoElement {
        karte("offen", t!("Offen"), cx).children(self.tag.sachen.iter().enumerate().map(|(i, x)| {
            div()
                .id(("sache", i))
                .role(Role::ListItem)
                .aria_label(format!("{}, {}, {}", x.titel, x.wo, x.stand))
                .flex()
                .items_center()
                .justify_between()
                .gap(px(ABSTAND_M))
                .when(i > 0, |d| d.border_t_1().border_color(s.hairline).pt(px(14.)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(div().schrift(SCHRIFT_HEADLINE).child(x.titel.clone()))
                        .child(div().schrift(SCHRIFT_SECONDARY).text_color(s.soft).child(x.wo.clone())),
                )
                .child(
                    div()
                        .flex_none()
                        .schrift(SCHRIFT_SECONDARY)
                        .text_color(if x.dringend { s.alert } else { s.soft })
                        .child(x.stand.clone()),
                )
        }))
    }

    /// In der Demo, wenn dort weder Webserver noch Backup stehen.
    fn demo_termine(&self, s: Stil, cx: &App) -> impl IntoElement {
        karte("demo-termine", t!("Heute"), cx).children(self.tag.termine.iter().enumerate().map(|(i, x)| {
            let zeit = format!("{} – {}", tag::uhrzeit(x.von), tag::uhrzeit(x.bis));
            div()
                .flex()
                .justify_between()
                .gap(px(ABSTAND_M))
                .child(satz(("demo-termin", i), x.titel.clone(), SCHRIFT_BODY, s.ink))
                .child(satz(("demo-zeit", i), zeit, SCHRIFT_BODY, s.soft))
        }))
    }

    fn server(&self, s: Stil, cx: &mut Context<Self>) -> AnyElement {
        if self.fragt {
            return karte("server-frage", t!("Neu starten?"), cx)
                .child(satz("folge", t!("Der Webserver ist kurz nicht erreichbar."), SCHRIFT_BODY, s.soft))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(10.))
                        .child(knopf("abbrechen", t!("Abbrechen"), Art::Ruhig, cx).track_focus(&self.abbrechen).on_click(
                            cx.listener(|this, _, window, cx| {
                                this.frage_schliessen(window, cx);
                            }),
                        ))
                        .child(knopf("wirklich", t!("Neu starten"), Art::Riskant, cx).on_click(cx.listener(
                            |this, _, window, cx| {
                                this.neu_gestartet = true;
                                this.frage_schliessen(window, cx);
                            },
                        ))),
                )
                .with_animation("aufklappen", FEDER_MORPH.animation(), |d, stand| d.opacity(stand.clamp(0.0, 1.0)))
                .into_any_element();
        }
        karte("server", t!("Webserver"), cx)
            .child(div().flex().justify_between().child(satz("zustand", t!("Zustand"), SCHRIFT_BODY, s.soft)).child(satz(
                "laeuft",
                if self.neu_gestartet { t!("Läuft, eben neu gestartet") } else { t!("Läuft") },
                SCHRIFT_BODY,
                s.good,
            )))
            .child(
                knopf("neustart", t!("Neu starten"), Art::Ruhig, cx)
                    .track_focus(&self.knopf)
                    .on_click(cx.listener(|this, _, window, cx| this.fragen(window, cx))),
            )
            .into_any_element()
    }

    fn sicherung(&self, s: Stil, cx: &mut Context<Self>) -> impl IntoElement {
        let (titel, text, anteil, farbe) = match &self.backup {
            Backup::Bereit => (t!("Backup").to_string(), t!("Zuletzt gestern um 22 Uhr."), 0.0, s.pulse),
            Backup::Laeuft(seit, _) => (
                tf!("Backup läuft {}", tag::dauer(seit.elapsed())),
                t!("Du kannst weiterarbeiten."),
                seit.elapsed().as_secs_f32() / BACKUP.as_secs_f32(),
                s.pulse,
            ),
            Backup::Fertig => (t!("Backup ist fertig").to_string(), t!("Alles gesichert."), 1.0, s.good),
        };
        karte("backup", titel, cx)
            .when(anteil > 0.0, |d| {
                d.child(
                    div()
                        .id("fortschritt")
                        .role(Role::ProgressIndicator)
                        .aria_label(t!("Fortschritt vom Backup"))
                        .aria_numeric_value((anteil * 100.0).round() as f64)
                        .aria_min_numeric_value(0.0)
                        .aria_max_numeric_value(100.0)
                        .flex()
                        .child(fortschritt(anteil, s.accent.opacity(0.28), farbe)),
                )
            })
            .child(satz("backup-text", text, SCHRIFT_BODY, s.soft))
            .when(!matches!(self.backup, Backup::Laeuft(..)), |d| {
                d.child(
                    knopf("sichern", t!("Jetzt sichern"), Art::Ruhig, cx).on_click(cx.listener(|this, _, _, cx| this.backup(cx))),
                )
            })
    }
}

impl Render for Start {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let s = Stil::von(cx);
        let breit = window.viewport_size().width >= px(980.);
        let schmal = window.viewport_size().width < px(620.);
        let spalte = || div().flex_1().min_w_0().w_full();
        let echt = self.lage.as_ref().map(|l| {
            let rechts = spalte().when(!l.nur_mails, |d| {
                d.flex().flex_col().gap(px(ABSTAND_L)).child(self.heute(l, s, cx)).children(self.raeume(l, s, cx))
            });
            [
                spalte()
                    .when(breit, |d| d.flex_grow(1.4))
                    .flex()
                    .flex_col()
                    .gap(px(ABSTAND_L))
                    .child(self.sachen(l.laedt, schmal, s, cx))
                    .child(self.aufgaben.clone()),
                rechts,
            ]
        });
        let demo = echt.is_none();
        let seite = div()
            .id("start")
            .track_focus(&self.fokus)
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.rollen)
            // Wer mit Tab weitergeht, sieht auch, wo er ist.
            .map(|d| Scrollbar::bind_scroll_parent(d, std::rc::Rc::new(self.rollen.clone()), ScrollbarAxis::Vertical))
            .child(self.kopf(s, masse(window.viewport_size().width)))
            .child(
                div()
                    .flex()
                    .when(!breit, |d| d.flex_col())
                    .items_start()
                    .gap(px(ABSTAND_L))
                    .px(px(ABSTAND_PAGE))
                    .pt(px(ABSTAND_XL))
                    .pb(px(ABSTAND_PAGE))
                    .children(echt.into_iter().flatten())
                    .when(demo, |d| {
                        let d = d.child(spalte().child(self.offen(s, cx)));
                        if !self.systeme {
                            return d.child(spalte().child(self.demo_termine(s, cx)));
                        }
                        d.child(spalte().child(self.server(s, cx))).child(spalte().child(self.sicherung(s, cx)))
                    }),
            );
        div()
            .relative()
            .size_full()
            .child(seite)
            // Bleibt beim Rollen stehen, sonst wären die hellen Fensterknöpfe auf hellem Grund weg.
            .child(div().absolute().top_0().left_0().right_0().h(px(32.)).bg(s.hero))
            .children(self.menue_zeichnen(cx))
    }
}
