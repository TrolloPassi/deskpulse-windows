//! Die Karte „Signaturen“ in den Einstellungen.

use crate::{
    datei, draussen,
    feld::{self, Gestalter, Zutat},
    mail::MailSeite,
    stil::{px, *},
    teile::*,
};
use deskpulse_kern::{
    gestalt::{self, Stil as Art_},
    signatur::{self, Bild, LOGO, LOGO_BREITE, Signatur, Signaturen, VIELE, Vorgabe},
    t,
};
use gpui_kit::{
    base::{
        Button,
        input::{
            IndentInline, InputAccessibility, InputEditsEvent, InputEvent, InputState, OutdentInline, Paste, Redo, Textarea,
            TextareaState, Undo,
        },
    },
    prelude::*,
    *,
};
use std::{ops::Range, path::PathBuf, sync::Arc, time::Duration};

const LEISTE: [(&str, &str, &str, &str, Art_); 3] = [
    ("sig-fett", zeichen::FETT, "Fett", "Strg+B", Art_::Fett),
    ("sig-kursiv", zeichen::KURSIV, "Kursiv", "Strg+I", Art_::Kursiv),
    ("sig-unterstrichen", zeichen::UNTERSTRICHEN, "Unterstrichen", "Strg+U", Art_::Unterstrichen),
];
const FARBEN: [(&str, &str, Art_); 3] =
    [("sig-rot", "Rot", Art_::Rot), ("sig-gruen", "Grün", Art_::Gruen), ("sig-blau", "Blau", Art_::Blau)];
/// Breiter zeigt es kein Mailprogramm auf dem Handy.
const LOGO_SPANNE: Range<u32> = 32..601;

/// An den Signaturen hat sich etwas geändert.
pub struct SignaturenNeu(pub Signaturen);

impl EventEmitter<SignaturenNeu> for SignaturKarte {}

#[derive(Clone)]
pub enum Tun {
    /// Unter Mails aus diesem Postfach. Beim zweiten geht es um Antworten.
    Vorgabe(String, bool, Option<u32>),
}

/// Die Signatur, an der man gerade schreibt.
struct Offen {
    nr: u32,
    name: Entity<InputState>,
    text: Entity<TextareaState>,
    gestalter: Gestalter,
    /// Auch die, die nicht mehr im Text stehen. Rückgängig holt sie zurück.
    bilder: Vec<(Bild, Arc<Image>)>,
    /// Wo ein Link hin soll, und wohin er führt.
    link: Option<(Range<usize>, Entity<InputState>, Subscription)>,
    _abos: Vec<Subscription>,
}

pub struct SignaturKarte {
    fokus: FocusHandle,
    alle: Signaturen,
    pub mail: Option<WeakEntity<MailSeite>>,
    offen: Option<Offen>,
    /// „Löschen“ fragt einmal nach.
    fragt: bool,
    /// Was zuletzt war, und ob es ein Fehler ist.
    meldung: Option<(String, bool)>,
    menue: Option<Menue<Tun>>,
    holt: bool,
    wartet: Option<Task<()>>,
}

impl MitMenue<Tun> for SignaturKarte {
    fn menue(&mut self) -> &mut Option<Menue<Tun>> {
        &mut self.menue
    }
    fn menue_tun(&mut self, tun: Tun, _: &mut Window, cx: &mut Context<Self>) {
        let Tun::Vorgabe(postfach, antwort, nr) = tun;
        self.alle.vorgeben(&postfach, antwort, nr);
        self.melden_neu(cx);
    }
}

fn anzeige(b: &Bild) -> Arc<Image> {
    let art = match signatur::bildart(&b.daten) {
        Some("jpeg") => ImageFormat::Jpeg,
        Some("gif") => ImageFormat::Gif,
        _ => ImageFormat::Png,
    };
    Arc::new(Image::from_bytes(art, b.daten.to_vec()))
}

/// Das Logo aus einer Datei, oder warum es nicht geht.
fn logo_lesen(pfad: &std::path::Path) -> Result<Vec<u8>, &'static str> {
    let gross = std::fs::metadata(pfad).map_err(|_| t!("Dieses Bild lässt sich nicht lesen."))?.len();
    if gross > LOGO as u64 {
        return Err(t!("Das Bild ist größer als 1 MB. Es ginge mit jeder Mail hinaus, nimm ein kleineres."));
    }
    std::fs::read(pfad).map_err(|_| t!("Dieses Bild lässt sich nicht lesen."))
}

