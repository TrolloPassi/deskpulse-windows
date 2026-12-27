//! Messen: Start, Scrollen und bewegte Bilder. Schreibt eine Zeile JSON in eine Datei.

use crate::system;
use gpui_kit::{prelude::*, *};
use std::{
    cell::RefCell,
    io::Write as _,
    path::PathBuf,
    sync::{Arc, Mutex, OnceLock},
    time::{Duration, Instant},
};

static DATEI: OnceLock<PathBuf> = OnceLock::new();
static ORIGINAL: Mutex<Option<Instant>> = Mutex::new(None);

pub fn einrichten(datei: Option<PathBuf>) {
    if let Some(d) = datei {
        let _ = DATEI.set(d);
    }
}

/// Nur Zahlen, nie Namen oder Inhalte.
pub fn notiz(was: &str, zahl: usize) {
    schreiben(format!(r#"{{"was":"{was}","zahl":{zahl},"ms":{}}}"#, system::seit_start().as_millis()));
}

/// Eine Zeile vom virtuellen Nutzer.
pub fn zeile(text: String) {
    schreiben(text);
}

fn schreiben(zeile: String) {
    let Some(d) = DATEI.get() else { return };
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(d) {
        let _ = writeln!(f, "{zeile}");
    }
}

/// Das erste Bild steht: Zeit seit dem Start des Prozesses.
pub fn fenster_fertig(window: &Window) {
    let (karte, software) = window.gpu_specs().map_or(("?".into(), false), |g| (g.device_name, g.is_software_emulated));
    schreiben(format!(r#"{{"was":"start","ms":{},"karte":"{karte}","software":{software}}}"#, system::seit_start().as_millis()));
}

pub fn original_beginnt() {
    if let Ok(mut o) = ORIGINAL.lock() {
        *o = Some(Instant::now());
    }
}

pub fn original_fertig() {
    if let Some(seit) = ORIGINAL.lock().ok().and_then(|mut o| o.take()) {
        schreiben(format!(r#"{{"was":"original","ms":{}}}"#, seit.elapsed().as_millis()));
    }
}

/// Abstände zwischen den Bildern.
struct Takt {
    was: &'static str,
    beginn: Instant,
    zuletzt: Instant,
    abstaende: Vec<f32>,
}

impl Takt {
    fn neu(was: &'static str) -> Self {
        Self { was, beginn: Instant::now(), zuletzt: Instant::now(), abstaende: vec![] }
    }

    /// Sagt, ob noch gemessen wird.
    fn bild(&mut self, dauer: Duration) -> bool {
        let jetzt = Instant::now();
        self.abstaende.push((jetzt - self.zuletzt).as_secs_f32() * 1000.0);
        self.zuletzt = jetzt;
        if self.beginn.elapsed() < dauer {
            return true;
        }
        let zeit = self.beginn.elapsed().as_secs_f32();
        let a = &mut self.abstaende;
        let bilder = a.len();
        a.sort_by(f32::total_cmp);
        let bei = |p: f32| a[((bilder - 1) as f32 * p) as usize];
        schreiben(format!(
            r#"{{"was":"{}","bilder_je_s":{:.1},"mitte_ms":{:.1},"p99_ms":{:.1},"laengste_ms":{:.1},"ueber_25_ms":{}}}"#,
            self.was,
            bilder as f32 / zeit,
            bei(0.5),
            bei(0.99),
            bei(1.0),
            a.iter().filter(|x| **x > 25.0).count()
        ));
        false
    }
}

/// Rollt die Liste mit fester Geschwindigkeit, je Bild ein Stück.
pub fn scrollen(liste: ScrollHandle, seite: EntityId, dauer: Duration, window: &mut Window) {
    fn weiter(mut takt: Takt, liste: ScrollHandle, seite: EntityId, dauer: Duration, window: &mut Window) {
        window.on_next_frame(move |window, cx| {
            if !takt.bild(dauer) {
                return cx.quit();
            }
            let mut o = liste.offset();
            o.y -= px(47.);
            liste.set_offset(o);
            cx.notify(seite);
            weiter(takt, liste, seite, dauer, window);
        });
    }
    weiter(Takt::neu("scrollen"), liste, seite, dauer, window);
}

/// Ein erfundenes Bild in 2560 × 1440, jedes Mal neu, wie es später die Fernsteuerung liefert.
pub struct Bildprobe {
    puffer: Vec<u8>,
    bild: Option<Arc<RenderImage>>,
    nummer: usize,
    takt: RefCell<Takt>,
    dauer: Duration,
}

const B: usize = 2560;
const H: usize = 1440;

impl Bildprobe {
    pub fn neu(dauer: Duration) -> Self {
        let puffer = (0..B * H).flat_map(|i| [(i % B / 10) as u8, (i / B / 6) as u8, 120, 255]).collect();
        Self { puffer, bild: None, nummer: 0, takt: RefCell::new(Takt::neu("bild_2560x1440")), dauer }
    }
}

impl Render for Bildprobe {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Ein wandernder Balken reicht: Hochgeladen wird immer das ganze Bild.
        self.nummer += 1;
        for y in 0..H {
            let x = (self.nummer * 8 + y) % (B - 40);
            self.puffer[(y * B + x) * 4..][..160].fill(255);
        }
        let neu = image::RgbaImage::from_raw(B as u32, H as u32, self.puffer.clone())
            .map(|b| Arc::new(RenderImage::new(vec![image::Frame::new(b)])));
        if let Some(alt) = std::mem::replace(&mut self.bild, neu) {
            cx.drop_image(alt, Some(window));
        }
        let ich = cx.entity().downgrade();
        window.on_next_frame(move |_, cx| {
            let _ = ich.update(cx, |this, cx| if this.takt.borrow_mut().bild(this.dauer) { cx.notify() } else { cx.quit() });
        });
        div().size_full().bg(black()).children(self.bild.clone().map(|b| img(b).size_full().object_fit(ObjectFit::Contain)))
    }
}
