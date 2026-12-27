//! Die Liste anderer Rechner. Ein Klick öffnet den PC hier in der App, siehe `sitzung.rs`, oder SSH von Windows.

use super::*;
use deskpulse_kern::{
    ablage,
    fern::{Art as Weg, Rechner, dazu, gruppen},
};
use deskpulse_kern::{t, tf};
use deskpulse_konto::{Fehler, fernstart, royal};
use std::path::PathBuf;

use super::sitzung::{Offen, Wortfrage};

const WEGE: [(Weg, &str); 2] = [(Weg::Rdp, "Remotedesktop"), (Weg::Ssh, "SSH")];

pub(super) struct Formular {
    /// 0 bei einem neuen.
    nr: u64,
    name: Entity<InputState>,
    adresse: Entity<InputState>,
    benutzer: Entity<InputState>,
    gruppe: Entity<InputState>,
    weg: Weg,
    fehler: Option<String>,
    _abos: Vec<Subscription>,
}

pub struct Fern {
    pub(super) echt: bool,
    pub(super) liste: Vec<Rechner>,
    pub(super) suche: Entity<InputState>,
    pub(super) formular: Option<Formular>,
    pub(super) fragt: Option<u64>,
    /// Text und ob es schiefging.
    pub(super) meldung: Option<(String, bool)>,
    pub(super) sitzungen: Vec<Offen>,
    /// Diese ist statt der Liste zu sehen.
    pub(super) vorn: Option<u64>,
    pub(super) wortfrage: Option<Wortfrage>,
    /// Nur mit `--fern`.
    pub(super) probewort: Option<String>,
}

fn datei() -> Option<std::path::PathBuf> {
    Some(system::ordner()?.join("fern.json"))
}

fn erfunden() -> Vec<Rechner> {
    [
        (t!("Empfang"), "empfang.nordwind.example", "NORDWIND\\jana", Weg::Rdp, t!("Büro")),
        (t!("Buchhaltung"), "buch-01.nordwind.example", "NORDWIND\\jana", Weg::Rdp, t!("Büro")),
        (t!("Lagerplatz 2"), "lager-02.nordwind.example:3390", "lager", Weg::Rdp, t!("Lager")),
        (t!("Wiki"), "wiki.nordwind.example", "admin", Weg::Ssh, t!("Server#mehrere")),
        (t!("Backup"), "backup.nordwind.example:2222", "admin", Weg::Ssh, t!("Server#mehrere")),
    ]
    .into_iter()
    .zip(1..)
    .map(|((name, adresse, benutzer, art, gruppe), nr)| Rechner {
        nr,
        name: name.into(),
        adresse: adresse.into(),
        benutzer: benutzer.into(),
        art,
        gruppe: gruppe.into(),
        abdruck: None,
    })
    .collect()
}

impl Fern {
    pub fn neu(echt: bool, suche: Entity<InputState>) -> Self {
        let liste = if echt { datei().map_or(vec![], |d| ablage::laden(&d)) } else { erfunden() };
        Self {
            echt,
            liste,
            suche,
            formular: None,
            fragt: None,
            meldung: None,
            sitzungen: vec![],
            vorn: None,
            wortfrage: None,
            probewort: None,
        }
    }

    pub fn schliessen(&mut self) -> bool {
        self.fragt.take().is_some() || self.formular.take().is_some() || self.sitzung_schliessen()
    }

    /// Schreibt die Liste. In der Demo bleibt sie nur bis zum Schließen.
    fn sichern(&self) -> Result<(), String> {
        if !self.echt {
            return Ok(());
        }
        let datei = datei().ok_or(t!("Windows nennt keinen Ordner zum Speichern."))?;
        ablage::sichern(&datei, &self.liste).map_err(|_| t!("Die Liste ließ sich nicht speichern.").into())
    }