/// Was Outlook auf diesem PC liegen hat, und wie viele Bilder darin nicht mitkommen.
fn aus_outlook() -> (Vec<Signatur>, usize) {
    let (mut aus, mut fehlen) = (vec![], 0);
    let Some(wo) = std::env::var_os("APPDATA").filter(|_| !crate::nutzer::laeuft()) else { return (aus, 0) };
    // Ein deutsches Outlook nennt den Ordner manchmal anders.
    for ordner in ["Signatures", "Signaturen"].map(|n| PathBuf::from(&wo).join("Microsoft").join(n)) {
        let mut dateien: Vec<PathBuf> = std::fs::read_dir(&ordner).into_iter().flatten().flatten().map(|d| d.path()).collect();
        dateien.retain(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("htm") || e.eq_ignore_ascii_case("html")));
        dateien.sort();
        for p in dateien.into_iter().take(VIELE) {
            let klein = |p: &PathBuf, hoechstens: u64| std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.len() <= hoechstens);
            let (true, Some(name)) = (klein(&p, 4 << 20), p.file_stem()) else { continue };
            let Ok(daten) = std::fs::read(&p) else { continue };
            let holen = |q: &str| {
                let bild = ordner.join(q);
                klein(&bild, LOGO as u64).then(|| std::fs::read(bild).ok()).flatten()
            };
            let (s, f) = signatur::aus_outlook(&name.to_string_lossy(), &daten, holen);
            if !s.text.trim().is_empty() {
                aus.push(s);
                fehlen += f;
            }
        }
    }
    (aus, fehlen)
}

impl SignaturKarte {
    pub fn neu(alle: Signaturen, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut k = Self {
            fokus: cx.focus_handle(),
            alle,
            mail: None,
            offen: None,
            fragt: false,
            meldung: None,
            menue: None,
            holt: false,
            wartet: None,
        };
        let erste = k.alle.liste.first().map(|s| s.nr);
        k.oeffnen(erste, window, cx);
        k
    }

    fn oeffnen(&mut self, nr: Option<u32>, window: &mut Window, cx: &mut Context<Self>) {
        self.merken(cx);
        (self.fragt, self.offen) = (false, None);
        cx.notify();
        let Some(s) = nr.and_then(|n| self.alle.eine(n)).cloned() else { return };
        let name = eingabe(t!("Name der Signatur"), &s.name, t!("Zum Beispiel Firma"), window, cx);
        let text = cx.new(|cx| {
            let pause = Duration::from_millis(800);
            let mut t = TextareaState::new(window, cx)
                .undo_group_interval(pause)
                .placeholder(t!("Viele Grüße\nDein Name"))
                .default_value(s.text.clone());
            t.set_accessibility(InputAccessibility::new(Some(Role::MultilineTextInput)).with_label(Some(t!("Signatur").into())));
            feld::mit_menue(&mut t, cx);
            feld::zutat_setzen(&mut t, &Zutat { marken: s.gestalt.clone(), links: s.links.clone(), signatur: None }, cx);
            t
        });
        feld::pruefen(&text, cx);
        let abos = vec![
            cx.subscribe(&name, |this, _, e: &InputEvent, cx| {
                if matches!(e, InputEvent::Change) {
                    this.gleich_merken(cx);
                }
            }),
            cx.subscribe_in(&text, window, |this, _, e: &InputEditsEvent, window, cx| {
                if let Some(o) = &mut this.offen {
                    // Die Stelle dafür stimmt nach dem Tippen nicht mehr.
                    o.link = None;
                    o.gestalter.getippt(&o.text.clone(), e, window, cx);
                }
                this.meldung = None;
                this.gleich_merken(cx);
            }),
            cx.observe(&text, |this, _, cx| {
                if let Some(o) = &mut this.offen
                    && o.gestalter.nachsehen(&o.text, cx)
                {
                    cx.notify();
                }
            }),
        ];
        let bilder = s.bilder.iter().map(|b| (b.clone(), anzeige(b))).collect();
        self.offen = Some(Offen { nr: s.nr, name, text, gestalter: Gestalter::default(), bilder, link: None, _abos: abos });
    }

