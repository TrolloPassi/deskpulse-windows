//! Der Weg zum Server, über WinHTTP. Damit gelten Zertifikate, Proxy und Anmeldung von
//! Windows. Zertifikate werden immer geprüft, abschalten lässt sich das nicht.

use crate::{Erg, Fehler};
use deskpulse_kern::{t, tf};
use std::ffi::c_void;
use windows::{
    Win32::Networking::WinHttp::*,
    core::{Error, PCWSTR, w},
};

#[derive(Clone, Debug, PartialEq)]
pub struct Adresse {
    pub host: String,
    pub port: u16,
    pub tls: bool,
    pub pfad: String,
}

impl Adresse {
    /// `mail.firma.example`, mit oder ohne `https://`, Port und Pfad.
    pub fn lesen(text: &str) -> Erg<Self> {
        let falsch = || Fehler::Netz(t!("Die Adresse stimmt nicht.").into());
        let text = text.trim();
        let (tls, rest) = match text.split_once("://") {
            Some((s, r)) if s.eq_ignore_ascii_case("https") => (true, r),
            Some((s, r)) if s.eq_ignore_ascii_case("http") => (false, r),
            Some(_) => return Err(falsch()),
            None => (true, text),
        };
        let i = rest.find('/').unwrap_or(rest.len());
        let (host, pfad) = rest.split_at(i);
        let (host, port) = match host.rsplit_once(':') {
            Some((h, p)) => (h, p.parse().map_err(|_| falsch())?),
            None => (host, if tls { 443 } else { 80 }),
        };
        let gut = |c: char| c.is_alphanumeric() || c == '-' || c == '.';
        if host.is_empty() || !host.chars().all(gut) || pfad.chars().any(|c| c.is_control() || c == ' ') {
            return Err(falsch());
        }
        let host = host.to_lowercase();
        if !tls && host != "127.0.0.1" && host != "localhost" {
            return Err(Fehler::Unsicher(t!("Ohne https ginge das Passwort offen durchs Netz.").into()));
        }
        Ok(Self { host, port, tls, pfad: pfad.into() })
    }

    pub fn gleicher_server(&self, a: &Self) -> bool {
        (&self.host, self.port, self.tls) == (&a.host, a.port, a.tls)
    }
}

/// Das Passwort. Es lässt sich nicht ausgeben und wird beim Wegwerfen überschrieben.
pub struct Geheim(Vec<u16>);

impl Geheim {
    pub fn neu(mut zeichen: Vec<u16>) -> Self {
        // Mit Platz für das Ende, damit beim Anhängen keine Kopie liegen bleibt.
        let mut v = Vec::with_capacity(zeichen.len() + 1);
        v.extend_from_slice(&zeichen);
        v.push(0);
        leeren(&mut zeichen);
        Self(v)
    }

    /// Ohne die 0 am Ende. Nur für den Weg zum Server und in den Tresor.
    pub(crate) fn zeichen(&self) -> &[u16] {
        &self.0[..self.0.len() - 1]
    }

    /// Für die Fernsteuerung, die Text braucht. Dort wird er nach dem Verbinden überschrieben.
    pub fn als_text(&self) -> String {
        String::from_utf16_lossy(self.zeichen())
    }

    pub fn leer(&self) -> bool {
        self.zeichen().is_empty()
    }

    /// Mit etwas davor, wie „Token token=…“.
    pub fn mit(&self, davor: &str) -> Self {
        let mut v = Vec::with_capacity(davor.len() + self.0.len());
        v.extend(davor.encode_utf16());
        v.extend_from_slice(self.zeichen());
        Self::neu(v)
    }
}

impl Clone for Geheim {
    fn clone(&self) -> Self {
        self.mit("")
    }
}

impl Drop for Geheim {
    fn drop(&mut self) {
        leeren(&mut self.0);
    }
}

pub fn leeren(v: &mut [u16]) {
    for x in v {
        // SAFETY: `x` ist ein gültiger, eigener Wert. `volatile`, damit es nicht wegoptimiert wird.
        unsafe { std::ptr::write_volatile(x, 0) };
    }
}

#[derive(Clone)]
pub enum Anmeldung {
    /// Die, mit der man gerade an Windows angemeldet ist.
    Windows,
    Name(String, Geheim),
    /// Fertig für die Zeile `Authorization`, etwa mit einem Token. Geht gleich beim ersten Mal mit.
    Kopf(Geheim),
    /// Für Seiten, die jeder lesen darf. Fragt der Server nach einem Namen, bekommt er keinen.
    Keine,
}

#[derive(Default)]
pub struct Frage<'a> {
    /// Zum Beispiel PUT. Sonst wird es mit Inhalt ein POST, ohne ein GET.
    pub verb: Option<&'a str>,
    pub pfad: &'a str,
    pub inhalt: Option<(&'a str, &'a str)>,
    /// Eine Datei statt Text: Art und Bytes. Dann bleibt `inhalt` leer.
    pub datei: Option<(&'a str, &'a [u8])>,
    /// Weitere Kopfzeilen, jede mit Zeilenende.
    pub kopf: &'a str,
}