    /// Ändert die Liste nur, wenn das auch auf der Platte ankommt.
    pub(super) fn aendern(&mut self, f: impl FnOnce(&mut Vec<Rechner>)) -> Result<(), String> {
        let alt = self.liste.clone();
        f(&mut self.liste);
        self.sichern().inspect_err(|_| self.liste = alt)
    }
}

impl SystemSeite {
    fn fern_formular(&mut self, r: Rechner, window: &mut Window, cx: &mut Context<Self>) {
        let name = eingabe(t!("Name"), &r.name, t!("Zum Beispiel Empfang"), window, cx);
        let adresse = eingabe(t!("Adresse"), &r.adresse, "empfang.firma.example", window, cx);
        let benutzer = eingabe(t!("Benutzer"), &r.benutzer, t!("Kann leer bleiben"), window, cx);
        let gruppe = eingabe(t!("Gruppe"), &r.gruppe, t!("Kann leer bleiben"), window, cx);
        let abos = [&name, &adresse, &benutzer, &gruppe]
            .map(|e| {
                cx.subscribe_in(e, window, |this, _, e, window, cx| match e {
                    InputEvent::Change => {
                        if let Some(f) = &mut this.fern.formular {
                            f.fehler = None;
                        }
                        cx.notify();
                    }
                    InputEvent::PressEnter { .. } => this.fern_sichern(window, cx),
                    _ => {}
                })
            })
            .into();
        name.update(cx, |e, cx| e.focus(window, cx));
        (self.fern.meldung, self.fern.fragt, self.fern.wortfrage) = (None, None, None);
        self.rollen.set_offset(Point::default());
        self.fern.formular = Some(Formular { nr: r.nr, name, adresse, benutzer, gruppe, weg: r.art, fehler: None, _abos: abos });
        cx.notify();
    }

    fn fern_sichern(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(f) = &self.fern.formular else { return };
        let text = |e: &Entity<InputState>| e.read(cx).value().to_string();
        let neu = Rechner {
            nr: if f.nr > 0 { f.nr } else { self.fern.liste.iter().map(|r| r.nr).max().unwrap_or(0) + 1 },
            name: text(&f.name),
            adresse: text(&f.adresse),
            benutzer: text(&f.benutzer),
            art: f.weg,
            gruppe: text(&f.gruppe),
            abdruck: None,
        };
        let alt = self.fern.liste.iter().find(|r| r.nr == neu.nr).cloned();
        // Derselbe PC bleibt bekannt, ein anderer muss sich neu ausweisen.
        let neu =
            Rechner { abdruck: alt.as_ref().filter(|a| a.adresse == neu.adresse.trim()).and_then(|a| a.abdruck.clone()), ..neu };
        let erg = neu.sauber().and_then(|neu| {
            self.fern.aendern(|l| match l.iter_mut().find(|r| r.nr == neu.nr) {
                Some(r) => *r = neu,
                None => l.push(neu),
            })
        });
        match erg {
            Ok(()) => {
                if let Some(a) = alt.filter(|a| {
                    !self.fern.liste.iter().any(|r| r.nr == a.nr && r.adresse == a.adresse && r.benutzer == a.benutzer)
                }) {
                    self.sitzung_vergessen(&a);
                }
                self.fern.formular = None;
                self.fokus.focus(window, cx);
            }
            Err(t) => {
                if let Some(f) = &mut self.fern.formular {
                    f.fehler = Some(t);
                }
            }
        }
        cx.notify();
    }

    fn fern_loeschen(&mut self, nr: u64, window: &mut Window, cx: &mut Context<Self>) {
        self.fern.fragt = None;
        let weg = self.fern.liste.iter().find(|r| r.nr == nr).cloned();
        self.fern.meldung = match self.fern.aendern(|l| l.retain(|r| r.nr != nr)) {
            Ok(()) => {
                if let Some(r) = weg {
                    self.sitzung_vergessen(&r);
                }
                if let Some(o) = system::ordner().filter(|_| self.fern.echt) {
                    fernstart::aufraeumen(&o, nr);
                }
                None
            }
            Err(t) => Some((t, true)),
        };
        self.fokus.focus(window, cx);
        cx.notify();
    }

