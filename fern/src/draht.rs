//! Alles Unsichere rund um `bruecke/deskrdp.c`.

use super::*;
use std::{
    ffi::{CStr, CString, c_char, c_int, c_void},
    ptr, slice,
    sync::atomic::{AtomicBool, Ordering::SeqCst},
    time::Duration,
};

#[repr(C)]
struct Roh {
    _leer: [u8; 0],
}

#[repr(C)]
struct Rueckrufe {
    wer: *mut c_void,
    groesse: extern "C" fn(*mut c_void, u32, u32),
    bild: extern "C" fn(*mut c_void, *const u8, u32, u32, u32, u32, u32),
    zeiger: extern "C" fn(*mut c_void, *const u8, u32, u32, u32, u32),
    vertrauen: extern "C" fn(*mut c_void, *const c_char) -> bool,
    kopiert: extern "C" fn(*mut c_void, *const c_char),
    gefragt: extern "C" fn(*mut c_void),
}

#[repr(C)]
struct RohZiel {
    host: *const c_char,
    port: u16,
    benutzer: *const c_char,
    domaene: *const c_char,
    passwort: *const c_char,
    ordner: *const c_char,
    breite: u32,
    hoehe: u32,
    massstab: u32,
    ton: u32,
    tastatur: u32,
}

unsafe extern "C" {
    fn desk_rdp_new(ziel: *const RohZiel, rueckrufe: Rueckrufe) -> *mut Roh;
    fn desk_rdp_run(r: *mut Roh, code: *mut u32) -> c_int;
    fn desk_rdp_free(r: *mut Roh);
    fn desk_rdp_stop(r: *mut Roh);
    fn desk_rdp_mouse(r: *mut Roh, art: u16, x: u16, y: u16);
    fn desk_rdp_side(r: *mut Roh, art: u16, x: u16, y: u16);
    fn desk_rdp_scan(r: *mut Roh, lage: u32, unten: bool, nochmal: bool);
    fn desk_rdp_sync(r: *mut Roh, fest: u16);
    fn desk_rdp_offer(r: *mut Roh);
    fn desk_rdp_clip(r: *mut Roh, text: *const c_char);
    fn desk_rdp_size(r: *mut Roh, breite: u32, hoehe: u32);
    fn desk_rdp_show(r: *mut Roh, an: bool);
}

struct Zeiger(*mut Roh);
// SAFETY: Die Brücke erlaubt ihre Befehle aus jedem Faden, solange sie nicht freigegeben ist. Dafür sorgt die Sperre.
unsafe impl Send for Zeiger {}

/// Lebt, solange der Faden der Sitzung läuft. Die Rückrufe zeigen hierauf.
struct Wer {
    melden: Melden,
    bild: Arc<Mutex<Bild>>,
    halt: Arc<AtomicBool>,
}

pub struct Draht {
    /// Leer, sobald die Sitzung zu Ende ist.
    roh: Arc<Mutex<Option<Zeiger>>>,
    halt: Arc<AtomicBool>,
}

fn wer<'a>(p: *mut c_void) -> &'a Wer {
    // SAFETY: Der Zeiger kommt aus `Draht::neu` und gilt, bis `desk_rdp_free` fertig ist.
    unsafe { &*p.cast::<Wer>() }
}

fn text(p: *const c_char) -> String {
    if p.is_null() {
        return String::new();
    }
    // SAFETY: Die Brücke gibt nur fertige Texte mit Null am Ende heraus.
    unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned()
}

extern "C" fn groesse(p: *mut c_void, b: u32, h: u32) {
    auf(&wer(p).bild).anlegen(b, h);
    (wer(p).melden)(Meldung::Groesse(b, h));
}

extern "C" fn bild(p: *mut c_void, punkte: *const u8, schritt: u32, x: u32, y: u32, b: u32, h: u32) {
    let w = wer(p);
    let neu = {
        let mut bild = auf(&w.bild);
        // SAFETY: FreeRDP hält das Bild mit `schritt` Bytes je Zeile, mindestens bis zur letzten gemeldeten.
        let quelle = unsafe { slice::from_raw_parts(punkte, schritt as usize * (y + h) as usize) };
        bild.uebernehmen(quelle, schritt as usize, Ausschnitt { x, y, b, h })
    };
    if let Some(a) = neu {
        (w.melden)(Meldung::Bild(a));
    }
}

extern "C" fn zeiger(p: *mut c_void, punkte: *const u8, b: u32, h: u32, x: u32, y: u32) {
    (wer(p).melden)(if punkte.is_null() {
        Meldung::Pfeil { sichtbar: b != 0 }
    } else {
        // SAFETY: `pointer_new` legt genau so viele Bytes an.
        let punkte = unsafe { slice::from_raw_parts(punkte, b as usize * h as usize * 4) }.to_vec();
        Meldung::Zeiger { punkte, breite: b, hoehe: h, x, y }
    });
}

extern "C" fn vertrauen(p: *mut c_void, abdruck: *const c_char) -> bool {
    let w = wer(p);
    let (antwort, warten) = mpsc::channel();
    (w.melden)(Meldung::Vertrauen { abdruck: text(abdruck), antwort });
    loop {
        match warten.recv_timeout(Duration::from_millis(200)) {
            Ok(ja) => return ja,
            Err(mpsc::RecvTimeoutError::Timeout) if !w.halt.load(SeqCst) => {}
            Err(_) => return false,
        }
    }
}

