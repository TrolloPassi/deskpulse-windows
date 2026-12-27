//! Webseiten im Blick behalten: antworten sie, und wie lange gilt ihr Zertifikat noch.

use super::*;
use deskpulse_kern::ablage;
use deskpulse_kern::{t, tf};
use deskpulse_konto::seiten::adresse;

struct Formular {
    /// 0 bei einer neuen.
    nr: u64,
    adresse: Entity<InputState>,
    name: Entity<InputState>,
    fehler: Option<String>,
    _abos: Vec<Subscription>,
}

pub struct Webseiten {
    echt: bool,
    liste: Vec<Seite>,
    stand: HashMap<u64, Seitenstand>,
    draht: Sender<Vec<Seite>>,
    formular: Option<Formular>,
    fragt: Option<u64>,
    fehler: Option<String>,
}

fn datei() -> Option<std::path::PathBuf> {
    Some(system::ordner()?.join("seiten.json"))
}

impl Webseiten {
    pub fn neu(echt: bool, melden: mpsc::UnboundedSender<Post>) -> Self {
        let liste = if echt { datei().map_or(vec![], |d| ablage::laden(&d)) } else { proxmox_probe::seiten() };
        let draht = draht::seiten_starten(echt, melden);
        let w = Self { echt, liste, stand: HashMap::new(), draht, formular: None, fragt: None, fehler: None };
        w.pruefen();
        w
    }

    pub fn pruefen(&self) {
        if !self.liste.is_empty() {
            let _ = self.draht.send(self.liste.clone());
        }
    }

    pub fn schliessen(&mut self) -> bool {
        self.fragt.take().is_some() || self.formular.take().is_some()
    }

    pub fn angekommen(&mut self, l: Vec<(Seite, Seitenstand)>) {
        for (seite, neu) in l {
            // Inzwischen geändert oder gelöscht: Das Ergebnis gilt nicht mehr.
            if self.liste.contains(&seite) {
                let neu = neu.nach(self.stand.get(&seite.nr));
                self.stand.insert(seite.nr, neu);
            }
        }
    }

    pub fn probleme(&self, jetzt: i64) -> Vec<String> {
        self.liste.iter().filter_map(|x| self.stand.get(&x.nr)?.problem(x.titel(), jetzt)).collect()
    }

    /// Ändert die Liste nur, wenn das auch auf der Platte ankommt.
    fn aendern(&mut self, f: impl FnOnce(&mut Vec<Seite>)) -> Result<(), String> {
        let alt = self.liste.clone();
        f(&mut self.liste);
        if !self.echt {
            return Ok(());
        }
        let r = datei().and_then(|d| ablage::sichern(&d, &self.liste).ok());
        r.ok_or(t!("Die Liste ließ sich nicht speichern.").to_string()).inspect_err(|_| self.liste = alt)
    }
}

impl SystemSeite {
    fn seiten_formular(&mut self, x: Option<Seite>, window: &mut Window, cx: &mut Context<Self>) {
        let (nr, a, n) = x.map_or((0, String::new(), String::new()), |x| (x.nr, x.adresse, x.name));
        let adresse = eingabe(t!("Adresse"), &a, "www.firma.example", window, cx);
        let name = eingabe(t!("Name"), &n, t!("Kann leer bleiben"), window, cx);
        let abos = [&adresse, &name]
            .map(|e| {
                cx.subscribe_in(e, window, |this, _, e, window, cx| match e {
                    InputEvent::Change => {
                        if let Some(f) = &mut this.webseiten.formular {
                            f.fehler = None;
                        }
                        cx.notify();
                    }
                    InputEvent::PressEnter { .. } => this.seiten_sichern(window, cx),
                    _ => {}
                })
            })
            .into();
        adresse.update(cx, |e, cx| e.focus(window, cx));
        self.webseiten.fragt = None;
        self.rollen.set_offset(Point::default());
        self.webseiten.formular = Some(Formular { nr, adresse, name, fehler: None, _abos: abos });
        cx.notify();
    }

