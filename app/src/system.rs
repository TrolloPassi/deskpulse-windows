//! Was GPUI von Windows nicht liefert, direkt über die Windows-API.

use deskpulse_kern::{ablage::laden, einstellungen::Einstellungen, fern::Rechner, systeme::Seite, t};
use deskpulse_konto::tresor::{self, Dienst};
use futures::channel::mpsc::UnboundedSender;
use gpui_kit::Window;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{
    path::PathBuf,
    sync::OnceLock,
    sync::atomic::{AtomicBool, AtomicU8, Ordering::Relaxed},
    time::Duration,
};
use windows::ApplicationModel::{Package, StartupTask, StartupTaskState};
use windows::Win32::{
    Foundation::{
        CloseHandle, ERROR_ALREADY_EXISTS, ERROR_FILE_NOT_FOUND, FILETIME, GetLastError, HWND, LPARAM, LRESULT, WPARAM,
    },
    Graphics::Gdi::{COLOR_HIGHLIGHT, COLOR_HIGHLIGHTTEXT, COLOR_WINDOW, COLOR_WINDOWTEXT, GetSysColor, SYS_COLOR_INDEX},
    System::Shutdown::{ShutdownBlockReasonCreate, ShutdownBlockReasonDestroy},
    System::{
        ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX},
        Registry::{
            HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, REG_SZ, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegGetValueW,
            RegSetKeyValueW,
        },
        Threading::{CreateMutexW, GetCurrentProcess, GetProcessTimes, OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject},
    },
    UI::{
        Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW},
        Input::KeyboardAndMouse::{GetFocus, GetKeyState, SetFocus, VK_CONTROL, VK_MENU, VK_SHIFT},
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::{
            ASFW_ANY, AllowSetForegroundWindow, GetForegroundWindow, GetSystemMetrics, HWND_BROADCAST, IsIconic, PostMessageW,
            RegisterWindowMessageW, SM_REMOTESESSION, SPI_GETCLIENTAREAANIMATION, SPI_GETHIGHCONTRAST, SW_RESTORE,
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SetForegroundWindow, ShowWindow, SystemParametersInfoW, WA_ACTIVE, WM_ACTIVATE,
            WM_ENDSESSION, WM_LBUTTONDOWN, WM_NCDESTROY, WM_QUERYENDSESSION, WM_RBUTTONDOWN, WM_SETTINGCHANGE, WM_SYSCOLORCHANGE,
        },
    },
};
use windows::core::{HSTRING, PCWSTR, w};

pub fn hoher_kontrast() -> bool {
    let mut k = HIGHCONTRASTW { cbSize: size_of::<HIGHCONTRASTW>() as u32, ..Default::default() };
    let ok = unsafe {
        SystemParametersInfoW(SPI_GETHIGHCONTRAST, k.cbSize, Some((&raw mut k).cast()), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0))
    };
    ok.is_ok() && k.dwFlags.contains(HCF_HIGHCONTRASTON)
}

pub struct Kontrastfarben {
    pub grund: u32,
    pub text: u32,
    pub wahl: u32,
    pub auf_wahl: u32,
}

pub fn kontrastfarben() -> Kontrastfarben {
    // Windows liefert 0x00BBGGRR.
    let f = |i: SYS_COLOR_INDEX| unsafe { GetSysColor(i) }.swap_bytes() >> 8;
    Kontrastfarben {
        grund: f(COLOR_WINDOW),
        text: f(COLOR_WINDOWTEXT),
        wahl: f(COLOR_HIGHLIGHT),
        auf_wahl: f(COLOR_HIGHLIGHTTEXT),
    }
}

/// „Animationseffekte" in den Einstellungen von Windows.
pub fn bewegung_erwuenscht() -> bool {
    let mut an = windows::core::BOOL(1);
    let _ = unsafe {
        SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some((&raw mut an).cast()), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0))
    };
    an.as_bool()
}

pub fn umschalt_gedrueckt() -> bool {
    unsafe { GetKeyState(VK_SHIFT.0 as i32) < 0 }
}

