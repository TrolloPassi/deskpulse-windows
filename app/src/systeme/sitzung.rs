//! Andere PCs direkt in der App: Passwort, Rückfrage zum Zertifikat, Reiter und das Bild.

use super::{fern::Fern, *};
use crate::{
    fernbild::{self, Fernbild, Post as Bildpost},
    putty::{self, Terminal},
};
use deskpulse_fern::{Grund, Meldung, Ton, Ziel, benutzer_teilen};
use deskpulse_kern::fern::{Art as Weg, Rechner};
use deskpulse_konto::{netz::Geheim, tresor::Zugang};
use gpui_kit::base::input::InputAccessibility;
use windows::Win32::Foundation::RECT;

/// Die Frage nach dem Passwort, bevor es losgeht.
pub(super) struct Wortfrage {
    nr: u64,
    /// Nur wenn im Eintrag keiner steht.
    benutzer: Option<Entity<InputState>>,
    wort: Entity<InputState>,
    merken: bool,
    fehler: Option<String>,
    _abos: Vec<Subscription>,
}

enum Stand {
    Verbindet,
    Da,
    /// Windows kennt das Zertifikat nicht. `alt` steht nur da, wenn es beim letzten Mal ein anderes war.
    Fragt {
        abdruck: String,
        alt: Option<String>,
        antwort: std::sync::mpsc::Sender<bool>,
    },
    Zu(String),
}

/// Was im Reiter liegt: das Bild eines PCs oder ein Terminal.
#[derive(Clone)]
enum Flaeche {
    Bild(Fernbild),
    Terminal(Terminal),
}

impl Flaeche {
    fn bild(&self) -> Option<Fernbild> {
        if let Self::Bild(b) = self { Some(b.clone()) } else { None }
    }

    fn platzieren(&self, platz: RECT) {
        match self {
            Self::Bild(b) => b.platzieren(platz),
            Self::Terminal(t) => t.platzieren(platz),
        }
    }

    fn zeigen(&self, an: bool) {
        match self {
            Self::Bild(b) => b.zeigen(an),
            Self::Terminal(t) => t.zeigen(an),
        }
    }

    fn fokus(&self) {
        match self {
            Self::Bild(b) => b.fokus(),
            Self::Terminal(t) => t.fokus(),
        }
    }

    fn wieder_fokus(&self) {
        match self {
            Self::Bild(b) => b.wieder_fokus(),
            Self::Terminal(t) => t.wieder_fokus(),
        }
    }

    fn grund(&self, farbe: u32) {
        if let Self::Bild(b) = self {
            b.grund(farbe);
        }
    }
}

impl Stand {
    fn zeigt(&self, s: Stil) -> (Hsla, &'static str) {
        match self {
            Self::Da => (s.accent, t!("verbunden")),
            Self::Zu(_) => (s.alert, t!("getrennt")),
            _ => (s.soft, t!("verbindet")),
        }
    }
}

pub(super) struct Offen {
    nr: u64,
    titel: String,
    bild: Option<Flaeche>,
    stand: Stand,
    _hoeren: Task<()>,
}

/// Was beim Ende dasteht. Leer heißt: Es war gewollt.
fn ende(g: Grund, code: u32) -> String {
    match g {
        Grund::Ende => String::new(),
        Grund::Anmeldung => t!("Benutzer oder Passwort stimmen nicht.").into(),
        Grund::NichtErreichbar => {
            t!("Der PC antwortet nicht. Ist er an, stimmt die Adresse, und ist Remotedesktop dort eingeschaltet?").into()
        }
        Grund::NichtVertraut => t!("Nicht verbunden. Dein Passwort wurde nicht gesendet.").into(),
        Grund::Gesperrt => t!("Dieses Konto darf sich dort nicht anmelden, oder es ist gesperrt.").into(),
        Grund::Abgebrochen => t!("Die Verbindung ist abgebrochen.").into(),
        Grund::Sonst => tf!("Die Verbindung kam nicht zustande, Fehler {}.", format!("{code:X}")),
    }
}

/// Ab hier zählen die Rechner von `--fern`, die nur für einen Lauf da sind.
pub(super) const PROBE: u64 = 9_000;

impl Fern {
    fn offen(&mut self, nr: u64) -> Option<&mut Offen> {
        self.sitzungen.iter_mut().find(|o| o.nr == nr)
    }

