//! Liest Dateien aus Royal TS: Ordner, Name, Adresse, Port und Benutzer. Passwörter bleiben, wo sie sind.
//!
//! Die Datei ist XML, neuere stecken in einem Zip. Alle Einträge liegen nebeneinander, `ParentID` nennt den Ordner.

use crate::{Erg, Fehler, xml::Knoten};
use deskpulse_kern::{
    fern::{Art, Rechner},
    t,
};
use std::collections::{HashMap, HashSet};

/// So groß wird keine Liste von Rechnern.
pub const GROSS: usize = 64 << 20;
/// Tiefer liegt kein Ordner. Zeigt einer im Kreis, hört die Suche hier auf.
const TIEF: usize = 32;

#[derive(Debug, Default, PartialEq)]
pub struct Fund {
    pub rechner: Vec<Rechner>,
    /// Verbindungen, die DeskPulse nicht öffnen kann, etwa VNC oder Webseiten.
    pub uebersprungen: usize,
}

pub fn lesen(datei: &[u8]) -> Erg<Fund> {
    let falsch =
        || Fehler::Antwort(t!("Das ist keine lesbare Datei aus Royal TS. Mit Passwort verschlüsselte gehen nicht.").into());
    let entpackt;
    let roh = if datei.starts_with(b"PK\x03\x04") {
        entpackt = auspacken(datei).ok_or_else(falsch)?;
        &entpackt[..]
    } else {
        datei
    };
    let text = match roh {
        [0xFF, 0xFE, rest @ ..] => {
            let zeichen: Vec<u16> = rest.chunks_exact(2).map(|z| u16::from_le_bytes([z[0], z[1]])).collect();
            String::from_utf16(&zeichen).map_err(|_| falsch())?
        }
        [0xEF, 0xBB, 0xBF, rest @ ..] => String::from_utf8(rest.to_vec()).map_err(|_| falsch())?,
        _ => String::from_utf8(roh.to_vec()).map_err(|_| falsch())?,
    };
    let baum = Knoten::lesen(&text).map_err(|_| falsch())?;
    let mut alle = vec![];
    sammeln(&baum, &mut alle);
    if alle.is_empty() { Err(falsch()) } else { Ok(ordnen(&alle)) }
}

/// Alles, was ein Eintrag sein kann, egal wie tief es steckt.
fn sammeln<'a>(k: &'a Knoten, alle: &mut Vec<Eintrag<'a>>) {
    for kind in &k.kinder {
        if kind.name.starts_with("Royal") && !kind.kinder.is_empty() {
            let felder = kind
                .kinder
                .iter()
                .filter(|f| f.kinder.is_empty())
                .map(|f| (f.name.to_ascii_lowercase(), f.text.trim()))
                .collect();
            alle.push(Eintrag { art: kind.name.to_ascii_lowercase(), felder });
        }
        sammeln(kind, alle);
    }
}

struct Eintrag<'a> {
    art: String,
    felder: HashMap<String, &'a str>,
}

impl Eintrag<'_> {
    /// Leer, wenn es fehlt.
    fn feld(&self, name: &str) -> &str {
        self.felder.get(name).copied().unwrap_or_default()
    }
}

