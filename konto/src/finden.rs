//! Findet Postfach und Server von selbst (Autodiscover), wie Outlook im Firmennetz.

use crate::{
    Erg, Fehler, Geteilt, Server,
    domino::{self, DOMINO},
    ews::Ews,
    graph::{self, GRAPH},
    imap, jmap,
    mehrere::Mehrere,
    netz::{Adresse, Anmeldung, Frage, Leitung, WinHttp},
    tresor::Zugang,
    verzeichnis::{Ich, Verzeichnis},
    wegweiser::{self, Fund},
    xml::{Knoten, sicher},
    zeit::Zone,
};
use deskpulse_kern::{t, tf};

/// Ohne eine einzige Eingabe: Wer bin ich, wo ist mein Postfach, und hinein.
pub fn exchange(zone: Zone) -> Erg<(Ews, Ich)> {
    let v = Verzeichnis::oeffnen()?;
    let ich = v.ich()?;
    let mut grund = Fehler::Fehlt(t!("Die Domäne nennt keinen Exchange-Server.").into());
    for url in v.auskunft()? {
        let r = Adresse::lesen(&url).and_then(|a| {
            let mut w = WinHttp::neu(&a, Anmeldung::Windows)?;
            let ziel = fragen(&mut w, &a.pfad, &ich.adresse)?;
            let (ziel, geteilt) = (Adresse::lesen(&ziel.0)?, ziel.1);
            // Windows kann für einen Servernamen eine andere Anmeldung gespeichert haben, etwa für ein
            // zweites Konto in Outlook, und nimmt sie ungefragt. Unter dem Namen aus dem Active Directory
            // ist derselbe Server mit der eigenen zu erreichen.
            let hier = Adresse { pfad: ziel.pfad.clone(), ..a };
            erstes(vec![ziel, hier], |z| {
                let mut e = Ews::mit_windows(z, &ich.adresse, zone)?;
                e.hinein().map(|()| e.mit_geteilten(geteilt.clone()))
            })
        });
        match r {
            Ok(e) => return Ok((e.mit_verzeichnis(v), ich)),
            // Der nächste Server nähme dieselbe Anmeldung auch nicht an.
            Err(Fehler::Anmeldung) => return Err(Fehler::Anmeldung),
            Err(f) => grund = f,
        }
    }
    Err(grund)
}

/// So steht in der Adresse eines Zugangs, dass er über IMAP geht. Ohne geht er über JMAP.
pub const IMAP: &str = "imap://";

/// Die Adresse, wie `Adresse::lesen` sie versteht. Domino geht immer über https.
pub fn zum_pruefen(adresse: &str) -> String {
    adresse.strip_prefix(DOMINO).map_or(adresse.into(), |h| format!("https://{h}"))
}

/// Das Postfach zu einem gespeicherten Zugang. Hier wird nichts mehr geraten: Mit der anderen Sprache hätte jede Mail
/// eine andere Kennung.
pub fn postfach(z: &Zugang, zone: Zone) -> Erg<(Box<dyn Server>, Ich)> {
    if z.adresse.starts_with(GRAPH) {
        let (s, ich) = graph::anmelden(z, zone)?;
        return Ok((Box::new(s), ich));
    }
    if z.adresse.starts_with(DOMINO) {
        let (s, ich) = domino::anmelden(z, zone)?;
        return Ok((Box::new(Mehrere::domino(s)), ich));
    }
    if z.adresse.starts_with(IMAP) {
        let (s, ich) = imap::anmelden(z, zone)?;
        return Ok((Box::new(s), ich));
    }
    let (s, ich) = jmap::anmelden(&fuer_jmap(z), zone)?;
    Ok((Box::new(s), ich))
}

fn fuer_jmap(z: &Zugang) -> Zugang {
    Zugang { name: imap::name_und_anmeldung(&z.name).1.into(), ..z.clone() }
}

/// Geht der gespeicherte Zugang noch, auch zum Senden?
pub fn pruefen(z: &Zugang, zone: Zone) -> Erg<Ich> {
    if z.adresse.starts_with(GRAPH) {
        return graph::anmelden(z, zone).map(|(_, ich)| ich);
    }
    if z.adresse.starts_with(DOMINO) {
        return domino::anmelden(z, zone).map(|(_, ich)| ich);
    }
    if z.adresse.starts_with(IMAP) { imap::pruefen(z, zone) } else { jmap::anmelden(&fuer_jmap(z), zone).map(|(_, ich)| ich) }
}

