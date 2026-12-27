//! Fragt GitHub, ob es eine neuere Fassung gibt. Geladen oder gestartet wird nichts, die App zeigt nur einen Hinweis.

use crate::{
    Erg, Fehler,
    netz::{Adresse, Anmeldung, Frage, Leitung, WinHttp},
};
use deskpulse_kern::{t, tf};
use serde_json::Value;

/// Das Projekt. Knöpfe öffnen nur Seiten darunter, nie eine Adresse aus der Antwort.
pub const PROJEKT: &str = "https://github.com/TrolloPassi/deskpulse-windows";
const SERVER: &str = "https://api.github.com";
const PFAD: &str = "/repos/TrolloPassi/deskpulse-windows/releases/latest";

/// Drei Zahlen, vorne darf ein v stehen. Alles andere gilt nicht, denn es landet auf dem Schirm.
fn zahlen(text: &str) -> Option<[u16; 3]> {
    let teile: Vec<u16> = text.strip_prefix('v').unwrap_or(text).split('.').map(|t| t.parse().ok()).collect::<Option<_>>()?;
    teile.try_into().ok()
}

fn fragen(leitung: &mut dyn Leitung, hier: &str) -> Erg<Option<String>> {
    let a = leitung.senden(&Frage { pfad: PFAD, kopf: "Accept: application/vnd.github+json\r\n", ..Default::default() })?;
    match a.status {
        200 => {}
        // Noch nichts veröffentlicht.
        404 => return Ok(None),
        n => return Err(Fehler::Netz(tf!("GitHub antwortet mit {n}."; n))),
    }
    let v: Value = serde_json::from_str(&a.text).map_err(|_| Fehler::Netz(t!("Die Antwort von GitHub passt nicht.").into()))?;
    let (Some(da), Some(hier)) = (v["tag_name"].as_str().and_then(zahlen), zahlen(hier)) else { return Ok(None) };
    Ok((da > hier).then(|| format!("{}.{}.{}", da[0], da[1], da[2])))
}

/// Die neueste Fassung, wenn sie neuer ist als `hier`. Dauert, also nicht im Fenster aufrufen.
pub fn neuere(hier: &str) -> Erg<Option<String>> {
    fragen(&mut WinHttp::neu(&Adresse::lesen(SERVER)?, Anmeldung::Keine)?, hier)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::netz::probe::Band;

    fn antwort(status: u32, text: &str) -> Option<Option<String>> {
        let (mut band, gefragt) = Band::neu(&[(status, text)]);
        let r = fragen(&mut *band, "1.9.0").ok();
        assert_eq!(gefragt.borrow().as_slice(), [format!("{PFAD} ")]);
        r
    }

    #[test]
    fn nur_neuere_zaehlen() {
        let marke = |m: &str| antwort(200, &format!(r#"{{"tag_name":"{m}"}}"#)).unwrap();
        // Als Text wäre 1.10 kleiner als 1.9.
        assert_eq!(marke("v1.10.0").as_deref(), Some("1.10.0"));
        assert_eq!(marke("2.0.0").as_deref(), Some("2.0.0"));
        assert_eq!([marke("v1.9.0"), marke("v1.8.9")], [None, None]);
        assert_eq!(
            [marke("v2.0"), marke("v2.0.0-beta"), marke("v2.0.0.1"), marke("Bitte hier klicken")],
            [None, None, None, None]
        );
    }

    /// Fragt wirklich bei GitHub nach.
    #[test]
    #[ignore = "braucht das Netz"]
    fn wirklich_fragen() {
        println!("{:?}", neuere("0.0.1").unwrap());
    }

    #[test]
    fn ohne_antwort_kein_hinweis() {
        assert_eq!(antwort(404, "{}"), Some(None));
        assert_eq!(antwort(200, "{}"), Some(None));
        assert_eq!([antwort(403, "{}"), antwort(200, "<html>")], [None, None]);
    }
}