pub fn strg_gedrueckt() -> bool {
    // AltGr kommt als Strg und Alt zusammen, damit tippt man Zeichen wie @.
    unsafe { GetKeyState(VK_CONTROL.0 as i32) < 0 && GetKeyState(VK_MENU.0 as i32) >= 0 }
}

/// Holt die Tastatur aus dem WebView2 zurück ins Fenster.
pub fn tastatur_zurueck(hwnd: HWND) {
    let _ = unsafe { SetFocus(Some(hwnd)) };
}

/// GPUI 0.3 zeigt das Fenster, bevor der Anschluss für Vorleser steht, und verpasst
/// dabei „Fenster ist aktiv". Ohne diese zweite Meldung erfährt ein Vorleser den
/// Fokus erst nach dem nächsten Fensterwechsel.
pub fn aktiv_nachmelden(hwnd: HWND) {
    unsafe {
        if GetForegroundWindow() == hwnd {
            let _ = PostMessageW(Some(hwnd), WM_ACTIVATE, WPARAM(WA_ACTIVE as usize), LPARAM(0));
        }
    }
}

/// Arbeitet gerade jemand in diesem Fenster?
pub fn vorne(hwnd: HWND) -> bool {
    // SAFETY: Fragt nur.
    unsafe { GetForegroundWindow() == hwnd }
}

pub fn fernsitzung() -> bool {
    unsafe { GetSystemMetrics(SM_REMOTESESSION) != 0 }
}

pub fn fenster(window: &Window) -> Option<HWND> {
    match HasWindowHandle::window_handle(window).ok()?.as_raw() {
        RawWindowHandle::Win32(h) => Some(HWND(h.hwnd.get() as *mut _)),
        _ => None,
    }
}

/// Schiebt ein Testfenster rechts neben alle Bildschirme. Es läuft weiter, stört aber niemanden.
pub fn beiseite(hwnd: HWND) {
    use windows::Win32::UI::WindowsAndMessaging::{
        GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_XVIRTUALSCREEN, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, SetWindowPos,
    };
    // SAFETY: Das Fenster gehört uns, mehr als seinen Platz ändert der Aufruf nicht.
    unsafe {
        let x = GetSystemMetrics(SM_XVIRTUALSCREEN) + GetSystemMetrics(SM_CXVIRTUALSCREEN) + 50;
        let _ = SetWindowPos(hwnd, None, x, 0, 0, 0, SWP_NOACTIVATE | SWP_NOSIZE | SWP_NOZORDER);
    }
}

/// Was Windows meldet und GPUI nicht weitergibt.
pub enum Windows {
    Geaendert,
    /// Es fährt herunter oder meldet ab. Es wartet, bis die App zu ist.
    Ende,
}

/// Ob beim Herunterfahren noch etwas verloren ginge: 0 nichts, 1 das sichert die App selbst, 2 braucht jemanden.
pub static ANGEFANGEN: AtomicU8 = AtomicU8::new(0);
pub const BRAUCHT_DICH: u8 = 2;

