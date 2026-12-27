//! Das Fenster, in dem ein anderer PC zu sehen ist. Es liegt wie das WebView2 über dem, was wir zeichnen.
//!
//! Tasten und Maus gehen von hier ohne Umweg zum anderen PC, sonst fehlten Kürzel wie Alt+F4 oder die Lage der Tasten.
//! Strg+Alt+Pos1 gibt die Tastatur zurück, wie bei Remotedesktop von Windows.

use deskpulse_fern::{Ausschnitt, Meldung, Sitzung, Ziel, maus};
use deskpulse_kern::t;
use futures::channel::mpsc::UnboundedSender;
use std::{
    cell::{Cell, RefCell},
    ffi::c_void,
    rc::Rc,
    sync::Once,
};
use windows::{
    Win32::{
        Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        Graphics::Gdi::*,
        System::{
            DataExchange::{AddClipboardFormatListener, IsClipboardFormatAvailable, RemoveClipboardFormatListener},
            LibraryLoader::GetModuleHandleW,
        },
        UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
    core::{PCWSTR, w},
};

/// Was das Fenster der App meldet, neben dem, was aus der Sitzung kommt.
pub enum Post {
    Sitzung(Meldung),
    /// Strg+Alt+Pos1: Die Tastatur gehört wieder der App.
    Zurueck,
    /// Das Vollbild ging an oder aus.
    Vollbild,
}

const KLASSE: PCWSTR = w!("DeskPulseFernbild");
const UNICODETEXT: u32 = 13;
/// So lange ruht die Größe, bevor sie der andere PC erfährt. Sonst rechnet er beim Ziehen am Rand ständig neu.
const RUHE_MS: u32 = 300;
const RUHE: usize = 1;
const HINWEIS: usize = 2;
const HINWEIS_MS: u32 = 4000;

#[derive(Clone)]
pub struct Fernbild(Rc<Innen>);

struct Innen {
    hwnd: Cell<HWND>,
    eltern: HWND,
    sitzung: RefCell<Option<Sitzung>>,
    melden: UnboundedSender<Post>,
    platz: Cell<RECT>,
    sichtbar: Cell<bool>,
    voll: Cell<bool>,
    hinweis: Cell<bool>,
    /// Größe des anderen Schreibtischs, null bis zum ersten Bild.
    groesse: Cell<(i32, i32)>,
    zeiger: Cell<Zeiger>,
    /// Noch gedrückte Maustasten.
    tasten: Cell<u16>,
    grund: Cell<u32>,
    /// Die Tastatur ging an ein anderes Programm, nicht an einen anderen Teil der App.
    wieder: Cell<bool>,
}

#[derive(Clone, Copy)]
enum Zeiger {
    Pfeil,
    Keiner,
    Eigener(HCURSOR),
}

impl Drop for Innen {
    fn drop(&mut self) {
        self.sitzung.take();
        let hwnd = self.hwnd.get();
        // SAFETY: Das Fenster gehört uns. Danach zeigt es auf nichts mehr, seine letzten Nachrichten laufen ins Leere.
        unsafe {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            let _ = RemoveClipboardFormatListener(hwnd);
            let _ = DestroyWindow(hwnd);
            if let Zeiger::Eigener(z) = self.zeiger.get() {
                let _ = DestroyIcon(HICON(z.0));
            }
        }
    }
}

/// Wo das Bild im Fenster liegt. Passt die Größe, dann genau, sonst mittig und verkleinert, nie vergrößert.
fn einpassen(fenster: (i32, i32), bild: (i32, i32)) -> RECT {
    let ((fb, fh), (b, h)) = (fenster, bild);
    if b <= 0 || h <= 0 || fb <= 0 || fh <= 0 {
        return RECT::default();
    }
    let f = (f64::from(fb) / f64::from(b)).min(f64::from(fh) / f64::from(h)).min(1.);
    let (nb, nh) = (((f64::from(b) * f).round() as i32).max(1), ((f64::from(h) * f).round() as i32).max(1));
    let (x, y) = ((fb - nb) / 2, (fh - nh) / 2);
    RECT { left: x, top: y, right: x + nb, bottom: y + nh }
}

/// Ein Punkt im Fenster als Punkt auf dem anderen Schreibtisch. Am Rand bleibt er am Rand.
fn punkt(fenster: (i32, i32), bild: (i32, i32), x: i32, y: i32) -> (u16, u16) {
    let r = einpassen(fenster, bild);
    let eins = |p: i32, von: i32, bis: i32, lang: i32| {
        let weit = i64::from(p - von) * i64::from(lang) / i64::from((bis - von).max(1));
        weit.clamp(0, i64::from((lang - 1).max(0))) as u16
    };
    (eins(x, r.left, r.right, bild.0), eins(y, r.top, r.bottom, bild.1))
}

/// Die Lage einer Taste aus einer Nachricht von Windows. 0x100 steht für die erweiterten Tasten.
fn lage(taste: u16, l: isize) -> u32 {
    let l = l as u32;
    match VIRTUAL_KEY(taste) {
        // Windows meldet Num erweitert und Pause nicht, bei der Übertragung ist es andersherum.
        VK_NUMLOCK => 0x45,
        _ => (l >> 16 & 0xFF) | (l >> 24 & 1) << 8,
    }
}

impl Fernbild {
    /// Legt das Fenster an und verbindet. Leer heißt: Die Sitzung ließ sich nicht einmal beginnen.
    pub fn neu(eltern: HWND, ziel: Ziel, grund: u32, melden: UnboundedSender<Post>) -> Option<Self> {
        static KLASSE_DA: Once = Once::new();
        // SAFETY: Klasse und Fenster gehören diesem Programm. Der Zeiger auf `Innen` wird in `drop` wieder herausgenommen.
        unsafe {
            let instanz = GetModuleHandleW(None).ok()?.into();
            KLASSE_DA.call_once(|| {
                RegisterClassW(&WNDCLASSW {
                    style: CS_DBLCLKS,
                    lpfnWndProc: Some(empfang),
                    hInstance: instanz,
                    lpszClassName: KLASSE,
                    ..Default::default()
                });
            });
            let hwnd = CreateWindowExW(
                WS_EX_LAYERED,
                KLASSE,
                w!(""),
                WS_CHILD | WS_CLIPSIBLINGS,
                0,
                0,
                0,
                0,
                Some(eltern),
                None,
                Some(instanz),
                None,
            )
            .ok()?;
            // GPUI zeichnet ohne die übliche Fläche von Windows. Erst „layered“ gibt diesem Fenster eine eigene, sonst bliebe es leer.
            let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA);
            let innen = Rc::new(Innen {
                hwnd: Cell::new(hwnd),
                eltern,
                sitzung: RefCell::default(),
                melden: melden.clone(),
                platz: Cell::default(),
                sichtbar: Cell::new(false),
                voll: Cell::new(false),
                hinweis: Cell::new(false),
                groesse: Cell::default(),
                zeiger: Cell::new(Zeiger::Pfeil),
                tasten: Cell::new(0),
                grund: Cell::new(grund),
                wieder: Cell::new(false),
            });
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, Rc::as_ptr(&innen) as isize);
            let _ = AddClipboardFormatListener(hwnd);
            let nummer = hwnd.0 as usize;
            let sitzung = Sitzung::neu(
                ziel,
                Box::new(move |m| match m {
                    // Bilder kommen oft und gehen darum nicht durch die App. Neu zeichnen darf man aus jedem Faden anstoßen.
                    Meldung::Bild(a) => {
                        let _ = PostMessageW(
                            Some(HWND(nummer as *mut c_void)),
                            WM_APP,
                            WPARAM((a.x as usize) << 32 | a.y as usize),
                            LPARAM((a.b as isize) << 32 | a.h as isize),
                        );
                    }
                    m => {
                        let _ = melden.unbounded_send(Post::Sitzung(m));
                    }
                }),
            )?;
            *innen.sitzung.borrow_mut() = Some(sitzung);
            Some(Self(innen))
        }
    }

    pub fn mit(&self, f: impl FnOnce(&Sitzung)) {
        if let Some(s) = &*self.0.sitzung.borrow() {
            f(s);
        }
    }

    pub fn platzieren(&self, platz: RECT) {
        if self.0.platz.replace(platz) != platz && !self.0.voll.get() {
            self.0.hinlegen();
        }
    }

    pub fn grund(&self, farbe: u32) {
        if self.0.grund.replace(farbe) != farbe {
            self.0.neu_zeichnen();
        }
    }

    /// Versteckt pausiert auch der andere PC seine Bilder.
    pub fn zeigen(&self, an: bool) {
        if self.0.sichtbar.replace(an) == an {
            return;
        }
        // SAFETY: Das Fenster gehört uns.
        let _ = unsafe { ShowWindow(self.0.hwnd.get(), if an { SW_SHOWNA } else { SW_HIDE }) };
        self.mit(|s| s.sichtbar(an));
    }

    pub fn fokus(&self) {
        let _ = unsafe { SetFocus(Some(self.0.hwnd.get())) };
    }

    /// Holt die Tastatur zurück, wenn sie vor dem Wechsel in ein anderes Programm hier war.
    pub fn wieder_fokus(&self) {
        if self.0.sichtbar.get() && self.0.wieder.replace(false) {
            self.fokus();
        }
    }

    pub fn groesse(&self, b: u32, h: u32) {
        self.0.groesse.set((b as i32, h as i32));
        self.0.neu_zeichnen();
    }

    pub fn zeiger(&self, m: Meldung) {
        let neu = match m {
            Meldung::Pfeil { sichtbar } => {
                if sichtbar {
                    Zeiger::Pfeil
                } else {
                    Zeiger::Keiner
                }
            }
            Meldung::Zeiger { punkte, breite, hoehe, x, y } => {
                zeiger_bauen(&punkte, breite, hoehe, x, y).map_or(Zeiger::Pfeil, Zeiger::Eigener)
            }
            _ => return,
        };
        let alt = self.0.zeiger.replace(neu);
        let mut p = POINT::default();
        // SAFETY: Erst den neuen setzen, dann den alten freigeben.
        unsafe {
            if GetCursorPos(&mut p).is_ok() && WindowFromPoint(p) == self.0.hwnd.get() {
                self.0.zeiger_setzen();
            }
            if let Zeiger::Eigener(z) = alt {
                let _ = DestroyIcon(HICON(z.0));
            }
        }
    }

    /// Im Vollbild ist das Fenster eigenständig und deckt den Bildschirm ab, auf dem die App liegt.
    pub fn vollbild(&self, an: bool) {
        let i = &self.0;
        if i.voll.replace(an) == an {
            return;
        }
        let hwnd = i.hwnd.get();
        // SAFETY: Beide Fenster gehören uns.
        unsafe {
            if an {
                SetWindowLongPtrW(hwnd, GWL_STYLE, (WS_POPUP | WS_CLIPSIBLINGS | WS_VISIBLE).0 as isize);
                let _ = SetParent(hwnd, None);
                let mut m = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
                let _ = GetMonitorInfoW(MonitorFromWindow(i.eltern, MONITOR_DEFAULTTONEAREST), &mut m);
                let mut r = m.rcMonitor;
                if crate::draussen::gesperrt() {
                    // Bei einer Prüfung bleibt es neben dem Bildschirm, wo auch das Hauptfenster liegt.
                    let mut e = RECT::default();
                    let _ = GetWindowRect(i.eltern, &mut e);
                    (r.left, r.right) = (e.left, e.left + r.right - r.left);
                }
                let _ = SetWindowPos(
                    hwnd,
                    Some(HWND_TOP),
                    r.left,
                    r.top,
                    r.right - r.left,
                    r.bottom - r.top,
                    SWP_FRAMECHANGED | SWP_SHOWWINDOW,
                );
                i.nach_vorn(hwnd);
                i.hinweis.set(true);
                SetTimer(Some(hwnd), HINWEIS, HINWEIS_MS, None);
            } else {
                i.hinweis.set(false);
                SetWindowLongPtrW(hwnd, GWL_STYLE, (WS_CHILD | WS_CLIPSIBLINGS | WS_VISIBLE).0 as isize);
                let _ = SetParent(hwnd, Some(i.eltern));
                i.hinlegen();
                i.nach_vorn(i.eltern);
            }
        }
        self.fokus();
        let _ = i.melden.unbounded_send(Post::Vollbild);
    }

    pub fn ist_voll(&self) -> bool {
        self.0.voll.get()
    }

    /// Diese Kombination fängt Windows sonst selbst ab.
    pub fn strg_alt_entf(&self) {
        self.mit(|s| {
            for (taste, unten) in [(0x1D, true), (0x38, true), (0x153, true), (0x153, false), (0x38, false), (0x1D, false)] {
                s.taste(taste, unten, false);
            }
        });
        self.fokus();
    }
}

