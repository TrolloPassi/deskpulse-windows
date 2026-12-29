//! Der Mailserver aus `werkzeug/testserver.py`: echt, aber nur auf diesem PC und mit erfundenen Leuten.
//! Oder der Exchange in der abgeschotteten Test-VM, dann läuft auch die App dort.

use crate::{
    Erg, Fehler,
    domino::{self, Domino},
    ews::Ews,
    imap::{Imap, Schutz, Wege, Ziel},
    jmap::Jmap,
    netz::{Adresse, Anmeldung, Frage, Geheim, Leitung, WinHttp},
    tresor::{Dienst, Zugang},
    verzeichnis::Ich,
    zeit::Zone,
};

fn zugang() -> Option<serde_json::Value> {
    let ort = std::env::var("LOCALAPPDATA").ok()? + r"\deskpulse-werkzeug\testserver\zugang.json";
    serde_json::from_str(&std::fs::read_to_string(ort).ok()?).ok()
}

/// Die Adresse einer erfundenen Person. `.example` und `.internal` gibt es im Internet nie, an `.test` stellt Exchange nichts zu.
pub fn adresse(name: &str) -> String {
    let exchange = zugang().is_some_and(|z| z["url"].as_str().is_some_and(|u| u.contains(EXCHANGE)));
    format!("{name}@{}", if exchange { "firma.internal" } else { "firma.example" })
}

const EXCHANGE: &str = "ex1.firma.test";

fn anmelden(name: &str) -> Erg<(Adresse, Anmeldung, Ich)> {
    let fehlt = || Fehler::Fehlt("Der Testserver ist nicht eingerichtet, siehe werkzeug/testserver.py.".into());
    let z = zugang().ok_or_else(fehlt)?;
    let ziel = nur_hier(z["url"].as_str().unwrap_or_default())?;
    let geheim = Geheim::neu(z["passwort"].as_str().unwrap_or_default().encode_utf16().collect());
    let ich = Ich { name: name.into(), adresse: adresse(name) };
    Ok((ziel, Anmeldung::Name(ich.adresse.clone(), geheim), ich))
}

/// Meldet sich als eine der erfundenen Personen an, zum Beispiel `pascal`.
pub fn als(name: &str, zone: Zone) -> Erg<(Ews, Ich)> {
    let (ziel, mit, ich) = anmelden(name)?;
    Ok((Ews::mit_anmeldung(&ziel, &ich.adresse, mit, zone)?, ich))
}

/// Dieselbe Person über JMAP, also ohne alles, was von Exchange kommt.
pub fn als_jmap(name: &str, zone: Zone) -> Erg<(Jmap, Ich)> {
    let (ziel, mit, _) = anmelden(name)?;
    let mut j = Jmap::mit_anmeldung(&Adresse { pfad: String::new(), ..ziel }, mit, zone)?;
    let ich = j.ich()?;
    Ok((j, ich))
}

/// Dieselbe Person über IMAP und SMTP.
pub fn als_imap(name: &str, zone: Zone) -> Erg<(Imap, Ich)> {
    let (ziel, mit, _) = anmelden(name)?;
    let Anmeldung::Name(name, geheim) = mit else { return Err(Fehler::Anmeldung) };
    let z = zugang().unwrap_or_default();
    let port = |was: &str| z[was].as_u64().and_then(|p| u16::try_from(p).ok()).unwrap_or(0);
    // Davor kann etwas sitzen, das jede Antwort aufhält, wie ein Server weit weg.
    let umweg = std::env::var("DESKPULSE_IMAP_UMWEG").ok().and_then(|p| p.parse().ok());
    let zu = |was: &str| Ziel::neu(&ziel.host, umweg.filter(|_| was == "imap").unwrap_or(port(was)), Schutz::Keiner);
    // So wie jemand seinen Namen in den Einstellungen einträgt.
    let anzeige = match name.split('@').next().unwrap_or_default() {
        "pascal" => "Pascal Beispiel",
        "jana" => "Jana Weber",
        _ => "Tom Öztürk",
    };
    let (i, ich) = Imap::neu(Wege { hin: zu("imap"), hinaus: vec![zu("smtp")], kurz: false, mit: None }, &name, &geheim, zone)?;
    Ok(i.mit_namen(ich, anzeige))
}

fn domino_zugang() -> Option<serde_json::Value> {
    let ort = std::env::var("LOCALAPPDATA").ok()? + r"\deskpulse-werkzeug\dominoserver\zugang.json";
    serde_json::from_str(&std::fs::read_to_string(ort).ok()?).ok()
}