    /// Nicht bei jedem Buchstaben auf die Platte.
    fn gleich_merken(&mut self, cx: &mut Context<Self>) {
        self.wartet = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(600)).await;
            let _ = this.update(cx, |this, cx| this.merken(cx));
        }));
        cx.notify();
    }

    fn melden_neu(&mut self, cx: &mut Context<Self>) {
        cx.emit(SignaturenNeu(self.alle.clone()));
        cx.notify();
    }

    fn merken(&mut self, cx: &mut Context<Self>) {
        self.wartet = None;
        if self.stand(cx) {
            self.melden_neu(cx);
        }
    }

    /// Nimmt, was in den Feldern steht. Sagt, ob sich etwas geändert hat.
    fn stand(&mut self, cx: &App) -> bool {
        let Some(o) = &self.offen else { return false };
        let z = feld::zutat(o.text.read(cx));
        let text = o.text.read(cx).value().to_string();
        let name = o.name.read(cx).value().trim().to_string();
        let Some(s) = self.alle.eine_mut(o.nr) else { return false };
        let da = |b: &&(Bild, _)| text.contains(&gestalt::platzhalter(&b.0.name));
        let neu = Signatur {
            nr: s.nr,
            // Ohne Namen fände man sie im Menü nicht.
            name: if name.is_empty() { s.name.clone() } else { name },
            gestalt: z.marken,
            links: z.links,
            bilder: o.bilder.iter().filter(da).map(|(b, _)| b.clone()).collect(),
            text,
        };
        let anders = *s != neu;
        *s = neu;
        anders
    }

    /// Alles, wie es gerade dasteht, auch wenn die App gleich zugeht.
    pub fn fertig(&mut self, cx: &App) -> Signaturen {
        self.stand(cx);
        self.alle.clone()
    }

    fn neue(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.merken(cx);
        self.meldung = None;
        match self.alle.dazu(Signatur { name: t!("Neue Signatur").into(), ..Signatur::default() }) {
            Some(nr) => {
                self.melden_neu(cx);
                self.oeffnen(Some(nr), window, cx);
                if let Some(o) = &self.offen {
                    o.name.update(cx, |f, cx| {
                        f.focus(window, cx);
                        f.set_selected_range(0..f.value().len(), cx);
                    });
                }
            }
            None => self.sagen(t!("Mehr Signaturen passen nicht ins Menü. Lösch erst eine.").into(), true, cx),
        }
    }

    fn sagen(&mut self, text: String, fehler: bool, cx: &mut Context<Self>) {
        self.meldung = Some((text, fehler));
        cx.notify();
    }

    fn holen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.holt, true) {
            return;
        }
        self.meldung = None;
        let da = cx.background_spawn(async move { aus_outlook() });
        cx.spawn_in(window, async move |this, cx| {
            let (neue, fehlen) = da.await;
            let _ = this.update_in(cx, |this, window, cx| this.geholt(neue, fehlen, window, cx));
        })
        .detach();
        cx.notify();
    }

    fn geholt(&mut self, neue: Vec<Signatur>, fehlen: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.holt = false;
        self.merken(cx);
        // Wer zweimal drückt, will sie nicht doppelt.
        let da = |s: &Signatur, alle: &Signaturen| {
            alle.liste.iter().any(|a| a.fertig().text == s.text && a.name.to_lowercase().starts_with(&s.name.to_lowercase()))
        };
        let mut nummern = vec![];
        for s in neue {
            if !da(&s, &self.alle) {
                nummern.extend(self.alle.dazu(s));
            }
        }
        if let Some(erste) = nummern.first() {
            self.melden_neu(cx);
            self.oeffnen(Some(*erste), window, cx);
        }
        let fehlen = if nummern.is_empty() { 0 } else { fehlen };
        self.sagen(signatur::uebernommen(nummern.len(), fehlen), false, cx);
    }

    fn loeschen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !std::mem::replace(&mut self.fragt, true) {
            return cx.notify();
        }
        let Some(o) = self.offen.take() else { return };
        self.wartet = None;
        self.alle.weg(o.nr);
        self.melden_neu(cx);
        let naechste = self.alle.liste.first().map(|s| s.nr);
        self.oeffnen(naechste, window, cx);
        self.fokus.focus(window, cx);
    }

    fn gestalten(&mut self, stil: Art_, window: &mut Window, cx: &mut Context<Self>) {
        let Some(o) = &mut self.offen else { return };
        o.gestalter.gestalten(&o.text.clone(), stil, window, cx);
        self.gleich_merken(cx);
    }

    fn schritt(&mut self, zurueck: bool, cx: &mut Context<Self>) {
        let Some(o) = &mut self.offen else { return };
        if o.gestalter.schritt(&o.text.clone(), zurueck, cx) {
            cx.stop_propagation();
        }
        self.gleich_merken(cx);
    }

    /// Öffnet die Zeile, in der steht, wohin ein Link führt.
    fn link_fragen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(o) = &self.offen else { return };
        let f = o.text.read(cx);
        let wahl = f.selected_range();
        let da = feld::zutat(f).links.into_iter().find(|l| l.ort.start <= wahl.start && wahl.end <= l.ort.end);
        let (ort, ziel) = match da {
            Some(l) => (l.ort, l.ziel),
            None if wahl.is_empty() => {
                return self.sagen(t!("Markier erst das Wort, das zum Link werden soll.").into(), true, cx);
            }
            None => {
                let text = f.value();
                (wahl.clone(), text.get(wahl).and_then(gestalt::ziel).unwrap_or_default())
            }
        };
        let e = eingabe(t!("Wohin der Link führt"), &ziel, "https://firma.example", window, cx);
        e.update(cx, |e, cx| e.focus(window, cx));
        let abo = cx.subscribe_in(&e, window, |this, _, e: &InputEvent, window, cx| {
            if matches!(e, InputEvent::PressEnter { .. }) {
                this.link_setzen(true, window, cx);
            }
        });
        self.meldung = None;
        if let Some(o) = &mut self.offen {
            o.link = Some((ort, e, abo));
        }
        cx.notify();
    }

    fn link_setzen(&mut self, an: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(o) = &mut self.offen else { return };
        let Some((ort, e, _)) = &o.link else { return };
        let ziel = gestalt::ziel(&e.read(cx).value());
        if an && ziel.is_none() {
            return self.sagen(
                t!("Das ist keine Adresse für einen Link. Schreib sie so: https://firma.example").into(),
                true,
                cx,
            );
        }
        let (text, ort) = (o.text.clone(), ort.clone());
        o.link = None;
        o.gestalter.link(&text, ort, ziel.filter(|_| an), cx);
        text.update(cx, |f, cx| f.focus(window, cx));
        self.meldung = None;
        self.gleich_merken(cx);
    }

    fn logo_waehlen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(nr) = self.offen.as_ref().map(|o| o.nr) else { return };
        let was = PathPromptOptions { files: true, directories: false, multiple: false, prompt: None };
        let frage = draussen::waehlen(was, cx);
        cx.spawn_in(window, async move |this, cx| {
            let Some(p) = frage.await.and_then(|p| p.into_iter().next()) else { return };
            let daten = cx.background_spawn(async move { logo_lesen(&p) }).await;
            let _ = this.update_in(cx, |this, window, cx| this.logo_da(nr, daten, window, cx));
        })
        .detach();
    }

    fn logo_da(&mut self, nr: u32, daten: Result<Vec<u8>, &'static str>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(o) = self.offen.as_mut().filter(|o| o.nr == nr) else { return };
        let daten = match daten {
            Ok(d) if d.len() <= LOGO => d,
            Ok(_) => {
                let text = t!("Das Bild ist größer als 1 MB. Es ginge mit jeder Mail hinaus, nimm ein kleineres.");
                return self.sagen(text.into(), true, cx);
            }
            Err(f) => return self.sagen(f.into(), true, cx),
        };
        let Some(art) = signatur::bildart(&daten) else {
            return self.sagen(t!("Als Logo geht nur ein Bild als PNG, JPG oder GIF.").into(), true, cx);
        };
        let alle: Vec<Bild> = o.bilder.iter().map(|(b, _)| b.clone()).collect();
        let breite = signatur::bildbreite(&daten).map_or(LOGO_BREITE, |b| b.min(LOGO_BREITE));
        let b = Bild { name: signatur::logoname(&alle, art), daten: Arc::new(daten), breite: Some(breite) };
        let platz = gestalt::platzhalter(&b.name);
        o.bilder.push((b.clone(), anzeige(&b)));
        o.text.clone().update(cx, |f, cx| {
            f.focus(window, cx);
            f.replace(platz, window, cx);
        });
        self.meldung = None;
        self.gleich_merken(cx);
    }

    /// Ein kopiertes Bild wird zum Logo. Text geht wie immer ins Feld.
    fn einfuegen(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(nr) = self.offen.as_ref().map(|o| o.nr) else { return false };
        let da = datei::kopiert(cx);
        if da.is_none() {
            return false;
        }
        let daten = cx.background_spawn(async move {
            match da {
                Some(datei::Kopiert::Dateien(d)) => logo_lesen(d.first().ok_or(t!("Dieses Bild lässt sich nicht lesen."))?),
                Some(datei::Kopiert::Bild(b)) => {
                    let p = datei::bild_ablegen(&b, "Logo.png").map_err(|_| t!("Dieses Bild lässt sich nicht lesen."))?;
                    let daten = logo_lesen(&p);
                    datei::kopie_weg(&p);
                    daten
                }
                None => Err(""),
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            let daten = daten.await;
            let _ = this.update_in(cx, |this, window, cx| this.logo_da(nr, daten, window, cx));
        })
        .detach();
        true
    }

    fn logo_groesse(&mut self, i: usize, groesser: bool, cx: &mut Context<Self>) {
        let Some((b, _)) = self.offen.as_mut().and_then(|o| o.bilder.get_mut(i)) else { return };
        let jetzt = b.breite.or_else(|| signatur::bildbreite(&b.daten)).unwrap_or(LOGO_BREITE);
        let neu = if groesser { jetzt * 5 / 4 } else { jetzt * 4 / 5 };
        b.breite = Some(neu.clamp(LOGO_SPANNE.start, LOGO_SPANNE.end - 1));
        self.gleich_merken(cx);
    }

    fn logo_weg(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(o) = &self.offen else { return };
        let Some((b, _)) = o.bilder.get(i) else { return };
        let platz = gestalt::platzhalter(&b.name);
        o.text.clone().update(cx, |f, cx| {
            if let Some(i) = f.value().find(&platz) {
                f.set_selected_range(i..i + platz.len(), cx);
                f.replace("", window, cx);
            }
            f.focus(window, cx);
        });
    }

    fn liste(&self, s: Stil, cx: &mut Context<Self>) -> Div {
        let offen = self.offen.as_ref().map(|o| o.nr);
        div().flex().flex_col().gap(px(2.)).children(self.alle.liste.iter().map(|x| {
            let (an, nr) = (offen == Some(x.nr), x.nr);
            Button::new(("signatur", x.nr as usize))
                .accessibility_label(x.name.clone())
                .aria_selected(an)
                .flex()
                .items_center()
                .justify_start()
                .min_h(px(34.))
                .px(px(10.))
                .rounded(px(9.))
                .text_color(if an && s.kontrast { s.on_solid } else { s.ink })
                .when(an, |b| b.bg(if s.kontrast { s.solid } else { s.hauch(0.16) }))
                .when(!an, |b| b.drueber(s, move |b| b.bg(s.hauch(0.10))))
                .focus_visible(move |b| ring(b, s.surface, s.accent))
                .child(div().min_w_0().truncate().schrift(SCHRIFT_BODY).child(x.name.clone()))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.meldung = None;
                    this.oeffnen(Some(nr), window, cx)
                }))
        }))
    }

    fn leiste(&self, o: &Offen, s: Stil, cx: &mut Context<Self>) -> Div {
        let stile = o.gestalter.stile;
        let schalter = |an: bool| if an { Toggled::True } else { Toggled::False };
        let farbe = |art| feld::farbe(art, s);
        div()
            .flex()
            .flex_none()
            .flex_wrap()
            .items_center()
            .p(px(ABSTAND_XS))
            .border_b_1()
            .border_color(s.hairline)
            .children(LEISTE.map(|(id, z, name, taste, art)| {
                let an = stile[art as usize];
                leisten_knopf(id, z, t!(name), t!(taste), false, an, cx)
                    .role(Role::Switch)
                    .aria_toggled(schalter(an))
                    .on_click(cx.listener(move |this, _, window, cx| this.gestalten(art, window, cx)))
            }))
            .child(trenner(s))
            .children(FARBEN.map(|(id, name, art)| {
                let an = stile[art as usize];
                Button::new(id)
                    .accessibility_label(t!(name))
                    .role(Role::Switch)
                    .aria_toggled(schalter(an))
                    .tooltip(kurzhilfe(t!(name)))
                    .size(px(32.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(8.))
                    .when(an, |b| b.bg(s.hauch(0.24)))
                    .drueber(s, move |b| b.bg(s.hauch(0.16)))
                    .focus_visible(move |b| ring(b, s.surface, s.accent))
                    .child(farbpunkt(farbe(art)).size(px(14.)))
                    .on_click(cx.listener(move |this, _, window, cx| this.gestalten(art, window, cx)))
            }))
            .child(trenner(s))
            .child(
                leisten_knopf("sig-link", zeichen::VERKNUEPFEN, t!("Link"), t!("Strg+K"), false, o.link.is_some(), cx)
                    .on_click(cx.listener(|this, _, window, cx| this.link_fragen(window, cx))),
            )
            .child(
                leisten_knopf("sig-logo", zeichen::BILD, t!("Logo"), "", true, false, cx)
                    .on_click(cx.listener(|this, _, window, cx| this.logo_waehlen(window, cx))),
            )
    }

    fn feld(&self, o: &Offen, s: Stil, window: &Window, cx: &mut Context<Self>) -> Div {
        let aktiv = o.text.focus_handle(cx).is_focused(window);
        div()
            .flex()
            .flex_col()
            .rounded(px(ECKE_FIELD))
            .bg(s.ground)
            .when(s.kontrast, |d| d.border_1().border_color(s.ink))
            .when(aktiv, |d| d.shadow(ringschatten(s.surface, s.accent)))
            .child(self.leiste(o, s, cx))
            .child(
                div()
                    .h(px(150.))
                    .p(px(ABSTAND_M))
                    .schrift(SCHRIFT_BODY)
                    // Das Textfeld schriebe sonst einen Tabulator, und mit der Tastatur käme niemand mehr heraus.
                    .capture_action(|_: &IndentInline, window, cx| {
                        window.focus_next(cx);
                        cx.stop_propagation();
                    })
                    .capture_action(|_: &OutdentInline, window, cx| {
                        window.focus_prev(cx);
                        cx.stop_propagation();
                    })
                    .capture_action(cx.listener(|this, _: &Undo, _, cx| this.schritt(true, cx)))
                    .capture_action(cx.listener(|this, _: &Redo, _, cx| this.schritt(false, cx)))
                    .capture_action(cx.listener(|this, _: &Paste, window, cx| {
                        if this.einfuegen(window, cx) {
                            cx.stop_propagation();
                        }
                    }))
                    .capture_key_down(cx.listener(|this, e: &KeyDownEvent, window, cx| {
                        let m = e.keystroke.modifiers;
                        if !m.control || m.alt {
                            return;
                        }
                        match (e.keystroke.key.as_str(), m.shift) {
                            ("b", false) | ("f", true) => this.gestalten(Art_::Fett, window, cx),
                            ("i", false) | ("k", true) => this.gestalten(Art_::Kursiv, window, cx),
                            ("u", _) => this.gestalten(Art_::Unterstrichen, window, cx),
                            ("k", false) => this.link_fragen(window, cx),
                            _ => return,
                        }
                        cx.stop_propagation();
                    }))
                    .child(div().size_full().child(Textarea::new(&o.text))),
            )
    }

    /// So kommt sie an, mit Logo in der eingestellten Breite.
    fn vorschau(&self, o: &Offen, s: Stil, cx: &App) -> Option<Stateful<Div>> {
        let f = o.text.read(cx);
        let (text, z) = (f.value(), feld::zutat(f));
        if text.trim().is_empty() {
            return None;
        }
        let stelle = |von: usize, teil: &str| {
            let im = |ort: &Range<usize>| ort.start.max(von) - von..ort.end.min(von + teil.len()).max(von) - von;
            let links = z.links.iter().map(|l| (im(&l.ort), feld::linkstil(&l.ziel, s)));
            let stile = z.marken.iter().filter(|m| !matches!(m.stil, Art_::Gross | Art_::Klein));
            // Was weiter hinten steht, liegt oben: Ein roter Link kommt auch rot an.
            let alle = links.chain(stile.map(|m| (im(&m.ort), feld::wie(m.stil, s))));
            let bunt = alle.filter(|(o, _)| o.start < o.end).fold(vec![], |da, neu| combine_highlights(da, [neu]).collect());
            StyledText::new(teil.to_string()).with_highlights(bunt)
        };
        let mut ab = 0;
        let zeilen = text.trim_end().split('\n').map(|zeile| {
            let mut d = div().flex().flex_wrap().items_end().min_h(px(20.));
            let ende = ab + zeile.len();
            while ab < ende {
                let rest = &text[ab..ende];
                let bild =
                    o.bilder.iter().filter_map(|b| Some((rest.find(&gestalt::platzhalter(&b.0.name))?, b))).min_by_key(|b| b.0);
                let bis = bild.as_ref().map_or(rest.len(), |(i, _)| *i);
                if bis > 0 {
                    d = d.child(stelle(ab, &rest[..bis]));
                }
                ab += bis;
                if let Some((_, (b, i))) = bild {
                    let breit = b.breite.or_else(|| signatur::bildbreite(&b.daten)).unwrap_or(LOGO_BREITE);
                    d = d.child(img(ImageSource::Image(i.clone())).w(px(breit as f32)).max_w_full());
                    ab += gestalt::platzhalter(&b.name).len();
                }
            }
            ab = ende + 1;
            d
        });
        let zeilen: Vec<_> = zeilen.collect();
        Some(
            div()
                .id("signatur-vorschau")
                .role(Role::Group)
                .aria_label(t!("So kommt sie an"))
                .p(px(ABSTAND_M))
                .rounded(px(ECKE_FIELD))
                .bg(s.ground)
                .when(s.kontrast, |d| d.border_1().border_color(s.ink))
                .schrift(SCHRIFT_BODY)
                .text_color(s.ink)
                .overflow_hidden()
                .children(zeilen),
        )
    }

    fn bearbeiten(&self, o: &Offen, s: Stil, window: &Window, cx: &mut Context<Self>) -> Div {
        let text = o.text.read(cx).value();
        let klein = |id: ElementId, name: &'static str, cx: &App| knopf(id, name, Art::Ruhig, cx).h(px(28.)).px(px(10.));
        let logos: Vec<_> = o
            .bilder
            .iter()
            .enumerate()
            .filter(|(_, (b, _))| text.contains(&gestalt::platzhalter(&b.name)))
            .map(|(i, (b, _))| {
                let breite = b.breite.or_else(|| signatur::bildbreite(&b.daten)).unwrap_or(LOGO_BREITE);
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(ABSTAND_S))
                    .child(satz(("logo", i), b.name.clone(), SCHRIFT_SECONDARY, s.soft).flex_1().min_w_0().truncate())
                    .when(breite > LOGO_SPANNE.start, |d| {
                        d.child(
                            klein(("logo-kleiner", i).into(), t!("Kleiner"), cx)
                                .on_click(cx.listener(move |this, _, _, cx| this.logo_groesse(i, false, cx))),
                        )
                    })
                    .when(breite < LOGO_SPANNE.end - 1, |d| {
                        d.child(
                            klein(("logo-groesser", i).into(), t!("Größer"), cx)
                                .on_click(cx.listener(move |this, _, _, cx| this.logo_groesse(i, true, cx))),
                        )
                    })
                    .child(
                        klein(("logo-weg", i).into(), t!("Entfernen"), cx)
                            .on_click(cx.listener(move |this, _, window, cx| this.logo_weg(i, window, cx))),
                    )
            })
            .collect();
        let link = o.link.as_ref().map(|(_, e, _)| {
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(ABSTAND_S))
                .child(eingabefeld(e, window, cx).bg(s.ground).flex_1().min_w(px(240.)))
                .child(
                    knopf("link-ja", t!("Verlinken"), Art::Ruhig, cx)
                        .on_click(cx.listener(|this, _, window, cx| this.link_setzen(true, window, cx))),
                )
                .child(
                    knopf("link-nein", t!("Kein Link"), Art::Schlicht, cx)
                        .on_click(cx.listener(|this, _, window, cx| this.link_setzen(false, window, cx))),
                )
        });
        let vorschau = self.vorschau(o, s, cx);
        div()
            .flex_1()
            .min_w(px(260.))
            .flex()
            .flex_col()
            .gap(px(ABSTAND_S))
            .child(eingabefeld(&o.name, window, cx).bg(s.ground))
            .child(self.feld(o, s, window, cx))
            .children(link)
            .children(logos)
            .children(vorschau.map(|v| {
                let titel = satz("vorschau-titel", t!("So kommt sie an"), SCHRIFT_SMALL, s.soft);
                div().flex().flex_col().gap(px(ABSTAND_XS)).child(titel).child(v)
            }))
            .child(
                div().flex().child(
                    knopf(
                        "signatur-weg",
                        if self.fragt { t!("Wirklich löschen") } else { t!("Löschen") },
                        if self.fragt { Art::Riskant } else { Art::Ruhig },
                        cx,
                    )
                    .on_click(cx.listener(|this, e: &ClickEvent, window, cx| {
                        if e.click_count() < 2 {
                            this.loeschen(window, cx);
                        }
                    })),
                ),
            )
    }

    fn vorgaben(&self, s: Stil, cx: &mut Context<Self>) -> Div {
        let mut da = self.mail.as_ref().and_then(|m| m.upgrade()).map_or_else(Vec::new, |m| m.read(cx).eigene_adressen());
        da.retain(|a| !a.is_empty());
        let eigene = |a: &str| self.alle.vorgaben.iter().any(|v| v.postfach.eq_ignore_ascii_case(a));
        // Hat jemand nur ein Postfach, gilt die Wahl auch für alle, die später dazukommen.
        let zeilen: Vec<(String, String)> = match da.as_slice() {
            [] => vec![(t!("Alle Postfächer").into(), String::new())],
            [a] if !eigene(a) => vec![(a.clone(), String::new())],
            _ => da.iter().map(|a| (a.clone(), a.clone())).chain([(t!("Alle anderen").into(), String::new())]).collect(),
        };
        let knoepfe = |i: usize, postfach: &str, wer: &str, cx: &mut Context<Self>| {
            let Vorgabe { neu, antwort, .. } = self.alle.vorgabe(postfach);
            [(false, neu, t!("Neue Mails")), (true, antwort, t!("Antworten und Weiterleiten"))].map(|(zurueck, nr, was)| {
                let name = nr.and_then(|n| self.alle.eine(n)).map_or(t!("Keine").into(), |s| s.name.clone());
                let postfach = postfach.to_string();
                div()
                    .flex_1()
                    .min_w(px(150.))
                    .flex()
                    .flex_col()
                    .gap(px(ABSTAND_XS))
                    .child(div().schrift(SCHRIFT_SMALL).text_color(s.soft).child(was))
                    .child(
                        knopf(("vorgabe", i * 2 + usize::from(zurueck)), "", Art::Schlicht, cx)
                            .accessibility_label(format!("{wer}, {was}: {name}"))
                            .w_full()
                            .bg(s.ground)
                            .rounded(px(ECKE_FIELD))
                            .px(px(ABSTAND_M))
                            .justify_between()
                            .gap(px(ABSTAND_S))
                            .child(div().flex_1().min_w_0().text_left().truncate().child(name))
                            .child(kleinzeichen(zeichen::AUF, 9.).text_color(s.soft))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                // Der Name in den Feldern ist vielleicht neuer als der gemerkte.
                                this.merken(cx);
                                let z = |an: bool| if an { zeichen::HAKEN } else { zeichen::LEER };
                                let je = |s: &Signatur| {
                                    let tun = Tun::Vorgabe(postfach.clone(), zurueck, Some(s.nr));
                                    Punkt::neu(z(nr == Some(s.nr)), s.name.clone(), "", tun)
                                };
                                let mut p: Vec<_> = this.alle.liste.iter().map(je).collect();
                                p.push(Punkt::neu(
                                    z(nr.is_none()),
                                    t!("Keine"),
                                    "",
                                    Tun::Vorgabe(postfach.clone(), zurueck, None),
                                ));
                                this.menue_auf(window.mouse_position(), p, window, cx);
                            })),
                    )
            })
        };
        let zeilen = zeilen.into_iter().enumerate().map(|(i, (wer, postfach))| {
            div()
                .flex()
                .flex_col()
                .gap(px(ABSTAND_XS))
                .child(satz(("vorgabe-fuer", i), wer.clone(), SCHRIFT_BODY, s.ink).truncate())
                .child(div().flex().flex_wrap().gap(px(ABSTAND_S)).children(knoepfe(i, &postfach, &wer, cx)))
        });
        let zeilen: Vec<_> = zeilen.collect();
        div()
            .flex()
            .flex_col()
            .gap(px(ABSTAND_M))
            .child(satz("vorgaben", t!("Welche wo von allein steht"), SCHRIFT_SECONDARY, s.soft))
            .children(zeilen)
    }
}