    /// Zurück zur Liste. Die Sitzungen laufen weiter.
    pub(super) fn sitzung_schliessen(&mut self) -> bool {
        self.wortfrage.take().is_some() || self.vorn.take().is_some()
    }

    /// Trennt alles, auch ohne dass jemand die Reiter sieht.
    pub(super) fn alle_zu(&mut self) {
        self.sitzungen.clear();
        (self.vorn, self.wortfrage) = (None, None);
    }

    pub(super) fn verstecken(&self) {
        for b in self.sitzungen.iter().filter_map(|o| o.bild.as_ref()) {
            b.zeigen(false);
        }
    }

    pub(super) fn laeuft(&self, nr: u64) -> bool {
        self.sitzungen.iter().any(|o| o.nr == nr && !matches!(o.stand, Stand::Zu(_)))
    }
}

impl SystemSeite {
    /// Das Bild läge sonst über dem anderen Bereich.
    pub fn fern_verstecken(&self) {
        self.fern.verstecken();
    }

    /// Kommt jemand aus einem anderen Programm zurück, ist die Tastatur wieder beim anderen PC.
    pub(super) fn fern_wieder_aktiv(&self) {
        if let Some(b) = self.fern.vorn.and_then(|nr| self.fern.sitzungen.iter().find(|o| o.nr == nr)?.bild.as_ref()) {
            b.wieder_fokus();
        }
    }

    pub(super) fn sitzung_oeffnen(&mut self, r: Rechner, window: &mut Window, cx: &mut Context<Self>) {
        self.fern.meldung = None;
        if self.fern.laeuft(r.nr) {
            self.fern.vorn = Some(r.nr);
            return cx.notify();
        }
        self.fern.sitzungen.retain(|o| o.nr != r.nr);
        if r.art == Weg::Ssh {
            return self.terminal_beginnen(&r, window, cx);
        }
        if let Some(wort) = self.fern.probewort.clone().filter(|_| r.nr >= PROBE) {
            return self.sitzung_beginnen(&r, r.benutzer.clone(), wort, window, cx);
        }
        let gemerkt = tresor::alle(Dienst::Fern)
            .into_iter()
            .find(|z| z.adresse == r.adresse && !r.benutzer.is_empty() && z.name == r.benutzer);
        match gemerkt {
            Some(z) => self.sitzung_beginnen(&r, z.name.clone(), z.geheim.als_text(), window, cx),
            None => self.wort_fragen(&r, None, window, cx),
        }
    }

    fn wort_fragen(&mut self, r: &Rechner, fehler: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let wort = cx.new(|cx| {
            let mut e = InputState::new(window, cx).masked(true);
            let zugaenglich = InputAccessibility::new(Some(Role::PasswordInput)).with_label(Some(t!("Passwort").into()));
            e.set_accessibility(zugaenglich.with_value_exposed(false));
            crate::feld::mit_menue(&mut e, cx);
            e
        });
        let benutzer = r.benutzer.is_empty().then(|| eingabe(t!("Benutzer"), "", "FIRMA\\name", window, cx));
        let abos = [Some(&wort), benutzer.as_ref()]
            .into_iter()
            .flatten()
            .map(|e| {
                cx.subscribe_in(e, window, |this, _, e, window, cx| match e {
                    InputEvent::Change => {
                        if let Some(f) = &mut this.fern.wortfrage {
                            f.fehler = None;
                        }
                        cx.notify();
                    }
                    InputEvent::PressEnter { .. } => this.wort_fertig(window, cx),
                    _ => {}
                })
            })
            .collect();
        benutzer.as_ref().unwrap_or(&wort).update(cx, |e, cx| e.focus(window, cx));
        (self.fern.formular, self.fern.fragt, self.fern.vorn) = (None, None, None);
        self.rollen.set_offset(Point::default());
        self.fern.wortfrage = Some(Wortfrage { nr: r.nr, benutzer, wort, merken: false, fehler, _abos: abos });
        cx.notify();
    }

