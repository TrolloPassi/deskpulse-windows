//! Anmelden bei Google und Microsoft im Browser (OAuth). Das Passwort sieht nur der Anbieter. Die App bekommt einen
//! Ausweis, mit dem sie sich immer wieder kurze Zugriffe holt. Jeder Anbieter kann ihn jederzeit einziehen.
//!
//! Der Ausweis geht nur an die Adressen, die hier stehen, nie an einen Server aus dem DNS.

use crate::{
    Erg, Fehler,
    netz::{Adresse, Anmeldung, Frage, Geheim, Leitung, WinHttp, leeren},
    tresor::{self, Dienst},
};
use base64::{Engine, prelude::BASE64_URL_SAFE_NO_PAD};
use deskpulse_kern::{t, tf};
use serde_json::Value;
use std::{
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    time::{Duration, Instant},
};
use windows::Win32::Security::Cryptography::{
    BCRYPT_SHA256_ALG_HANDLE, BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom, BCryptHash,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bei {
    Google,
    Microsoft,
}

/// So lange darf jemand im Browser brauchen.
const GEDULD: Duration = Duration::from_secs(10 * 60);
/// So viel eher als nötig holt die App einen neuen Zugriff.
const VORHER: Duration = Duration::from_secs(120);
/// Steht vorn im Tresor. So kann niemand ein Passwort für einen Ausweis halten.
const MARKE: u16 = 0xE0A1;

struct Stelle {
    /// Womit sich die App beim Anbieter meldet. Kommt beim Bauen aus der Umgebung und ist nicht geheim.
    id: &'static str,
    /// Google gibt auch PC-Programmen eins mit und sagt selbst, dass es dort nicht geheim bleibt.
    beiwerk: &'static str,
    anmelden: &'static str,
    server: &'static str,
    pfad: &'static str,
    rechte: &'static str,
    /// Diese Rechner bekommen den Zugriff und sonst keiner.
    rechner: &'static [&'static str],
}

const fn oder_leer(t: Option<&'static str>) -> &'static str {
    match t {
        Some(t) => t,
        None => "",
    }
}

static GOOGLE: Stelle = Stelle {
    id: oder_leer(option_env!("DESKPULSE_GOOGLE_ID")),
    beiwerk: oder_leer(option_env!("DESKPULSE_GOOGLE_BEIWERK")),
    anmelden: "https://accounts.google.com/o/oauth2/v2/auth",
    server: "https://oauth2.googleapis.com",
    pfad: "/token",
    rechte: "https://mail.google.com/",
    rechner: &["imap.gmail.com", "smtp.gmail.com"],
};

static MICROSOFT: Stelle = Stelle {
    id: oder_leer(option_env!("DESKPULSE_MICROSOFT_ID")),
    beiwerk: "",
    anmelden: "https://login.microsoftonline.com/common/oauth2/v2.0/authorize",
    server: "https://login.microsoftonline.com",
    pfad: "/common/oauth2/v2.0/token",
    rechte: "https://graph.microsoft.com/User.Read https://graph.microsoft.com/Mail.ReadWrite https://graph.microsoft.com/Mail.Send https://graph.microsoft.com/Calendars.ReadWrite https://graph.microsoft.com/Contacts.ReadWrite https://graph.microsoft.com/Tasks.ReadWrite https://graph.microsoft.com/MailboxSettings.ReadWrite https://graph.microsoft.com/People.Read offline_access",
    rechner: &["graph.microsoft.com"],
};

impl Bei {
    fn stelle(self) -> &'static Stelle {
        match self {
            Self::Google => &GOOGLE,
            Self::Microsoft => &MICROSOFT,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Google => "Google",
            Self::Microsoft => "Microsoft",
        }
    }

    /// So steht es in der Adresse des Zugangs, hinter `anmeldung=`.
    pub fn wort(self) -> &'static str {
        match self {
            Self::Google => "google",
            Self::Microsoft => "microsoft",
        }
    }

    pub fn aus_wort(w: &str) -> Option<Self> {
        [Self::Google, Self::Microsoft].into_iter().find(|b| b.wort() == w)
    }

    /// Ohne Nummer vom Anbieter gibt es den Knopf nicht.
    pub fn geht(self) -> bool {
        !self.stelle().id.is_empty()
    }

    pub fn darf_zu(self, host: &str) -> bool {
        self.stelle().rechner.contains(&host)
    }
}

