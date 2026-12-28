//! Schickt eine Fehlermeldung an den kleinen Dienst in `dienst/feedback`. Der legt sie in ein privates Repo.
//! Nur auf Knopfdruck, und nur der Text, den die App vorher zeigen kann.

use crate::{
    Erg, Fehler,
    netz::{Adresse, Anmeldung, Frage, Leitung, WinHttp},
};
use deskpulse_kern::{t, tf};
use serde_json::{Value, json};

/// Der Dienst. Leer fehlt in der App der Knopf.
pub const DIENST: &str = "https://deskpulse-feedback.pascal-strh.workers.dev";
/// So viel nimmt der Dienst an.
const HOECHSTENS: usize = 60_000;

fn schicken(leitung: &mut dyn Leitung, fassung: &str, text: &str) -> Erg<u64> {
    // Vorn steht, was jemand schrieb. Gekürzt wird hinten, am Protokoll.
    let mut platz = HOECHSTENS;
    let text: String = text
        .chars()
        .take_while(|c| {
            platz = platz.saturating_sub(c.len_utf16());
            platz > 0
        })
        .collect();
    let inhalt = json!({ "fassung": fassung, "text": text }).to_string();
    let a = leitung.senden(&Frage { pfad: "/meldung", inhalt: Some(("application/json", &inhalt)), ..Default::default() })?;
    match a.status {
        201 => {}
        429 => return Err(Fehler::Netz(t!("Gerade kommen zu viele Meldungen. Versuch es in einer Minute noch einmal.").into())),
        n => return Err(Fehler::Netz(tf!("Die Meldung kam nicht an ({n}). Schick sie als Mail oder kopiere sie."; n))),
    }
    let v: Value = serde_json::from_str(&a.text).unwrap_or_default();
    v["nummer"].as_u64().ok_or_else(|| Fehler::Netz(t!("Ob die Meldung ankam, ist unklar.").into()))
}

/// Die Nummer, unter der sie jetzt liegt. Dauert, also nicht im Fenster aufrufen.
pub fn senden(fassung: &str, text: &str) -> Erg<u64> {
    schicken(&mut WinHttp::neu(&Adresse::lesen(DIENST)?, Anmeldung::Keine)?, fassung, text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::netz::probe::Band;

    /// Legt wirklich eine Meldung ins private Repo.
    #[test]
    #[ignore = "braucht das Netz und hinterlässt eine Meldung"]
    fn wirklich_senden() {
        println!("Nummer {}", senden("0.0.1", "Was ging schief?\nProbe aus dem Test, kann weg").unwrap());
    }

    #[test]
    fn nur_eine_nummer_zaehlt() {
        let ruf = |status, antwort: &str, text: &str| {
            let (mut band, gefragt) = Band::neu(&[(status, antwort)]);
            let r = schicken(&mut *band, "1.3.0", text).ok();
            (r, gefragt.borrow()[0].clone())
        };
        let (r, hinaus) = ruf(201, r#"{"nummer":7}"#, "Es \"hakt\"");
        assert_eq!(r, Some(7));
        assert_eq!(hinaus, r#"/meldung {"fassung":"1.3.0","text":"Es \"hakt\""}"#);
        for (status, antwort) in [(201, "<html>"), (201, "{}"), (200, r#"{"nummer":7}"#), (429, "{}"), (502, "{}")] {
            assert_eq!(ruf(status, antwort, "x").0, None, "{status}");
        }
        // Der Dienst zählt wie JavaScript, ein Smiley sind dort zwei Zeichen.
        let (_, hinaus) = ruf(201, "{}", &"😀".repeat(HOECHSTENS));
        assert!((HOECHSTENS - 4..=HOECHSTENS).contains(&(hinaus.matches('😀').count() * 2)));
    }
}