impl Render for SignaturKarte {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let s = Stil::von(cx);
        let leer = self.alle.liste.is_empty();
        let text = t!("Noch keine Signatur. Leg eine an oder hol deine aus Outlook.");
        karte("signaturen", t!("Signaturen"), cx)
            .track_focus(&self.fokus)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(ABSTAND_S))
                    .child(
                        knopf("signatur-neu", t!("Neue Signatur"), if leer { Art::Voll } else { Art::Ruhig }, cx)
                            .on_click(cx.listener(|this, _, window, cx| this.neue(window, cx))),
                    )
                    .child(
                        knopf("signatur-outlook", t!("Aus Outlook holen"), Art::Ruhig, cx)
                            .on_click(cx.listener(|this, _, window, cx| this.holen(window, cx))),
                    ),
            )
            .children(
                self.meldung
                    .clone()
                    .map(|(t, fehler)| satz("signatur-meldung", t, SCHRIFT_SECONDARY, if fehler { s.alert } else { s.soft })),
            )
            .when(leer, |d| d.child(satz("signatur-leer", text, SCHRIFT_BODY, s.soft)))
            .children(self.offen.as_ref().map(|o| {
                div()
                    .flex()
                    .flex_wrap()
                    .items_start()
                    .gap(px(ABSTAND_M))
                    .child(self.liste(s, cx).w(px(112.)).flex_none())
                    .child(self.bearbeiten(o, s, window, cx))
            }))
            .when(!leer, |d| d.child(self.vorgaben(s, cx)))
            .children(self.menue_zeichnen(cx))
    }
}