#[derive(Debug, Default)]
pub struct Antwort {
    pub status: u32,
    /// Wohin der Server weiterschickt. Von selbst folgt dem niemand.
    pub ziel: String,
    pub text: String,
}

/// Woran `Leitung::strom` die Stücke einer langen Antwort erkennt.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Schnitt {
    /// SOAP von Exchange.
    Umschlag,
    /// Eine Zeile je Stück. Steht die Verbindung, kommt zuerst eine leere.
    Zeile,
}

impl Schnitt {
    fn ab(self, da: &mut Vec<u8>) -> Option<String> {
        match self {
            Self::Umschlag => umschlag(da),
            Self::Zeile => {
                let ende = da.iter().position(|b| *b == b'\n')?;
                let rest = da.split_off(ende + 1);
                let zeile = std::mem::replace(da, rest);
                Some(String::from_utf8_lossy(&zeile).trim_end().to_string())
            }
        }
    }
}

pub trait Leitung {
    fn senden(&mut self, frage: &Frage) -> Erg<Antwort>;
    /// Für Dateien: der Status und die Bytes, wie sie sind. `Antwort` macht Text daraus.
    fn laden(&mut self, frage: &Frage) -> Erg<(u32, Vec<u8>)> {
        self.senden(frage).map(|a| (a.status, a.text.into_bytes()))
    }
    /// Für Antworten, die der Server lange offen hält: gibt jedes fertige Stück sofort weiter,
    /// mit dem Status. Hört auf, wenn `je` `false` sagt.
    fn strom(&mut self, frage: &Frage, schnitt: Schnitt, je: &mut dyn FnMut(u32, &str) -> bool) -> Erg<()> {
        let a = self.senden(frage)?;
        if schnitt == Schnitt::Zeile && !je(a.status, "") {
            return Ok(());
        }
        let mut rest = a.text.into_bytes();
        while let Some(u) = schnitt.ab(&mut rest) {
            if !je(a.status, &u) {
                break;
            }
        }
        Ok(())
    }
    /// Womit die Anmeldung lief, zum Anzeigen.
    fn verfahren(&self) -> &'static str {
        ""
    }
}

/// Nimmt den ersten vollständigen Umschlag vorne weg. In der Antwort stehen mehrere hintereinander.
fn umschlag(da: &mut Vec<u8>) -> Option<String> {
    const ENDE: &[u8] = b"Envelope>";
    // Vor dem Namen steht höchstens ein kurzer Vorsatz wie „</s:“. Weiter zurück zu suchen, könnte ein Server ausnutzen.
    let ende = da.windows(ENDE.len()).enumerate().find_map(|(i, w)| {
        if w != ENDE {
            return None;
        }
        let ab = i.saturating_sub(64);
        let davor = ab + da[ab..i].iter().rposition(|b| *b == b'<')?;
        (da[davor + 1..i].first() == Some(&b'/')).then_some(i + ENDE.len())
    })?;
    let rest = da.split_off(ende);
    Some(String::from_utf8_lossy(&std::mem::replace(da, rest)).into_owned())
}

pub(crate) struct Griff(pub(crate) *mut c_void);

impl Griff {
    pub(crate) fn neu(p: *mut c_void) -> Erg<Self> {
        if p.is_null() { Err(fehler(Error::from_thread())) } else { Ok(Self(p)) }
    }
}

impl Drop for Griff {
    fn drop(&mut self) {
        // SAFETY: Der Griff kam von WinHTTP und wird nur hier geschlossen.
        let _ = unsafe { WinHttpCloseHandle(self.0) };
    }
}

fn nummer(e: &Error) -> u32 {
    e.code().0 as u32 & 0xFFFF
}

pub(crate) fn fehler(e: Error) -> Fehler {
    match nummer(&e) {
        ERROR_WINHTTP_NAME_NOT_RESOLVED => Fehler::Netz(t!("Diesen Server gibt es nicht.").into()),
        ERROR_WINHTTP_CANNOT_CONNECT => Fehler::Netz(t!("Der Server nimmt keine Verbindung an.").into()),
        ERROR_WINHTTP_TIMEOUT => Fehler::Netz(t!("Der Server antwortet nicht.").into()),
        ERROR_WINHTTP_CONNECTION_ERROR => Fehler::Netz(t!("Die Verbindung brach ab.").into()),
        ERROR_WINHTTP_SECURE_FAILURE => Fehler::Unsicher(t!("Windows vertraut dem Zertifikat des Servers nicht.").into()),
        ERROR_WINHTTP_LOGIN_FAILURE => Fehler::Anmeldung,
        n => Fehler::Netz(tf!("Windows meldet Fehler {n}."; n)),
    }
}