    fn seiten_sichern(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(f) = &self.webseiten.formular else { return };
        let text = |e: &Entity<InputState>| e.read(cx).value().trim().to_string();
        let w = &self.webseiten;
        let nr = if f.nr > 0 { f.nr } else { w.liste.iter().map(|x| x.nr).max().unwrap_or(0) + 1 };
        let neu = Seite { nr, name: text(&f.name), adresse: text(&f.adresse) };
        let erg = adresse(&neu.adresse)
            .map_err(|_| t!("Die Adresse passt nicht. Schreib sie so: www.firma.example").to_string())
            .and_then(|_| {
                self.webseiten.aendern(|l| match l.iter_mut().find(|x| x.nr == nr) {
                    Some(x) => *x = neu,
                    None => l.push(neu),
                })
            });
        match erg {
            Ok(()) => {
                self.webseiten.stand.remove(&nr);
                self.webseiten.formular = None;
                self.webseiten.pruefen();
                self.fokus.focus(window, cx);
            }
            Err(t) => {
                if let Some(f) = &mut self.webseiten.formular {
                    f.fehler = Some(t);
                }
            }
        }
        cx.notify();
    }

    pub(super) fn seiten_zeigen(&mut self, _: f32, s: Stil, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let formular = self.webseiten.formular.as_ref().map(|f| self.seiten_eingabe(f, s, window, cx));
        let leer = self.webseiten.liste.is_empty();
        div()
            .id("webseiten")
            .track_scroll(&self.rollen)
            .size_full()
            .overflow_y_scroll()
            .px(px(4.))
            .pt(px(4.))
            .pb(px(ABSTAND_PAGE))
            .flex()
            .flex_col()
            .gap(px(ABSTAND_L))
            .when(formular.is_none(), |d| {
                d.child(
                    div().flex().flex_none().child(
                        knopf("seite-neu", t!("Webseite hinzufügen"), Art::Voll, cx)
                            .on_click(cx.listener(|this, _, window, cx| this.seiten_formular(None, window, cx))),
                    ),
                )
            })
            .children(formular)
            .children(self.webseiten.fehler.clone().map(|t| satz("seiten-fehler", t, SCHRIFT_BODY, s.alert)))
            .child(
                satz(
                    "seiten-text",
                    t!("DeskPulse prüft jede Minute, ob deine Seiten antworten, und warnt 14 Tage bevor ein Zertifikat abläuft."),
                    SCHRIFT_SECONDARY,
                    s.soft,
                )
                .flex_none()
                .max_w(px(720.)),
            )
            .when(!leer, |d| {
                d.child(
                    div()
                        .id("seitenliste")
                        .role(Role::List)
                        .aria_label(t!("Webseiten"))
                        .flex()
                        .flex_none()
                        .flex_col()
                        .max_w(px(900.))
                        .py(px(ABSTAND_S))
                        .rounded(px(ECKE_CARD))
                        .bg(s.surface)
                        .when(s.kontrast, |d| d.border_1().border_color(s.ink))
                        .children(self.webseiten.liste.iter().enumerate().map(|(i, x)| self.webseite(i, x, s, cx))),
                )
            })
            .into_any_element()
    }