    fn wort_fertig(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(f) = &mut self.fern.wortfrage else { return };
        let Some(r) = self.fern.liste.iter().find(|r| r.nr == f.nr).cloned() else { return };
        let wort = f.wort.read(cx).value().to_string();
        let benutzer = f.benutzer.as_ref().map_or(r.benutzer.clone(), |b| b.read(cx).value().trim().to_string());
        let fehlt = match () {
            () if benutzer.is_empty() => Some(t!("Der Benutzer fehlt noch.")),
            () if wort.is_empty() => Some(t!("Das Passwort fehlt noch.")),
            () => None,
        };
        if let Some(t) = fehlt {
            f.fehler = Some(t.into());
            return cx.notify();
        }
        if f.merken && self.fern.echt {
            let z = Zugang {
                dienst: Dienst::Fern,
                adresse: r.adresse.clone(),
                name: benutzer.clone(),
                geheim: Geheim::neu(wort.encode_utf16().collect()),
            };
            if let Err(e) = tresor::sichern(&z) {
                f.fehler = Some(e.text());
                return cx.notify();
            }
        }
        self.fern.wortfrage = None;
        // Der Name gehört zum gemerkten Passwort, sonst findet es beim nächsten Mal niemand.
        if r.benutzer.is_empty() {
            let _ = self.fern.aendern(|l| l.iter_mut().filter(|x| x.nr == r.nr).for_each(|x| x.benutzer = benutzer.clone()));
        }
        self.sitzung_beginnen(&r, benutzer, wort, window, cx);
    }

    fn sitzung_beginnen(&mut self, r: &Rechner, benutzer: String, wort: String, window: &mut Window, cx: &mut Context<Self>) {
        let nr = r.nr;
        let (host, port) = match r.ziel() {
            Ok(z) => z,
            Err(t) => {
                self.fern.meldung = Some((t.into(), true));
                return cx.notify();
            }
        };
        let f = window.scale_factor();
        let v = window.viewport_size();
        let (domaene, name) = benutzer_teilen(&benutzer);
        let ziel = Ziel {
            host: host.into(),
            port: port.unwrap_or(3389),
            benutzer: name.into(),
            domaene: domaene.into(),
            passwort: wort,
            ordner: system::ordner().map_or(String::new(), |o| o.join("rdp").to_string_lossy().into_owned()),
            // Ungefähr. Die genaue Größe folgt, sobald das Bild seinen Platz hat.
            breite: ((v.width.as_f32() - 130.) * f) as u32 & !1,
            hoehe: ((v.height.as_f32() - 160.) * f) as u32 & !1,
            massstab: (f * 100.) as u32,
            ton: Ton::Hier,
            tastatur: fernbild::belegung(),
        };
        let (melden, mut post) = mpsc::unbounded();
        let bild = system::fenster(window)
            .and_then(|h| Fernbild::neu(h, ziel, grundfarbe(Stil::von(cx).ground), melden))
            .map(Flaeche::Bild);
        let stand = if bild.is_some() { Stand::Verbindet } else { Stand::Zu(t!("Die Fernsteuerung startet nicht.").into()) };
        let hoeren = cx.spawn_in(window, async move |this, cx| {
            while let Some(p) = post.next().await {
                if this.update_in(cx, |this, window, cx| this.sitzung_post(nr, p, window, cx)).is_err() {
                    break;
                }
            }
        });
        self.fern.sitzungen.push(Offen { nr, titel: r.titel().into(), bild, stand, _hoeren: hoeren });
        self.fern.vorn = Some(nr);
        self.fokus.focus(window, cx);
        cx.notify();
    }

    fn terminal_beginnen(&mut self, r: &Rechner, window: &mut Window, cx: &mut Context<Self>) {
        let nr = r.nr;
        let (melden, mut post) = mpsc::unbounded();
        let bild = system::fenster(window).and_then(|h| Terminal::neu(h, r, melden)).map(Flaeche::Terminal);
        let stand = if bild.is_some() { Stand::Verbindet } else { Stand::Zu(t!("PuTTY startet nicht.").into()) };
        let hoeren = cx.spawn_in(window, async move |this, cx| {
            while let Some(p) = post.next().await {
                let _ = this.update_in(cx, |this, window, cx| this.terminal_post(nr, p, window, cx));
            }
        });
        self.fern.sitzungen.push(Offen { nr, titel: r.titel().into(), bild, stand, _hoeren: hoeren });
        self.fern.vorn = Some(nr);
        self.fokus.focus(window, cx);
        cx.notify();
    }