/// Kennung der Tastaturbelegung, zum Beispiel 0x407 für Deutsch.
pub fn belegung() -> u32 {
    let mut name = [0u16; 9];
    // SAFETY: Windows schreibt genau acht Zeichen und eine Null.
    if unsafe { GetKeyboardLayoutNameW(&mut name) }.is_err() {
        return 0x409;
    }
    u32::from_str_radix(&String::from_utf16_lossy(&name[..8]), 16).unwrap_or(0x409)
}

fn zeiger_bauen(punkte: &[u8], b: u32, h: u32, x: u32, y: u32) -> Option<HCURSOR> {
    if b == 0 || h == 0 || b > 512 || h > 512 || punkte.len() != (b * h * 4) as usize {
        return None;
    }
    // SAFETY: Beide Bilder gibt es bis nach dem Aufruf, Windows kopiert sie.
    unsafe {
        let farbe = CreateBitmap(b as i32, h as i32, 1, 32, Some(punkte.as_ptr().cast()));
        let leer = vec![0u8; (b.div_ceil(16) * 2 * h) as usize];
        let maske = CreateBitmap(b as i32, h as i32, 1, 1, Some(leer.as_ptr().cast()));
        let z = CreateIconIndirect(&ICONINFO { fIcon: false.into(), xHotspot: x, yHotspot: y, hbmMask: maske, hbmColor: farbe });
        let _ = DeleteObject(farbe.into());
        let _ = DeleteObject(maske.into());
        z.ok().map(|i| HCURSOR(i.0))
    }
}

