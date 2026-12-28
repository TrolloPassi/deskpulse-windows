//! Ein virtueller Nutzer: `--nutzer 7 --schritte 2000`. Er klickt, tippt, zieht und rollt in der App herum,
//! mit derselben Startzahl immer gleich. Die App redet dabei mit einem erfundenen, launischen Server, und
//! `draussen.rs` ist zu. Stürzt sie ab oder hängt, steht in der Ausgabe, was er zuletzt tat.
//! Viele auf einmal startet `werkzeug/nutzer.py`.

use crate::{Fenster, mess, stil, system};
use deskpulse_kern::zufall::Zufall;
use gpui_kit::*;
use std::{
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
    },
    time::{Duration, Instant},
};

/// Etwas länger als ein Bild, sonst klickt er auf etwas, das noch gar nicht dasteht.
const TAKT: u64 = 18;
/// So lange darf das Fenster stehen. Danach gilt es als aufgehängt.
const HAENGT_NACH: u64 = 15;

static LETZTES: Mutex<String> = Mutex::new(String::new());
/// Wie oft das Fenster gezeichnet wurde.
pub static BILDER: AtomicU64 = AtomicU64::new(0);
static HERZ: AtomicU64 = AtomicU64::new(0);

const WORTE: [&str; 17] = [
    "Hallo Jana, Montag, 5.1.2027",
    "nähmlich und und garnicht",
    "Ich glaube, das wir",
    "Hallo",
    "Grüße aus Köln",
    "anbei die Liste",
    "jana@firma.example",
    "niemand@firma.example",
    "🌿👩‍💻",
    "<b>&amp;</b>",
    "  ",
    "31.2.2027",
    "25:61",
    "geht nicht",
    "plan",
    "%s%n{}\\\"'",
    "مرحبا",
];

/// Was jemand mit der Tastatur tut. Kopieren und Einfügen fehlen: Die Zwischenablage gehört dem Menschen am PC.
const TASTEN: &[&str] = &[
    "down",
    "down",
    "down",
    "up",
    "up",
    "left",
    "right",
    "home",
    "end",
    "pageup",
    "pagedown",
    "enter",
    "enter",
    "escape",
    "escape",
    "tab",
    "tab",
    "shift-tab",
    "space",
    "delete",
    "backspace",
    "insert",
    "shift-down",
    "shift-up",
    "ctrl-n",
    "ctrl-r",
    "ctrl-shift-r",
    "ctrl-f",
    "ctrl-u",
    "ctrl-b",
    "ctrl-i",
    "ctrl-shift-u",
    "ctrl-q",
    "ctrl-a",
    "ctrl-z",
    "ctrl-e",
    "ctrl-shift-v",
    "ctrl-shift-b",
    "ctrl-enter",
    "f1",
    "f2",
    "f7",
    "shift-f10",
    "ctrl-+",
];

/// Was Leute wirklich am Stück tun. `=` heißt: das tippen.
const ABLAEUFE: [&[&str]; 17] = [
    &[
        "ctrl-2",
        "down",
        "ctrl-r",
        "=Das ist nähmlich und und garnicht fertig ",
        "f7",
        "enter",
        "f7",
        "down",
        "enter",
        "f7",
        "escape",
    ],
    // Eine Frage vor dem Senden, dann den Wochentag berichtigen.
    &["ctrl-2", "down", "ctrl-r", "=Bis Montag, 5.1.2027 ", "ctrl-enter", "f7", "enter", "ctrl-enter"],
    &["ctrl-2", "down", "ctrl-r", "=Danke, passt.", "ctrl-enter"],
    &["ctrl-2", "ctrl-n", "=jana@firma.example", "tab", "tab", "tab", "=Treffen", "ctrl-enter", "escape"],
    &["ctrl-2", "down", "shift-down", "shift-down", "delete", "ctrl-z"],
    &["ctrl-2", "ctrl-e", "=plan", "enter", "down", "delete", "escape"],
    &["ctrl-2", "down", "delete", "delete", "ctrl-z", "delete", "ctrl-u", "backspace", "ctrl-z"],
    &["ctrl-3", "ctrl-n", "=Besprechung", "tab", "=9:30", "tab", "=10:15", "ctrl-enter"],
    &["ctrl-4", "ctrl-n", "=Drucker druckt nicht", "tab", "enter", "escape"],
    // Kategorisieren ist der achte Punkt im Menü einer Mail.
    &["ctrl-2", "down", "shift-f10", "down", "down", "down", "down", "down", "down", "down", "enter", "down", "enter"],
    // Nur wenn gerade ein Ordner dran ist, sonst passiert nichts.
    &["f2", "=Alte Kunden", "enter"],
    &["shift-f10", "enter", "=Ablage", "enter"],
    &["ctrl-2", "down", "ctrl-p", "down", "ctrl-p"],
    // Alle als gelesen, sonst ein neuer Ordner.
    &["shift-f10", "down", "enter", "escape"],
    // Zu einem Knopf in der Mail, zum Beispiel „Zusagen“.
    &["ctrl-2", "down", "down", "down", "tab", "tab", "tab", "tab", "enter"],
    &["ctrl-+", "ctrl-+", "ctrl-2", "ctrl--", "ctrl-0"],
    &["f1", "=Der Knopf tut nichts", "tab", "tab", "enter"],
];

