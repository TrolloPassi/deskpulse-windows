//! Zertifikate ansehen und genau einem vertrauen, das Windows nicht kennt.
//!
//! `ansehen` fragt einen Server ohne jede Anmeldung und sagt, welches Zertifikat er zeigt.
//! `Fest` spricht nur mit dem Server, dessen Zertifikat den gemerkten Fingerabdruck hat. Es prüft
//! ihn auf jeder Verbindung, nachdem sie verschlüsselt ist und bevor das erste Byte der Anfrage
//! hinausgeht. Passt er nicht, bricht es ab, und der Server hat nichts von der Anmeldung gesehen.

use crate::{
    Erg, Fehler,
    netz::{
        Adresse, Antwort, Frage, GRENZE, Geheim, Griff, Leitung, breit, fehler, kopfzeile, nur_neue_verschluesselung, option,
    },
};
use deskpulse_kern::t;
use std::{
    cell::UnsafeCell,
    ffi::c_void,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, Sender, channel},
    },
    time::Duration,
};
use windows::{
    Win32::{Networking::WinHttp::*, Security::Cryptography::*},
    core::{Error, PCWSTR, w},
};

/// SHA-256 über das ganze Zertifikat.
pub type Abdruck = [u8; 32];

/// „AB:12:…", so zeigt ihn auch Proxmox selbst an.
pub fn als_text(a: &Abdruck) -> String {
    a.iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(":")
}