impl Innen {
    fn nach_vorn(&self, hwnd: HWND) {
        if !crate::draussen::gesperrt() {
            let _ = unsafe { SetForegroundWindow(hwnd) };
        }
    }

    fn mass(&self) -> (i32, i32) {
        let mut r = RECT::default();
        let _ = unsafe { GetClientRect(self.hwnd.get(), &mut r) };
        (r.right, r.bottom)
    }

    fn hinlegen(&self) {
        let p = self.platz.get();
        let _ = unsafe {
            SetWindowPos(
                self.hwnd.get(),
                Some(HWND_TOP),
                p.left,
                p.top,
                p.right - p.left,
                p.bottom - p.top,
                SWP_NOACTIVATE | SWP_FRAMECHANGED,
            )
        };
    }

    fn neu_zeichnen(&self) {
        let _ = unsafe { InvalidateRect(Some(self.hwnd.get()), None, false) };
    }

    fn mit(&self, f: impl FnOnce(&Sitzung)) {
        if let Ok(s) = self.sitzung.try_borrow()
            && let Some(s) = &*s
        {
            f(s);
        }
    }

    unsafe fn zeiger_setzen(&self) {
        unsafe {
            SetCursor(match self.zeiger.get() {
                Zeiger::Pfeil => LoadCursorW(None, IDC_ARROW).ok(),
                Zeiger::Keiner => None,
                Zeiger::Eigener(z) => Some(z),
            })
        };
    }