/// Zufall von Windows, als Text für eine Adresse.
fn zufall() -> Erg<String> {
    let mut b = [0; 32];
    // SAFETY: Windows füllt genau diesen Puffer.
    let r = unsafe { BCryptGenRandom(None, &mut b, BCRYPT_USE_SYSTEM_PREFERRED_RNG) };
    if r.is_err() {
        return Err(Fehler::Fehlt(t!("Windows gibt gerade keine Zufallszahlen.").into()));
    }
    Ok(BASE64_URL_SAFE_NO_PAD.encode(b))
}

fn abdruck(text: &str) -> Erg<String> {
    let mut b = [0; 32];
    // SAFETY: Beide Puffer leben bis nach dem Aufruf, SHA-256 braucht genau 32 Bytes.
    let r = unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, text.as_bytes(), &mut b) };
    if r.is_err() {
        return Err(Fehler::Fehlt(t!("Windows kann den Abdruck nicht berechnen.").into()));
    }
    Ok(BASE64_URL_SAFE_NO_PAD.encode(b))
}

fn verpackt(t: &str) -> String {
    t.bytes()
        .map(|b| if b.is_ascii_alphanumeric() || b"-._~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") })
        .collect()
}

fn entpackt(t: &str) -> String {
    let (b, mut aus, mut i) = (t.as_bytes(), vec![], 0);
    while i < b.len() {
        let hex = (b[i] == b'%').then(|| b.get(i + 1..i + 3)).flatten().and_then(|h| std::str::from_utf8(h).ok());
        match hex.and_then(|h| u8::from_str_radix(h, 16).ok()) {
            Some(z) => {
                aus.push(z);
                i += 3;
            }
            None => {
                aus.push(if b[i] == b'+' { b' ' } else { b[i] });
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&aus).into_owned()
}

fn felder(f: &[(&str, &str)]) -> String {
    f.iter().map(|(n, w)| format!("{n}={}", verpackt(w))).collect::<Vec<_>>().join("&")
}

/// Zwei Zeichen in einem: Windows speichert je Zugang nur 2560 Bytes, und Ausweise von Microsoft sind lang.
fn einpacken(ausweis: &str) -> Erg<Geheim> {
    if !ausweis.is_ascii() || ausweis.is_empty() || ausweis.len() > 2550 {
        return Err(Fehler::Antwort(t!("ein Ausweis, der nicht in den Tresor passt").into()));
    }
    let paare = ausweis.as_bytes().chunks(2).map(|p| u16::from_be_bytes([p[0], p.get(1).copied().unwrap_or(0)]));
    Ok(Geheim::neu(std::iter::once(MARKE).chain(paare).collect()))
}

fn auspacken(g: &Geheim) -> Option<String> {
    let rest = g.zeichen().strip_prefix(&[MARKE])?;
    let b: Vec<u8> = rest.iter().flat_map(|z| z.to_be_bytes()).filter(|b| *b != 0).collect();
    String::from_utf8(b).ok()
}

/// Eine Anmeldung, die gerade im Browser läuft. Die Antwort kommt an eine Tür, die nur dieser PC erreicht.
pub struct Anfrage {
    bei: Bei,
    tuer: TcpListener,
    zurueck: String,
    marke: String,
    beweis: String,
    /// Diese Seite öffnet die App im Browser.
    pub seite: String,
}

impl Anfrage {
    pub fn neu(bei: Bei, mail: &str) -> Erg<Self> {
        let zu = |_| Fehler::Fehlt(t!("Auf diesem PC ließ sich keine Tür für die Antwort öffnen.").into());
        let tuer = TcpListener::bind("127.0.0.1:0").map_err(zu)?;
        let port = tuer.local_addr().map_err(zu)?.port();
        tuer.set_nonblocking(true).map_err(zu)?;
        // Microsoft lässt nur bei diesem Namen jeden Port zu, Google rät zur Zahl.
        let zurueck = format!("http://{}:{port}", if bei == Bei::Google { "127.0.0.1" } else { "localhost" });
        let (marke, beweis) = (zufall()?, zufall()?);
        let s = bei.stelle();
        let mut f = vec![
            ("client_id", s.id),
            ("response_type", "code"),
            ("redirect_uri", &zurueck),
            ("scope", s.rechte),
            ("state", &marke),
            ("code_challenge_method", "S256"),
            ("login_hint", mail),
            // Sonst nimmt der Browser still das Konto, das dort schon angemeldet ist, auch wenn es ein anderes ist.
            ("prompt", "select_account"),
        ];
        let probe = abdruck(&beweis)?;
        f.push(("code_challenge", &probe));
        let seite = format!("{}?{}", s.anmelden, felder(&f));
        Ok(Self { bei, tuer, seite, zurueck, marke, beweis })
    }

    /// Wartet auf den Browser und holt den Ausweis. Dauert, also nicht im Fenster aufrufen.
    pub fn warten(self, abbruch: &AtomicBool) -> Erg<Geheim> {
        let bis = Instant::now() + GEDULD;
        let code = loop {
            if abbruch.load(Relaxed) {
                return Err(Fehler::Fehlt(t!("Abgebrochen.").into()));
            }
            if Instant::now() > bis {
                return Err(Fehler::Fehlt(t!("Im Browser hat sich niemand angemeldet.").into()));
            }
            match self.tuer.accept() {
                Ok((s, _)) => {
                    if let Some(r) = hoeren(s, &self.marke) {
                        break r?;
                    }
                }
                Err(_) => std::thread::sleep(Duration::from_millis(100)),
            }
        };
        let s = self.bei.stelle();
        let mut leitung = WinHttp::neu(&Adresse::lesen(s.server)?, Anmeldung::Keine)?;
        einloesen(&mut leitung, self.bei, &code, &self.zurueck, &self.beweis)
    }
}

/// Eine Anfrage an die Tür. Nichts, wenn sie nicht vom Anbieter kommt, etwa die nach dem Bild für den Reiter.
fn hoeren(mut s: TcpStream, marke: &str) -> Option<Erg<String>> {
    s.set_nonblocking(false).ok()?;
    s.set_read_timeout(Some(Duration::from_secs(3))).ok()?;
    let (mut b, mut n) = (vec![0; 16 << 10], 0);
    while n < b.len() && !b[..n].windows(2).any(|w| w == b"\r\n") {
        match s.read(&mut b[n..]) {
            Ok(k @ 1..) => n += k,
            _ => return None,
        }
    }
    let erste = String::from_utf8_lossy(&b[..n]).lines().next().unwrap_or_default().to_string();
    let r = antwort(&erste, marke);
    let (status, text) = match &r {
        Some(Ok(_)) => ("200 OK", t!("Geschafft. Du kannst dieses Fenster schließen und zu DeskPulse zurückgehen.")),
        Some(Err(_)) => ("200 OK", t!("Das hat nicht geklappt. In DeskPulse steht, warum.")),
        None => ("404 Not Found", ""),
    };
    let seite = format!(
        "<!doctype html><meta charset=utf-8><title>DeskPulse</title><body style=\"font:18px 'Segoe UI',sans-serif;background:#2337a5;color:#fff;display:grid;place-items:center;height:100vh;margin:0\"><p>{text}</p>"
    );
    let _ = write!(
        s,
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nContent-Security-Policy: default-src 'none'; style-src 'unsafe-inline'\r\nConnection: close\r\n\r\n{seite}",
        seite.len()
    );
    r
}

/// Aus `GET /?code=…&state=… HTTP/1.1`. Ohne die richtige Marke zählt nichts, auch kein Fehler.
fn antwort(zeile: &str, marke: &str) -> Option<Erg<String>> {
    let pfad = zeile.strip_prefix("GET ")?.split(' ').next()?;
    let (_, frage) = pfad.split_once('?')?;
    let feld = |n: &str| frage.split('&').filter_map(|p| p.split_once('=')).find(|(k, _)| *k == n).map(|(_, w)| entpackt(w));
    if feld("state")? != marke {
        return None;
    }
    if let Some(f) = feld("error") {
        return Some(Err(Fehler::Fehlt(match f.as_str() {
            "access_denied" => t!("Du hast die Anmeldung im Browser abgelehnt.").into(),
            _ => tf!("Die Anmeldung ging nicht: {}", kurz(&f)),
        })));
    }
    feld("code").map(Ok)
}

/// Ein Fehlerwort vom Anbieter. Es landet auf dem Schirm, also nur harmlose Zeichen.
fn kurz(t: &str) -> String {
    t.chars().filter(|c| c.is_ascii_alphanumeric() || "_- ".contains(*c)).take(60).collect()
}

fn fragen(leitung: &mut dyn Leitung, bei: Bei, mut f: Vec<(&str, &str)>) -> Erg<Value> {
    let s = bei.stelle();
    f.push(("client_id", s.id));
    if !s.beiwerk.is_empty() {
        f.push(("client_secret", s.beiwerk));
    }
    let inhalt = Some(("application/x-www-form-urlencoded", &*felder(&f)));
    let a = leitung.senden(&Frage { pfad: s.pfad, inhalt, ..Default::default() })?;
    let v: Value = serde_json::from_str(&a.text).unwrap_or_default();
    match (a.status, v["error"].as_str()) {
        (200, None) => Ok(v),
        // Eingezogen, abgelaufen oder das Passwort ist neu.
        (_, Some("invalid_grant" | "interaction_required")) => Err(Fehler::Anmeldung),
        (500.. | 429, _) | (_, Some("temporarily_unavailable")) => {
            Err(Fehler::Netz(tf!("{} antwortet gerade nicht richtig ({}).", bei.name(), a.status)))
        }
        (n, f) => Err(Fehler::Fehlt(tf!("{} lehnt die Anmeldung ab: {}", bei.name(), kurz(f.unwrap_or(&n.to_string()))))),
    }
}

fn einloesen(leitung: &mut dyn Leitung, bei: Bei, code: &str, zurueck: &str, beweis: &str) -> Erg<Geheim> {
    let f = vec![("grant_type", "authorization_code"), ("code", code), ("redirect_uri", zurueck), ("code_verifier", beweis)];
    let v = fragen(leitung, bei, f)?;
    // Bei Google lassen sich einzelne Haken wegnehmen. Ohne diesen geht keine Mail.
    let noetig = bei.stelle().rechte.split(' ').filter(|r| r.starts_with("https://"));
    let hat = v["scope"].as_str().unwrap_or_default().to_lowercase();
    if !hat.is_empty() && noetig.clone().any(|r| !hat.split(' ').any(|h| h == r.to_lowercase())) {
        return Err(Fehler::Fehlt(t!("Im Browser fehlte die Erlaubnis für deine Mails. Setz dort alle Haken.").into()));
    }
    let ausweis = v["refresh_token"].as_str().ok_or_else(|| Fehler::Antwort(t!("kein Ausweis").into()))?;
    let g = einpacken(ausweis)?;
    merken(&g, &v);
    Ok(g)
}

/// Ein Zugriff, solange er gilt. `von` ist der Ausweis dazu, `neu` ein frischerer, falls es einen gibt.
struct Zugriff {
    von: Geheim,
    neu: Option<Geheim>,
    zugriff: Geheim,
    bis: Instant,
}

static ZUGRIFFE: Mutex<Vec<Zugriff>> = Mutex::new(vec![]);

fn gleich(a: &Geheim, b: &Geheim) -> bool {
    a.zeichen() == b.zeichen()
}

fn merken(von: &Geheim, v: &Value) -> Option<Geheim> {
    let zugriff = Geheim::neu(v["access_token"].as_str()?.encode_utf16().collect());
    let bis = Instant::now() + Duration::from_secs(v["expires_in"].as_u64().unwrap_or(600)).saturating_sub(VORHER);
    let neu = v["refresh_token"].as_str().and_then(|a| einpacken(a).ok()).filter(|n| !gleich(n, von));
    let mut alle = ZUGRIFFE.lock().unwrap_or_else(|e| e.into_inner());
    let alt = alle.iter().position(|z| gleich(&z.von, von)).map(|i| alle.swap_remove(i));
    let neu = neu.or(alt.and_then(|a| a.neu));
    alle.push(Zugriff { von: von.clone(), neu, zugriff: zugriff.clone(), bis });
    Some(zugriff)
}

/// Womit sich die App jetzt beim Mailserver meldet. Fragt nur nach, wenn der letzte Zugriff bald endet oder `frisch` ist.
pub fn zugriff(bei: Bei, ausweis: &Geheim, frisch: bool) -> Erg<Geheim> {
    let mut mit = ausweis.clone();
    {
        let alle = ZUGRIFFE.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(z) = alle.iter().find(|z| gleich(&z.von, ausweis)) {
            if !frisch && z.bis > Instant::now() {
                return Ok(z.zugriff.clone());
            }
            mit = z.neu.clone().unwrap_or(mit);
        }
    }
    let leitung = &mut WinHttp::neu(&Adresse::lesen(bei.stelle().server)?, Anmeldung::Keine)?;
    let (z, neu) = erneuern(leitung, bei, ausweis, &mit)?;
    // Der alte gilt noch eine Weile, auf Dauer aber nur der neue.
    if let Some(neu) = neu {
        for mut z in tresor::alle(Dienst::Mailserver).into_iter().filter(|z| gleich(&z.geheim, &mit)) {
            z.geheim = neu.clone();
            let _ = tresor::sichern(&z);
        }
    }
    Ok(z)
}

fn erneuern(leitung: &mut dyn Leitung, bei: Bei, von: &Geheim, mit: &Geheim) -> Erg<(Geheim, Option<Geheim>)> {
    let text = auspacken(mit).ok_or_else(|| {
        Fehler::Fehlt(tf!("{} braucht die Anmeldung im Browser. Nimm „Anderes Postfach einrichten“.", bei.name()))
    })?;
    let v = fragen(leitung, bei, vec![("grant_type", "refresh_token"), ("refresh_token", &text)])?;
    let neu = v["refresh_token"].as_str().and_then(|a| einpacken(a).ok()).filter(|n| !gleich(n, mit));
    let z = merken(von, &v).ok_or_else(|| Fehler::Antwort(t!("kein Zugriff").into()))?;
    Ok((z, neu))
}

/// Was der Mailserver bei `XOAUTH2` erwartet.
pub fn xoauth2(name: &str, zugriff: &Geheim) -> String {
    let mut text: Vec<u16> = zugriff.zeichen().to_vec();
    let s = format!("user={name}\x01auth=Bearer {}\x01\x01", String::from_utf16_lossy(&text));
    leeren(&mut text);
    base64::prelude::BASE64_STANDARD.encode(s)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::netz::probe::Band;

    fn feld(seite: &str, n: &str) -> String {
        let (_, f) = seite.split_once('?').unwrap();
        f.split('&').filter_map(|p| p.split_once('=')).find(|(k, _)| *k == n).map(|(_, w)| entpackt(w)).unwrap()
    }

    #[test]
    fn die_seite_im_browser() {
        // Das Beispiel aus RFC 7636.
        assert_eq!(
            abdruck("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk").unwrap(),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
        for bei in [Bei::Google, Bei::Microsoft] {
            let a = Anfrage::neu(bei, "jana+x@firma.example").unwrap();
            assert_eq!(feld(&a.seite, "login_hint"), "jana+x@firma.example");
            assert_eq!(feld(&a.seite, "code_challenge"), abdruck(&a.beweis).unwrap());
            assert_eq!(feld(&a.seite, "redirect_uri"), a.zurueck);
            assert_eq!(feld(&a.seite, "prompt"), "select_account");
            assert!(!a.seite.contains(&a.beweis), "der Beweis bleibt hier");
            assert!(a.beweis.len() >= 43 && a.marke != a.beweis);
        }
    }

    #[test]
    fn nur_die_eigene_antwort_zaehlt() {
        assert_eq!(antwort("GET /?state=m&code=a%2Fb HTTP/1.1", "m"), Some(Ok("a/b".into())));
        for fremd in [
            "GET /favicon.ico HTTP/1.1",
            "GET /?code=a HTTP/1.1",
            "GET /?state=x&code=a HTTP/1.1",
            "POST /?state=m&code=a HTTP/1.1",
            "",
        ] {
            assert_eq!(antwort(fremd, "m"), None, "{fremd}");
        }
        assert_eq!(antwort("GET /?state=x&error=access_denied HTTP/1.1", "m"), None);
        let Some(Err(Fehler::Fehlt(t))) = antwort("GET /?state=m&error=%3Cb%3Eoh HTTP/1.1", "m") else { panic!() };
        assert!(t.ends_with("bohb") || t.ends_with("boh"), "{t}");
    }

    #[test]
    fn durch_die_tuer() {
        let a = Anfrage::neu(Bei::Google, "").unwrap();
        let ort = a.tuer.local_addr().unwrap();
        let marke = a.marke.clone();
        let browser = std::thread::spawn(move || {
            let ruf = |pfad: String| {
                let mut s = TcpStream::connect(ort).unwrap();
                write!(s, "GET {pfad} HTTP/1.1\r\nHost: x\r\n\r\n").unwrap();
                let mut t = String::new();
                let _ = s.read_to_string(&mut t);
                t
            };
            assert!(ruf("/favicon.ico".into()).starts_with("HTTP/1.1 404"));
            assert!(ruf(format!("/?state={marke}&error=access_denied")).starts_with("HTTP/1.1 200"));
        });
        let r = a.warten(&AtomicBool::new(false));
        browser.join().unwrap();
        assert!(matches!(r, Err(Fehler::Fehlt(_))));
        let a = Anfrage::neu(Bei::Google, "").unwrap();
        assert!(a.warten(&AtomicBool::new(true)).is_err());
    }

    #[test]
    fn ausweis_und_zugriff() {
        let g = einpacken("1//0abc").unwrap();
        assert_eq!(auspacken(&g).as_deref(), Some("1//0abc"));
        assert_eq!(auspacken(&einpacken("gerade").unwrap()).as_deref(), Some("gerade"));
        assert_eq!(auspacken(&Geheim::neu("passwort".encode_utf16().collect())), None);
        assert!(einpacken(&"x".repeat(2551)).is_err());

        let (mut b, gefragt) = Band::neu(&[
            (200, r#"{"access_token":"z1","expires_in":3600,"refresh_token":"r1","scope":"https://mail.google.com/"}"#),
            (200, r#"{"access_token":"z2","expires_in":3600,"refresh_token":"r2"}"#),
            (400, r#"{"error":"invalid_grant"}"#),
            (503, ""),
            (200, r#"{"access_token":"z","refresh_token":"r","scope":"openid"}"#),
        ]);
        let r1 = einloesen(&mut *b, Bei::Google, "c/1", "http://127.0.0.1:1", "beweis").unwrap();
        assert_eq!(auspacken(&r1).as_deref(), Some("r1"));
        // Solange er gilt, fragt niemand noch einmal.
        assert_eq!(zugriff(Bei::Google, &r1, false).unwrap().als_text(), "z1");
        let (z, neu) = erneuern(&mut *b, Bei::Google, &r1, &r1).unwrap();
        assert_eq!((z.als_text().as_str(), neu.and_then(|n| auspacken(&n)).as_deref()), ("z2", Some("r2")));
        assert_eq!(zugriff(Bei::Google, &r1, false).unwrap().als_text(), "z2");
        assert_eq!(erneuern(&mut *b, Bei::Google, &r1, &r1).err(), Some(Fehler::Anmeldung));
        assert!(matches!(erneuern(&mut *b, Bei::Google, &r1, &r1), Err(Fehler::Netz(_))));
        assert!(matches!(einloesen(&mut *b, Bei::Google, "c", "x", "y"), Err(Fehler::Fehlt(_))), "ohne Haken für Mails");
        let g = gefragt.borrow();
        assert!(g[0].contains("code=c%2F1") && g[0].contains("code_verifier=beweis") && g[1].contains("refresh_token=r1"));
    }

    #[test]
    fn nur_zum_eigenen_anbieter() {
        assert!(Bei::Google.darf_zu("imap.gmail.com") && !Bei::Google.darf_zu("imap.gmail.com.boese.example"));
        assert!(!Bei::Microsoft.darf_zu("imap.gmail.com"));
        let z = Geheim::neu("tok".encode_utf16().collect());
        let b = base64::prelude::BASE64_STANDARD.decode(xoauth2("a@b.example", &z)).unwrap();
        assert_eq!(b, b"user=a@b.example\x01auth=Bearer tok\x01\x01");
    }
}
