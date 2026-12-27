//! Mails, an denen gerade jemand schreibt, verschlüsselt auf der Platte. Nach einem Absturz oder Stromausfall
//! gehen sie wieder auf. Ist die Mail beim Server, ist auch die Datei weg.

use deskpulse_kern::mail::Entwurf;
use deskpulse_konto::lager;
use serde::{Deserialize, Serialize};
use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Angefangen {
    pub entwurf: Entwurf,
    /// Das Postfach, von dem aus sie gehen soll. Die Nummer im Entwurf gilt nur bis zum Beenden.
    pub von: Option<String>,
    /// Die Mail, auf die geantwortet wird. Auch deren Nummer gilt nur bis dahin.
    pub auf: Option<String>,
}

pub struct Sicherung {
    datei: PathBuf,
    zuletzt: Vec<Angefangen>,
    /// Zählt mit, damit ein langsames Schreiben nichts Neueres ersetzt.
    stand: Arc<Mutex<u64>>,
}

impl Sicherung {
    /// Dazu, was beim letzten Mal liegen blieb.
    pub fn oeffnen(datei: PathBuf) -> (Self, Vec<Angefangen>) {
        let da: Vec<Angefangen> = lager::geheim_lesen(&datei).unwrap_or_default();
        (Self { datei, zuletzt: da.clone(), stand: Default::default() }, da)
    }

    /// Zurück kommt, was im Hintergrund zu tun ist. Wegräumen geschieht gleich, sonst ginge die App vorher zu.
    pub fn merken(&mut self, jetzt: Vec<Angefangen>) -> Option<impl FnOnce() + Send + 'static> {
        if jetzt == self.zuletzt {
            return None;
        }
        let mut stand = self.stand.lock().unwrap_or_else(|e| e.into_inner());
        *stand += 1;
        if jetzt.is_empty() {
            let _ = std::fs::remove_file(&self.datei);
        }
        let nummer = *stand;
        drop(stand);
        self.zuletzt = jetzt.clone();
        if jetzt.is_empty() {
            return None;
        }
        let (datei, stand) = (self.datei.clone(), self.stand.clone());
        Some(move || {
            let stand = stand.lock().unwrap_or_else(|e| e.into_inner());
            if *stand == nummer && lager::geheim_sichern(&datei, &jetzt).is_err() {
                crate::protokoll::notiz("Mails", "Angefangenes ließ sich nicht sichern");
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{Angefangen, Sicherung};
    use deskpulse_kern::mail::Entwurf;

    #[test]
    fn nach_einem_absturz_ist_alles_da() {
        let ordner = std::env::temp_dir().join(format!("deskpulse-angefangen-{}", std::process::id()));
        let datei = ordner.join("angefangen");
        let mail = |text: &str| Angefangen {
            entwurf: Entwurf { an: "jana@firma.example".into(), text: text.into(), ..Entwurf::default() },
            von: Some("pascal@firma.example".into()),
            auf: None,
        };
        let (mut s, da) = Sicherung::oeffnen(datei.clone());
        assert!(da.is_empty() && s.merken(vec![]).is_none());
        let langsam = s.merken(vec![mail("Hallo")]).unwrap();
        s.merken(vec![mail("Hallo Jana")]).unwrap()();
        // Das ältere Schreiben kommt zu spät und ersetzt nichts.
        langsam();
        assert!(s.merken(vec![mail("Hallo Jana")]).is_none(), "unverändert schreibt es nichts");
        let roh = std::fs::read(&datei).unwrap();
        assert!(!roh.windows(4).any(|w| w == b"Jana"), "liegt offen da");
        let (mut s, da) = Sicherung::oeffnen(datei.clone());
        assert_eq!(da, [mail("Hallo Jana")]);
        // Abgeschickt: Auch ein Schreiben, das noch läuft, legt sie nicht wieder hin.
        let langsam = s.merken(vec![mail("Hallo Jana, bis gleich")]).unwrap();
        assert!(s.merken(vec![]).is_none());
        langsam();
        assert!(!datei.exists());
        let _ = std::fs::write(&datei, "kaputt");
        assert!(Sicherung::oeffnen(datei).1.is_empty());
        std::fs::remove_dir_all(ordner).unwrap();
    }
}