    /// Für `--fern`: ein PC nur für diesen Lauf, gleich geöffnet. In die Liste auf der Platte kommt er nicht.
    pub fn fern_probe(&mut self, adresse: String, window: &mut Window, cx: &mut Context<Self>) {
        self.fern.echt = false;
        self.fern.probewort = std::env::var("FERN_WORT").ok();
        self.reiter = Reiter::Fern;
        // Mehrere mit Komma getrennt.
        for (i, adresse) in adresse.split(',').enumerate() {
            let nr = sitzung::PROBE + i as u64;
            let ssh = adresse.strip_prefix("ssh:");
            let r = Rechner {
                nr,
                name: format!("Test {}", i + 1),
                adresse: ssh.unwrap_or(adresse).into(),
                art: if ssh.is_some() { Weg::Ssh } else { Weg::Rdp },
                benutzer: "test".into(),
                ..Default::default()
            };
            self.fern.liste.push(r.clone());
            self.sitzung_oeffnen(r, window, cx);
        }
    }

    fn fern_import(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let was = PathPromptOptions { files: true, directories: false, multiple: false, prompt: Some(t!("Importieren").into()) };
        let frage = crate::draussen::waehlen(was, cx);
        cx.spawn_in(window, async move |this, cx| {
            if let Some(pfad) = frage.await.and_then(|l| l.into_iter().next()) {
                let _ = this.update(cx, |this, cx| this.fern_einlesen(pfad, cx));
            }
        })
        .detach();
    }