    /// Ein Teil des Bildes ist neu.
    fn teil(&self, a: Ausschnitt) {
        let (mass, bild) = (self.mass(), self.groesse.get());
        let r = einpassen(mass, bild);
        if (r.right - r.left, r.bottom - r.top) != bild {
            return self.neu_zeichnen();
        }
        let (x, y) = (r.left + a.x as i32, r.top + a.y as i32);
        let teil = RECT { left: x, top: y, right: x + a.b as i32, bottom: y + a.h as i32 };
        let _ = unsafe { InvalidateRect(Some(self.hwnd.get()), Some(&teil), false) };
    }

    fn zeichnen(&self) {
        let hwnd = self.hwnd.get();
        let mut p = PAINTSTRUCT::default();
        // SAFETY: Alles, was hier geholt wird, geht am Ende zurück. Das Bild bleibt gesperrt, solange Windows daraus liest.
        unsafe {
            let dc = BeginPaint(hwnd, &mut p);
            let (mass, bild) = (self.mass(), self.groesse.get());
            let r = einpassen(mass, bild);
            let grund = CreateSolidBrush(COLORREF(self.grund.get()));
            let gemalt = Cell::new(false);
            self.mit(|s| {
                s.mit_bild(|b| {
                    if b.punkte.is_empty() || (b.breite as i32, b.hoehe as i32) != bild {
                        return;
                    }
                    let art = BITMAPINFO {
                        bmiHeader: BITMAPINFOHEADER {
                            biSize: size_of::<BITMAPINFOHEADER>() as u32,
                            biWidth: bild.0,
                            // Negativ heißt: Die erste Zeile ist oben.
                            biHeight: -bild.1,
                            biPlanes: 1,
                            biBitCount: 32,
                            ..Default::default()
                        },
                        ..Default::default()
                    };
                    let punkte = Some(b.punkte.as_ptr().cast());
                    if (r.right - r.left, r.bottom - r.top) == bild {
                        // Nur die Zeilen, die neu sind. Bei großen Bildschirmen macht das viel aus.
                        let (oben, unten) =
                            ((p.rcPaint.top - r.top).clamp(0, bild.1), (p.rcPaint.bottom - r.top).clamp(0, bild.1));
                        if unten > oben {
                            let mut nur = art;
                            nur.bmiHeader.biHeight = -(unten - oben);
                            let von = b.punkte.as_ptr().add(oben as usize * bild.0 as usize * 4);
                            SetDIBitsToDevice(
                                dc,
                                r.left,
                                r.top + oben,
                                bild.0 as u32,
                                (unten - oben) as u32,
                                0,
                                0,
                                0,
                                (unten - oben) as u32,
                                von.cast(),
                                &nur,
                                DIB_RGB_COLORS,
                            );
                        }
                    } else {
                        SetStretchBltMode(dc, HALFTONE);
                        let _ = SetBrushOrgEx(dc, 0, 0, None);
                        StretchDIBits(
                            dc,
                            r.left,
                            r.top,
                            r.right - r.left,
                            r.bottom - r.top,
                            0,
                            0,
                            bild.0,
                            bild.1,
                            punkte,
                            &art,
                            DIB_RGB_COLORS,
                            SRCCOPY,
                        );
                    }
                    gemalt.set(true);
                });
            });
            let raender = if gemalt.get() {
                [
                    RECT { left: 0, top: 0, right: mass.0, bottom: r.top },
                    RECT { left: 0, top: r.bottom, right: mass.0, bottom: mass.1 },
                    RECT { left: 0, top: r.top, right: r.left, bottom: r.bottom },
                    RECT { left: r.right, top: r.top, right: mass.0, bottom: r.bottom },
                ]
            } else {
                [RECT { left: 0, top: 0, right: mass.0, bottom: mass.1 }, RECT::default(), RECT::default(), RECT::default()]
            };
            for f in raender.iter().filter(|f| f.right > f.left && f.bottom > f.top) {
                FillRect(dc, f, grund);
            }
            let _ = DeleteObject(grund.into());
            if self.hinweis.get() {
                self.hinweis_zeichnen(dc, mass.0);
            }
            let _ = EndPaint(hwnd, &p);
        }
    }

