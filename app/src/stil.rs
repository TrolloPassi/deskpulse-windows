//! Farben, Schrift und Federn. Die Werte kommen aus `tokens.json`, siehe `build.rs`.

use crate::system;
use deskpulse_kern::{
    farbe::{self, Farbe},
    kategorie,
    mail::Art as Ablage,
};
use gpui_kit::{base, prelude::*, *};
use std::{
    borrow::Cow,
    sync::atomic::{AtomicU32, Ordering::Relaxed},
    time::Duration,
};

pub struct Schrift {
    pub groesse: f32,
    pub zeile: f32,
    pub staerke: f32,
    pub breit: bool,
}

pub struct Feder {
    steife: f32,
    daempfung: f32,
    ms: u64,
}

#[allow(dead_code)]
mod werte {
    use super::{Feder, Schrift};
    include!(concat!(env!("OUT_DIR"), "/werte.rs"));
}
pub use werte::*;

/// Wie groß alles ist, in Prozent. Gilt für die ganze App auf einmal: Schrift, Abstände und Zeichen.
static GROESSE: AtomicU32 = AtomicU32::new(100);

/// Sagt, ob es sich geändert hat.
pub fn groesse_setzen(prozent: u32) -> bool {
    GROESSE.swap(prozent, Relaxed) != prozent
}

pub fn massstab() -> f32 {
    GROESSE.load(Relaxed) as f32 / 100.
}

/// Ersetzt überall das `px` von GPUI. Wer echte Bildpunkte braucht, etwa für den Platz des Fensters, nimmt `gpui_kit::px`.
pub fn px(wert: f32) -> Pixels {
    gpui_kit::px(wert * massstab())
}

/// Der Weg zurück: wie breit das für die App ist. Große Schrift lässt ein Fenster schmaler wirken.
pub fn masse(p: Pixels) -> f32 {
    p.as_f32() / massstab()
}

pub const TEXT: &str = "Segoe UI Variable Text";
pub const BREIT: &str = "Archivo Expanded";
/// Schrift auf `pulse`, steht so in DESIGN.md.
const AUF_PULSE: u32 = 0x210A0D;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Aussehen {
    Hell,
    Dunkel,
    Kontrast,
}

#[derive(Clone, Copy)]
pub struct Stil {
    pub kontrast: bool,
    /// Die Maus ist im Fenster. GPUI vergisst sonst nicht, wo sie zuletzt war, und die Zeile dort bliebe markiert.
    pub maus: bool,
    pub ground: Hsla,
    pub surface: Hsla,
    pub hairline: Hsla,
    pub ink: Hsla,
    pub soft: Hsla,
    pub solid: Hsla,
    pub on_solid: Hsla,
    pub accent: Hsla,
    pub alert: Hsla,
    pub good: Hsla,
    pub hero: Hsla,
    pub hero_ink: Hsla,
    pub hero_soft: Hsla,
    pub hero_line: Hsla,
    pub pulse: Hsla,
    pub on_pulse: Hsla,
}

impl Global for Stil {}

/// Wie etwas unter der Maus aussieht. Das Element braucht eine eigene `id`: Ohne sie zeichnet GPUI
/// beim Drüberfahren nicht neu.
pub trait Drueber: InteractiveElement {
    fn drueber(self, s: Stil, f: impl FnOnce(StyleRefinement) -> StyleRefinement) -> Self {
        if s.maus { self.hover(f) } else { self }
    }
}

impl<E: InteractiveElement> Drueber for E {}