/// Meldet jede Änderung an den Einstellungen von Windows: Kontrast, Farben, Bewegung.
/// GPUI selbst meldet nur den Wechsel zwischen Hell und Dunkel.
pub fn beobachten(hwnd: HWND, melden: UnboundedSender<Windows>) {
    unsafe extern "system" fn lauschen(h: HWND, msg: u32, w: WPARAM, l: LPARAM, id: usize, daten: usize) -> LRESULT {
        unsafe {
            if msg == nach_vorn() && msg != 0 {
                if IsIconic(h).as_bool() {
                    let _ = ShowWindow(h, SW_RESTORE);
                }
                let _ = SetForegroundWindow(h);
                return LRESULT(0);
            }
            // Erst ab dann nimmt die Taskleiste etwas an. Es kommt noch einmal, wenn der Explorer neu startet.
            let msg = if msg == leiste_da() && msg != 0 { WM_SETTINGCHANGE } else { msg };
            match msg {
                WM_SETTINGCHANGE | WM_SYSCOLORCHANGE => {
                    let _ = (*(daten as *const UnboundedSender<Windows>)).unbounded_send(Windows::Geaendert);
                }
                // GPUI beendet die App sonst sofort, ohne zu fragen.
                WM_QUERYENDSESSION if ANGEFANGEN.load(Relaxed) > 0 => {
                    let selbst = ANGEFANGEN.load(Relaxed) < BRAUCHT_DICH;
                    let grund =
                        if selbst { t!("Angefangenes wird gesichert.") } else { t!("Hier ist noch etwas nicht gesichert.") };
                    let _ = ShutdownBlockReasonCreate(h, &windows::core::HSTRING::from(grund));
                    let _ = (*(daten as *const UnboundedSender<Windows>)).unbounded_send(Windows::Ende);
                    return LRESULT(0);
                }
                // Ein alter Grund stünde sonst noch auf dem Bildschirm von Windows.
                WM_QUERYENDSESSION => {
                    let _ = ShutdownBlockReasonDestroy(h);
                }
                WM_ENDSESSION if w.0 == 0 => {
                    let _ = ShutdownBlockReasonDestroy(h);
                }
                // Lag die Tastatur im WebView2, holt ein Klick ins Fenster sie nicht von selbst zurück.
                WM_LBUTTONDOWN | WM_RBUTTONDOWN if GetFocus() != h => {
                    let _ = SetFocus(Some(h));
                }
                WM_NCDESTROY => {
                    let _ = RemoveWindowSubclass(h, Some(lauschen), id);
                    drop(Box::from_raw(daten as *mut UnboundedSender<Windows>));
                }
                _ => {}
            }
            DefSubclassProc(h, msg, w, l)
        }
    }
    let daten = Box::into_raw(Box::new(melden));
    if !unsafe { SetWindowSubclass(hwnd, Some(lauschen), 1, daten as usize) }.as_bool() {
        drop(unsafe { Box::from_raw(daten) });
    }
}

fn leiste_da() -> u32 {
    // SAFETY: Fester Text mit 0 am Ende. Derselbe Text gibt immer dieselbe Nummer.
    unsafe { RegisterWindowMessageW(w!("TaskbarButtonCreated")) }
}

fn nach_vorn() -> u32 {
    // SAFETY: Fester Text mit 0 am Ende. Derselbe Text gibt immer dieselbe Nummer.
    unsafe { RegisterWindowMessageW(w!("DeskPulse.NachVorn")) }
}

static NEUSTART: AtomicBool = AtomicBool::new(false);

/// Ob DeskPulse nach dem Schließen von selbst wieder aufgeht.
pub fn neustart(an: bool) {
    NEUSTART.store(an, Relaxed);
}

/// Ganz am Ende: Startet dieselbe Programmdatei mit denselben Schaltern. Die neue wartet, bis diese hier fertig ist.
pub fn neu_starten() {
    if !NEUSTART.load(Relaxed) {
        return;
    }
    let Ok(pfad) = std::env::current_exe() else { return };
    let mut worte: Vec<_> = std::env::args_os().skip(1).collect();
    if let Some(i) = worte.iter().position(|w| w == NACH) {
        worte.drain(i..(i + 2).min(worte.len()));
    }
    let _ = std::process::Command::new(pfad).args(worte).arg(NACH).arg(std::process::id().to_string()).spawn();
}

pub const NACH: &str = "--nach";

/// Wartet, bis das alte DeskPulse zu ist. Sonst käme nur das nach vorn, und dieses hier ginge wieder zu.
pub fn abwarten(nummer: u32) {
    // SAFETY: Der Griff gehört nur uns und geht danach zu.
    unsafe {
        if let Ok(p) = OpenProcess(PROCESS_SYNCHRONIZE, false, nummer) {
            WaitForSingleObject(p, 20_000);
            let _ = CloseHandle(p);
        }
    }
}

/// Läuft DeskPulse schon? Zwei überschrieben sich gegenseitig die Einstellungen. Dann kommt das andere nach vorn.
/// Der Griff bleibt bis zum Ende offen, Windows räumt ihn auf.
pub fn schon_da() -> bool {
    // SAFETY: Fester Text mit 0 am Ende.
    let neu = unsafe { CreateMutexW(None, false, w!("Local\\DeskPulse.Laeuft")) };
    // SAFETY: Liest nur, was der Aufruf davor hinterließ.
    if neu.is_err() || unsafe { GetLastError() } != ERROR_ALREADY_EXISTS {
        return false;
    }
    // SAFETY: Eine Nachricht an alle Fenster, die nur DeskPulse versteht.
    unsafe {
        let _ = AllowSetForegroundWindow(ASFW_ANY);
        let _ = PostMessageW(Some(HWND_BROADCAST), nach_vorn(), WPARAM(0), LPARAM(0));
    }
    true
}