fn merken(was: String) {
    if let Ok(mut l) = LETZTES.lock() {
        *l = was;
    }
    HERZ.fetch_add(1, Relaxed);
}

fn letztes() -> String {
    LETZTES.lock().map(|l| l.clone()).unwrap_or_default()
}

/// Ein Absturz oder ein Hänger beendet das Programm mit einer eigenen Zahl.
fn aufpassen() {
    let vorher = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |i| {
        vorher(i);
        mess::zeile(format!("ABSTURZ {i} | zuletzt: {}", letztes()).replace('\n', " "));
        std::process::exit(101);
    }));
    std::thread::spawn(|| {
        let mut stand = (0, Instant::now());
        loop {
            std::thread::sleep(Duration::from_millis(500));
            let herz = HERZ.load(Relaxed);
            if herz != stand.0 {
                stand = (herz, Instant::now());
            } else if stand.1.elapsed().as_secs() >= HAENGT_NACH {
                mess::zeile(format!("HAENGT seit {HAENGT_NACH} s | zuletzt: {}", letztes()));
                std::process::exit(102);
            }
        }
    });
}

static LAEUFT: AtomicBool = AtomicBool::new(false);

/// Gerade bedient der virtuelle Nutzer die App.
pub fn laeuft() -> bool {
    LAEUFT.load(Relaxed)
}

pub fn starten(start: u64, schritte: usize, fenster: Entity<Fenster>, window: &mut Window, cx: &mut App) {
    LAEUFT.store(true, Relaxed);
    aufpassen();
    let anfang = system::speicher();
    window
        .spawn(cx, async move |cx| {
            let mut n = Nutzer {
                z: Zufall::neu(start),
                laengster: (Duration::ZERO, String::new()),
                zuletzt: None,
                heim: 2 + start / 6 % 5,
                gezielt: start % 4 == 1,
            };
            let mut geplant: Vec<Tat> = vec![];
            let mut mitte = 0;
            for i in 0..schritte {
                cx.background_executor().timer(Duration::from_millis(TAKT)).await;
                let ging = cx.update(|window, cx| {
                    let tat = geplant.pop().unwrap_or_else(|| {
                        geplant = n.vorhaben(window);
                        geplant.pop().unwrap_or(Tat::Taste("escape".into()))
                    });
                    n.tun(i, tat, &fenster, window, cx);
                    fenster.read(cx).stimmt(cx)
                });
                match ging {
                    Ok(Ok(())) => {}
                    Ok(Err(f)) => {
                        mess::zeile(format!("FALSCH {f} | Schritt {i}, zuletzt: {}", letztes()));
                        std::process::exit(103);
                    }
                    Err(_) => break,
                }
                if i == schritte / 2 {
                    mitte = system::speicher();
                }
            }
            let (dauer, was) = n.laengster;
            mess::zeile(format!(
                "GUT {schritte} Schritte, {} Bilder | Speicher {anfang} {mitte} {} MB, Stapel {} KB | längster Schritt {} ms: {was}",
                BILDER.load(Relaxed),
                system::speicher(),
                system::stapel(),
                dauer.as_millis()
            ));
            std::process::exit(0);
        })
        .detach();
}

/// Was Windows meldet, wenn jemand eine Datei hereinzieht und loslässt.
pub fn ziehen(datei: std::path::PathBuf, position: Point<Pixels>) -> [FileDropEvent; 3] {
    [
        FileDropEvent::Entered { position, paths: ExternalPaths([datei].into_iter().collect()) },
        FileDropEvent::Pending { position },
        FileDropEvent::Submit { position },
    ]
}

