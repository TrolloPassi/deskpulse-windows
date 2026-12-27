//! SSH in einem Reiter: das installierte PuTTY, sein Fenster liegt in unserem.
//!
//! Passwort und Schlüssel des Servers fragt PuTTY selbst, DeskPulse bekommt davon nichts mit.

use deskpulse_kern::fern::{Aufruf, Rechner};
use futures::channel::mpsc::UnboundedSender;
use std::{
    cell::Cell,
    ffi::c_void,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    path::PathBuf,
    rc::Rc,
    sync::Once,
};
use windows::{
    Win32::{
        Foundation::{COLORREF, HANDLE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        Graphics::Gdi::{BLACK_BRUSH, ClientToScreen, GetStockObject, HBRUSH},
        System::{
            JobObjects::{
                AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
                JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation, SetInformationJobObject,
            },
            LibraryLoader::GetModuleHandleW,
            Threading::{
                CreateProcessW, INFINITE, PROCESS_CREATION_FLAGS, PROCESS_INFORMATION, STARTF_USESHOWWINDOW, STARTUPINFOW,
                WaitForSingleObject,
            },
        },
        UI::{
            Input::KeyboardAndMouse::{EnableWindow, SetFocus},
            Shell::{FOLDERID_ProgramFiles, FOLDERID_ProgramFilesX86, KF_FLAG_DEFAULT, SHGetKnownFolderPath},
            WindowsAndMessaging::*,
        },
    },
    core::{BOOL, HSTRING, PCWSTR, PWSTR, w},
};

pub enum Post {
    /// Das Fenster ist da.
    Da,
    /// PuTTY ist zu, abgemeldet oder nach einem Fehler.
    Zu,
}

const RAHMEN: usize = 1;
const KLASSE: PCWSTR = w!("DeskPulseTerminal");

#[derive(Clone)]
pub struct Terminal(Rc<Innen>);

struct Innen {
    hwnd: HWND,
    eltern: HWND,
    putty: Cell<HWND>,
    melden: UnboundedSender<Post>,
    platz: Cell<RECT>,
    sichtbar: Cell<bool>,
    /// Die Tastatur war zuletzt hier.
    fokus: Cell<bool>,
    /// Geht er zu, beendet Windows auch PuTTY, selbst wenn die App abstürzt.
    _job: OwnedHandle,
}

impl Drop for Innen {
    fn drop(&mut self) {
        // SAFETY: Das Fenster gehört uns, danach zeigt es auf nichts mehr.
        unsafe {
            SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, 0);
            let _ = DestroyWindow(self.hwnd);
            let _ = EnableWindow(self.eltern, true);
        }
    }
}

/// Nur aus „Programme“, dort darf bloß ein Admin schreiben.
pub fn programm() -> Option<PathBuf> {
    [FOLDERID_ProgramFiles, FOLDERID_ProgramFilesX86].iter().find_map(|o| {
        // SAFETY: Windows gibt einen Text heraus, der danach freigegeben wird.
        let ordner = unsafe {
            let p = SHGetKnownFolderPath(o, KF_FLAG_DEFAULT, None).ok()?;
            let t = p.to_string().ok();
            windows::Win32::System::Com::CoTaskMemFree(Some(p.0.cast()));
            t?
        };
        Some(PathBuf::from(ordner).join("PuTTY").join("putty.exe")).filter(|p| p.is_file())
    })
}

/// Die Wörter für PuTTY. Name und Adresse sind schon geprüft, darin stehen weder Leerzeichen noch Anführungszeichen.
fn worte(r: &Rechner) -> Option<Vec<String>> {
    let Ok(Aufruf::Ssh(_)) = r.aufruf() else { return None };
    let (host, port) = r.ziel().ok()?;
    let mut l = vec!["-ssh".to_string()];
    if let Some(p) = port {
        l.extend(["-P".into(), p.to_string()]);
    }
    if !r.benutzer.is_empty() {
        l.extend(["-l".into(), r.benutzer.clone()]);
    }
    // Nur für Prüfungen mit `--fern`: Der Schlüssel des Testservers soll nicht bei PuTTY gespeichert werden.
    if crate::draussen::gesperrt()
        && let Ok(s) = std::env::var("FERN_SCHLUESSEL")
    {
        l.extend(["-hostkey".into(), s]);
    }
    l.push(host.into());
    Some(l)
}

