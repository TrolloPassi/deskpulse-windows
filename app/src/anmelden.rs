//! Fragt mit dem Fenster von Windows nach Benutzer und Passwort, wie Outlook. Was jemand eintippt, sieht nur Windows,
//! und von dort geht es verschlüsselt in den Tresor oder an den Mailserver.

use deskpulse_kern::{t, tf};
use deskpulse_konto::{
    mehrere::Grund,
    netz::{Geheim, leeren},
};
use futures::channel::oneshot;
use std::ffi::c_void;
use windows::{
    Win32::{
        Foundation::{ERROR_LOGON_FAILURE, ERROR_SUCCESS, HWND},
        Graphics::Gdi::HBITMAP,
        Security::Credentials::*,
        System::Com::CoTaskMemFree,
    },
    core::{BOOL, HSTRING, PCWSTR, PWSTR},
};

pub struct Eingabe {
    pub name: String,
    pub geheim: Geheim,
    /// Auch beim nächsten Start noch wissen.
    pub merken: bool,
}

/// Was über dem Feld steht.
fn text(adresse: &str, grund: &Grund) -> String {
    match grund {
        Grund::Neu => tf!("Für das Postfach {adresse} brauchst du einen eigenen Benutzer."; adresse),
        Grund::Falsch(_) => tf!("Benutzer oder Passwort für das Postfach {adresse} stimmen nicht."; adresse),
        Grund::KeinRecht(name) => {
            tf!("Der Benutzer {name} darf nicht in das Postfach {adresse}. Nimm einen anderen."; name, adresse)
        }
    }
}

/// Öffnet das Fenster in einem eigenen Faden, die App läuft dahinter weiter. Bricht jemand ab, kommt nichts zurück.
pub fn fragen(ueber: HWND, adresse: String, grund: Grund) -> oneshot::Receiver<Option<Eingabe>> {
    let (hin, her) = oneshot::channel();
    let ueber = ueber.0 as isize;
    std::thread::spawn(move || {
        let _ = hin.send(fenster(HWND(ueber as *mut c_void), &adresse, &grund));
    });
    her
}

fn fenster(ueber: HWND, adresse: &str, grund: &Grund) -> Option<Eingabe> {
    let (titel, text) = (HSTRING::from(t!("Postfach anmelden")), HSTRING::from(text(adresse, grund)));
    let info = CREDUI_INFOW {
        cbSize: size_of::<CREDUI_INFOW>() as u32,
        hwndParent: ueber,
        pszMessageText: PCWSTR(text.as_ptr()),
        pszCaptionText: PCWSTR(titel.as_ptr()),
        hbmBanner: HBITMAP::default(),
    };
    // Meist heißt der Benutzer wie die Adresse. Sonst schreibt man ihn hier um.
    let name = match grund {
        Grund::Falsch(n) | Grund::KeinRecht(n) => n,
        Grund::Neu => adresse,
    };
    let vorher = verpackt(name);
    let fehler = if matches!(grund, Grund::Falsch(_)) { ERROR_LOGON_FAILURE.0 } else { 0 };
    let (mut art, mut merken) = (0, BOOL::from(true));
    let (mut daten, mut laenge) = (std::ptr::null_mut(), 0);
    // SAFETY: Alles, worauf Windows zeigt, lebt bis nach dem Aufruf. Der Puffer kommt von Windows und geht unten zurück.
    unsafe {
        let r = CredUIPromptForWindowsCredentialsW(
            Some(&info),
            fehler,
            &mut art,
            (!vorher.is_empty()).then_some(vorher.as_ptr().cast()),
            vorher.len() as u32,
            &mut daten,
            &mut laenge,
            Some(&mut merken),
            CREDUIWIN_GENERIC | CREDUIWIN_CHECKBOX,
        );
        if r != ERROR_SUCCESS.0 || daten.is_null() {
            return None;
        }
        let da = ausgepackt(daten, laenge);
        for i in 0..laenge as usize {
            std::ptr::write_volatile(daten.cast::<u8>().add(i), 0);
        }
        CoTaskMemFree(Some(daten));
        let (name, geheim) = da?;
        (!name.is_empty() && !geheim.leer()).then_some(Eingabe { name, geheim, merken: merken.as_bool() })
    }
}

/// Der Benutzer, so wie ihn das Fenster haben will. Leer, wenn es nicht geht, dann steht eben keiner da.
fn verpackt(name: &str) -> Vec<u8> {
    let (name, leer) = (HSTRING::from(name), HSTRING::new());
    let mut laenge = 0;
    // SAFETY: Der erste Aufruf fragt nur, wie viel Platz es braucht, der zweite bekommt genau so viel.
    unsafe {
        let _ = CredPackAuthenticationBufferW(CRED_PACK_GENERIC_CREDENTIALS, &name, &leer, None, &mut laenge);
        let mut aus = vec![0u8; laenge as usize];
        let r = CredPackAuthenticationBufferW(CRED_PACK_GENERIC_CREDENTIALS, &name, &leer, Some(aus.as_mut_ptr()), &mut laenge);
        if r.is_ok() { aus } else { vec![] }
    }
}

/// # Safety
/// `daten` zeigt auf `laenge` lesbare Bytes.
unsafe fn ausgepackt(daten: *const c_void, laenge: u32) -> Option<(String, Geheim)> {
    let (mut name, mut geheim) = ([0u16; 514], vec![0u16; 514]);
    let (mut n, mut g) = (name.len() as u32, geheim.len() as u32);
    // SAFETY: Beide Längen passen zu ihren Puffern.
    let r = unsafe {
        CredUnPackAuthenticationBufferW(
            CRED_PACK_FLAGS(0),
            daten,
            laenge,
            Some(PWSTR(name.as_mut_ptr())),
            &mut n,
            None,
            None,
            Some(PWSTR(geheim.as_mut_ptr())),
            &mut g,
        )
    };
    let bis = |v: &[u16]| v.iter().position(|c| *c == 0).unwrap_or(v.len());
    let aus = r.is_ok().then(|| {
        let ende = bis(&geheim);
        (String::from_utf16_lossy(&name[..bis(&name)]).trim().to_string(), Geheim::neu(geheim[..ende].to_vec()))
    });
    leeren(&mut geheim);
    aus
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hinein_und_heraus() {
        for name in [r"FIRMA\lager", "lager@firma.example"] {
            let p = verpackt(name);
            assert!(!p.is_empty());
            // SAFETY: Zeiger und Länge gehören zusammen.
            let (n, g) = unsafe { ausgepackt(p.as_ptr().cast(), p.len() as u32) }.unwrap();
            assert_eq!((n.as_str(), g.leer()), (name, true));
        }
    }
}