    fn webseite(&self, i: usize, x: &Seite, s: Stil, cx: &mut Context<Self>) -> AnyElement {
        let nr = x.nr;
        let zeile = div()
            .id(("seite-zeile", nr))
            .role(Role::ListItem)
            .aria_label(x.titel().to_string())
            .mx(px(ABSTAND_L))
            .py(px(ABSTAND_S))
            .when(i > 0, |d| d.border_t_1().border_color(s.hairline));
        if self.webseiten.fragt == Some(nr) {
            return zeile
                .flex()
                .flex_col()
                .gap(px(ABSTAND_S))
                .relative()
                .child(self.ins_bild())
                .child(ueberschrift("seite-frage", tf!("{} entfernen?", x.titel()), SCHRIFT_HEADLINE, 3))
                .child(satz("seite-fragetext", t!("DeskPulse schaut dann nicht mehr nach ihr."), SCHRIFT_SECONDARY, s.soft))
                .child(div().flex().flex_wrap().gap(px(10.)).child(self.nein(cx)).child(
                    knopf("seite-weg", t!("Entfernen"), Art::Riskant, cx).on_click(cx.listener(move |this, _, window, cx| {
                        let w = &mut this.webseiten;
                        w.fragt = None;
                        w.fehler = w.aendern(|l| l.retain(|x| x.nr != nr)).err();
                        if w.fehler.is_none() {
                            w.stand.remove(&nr);
                        }
                        this.fokus.focus(window, cx);
                        cx.notify();
                    })),
                ))
                .with_animation("aufklappen", FEDER_MORPH.animation(), |d, stand| d.opacity(stand.clamp(0.0, 1.0)))
                .into_any_element();
        }
        let jetzt = jetzt();
        let stand = self.webseiten.stand.get(&nr);
        let (text, schlecht) = match stand {
            None => (t!("Wird geprüft").to_string(), false),
            Some(a) if !a.ok => (a.text.clone(), true),
            Some(a) => (a.zertifikat(jetzt).unwrap_or(t!("Erreichbar").into()), a.laeuft_ab(jetzt)),
        };
        let millis = stand.filter(|a| a.ok).map(|a| format!("{} ms", a.millis));
        let voll = x.clone();
        let klein = |id: &'static str, z: &'static str, name: &'static str| {
            Button::new((id, nr))
                .accessibility_label(format!("{name}: {}", x.titel()))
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
        zeile
            .aria_label(format!("{}, {text}, {}", x.titel(), millis.clone().unwrap_or_default()))
            .flex()
            .items_center()
            .gap(px(ABSTAND_M))
            .child(kleinzeichen(if schlecht { "\u{E7BA}" } else { "\u{E774}" }, 20.).text_color(if schlecht {
                s.alert
            } else {
                s.soft
            }))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(div().schrift(SCHRIFT_HEADLINE).truncate().child(x.titel().to_string()))
                    .when(!x.name.is_empty(), |d| {
                        d.child(div().schrift(SCHRIFT_SECONDARY).text_color(s.soft).truncate().child(x.adresse.clone()))
                    })
                    .child(div().schrift(SCHRIFT_SECONDARY).text_color(if schlecht { s.alert } else { s.soft }).child(text)),
            )
            .children(millis.map(|t| div().flex_none().schrift(SCHRIFT_SECONDARY).child(t)))
            .child(
                klein("seite-aendern", zeichen::STIFT, t!("Bearbeiten"))
                    .on_click(cx.listener(move |this, _, window, cx| this.seiten_formular(Some(voll.clone()), window, cx))),
            )
            .child(klein("seite-loeschen", zeichen::LOESCHEN, t!("Entfernen")).on_click(cx.listener(
                move |this, _, window, cx| {
                    this.webseiten.fragt = Some(nr);
                    this.hinrollen.set(true);
                    this.abbrechen.focus(window, cx);
                    cx.notify();
                },
            )))
            .into_any_element()
    }

    fn seiten_eingabe(&self, f: &Formular, s: Stil, window: &Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let feld = |name: &'static str, e: &Entity<InputState>| {
            div()
                .flex()
                .flex_col()
                .gap(px(ABSTAND_XS))
                .child(div().schrift(SCHRIFT_SMALL).text_color(s.soft).child(name))
                .child(eingabefeld(e, window, cx).bg(s.ground))
        };
        let felder = [feld(t!("Adresse, ohne etwas davor gilt https"), &f.adresse), feld(t!("Name"), &f.name)];
        tafel(("seiten-formular", 0), if f.nr > 0 { t!("Webseite bearbeiten") } else { t!("Neue Webseite") }, cx)
            .role(Role::Form)
            .flex_none()
            .max_w(px(560.))
            .children(felder)
            .children(f.fehler.clone().map(|t| satz("seite-fehler", t, SCHRIFT_SECONDARY, s.alert)))
            .child(
                div().flex().flex_wrap().gap(px(10.)).child(self.nein(cx)).child(
                    knopf("seite-sichern", t!("Sichern"), Art::Voll, cx)
                        .on_click(cx.listener(|this, _, window, cx| this.seiten_sichern(window, cx))),
                ),
            )
    }
}
