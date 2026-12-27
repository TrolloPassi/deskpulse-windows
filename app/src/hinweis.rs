//! Hinweise von Windows unten rechts. Dafür braucht es ein Zeichen neben der Uhr. Es ist nur da,
//! solange ein Hinweis zu sehen ist.

use futures::channel::mpsc::UnboundedSender;
use std::{cell::Cell, rc::Rc};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, WPARAM},
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Shell::{
                DefSubclassProc, NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_RESPECT_QUIET_TIME, NIM_ADD, NIM_DELETE,
                NIM_MODIFY, NIN_BALLOONTIMEOUT, NIN_BALLOONUSERCLICK, NOTIFYICONDATAW, RemoveWindowSubclass, SetWindowSubclass,
                Shell_NotifyIconW,
            },
            WindowsAndMessaging::{IDI_APPLICATION, LoadIconW, RegisterWindowMessageW, WM_LBUTTONUP, WM_NCDESTROY},
        },
    },
    core::{PCWSTR, w},
};

const NUMMER: u32 = 1;

pub struct Hinweise {
    hwnd: HWND,
    meldung: u32,
    /// Der Bereich, um den es im letzten Hinweis ging.
    bereich: Rc<Cell<usize>>,
}

struct Daten {
    meldung: u32,
    bereich: Rc<Cell<usize>>,
    geklickt: UnboundedSender<usize>,
}

const KENNUNG: usize = 2;

impl Hinweise {
    /// `geklickt` bekommt den Bereich, wenn jemand auf den Hinweis klickt.
    pub fn neu(hwnd: HWND, geklickt: UnboundedSender<usize>) -> Option<Self> {
        // SAFETY: Fester Text mit 0 am Ende. 0 heißt, es hat nicht geklappt.
        let meldung = unsafe { RegisterWindowMessageW(w!("DeskPulse.Hinweis")) };
        if meldung == 0 {
            return None;
        }
        let bereich = Rc::new(Cell::new(0));
        let daten = Box::into_raw(Box::new(Daten { meldung, bereich: bereich.clone(), geklickt }));
        // SAFETY: `daten` gehört ab jetzt dem Fenster, `lauschen` gibt es bei WM_NCDESTROY frei.
        if !unsafe { SetWindowSubclass(hwnd, Some(lauschen), KENNUNG, daten as usize) }.as_bool() {
            // SAFETY: Das Fenster hat es nicht genommen.
            drop(unsafe { Box::from_raw(daten) });
            return None;
        }
        Some(Self { hwnd, meldung, bereich })
    }

    /// Sagt, ob Windows den Hinweis angenommen hat. Zeigen muss es ihn nicht, etwa bei „Nicht stören".
    pub fn zeigen(&self, titel: &str, text: &str, bereich: usize) -> bool {
        let mut d = grund(self.hwnd);
        d.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_INFO;
        d.uCallbackMessage = self.meldung;
        // SAFETY: Nummer 1 ist das Symbol der App, `build.rs` legt es hinein. Das andere hat Windows immer.
        d.hIcon = unsafe {
            let ich = GetModuleHandleW(None).unwrap_or_default();
            LoadIconW(Some(ich.into()), PCWSTR(1 as _)).or_else(|_| LoadIconW(None, IDI_APPLICATION))
        }
        .unwrap_or_default();
        d.dwInfoFlags = NIIF_RESPECT_QUIET_TIME;
        fuellen(&mut d.szTip, "DeskPulse");
        fuellen(&mut d.szInfoTitle, titel);
        fuellen(&mut d.szInfo, text);
        self.bereich.set(bereich);
        // SAFETY: `d` ist vollständig und lebt bis nach den Aufrufen.
        unsafe { Shell_NotifyIconW(NIM_MODIFY, &d).as_bool() || Shell_NotifyIconW(NIM_ADD, &d).as_bool() }
    }
}

fn grund(hwnd: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW { cbSize: size_of::<NOTIFYICONDATAW>() as u32, hWnd: hwnd, uID: NUMMER, ..Default::default() }
}

/// Kürzt auf den Platz, den Windows hat, ohne ein Zeichen zu zerschneiden. Am Ende bleibt eine 0.
fn fuellen(ziel: &mut [u16], text: &str) {
    let mut n = 0;
    for c in text.chars() {
        let mut paar = [0; 2];
        let teil = c.encode_utf16(&mut paar);
        if n + teil.len() >= ziel.len() {
            break;
        }
        ziel[n..n + teil.len()].copy_from_slice(teil);
        n += teil.len();
    }
}

unsafe extern "system" fn lauschen(h: HWND, msg: u32, w: WPARAM, l: LPARAM, id: usize, daten: usize) -> LRESULT {
    // SAFETY: `daten` kam aus `Box::into_raw` und lebt, bis das Fenster geht.
    unsafe {
        let d = &*(daten as *const Daten);
        if msg == d.meldung {
            match l.0 as u32 {
                NIN_BALLOONUSERCLICK | WM_LBUTTONUP => {
                    let _ = Shell_NotifyIconW(NIM_DELETE, &grund(h));
                    let _ = d.geklickt.unbounded_send(d.bereich.get());
                }
                NIN_BALLOONTIMEOUT => {
                    let _ = Shell_NotifyIconW(NIM_DELETE, &grund(h));
                }
                _ => {}
            }
            return LRESULT(0);
        }
        if msg == WM_NCDESTROY {
            let _ = Shell_NotifyIconW(NIM_DELETE, &grund(h));
            let _ = RemoveWindowSubclass(h, Some(lauschen), id);
            drop(Box::from_raw(daten as *mut Daten));
        }
        DefSubclassProc(h, msg, w, l)
    }
}