    fn terminal_post(&mut self, nr: u64, p: putty::Post, window: &mut Window, cx: &mut Context<Self>) {
        let vorn = self.fern.vorn == Some(nr) && self.reiter == Reiter::Fern;
        match p {
            putty::Post::Da => {
                let Some(o) = self.fern.offen(nr) else { return };
                o.stand = Stand::Da;
                if let Some(b) = o.bild.clone().filter(|_| vorn) {
                    window.on_next_frame(move |window, _| window.on_next_frame(move |_, _| b.fokus()));
                }
                cx.notify();
            }
            // PuTTY hat schon gesagt, warum. Der Reiter geht mit.
            putty::Post::Zu => self.reiter_zu(nr, window, cx),
        }
    }

    /// Ein Klick neben das Bild holt die Tastatur zurück, sonst tippte man weiter beim anderen PC.
    fn tastatur_her(&self, window: &Window) {
        for o in &self.fern.sitzungen {
            if let Some(Flaeche::Terminal(t)) = &o.bild {
                t.loslassen();
            }
        }
        if let Some(h) = system::fenster(window) {
            system::tastatur_zurueck(h);
        }
    }

    fn sitzung_post(&mut self, nr: u64, p: Bildpost, window: &mut Window, cx: &mut Context<Self>) {
        let vorn = self.fern.vorn == Some(nr) && self.reiter == Reiter::Fern;
        let bekannt = self.fern.liste.iter().find(|r| r.nr == nr).and_then(|r| r.abdruck.clone());
        let rechner = self.fern.liste.iter().find(|r| r.nr == nr).cloned();
        let Some(o) = self.fern.offen(nr) else { return };
        let Some(bild) = o.bild.as_ref().and_then(Flaeche::bild) else { return };
        match p {
            Bildpost::Sitzung(m) => match m {
                Meldung::Groesse(b, h) => {
                    bild.groesse(b, h);
                    if !matches!(o.stand, Stand::Da) {
                        o.stand = Stand::Da;
                        if vorn {
                            // Erst wenn es seinen Platz hat und zu sehen ist.
                            window.on_next_frame(move |window, _| window.on_next_frame(move |_, _| bild.fokus()));
                        }
                    }
                }
                m @ (Meldung::Zeiger { .. } | Meldung::Pfeil { .. }) => return bild.zeiger(m),
                Meldung::Vertrauen { abdruck, antwort } => {
                    if bekannt.as_ref() == Some(&abdruck) {
                        let _ = antwort.send(true);
                    } else {
                        bild.vollbild(false);
                        o.stand = Stand::Fragt { abdruck, alt: bekannt, antwort };
                    }
                }
                Meldung::Kopiert(t) => return cx.write_to_clipboard(ClipboardItem::new_string(t)),
                Meldung::WillEinfuegen => {
                    let text = cx.read_from_clipboard().and_then(|c| c.text());
                    return bild.mit(|s| s.einfuegen(text.as_deref()));
                }
                Meldung::Zu(g, code) => {
                    bild.vollbild(false);
                    bild.zeigen(false);
                    if vorn {
                        self.fokus.focus(window, cx);
                    }
                    let text = ende(g, code);
                    if text.is_empty() || g == Grund::Anmeldung {
                        self.sitzung_weg(nr);
                    } else if let Some(o) = self.fern.offen(nr) {
                        (o.stand, o.bild) = (Stand::Zu(text.clone()), None);
                    }
                    // Falsch gemerkt oder vertippt: gleich noch einmal fragen.
                    if g == Grund::Anmeldung
                        && let Some(r) = rechner
                    {
                        // Noch einmal schicken könnte dort das Konto sperren.
                        if self.fern.echt {
                            let _ = tresor::loeschen(Dienst::Fern, &r.adresse);
                        }
                        self.wort_fragen(&r, Some(text), window, cx);
                    }
                }
                Meldung::Bild(_) => return,
            },
            Bildpost::Zurueck => {
                if bild.ist_voll() {
                    bild.vollbild(false);
                } else {
                    self.fokus.focus(window, cx);
                    if let Some(h) = system::fenster(window) {
                        system::tastatur_zurueck(h);
                    }
                }
            }
            Bildpost::Vollbild => {}
        }
        cx.notify();
    }

    fn sitzung_weg(&mut self, nr: u64) {
        self.fern.sitzungen.retain(|o| o.nr != nr);
        if self.fern.vorn == Some(nr) {
            self.fern.vorn = None;
        }
    }

    /// Gehört zum Ändern und Löschen eines Eintrags.
    pub(super) fn sitzung_vergessen(&mut self, r: &Rechner) {
        self.sitzung_weg(r.nr);
        if self.fern.echt && !self.fern.liste.iter().any(|x| x.nr != r.nr && x.adresse == r.adresse) {
            let _ = tresor::loeschen(Dienst::Fern, &r.adresse);
        }
    }