    /// Eine Datei aus Royal TS. Eine große braucht etwas, darum nebenher.
    pub fn fern_einlesen(&mut self, pfad: PathBuf, cx: &mut Context<Self>) {
        let lesen = cx.background_executor().spawn(async move {
            let nicht = || t!("Die Datei lässt sich nicht lesen.").to_string();
            let gross = std::fs::metadata(&pfad).map_err(|_| nicht())?.len();
            if gross > royal::GROSS as u64 {
                return Err(nicht());
            }
            royal::lesen(&std::fs::read(&pfad).map_err(|_| nicht())?).map_err(|e| match e {
                Fehler::Antwort(t) => t,
                e => e.text(),
            })
        });
        cx.spawn(async move |this, cx| {
            let fund = lesen.await;
            let _ = this.update(cx, |this, cx| {
                this.fern.meldung = Some(match fund {
                    Ok(f) => {
                        let (alle, weg) = (f.rechner.len(), f.uebersprungen);
                        let mut neu = 0;
                        match this.fern.aendern(|l| neu = dazu(l, f.rechner)) {
                            Ok(()) => (importiert(neu, alle - neu, weg), false),
                            Err(t) => (t, true),
                        }
                    }
                    Err(t) => (t, true),
                });
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn fern_oeffnen(&mut self, nr: u64, window: &mut Window, cx: &mut Context<Self>) {
        let hier = |r: &&Rechner| {
            let geht = if r.art == Weg::Rdp { deskpulse_fern::DA } else { crate::putty::programm().is_some() };
            r.nr == nr && geht && (self.fern.echt || nr >= sitzung::PROBE)
        };
        match self.fern.liste.iter().find(hier).cloned() {
            Some(r) => self.sitzung_oeffnen(r, window, cx),
            None => self.fern_mit_windows(nr, cx),
        }
    }

    pub(super) fn fern_mit_windows(&mut self, nr: u64, cx: &mut Context<Self>) {
        let Some(r) = self.fern.liste.iter().find(|r| r.nr == nr) else { return };
        let (wie, titel) = (r.art.name(), r.titel().to_string());
        self.fern.meldung = Some(if !self.fern.echt {
            match r.aufruf() {
                Ok(_) => (tf!("In der Demo startet nichts. Sonst öffnet sich jetzt {wie} für {}.", r.titel(); wie), false),
                Err(t) => (t.into(), true),
            }
        } else {
            match system::ordner()
                .ok_or(t!("Windows nennt keinen Ordner zum Speichern.").into())
                .and_then(|o| fernstart::starten(r, &o))
            {
                Ok(ssh) => {
                    if let Some(ssh) = ssh {
                        // Eine Sitzung dauert vielleicht Stunden, darum wartet ein eigener Faden.
                        let (fertig, ende) = futures::channel::oneshot::channel();
                        std::thread::spawn(move || fertig.send(fernstart::gescheitert(ssh)));
                        cx.spawn(async move |this, cx| {
                            if ende.await == Ok(true) {
                                let text = tf!(
                                    "SSH zu {titel} kam nicht zustande oder brach ab. Prüfe Adresse, Benutzer und Passwort."; titel);
                                let _ = this.update(cx, |this, cx| {
                                    this.fern.meldung = Some((text, true));
                                    cx.notify();
                                });
                            }
                        })
                        .detach();
                    }
                    (tf!("{wie} für {} wird geöffnet.", r.titel(); wie), false)
                }
                Err(t) => (t, true),
            }
        });
        cx.notify();
    }

    pub(super) fn fern_zeigen(&mut self, breite: f32, s: Stil, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        if let Some(e) = self.sitzung_zeigen(breite, s, window, cx) {
            return e;
        }
        self.fern.verstecken();
        let wortfrage = self.wortfrage_zeigen(s, window, cx);
        let suche = self.fern.suche.read(cx).value().to_string();
        let leer = self.fern.liste.is_empty();
        let formular = self.fern.formular.as_ref().map(|f| self.fern_eingabe(f, breite, s, window, cx));
        let gruppen = gruppen(&self.fern.liste, &suche);
        let mehrere = gruppen.len() > 1 || gruppen.first().is_some_and(|g| !g.0.is_empty());
        let spalten = ((breite / 330.) as usize).clamp(1, 4) as u16;
        div()
            .id("fern")
            .track_scroll(&self.rollen)
            .size_full()
            .overflow_y_scroll()
            .px(px(4.))
            .pt(px(4.))
            .pb(px(ABSTAND_PAGE))
            .flex()
            .flex_col()
            .gap(px(ABSTAND_L))
            .children(self.reiterleiste(s, cx))
            .when(formular.is_none() && wortfrage.is_none(), |d| {
                d.child(
                    div()
                        .flex()
                        .flex_none()
                        .flex_wrap()
                        .items_center()
                        .gap(px(ABSTAND_M))
                        .when(!leer, |d| {
                            d.child(eingabefeld(&self.fern.suche, window, cx).flex_1().min_w(px(180.)).max_w(px(360.)))
                        })
                        .child(
                            knopf("rechner-neu", t!("Rechner hinzufügen"), Art::Voll, cx)
                                .on_click(cx.listener(|this, _, window, cx| this.fern_formular(Rechner::default(), window, cx))),
                        )
                        .child(
                            knopf("rechner-import", t!("Aus Royal TS importieren"), Art::Ruhig, cx)
                                .on_click(cx.listener(|this, _, window, cx| this.fern_import(window, cx))),
                        ),
                )
            })
            .children(formular)
            .children(wortfrage)
            .children(
                self.fern.meldung.clone().map(|(t, schlecht)| {
                    satz("fern-meldung", t, SCHRIFT_BODY, if schlecht { s.alert } else { s.ink }).flex_none()
                }),
            )
            .when(leer, |d| {
                let t = t!("Öffne Windows-PCs mit Remotedesktop und Server mit SSH, alles aus einer Liste.");
                d.child(satz("fern-leer", t, SCHRIFT_BODY, s.soft).max_w(px(720.)))
            })
            .when(!leer && gruppen.is_empty(), |d| {
                d.child(satz("fern-nichts", t!("Dazu passt kein Rechner."), SCHRIFT_BODY, s.soft))
            })
            .children(gruppen.into_iter().enumerate().map(|(i, (name, l))| {
                let titel = if name.is_empty() { t!("Ohne Gruppe").to_string() } else { name.to_string() };
                div()
                    .flex()
                    .flex_none()
                    .flex_col()
                    .gap(px(ABSTAND_S))
                    .when(mehrere, |d| d.child(ueberschrift(("fern-gruppe", i), titel, SCHRIFT_CARD_TITLE, 2)))
                    .child(
                        div()
                            .grid()
                            .items_start()
                            .grid_cols(spalten)
                            .gap(px(ABSTAND_M))
                            .children(l.into_iter().map(|r| self.rechner(r, s, cx))),
                    )
            }))
            .into_any_element()
    }

    fn rechner(&self, r: &Rechner, s: Stil, cx: &mut Context<Self>) -> AnyElement {
        let nr = r.nr;
        let kasten = div()
            .id(("rechner-karte", nr))
            .role(Role::Group)
            .aria_label(r.titel().to_string())
            .min_w_0()
            .rounded(px(ECKE_ROW))
            .bg(s.surface)
            .when(s.kontrast, |d| d.border_1().border_color(s.ink));
        if self.fern.fragt == Some(nr) {
            return kasten
                .p(px(ABSTAND_L))
                .flex()
                .flex_col()
                .gap(px(ABSTAND_S))
                .relative()
                .child(self.ins_bild())
                .child(ueberschrift("rechner-frage", tf!("{} entfernen?", r.titel()), SCHRIFT_HEADLINE, 3))
                .child(satz(
                    "rechner-fragetext",
                    t!("Am Rechner ändert sich nichts. Nur der Eintrag verschwindet."),
                    SCHRIFT_SECONDARY,
                    s.soft,
                ))
                .child(
                    div().flex().flex_wrap().gap(px(10.)).child(self.nein(cx)).child(
                        knopf("rechner-weg", t!("Entfernen"), Art::Riskant, cx)
                            .on_click(cx.listener(move |this, _, window, cx| this.fern_loeschen(nr, window, cx))),
                    ),
                )
                .with_animation("aufklappen", FEDER_MORPH.animation(), |d, stand| d.opacity(stand.clamp(0.0, 1.0)))
                .into_any_element();
        }
        let unten = if r.benutzer.is_empty() { r.adresse.clone() } else { format!("{}, {}", r.adresse, r.benutzer) };
        let voll = r.clone();
        let klein = |id: &'static str, z: &'static str, name: &'static str| {
            Button::new((id, nr))
                .accessibility_label(format!("{name}: {}", r.titel()))
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .size(px(36.))
                .rounded_full()
                .text_color(s.soft)
                .drueber(s, move |b| b.bg(s.hauch(0.16)))
                .focus_visible(move |b| ring(b, s.surface, s.accent))
                .child(kleinzeichen(z, 15.))
                .tooltip(kurzhilfe(name))
        };
        kasten
            .flex()
            .items_center()
            .pr(px(ABSTAND_S))
            .child(
                Button::new(("rechner", nr))
                    .accessibility_label(tf!("{} mit {} öffnen, {unten}", r.titel(), r.art.name(); unten))
                    .flex_1()
                    .min_w_0()
                    .min_h(px(64.))
                    .flex()
                    .items_center()
                    .justify_start()
                    .gap(px(ABSTAND_M))
                    .pl(px(ABSTAND_L))
                    .pr(px(ABSTAND_S))
                    .rounded(px(ECKE_ROW))
                    .drueber(s, move |b| b.bg(s.hauch(0.10)))
                    .focus_visible(move |b| ring(b, s.surface, s.accent))
                    .child(kleinzeichen(bildchen(r.art), 20.).text_color(s.soft))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_left()
                            .child(div().schrift(SCHRIFT_HEADLINE).truncate().child(r.titel().to_string()))
                            .child(div().schrift(SCHRIFT_SECONDARY).text_color(s.soft).truncate().child(unten.clone())),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| this.fern_oeffnen(nr, window, cx))),
            )
            .child(
                klein("rechner-aendern", zeichen::STIFT, t!("Bearbeiten"))
                    .on_click(cx.listener(move |this, _, window, cx| this.fern_formular(voll.clone(), window, cx))),
            )
            .child(klein("rechner-loeschen", zeichen::LOESCHEN, t!("Entfernen")).on_click(cx.listener(
                move |this, _, window, cx| {
                    this.fern.fragt = Some(nr);
                    this.hinrollen.set(true);
                    this.abbrechen.focus(window, cx);
                    cx.notify();
                },
            )))
            .into_any_element()
    }

    fn fern_eingabe(&self, f: &Formular, breite: f32, s: Stil, window: &Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let paar = |a: Div, b: Div| {
            div()
                .flex()
                .when(breite < 560., |d| d.flex_col())
                .gap(px(ABSTAND_M))
                .child(a.flex_1().min_w_0())
                .child(b.flex_1().min_w_0())
        };
        let feld = |name, e: &Entity<InputState>| {
            div()
                .flex()
                .flex_col()
                .gap(px(ABSTAND_XS))
                .child(div().schrift(SCHRIFT_SMALL).text_color(s.soft).child(name))
                .child(eingabefeld(e, window, cx).bg(s.ground))
        };
        let felder = [
            paar(feld(t!("Name"), &f.name), feld(t!("Gruppe"), &f.gruppe)),
            paar(feld(t!("Adresse, mit Port nur wenn er abweicht"), &f.adresse), feld(t!("Benutzer"), &f.benutzer)),
        ];
        tafel(("fern-formular", 0), if f.nr > 0 { t!("Rechner bearbeiten") } else { t!("Neuer Rechner") }, cx)
            .role(Role::Form)
            .flex_none()
            .max_w(px(760.))
            .child(div().flex().child(self.auswahl(
                "weg",
                t!("Art"),
                &deskpulse_kern::sprache::liste(&WEGE),
                f.weg,
                |this, w, _, cx| {
                    if let Some(f) = &mut this.fern.formular {
                        f.weg = w;
                    }
                    cx.notify();
                },
                cx,
            )))
            .children(felder)
            .child(satz(
                "fern-passwort",
                t!("Nach dem Passwort wirst du erst beim Verbinden gefragt."),
                SCHRIFT_SECONDARY,
                s.soft,
            ))
            .children(f.fehler.clone().map(|t| satz("fern-fehler", t, SCHRIFT_SECONDARY, s.alert)))
            .child(
                div().flex().flex_wrap().gap(px(10.)).child(self.nein(cx)).child(
                    knopf("fern-sichern", t!("Sichern"), Art::Voll, cx)
                        .on_click(cx.listener(|this, _, window, cx| this.fern_sichern(window, cx))),
                ),
            )
    }
}

/// Was der Import gebracht hat.
fn importiert(neu: usize, da: usize, weg: usize) -> String {
    let mut t = match neu {
        0 => t!("Nichts Neues in der Datei.").to_string(),
        1 => t!("1 Rechner importiert.").into(),
        n => tf!("{n} Rechner importiert."; n),
    };
    if da > 0 {
        t += &format!(" {}", tf!("Schon da: {da}."; da));
    }
    if weg > 0 {
        t += &format!(" {}", tf!("Nicht möglich, zum Beispiel VNC oder Webseiten: {weg}."; weg));
    }
    if neu > 0 {
        t += &format!(" {}", t!("Passwörter kommen nicht mit."));
    }
    t
}

pub(super) fn bildchen(w: Weg) -> &'static str {
    if w == Weg::Rdp { "\u{E7F4}" } else { "\u{E756}" }
}