/// Was beim Einrichten herauskam.
#[derive(Clone)]
pub enum Eingerichtet {
    /// Der Zugang steht darin so, wie er zu speichern ist.
    Fertig(Ich, Zugang),
    /// Im DNS steht ein fremder Server. Das Passwort ging noch nirgends hin, erst muss jemand zustimmen.
    Fragen(Zugang),
}

/// Probiert einen neuen Zugang aus. Steht darin nur die Domäne der Mailadresse, sucht die App den Server.
pub fn einrichten(z: &Zugang, zone: Zone) -> Erg<Eingerichtet> {
    if z.adresse.starts_with(DOMINO) {
        return domino::einrichten(z, zone).map(|(_, ich)| Eingerichtet::Fertig(ich, z.clone()));
    }
    einrichten_mit(z, |z| pruefen(z, zone), wegweiser::suchen)
}

/// Empfang und Versand, wie man sie jemandem zeigt.
pub fn server_von(z: &Zugang) -> (String, String) {
    let ein = z.adresse.split("://").last().unwrap_or("").split('?').next().unwrap_or("");
    let ohne_port = |s: &str| s.split(':').next().unwrap_or(s).to_string();
    let aus = z.adresse.split_once("smtp=").map_or(ein, |(_, r)| r.split('&').next().unwrap_or(r));
    (ohne_port(ein), ohne_port(aus))
}

fn einrichten_mit(
    z: &Zugang,
    mut versuch: impl FnMut(&Zugang) -> Erg<Ich>,
    suchen: impl Fn(&str) -> Erg<Option<Fund>>,
) -> Erg<Eingerichtet> {
    if [IMAP, GRAPH, DOMINO].iter().any(|v| z.adresse.starts_with(v)) {
        // Den hat gerade jemand bestätigt.
        return versuch(z).map(|ich| Eingerichtet::Fertig(ich, z.clone()));
    }
    let host = z.adresse.trim_start_matches("https://").trim_start_matches(IMAP).trim_end_matches('/');
    let mut mit = |adresse: String| {
        let z = Zugang { adresse, ..z.clone() };
        versuch(&z).map(|ich| Eingerichtet::Fertig(ich, z))
    };
    // Bei großen Anbietern ist der Weg bekannt. Dort muss das Passwort nirgends sonst hin.
    if imap::meint_imap(host) {
        let host = imap::anbieter(host).map_or(host.into(), |w| w.hin.host);
        return mit(format!("{IMAP}{host}"));
    }
    let domaene = imap::name_und_anmeldung(&z.name).1.rsplit_once('@').is_some_and(|(_, d)| d.eq_ignore_ascii_case(host));
    if domaene && let Some(f) = suchen(host)? {
        return if f.sicher { mit(f.adresse) } else { Ok(Eingerichtet::Fragen(Zugang { adresse: f.adresse, ..z.clone() })) };
    }
    let weiter = |f: &Fehler| !matches!(f, Fehler::Anmeldung | Fehler::Unsicher(_));
    let erster = match mit(z.adresse.clone()) {
        Err(f) if weiter(&f) => f,
        r => return r,
    };
    // Steht nur der Teil hinter dem @ da, heißt der Mailserver meist etwas anders.
    let namen = if domaene { vec![format!("imap.{host}"), format!("mail.{host}"), host.into()] } else { vec![host.into()] };
    let mut grund = None;
    for n in namen {
        match mit(format!("{IMAP}{n}")) {
            Err(f @ Fehler::Netz(_)) => grund = grund.or(Some(f)),
            r => return r,
        }
    }
    // War der Server über JMAP da, sagt dessen Antwort nichts über IMAP. Dann zählt der letzte Grund.
    Err(grund.unwrap_or(erster))
}

/// Der erste Weg, der hineinführt. Sonst der Grund vom ersten.
fn erstes<T>(mut wege: Vec<Adresse>, mut versuch: impl FnMut(&Adresse) -> Erg<T>) -> Erg<T> {
    wege.dedup();
    let mut grund = None;
    for w in &wege {
        match versuch(w) {
            Ok(t) => return Ok(t),
            Err(f) => grund = grund.or(Some(f)),
        }
    }
    Err(grund.unwrap_or(Fehler::Fehlt(t!("Kein Server genannt.").into())))
}

/// Postfächer mit vollem Zugriff nennt Exchange hier selbst, so kommen sie auch in Outlook von allein.
fn geteilte(k: &Knoten) -> Vec<Geteilt> {
    let je = |m: &&Knoten| {
        let adresse = m.wert(&["SmtpAddress"]).trim().to_string();
        let name = m.wert(&["DisplayName"]).trim().to_string();
        (m.wert(&["Type"]) == "Delegate" && adresse.contains('@')).then_some(Geteilt { name, adresse })
    };
    k.alle("AlternativeMailbox").iter().filter_map(je).collect()
}

