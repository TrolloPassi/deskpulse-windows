//! Findet den Mailserver zu einer Mailadresse, wie Thunderbird: Der Anbieter nennt ihn auf seiner Webseite
//! (`config-v1.1.xml`) oder im DNS (RFC 6186, RFC 8620), sonst verrät der Eintrag für ankommende Mails, bei wem die
//! Domäne liegt. Gefragt wird nur der Anbieter selbst, und nie mit der Mailadresse, sondern nur nach der Domäne.

use crate::{
    Erg, Fehler,
    ausweis::Bei,
    finden::IMAP,
    imap,
    netz::{Adresse, Anmeldung, Frage, Leitung, WinHttp},
    xml::Knoten,
};
use deskpulse_kern::t;
use std::thread::scope;
use windows::{Win32::NetworkManagement::Dns::*, core::HSTRING};

#[derive(Clone, Debug, PartialEq)]
pub struct Fund {
    /// So, wie der Zugang sie speichert.
    pub adresse: String,
    /// Der Anbieter hat ihn selbst genannt, und zwar so, dass es niemand fälschen kann. DNS kann jemand fälschen. Führt es
    /// zu einem fremden Server, muss ein Mensch ihn ansehen, bevor sein Passwort dorthin geht.
    pub sicher: bool,
}

/// Womit gefragt wird. Im Test ist beides erfunden.
trait Netz: Sync {
    /// Server und Port, der beste zuerst.
    fn srv(&self, name: &str) -> Vec<(String, u16)>;
    fn mx(&self, domaene: &str) -> Vec<String>;
    fn holen(&self, url: &str) -> Option<String>;
}

struct Echt;

pub fn suchen(domaene: &str) -> Erg<Option<Fund>> {
    suchen_mit(domaene, &Echt)
}

fn gehoert(host: &str, domaene: &str) -> bool {
    host == domaene || host.strip_suffix(domaene).is_some_and(|v| v.ends_with('.'))
}

fn microsoft(name: &str) -> bool {
    let e = name.split('.').next().unwrap_or("");
    matches!(e, "outlook" | "hotmail" | "live" | "msn") && name.split('.').count() <= 3
        || gehoert(name, "mail.protection.outlook.com")
        || gehoert(name, "mx.microsoft")
        || gehoert(name, "olc.protection.outlook.com")
}

fn suchen_mit(domaene: &str, n: &dyn Netz) -> Erg<Option<Fund>> {
    let d = domaene.trim().trim_end_matches('.').to_lowercase();
    let bei_microsoft = || {
        if Bei::Microsoft.geht() {
            return Ok(Some(Fund { adresse: format!("{IMAP}{}", imap::MICROSOFT), sicher: true }));
        }
        Err(Fehler::Fehlt(t!("Dein Postfach liegt bei Microsoft 365. Das kann DeskPulse noch nicht.").into()))
    };
    if microsoft(&d) {
        return bei_microsoft();
    }
    if let Some(w) = imap::anbieter(&d) {
        return Ok(Some(Fund { adresse: format!("{IMAP}{}", w.hin.host), sicher: true }));
    }
    // Alles auf einmal, sonst wartet man bei einem stummen Server auf jede Frage einzeln.
    let (jmap, ein, aus, aus_alt, mx, seite, bekannt) = scope(|s| {
        let srv = |was: &'static str| {
            let d = &d;
            s.spawn(move || n.srv(&format!("{was}._tcp.{d}")))
        };
        let (jmap, ein, aus, aus_alt) = (srv("_jmap"), srv("_imaps"), srv("_submissions"), srv("_submission"));
        let mx = s.spawn(|| n.mx(&d));
        let seite = s.spawn(|| n.holen(&format!("https://autoconfig.{d}/mail/config-v1.1.xml")));
        let bekannt = s.spawn(|| n.holen(&format!("https://{d}/.well-known/autoconfig/mail/config-v1.1.xml")));
        (
            jmap.join().unwrap_or_default(),
            ein.join().unwrap_or_default(),
            aus.join().unwrap_or_default(),
            aus_alt.join().unwrap_or_default(),
            mx.join().unwrap_or_default(),
            seite.join().unwrap_or_default(),
            bekannt.join().unwrap_or_default(),
        )
    });
    if let Some((host, port)) = jmap.first() {
        let port = if *port == 443 { String::new() } else { format!(":{port}") };
        return Ok(Some(Fund { adresse: format!("https://{host}{port}"), sicher: gehoert(host, &d) }));
    }
    if let Some(adresse) = seite.iter().chain(&bekannt).find_map(|t| lesen(t, &d)) {
        return Ok(Some(Fund { adresse, sicher: true }));
    }
    if let Some((host, port)) = ein.first() {
        let raus = aus.first().or(aus_alt.first());
        let sicher = gehoert(host, &d) && raus.is_none_or(|(h, _)| gehoert(h, &d));
        let raus = raus.map_or(String::new(), |(h, p)| format!("?smtp={h}:{p}"));
        return Ok(Some(Fund { adresse: format!("{IMAP}{host}:{port}{raus}"), sicher }));
    }
    for m in &mx {
        if microsoft(m) {
            return bei_microsoft();
        }
        // Eine Fälschung führte hier höchstens zu einem anderen großen Anbieter.
        if let Some(host) = imap::anbieter_von_mx(m) {
            return Ok(Some(Fund { adresse: format!("{IMAP}{host}"), sicher: true }));
        }
    }
    // Der Anbieter, bei dem die Domäne liegt, hat vielleicht selbst eine Auskunft.
    if let Some(oben) = mx.iter().filter_map(|m| m.split_once('.')).map(|(_, o)| o).find(|o| o.contains('.') && *o != d) {
        let t = n.holen(&format!("https://autoconfig.{oben}/mail/config-v1.1.xml"));
        if let Some(adresse) = t.and_then(|t| lesen(&t, &d)) {
            return Ok(Some(Fund { adresse, sicher: false }));
        }
    }
    Ok(None)
}