    fn vertrauen(&mut self, nr: u64, ja: bool, cx: &mut Context<Self>) {
        let Some(o) = self.fern.offen(nr) else { return };
        if let Stand::Fragt { abdruck, antwort, .. } = std::mem::replace(&mut o.stand, Stand::Verbindet) {
            if ja
                && let Err(t) =
                    self.fern.aendern(|l| l.iter_mut().filter(|r| r.nr == nr).for_each(|r| r.abdruck = Some(abdruck.clone())))
            {
                self.fern.meldung = Some((t, true));
            }
            let _ = antwort.send(ja);
        }
        cx.notify();
    }

    pub(super) fn wortfrage_zeigen(&self, s: Stil, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let f = self.fern.wortfrage.as_ref()?;
        let r = self.fern.liste.iter().find(|r| r.nr == f.nr)?;
        let feld = |name: &'static str, e: &Entity<InputState>| {
            div()
                .flex()
                .flex_col()
                .gap(px(ABSTAND_XS))
                .child(div().schrift(SCHRIFT_SMALL).text_color(s.soft).child(name))
                .child(eingabefeld(e, window, cx).bg(s.ground))
        };
        let (an, nr) = (f.merken, f.nr);
        let felder: Vec<Div> =
            f.benutzer.iter().map(|b| feld(t!("Benutzer"), b)).chain([feld(t!("Passwort"), &f.wort)]).collect();
        Some(
            tafel(("fern-wort", 0), tf!("Mit {} verbinden", r.titel()), cx)
                .role(Role::Form)
                .flex_none()
                .max_w(px(560.))
                .child(satz(
                    "fern-wort-wer",
                    if r.benutzer.is_empty() { r.adresse.clone() } else { format!("{}, {}", r.adresse, r.benutzer) },
                    SCHRIFT_SECONDARY,
                    s.soft,
                ))
                .children(felder)
                .child(
                    haken("fern-merken", t!("Passwort merken"), t!("Windows bewahrt es verschlüsselt auf, nur für dich."), an, s)
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(f) = &mut this.fern.wortfrage {
                                f.merken = !f.merken;
                            }
                            cx.notify();
                        })),
                )
                .children(f.fehler.clone().map(|t| satz("fern-wort-fehler", t, SCHRIFT_SECONDARY, s.alert)))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(10.))
                        .child(self.nein(cx))
                        .child(
                            knopf("fern-verbinden", t!("Verbinden"), Art::Voll, cx)
                                .on_click(cx.listener(|this, _, window, cx| this.wort_fertig(window, cx))),
                        )
                        .child(knopf("fern-mstsc", t!("Mit Windows öffnen"), Art::Schlicht, cx).on_click(cx.listener(
                            move |this, _, _, cx| {
                                this.fern.wortfrage = None;
                                this.fern_mit_windows(nr, cx);
                            },
                        ))),
                )
                .into_any_element(),
        )
    }

    /// Alles, was offen ist, als Reiter mit einem kleinen x. Ganz links geht es zurück zur Liste.
    pub(super) fn reiterleiste(&self, s: Stil, cx: &mut Context<Self>) -> Option<Div> {
        if self.fern.sitzungen.is_empty() {
            return None;
        }
        let vorn = self.fern.vorn;
        let huelle = |id: ElementId, an: bool| {
            div()
                .id(id)
                .flex()
                .flex_none()
                .items_center()
                .h(px(36.))
                .rounded_full()
                .bg(s.hauch(if an { 0.32 } else { 0.10 }))
                .when(s.kontrast, |d| d.border_1().border_color(if an { s.accent } else { s.ink }))
        };
        let griff = |id: ElementId, an: bool| {
            Button::new(id)
                .role(Role::Tab)
                .aria_selected(an)
                .schrift(SCHRIFT_BUTTON)
                .flex()
                .items_center()
                .gap(px(ABSTAND_S))
                .h_full()
                .pl(px(ABSTAND_L))
                .rounded_full()
                .text_color(s.ink)
                .focus_visible(move |b| ring(b, s.surface, s.accent))
        };
        let liste = huelle("fern-tab-liste".into(), vorn.is_none()).child(
            griff("fern-liste".into(), vorn.is_none())
                .accessibility_label(t!("Alle Rechner"))
                .pr(px(ABSTAND_L))
                .child(t!("Alle Rechner"))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.fern.vorn = None;
                    this.fern.verstecken();
                    this.fokus.focus(window, cx);
                    cx.notify();
                })),
        );
        let reiter = self.fern.sitzungen.iter().map(|x| {
            let (nr, an) = (x.nr, vorn == Some(x.nr));
            let (farbe, stand) = x.stand.zeigt(s);
            huelle(("fern-tab", nr).into(), an)
                .on_mouse_down(MouseButton::Middle, cx.listener(move |this, _, window, cx| this.reiter_zu(nr, window, cx)))
                .child(
                    griff(("fern-reiter", nr).into(), an)
                        .accessibility_label(format!("{}, {stand}", x.titel))
                        .child(farbpunkt(farbe))
                        .child(div().max_w(px(180.)).truncate().child(x.titel.clone()))
                        .on_click(cx.listener(move |this, _, window, cx| this.reiter_nach_vorn(nr, window, cx))),
                )
                .child(
                    Button::new(("fern-x", nr))
                        .accessibility_label(tf!("{} schließen", x.titel))
                        .flex()
                        .flex_none()
                        .items_center()
                        .justify_center()
                        .size(px(24.))
                        .ml(px(ABSTAND_XS))
                        .mr(px(6.))
                        .rounded_full()
                        .text_color(s.soft)
                        .drueber(s, move |b| b.bg(s.hauch(0.24)).text_color(s.ink))
                        .focus_visible(move |b| ring(b, s.surface, s.accent))
                        .child(kleinzeichen(zeichen::WEG, 10.))
                        .tooltip(kurzhilfe(t!("Trennen und schließen")))
                        .on_click(cx.listener(move |this, _, window, cx| this.reiter_zu(nr, window, cx))),
                )
        });
        let da = self
            .fern
            .sitzungen
            .iter()
            .find(|o| Some(o.nr) == vorn && matches!(o.stand, Stand::Da))
            .and_then(|o| o.bild.as_ref()?.bild());
        Some(
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap(px(ABSTAND_S))
                .child(
                    div()
                        .id("fern-reiterleiste")
                        .role(Role::TabList)
                        .aria_label(t!("Offene Rechner"))
                        .flex_1()
                        .min_w_0()
                        .overflow_x_scroll()
                        .flex()
                        .gap(px(ABSTAND_S))
                        .child(liste)
                        .children(reiter),
                )
                .when_some(da, |d, b| {
                    let (entf, voll) = (b.clone(), b);
                    d.child(
                        knopf("fern-entf", t!("Strg+Alt+Entf"), Art::Ruhig, cx)
                            .tasten_bleiben()
                            .on_click(move |_, _, _| entf.strg_alt_entf()),
                    )
                    .child(knopf("fern-voll", t!("Vollbild"), Art::Ruhig, cx).on_click(move |_, _, cx| {
                        // Der Wechsel schickt Nachrichten an unser Fenster, darum erst nach diesem Klick.
                        let b = voll.clone();
                        cx.defer(move |_| b.vollbild(true));
                    }))
                }),
        )
    }

    fn reiter_nach_vorn(&mut self, nr: u64, window: &mut Window, cx: &mut Context<Self>) {
        (self.fern.wortfrage, self.fern.formular, self.fern.vorn) = (None, None, Some(nr));
        if let Some(b) = self.fern.offen(nr).filter(|o| matches!(o.stand, Stand::Da)).and_then(|o| o.bild.clone()) {
            // Erst wenn das Bild wieder zu sehen ist, nimmt Windows den Wechsel an.
            window.on_next_frame(move |window, _| window.on_next_frame(move |_, _| b.fokus()));
        }
        cx.notify();
    }

    /// Schließt einen Reiter. War er vorne, kommt der Nachbar.
    fn reiter_zu(&mut self, nr: u64, window: &mut Window, cx: &mut Context<Self>) {
        let war_vorn = self.fern.vorn == Some(nr);
        let i = self.fern.sitzungen.iter().position(|o| o.nr == nr).unwrap_or(0);
        self.sitzung_weg(nr);
        self.fokus.focus(window, cx);
        let l = &self.fern.sitzungen;
        if war_vorn && let Some(n) = l.get(i.min(l.len().saturating_sub(1))).map(|o| o.nr) {
            self.reiter_nach_vorn(n, window, cx);
        }
        cx.notify();
    }

    /// Links neben dem Bild: alle Rechner, nach Gruppen. Ein Klick öffnet oder holt nach vorn.
    fn baum(&self, s: Stil, window: &Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let suche = self.fern.suche.read(cx).value().to_string();
        let gruppen = deskpulse_kern::fern::gruppen(&self.fern.liste, &suche);
        let mehrere = gruppen.len() > 1 || gruppen.first().is_some_and(|g| !g.0.is_empty());
        div()
            .id("fern-baum")
            .role(Role::Navigation)
            .aria_label(t!("Alle Rechner"))
            .w(px(232.))
            .flex_none()
            .h_full()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(ABSTAND_S))
            .child(eingabefeld(&self.fern.suche, window, cx).flex_none())
            .children(gruppen.into_iter().enumerate().map(|(i, (name, l))| {
                let titel = if name.is_empty() { t!("Ohne Gruppe").to_string() } else { name.to_string() };
                div()
                    .flex()
                    .flex_none()
                    .flex_col()
                    .when(mehrere, |d| {
                        d.child(satz(("fern-baumgruppe", i), titel, SCHRIFT_SMALL, s.soft).px(px(ABSTAND_S)).py(px(ABSTAND_XS)))
                    })
                    .children(l.into_iter().map(|r| {
                        let nr = r.nr;
                        let an = self.fern.vorn == Some(nr);
                        Button::new(("fern-ast", nr))
                            .accessibility_label(tf!("{} öffnen", r.titel()))
                            .flex()
                            .items_center()
                            .justify_start()
                            .gap(px(ABSTAND_S))
                            .w_full()
                            .h(px(36.))
                            .px(px(ABSTAND_S))
                            .rounded(px(ECKE_FIELD))
                            .text_color(s.ink)
                            .when(an, |b| b.bg(s.hauch(0.24)))
                            .drueber(s, move |b| b.bg(s.hauch(0.16)))
                            .focus_visible(move |b| ring(b, s.surface, s.accent))
                            .child(kleinzeichen(super::fern::bildchen(r.art), 15.).text_color(s.soft))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_left()
                                    .schrift(SCHRIFT_BODY)
                                    .truncate()
                                    .child(r.titel().to_string()),
                            )
                            .children(self.fern.sitzungen.iter().find(|o| o.nr == nr).map(|o| farbpunkt(o.stand.zeigt(s).0)))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                if this.fern.sitzungen.iter().any(|o| o.nr == nr) {
                                    this.reiter_nach_vorn(nr, window, cx);
                                } else {
                                    this.fern_oeffnen(nr, window, cx);
                                }
                            }))
                    }))
            }))
    }

    /// Die geöffnete Sitzung statt der Liste. Ohne offene Sitzung kommt nichts.
    pub(super) fn sitzung_zeigen(&self, breite: f32, s: Stil, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let vorn = self.fern.vorn?;
        let o = self.fern.sitzungen.iter().find(|o| o.nr == vorn)?;
        // Was nicht vorne ist, macht Pause.
        for x in self.fern.sitzungen.iter().filter(|x| x.nr != vorn || !matches!(x.stand, Stand::Da)) {
            if let Some(b) = &x.bild {
                b.zeigen(false);
            }
        }
        let flaeche = div()
            .id("fern-bild")
            .role(Role::Group)
            .aria_label(tf!("Bild von {}. Strg+Alt+Pos1 holt die Tastatur zurück.", o.titel))
            .flex_1()
            .h_full()
            .rounded(px(ECKE_ROW))
            .bg(s.surface);
        let flaeche = match (&o.stand, &o.bild) {
            (Stand::Da, Some(b)) => {
                let (b, sichtbar) = (b.clone(), !self.verdeckt);
                b.grund(grundfarbe(s.ground));
                flaeche.child(
                    canvas(
                        move |ort, window, cx| {
                            let f = window.scale_factor();
                            let r = |x: Pixels| (x.as_f32() * f).round() as i32;
                            let platz =
                                RECT { left: r(ort.left()), top: r(ort.top()), right: r(ort.right()), bottom: r(ort.bottom()) };
                            cx.defer(move |_| {
                                b.platzieren(platz);
                                b.zeigen(sichtbar);
                            });
                        },
                        |_, _, _, _| (),
                    )
                    .size_full(),
                )
            }
            (Stand::Fragt { abdruck, alt, .. }, _) => {
                let riskant = alt.is_some();
                let zeile = |id: &'static str, name: &'static str, t: &str| {
                    div()
                        .child(div().schrift(SCHRIFT_SMALL).text_color(s.soft).child(name))
                        .child(satz(id, t.replace(':', " "), SCHRIFT_SECONDARY, s.ink).font_family("Consolas").max_w(px(400.)))
                };
                let (titel, text) = if riskant {
                    (
                        tf!("Achtung, {} hat sich geändert", o.titel),
                        t!(
                            "Er zeigt ein anderes Zertifikat als beim letzten Mal. Hat dort niemand etwas erneuert, verbinde dich nicht. Dein Passwort wurde nicht gesendet."
                        ),
                    )
                } else {
                    (
                        tf!("Ist das {}?", o.titel),
                        t!(
                            "Windows kennt das Zertifikat nicht. Bei PCs ohne Firmennetz ist das normal. Dein Passwort geht erst danach hinaus."
                        ),
                    )
                };
                flaeche.p(px(ABSTAND_XL)).overflow_y_scroll().child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(ABSTAND_M))
                        .child(ueberschrift("fern-vertrauen", titel, SCHRIFT_CARD_TITLE, 2))
                        .child(satz("fern-vertrauen-text", text, SCHRIFT_BODY, s.soft).max_w(px(720.)))
                        .children(alt.as_ref().map(|t| zeile("fern-alt", t!("Bisher"), t)))
                        .child(zeile("fern-neu", if riskant { t!("Jetzt") } else { t!("Fingerabdruck") }, abdruck))
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .gap(px(10.))
                                .child(
                                    knopf("fern-nicht", t!("Nicht verbinden"), Art::Ruhig, cx)
                                        .on_click(cx.listener(move |this, _, _, cx| this.vertrauen(vorn, false, cx))),
                                )
                                .child(
                                    knopf(
                                        "fern-ja",
                                        if riskant { t!("Trotzdem vertrauen") } else { t!("Vertrauen") },
                                        if riskant { Art::Riskant } else { Art::Voll },
                                        cx,
                                    )
                                    .on_click(cx.listener(move |this, _, _, cx| this.vertrauen(vorn, true, cx))),
                                ),
                        ),
                )
            }
            (Stand::Zu(text), _) => flaeche.p(px(ABSTAND_XL)).child(
                div()
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap(px(ABSTAND_M))
                    .child(satz("fern-zu", text.clone(), SCHRIFT_BODY, s.ink).max_w(px(720.)))
                    .child(knopf("fern-nochmal", t!("Neu verbinden"), Art::Voll, cx).on_click(cx.listener(
                        move |this, _, window, cx| {
                            if let Some(r) = this.fern.liste.iter().find(|r| r.nr == vorn).cloned() {
                                this.sitzung_oeffnen(r, window, cx);
                            }
                        },
                    ))),
            ),
            _ => flaeche.p(px(ABSTAND_XL)).child(satz("fern-laeuft", t!("Verbindung wird aufgebaut."), SCHRIFT_BODY, s.soft)),
        };
        Some(
            div()
                .on_any_mouse_down(cx.listener(|this, _, window, _| this.tastatur_her(window)))
                .size_full()
                .flex()
                .flex_col()
                .gap(px(ABSTAND_S))
                .px(px(4.))
                .pb(px(ABSTAND_M))
                .children(self.reiterleiste(s, cx))
                .children(
                    self.fern.meldung.clone().filter(|m| m.1).map(|(t, _)| satz("fern-warnung", t, SCHRIFT_SECONDARY, s.alert)),
                )
                .child(
                    div()
                        .flex()
                        .flex_1()
                        .min_h_0()
                        .gap(px(ABSTAND_M))
                        // Auf schmalen Fenstern gehört der Platz dem Bild.
                        .when(breite >= 860., |d| d.child(self.baum(s, window, cx)))
                        .child(flaeche.min_w_0()),
                )
                .into_any_element(),
        )
    }
}

/// Windows zählt die Farben andersherum: Blau, Grün, Rot.
fn grundfarbe(f: Hsla) -> u32 {
    let f = Rgba::from(f);
    let b = |x: f32| (x.clamp(0., 1.) * 255.).round() as u32;
    b(f.b) << 16 | b(f.g) << 8 | b(f.r)
}