extern "C" fn kopiert(p: *mut c_void, t: *const c_char) {
    (wer(p).melden)(Meldung::Kopiert(text(t)));
}

extern "C" fn gefragt(p: *mut c_void) {
    (wer(p).melden)(Meldung::WillEinfuegen);
}

impl Draht {
    pub fn neu(z: Ziel, melden: Melden, bild: Arc<Mutex<Bild>>) -> Option<Arc<Self>> {
        let c = |t: &str| CString::new(t).ok();
        let (host, benutzer, domaene, ordner) = (c(&z.host)?, c(&z.benutzer)?, c(&z.domaene)?, c(&z.ordner)?);
        let passwort = c(&z.passwort)?;
        let halt = Arc::new(AtomicBool::new(false));
        let wer = Box::into_raw(Box::new(Wer { melden, bild, halt: halt.clone() }));
        let roh_ziel = RohZiel {
            host: host.as_ptr(),
            port: z.port,
            benutzer: benutzer.as_ptr(),
            domaene: domaene.as_ptr(),
            passwort: passwort.as_ptr(),
            ordner: ordner.as_ptr(),
            breite: z.breite.clamp(200, 8192),
            hoehe: z.hoehe.clamp(200, 8192),
            massstab: z.massstab.clamp(100, 500),
            ton: z.ton as u32,
            tastatur: z.tastatur,
        };
        let rueckrufe = Rueckrufe { wer: wer.cast(), groesse, bild: self::bild, zeiger, vertrauen, kopiert, gefragt };
        // SAFETY: Alle Texte leben bis nach dem Aufruf, die Brücke kopiert sie.
        let roh = unsafe { desk_rdp_new(&roh_ziel, rueckrufe) };
        let mut nullen = passwort.into_bytes();
        nullen.iter_mut().for_each(|b| unsafe { ptr::write_volatile(b, 0) });
        if roh.is_null() {
            // SAFETY: Ohne Sitzung ruft niemand mehr zurück.
            drop(unsafe { Box::from_raw(wer) });
            return None;
        }
        let draht = Arc::new(Self { roh: Arc::new(Mutex::new(Some(Zeiger(roh)))), halt });
        let (platz, daten) = (draht.roh.clone(), (Zeiger(roh), wer as usize));
        std::thread::spawn(move || {
            let (Zeiger(roh), wer) = { daten };
            let wer = wer as *mut Wer;
            let mut code = 0;
            // SAFETY: Nur dieser Faden lässt sie laufen und gibt sie frei. Vorher nimmt er allen anderen den Zeiger weg.
            let grund = unsafe { desk_rdp_run(roh, &mut code) };
            auf(&platz).take();
            unsafe { desk_rdp_free(roh) };
            let w = unsafe { Box::from_raw(wer) };
            (w.melden)(Meldung::Zu(
                match grund {
                    0 => Grund::Ende,
                    1 => Grund::Anmeldung,
                    2 => Grund::NichtErreichbar,
                    3 => Grund::NichtVertraut,
                    4 => Grund::Gesperrt,
                    5 => Grund::Abgebrochen,
                    _ => Grund::Sonst,
                },
                code,
            ));
        });
        Some(draht)
    }

    fn mit(&self, f: impl FnOnce(*mut Roh)) {
        if let Some(z) = &*auf(&self.roh) {
            f(z.0);
        }
    }

    pub fn trennen(&self) {
        self.halt.store(true, SeqCst);
        self.mit(|r| unsafe { desk_rdp_stop(r) });
    }
    pub fn maus(&self, art: u16, x: u16, y: u16) {
        self.mit(|r| unsafe { desk_rdp_mouse(r, art, x, y) });
    }
    pub fn daumen(&self, art: u16, x: u16, y: u16) {
        self.mit(|r| unsafe { desk_rdp_side(r, art, x, y) });
    }
    pub fn taste(&self, lage: u32, unten: bool, nochmal: bool) {
        self.mit(|r| unsafe { desk_rdp_scan(r, lage, unten, nochmal) });
    }
    pub fn tasten_los(&self, fest: u16) {
        self.mit(|r| unsafe { desk_rdp_sync(r, fest) });
    }
    pub fn kopiert(&self) {
        self.mit(|r| unsafe { desk_rdp_offer(r) });
    }
    pub fn einfuegen(&self, text: Option<&str>) {
        let c = text.and_then(|t| CString::new(t.replace('\0', "")).ok());
        self.mit(|r| unsafe { desk_rdp_clip(r, c.as_ref().map_or(ptr::null(), |c| c.as_ptr())) });
    }
    pub fn groesse(&self, breite: u32, hoehe: u32) {
        self.mit(|r| unsafe { desk_rdp_size(r, breite.clamp(200, 8192), hoehe.clamp(200, 8192)) });
    }
    pub fn sichtbar(&self, an: bool) {
        self.mit(|r| unsafe { desk_rdp_show(r, an) });
    }
}