pub(crate) fn breit(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

/// Das beste Verfahren, das der Server anbietet. Das Passwort selbst geht nur bei
/// „Basic" mit, und auch das nur verschlüsselt, siehe `Adresse::lesen`.
fn waehlen(angebot: u32, windows: bool) -> Option<WINHTTP_CREDS_AUTHSCHEME> {
    [WINHTTP_AUTH_SCHEME_NEGOTIATE, WINHTTP_AUTH_SCHEME_NTLM, WINHTTP_AUTH_SCHEME_BASIC]
        .into_iter()
        .find(|s| angebot & s.0 != 0 && !(windows && *s == WINHTTP_AUTH_SCHEME_BASIC))
}

/// Mehr nimmt die App nicht an.
pub(crate) const GRENZE: usize = 64 << 20;

pub struct WinHttp {
    // Reihenfolge: Felder fallen von oben nach unten, die Verbindung vor der Sitzung.
    verbindung: Griff,
    _sitzung: Griff,
    tls: bool,
    anmeldung: Anmeldung,
    verfahren: Option<WINHTTP_CREDS_AUTHSCHEME>,
}

impl WinHttp {
    pub fn neu(ziel: &Adresse, anmeldung: Anmeldung) -> Erg<Self> {
        let host = breit(&ziel.host);
        // SAFETY: Alle Texte enden mit 0 und leben länger als die Aufrufe.
        unsafe {
            let sitzung =
                Griff::neu(WinHttpOpen(w!("DeskPulse"), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, PCWSTR::null(), PCWSTR::null(), 0))?;
            nur_neue_verschluesselung(&sitzung)?;
            WinHttpSetTimeouts(sitzung.0, 10_000, 10_000, 30_000, 60_000).map_err(fehler)?;
            let verbindung = Griff::neu(WinHttpConnect(sitzung.0, PCWSTR(host.as_ptr()), ziel.port, 0))?;
            Ok(Self { verbindung, _sitzung: sitzung, tls: ziel.tls, anmeldung, verfahren: None })
        }
    }

    fn anmelden(&self, g: &Griff, verfahren: WINHTTP_CREDS_AUTHSCHEME) -> Erg<()> {
        let name;
        let (n, p) = match &self.anmeldung {
            Anmeldung::Windows | Anmeldung::Kopf(_) | Anmeldung::Keine => (PCWSTR::null(), PCWSTR::null()),
            Anmeldung::Name(s, geheim) => {
                name = breit(s);
                (PCWSTR(name.as_ptr()), PCWSTR(geheim.0.as_ptr()))
            }
        };
        // SAFETY: Beide Texte enden mit 0 und leben bis zum Ende dieser Funktion.
        unsafe { WinHttpSetCredentials(g.0, WINHTTP_AUTH_TARGET_SERVER, verfahren.0, n, p, std::ptr::null_mut()) }.map_err(fehler)
    }
}

/// Mindestens TLS 1.2, egal was Windows sonst noch erlaubt. Älteres lässt sich mitlesen.
pub(crate) fn nur_neue_verschluesselung(sitzung: &Griff) -> Erg<()> {
    let (zwei, drei) = (WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2, WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_3);
    // Windows 10 kennt TLS 1.3 hier noch nicht.
    option(sitzung, WINHTTP_OPTION_SECURE_PROTOCOLS, zwei | drei)
        .or_else(|_| option(sitzung, WINHTTP_OPTION_SECURE_PROTOCOLS, zwei))
}

pub(crate) fn option(g: &Griff, was: u32, wert: u32) -> Erg<()> {
    // SAFETY: WinHTTP liest nur die vier Byte.
    unsafe { WinHttpSetOption(Some(g.0.cast_const()), was, Some(&wert.to_ne_bytes())) }.map_err(fehler)
}

/// Dieselbe Zeile kann mehrmals kommen, `stelle` zählt sie von 0 an.
pub(crate) fn kopfzeile(g: &Griff, was: u32, mut stelle: u32) -> Option<String> {
    let mut puffer = [0u16; 2048];
    let mut laenge = size_of_val(&puffer) as u32;
    // SAFETY: Die Länge in Byte passt zum Puffer.
    unsafe { WinHttpQueryHeaders(g.0, was, PCWSTR::null(), Some(puffer.as_mut_ptr().cast()), &mut laenge, &mut stelle) }.ok()?;
    Some(String::from_utf16_lossy(&puffer[..(laenge as usize / 2).min(puffer.len())]))
}

/// Was in `WWW-Authenticate` steht, einzeln oder mit Komma in einer Zeile.
fn angebot(zeilen: impl Iterator<Item = String>) -> u32 {
    let mut aus = 0;
    for z in zeilen {
        for wort in z.split(',').filter_map(|t| t.split_whitespace().next()) {
            aus |= match wort.to_ascii_lowercase().as_str() {
                "negotiate" => WINHTTP_AUTH_SCHEME_NEGOTIATE.0,
                "ntlm" => WINHTTP_AUTH_SCHEME_NTLM.0,
                "basic" => WINHTTP_AUTH_SCHEME_BASIC.0,
                _ => 0,
            };
        }
    }
    aus
}

impl WinHttp {
    /// Schickt die Frage einmal los. Ohne Verfahren geht keinerlei Anmeldung mit.
    fn einmal(&self, frage: &Frage, verfahren: Option<WINHTTP_CREDS_AUTHSCHEME>, strom: bool) -> Erg<(Griff, u32)> {
        let pfad = breit(frage.pfad);
        let inhalt = frage.datei.or(frage.inhalt.map(|(typ, text)| (typ, text.as_bytes())));
        let (verb, mut kopf, daten) = match inhalt {
            Some((typ, daten)) => ("POST", format!("Content-Type: {typ}\r\n"), daten),
            None => ("GET", String::new(), &[][..]),
        };
        kopf += frage.kopf;
        let verb = breit(frage.verb.unwrap_or(verb));
        let mut zeilen = Vec::with_capacity(kopf.len() + 512);
        zeilen.extend(kopf.encode_utf16());
        if let Anmeldung::Kopf(k) = &self.anmeldung {
            zeilen.extend("Authorization: ".encode_utf16());
            zeilen.extend_from_slice(k.zeichen());
            zeilen.extend("\r\n".encode_utf16());
        }
        let kopf = Geheim::neu(zeilen);
        let kopf = kopf.zeichen();
        let laenge = u32::try_from(daten.len()).map_err(|_| Fehler::Netz(t!("Die Anfrage ist zu groß.").into()))?;
        let schutz = if self.tls { WINHTTP_FLAG_SECURE } else { WINHTTP_OPEN_REQUEST_FLAGS(0) };
        // SAFETY: Alle Texte enden mit 0 und leben bis zum Ende dieser Funktion.
        let g = Griff::neu(unsafe {
            WinHttpOpenRequest(
                self.verbindung.0,
                PCWSTR(verb.as_ptr()),
                PCWSTR(pfad.as_ptr()),
                PCWSTR::null(),
                PCWSTR::null(),
                std::ptr::null(),
                schutz,
            )
        })?;
        option(&g, WINHTTP_OPTION_REDIRECT_POLICY, WINHTTP_OPTION_REDIRECT_POLICY_NEVER)?;
        if strom {
            // Gepackt hielte der Server kleine Stücke zurück. Exchange meldet sich etwa alle 45 Sekunden.
            // SAFETY: Der Griff ist gültig.
            unsafe { WinHttpSetTimeouts(g.0, 10_000, 10_000, 30_000, 150_000) }.map_err(fehler)?;
        } else {
            // Fehlt nur auf sehr alten Windows, dann kommt es eben ungepackt.
            let _ =
                option(&g, WINHTTP_OPTION_DECOMPRESSION, WINHTTP_DECOMPRESSION_FLAG_GZIP | WINHTTP_DECOMPRESSION_FLAG_DEFLATE);
        }
        match verfahren {
            // Die Regel HIGH allein reicht nicht: Bei „localhost" und bei IP-Adressen nimmt Windows
            // trotzdem die eigene Anmeldung, und man läse mit einem anderen Namen das falsche Postfach.
            None => option(&g, WINHTTP_OPTION_DISABLE_FEATURE, WINHTTP_DISABLE_AUTHENTICATION)?,
            Some(v) => {
                let von_selbst = match self.anmeldung {
                    Anmeldung::Windows => WINHTTP_AUTOLOGON_SECURITY_LEVEL_LOW,
                    Anmeldung::Name(..) | Anmeldung::Kopf(_) | Anmeldung::Keine => WINHTTP_AUTOLOGON_SECURITY_LEVEL_HIGH,
                };
                option(&g, WINHTTP_OPTION_AUTOLOGON_POLICY, von_selbst)?;
                self.anmelden(&g, v)?;
            }
        }
        for _ in 0..4 {
            // SAFETY: Kopf und Daten leben länger als die Anfrage, die Längen stimmen.
            let r = unsafe {
                let k = (!kopf.is_empty()).then_some(kopf);
                let d = (laenge > 0).then_some(daten.as_ptr().cast());
                WinHttpSendRequest(g.0, k, d, laenge, laenge, 0).and_then(|()| WinHttpReceiveResponse(g.0, std::ptr::null_mut()))
            };
            match r {
                Err(e) if nummer(&e) == ERROR_WINHTTP_RESEND_REQUEST => continue,
                r => r.map_err(fehler)?,
            }
            let status = kopfzeile(&g, WINHTTP_QUERY_STATUS_CODE, 0).and_then(|s| s.parse().ok()).unwrap_or(0);
            return Ok((g, status));
        }
        Err(Fehler::Netz(t!("Der Server beendet die Anmeldung nicht.").into()))
    }

    /// Schickt die Frage und meldet sich an, wenn der Server danach fragt.
    fn oeffnen(&mut self, frage: &Frage, strom: bool) -> Erg<(Griff, u32)> {
        let (mut g, mut status) = self.einmal(frage, self.verfahren, strom)?;
        if status == 401 && self.verfahren.is_none() && !matches!(self.anmeldung, Anmeldung::Kopf(_) | Anmeldung::Keine) {
            let zeilen = (0..20).map_while(|i| kopfzeile(&g, WINHTTP_QUERY_WWW_AUTHENTICATE, i));
            let Some(v) = waehlen(angebot(zeilen), matches!(self.anmeldung, Anmeldung::Windows)) else {
                return Err(Fehler::Fehlt(t!("Der Server bietet keine Anmeldung an, die hier passt.").into()));
            };
            (g, status) = self.einmal(frage, Some(v), strom)?;
            if status != 401 {
                self.verfahren = Some(v);
            }
        }
        if status == 407 {
            return Err(Fehler::Netz(t!("Der Proxy der Firma verlangt eine Anmeldung.").into()));
        }
        // Kein zweiter Versuch mit demselben Passwort, der könnte nur das Konto sperren.
        if status == 401 {
            return Err(Fehler::Anmeldung);
        }
        Ok((g, status))
    }
}

fn alles_lesen(g: &Griff) -> Erg<Vec<u8>> {
    let mut alles = Vec::new();
    let mut stueck = vec![0u8; 64 << 10];
    loop {
        let mut n = 0;
        // SAFETY: WinHTTP schreibt höchstens so viel, wie der Puffer fasst.
        unsafe { WinHttpReadData(g.0, stueck.as_mut_ptr().cast(), stueck.len() as u32, &mut n) }.map_err(fehler)?;
        if n == 0 {
            return Ok(alles);
        }
        alles.extend_from_slice(&stueck[..n as usize]);
        if alles.len() > GRENZE {
            return Err(Fehler::Antwort(t!("viel zu groß").into()));
        }
    }
}

impl Leitung for WinHttp {
    fn senden(&mut self, frage: &Frage) -> Erg<Antwort> {
        let (g, status) = self.oeffnen(frage, false)?;
        let alles = alles_lesen(&g)?;
        let ziel = kopfzeile(&g, WINHTTP_QUERY_LOCATION, 0).filter(|_| (300..400).contains(&status)).unwrap_or_default();
        Ok(Antwort { status, ziel, text: String::from_utf8_lossy(&alles).into_owned() })
    }

    fn laden(&mut self, frage: &Frage) -> Erg<(u32, Vec<u8>)> {
        let (g, status) = self.oeffnen(frage, false)?;
        Ok((status, alles_lesen(&g)?))
    }

    fn strom(&mut self, frage: &Frage, schnitt: Schnitt, je: &mut dyn FnMut(u32, &str) -> bool) -> Erg<()> {
        let (g, status) = self.oeffnen(frage, true)?;
        if schnitt == Schnitt::Zeile && !je(status, "") {
            return Ok(());
        }
        let mut da = Vec::new();
        loop {
            let mut n = 0;
            // SAFETY: WinHTTP schreibt nur die Zahl.
            unsafe { WinHttpQueryDataAvailable(g.0, &mut n) }.map_err(fehler)?;
            if n == 0 {
                return Ok(());
            }
            let mut stueck = vec![0u8; n as usize];
            // SAFETY: Der Puffer fasst genau so viel, wie verlangt wird.
            unsafe { WinHttpReadData(g.0, stueck.as_mut_ptr().cast(), stueck.len() as u32, &mut n) }.map_err(fehler)?;
            da.extend_from_slice(&stueck[..n as usize]);
            if da.len() > GRENZE {
                return Err(Fehler::Antwort(t!("viel zu groß").into()));
            }
            while let Some(u) = schnitt.ab(&mut da) {
                if !je(status, &u) {
                    return Ok(());
                }
            }
        }
    }

    fn verfahren(&self) -> &'static str {
        match self.verfahren {
            Some(WINHTTP_AUTH_SCHEME_NEGOTIATE) => "Windows (Negotiate)",
            Some(WINHTTP_AUTH_SCHEME_NTLM) => "Windows (NTLM)",
            Some(WINHTTP_AUTH_SCHEME_BASIC) => t!("Name und Passwort (Basic)"),
            _ => "keine",
        }
    }
}