impl Terminal {
    pub fn neu(eltern: HWND, r: &Rechner, melden: UnboundedSender<Post>) -> Option<Self> {
        static KLASSE_DA: Once = Once::new();
        let programm = programm()?;
        let zeile = format!("\"{}\" {}", programm.display(), worte(r)?.join(" "));
        // SAFETY: Fenster, Prozess und Auftrag gehören uns und werden in `drop` wieder frei.
        unsafe {
            let instanz = GetModuleHandleW(None).ok()?.into();
            KLASSE_DA.call_once(|| {
                RegisterClassW(&WNDCLASSW {
                    lpfnWndProc: Some(empfang),
                    hInstance: instanz,
                    lpszClassName: KLASSE,
                    hbrBackground: HBRUSH(GetStockObject(BLACK_BRUSH).0),
                    ..Default::default()
                });
            });
            let job = OwnedHandle::from_raw_handle(CreateJobObjectW(None, PCWSTR::null()).ok()?.0);
            let mut grenze = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            grenze.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let groesse = size_of_val(&grenze) as u32;
            SetInformationJobObject(
                HANDLE(job.as_raw_handle()),
                JobObjectExtendedLimitInformation,
                (&raw const grenze).cast(),
                groesse,
            )
            .ok()?;

            // Unsichtbar, bis es in unserem Fenster liegt.
            let start = STARTUPINFOW {
                cb: size_of::<STARTUPINFOW>() as u32,
                dwFlags: STARTF_USESHOWWINDOW,
                wShowWindow: SW_HIDE.0 as u16,
                ..Default::default()
            };
            let mut wer = PROCESS_INFORMATION::default();
            let mut zeile: Vec<u16> = zeile.encode_utf16().chain([0]).collect();
            CreateProcessW(
                &HSTRING::from(programm.as_path()),
                Some(PWSTR(zeile.as_mut_ptr())),
                None,
                None,
                false,
                PROCESS_CREATION_FLAGS(0),
                None,
                None,
                &start,
                &mut wer,
            )
            .ok()?;
            drop(OwnedHandle::from_raw_handle(wer.hThread.0));
            let prozess = OwnedHandle::from_raw_handle(wer.hProcess.0);
            let _ = AssignProcessToJobObject(HANDLE(job.as_raw_handle()), HANDLE(prozess.as_raw_handle()));

            let hwnd = CreateWindowExW(
                WS_EX_LAYERED,
                KLASSE,
                w!(""),
                WS_CHILD | WS_CLIPSIBLINGS | WS_CLIPCHILDREN,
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
            // Eine eigene Fläche, siehe `fernbild.rs`.
            let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA);
            let innen = Rc::new(Innen {
                hwnd,
                eltern,
                putty: Cell::default(),
                melden: melden.clone(),
                platz: Cell::default(),
                sichtbar: Cell::new(false),
                fokus: Cell::new(false),
                _job: job,
            });
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, Rc::as_ptr(&innen) as isize);
            let (kasten, pid) = (hwnd.0 as usize, wer.dwProcessId);
            std::thread::spawn(move || {
                let laeuft = |ms| WaitForSingleObject(HANDLE(prozess.as_raw_handle()), ms).0 != 0;
                for _ in 0..200 {
                    if let Some(p) = fenster_von(pid) {
                        let _ = PostMessageW(Some(HWND(kasten as *mut c_void)), WM_APP, WPARAM(p.0 as usize), LPARAM(0));
                        break;
                    }
                    if !laeuft(50) {
                        break;
                    }
                }
                laeuft(INFINITE);
                let _ = melden.unbounded_send(Post::Zu);
            });
            Some(Self(innen))
        }
    }

    pub fn platzieren(&self, platz: RECT) {
        if self.0.platz.replace(platz) != platz {
            self.0.hinlegen();
        }
    }

    pub fn zeigen(&self, an: bool) {
        if self.0.sichtbar.replace(an) != an {
            let _ = unsafe { ShowWindow(self.0.hwnd, if an { SW_SHOWNA } else { SW_HIDE }) };
        }
    }

    pub fn fokus(&self) {
        self.0.tastatur();
    }

    pub fn wieder_fokus(&self) {
        if self.0.sichtbar.get() && self.0.fokus.get() {
            self.0.tastatur();
        }
    }

    /// Die Tastatur gehört wieder der App.
    pub fn loslassen(&self) {
        self.0.fokus.set(false);
    }
}

/// Das Hauptfenster von PuTTY, auch solange es unsichtbar ist. Rückfragen haben eine andere Klasse.
fn fenster_von(pid: u32) -> Option<HWND> {
    struct Suche(u32, Option<HWND>);
    unsafe extern "system" fn ansehen(h: HWND, l: LPARAM) -> BOOL {
        // SAFETY: `l` zeigt auf die Suche unten, die bis zum Ende von `EnumWindows` lebt.
        let s = unsafe { &mut *(l.0 as *mut Suche) };
        let (mut wem, mut name) = (0, [0u16; 16]);
        let n = unsafe {
            GetWindowThreadProcessId(h, Some(&mut wem));
            GetClassNameW(h, &mut name)
        } as usize;
        if wem == s.0 && String::from_utf16_lossy(&name[..n]) == "PuTTY" {
            s.1 = Some(h);
        }
        s.1.is_none().into()
    }
    let mut s = Suche(pid, None);
    let _ = unsafe { EnumWindows(Some(ansehen), LPARAM(&raw mut s as isize)) };
    s.1
}

impl Innen {
    fn tastatur(&self) {
        self.fokus.set(true);
        if !self.putty.get().is_invalid() {
            let _ = unsafe { SetFocus(Some(self.putty.get())) };
        }
    }