pub fn aus_text(t: &str) -> Option<Abdruck> {
    let mut aus = [0; 32];
    let mut teile = t.trim().split(':');
    for b in &mut aus {
        let teil = teile.next().filter(|t| t.len() == 2 && t.bytes().all(|c| c.is_ascii_hexdigit()))?;
        *b = u8::from_str_radix(teil, 16).ok()?;
    }
    teile.next().is_none().then_some(aus)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Zertifikat {
    pub abdruck: Abdruck,
    /// Sekunden seit 1970.
    pub ablauf: i64,
}

/// Das Zertifikat der Verbindung, über die diese Anfrage läuft.
fn zertifikat(anfrage: *mut c_void) -> Option<Zertifikat> {
    let mut c: *const CERT_CONTEXT = std::ptr::null();
    let mut laenge = size_of_val(&c) as u32;
    // SAFETY: WinHTTP schreibt einen Zeiger. Das Zertifikat gehört danach uns und wird unten freigegeben.
    unsafe { WinHttpQueryOption(anfrage, WINHTTP_OPTION_SERVER_CERT_CONTEXT, Some((&raw mut c).cast()), &mut laenge) }.ok()?;
    if c.is_null() {
        return None;
    }
    let mut abdruck = [0u8; 32];
    let mut laenge = 32;
    // SAFETY: `c` ist gültig, der Puffer hat die genannte Länge.
    let da = unsafe {
        let da = CertGetCertificateContextProperty(c, CERT_SHA256_HASH_PROP_ID, Some(abdruck.as_mut_ptr().cast()), &mut laenge);
        let ende = (*c).pCertInfo.as_ref().map(|i| i.NotAfter);
        let _ = CertFreeCertificateContext(Some(c));
        da.ok().and(ende)
    }?;
    let zehntel = i64::from(da.dwHighDateTime) << 32 | i64::from(da.dwLowDateTime);
    // FILETIME zählt 100 ns seit 1601.
    (laenge == 32).then_some(Zertifikat { abdruck, ablauf: zehntel / 10_000_000 - 11_644_473_600 })
}

const ALLES_NEHMEN: u32 = SECURITY_FLAG_IGNORE_UNKNOWN_CA
    | SECURITY_FLAG_IGNORE_CERT_CN_INVALID
    | SECURITY_FLAG_IGNORE_CERT_DATE_INVALID
    | SECURITY_FLAG_IGNORE_CERT_WRONG_USAGE;

pub struct Blick {
    /// Der Status, mit dem der Server antwortet.
    pub status: Erg<u32>,
    pub zertifikat: Option<Zertifikat>,
}

/// Fragt einmal, ohne jede Anmeldung. Mit `streng` nur bei gültigem Zertifikat, sonst bei jedem:
/// Dann geht nichts Geheimes mit, und die Antwort ist nur zum Ansehen da.
pub fn ansehen(ziel: &Adresse, streng: bool) -> Blick {
    let mut aus = Blick { status: Err(Fehler::Netz(String::new())), zertifikat: None };
    aus.status = blick(ziel, streng, &mut aus.zertifikat);
    aus
}

fn blick(ziel: &Adresse, streng: bool, zert: &mut Option<Zertifikat>) -> Erg<u32> {
    let host = breit(&ziel.host);
    let pfad = breit(if ziel.pfad.is_empty() { "/" } else { &ziel.pfad });
    // SAFETY: Alle Texte enden mit 0 und leben länger als die Aufrufe, die Griffe schließen sich selbst.
    unsafe {
        let weg = if streng { WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY } else { WINHTTP_ACCESS_TYPE_NO_PROXY };
        let sitzung = Griff::neu(WinHttpOpen(w!("DeskPulse"), weg, PCWSTR::null(), PCWSTR::null(), 0))?;
        nur_neue_verschluesselung(&sitzung)?;
        WinHttpSetTimeouts(sitzung.0, 10_000, 10_000, 15_000, 15_000).map_err(fehler)?;
        let verbindung = Griff::neu(WinHttpConnect(sitzung.0, PCWSTR(host.as_ptr()), ziel.port, 0))?;
        let g = anfrage(&verbindung, "GET", &pfad, ziel.tls)?;
        if !streng && ziel.tls {
            option(&g, WINHTTP_OPTION_SECURITY_FLAGS, ALLES_NEHMEN)?;
        }
        let r = WinHttpSendRequest(g.0, None, None, 0, 0, 0).and_then(|()| WinHttpReceiveResponse(g.0, std::ptr::null_mut()));
        *zert = zertifikat(g.0);
        r.map_err(fehler)?;
        kopfzeile(&g, WINHTTP_QUERY_STATUS_CODE, 0).and_then(|s| s.parse().ok()).ok_or(Fehler::Antwort(t!("kein Status").into()))
    }
}

/// Eine Anfrage, die nie selbst weiterspringt und nie etwas von der Windows-Anmeldung verrät.
fn anfrage(verbindung: &Griff, verb: &str, pfad: &[u16], tls: bool) -> Erg<Griff> {
    let verb = breit(verb);
    let schutz = if tls { WINHTTP_FLAG_SECURE } else { WINHTTP_OPEN_REQUEST_FLAGS(0) };
    // SAFETY: Beide Texte enden mit 0.
    let g = Griff::neu(unsafe {
        WinHttpOpenRequest(
            verbindung.0,
            PCWSTR(verb.as_ptr()),
            PCWSTR(pfad.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            schutz,
        )
    })?;
    option(&g, WINHTTP_OPTION_REDIRECT_POLICY, WINHTTP_OPTION_REDIRECT_POLICY_NEVER)?;
    option(&g, WINHTTP_OPTION_DISABLE_FEATURE, WINHTTP_DISABLE_AUTHENTICATION | WINHTTP_DISABLE_COOKIES)?;
    Ok(g)
}

enum Ereignis {
    Gesendet,
    Kopf,
    Gelesen(usize),
    Fehler(u32),
    /// Der Fingerabdruck passt nicht. Es ging nichts hinaus.
    Fremd,
}

/// Was eine laufende Anfrage braucht. Lebt, bis Windows den Griff wirklich los ist.
struct Lage {
    griff: *mut c_void,
    zu: AtomicBool,
    geprueft: AtomicBool,
    erwartet: Abdruck,
    melden: Sender<Ereignis>,
    kopf: Geheim,
    daten: Vec<u8>,
    /// Hier hinein schreibt nur WinHTTP, und nur zwischen `WinHttpReadData` und `Gelesen`.
    puffer: UnsafeCell<Vec<u8>>,
}

// SAFETY: Der Griff darf aus jedem Faden benutzt werden, den Puffer schützt der Ablauf, siehe oben.
unsafe impl Send for Lage {}
unsafe impl Sync for Lage {}

impl Lage {
    fn schliessen(&self) {
        if !self.zu.swap(true, Ordering::SeqCst) {
            // SAFETY: Der Griff kam von WinHTTP und wird nur hier und nur einmal geschlossen.
            let _ = unsafe { WinHttpCloseHandle(self.griff) };
        }
    }
}

/// Schließt die Anfrage auf jedem Weg hinaus.
struct Offen(Arc<Lage>);

impl Drop for Offen {
    fn drop(&mut self) {
        self.0.schliessen();
    }
}

unsafe extern "system" fn rueckruf(griff: *mut c_void, lage: usize, was: u32, info: *mut c_void, laenge: u32) {
    if lage == 0 {
        return;
    }
    if was == WINHTTP_CALLBACK_STATUS_HANDLE_CLOSING {
        // SAFETY: Der Zeiger kam von `Arc::into_raw`. Das ist die letzte Meldung zu diesem Griff.
        drop(unsafe { Arc::from_raw(lage as *const Lage) });
        return;
    }
    // SAFETY: Bis zur Meldung oben hält der Zeiger die Lage am Leben.
    let l = unsafe { &*(lage as *const Lage) };
    let e = match was {
        WINHTTP_CALLBACK_STATUS_SENDING_REQUEST => {
            // Die Verbindung steht und ist verschlüsselt, die Anfrage ist noch hier.
            if zertifikat(griff).is_some_and(|z| z.abdruck == l.erwartet) {
                l.geprueft.store(true, Ordering::SeqCst);
                return;
            }
            let _ = l.melden.send(Ereignis::Fremd);
            l.schliessen();
            return;
        }
        WINHTTP_CALLBACK_STATUS_SENDREQUEST_COMPLETE => Ereignis::Gesendet,
        WINHTTP_CALLBACK_STATUS_HEADERS_AVAILABLE => Ereignis::Kopf,
        WINHTTP_CALLBACK_STATUS_READ_COMPLETE => Ereignis::Gelesen(laenge as usize),
        // SAFETY: Bei dieser Meldung zeigt `info` auf ein `WINHTTP_ASYNC_RESULT`.
        WINHTTP_CALLBACK_STATUS_REQUEST_ERROR => Ereignis::Fehler(unsafe { (*info.cast::<WINHTTP_ASYNC_RESULT>()).dwError }),
        _ => return,
    };
    let _ = l.melden.send(e);
}

pub struct Fest {
    // Reihenfolge: Felder fallen von oben nach unten, die Verbindung vor der Sitzung.
    verbindung: Griff,
    _sitzung: Griff,
    abdruck: Abdruck,
    anmeldung: Geheim,
}

impl Fest {
    /// `anmeldung` steht fertig für die Zeile `Authorization` da. Geht nur über https.
    pub fn neu(ziel: &Adresse, abdruck: Abdruck, anmeldung: Geheim) -> Erg<Self> {
        if !ziel.tls {
            return Err(Fehler::Unsicher(t!("Ohne https gibt es kein Zertifikat.").into()));
        }
        let host = breit(&ziel.host);
        // Ohne Proxy: Mit einem dazwischen käme die Prüfung schon bei der Anfrage an ihn.
        // SAFETY: Alle Texte enden mit 0 und leben länger als die Aufrufe.
        unsafe {
            let sitzung = Griff::neu(WinHttpOpen(
                w!("DeskPulse"),
                WINHTTP_ACCESS_TYPE_NO_PROXY,
                PCWSTR::null(),
                PCWSTR::null(),
                WINHTTP_FLAG_ASYNC,
            ))?;
            nur_neue_verschluesselung(&sitzung)?;
            WinHttpSetTimeouts(sitzung.0, 10_000, 10_000, 30_000, 60_000).map_err(fehler)?;
            let verbindung = Griff::neu(WinHttpConnect(sitzung.0, PCWSTR(host.as_ptr()), ziel.port, 0))?;
            Ok(Self { verbindung, _sitzung: sitzung, abdruck, anmeldung })
        }
    }

    /// Öffnet die Anfrage und hängt den Rückruf daran. Ohne ihn geht nichts hinaus.
    fn vorbereiten(&self, frage: &Frage) -> Erg<(Offen, Receiver<Ereignis>)> {
        let (verb, kopf, daten) = match frage.inhalt {
            Some((typ, text)) => ("POST", format!("Content-Type: {typ}\r\n"), text.as_bytes().to_vec()),
            None => ("GET", String::new(), vec![]),
        };
        let mut zeilen = Vec::with_capacity(kopf.len() + 512);
        zeilen.extend(kopf.encode_utf16());
        zeilen.extend("Authorization: ".encode_utf16());
        zeilen.extend_from_slice(self.anmeldung.zeichen());
        zeilen.extend("\r\n".encode_utf16());
        let kopf = Geheim::neu(zeilen);
        let g = anfrage(&self.verbindung, frage.verb.unwrap_or(verb), &breit(frage.pfad), true)?;
        option(&g, WINHTTP_OPTION_SECURITY_FLAGS, ALLES_NEHMEN)?;
        let _ = option(&g, WINHTTP_OPTION_DECOMPRESSION, WINHTTP_DECOMPRESSION_FLAG_GZIP | WINHTTP_DECOMPRESSION_FLAG_DEFLATE);
        let flaggen = WINHTTP_CALLBACK_STATUS_SENDING_REQUEST
            | WINHTTP_CALLBACK_STATUS_SENDREQUEST_COMPLETE
            | WINHTTP_CALLBACK_STATUS_HEADERS_AVAILABLE
            | WINHTTP_CALLBACK_STATUS_READ_COMPLETE
            | WINHTTP_CALLBACK_STATUS_REQUEST_ERROR
            | WINHTTP_CALLBACK_STATUS_HANDLE_CLOSING;
        // SAFETY: Der Rückruf ist eine feste Funktion. Solange kein Kontext gesetzt ist, tut er nichts.
        let alt = unsafe { WinHttpSetStatusCallback(g.0, Some(rueckruf), flaggen, 0) };
        // WinHTTP meldet einen Fehler hier mit -1.
        if alt.is_some_and(|f| f as usize == usize::MAX) {
            return Err(fehler(Error::from_thread()));
        }
        let (melden, hoeren) = channel();
        let lage = Arc::new(Lage {
            griff: g.0,
            zu: AtomicBool::new(false),
            geprueft: AtomicBool::new(false),
            erwartet: self.abdruck,
            melden,
            kopf,
            daten,
            puffer: UnsafeCell::new(vec![0; 64 << 10]),
        });
        let zeiger = Arc::into_raw(lage.clone()) as usize;
        // SAFETY: WinHTTP merkt sich nur die Zahl.
        if let Err(e) = unsafe { WinHttpSetOption(Some(g.0), WINHTTP_OPTION_CONTEXT_VALUE, Some(&zeiger.to_ne_bytes())) } {
            // SAFETY: Der Zeiger kam gerade von `into_raw`, und WinHTTP hat ihn nicht.
            drop(unsafe { Arc::from_raw(zeiger as *const Lage) });
            return Err(fehler(e));
        }
        // Ab jetzt schließt `Lage` den Griff.
        std::mem::forget(g);
        Ok((Offen(lage), hoeren))
    }
}

fn warten(hoeren: &Receiver<Ereignis>) -> Erg<Ereignis> {
    match hoeren.recv_timeout(Duration::from_secs(90)) {
        Ok(Ereignis::Fremd) => Err(fremd()),
        Ok(Ereignis::Fehler(n)) => Err(fehler(Error::from_hresult(windows::core::HRESULT::from_win32(n)))),
        Ok(e) => Ok(e),
        Err(_) => Err(Fehler::Netz(t!("Der Server antwortet nicht.").into())),
    }
}

fn fremd() -> Fehler {
    Fehler::Unsicher(t!("Der Server zeigt ein anderes Zertifikat als bisher. Die Anmeldung blieb hier.").into())
}

impl Fest {
    fn versuch(&self, frage: &Frage) -> Erg<Antwort> {
        let (offen, hoeren) = self.vorbereiten(frage)?;
        let l = &offen.0;
        let kopf = l.kopf.zeichen();
        let laenge = u32::try_from(l.daten.len()).map_err(|_| Fehler::Netz(t!("Die Anfrage ist zu groß.").into()))?;
        let daten = (laenge > 0).then_some(l.daten.as_ptr().cast());
        // SAFETY: Kopf und Daten gehören der Lage und leben, bis der Griff zu ist.
        unsafe { WinHttpSendRequest(l.griff, Some(kopf), daten, laenge, laenge, Arc::as_ptr(l) as usize) }.map_err(fehler)?;
        warten(&hoeren)?;
        if !l.geprueft.load(Ordering::SeqCst) {
            return Err(fremd());
        }
        // SAFETY: Die Anfrage ist draußen, der Griff offen.
        unsafe { WinHttpReceiveResponse(l.griff, std::ptr::null_mut()) }.map_err(fehler)?;
        warten(&hoeren)?;
        // Nur zum Lesen geliehen, schließen tut ihn die Lage.
        let g = std::mem::ManuallyDrop::new(Griff(l.griff));
        let status = kopfzeile(&g, WINHTTP_QUERY_STATUS_CODE, 0).and_then(|s| s.parse().ok()).unwrap_or(0);
        let ziel = kopfzeile(&g, WINHTTP_QUERY_LOCATION, 0).filter(|_| (300..400).contains(&status)).unwrap_or_default();
        let mut alles = Vec::new();
        loop {
            let puffer = l.puffer.get();
            // SAFETY: Bis `Gelesen` fasst den Puffer nur WinHTTP an, danach nur wir.
            let (p, n) = unsafe { ((*puffer).as_mut_ptr(), (*puffer).len()) };
            unsafe { WinHttpReadData(l.griff, p.cast(), n as u32, std::ptr::null_mut()) }.map_err(fehler)?;
            let Ereignis::Gelesen(da) = warten(&hoeren)? else { return Err(Fehler::Antwort("durcheinander".into())) };
            if da == 0 {
                break;
            }
            // SAFETY: Wie oben, und mehr als `n` schreibt WinHTTP nicht.
            alles.extend_from_slice(unsafe { std::slice::from_raw_parts(p, da.min(n)) });
            if alles.len() > GRENZE {
                return Err(Fehler::Antwort(t!("viel zu groß").into()));
            }
        }
        if status == 401 {
            return Err(Fehler::Anmeldung);
        }
        Ok(Antwort { status, ziel, text: String::from_utf8_lossy(&alles).into_owned() })
    }
}

impl Leitung for Fest {
    fn senden(&mut self, frage: &Frage) -> Erg<Antwort> {
        self.versuch(frage)
    }
}

/// Ob Windows überhaupt ein Netz hat. Ohne sagt ein Fehlschlag nichts über den Server.
pub fn netz_da() -> bool {
    let mut wie = Default::default();
    // SAFETY: Windows schreibt nur die Zahl.
    unsafe { windows::Win32::Networking::WinInet::InternetGetConnectedState(&mut wie, None) }.is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{Read, Write},
        net::TcpListener,
        process::{Child, Command, Stdio},
    };

    #[test]
    fn abdruck_als_text() {
        let a: Abdruck = std::array::from_fn(|i| i as u8 * 7);
        let t = als_text(&a);
        assert!(t.starts_with("00:07:0E:") && t.len() == 95);
        assert_eq!(aus_text(&t.to_lowercase()), Some(a));
        for s in ["", "00", &t[..92], &format!("{t}:00"), &t.replace("07", "+7"), &t.replace(':', "")] {
            assert_eq!(aus_text(s), None, "{s}");
        }
    }

    #[test]
    fn ansehen_ohne_verschluesselung() {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let a = Adresse::lesen(&format!("http://{}/x", l.local_addr().unwrap())).unwrap();
        let t = std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            let mut p = [0; 4096];
            let n = s.read(&mut p).unwrap();
            s.write_all(b"HTTP/1.1 503 X\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
            String::from_utf8_lossy(&p[..n]).into_owned()
        });
        let b = ansehen(&a, true);
        assert_eq!((b.status, b.zertifikat), (Ok(503), None));
        let da = t.join().unwrap();
        assert!(da.starts_with("GET /x ") && !da.contains("Authorization"));
        assert!(Fest::neu(&a, [0; 32], Geheim::neu(vec![])).is_err());
    }

    /// Ein Server mit selbst ausgestelltem Zertifikat, nur auf diesem PC.
    struct Tls {
        kind: Child,
        ordner: std::path::PathBuf,
        ziel: Adresse,
    }

    impl Tls {
        fn neu(name: &str) -> Self {
            Self::mit(name, &[])
        }

        fn mit(name: &str, dazu: &[&str]) -> Self {
            let ordner = std::env::temp_dir().join(format!("deskpulse-tls-{}-{name}", std::process::id()));
            std::fs::create_dir_all(&ordner).unwrap();
            let openssl = || {
                let mut c = Command::new(std::env::var("OPENSSL").unwrap_or("openssl".into()));
                c.current_dir(&ordner).stderr(Stdio::null());
                c
            };
            let worte = "req -x509 -newkey rsa:2048 -nodes -keyout k.pem -out c.pem -days 30 -subj /CN=server.example";
            assert!(openssl().args(worte.split(' ')).stdout(Stdio::null()).status().unwrap().success());
            let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
            let kind = openssl()
                .args(["s_server", "-quiet", "-key", "k.pem", "-cert", "c.pem", "-accept", &format!("127.0.0.1:{port}")])
                .args(dazu)
                .stdin(Stdio::piped())
                .stdout(std::fs::File::create(ordner.join("da.txt")).unwrap())
                .spawn()
                .unwrap();
            std::thread::sleep(Duration::from_millis(700));
            let ziel = Adresse::lesen(&format!("https://127.0.0.1:{port}")).unwrap();
            Self { kind, ordner, ziel }
        }

        /// Schickt den Text alle 1,2 Sekunden an die offene Verbindung.
        fn antworten(&mut self, text: &'static str) {
            let mut ein = self.kind.stdin.take().unwrap();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(600));
                while ein.write_all(text.as_bytes()).and_then(|()| ein.flush()).is_ok() {
                    std::thread::sleep(Duration::from_millis(1200));
                }
            });
        }

        /// openssl liest unter Windows erst weiter, wenn auch von hier etwas kommt.
        fn pumpen(&mut self, text: &'static str) {
            let mut ein = self.kind.stdin.take().unwrap();
            std::thread::spawn(move || {
                while ein.write_all(text.as_bytes()).and_then(|()| ein.flush()).is_ok() {
                    std::thread::sleep(Duration::from_millis(50));
                }
            });
        }

        fn angekommen(&self) -> String {
            std::thread::sleep(Duration::from_millis(400));
            std::fs::read_to_string(self.ordner.join("da.txt")).unwrap_or_default()
        }
    }

    impl Drop for Tls {
        fn drop(&mut self) {
            let _ = self.kind.kill();
            let _ = self.kind.wait();
            let _ = std::fs::remove_dir_all(&self.ordner);
        }
    }

    fn token() -> Geheim {
        Geheim::neu("PVEAPIToken=jana@pve!probe=nur-ein-test".encode_utf16().collect())
    }

    const JA: &str = "HTTP/1.1 200 OK\r\nContent-Length: 6\r\n\r\nGrüß";

    #[test]
    #[ignore = "braucht openssl, siehe README"]
    fn selbst_ausgestellt_wird_erkannt() {
        let mut t = Tls::neu("sehen");
        t.pumpen(JA);
        let b = ansehen(&t.ziel, true);
        assert!(matches!(b.status, Err(Fehler::Unsicher(_))), "{:?}", b.status);
        let b = ansehen(&t.ziel, false);
        assert_eq!(b.status, Ok(200));
        let tage = (b.zertifikat.unwrap().ablauf - std::time::UNIX_EPOCH.elapsed().unwrap().as_secs() as i64) / 86_400;
        assert!((28..=30).contains(&tage), "{tage}");
        assert!(!t.angekommen().contains("Authorization"));
    }

    /// Ein Server, der nur TLS 1.1 kann, bekommt nichts. Mit 1.2 und 1.3 geht es.
    #[test]
    #[ignore = "braucht openssl, siehe README"]
    fn alte_verschluesselung_wird_abgelehnt() {
        for (art, gut) in [("-tls1_1", false), ("-tls1_2", true), ("-tls1_3", true)] {
            let mut t = Tls::mit(art, &[art, "-cipher", "ALL:@SECLEVEL=0"]);
            t.pumpen(JA);
            let b = ansehen(&t.ziel, false);
            assert_eq!(b.status.is_ok(), gut, "{art}: {:?}", b.status);
        }
    }

    /// Das Wichtigste: Bei falschem Fingerabdruck kommt beim Server kein einziges Zeichen an.
    #[test]
    #[ignore = "braucht openssl, siehe README"]
    fn falscher_abdruck_verraet_nichts() {
        let mut t = Tls::neu("falsch");
        t.pumpen("\n");
        for i in 0..40 {
            let mut f = Fest::neu(&t.ziel, [i; 32], token()).unwrap();
            let r = f.senden(&Frage {
                pfad: "/api2/json/version",
                inhalt: Some(("text/plain", "geheimer Inhalt")),
                ..Frage::default()
            });
            assert_eq!(r.unwrap_err(), fremd());
        }
        assert_eq!(t.angekommen(), "");
    }

    #[test]
    #[ignore = "braucht openssl, siehe README"]
    fn richtiger_abdruck_kommt_durch() {
        let mut t = Tls::neu("richtig");
        let pem = std::fs::read_to_string(t.ordner.join("c.pem")).unwrap();
        let abdruck = aus_pem(&pem);
        t.antworten(JA);
        let mut f = Fest::neu(&t.ziel, abdruck, token()).unwrap();
        let a = f
            .senden(&Frage {
                verb: Some("DELETE"),
                pfad: "/api2/json/x",
                inhalt: Some(("text/plain", "abc")),
                ..Frage::default()
            })
            .unwrap();
        assert_eq!((a.status, a.text.as_str()), (200, "Grüß"));
        let da = t.angekommen();
        assert!(
            da.starts_with("DELETE /api2/json/x HTTP/1.1")
                && da.contains("Authorization: PVEAPIToken=jana@pve!probe=nur-ein-test")
        );
        // Auf derselben Verbindung noch einmal, auch das prüft vorher.
        let a = f.senden(&Frage { pfad: "/zwei", ..Frage::default() }).unwrap();
        assert_eq!(a.text, "Grüß");
        std::thread::sleep(Duration::from_millis(1300));
        let da = t.angekommen();
        assert!(da.contains("\r\n\r\nabcGET /zwei HTTP/1.1"), "{da}");
    }

    fn aus_pem(pem: &str) -> Abdruck {
        use base64::prelude::*;
        let roh: String = pem.lines().filter(|z| !z.starts_with("---")).collect();
        let der = BASE64_STANDARD.decode(roh).unwrap();
        let mut aus = [0; 32];
        // SAFETY: Beide Bereiche leben länger als der Aufruf.
        unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, &der, &mut aus) }.ok().unwrap();
        aus
    }
}