/// Antworten aus dem Test, der Reihe nach. Merkt sich, was gefragt wurde.
#[cfg(test)]
pub(crate) mod probe {
    use super::*;
    use std::{cell::RefCell, rc::Rc};

    pub type Gefragt = Rc<RefCell<Vec<String>>>;

    pub struct Band {
        pub antworten: std::collections::VecDeque<Antwort>,
        pub gefragt: Gefragt,
    }

    impl Band {
        pub fn neu(a: &[(u32, &str)]) -> (Box<Self>, Gefragt) {
            let g = Gefragt::default();
            let antworten = a.iter().map(|(s, t)| Antwort { status: *s, ziel: String::new(), text: (*t).into() }).collect();
            (Box::new(Self { antworten, gefragt: g.clone() }), g)
        }
    }

    impl Leitung for Band {
        fn senden(&mut self, f: &Frage) -> Erg<Antwort> {
            // Für `werkzeug/schema.py`: Jede Anfrage aus den Tests muss zum Schema von Exchange passen.
            if let (Some(ordner), Some((_, text))) = (std::env::var_os("ANFRAGEN_NACH"), f.inhalt.as_ref())
                && text.contains("<s:Envelope")
            {
                use std::hash::{BuildHasher as _, BuildHasherDefault, DefaultHasher};
                let zahl = BuildHasherDefault::<DefaultHasher>::default().hash_one(text);
                std::fs::write(std::path::Path::new(&ordner).join(format!("{zahl:016x}.xml")), text).unwrap();
            }
            self.gefragt.borrow_mut().push(format!(
                "{}{} {}",
                f.verb.map_or(String::new(), |v| format!("{v} ")),
                f.pfad,
                f.datei.map_or(f.inhalt.map_or("".into(), |i| i.1.into()), |d| String::from_utf8_lossy(d.1))
            ));
            self.antworten.pop_front().ok_or(Fehler::Netz("Band zu Ende".into()))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::prelude::*;
    use std::{
        io::{Read, Write},
        net::TcpListener,
    };

    #[test]
    fn umschlag_bremst_nicht() {
        let mut zwei = b"<s:Envelope>a</s:Envelope><Envelope>b</Envelope>rest".to_vec();
        assert_eq!(umschlag(&mut zwei).as_deref(), Some("<s:Envelope>a</s:Envelope>"));
        assert_eq!(umschlag(&mut zwei).as_deref(), Some("<Envelope>b</Envelope>"));
        assert_eq!((umschlag(&mut zwei), zwei.as_slice()), (None, &b"rest"[..]));
        let t = std::time::Instant::now();
        assert_eq!(umschlag(&mut b"xEnvelope>".repeat(800_000)), None);
        assert_eq!(umschlag(&mut vec![b'x'; 8 << 20]), None);
        assert!(t.elapsed().as_secs() < 5, "{:?}", t.elapsed());
    }

    #[test]
    fn adressen() {
        let a = Adresse::lesen(" Mail.Firma.example ").unwrap();
        assert_eq!((a.host.as_str(), a.port, a.tls, a.pfad.as_str()), ("mail.firma.example", 443, true, ""));
        let a = Adresse::lesen("https://mail.firma.example:8443/EWS/Exchange.asmx").unwrap();
        assert_eq!((a.port, a.pfad.as_str()), (8443, "/EWS/Exchange.asmx"));
        assert!(Adresse::lesen("http://127.0.0.1:81/x").is_ok());
        assert!(matches!(Adresse::lesen("http://mail.firma.example"), Err(Fehler::Unsicher(_))));
        assert!(matches!(Adresse::lesen("http://127.0.0.1.boese.example"), Err(Fehler::Unsicher(_))));
        for s in ["", "https://", "ftp://x", "a b", "name:pw@host", "x:99999", "https://x/a b"] {
            assert!(Adresse::lesen(s).is_err(), "{s}");
        }
    }

    #[test]
    fn verfahren() {
        assert_eq!(waehlen(1 | 2 | 16, false), Some(WINHTTP_AUTH_SCHEME_NEGOTIATE));
        assert_eq!(waehlen(1 | 2, true), Some(WINHTTP_AUTH_SCHEME_NTLM));
        assert_eq!(waehlen(1, false), Some(WINHTTP_AUTH_SCHEME_BASIC));
        assert_eq!(waehlen(1, true), None);
        assert_eq!(waehlen(8, false), None);
        let a = |z: &[&str]| angebot(z.iter().map(|s| s.to_string()));
        assert_eq!(a(&["Negotiate", "NTLM", "Basic realm=\"mail, intern\""]), 1 | 2 | 16);
        assert_eq!(a(&["Bearer, negotiate,NTLM"]), 2 | 16);
        assert_eq!(a(&["Digest realm=\"x\"", ""]), 0);
    }

    /// Ein Server für ein paar Anfragen, gibt zurück, was ankam.
    fn server(antworten: Vec<&'static str>) -> (Adresse, std::thread::JoinHandle<Vec<String>>) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let a = Adresse::lesen(&format!("http://{}", l.local_addr().unwrap())).unwrap();
        let t = std::thread::spawn(move || {
            let mut da = Vec::new();
            let mut offen = None;
            for antwort in antworten {
                // NTLM gilt je Leitung, darum bleibt sie offen, bis eine Antwort sie schließt.
                let mut s = offen.take().unwrap_or_else(|| l.accept().unwrap().0);
                s.set_read_timeout(Some(std::time::Duration::from_secs(5))).unwrap();
                let (mut alles, mut p) = (Vec::new(), [0; 4096]);
                loop {
                    let n = s.read(&mut p).unwrap_or(0);
                    alles.extend_from_slice(&p[..n]);
                    let t = String::from_utf8_lossy(&alles).to_lowercase();
                    let fertig = t.split_once("\r\n\r\n").is_some_and(|(k, r)| {
                        let l = k.lines().find_map(|z| z.strip_prefix("content-length: ")).map_or(0, |l| l.parse().unwrap());
                        r.len() >= l
                    });
                    if fertig || n == 0 {
                        break;
                    }
                }
                da.push(String::from_utf8_lossy(&alles).into_owned());
                s.write_all(antwort.as_bytes()).unwrap();
                if !antwort.contains("Connection: close") {
                    offen = Some(s);
                }
            }
            da
        });
        (a, t)
    }

    fn wer() -> Anmeldung {
        Anmeldung::Name("nutzer".into(), Geheim::neu("geheim".encode_utf16().collect()))
    }

    const NEIN: &str = "HTTP/1.1 401 X\r\nWWW-Authenticate: Basic realm=\"x\"\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";

    #[test]
    fn anmelden_erst_auf_nachfrage() {
        let ok = "HTTP/1.1 200 OK\r\nContent-Length: 6\r\nConnection: close\r\n\r\nGrüß";
        let (a, t) = server(vec![NEIN, ok]);
        let mut w = WinHttp::neu(&a, wer()).unwrap();
        let r = w.senden(&Frage { pfad: "/x", inhalt: Some(("text/xml", "<a/>")), ..Frage::default() }).unwrap();
        assert_eq!((r.status, r.text.as_str()), (200, "Grüß"));
        let da = t.join().unwrap();
        assert!(da[0].starts_with("POST /x ") && !da[0].contains("Authorization"));
        assert!(da[1].contains("Authorization: Basic bnV0emVyOmdlaGVpbQ==") && da[1].ends_with("<a/>"));
    }

    /// Bricht die Leitung ab, nachdem alles ankam, darf Windows es nicht von selbst noch einmal schicken.
    /// Sonst bekäme der Kunde die Mail zweimal.
    #[test]
    fn nichts_geht_zweimal_hinaus() {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let a = Adresse::lesen(&format!("http://{}", l.local_addr().unwrap())).unwrap();
        let (sagen, da) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for s in l.incoming() {
                let (mut s, sagen) = (s.unwrap(), sagen.clone());
                std::thread::spawn(move || {
                    let mut p = [0; 4096];
                    let mut alles = String::new();
                    while let Ok(n @ 1..) = s.read(&mut p) {
                        alles.push_str(&String::from_utf8_lossy(&p[..n]));
                        if alles.ends_with("<erste/>") {
                            alles.clear();
                            s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n").unwrap();
                        }
                        if alles.ends_with("<senden/>") {
                            sagen.send(()).unwrap();
                            return;
                        }
                    }
                });
            }
        });
        let mut w = WinHttp::neu(&a, wer()).unwrap();
        let mut los = |t| w.senden(&Frage { pfad: "/", inhalt: Some(("text/xml", t)), ..Frage::default() });
        assert!(los("<senden/>").is_err());
        assert_eq!(los("<erste/>").unwrap().status, 200);
        // Diesmal auf einer Leitung, die schon offen war.
        assert!(los("<senden/>").is_err());
        std::thread::sleep(std::time::Duration::from_millis(500));
        assert_eq!(da.try_iter().count(), 2);
    }