/// Zeit seit dem Start des Prozesses, samt Laden der Programmdatei.
pub fn seit_start() -> Duration {
    let (mut start, mut a, mut b, mut c) = Default::default();
    if unsafe { GetProcessTimes(GetCurrentProcess(), &mut start, &mut a, &mut b, &mut c) }.is_err() {
        return Duration::ZERO;
    }
    let FILETIME { dwLowDateTime: tief, dwHighDateTime: hoch } = start;
    // FILETIME zählt 100 ns seit 1601, die Unix-Zeit beginnt 11644473600 s später.
    let start = Duration::from_nanos((((hoch as u64) << 32 | tief as u64) - 116_444_736_000_000_000) * 100);
    std::time::UNIX_EPOCH.elapsed().unwrap_or_default().saturating_sub(start)
}

const AUTOSTART: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const AUTOSTART_NAME: PCWSTR = w!("DeskPulse");

/// So steht diese Programmdatei im Autostart. In Anführungszeichen, der Pfad kann Leerzeichen haben.
fn autostart_befehl() -> Option<Vec<u16>> {
    let pfad = std::env::current_exe().ok()?;
    Some(format!("\"{}\"\0", pfad.display()).encode_utf16().collect())
}

/// Aus dem Microsoft Store. Dort hat die App ein eigenes Abbild der Registry, der Autostart läuft über Windows selbst.
pub fn aus_store() -> bool {
    static DA: OnceLock<bool> = OnceLock::new();
    *DA.get_or_init(|| Package::Current().is_ok())
}

/// Heißt genauso im Paket, siehe `werkzeug/storepaket.py`.
fn aufgabe() -> windows::core::Result<StartupTask> {
    StartupTask::GetAsync(&HSTRING::from("DeskPulse"))?.join()
}

/// Startet Windows genau diese Programmdatei mit?
pub fn autostart() -> bool {
    if aus_store() {
        let an = |s| s == StartupTaskState::Enabled || s == StartupTaskState::EnabledByPolicy;
        return aufgabe().and_then(|a| a.State()).is_ok_and(an);
    }
    let Some(soll) = autostart_befehl() else { return false };
    let mut ist = vec![0u16; 1024];
    let mut bytes = size_of_val(ist.as_slice()) as u32;
    // SAFETY: Windows schreibt höchstens `bytes` in den Puffer und beendet den Text mit 0.
    let r = unsafe {
        let ziel = Some(ist.as_mut_ptr().cast());
        RegGetValueW(HKEY_CURRENT_USER, AUTOSTART, AUTOSTART_NAME, RRF_RT_REG_SZ, None, ziel, Some(&mut bytes))
    };
    r.is_ok() && ist.starts_with(&soll)
}

/// Trägt die App in den Autostart ein oder nimmt sie heraus, nur für den angemeldeten Benutzer.
pub fn autostart_setzen(an: bool) -> Result<(), String> {
    let nein = || t!("Windows lässt das nicht zu. Vielleicht sperrt es eine Richtlinie.").to_string();
    if aus_store() {
        let a = aufgabe().map_err(|_| nein())?;
        if !an {
            return a.Disable().map_err(|_| nein());
        }
        return match a.RequestEnableAsync().and_then(|w| w.join()) {
            Ok(StartupTaskState::Enabled | StartupTaskState::EnabledByPolicy) => Ok(()),
            // Was jemand im Task-Manager ausschaltet, darf keine App wieder einschalten.
            Ok(StartupTaskState::DisabledByUser) => {
                Err(t!("Im Task-Manager ist der Autostart für DeskPulse aus. Schalte ihn dort wieder ein.").into())
            }
            _ => Err(nein()),
        };
    }
    let r = if an {
        let befehl = autostart_befehl().ok_or_else(nein)?;
        let bytes = size_of_val(befehl.as_slice()) as u32;
        // SAFETY: Der Text lebt bis nach dem Aufruf und endet mit 0.
        unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, AUTOSTART, AUTOSTART_NAME, REG_SZ.0, Some(befehl.as_ptr().cast()), bytes) }
    } else {
        // SAFETY: Beide Texte sind fest und enden mit 0.
        unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, AUTOSTART, AUTOSTART_NAME) }
    };
    if r.is_ok() || (!an && r == ERROR_FILE_NOT_FOUND) { Ok(()) } else { Err(nein()) }
}