#[derive(Debug)]
enum Tat {
    Taste(String),
    Tab(usize),
    Zeichen(char),
    Klick(Point<Pixels>, MouseButton, Modifiers, usize),
    Druecken(Point<Pixels>),
    Bewegen(Point<Pixels>, bool),
    Loslassen(Point<Pixels>),
    Rollen(Point<Pixels>, f32),
    Fenster(f32, f32),
    Datei(Point<Pixels>),
    /// Gezielt etwas, das mit blindem Klicken fast nie gelingt.
    Griff(usize),
    Warten,
}

struct Nutzer {
    z: Zufall,
    laengster: (Duration, String),
    zuletzt: Option<(usize, usize)>,
    /// Sein Bereich. Dorthin kommt er immer wieder zurück.
    heim: u64,
    /// Jeder vierte tut vor allem das, was mit blindem Klicken selten gelingt.
    gezielt: bool,
}

impl Nutzer {
    /// Irgendwo im Fenster, aber nicht auf Schließen, Maximieren und Minimieren.
    fn ort(&mut self, window: &Window) -> Point<Pixels> {
        let g = window.viewport_size();
        let (b, h) = (g.width.as_f32() as usize, g.height.as_f32() as usize);
        // Menüs, Formulare und Rückfragen gehen meist dort auf, wo man gerade war. Da klickt auch ein Mensch weiter.
        let nah = |z: &mut Zufall, m: usize, grenze: usize| (m + z.bis(280)).saturating_sub(140).min(grenze.saturating_sub(1));
        let (x, y) = match self.zuletzt {
            Some((x, y)) if self.z.prozent(55) => (nah(&mut self.z, x, b), nah(&mut self.z, y, h)),
            _ => (self.z.bis(b), self.z.bis(h)),
        };
        self.zuletzt = Some((x, y));
        let knoepfe = y < 50 && x + 260 > b;
        point(px(if knoepfe { b as f32 / 2. } else { x as f32 }), px(y as f32))
    }

    fn tippen(&self, text: &str) -> Vec<Tat> {
        text.chars().map(Tat::Zeichen).collect()
    }

    /// Das nächste zuerst am Ende.
    fn vorhaben(&mut self, window: &Window) -> Vec<Tat> {
        let m = Modifiers::default();
        if self.z.prozent(4) {
            // Meist nach Hause, manchmal woandershin.
            let wohin = if self.z.prozent(75) { self.heim } else { 1 + self.z.bis(6) as u64 };
            return vec![Tat::Taste(format!("ctrl-{wohin}"))];
        }
        let wahl = if self.gezielt && self.z.prozent(45) { 75 } else { self.z.bis(100) };
        let mut l = match wahl {
            // Mit Tab zu irgendeinem Knopf und drücken. So kommt er auch an kleine und an Rückfragen.
            0..=21 => {
                let taste = if self.z.prozent(80) { "enter" } else { "space" };
                let mut l = vec![Tat::Tab(1 + self.z.bis(40)), Tat::Taste(taste.into())];
                if self.z.prozent(50) {
                    l.extend([Tat::Tab(1 + self.z.bis(3)), Tat::Taste("enter".into())]);
                }
                l
            }
            22..=44 => vec![Tat::Klick(self.ort(window), MouseButton::Left, m, 1)],
            45..=48 => vec![Tat::Klick(self.ort(window), MouseButton::Left, m, 2)],
            49..=53 => {
                let m = if self.z.prozent(50) { Modifiers { control: true, ..m } } else { Modifiers { shift: true, ..m } };
                vec![Tat::Klick(self.ort(window), MouseButton::Left, m, 1)]
            }
            54..=58 => vec![Tat::Klick(self.ort(window), MouseButton::Right, m, 1)],
            59..=63 => {
                let (von, bis) = (self.ort(window), self.ort(window));
                let auf = |t: f32| point(von.x + (bis.x - von.x) * t, von.y + (bis.y - von.y) * t);
                let mut l = vec![Tat::Druecken(von)];
                l.extend([0.1, 0.4, 0.7, 1.].map(|t| Tat::Bewegen(auf(t), true)));
                l.push(Tat::Loslassen(bis));
                l
            }
            64..=70 => vec![Tat::Rollen(self.ort(window), self.z.bis(2000) as f32 - 1000.)],
            71..=72 => vec![Tat::Datei(self.ort(window))],
            73..=74 => self.tippen(self.z.clone().eins(&WORTE)),
            75..=77 => {
                // Dazwischen antwortet der Server.
                let mut l = vec![];
                for _ in 0..3 + self.z.bis(5) {
                    l.push(Tat::Griff(self.z.bis(1000)));
                    if self.z.prozent(40) {
                        l.extend([Tat::Taste("down".into()), Tat::Taste("enter".into())]);
                    }
                    l.extend((0..self.z.bis(30)).map(|_| Tat::Warten));
                }
                l
            }
            78 => {
                let (b, h) = *self.z.eins(&[(480., 420.), (800., 600.), (1000., 700.), (1366., 728.), (1920., 1040.)]);
                vec![Tat::Fenster(b, h)]
            }
            79..=88 => {
                let mut a = *self.z.eins(&ABLAEUFE);
                // Lieber etwas aus dem eigenen Bereich.
                for _ in 0..4 {
                    if a[0] != format!("ctrl-{}", self.heim) {
                        a = *self.z.eins(&ABLAEUFE);
                    }
                }
                a.iter()
                    .flat_map(|t| match t.strip_prefix('=') {
                        Some(text) => self.tippen(text),
                        None => vec![Tat::Taste((*t).into())],
                    })
                    .collect()
            }
            _ => vec![Tat::Taste((*self.z.eins(TASTEN)).into())],
        };
        // Weiter mit dem Zufall, auch wenn dieser Schritt keinen brauchte.
        self.z.zahl();
        l.reverse();
        l
    }