    /// Bilder und Dateien sind kein Text. Hier darf kein Byte verloren gehen.
    #[test]
    fn dateien_bleiben_wie_sie_sind() {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let a = Adresse::lesen(&format!("http://{}", l.local_addr().unwrap())).unwrap();
        let t = std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            let n = s.read(&mut [0; 4096]).unwrap();
            s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\nConnection: close\r\n\r\n\x00\xff\xc3\x0a").unwrap();
            n
        });
        let kopf = Anmeldung::Kopf(Geheim::neu("Token token=x".encode_utf16().collect()));
        let r = WinHttp::neu(&a, kopf).unwrap().laden(&Frage { pfad: "/", ..Frage::default() }).unwrap();
        assert_eq!(r, (200, vec![0, 0xff, 0xc3, 0x0a]));
        assert!(t.join().unwrap() > 0);
    }

    #[test]
    fn umschlaege() {
        let mut da = b"<?xml?><s:Envelope><a>Envelope></a></s:Envelope><Envelope>\xc3".to_vec();
        assert_eq!(umschlag(&mut da).unwrap(), "<?xml?><s:Envelope><a>Envelope></a></s:Envelope>");
        assert_eq!(umschlag(&mut da), None);
        da.extend(b"\xbc</Envelope>");
        assert_eq!(umschlag(&mut da).unwrap(), "<Envelope>ü</Envelope>");
        assert!(da.is_empty());
    }

    #[test]
    fn zeilen() {
        let mut da = b"event: state\r\ndata: {}\n\nrest".to_vec();
        let alle: Vec<_> = std::iter::from_fn(|| Schnitt::Zeile.ab(&mut da)).collect();
        assert_eq!((alle, da.as_slice()), (vec!["event: state".to_string(), "data: {}".into(), String::new()], &b"rest"[..]));
    }

    /// Der erste Umschlag muss ankommen, solange der Server die Antwort noch offen hält.
    #[test]
    fn strom_kommt_sofort() {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let a = Adresse::lesen(&format!("http://{}", l.local_addr().unwrap())).unwrap();
        let (gesehen, warten) = std::sync::mpsc::channel();
        let t = std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            let _ = s.read(&mut [0; 4096]).unwrap();
            s.write_all(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n").unwrap();
            let mut stueck = |t: &str| s.write_all(format!("{:x}\r\n{t}\r\n", t.len()).as_bytes()).unwrap();
            stueck("<Envelope>1</Envelope><Envelope>2</Enve");
            let da = warten.recv_timeout(std::time::Duration::from_secs(5)).is_ok();
            stueck("lope>");
            stueck("");
            da
        });
        let mut texte = Vec::new();
        let mut w = WinHttp::neu(&a, wer()).unwrap();
        w.strom(&Frage { pfad: "/", ..Frage::default() }, Schnitt::Umschlag, &mut |status, u| {
            texte.push((status, u.to_string()));
            let _ = gesehen.send(());
            true
        })
        .unwrap();
        assert!(t.join().unwrap(), "erst am Ende angekommen");
        assert_eq!(texte, [(200, "<Envelope>1</Envelope>".into()), (200, "<Envelope>2</Envelope>".into())]);
    }

    #[test]
    fn falsches_passwort_nur_einmal() {
        let (a, t) = server(vec![NEIN, NEIN]);
        let mut w = WinHttp::neu(&a, wer()).unwrap();
        assert_eq!(w.senden(&Frage { pfad: "/", ..Frage::default() }).unwrap_err(), Fehler::Anmeldung);
        assert_eq!(t.join().unwrap().len(), 2);
    }

    /// Der Server fragt nach NTLM. Ankommen muss der eingetippte Name, nicht der von Windows.
    #[test]
    fn ntlm_nimmt_den_eingetippten_namen() {
        let zwei = |s: &str| -> Vec<u8> { s.encode_utf16().flat_map(u16::to_le_bytes).collect() };
        // Die Aufgabe so, wie ein echter Windows-Server sie stellt, nur mit erfundenen Namen.
        let domaene = zwei("FIRMA");
        let mut info = Vec::new();
        for (art, wert) in [(2u16, domaene.clone()), (1, zwei("POST")), (4, zwei("firma.example")), (7, vec![1; 8]), (0, vec![])]
        {
            info.extend(art.to_le_bytes());
            info.extend((wert.len() as u16).to_le_bytes());
            info.extend(wert);
        }
        let mut m = b"NTLMSSP\0\x02\0\0\0".to_vec();
        let feld = |m: &mut Vec<u8>, lang: usize, ab: usize| {
            m.extend((lang as u16).to_le_bytes().repeat(2));
            m.extend((ab as u32).to_le_bytes());
        };
        feld(&mut m, domaene.len(), 56);
        m.extend(0xe289_8215u32.to_le_bytes());
        m.extend([7; 8]);
        m.extend([0; 8]);
        feld(&mut m, info.len(), 56 + domaene.len());
        m.extend([10, 0, 0xf4, 0x65, 0, 0, 0, 15]);
        m.extend(domaene);
        m.extend(info);
        let nein = |a: String| -> &'static str {
            format!("HTTP/1.1 401 X\r\nWWW-Authenticate: NTLM{a}\r\nContent-Length: 0\r\n\r\n").leak()
        };
        let aufgabe = nein(format!(" {}", BASE64_STANDARD.encode(&m)));
        let ok = "HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok";
        let (a, t) = server(vec![nein(String::new()), aufgabe, ok]);
        let r = WinHttp::neu(&a, wer())
            .unwrap()
            .senden(&Frage { pfad: "/", inhalt: Some(("text/xml", "<a/>")), ..Frage::default() })
            .unwrap();
        assert_eq!(r.text, "ok");
        let da = t.join().unwrap();
        assert!(!da[0].contains("Authorization"));
        let zeile = da[2].lines().find_map(|z| z.strip_prefix("Authorization: NTLM ")).unwrap();
        let antwort = BASE64_STANDARD.decode(zeile).unwrap();
        let name = zwei("nutzer");
        assert!(antwort.windows(name.len()).any(|w| w == name));
        assert!(da[2].ends_with("<a/>"));
    }

    #[test]
    fn umleitung_wird_nicht_verfolgt() {
        let (a, t) =
            server(vec!["HTTP/1.1 302 X\r\nLocation: https://boese.example/\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"]);
        let r = WinHttp::neu(&a, wer()).unwrap().senden(&Frage { pfad: "/", ..Frage::default() }).unwrap();
        assert_eq!((r.status, r.ziel.as_str()), (302, "https://boese.example/"));
        t.join().unwrap();
    }
}