impl Stil {
    pub fn neu(aussehen: Aussehen) -> Self {
        let f = |x: u32| Hsla::from(rgb(x));
        if aussehen == Aussehen::Kontrast {
            let k = system::kontrastfarben();
            let (grund, text, wahl, auf_wahl) = (f(k.grund), f(k.text), f(k.wahl), f(k.auf_wahl));
            return Self {
                kontrast: true,
                maus: true,
                ground: grund,
                surface: grund,
                hairline: text,
                ink: text,
                soft: text,
                solid: wahl,
                on_solid: auf_wahl,
                accent: wahl,
                alert: text,
                good: text,
                hero: grund,
                hero_ink: text,
                hero_soft: text,
                hero_line: text,
                pulse: wahl,
                on_pulse: auf_wahl,
            };
        }
        let w = if aussehen == Aussehen::Dunkel { DUNKEL } else { HELL };
        Self {
            kontrast: false,
            maus: true,
            ground: f(w.ground),
            surface: f(w.surface),
            hairline: f(w.hairline),
            ink: f(w.ink),
            soft: f(w.soft),
            solid: f(w.solid),
            on_solid: f(w.on_solid),
            accent: f(w.accent),
            alert: f(w.alert),
            good: f(w.good),
            hero: f(w.hero),
            hero_ink: white(),
            hero_soft: f(w.hero_soft),
            hero_line: f(w.hero_line),
            pulse: f(w.pulse),
            on_pulse: f(AUF_PULSE),
        }
    }

    pub fn von(cx: &App) -> Self {
        *cx.global::<Self>()
    }

    /// Ruhige Fläche: `accent` mit etwas Deckkraft. Bei hohem Kontrast bleibt sie leer.
    pub fn hauch(&self, anteil: f32) -> Hsla {
        if self.kontrast { transparent_black() } else { self.accent.opacity(anteil) }
    }

    /// Der Kreis hinter den Anfangsbuchstaben, je Absender eine feste Farbe.
    pub fn absender(&self, name: &str) -> Hsla {
        if self.kontrast { self.ground } else { aus_farbe(farbe::absender(name)) }
    }

    /// Die Farbe einer Kategorie wie in Outlook. Was dort keine hat, ist grau, was es dort nicht gibt, bekommt eine feste.
    pub fn kategorie(&self, name: &str, nummer: Option<i32>) -> Hsla {
        if self.kontrast {
            return self.ink;
        }
        match nummer.map(kategorie::farbe) {
            None => self.absender(name),
            // Gelb im Hellen und Schwarz im Dunkeln sähe sonst niemand.
            Some(Some(f)) => aus_farbe(f.sichtbar(in_farbe(self.surface), 1.6)),
            Some(None) => self.soft,
        }
    }

    /// Die Zeichen im Ordnerbaum. Der Name steht immer daneben, die Farbe hilft nur beim Finden.
    pub fn ordnerfarbe(&self, art: Ablage) -> Hsla {
        if self.kontrast {
            return self.ink;
        }
        let dunkel = self.ground.l < 0.5;
        let ton = |hell, nacht| Hsla::from(rgb(if dunkel { nacht } else { hell }));
        match art {
            Ablage::Eingang => ton(0x2337A6, 0x8FA0FF),
            Ablage::Entwuerfe => ton(0x9A5B00, 0xF2B45C),
            Ablage::Gesendet => self.good,
            Ablage::Archiv => ton(0x7A3E9D, 0xD3A4F0),
            Ablage::Eigen => ton(0x0F6E84, 0x63C9DF),
            Ablage::Junk | Ablage::Geloescht => self.soft,
        }
    }

    /// Setzt die Farben auch für die Teile aus `gpui-base` (Eingabe, Text, Rollbalken).
    pub fn anwenden(self, dunkel: bool, cx: &mut App) {
        let t = base::Theme::global_mut(cx);
        t.appearance = if dunkel { base::ThemeAppearance::Dark } else { base::ThemeAppearance::Light };
        let c = &mut t.tokens.colors;
        c.background = self.ground;
        c.foreground = self.ink;
        c.surface = self.surface;
        c.surface_foreground = self.ink;
        c.primary = self.accent;
        c.primary_foreground = self.on_solid;
        c.secondary = self.surface;
        c.secondary_foreground = self.ink;
        c.accent = self.surface;
        c.accent_foreground = self.ink;
        c.muted = self.surface;
        c.muted_foreground = self.soft;
        // Damit unterstreicht das Textfeld falsche Wörter.
        c.destructive = self.alert;
        c.border = self.hairline;
        c.ring = self.accent;
        c.selection = self.accent.opacity(0.35);
        t.scrollbar = base::ScrollbarTheme::new().with_mode(base::ScrollbarMode::Hover).with_styles(
            base::ScrollbarStyles::default()
                .thumb(|s| s.bg(self.soft.opacity(0.5)).width(px(6.)).radius(px(3.)).inset(px(3.)))
                .thumb_hover(|s| s.bg(self.soft).width(px(8.)).radius(px(4.)).inset(px(2.))),
        );
        cx.set_global(self);
        cx.refresh_windows();
    }
}