/// Die Baunummer von Windows, wie sie auch „winver“ zeigt.
pub fn windows_bau() -> String {
    let mut text = [0u16; 32];
    let mut bytes = size_of_val(&text) as u32;
    // SAFETY: Windows schreibt höchstens `bytes` in den Puffer und beendet den Text mit 0.
    let r = unsafe {
        let ziel = Some(text.as_mut_ptr().cast());
        let wo = w!("SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion");
        RegGetValueW(HKEY_LOCAL_MACHINE, wo, w!("CurrentBuild"), RRF_RT_REG_SZ, None, ziel, Some(&mut bytes))
    };
    let ende = text.iter().position(|z| *z == 0).unwrap_or(0);
    if r.is_ok() { String::from_utf16_lossy(&text[..ende]) } else { "unbekannt".into() }
}

/// Was die Firma für alle festlegt. Diesen Teil der Registry ändert nur ein Admin, meist mit einer Gruppenrichtlinie.
#[derive(Clone, Copy)]
pub enum Vorgabe {
    /// Mails zum Lesen ohne Verbindung.
    Lokal,
    /// Bei GitHub nach einer neuen Fassung sehen.
    Fassung,
}

/// Nichts, wenn die Firma es jedem selbst überlässt. Gilt ab dem Start.
pub fn vorgabe(v: Vorgabe) -> Option<bool> {
    static ALLE: std::sync::LazyLock<[Option<bool>; 2]> = std::sync::LazyLock::new(|| {
        // Tests und Proben sollen auf jedem PC gleich laufen.
        if crate::draussen::gesperrt() || cfg!(test) {
            return [None; 2];
        }
        [w!("OfflineMail"), w!("UpdateCheck")].map(|name| {
            let mut zahl = 0u32;
            let mut bytes = size_of::<u32>() as u32;
            // SAFETY: Windows schreibt höchstens vier Byte in die Zahl.
            let r = unsafe {
                let ziel = Some((&raw mut zahl).cast());
                let wo = w!("SOFTWARE\\Policies\\DeskPulse");
                RegGetValueW(HKEY_LOCAL_MACHINE, wo, name, RRF_RT_REG_DWORD, None, ziel, Some(&mut bytes))
            };
            r.is_ok().then_some(zahl != 0)
        })
    });
    ALLE[v as usize]
}

/// Ob Mails zum Lesen ohne Verbindung auf diesen PC sollen.
pub fn lokal(w: &Einstellungen) -> bool {
    static SERVER: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| {
        let mut text = [0u16; 32];
        let mut bytes = size_of_val(&text) as u32;
        // SAFETY: Windows schreibt höchstens `bytes` in den Puffer und beendet den Text mit 0.
        let r = unsafe {
            let ziel = Some(text.as_mut_ptr().cast());
            let wo = w!("SYSTEM\\CurrentControlSet\\Control\\ProductOptions");
            RegGetValueW(HKEY_LOCAL_MACHINE, wo, w!("ProductType"), RRF_RT_REG_SZ, None, ziel, Some(&mut bytes))
        };
        // „WinNT“ heißt ein gewöhnlicher PC, alles andere ist ein Server.
        r.is_ok() && !text.starts_with(&"WinNT\0".encode_utf16().collect::<Vec<_>>())
    });
    vorgabe(Vorgabe::Lokal).or(w.lokal).unwrap_or(!*SERVER)
}

