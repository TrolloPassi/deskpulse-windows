//! Findet Postfach und Server von selbst (Autodiscover), wie Outlook im Firmennetz.

use crate::{
    Erg, Fehler, Geteilt,
    ews::Ews,
    netz::{Adresse, Anmeldung, Frage, Leitung, WinHttp},
    verzeichnis::{Ich, Verzeichnis},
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