    unsafe fn hinweis_zeichnen(&self, dc: HDC, breite: i32) {
        // SAFETY: Schrift und Pinsel kommen wieder heraus, bevor sie gelöscht werden.
        unsafe {
            let dpi = GetDeviceCaps(Some(dc), LOGPIXELSY).max(96);
            let mal = |x: i32| x * dpi / 96;
            let mut schrift = LOGFONTW { lfHeight: -mal(16), lfWeight: 600, lfQuality: CLEARTYPE_QUALITY, ..Default::default() };
            for (ziel, zeichen) in schrift.lfFaceName.iter_mut().zip("Segoe UI".encode_utf16()) {
                *ziel = zeichen;
            }
            let schrift = CreateFontIndirectW(&schrift);
            let vorher = SelectObject(dc, schrift.into());
            let mut text: Vec<u16> = t!("Strg+Alt+Pos1 beendet das Vollbild").encode_utf16().collect();
            let mut r = RECT::default();
            DrawTextW(dc, &mut text, &mut r, DT_CALCRECT | DT_SINGLELINE);
            let (b, h) = (r.right + mal(40), r.bottom + mal(20));
            let x = (breite - b) / 2;
            let mut kasten = RECT { left: x, top: mal(16), right: x + b, bottom: mal(16) + h };
            let pinsel = CreateSolidBrush(COLORREF(0x00A8_3623));
            let (alter_pinsel, alter_stift) = (SelectObject(dc, pinsel.into()), SelectObject(dc, GetStockObject(NULL_PEN)));
            let _ = RoundRect(dc, kasten.left, kasten.top, kasten.right, kasten.bottom, h, h);
            SetBkMode(dc, TRANSPARENT);
            SetTextColor(dc, COLORREF(0x00FF_FFFF));
            DrawTextW(dc, &mut text, &mut kasten, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
            for alt in [alter_stift, alter_pinsel, vorher] {
                SelectObject(dc, alt);
            }
            let _ = DeleteObject(pinsel.into());
            let _ = DeleteObject(schrift.into());
        }
    }

    fn maus(&self, art: u16, l: LPARAM) {
        let (x, y) = (l.0 as i16 as i32, (l.0 >> 16) as i16 as i32);
        let bild = self.groesse.get();
        if bild.0 > 0 {
            let (x, y) = punkt(self.mass(), bild, x, y);
            self.mit(|s| s.maus(art, x, y));
        }
    }

    fn knopf(&self, knopf: u16, unten: bool, l: LPARAM) {
        // SAFETY: Solange eine Taste gedrückt ist, kommt die Maus auch von außerhalb hier an.
        unsafe {
            let vorher = self.tasten.get();
            let nachher = if unten { vorher | knopf } else { vorher & !knopf };
            self.tasten.set(nachher);
            if vorher == 0 && nachher != 0 {
                SetCapture(self.hwnd.get());
            } else if vorher != 0 && nachher == 0 {
                let _ = ReleaseCapture();
            }
        }
        self.maus(knopf | if unten { maus::GEDRUECKT } else { 0 }, l);
    }

    fn rad(&self, w: WPARAM, l: LPARAM, quer: bool) {
        let mut p = POINT { x: l.0 as i16 as i32, y: (l.0 >> 16) as i16 as i32 };
        let _ = unsafe { ScreenToClient(self.hwnd.get(), &mut p) };
        let ort = LPARAM((p.y as u16 as isize) << 16 | p.x as u16 as isize);
        for art in maus::rad(i32::from((w.0 >> 16) as i16), quer) {
            self.maus(art, ort);
        }
    }

    fn taste(&self, w: WPARAM, l: LPARAM, unten: bool) {
        let taste = w.0 as u16;
        let gedrueckt = |v: VIRTUAL_KEY| unsafe { GetKeyState(i32::from(v.0)) } < 0;
        if unten && VIRTUAL_KEY(taste) == VK_HOME && gedrueckt(VK_CONTROL) && gedrueckt(VK_MENU) {
            let _ = self.melden.unbounded_send(Post::Zurueck);
            return;
        }
        if VIRTUAL_KEY(taste) == VK_CONTROL && l.0 >> 24 & 1 == 0 && self.kommt_altgr() {
            return;
        }
        if matches!(VIRTUAL_KEY(taste), VK_PACKET | VK_PAUSE) {
            return;
        }
        self.mit(|s| s.taste(lage(taste, l.0), unten, unten && l.0 >> 30 & 1 == 1));
    }

    /// Vor jedem AltGr drückt Windows ein Strg, das es auf der Tastatur nicht gibt. Der andere PC macht das selbst.
    fn kommt_altgr(&self) -> bool {
        let mut m = MSG::default();
        // SAFETY: Schaut nur nach, die Nachricht bleibt in der Schlange.
        unsafe {
            let jetzt = GetMessageTime() as u32;
            PeekMessageW(&mut m, Some(self.hwnd.get()), WM_KEYFIRST, WM_KEYLAST, PM_NOREMOVE).as_bool()
                && VIRTUAL_KEY(m.wParam.0 as u16) == VK_MENU
                && m.lParam.0 >> 24 & 1 == 1
                && m.time == jetzt
        }
    }
}

/// Num, Feststellen und Rollen, wie sie hier gerade leuchten.
fn feststelltasten() -> u16 {
    let an = |v: VIRTUAL_KEY| u16::from(unsafe { GetKeyState(i32::from(v.0)) } & 1 == 1);
    an(VK_SCROLL) | an(VK_NUMLOCK) << 1 | an(VK_CAPITAL) << 2
}

unsafe extern "system" fn empfang(hwnd: HWND, was: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // SAFETY: Der Zeiger gilt, solange er gesetzt ist, siehe `drop`. Alles läuft im Faden der Oberfläche. Die eigene
    // Nummer hält `Innen` am Leben, falls die App es mitten in einer Nachricht loslässt.
    let innen = unsafe {
        let p = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Innen;
        if p.is_null() {
            return DefWindowProcW(hwnd, was, w, l);
        }
        Rc::increment_strong_count(p);
        Rc::from_raw(p)
    };
    let i = &*innen;
    match was {
        WM_APP => i.teil(Ausschnitt { x: (w.0 >> 32) as u32, y: w.0 as u32, b: (l.0 >> 32) as u32, h: l.0 as u32 }),
        WM_PAINT => i.zeichnen(),
        WM_ERASEBKGND => return LRESULT(1),
        WM_SIZE => {
            i.neu_zeichnen();
            unsafe { SetTimer(Some(hwnd), RUHE, RUHE_MS, None) };
        }
        WM_TIMER => {
            let _ = unsafe { KillTimer(Some(hwnd), w.0) };
            if w.0 == HINWEIS {
                i.hinweis.set(false);
                i.neu_zeichnen();
            } else {
                let (b, h) = i.mass();
                // Minimiert ist das Fenster null groß.
                if b >= 200 && h >= 200 && (b & !1, h) != i.groesse.get() {
                    i.mit(|s| s.groesse(b as u32, h as u32));
                }
            }
        }
        WM_SETFOCUS | WM_KILLFOCUS => {
            i.wieder.set(was == WM_KILLFOCUS && w.0 == 0);
            i.mit(|s| s.tasten_los(feststelltasten()));
        }
        WM_CLIPBOARDUPDATE => {
            if unsafe { IsClipboardFormatAvailable(UNICODETEXT) }.is_ok() {
                i.mit(Sitzung::kopiert);
            }
        }
        WM_SETCURSOR if l.0 as u16 as u32 == HTCLIENT => {
            unsafe { i.zeiger_setzen() };
            return LRESULT(1);
        }
        WM_MOUSEMOVE => i.maus(maus::BEWEGT, l),
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK | WM_RBUTTONDOWN | WM_RBUTTONDBLCLK | WM_MBUTTONDOWN | WM_MBUTTONDBLCLK => {
            let _ = unsafe { SetFocus(Some(hwnd)) };
            let k = match was {
                WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => maus::LINKS,
                WM_RBUTTONDOWN | WM_RBUTTONDBLCLK => maus::RECHTS,
                _ => maus::MITTE,
            };
            i.knopf(k, true, l);
        }
        WM_LBUTTONUP => i.knopf(maus::LINKS, false, l),
        WM_RBUTTONUP => i.knopf(maus::RECHTS, false, l),
        WM_MBUTTONUP => i.knopf(maus::MITTE, false, l),
        WM_CAPTURECHANGED => i.tasten.set(0),
        WM_XBUTTONDOWN | WM_XBUTTONDBLCLK | WM_XBUTTONUP => {
            let unten = if was == WM_XBUTTONUP { 0 } else { maus::GEDRUECKT };
            let (x, y) = punkt(i.mass(), i.groesse.get(), l.0 as i16 as i32, (l.0 >> 16) as i16 as i32);
            i.mit(|s| s.daumen((w.0 >> 16) as u16 & 3 | unten, x, y));
            return LRESULT(1);
        }
        WM_MOUSEWHEEL => i.rad(w, l, false),
        WM_MOUSEHWHEEL => i.rad(w, l, true),
        WM_KEYDOWN | WM_SYSKEYDOWN => i.taste(w, l, true),
        WM_KEYUP | WM_SYSKEYUP => i.taste(w, l, false),
        WM_CHAR | WM_SYSCHAR | WM_DEADCHAR | WM_SYSDEADCHAR => {}
        // Alt+F4 geht zum anderen PC. Schließen will das Fenster also höchstens Windows selbst.
        WM_CLOSE => {
            let _ = i.melden.unbounded_send(Post::Zurueck);
        }
        _ => return unsafe { DefWindowProcW(hwnd, was, w, l) },
    }
    LRESULT(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bild_passt_ins_fenster() {
        assert_eq!(einpassen((1000, 800), (1000, 800)), RECT { left: 0, top: 0, right: 1000, bottom: 800 });
        // Kleiner bleibt so groß, wie es ist, und liegt mittig.
        assert_eq!(einpassen((1000, 800), (600, 400)), RECT { left: 200, top: 200, right: 800, bottom: 600 });
        assert_eq!(einpassen((1000, 800), (2000, 1000)), RECT { left: 0, top: 150, right: 1000, bottom: 650 });
        assert_eq!(einpassen((0, 0), (2000, 1000)), RECT::default());
    }

    #[test]
    fn maus_trifft_den_richtigen_punkt() {
        assert_eq!(punkt((1000, 800), (1000, 800), 10, 20), (10, 20));
        assert_eq!(punkt((1000, 800), (2000, 1000), 500, 400), (1000, 500));
        // Am Rand und daneben bleibt sie am Rand.
        assert_eq!(punkt((1000, 800), (2000, 1000), 0, 0), (0, 0));
        assert_eq!(punkt((1000, 800), (2000, 1000), 5000, 5000), (1999, 999));
        assert_eq!(punkt((1000, 800), (2000, 1000), -5, 799), (0, 999));
    }

    #[test]
    fn lage_der_tasten() {
        // Pfeil links, rechtes Strg, Num, A
        assert_eq!(lage(VK_LEFT.0, 0x014B_0001), 0x14B);
        assert_eq!(lage(VK_CONTROL.0, 0x011D_0001), 0x11D);
        assert_eq!(lage(VK_NUMLOCK.0, 0x0145_0001), 0x45);
        assert_eq!(lage(VK_A.0, 0x001E_0001), 0x1E);
        // Beim Loslassen sind die obersten Bits gesetzt.
        assert_eq!(lage(VK_A.0, 0xC01E_0001_u32 as i32 as isize), 0x1E);
    }
}