/// Fragt die Auskunft und gibt die Adresse von EWS zurück, dazu die geteilten Postfächer.
fn fragen(l: &mut dyn Leitung, pfad: &str, adresse: &str) -> Erg<(String, Vec<Geteilt>)> {
    let text = format!(
        r#"<?xml version="1.0" encoding="utf-8"?><Autodiscover xmlns="http://schemas.microsoft.com/exchange/autodiscover/outlook/requestschema/2006"><Request><EMailAddress>{}</EMailAddress><AcceptableResponseSchema>http://schemas.microsoft.com/exchange/autodiscover/outlook/responseschema/2006a</AcceptableResponseSchema></Request></Autodiscover>"#,
        sicher(adresse)
    );
    let a = l.senden(&Frage { pfad, inhalt: Some(("text/xml; charset=utf-8", &text)), ..Frage::default() })?;
    if matches!(a.status, 502..=504) {
        return Err(Fehler::Netz(tf!("Exchange ist gerade nicht erreichbar ({}).", a.status)));
    }
    if a.status != 200 {
        return Err(Fehler::Antwort(format!("Autodiscover, Status {}", a.status)));
    }
    let k = Knoten::lesen(&a.text)?;
    // Schon umgezogen: Der eigene Server verweist auf die Adresse in der Cloud.
    if k.alle("RedirectAddr").iter().any(|r| r.text.trim().to_ascii_lowercase().ends_with(".onmicrosoft.com")) {
        return Err(Fehler::Fehlt(t!("Dein Postfach liegt bei Microsoft 365. Das kann DeskPulse noch nicht.").into()));
    }
    let protokolle = k.alle("Protocol");
    // EXCH ist die Adresse im Haus, EXPR die von außen.
    ["EXCH", "EXPR"]
        .iter()
        .flat_map(|art| protokolle.iter().filter(move |p| p.wert(&["Type"]) == *art))
        .map(|p| p.wert(&["EwsUrl"]).trim().to_string())
        .find(|u| !u.is_empty())
        .map(|u| (u, geteilte(&k)))
        .ok_or_else(|| Fehler::Fehlt(t!("Exchange nennt für dieses Postfach keine Adresse.").into()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::netz::probe::Band;

    #[test]
    fn neuer_zugang() {
        let z = |adresse: &str| Zugang {
            dienst: crate::tresor::Dienst::Mailserver,
            adresse: adresse.into(),
            name: "Jana Weber <jana@firma.example>".into(),
            geheim: crate::netz::Geheim::neu(vec![]),
        };
        let fund = std::cell::RefCell::new(None);
        let lauf = |adresse: &str, antwort: &dyn Fn(&str) -> Option<Fehler>| {
            let mut gefragt = vec![];
            let versuch = |z: &Zugang| {
                gefragt.push(z.adresse.clone());
                antwort(&z.adresse).map_or(Ok(Ich { name: String::new(), adresse: String::new() }), Err)
            };
            let r = einrichten_mit(&z(adresse), versuch, |_| Ok(fund.borrow().clone()));
            let r = r.map(|e| match e {
                Eingerichtet::Fertig(_, z) => z.adresse,
                Eingerichtet::Fragen(z) => format!("? {}", z.adresse),
            });
            (r, gefragt)
        };
        *fund.borrow_mut() = Some(Fund { adresse: "imap://mx.firma.example".into(), sicher: true });
        assert_eq!(lauf("https://firma.example", &|_| None).0, Ok("imap://mx.firma.example".into()));
        // Zu einem fremden Server geht das Passwort nicht von selbst.
        *fund.borrow_mut() = Some(Fund { adresse: "imap://mail.hoster.example".into(), sicher: false });
        let (r, gefragt) = lauf("https://firma.example", &|_| None);
        assert_eq!((r, gefragt.len()), (Ok("? imap://mail.hoster.example".into()), 0));
        // Domino gibt es nur auf ausdrücklichen Wunsch, und dann probiert die App nichts anderes.
        let (r, gefragt) = lauf("domino://post.a.example", &|_| Some(Fehler::Fehlt("aus".into())));
        assert_eq!((r.is_err(), gefragt), (true, vec!["domino://post.a.example".to_string()]));
        // Wer selbst einen Server einträgt, bekommt genau den.
        assert_eq!(lauf("https://post.a.example", &|_| None).0, Ok("https://post.a.example".into()));
        *fund.borrow_mut() = None;
        let netz = || Some(Fehler::Netz("weg".into()));
        // Bekannte Anbieter bekommen das Passwort nur an ihren Mailserver.
        assert_eq!(lauf("https://gmx.de", &|_| None), (Ok("imap://imap.gmx.net".into()), vec!["imap://imap.gmx.net".into()]));
        assert_eq!(lauf("https://imap.a.example:993", &|_| None).0, Ok("imap://imap.a.example:993".into()));
        assert_eq!(lauf("https://post.a.example", &|_| None).0, Ok("https://post.a.example".into()));
        let ohne_jmap = |a: &str| if a.starts_with("https") { Some(Fehler::Fehlt("kein JMAP".into())) } else { None };
        assert_eq!(lauf("https://post.a.example", &ohne_jmap).0, Ok("imap://post.a.example".into()));
        // Nur bei der eigenen Domäne rät die App weiter.
        let nur_mail = |a: &str| if a == "imap://mail.firma.example" { None } else { netz() };
        assert_eq!(lauf("https://firma.example", &nur_mail).0, Ok("imap://mail.firma.example".into()));
        assert_eq!(lauf("https://a.example", &nur_mail).1.len(), 2);
        // Ein falsches Passwort probiert sie nicht zweimal, sonst sperrt der Server noch das Konto.
        let (r, gefragt) = lauf("https://firma.example", &|_| Some(Fehler::Anmeldung));
        assert_eq!((r, gefragt.len()), (Err(Fehler::Anmeldung), 1));
    }

    #[test]
    fn zweiter_weg_nur_wenn_noetig() {
        let a = |h: &str| Adresse::lesen(h).unwrap();
        let mut n = 0;
        let r = erstes(vec![a("a.example"), a("b.example")], |x| {
            n += 1;
            if x.host == "b.example" { Ok(x.host.clone()) } else { Err(Fehler::Anmeldung) }
        });
        assert_eq!((r, n), (Ok("b.example".to_string()), 2));
        let mut n = 0;
        let r: Erg<()> = erstes(vec![a("a.example"), a("a.example")], |_| {
            n += 1;
            Err(Fehler::Anmeldung)
        });
        assert_eq!((r, n), (Err(Fehler::Anmeldung), 1), "derselbe Server wird nicht zweimal gefragt");
    }

    #[test]
    fn auskunft() {
        let p = |art: &str, url: &str| format!("<Protocol><Type>{art}</Type><EwsUrl>{url}</EwsUrl></Protocol>");
        let h = |i: String| {
            format!(r#"<Autodiscover xmlns="a"><Response xmlns="b"><Account>{i}</Account></Response></Autodiscover>"#)
        };
        let (aussen, innen) =
            (p("EXPR", "https://aussen.example/EWS/Exchange.asmx"), p("EXCH", "https://innen.example/EWS/Exchange.asmx"));
        let andere = "<AlternativeMailbox><Type>Delegate</Type><DisplayName>Support</DisplayName><SmtpAddress>support@firma.example</SmtpAddress></AlternativeMailbox><AlternativeMailbox><Type>Archive</Type><SmtpAddress>a@firma.example</SmtpAddress></AlternativeMailbox><AlternativeMailbox><Type>Delegate</Type><Server>x</Server></AlternativeMailbox>";
        let umzug = "<Action>redirectAddr</Action><RedirectAddr>a@firma.mail.onmicrosoft.com</RedirectAddr>";
        let texte =
            [h(format!("{aussen}{innen}{andere}")), h(aussen.clone()), h(p("EXCH", "")), h(umzug.into()), "<html>".into()];
        let mut antworten: Vec<_> = texte.iter().map(|t| (200, t.as_str())).collect();
        antworten.push((302, ""));
        let (mut b, g) = Band::neu(&antworten);
        let mut f = || fragen(&mut *b, "/x", "a&b@firma.example");
        let (url, geteilt) = f().unwrap();
        assert_eq!(url, "https://innen.example/EWS/Exchange.asmx");
        assert_eq!(geteilt, [Geteilt { name: "Support".into(), adresse: "support@firma.example".into() }]);
        assert_eq!(f().unwrap().0, "https://aussen.example/EWS/Exchange.asmx");
        assert!(matches!(f(), Err(Fehler::Fehlt(_))));
        assert!(matches!(f(), Err(Fehler::Fehlt(t)) if t.contains("Microsoft 365")));
        assert!(f().is_err() && f().is_err());
        assert!(g.borrow()[0].contains("a&amp;b@firma.example"));
    }
}