fn ordnen(alle: &[Eintrag]) -> Fund {
    let nach_nummer: HashMap<&str, &Eintrag> = alle.iter().map(|e| (e.feld("id"), e)).filter(|(n, _)| !n.is_empty()).collect();
    // Vom Eintrag nach oben.
    let kette = |e: &Eintrag| -> Vec<&Eintrag> {
        let (mut l, mut n) = (vec![], e.feld("parentid"));
        while let Some(o) = nach_nummer.get(n).filter(|_| l.len() < TIEF) {
            l.push(*o);
            n = o.feld("parentid");
        }
        l
    };
    let mut fund = Fund::default();
    let mut da = HashSet::new();
    for e in alle.iter().filter(|e| e.art.ends_with("connection")) {
        let oben = kette(e);
        // Der Papierkorb liegt mit in der Datei.
        if oben.iter().any(|o| o.art == "royaltrash") {
            continue;
        }
        let telnet = e.feld("connectiontype").to_ascii_lowercase().contains("telnet");
        let (art, ueblich, port) = match &*e.art {
            "royalrdsconnection" => (Art::Rdp, "3389", e.feld("rdpport")),
            "royalsshconnection" if !telnet => (Art::Ssh, "22", e.feld("port")),
            _ => {
                fund.uebersprungen += 1;
                continue;
            }
        };
        let host = e.feld("uri").split([';', '\n']).next().unwrap_or_default().trim();
        let adresse = if port.is_empty() || port == ueblich || port == "0" || host.contains(':') {
            host.into()
        } else {
            format!("{host}:{port}")
        };
        let mut ordner: Vec<&str> =
            oben.iter().filter(|o| o.art == "royalfolder").map(|o| o.feld("name")).filter(|n| !n.is_empty()).collect();
        ordner.reverse();
        let r = Rechner {
            name: e.feld("name").into(),
            adresse,
            benutzer: benutzer(e, &oben, alle, &nach_nummer),
            art,
            gruppe: ordner.join(" / "),
            ..Default::default()
        };
        // Ein Name, den wir nicht annehmen, soll nicht den ganzen Rechner kosten.
        match r.clone().sauber().or_else(|_| Rechner { benutzer: String::new(), ..r }.sauber()) {
            Ok(r) => {
                if da.insert((r.name.clone(), r.adresse.clone(), r.benutzer.clone(), r.gruppe.clone())) {
                    fund.rechner.push(r);
                }
            }
            Err(_) => fund.uebersprungen += 1,
        }
    }
    fund
}

/// Der Benutzer steht am Eintrag, in einem eigenen Eintrag für Zugänge oder weiter oben am Ordner.
fn benutzer(e: &Eintrag, oben: &[&Eintrag], alle: &[Eintrag], nach_nummer: &HashMap<&str, &Eintrag>) -> String {
    let zugang = |z: &Eintrag| {
        let (name, domaene) = (z.feld("username"), z.feld("domain"));
        if domaene.is_empty() || name.is_empty() || name.contains(['\\', '@']) {
            name.into()
        } else {
            format!("{domaene}\\{name}")
        }
    };
    for x in std::iter::once(e).chain(oben.iter().copied()) {
        let von_oben = x.feld("credentialmode") == "1" || x.feld("credentialfromparent").eq_ignore_ascii_case("true");
        if von_oben {
            continue;
        }
        return match x.feld("credentialmode") {
            "3" => nach_nummer.get(x.feld("credentialid")).map(|z| zugang(z)).unwrap_or_default(),
            "4" => {
                let name = x.feld("credentialname");
                alle.iter().find(|z| z.art == "royalcredential" && z.feld("name") == name).map(zugang).unwrap_or_default()
            }
            _ => x.feld("credentialusername").into(),
        };
    }
    String::new()
}