/// Wer Tickets oder Systeme schon eingerichtet hat, behält sie, auch wenn er nie etwas dazu eingestellt hat.
pub fn bereiche_behalten(w: &mut Einstellungen) {
    let zugang = |d| !tresor::alle(d).is_empty();
    let rechner = || ordner().is_some_and(|o| !laden::<Vec<Rechner>>(&o.join("fern.json")).is_empty());
    let seiten = || ordner().is_some_and(|o| !laden::<Vec<Seite>>(&o.join("seiten.json")).is_empty());
    if w.tickets.is_none() && zugang(Dienst::Zammad) {
        w.tickets = Some(true);
    }
    if w.systeme.is_none() && (zugang(Dienst::Proxmox) || rechner() || seiten()) {
        w.systeme = Some(true);
    }
}

/// Ob Windows selbst auf Deutsch ist, egal aus welchem Land.
pub fn deutsch() -> bool {
    const DEUTSCH: u16 = 7;
    // SAFETY: Liest nur eine Zahl.
    unsafe { windows::Win32::Globalization::GetUserDefaultUILanguage() & 0x3ff == DEUTSCH }
}

/// Wie groß Text sein soll, eingestellt in Windows unter Barrierefreiheit. In Prozent.
pub fn textgroesse() -> u32 {
    let mut wert = 0u32;
    let mut bytes = size_of_val(&wert) as u32;
    // SAFETY: Ein DWORD passt genau in `wert`.
    let r = unsafe {
        let ziel = Some((&raw mut wert).cast());
        let wo = w!("Software\\Microsoft\\Accessibility");
        RegGetValueW(HKEY_CURRENT_USER, wo, w!("TextScaleFactor"), RRF_RT_REG_DWORD, None, ziel, Some(&mut bytes))
    };
    // Mehr als 175 sprengt die Spalten, das bietet auch die App nicht an.
    if r.is_ok() { wert.clamp(100, 175) } else { 100 }
}

/// So viel vom Stapel hat dieser Faden bisher höchstens gebraucht, in KB. Was einmal belegt war, bleibt es.
pub fn stapel() -> usize {
    use windows::Win32::System::{
        Memory::{MEM_COMMIT, MEMORY_BASIC_INFORMATION, PAGE_GUARD, VirtualQuery},
        Threading::GetCurrentThreadStackLimits,
    };
    let (mut unten, mut oben) = (0, 0);
    // SAFETY: Beide schreiben nur in die eigenen Variablen.
    unsafe { GetCurrentThreadStackLimits(&mut unten, &mut oben) };
    let mut ab = unten;
    while ab < oben {
        let mut m = MEMORY_BASIC_INFORMATION::default();
        if unsafe { VirtualQuery(Some(ab as *const _), &mut m, size_of_val(&m)) } == 0 {
            return 0;
        }
        if m.State == MEM_COMMIT && !m.Protect.contains(PAGE_GUARD) {
            break;
        }
        ab = m.BaseAddress as usize + m.RegionSize;
    }
    (oben - ab) / 1024
}

/// Wie viel Speicher die App gerade für sich hat, in MB.
pub fn speicher() -> usize {
    let mut m = PROCESS_MEMORY_COUNTERS_EX::default();
    let laenge = size_of_val(&m) as u32;
    // SAFETY: `m` ist genau so groß, wie es `laenge` sagt.
    let r = unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), (&raw mut m).cast(), laenge) };
    if r.as_bool() { m.PrivateUsage >> 20 } else { 0 }
}

pub fn ordner() -> Option<PathBuf> {
    if crate::draussen::gesperrt() {
        return Some(std::env::temp_dir().join(format!("deskpulse-nutzer-{}", std::process::id())));
    }
    Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("DeskPulse-Probe"))
}

#[cfg(test)]
mod neustart_tests {
    /// Die neue Fassung wartet auf die alte, und auf eine, die schon weg ist, gar nicht.
    #[test]
    fn wartet_bis_die_alte_zu_ist() {
        let mut alt = std::process::Command::new("ping")
            .args(["-n", "2", "127.0.0.1"])
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        super::abwarten(alt.id());
        assert!(alt.try_wait().unwrap().is_some());
        super::abwarten(alt.id());
    }
}