/// Der beste Weg aus der Auskunft. Einer ohne Verschlüsselung oder ohne Passwort zählt nicht.
fn lesen(text: &str, domaene: &str) -> Option<String> {
    let k = Knoten::lesen(text).ok()?;
    let passt = |s: &Knoten| {
        let port: u16 = s.wert(&["port"]).trim().parse().ok()?;
        let host = s.wert(&["hostname"]).trim().replace("%EMAILDOMAIN%", domaene).to_lowercase();
        let gut = host.contains('.') && host.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.');
        // Die App sieht am Port, wie verschlüsselt wird.
        let danach = matches!(port, 143 | 587 | 25);
        let schutz = s.wert(&["socketType"]).trim();
        let art = s.alle("authentication");
        let passwort = art.is_empty() || art.iter().any(|a| a.text.trim().starts_with("password") || a.text.trim() == "plain");
        (gut && passwort && schutz == if danach { "STARTTLS" } else { "SSL" }).then_some((
            host,
            port,
            s.wert(&["username"]).trim().to_string(),
        ))
    };
    let mut ein: Vec<_> =
        k.alle("incomingServer").into_iter().filter(|s| s.attribut("type") == "imap").filter_map(passt).collect();
    // Verschlüsselt vom ersten Byte an ist besser.
    ein.sort_by_key(|(_, p, _)| *p == 143);
    let mut aus: Vec<_> =
        k.alle("outgoingServer").into_iter().filter(|s| s.attribut("type") == "smtp").filter_map(passt).collect();
    aus.sort_by_key(|(_, p, _)| *p != 465);
    let ((host, port, name), (raus, rport, _)) = (ein.first()?, aus.first()?);
    let kurz = if name == "%EMAILLOCALPART%" { "&kurz" } else { "" };
    Some(format!("{IMAP}{host}:{port}?smtp={raus}:{rport}{kurz}"))
}

impl Netz for Echt {
    fn srv(&self, name: &str) -> Vec<(String, u16)> {
        let mut l = dns(name, DNS_TYPE_SRV, |r| {
            // SAFETY: Bei dieser Art steht genau das darin.
            let s = unsafe { &r.Data.Srv };
            (unsafe { s.pNameTarget.to_string() }.unwrap_or_default(), (s.wPriority, s.wPort))
        });
        l.sort_by_key(|(_, (rang, _))| *rang);
        l.into_iter().map(|(h, (_, p))| (h, p)).collect()
    }