/// Dieselbe Person an dem Domino, den `werkzeug/dominoserver.py` nachstellt. `weiter`: Teilt sich, was sie schon weiß, mit
/// früheren Verbindungen, wie in der App. Ohne ist es wie an einem anderen Gerät.
pub fn als_domino(name: &str, zone: Zone, weiter: bool) -> Erg<(Domino, Ich)> {
    let z = domino_zugang().ok_or_else(|| Fehler::Fehlt("Starte zuerst python werkzeug/dominoserver.py.".into()))?;
    let geheim = Geheim::neu(z["passwort"][name].as_str().unwrap_or_default().encode_utf16().collect());
    domino_mit(&format!("{name}@firma.example"), &geheim, "directory", zone, weiter)
}

/// Mit einem bestimmten Passwort, auch einem falschen.
pub fn domino_mit(name: &str, geheim: &Geheim, buch: &str, zone: Zone, weiter: bool) -> Erg<(Domino, Ich)> {
    let z = domino_zugang().unwrap_or_default();
    domino::anmelden_bei(nur_hier(z["url"].as_str().unwrap_or_default())?, name, geheim, buch, zone, weiter)
}

/// Schaltet am nachgestellten Domino Störungen ein oder wirft Mails ein, siehe `steuern` dort.
pub fn domino_steuern(was: &serde_json::Value) -> Erg<serde_json::Value> {
    let z = domino_zugang().unwrap_or_default();
    let ziel = nur_hier(z["url"].as_str().unwrap_or_default())?;
    let kopf = format!("X-Steuer: {}\r\n", z["steuer"].as_str().unwrap_or_default());
    let inhalt = was.to_string();
    let frage = Frage { pfad: "/steuer", inhalt: Some(("application/json", &inhalt)), kopf: &kopf, ..Frage::default() };
    let a = WinHttp::neu(&ziel, Anmeldung::Keine)?.senden(&frage)?;
    serde_json::from_str(&a.text).map_err(|_| Fehler::Antwort(a.text))
}

/// Legt viele kleine Mails in einen Ordner, jede eine Minute nach der vorigen angekommen.
pub fn fuellen(name: &str, ordner: &str, anzahl: usize) -> Erg<()> {
    als_imap(name, |_| 0)?.0.fuellen(ordner, anzahl)
}

/// Derselbe Zugang, wie ihn die Einstellungen der App speichern. Mit falschem Passwort, um die Meldung zu sehen.
pub fn zugang_wie_eingegeben(name: &str, falsch: bool) -> Erg<Zugang> {
    let (ziel, mit, ich) = anmelden(name)?;
    let Anmeldung::Name(_, geheim) = mit else { return Err(Fehler::Anmeldung) };
    let geheim = if falsch { Geheim::neu("falsch".encode_utf16().collect()) } else { geheim };
    let adresse = format!("{}://{}:{}", if ziel.tls { "https" } else { "http" }, ziel.host, ziel.port);
    Ok(Zugang { dienst: Dienst::Mailserver, adresse, name: ich.adresse, geheim })
}

/// Mit einem Zugang, wie ihn jemand für ein weiteres Postfach eingibt.
pub fn mit_zugang(z: &Zugang, zone: Zone) -> Erg<Ews> {
    let (ziel, ..) = anmelden("pascal")?;
    Ews::mit_anmeldung(&ziel, &z.name, Anmeldung::Name(z.name.clone(), z.geheim.clone()), zone)
}

/// Legt eine fertige Mail in den Posteingang, als käme sie von draußen.
pub fn einwerfen(name: &str, mime: &str, zone: Zone) -> Erg<()> {
    als_jmap(name, zone)?.0.einlegen(mime)
}

/// Pascal darf Toms Posteingang und Janas Kalender lesen, mehr nicht.
pub fn freigeben(zone: Zone) -> Erg<()> {
    als_jmap("tom", zone)?.0.lesen_lassen(&adresse("pascal"), false)?;
    als_jmap("jana", zone)?.0.lesen_lassen(&adresse("pascal"), true)
}

/// So gerät nie ein echtes Postfach in die Tests.
fn nur_hier(url: &str) -> Erg<Adresse> {
    let a = Adresse::lesen(url)?;
    if a.host == "127.0.0.1" || a.host == EXCHANGE {
        Ok(a)
    } else {
        Err(Fehler::Unsicher("Der Testserver läuft nur auf diesem PC oder in der Test-VM.".into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nie_woanders() {
        assert!(nur_hier("http://127.0.0.1:18080/EWS/Exchange.asmx").is_ok());
        assert!(nur_hier("https://ex1.firma.test/EWS/Exchange.asmx").is_ok());
        for u in [
            "https://ex1.firma.test.firma.example/",
            "https://mail.firma.example/EWS/Exchange.asmx",
            "https://127.0.0.1.firma.example/",
            "",
        ] {
            assert!(nur_hier(u).is_err(), "{u}");
        }
    }
}