/// Die größte Datei aus einem Zip. Royal TS legt genau eine hinein.
fn auspacken(zip: &[u8]) -> Option<Vec<u8>> {
    let zahl = |wo: usize, lang: usize| -> Option<usize> {
        Some(zip.get(wo..wo.checked_add(lang)?)?.iter().rev().fold(0, |n, b| n << 8 | usize::from(*b)))
    };
    // Das Verzeichnis steht am Ende, dahinter höchstens ein Kommentar.
    let ab = zip.len().saturating_sub(65_557);
    let ende = ab + zip[ab..].windows(4).rposition(|w| w == b"PK\x05\x06")?;
    let (anzahl, mut wo) = (zahl(ende + 10, 2)?, zahl(ende + 16, 4)?);
    let mut beste: Option<(usize, usize, usize, usize)> = None;
    for _ in 0..anzahl {
        if zip.get(wo..wo.checked_add(4)?)? != b"PK\x01\x02" {
            return None;
        }
        let (art, klein, gross, kopf) = (zahl(wo + 10, 2)?, zahl(wo + 20, 4)?, zahl(wo + 24, 4)?, zahl(wo + 42, 4)?);
        if beste.is_none_or(|b| gross > b.2) {
            beste = Some((art, klein, gross, kopf));
        }
        wo += 46 + zahl(wo + 28, 2)? + zahl(wo + 30, 2)? + zahl(wo + 32, 2)?;
    }
    let (art, klein, gross, kopf) = beste.filter(|b| b.2 <= GROSS)?;
    let daten = kopf.checked_add(30)? + zahl(kopf.checked_add(26)?, 2)? + zahl(kopf.checked_add(28)?, 2)?;
    let daten = zip.get(daten..daten.checked_add(klein)?)?;
    match art {
        0 => Some(daten.to_vec()),
        8 => miniz_oxide::inflate::decompress_to_vec_with_limit(daten, gross).ok(),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DATEI: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<RTSZDocument>
  <RoyalDocument><ID>d</ID><Name>Firma</Name></RoyalDocument>
  <RoyalTrash><ID>t</ID><Name>Trash</Name><ParentID>d</ParentID></RoyalTrash>
  <RoyalFolder><ID>f1</ID><Name>Büro</Name><ParentID>d</ParentID><CredentialMode>4</CredentialMode><CredentialName>Admin</CredentialName></RoyalFolder>
  <RoyalFolder><ID>f2</ID><Name>Keller</Name><ParentID>f1</ParentID><CredentialMode>1</CredentialMode></RoyalFolder>
  <RoyalCredential><ID>c1</ID><Name>Admin</Name><ParentID>d</ParentID><UserName>jana</UserName><Domain>NORDWIND</Domain><Password>geheim==</Password></RoyalCredential>
  <RoyalRDSConnection><ID>1</ID><Name>Empfang &amp; Tür</Name><ParentID>f2</ParentID><URI>empfang.nordwind.example</URI><RDPPort>3389</RDPPort><CredentialFromParent>True</CredentialFromParent></RoyalRDSConnection>
  <RoyalRDSConnection><ID>2</ID><Name>Lager</Name><ParentID>d</ParentID><URI>lager.nordwind.example</URI><RDPPort>3390</RDPPort><CredentialMode>2</CredentialMode><CredentialUsername>tom@nordwind.example</CredentialUsername></RoyalRDSConnection>
  <RoyalSSHConnection><ID>3</ID><Name>Wiki</Name><ParentID>f1</ParentID><URI>wiki.nordwind.example</URI><Port>2222</Port><ConnectionType>ssh;SSH</ConnectionType><CredentialMode>3</CredentialMode><CredentialId>c1</CredentialId></RoyalSSHConnection>
  <RoyalSSHConnection><ID>4</ID><Name>Alt</Name><ParentID>f1</ParentID><URI>alt.nordwind.example</URI><ConnectionType>telnet;Telnet</ConnectionType></RoyalSSHConnection>
  <RoyalVNCConnection><ID>5</ID><Name>Bild</Name><ParentID>f1</ParentID><URI>x.example</URI></RoyalVNCConnection>
  <RoyalRDSConnection><ID>6</ID><Name>Weg</Name><ParentID>t</ParentID><URI>weg.example</URI></RoyalRDSConnection>
  <RoyalRDSConnection><ID>7</ID><Name>Böse</Name><ParentID>d</ParentID><URI>-oProxyCommand=calc</URI></RoyalRDSConnection>
  <RoyalRDSConnection><ID>8</ID><Name>Leerzeichen</Name><ParentID>d</ParentID><URI>pc8.example</URI><CredentialUsername>Jana Muster</CredentialUsername></RoyalRDSConnection>
</RTSZDocument>"#;

    fn pruefen(f: &Fund) {
        let l: Vec<_> = f.rechner.iter().map(|r| (&*r.name, &*r.adresse, &*r.benutzer, &*r.gruppe, r.art)).collect();
        assert_eq!(
            l,
            [
                ("Empfang & Tür", "empfang.nordwind.example", "NORDWIND\\jana", "Büro / Keller", Art::Rdp),
                ("Lager", "lager.nordwind.example:3390", "tom@nordwind.example", "", Art::Rdp),
                ("Wiki", "wiki.nordwind.example:2222", "NORDWIND\\jana", "Büro", Art::Ssh),
                ("Leerzeichen", "pc8.example", "", "", Art::Rdp),
            ]
        );
        assert_eq!(f.uebersprungen, 3);
    }

    fn zip(inhalt: &[u8], art: u16, gross: u32) -> Vec<u8> {
        let kopf = |lang: usize| {
            [&art.to_le_bytes()[..], &[0; 8], &(inhalt.len() as u32).to_le_bytes(), &gross.to_le_bytes(), &[1, 0], &vec![0; lang]]
                .concat()
        };
        let vorn = [b"PK\x03\x04", &[0; 4][..], &kopf(2), b"a", inhalt].concat();
        let liste = [b"PK\x01\x02", &[0; 6][..], &kopf(16), b"a"].concat();
        let ende = [
            b"PK\x05\x06",
            &[0; 6][..],
            &[1, 0],
            &(liste.len() as u32).to_le_bytes(),
            &(vorn.len() as u32).to_le_bytes(),
            &[0, 0],
        ]
        .concat();
        [vorn, liste, ende].concat()
    }

    #[test]
    fn liest_ordner_namen_und_benutzer() {
        pruefen(&lesen(DATEI.as_bytes()).unwrap());
        pruefen(&lesen(&[b"\xEF\xBB\xBF", DATEI.as_bytes()].concat()).unwrap());
        let breit: Vec<u8> = [0xFEFF].into_iter().chain(DATEI.encode_utf16()).flat_map(u16::to_le_bytes).collect();
        pruefen(&lesen(&breit).unwrap());
    }

    #[test]
    fn liest_auch_im_zip() {
        let gross = DATEI.len() as u32;
        pruefen(&lesen(&zip(DATEI.as_bytes(), 0, gross)).unwrap());
        let klein = miniz_oxide::deflate::compress_to_vec(DATEI.as_bytes(), 6);
        pruefen(&lesen(&zip(&klein, 8, gross)).unwrap());
        // Mehr, als im Verzeichnis steht, packt niemand aus.
        assert!(lesen(&zip(&klein, 8, 100)).is_err());
        // An jeder Stelle abgeschnitten: ein Fehler, kein Absturz. Die letzten zwei Bytes sind nur die Länge eines Kommentars.
        let ganz = zip(&klein, 8, gross);
        for n in 0..ganz.len() - 2 {
            assert!(lesen(&ganz[..n]).is_err());
        }
    }

    #[test]
    fn nimmt_nichts_anderes() {
        for t in ["", "verschlüsselt", "<a/>", "<RTSZDocument></RTSZDocument>", "PK\x03\x04"] {
            assert!(lesen(t.as_bytes()).is_err(), "{t}");
        }
        // Zwei Ordner, die sich gegenseitig enthalten.
        let kreis = "<R><RoyalFolder><ID>a</ID><Name>A</Name><ParentID>b</ParentID></RoyalFolder>\
            <RoyalFolder><ID>b</ID><Name>B</Name><ParentID>a</ParentID></RoyalFolder>\
            <RoyalRDSConnection><ID>1</ID><Name>x</Name><URI>x.example</URI><ParentID>a</ParentID><CredentialMode>1</CredentialMode></RoyalRDSConnection></R>";
        assert_eq!(lesen(kreis.as_bytes()).unwrap().rechner.len(), 1);
    }
}