    fn mx(&self, domaene: &str) -> Vec<String> {
        let mut l = dns(domaene, DNS_TYPE_MX, |r| {
            // SAFETY: Bei dieser Art steht genau das darin.
            let m = unsafe { &r.Data.Mx };
            (unsafe { m.pNameExchange.to_string() }.unwrap_or_default(), m.wPreference)
        });
        l.sort_by_key(|(_, rang)| *rang);
        l.into_iter().map(|(h, _)| h).collect()
    }

    fn holen(&self, url: &str) -> Option<String> {
        let mut url = url.to_string();
        for _ in 0..3 {
            let a = Adresse::lesen(&url).ok().filter(|a| a.tls)?;
            let r = WinHttp::neu(&a, Anmeldung::Keine).ok()?.senden(&Frage { pfad: &a.pfad, ..Frage::default() }).ok()?;
            match r.status {
                200 => return Some(r.text),
                301 | 302 | 303 | 307 | 308 if r.ziel.starts_with("https://") => url = r.ziel,
                _ => return None,
            }
        }
        None
    }
}

/// Fragt Windows. Heraus kommen nur Namen, die auch einer sein können.
fn dns<T>(name: &str, art: DNS_TYPE, lesen: impl Fn(&DNS_RECORDW) -> (String, T)) -> Vec<(String, T)> {
    let mut liste = std::ptr::null_mut();
    // SAFETY: Der Name endet mit 0, Windows schreibt nur den Zeiger auf die Liste.
    let r = unsafe { DnsQuery_W(&HSTRING::from(name), art, DNS_QUERY_STANDARD, None, &mut liste, None) };
    if r.is_err() || liste.is_null() {
        return vec![];
    }
    let mut aus = vec![];
    let mut hier = liste.cast::<DNS_RECORDW>().cast_const();
    // SAFETY: Die Liste gehört uns bis `DnsFree`, `pNext` zeigt auf den nächsten Eintrag oder auf nichts.
    // `DnsQuery_W` liefert die breite Form, auch wenn der Zeiger anders heißt.
    unsafe {
        while let Some(e) = hier.as_ref() {
            if e.wType == art.0 {
                let (host, t) = lesen(e);
                let host = host.trim_end_matches('.').to_lowercase();
                if host.contains('.') && host.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.') {
                    aus.push((host, t));
                }
            }
            hier = e.pNext;
        }
        DnsFree(Some(liste.cast_const().cast()), DnsFreeRecordList);
    }
    aus
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[derive(Default)]
    struct Probe {
        srv: Vec<(&'static str, &'static str, u16)>,
        mx: Vec<&'static str>,
        seiten: Vec<(&'static str, String)>,
        gefragt: Mutex<Vec<String>>,
    }

    impl Netz for Probe {
        fn srv(&self, name: &str) -> Vec<(String, u16)> {
            self.srv.iter().filter(|(n, ..)| *n == name).map(|(_, h, p)| (h.to_string(), *p)).collect()
        }
        fn mx(&self, _: &str) -> Vec<String> {
            self.mx.iter().map(|m| m.to_string()).collect()
        }
        fn holen(&self, url: &str) -> Option<String> {
            self.gefragt.lock().unwrap().push(url.into());
            self.seiten.iter().find(|(u, _)| *u == url).map(|(_, t)| t.clone())
        }
    }

    fn auskunft(name: &str) -> String {
        let s = |tag: &str, art: &str, host: &str, port: u16, schutz: &str, wie: &str| {
            format!(
                "<{tag} type=\"{art}\"><hostname>{host}</hostname><port>{port}</port><socketType>{schutz}</socketType><username>{name}</username><authentication>{wie}</authentication></{tag}>"
            )
        };
        format!(
            "<?xml version=\"1.0\"?><clientConfig version=\"1.1\"><emailProvider id=\"x\">{}{}{}{}{}{}</emailProvider></clientConfig>",
            s("incomingServer", "pop3", "pop.hoster.example", 995, "SSL", "password-cleartext"),
            s("incomingServer", "imap", "offen.hoster.example", 143, "plain", "password-cleartext"),
            s("incomingServer", "imap", "nur-oauth.hoster.example", 993, "SSL", "OAuth2"),
            s("incomingServer", "imap", "mail.%EMAILDOMAIN%", 993, "SSL", "password-cleartext"),
            s("outgoingServer", "smtp", "raus.hoster.example", 587, "STARTTLS", "password-cleartext"),
            s("outgoingServer", "smtp", "offen.hoster.example", 25, "plain", "password-cleartext"),
        )
    }

    fn fund(p: &Probe) -> Option<(String, bool)> {
        suchen_mit("Firma.example", p).unwrap().map(|f| (f.adresse, f.sicher))
    }

    #[test]
    fn der_anbieter_nennt_ihn() {
        let p = Probe {
            seiten: vec![("https://autoconfig.firma.example/mail/config-v1.1.xml", auskunft("%EMAILLOCALPART%"))],
            ..Probe::default()
        };
        let soll = "imap://mail.firma.example:993?smtp=raus.hoster.example:587&kurz";
        assert_eq!(fund(&p), Some((soll.into(), true)));
        assert!(p.gefragt.lock().unwrap().iter().all(|u| !u.contains('@')));
        assert_eq!(
            fund(&Probe {
                seiten: vec![("https://autoconfig.firma.example/mail/config-v1.1.xml", "<html><p/></html>".into())],
                ..Probe::default()
            }),
            None
        );
    }

    #[test]
    fn dns() {
        let eigen = vec![
            ("_imaps._tcp.firma.example", "mx.firma.example", 993),
            ("_submission._tcp.firma.example", "mx.firma.example", 587),
        ];
        assert_eq!(
            fund(&Probe { srv: eigen, ..Probe::default() }),
            Some(("imap://mx.firma.example:993?smtp=mx.firma.example:587".into(), true))
        );
        // Ein fremder Server, das kann auch eine Fälschung sein. Erst recht einer, der nur so ähnlich heißt.
        for h in ["mail.hoster.example", "boesefirma.example"] {
            let p = Probe { srv: vec![("_imaps._tcp.firma.example", h, 993)], ..Probe::default() };
            assert_eq!(fund(&p), Some((format!("imap://{h}:993"), false)));
        }
        let p = Probe { srv: vec![("_jmap._tcp.firma.example", "jmap.firma.example", 443)], ..Probe::default() };
        assert_eq!(fund(&p), Some(("https://jmap.firma.example".into(), true)));
    }

    #[test]
    fn wo_die_domaene_liegt() {
        let mx = |m| Probe { mx: vec![m], ..Probe::default() };
        assert_eq!(fund(&mx("aspmx.l.google.com")), Some(("imap://imap.gmail.com".into(), true)));
        // Ohne Nummer von Microsoft sagt die App gleich, dass es noch nicht geht.
        for (d, p) in [
            ("firma.example", mx("firma-example.mail.protection.outlook.com")),
            ("hotmail.de", Probe::default()),
            ("live.co.uk", Probe::default()),
        ] {
            let r = suchen_mit(d, &p).ok().flatten().map(|f| f.adresse);
            assert_eq!(r, Bei::Microsoft.geht().then(|| "imap://outlook.office365.com".into()), "{d}");
        }
        assert_eq!(fund(&mx("google.com.boese.example")), None);
        let p = Probe {
            mx: vec!["mx1.hoster.example"],
            seiten: vec![("https://autoconfig.hoster.example/mail/config-v1.1.xml", auskunft("%EMAILADDRESS%"))],
            ..Probe::default()
        };
        assert_eq!(fund(&p), Some(("imap://mail.firma.example:993?smtp=raus.hoster.example:587".into(), false)));
    }

    #[test]
    #[ignore = "fragt das echte DNS, ohne Anmeldung"]
    fn echtes_dns() {
        assert!(Echt.mx("gmail.com").iter().any(|m| m.ends_with(".google.com")), "{:?}", Echt.mx("gmail.com"));
        assert!(Echt.srv("_imaps._tcp.gmail.com").iter().any(|(h, p)| h == "imap.gmail.com" && *p == 993));
        assert!(Echt.mx("gibt-es-nicht.example").is_empty());
    }
}
