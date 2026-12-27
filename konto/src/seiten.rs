//! Sieht nach, ob Webseiten antworten und wie lange ihr Zertifikat noch gilt.
//! Ohne jede Anmeldung, und vom Inhalt wird nichts geladen.

use crate::{Erg, Fehler, netz::Adresse, siegel};
use deskpulse_kern::systeme::{Seite, Seitenstand};
use deskpulse_kern::{t, tf};
use std::time::Instant;

/// Ohne etwas davor gilt https. Hier darf es auch http sein, denn es geht nichts Geheimes hinaus.
pub fn adresse(text: &str) -> Erg<Adresse> {
    let text = text.trim();
    let offen = text.get(..7).is_some_and(|t| t.eq_ignore_ascii_case("http://"));
    if !offen {
        return Adresse::lesen(text);
    }
    let rest = &text[7..];
    let host = rest.split('/').next().unwrap_or_default();
    let mut a = Adresse::lesen(&format!("https://{rest}"))?;
    a.tls = false;
    if !host.contains(':') {
        a.port = 80;
    }
    Ok(a)
}

fn jetzt() -> i64 {
    std::time::UNIX_EPOCH.elapsed().map_or(0, |d| d.as_secs() as i64)
}

/// `None`, wenn dieser PC selbst kein Netz hat. Dann sagt der Versuch nichts über die Seite.
pub fn pruefen(s: &Seite) -> Option<Seitenstand> {
    let a = match adresse(&s.adresse) {
        Ok(a) => a,
        Err(_) => return Some(Seitenstand { text: t!("Die Adresse passt nicht.").into(), ..Default::default() }),
    };
    let seit = Instant::now();
    let b = siegel::ansehen(&a, true);
    let millis = seit.elapsed().as_millis().min(99_999) as u32;
    let mut ablauf = b.zertifikat.map(|z| z.ablauf);
    let (ok, text) = match b.status {
        Ok(status) => urteil(status),
        Err(Fehler::Unsicher(t)) => {
            // Nur nachsehen, woran es liegt. Auch dabei geht nichts Geheimes hinaus.
            ablauf = ablauf.or_else(|| siegel::ansehen(&a, false).zertifikat.map(|z| z.ablauf));
            let vorbei = ablauf.is_some_and(|e| e < jetzt());
            (false, if vorbei { t!("Das Zertifikat ist abgelaufen.").into() } else { t })
        }
        Err(_) if !siegel::netz_da() => return None,
        Err(Fehler::Netz(t)) => (false, t),
        Err(f) => (false, f.text()),
    };
    Some(Seitenstand { ok, text, millis, ablauf, fehlt: 0 })
}

/// Eine Anmeldeseite, eine Weiterleitung oder „Nicht erlaubt" heißt: Der Server lebt.
fn urteil(status: u32) -> (bool, String) {
    match status {
        404 => (false, t!("Seite nicht gefunden (404)").into()),
        500.. => (false, tf!("Server meldet Fehler {status}"; status)),
        _ => (true, t!("Erreichbar").into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{Read, Write},
        net::TcpListener,
    };

    #[test]
    fn adressen() {
        let a = |t| adresse(t).map(|a| (a.host, a.port, a.tls, a.pfad)).ok();
        assert_eq!(a(" www.firma.example "), Some(("www.firma.example".into(), 443, true, "".into())));
        assert_eq!(a("HTTP://intern.example/x"), Some(("intern.example".into(), 80, false, "/x".into())));
        assert_eq!(a("http://intern.example:8080"), Some(("intern.example".into(), 8080, false, "".into())));
        for t in ["", "http://", "ftp://x", "a b", "http://a b"] {
            assert_eq!(a(t), None, "{t}");
        }
    }

    #[test]
    fn antworten() {
        for (status, ok) in [(200, true), (302, true), (401, true), (403, true), (404, false), (500, false), (503, false)] {
            assert_eq!(urteil(status).0, ok, "{status}");
        }
    }

    #[test]
    fn nachsehen() {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let s = |adresse: String| Seite { nr: 1, name: String::new(), adresse };
        let seite = s(format!("http://{}", l.local_addr().unwrap()));
        let t = std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            let _ = s.read(&mut [0; 4096]).unwrap();
            s.write_all(b"HTTP/1.1 302 X\r\nLocation: https://boese.example/\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                .unwrap();
        });
        let da = pruefen(&seite).unwrap();
        assert_eq!((da.ok, da.text.as_str(), da.ablauf), (true, "Erreichbar", None));
        t.join().unwrap();
        assert!(!pruefen(&s("a b".into())).unwrap().ok);
    }
}