    fn hinlegen(&self) {
        let p = self.platz.get();
        // SAFETY: Das Fenster gehört uns.
        let _ =
            unsafe { SetWindowPos(self.hwnd, Some(HWND_TOP), p.left, p.top, p.right - p.left, p.bottom - p.top, SWP_NOACTIVATE) };
        self.einpassen();
    }

    /// PuTTY besteht auf seinem Rahmen. Er liegt darum außerhalb unseres Fensters, wo ihn niemand sieht.
    fn einpassen(&self) {
        let (putty, p) = (self.putty.get(), self.platz.get());
        let (b, h) = (p.right - p.left, p.bottom - p.top);
        // Ohne Platz bekäme PuTTY nur eine Spalte und bräche alles nach jedem Buchstaben um.
        if putty.is_invalid() || b < 50 || h < 50 {
            return;
        }
        // SAFETY: Ist PuTTY inzwischen zu, schlagen die Aufrufe nur fehl.
        unsafe {
            let (mut ganz, mut innen, mut kasten) = (RECT::default(), RECT::default(), RECT::default());
            let mut ecke = POINT::default();
            if GetWindowRect(putty, &mut ganz).is_err()
                || GetClientRect(putty, &mut innen).is_err()
                || GetWindowRect(self.hwnd, &mut kasten).is_err()
                || !ClientToScreen(putty, &mut ecke).as_bool()
            {
                return;
            }
            // Rechts ist der Rahmen so breit wie links, dazwischen liegt der Rollbalken und bleibt.
            let (links, oben) = (ecke.x - ganz.left, ecke.y - ganz.top);
            let unten = ganz.bottom - ecke.y - innen.bottom;
            let soll = (-links, -oben, b + 2 * links, h + oben + unten);
            let ist = (ganz.left - kasten.left, ganz.top - kasten.top, ganz.right - ganz.left, ganz.bottom - ganz.top);
            if soll != ist {
                let _ =
                    SetWindowPos(putty, None, soll.0, soll.1, soll.2, soll.3, SWP_NOACTIVATE | SWP_NOZORDER | SWP_ASYNCWINDOWPOS);
            }
        }
    }

    fn aufnehmen(&self, putty: HWND) {
        // SAFETY: Ist PuTTY inzwischen zu, schlagen die Aufrufe nur fehl.
        unsafe {
            let stil = GetWindowLongPtrW(putty, GWL_STYLE) as u32 & !WS_POPUP.0 | WS_CHILD.0;
            SetWindowLongPtrW(putty, GWL_STYLE, stil as isize);
            if SetParent(putty, Some(self.hwnd)).is_err() {
                return;
            }
            self.putty.set(putty);
            self.einpassen();
            let _ = ShowWindowAsync(putty, SW_SHOWNA);
            // Den Rahmen ändert PuTTY nach dem Start und bei neuen Einstellungen, die Größe rundet es auf ganze Zeichen.
            SetTimer(Some(self.hwnd), RAHMEN, 250, None);
        }
        let _ = self.melden.unbounded_send(Post::Da);
    }
}

unsafe extern "system" fn empfang(hwnd: HWND, was: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // SAFETY: Wie in `fernbild.rs`: gilt, solange er gesetzt ist, und die eigene Nummer hält ihn am Leben.
    let i = unsafe {
        let p = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Innen;
        if p.is_null() {
            return DefWindowProcW(hwnd, was, w, l);
        }
        Rc::increment_strong_count(p);
        Rc::from_raw(p)
    };
    match was {
        WM_APP => i.aufnehmen(HWND(w.0 as *mut c_void)),
        WM_TIMER => i.einpassen(),
        WM_SETFOCUS => i.tastatur(),
        // Ein Klick in PuTTY.
        WM_PARENTNOTIFY if matches!(w.0 as u16 as u32, WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN) => i.tastatur(),
        _ => return unsafe { DefWindowProcW(hwnd, was, w, l) },
    }
    LRESULT(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use deskpulse_kern::fern::Art;

    #[test]
    fn worte_fuer_putty() {
        let r = |adresse: &str, benutzer: &str, art| Rechner {
            adresse: adresse.into(),
            benutzer: benutzer.into(),
            art,
            ..Default::default()
        };
        let l = |x: &Rechner| worte(x).map(|l| l.join(" "));
        assert_eq!(l(&r("wiki.example", "", Art::Ssh)).unwrap(), "-ssh wiki.example");
        assert_eq!(l(&r("wiki.example:2222", "jana", Art::Ssh)).unwrap(), "-ssh -P 2222 -l jana wiki.example");
        // Nichts davon darf ein Schalter oder ein zweites Wort werden.
        for (a, b) in [("-load x", ""), ("a b", ""), ("a\" -m c", ""), ("a.example", "-pw x"), ("a.example", "x y")] {
            assert_eq!(l(&r(a, b, Art::Ssh)), None, "{a} {b}");
        }
        assert_eq!(l(&r("pc.example", "", Art::Rdp)), None);
    }
}