    fn tun(&mut self, i: usize, tat: Tat, fenster: &Entity<Fenster>, window: &mut Window, cx: &mut App) {
        let was = format!("{i} {tat:?}");
        mess::zeile(was.clone());
        merken(was.clone());
        let beginn = Instant::now();
        let ab = |button, position, modifiers, click_count| {
            PlatformInput::MouseDown(MouseDownEvent { button, position, modifiers, click_count, first_mouse: false })
        };
        let auf = |button, position, modifiers, click_count| {
            PlatformInput::MouseUp(MouseUpEvent { button, position, modifiers, click_count })
        };
        let hin = |position, zieht: bool, modifiers| {
            PlatformInput::MouseMove(MouseMoveEvent { position, pressed_button: zieht.then_some(MouseButton::Left), modifiers })
        };
        let (links, ohne) = (MouseButton::Left, Modifiers::default());
        match tat {
            Tat::Taste(t) => {
                if let Ok(k) = Keystroke::parse(t.leak()) {
                    window.dispatch_keystroke(k, cx);
                }
            }
            Tat::Tab(mal) => {
                for _ in 0..mal {
                    window.focus_next(cx);
                }
            }
            Tat::Zeichen(c) => {
                let k = Keystroke { modifiers: ohne, key: c.to_lowercase().to_string(), key_char: Some(c.to_string()) };
                window.dispatch_keystroke(k, cx);
            }
            Tat::Klick(p, knopf, m, mal) => {
                window.dispatch_event(hin(p, false, m), cx);
                for n in 1..=mal {
                    window.dispatch_event(ab(knopf, p, m, n), cx);
                    window.dispatch_event(auf(knopf, p, m, n), cx);
                }
            }
            Tat::Druecken(p) => {
                window.dispatch_event(hin(p, false, ohne), cx);
                window.dispatch_event(ab(links, p, ohne, 1), cx);
            }
            Tat::Bewegen(p, zieht) => {
                window.dispatch_event(hin(p, zieht, ohne), cx);
            }
            Tat::Loslassen(p) => {
                window.dispatch_event(auf(links, p, ohne, 1), cx);
            }
            Tat::Rollen(position, y) => {
                let delta = ScrollDelta::Pixels(point(px(0.), px(y)));
                window.dispatch_event(PlatformInput::Scroll(ScrollEvent { position, delta, ..Default::default() }), cx);
            }
            Tat::Datei(p) => {
                // Eine kleine Datei, sonst nichts. Der erfundene Server behält sie nur im Speicher.
                let d = std::env::temp_dir().join("DeskPulse-Probe.txt");
                let _ = std::fs::write(&d, "Probe");
                for tat in ziehen(d, p) {
                    window.dispatch_event(PlatformInput::FileDrop(tat), cx);
                }
            }
            Tat::Griff(n) => fenster.update(cx, |f, cx| f.griff(n, window, cx)),
            Tat::Warten => {}
            Tat::Fenster(b, h) => window.resize(size(px(b), px(h))),
        }
        let dauer = beginn.elapsed();
        if dauer > self.laengster.0 {
            self.laengster = (dauer, format!("{was} bei {} %", (stil::massstab() * 100.) as u32));
        }
    }
}