fn aus_farbe(f: Farbe) -> Hsla {
    Rgba { r: f.r, g: f.g, b: f.b, a: f.a }.into()
}

pub fn in_farbe(h: Hsla) -> Farbe {
    let f = Rgba::from(h);
    Farbe { r: f.r, g: f.g, b: f.b, a: f.a }
}

pub trait Setzen: Styled + Sized {
    fn schrift(self, s: Schrift) -> Self {
        self.font_family(if s.breit { BREIT } else { TEXT })
            .text_size(px(s.groesse))
            .line_height(px(s.zeile))
            .font_weight(FontWeight(s.staerke))
    }
}
impl<T: Styled> Setzen for T {}

impl Feder {
    /// Die gedämpfte Schwingung zu Steife und Dämpfung bei Masse 1, von 0 nach 1.
    fn stand(&self, zeit: f32) -> f32 {
        let w = self.steife.sqrt();
        let z = self.daempfung / (2.0 * w);
        let abfall = (-z * w * zeit).exp();
        if z >= 0.999 {
            return 1.0 - abfall * (1.0 + w * zeit);
        }
        let wd = w * (1.0 - z * z).sqrt();
        1.0 - abfall * ((wd * zeit).cos() + z * w / wd * (wd * zeit).sin())
    }

    /// Bei reduzierter Bewegung zeigt GPUI sofort das Ende.
    pub fn animation(self) -> Animation {
        let ms = self.ms;
        Animation::new(Duration::from_millis(ms))
            .with_easing(move |d| if d >= 1.0 { 1.0 } else { self.stand(d * ms as f32 / 1000.0) })
    }

    /// Dasselbe, aber erst nach so vielen Millisekunden.
    pub fn nach(self, warten: u64) -> Animation {
        let ms = self.ms + warten;
        Animation::new(Duration::from_millis(ms)).with_easing(move |d| {
            let zeit = d * ms as f32 - warten as f32;
            if d >= 1.0 { 1.0 } else { self.stand(zeit.max(0.0) / 1000.0) }
        })
    }
}

/// Die eigenen Symbole als Dateien für GPUI.
pub struct Symbole;

impl AssetSource for Symbole {
    fn load(&self, pfad: &str) -> anyhow::Result<Option<Cow<'static, [u8]>>> {
        Ok(SYMBOLE.iter().find(|(name, _)| *name == pfad).map(|(_, svg)| Cow::Borrowed(svg.as_bytes())))
    }

    fn list(&self, _: &str) -> anyhow::Result<Vec<SharedString>> {
        Ok(SYMBOLE.iter().map(|(name, _)| (*name).into()).collect())
    }
}

#[cfg(test)]
mod tests {
    // Nicht `super::*`, das brächte das `test` von GPUI mit.
    use super::{FEDER_ARRIVE, FEDER_MORPH, FEDER_PRESS, FEDER_SMOOTH, FEDER_SNAPPY};

    #[test]
    fn federn_enden_am_ziel() {
        for f in [FEDER_SNAPPY, FEDER_SMOOTH, FEDER_MORPH, FEDER_PRESS, FEDER_ARRIVE] {
            assert!(f.stand(0.0).abs() < 1e-4);
            assert!((f.stand(f.ms as f32 / 1000.0) - 1.0).abs() < 0.01);
        }
    }
}
