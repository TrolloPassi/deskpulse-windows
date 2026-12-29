//! Die Anmeldung bei der Domino REST API: Name und Passwort gegen einen Ausweis, der ein paar Stunden gilt und nur im
//! Speicher liegt. Ein Passwort, das der Server einmal ablehnte, geht nie ein zweites Mal hinaus, sonst sperrt er das Konto.

use super::{api_aus, gesperrt, text, umgeleitet};
use crate::{
    Erg, Fehler, lager,
    netz::{Adresse, Anmeldung, Antwort, Frage, Geheim, Leitung, WinHttp},
};
use deskpulse_kern::{t, tf};
use serde_json::{Value, json};
use std::{
    hash::{BuildHasher, DefaultHasher, Hash, Hasher, RandomState},
    path::PathBuf,
    sync::{Arc, Mutex, OnceLock, PoisonError},
    time::{Duration, Instant},
};

/// Länger gilt ein Ausweis hier nicht, egal was der Server verspricht. Beobachtet: Ältere nahm er manchmal nicht mehr.
const LAENGSTENS: u64 = 2 * 3600;

/// Abdrücke abgelehnter Passwörter, mit eigenem Salz. Das Passwort lässt sich daraus nicht lesen.
#[derive(Default, serde::Serialize, serde::Deserialize)]
struct Nein {
    salz: [u64; 2],
    weg: Vec<u64>,
}

/// Immer nur eine Anmeldung zugleich, auch von Leitungen, die nichts voneinander wissen. Sonst ginge ein falsches Passwort
/// mehrmals hinaus, bevor die erste Absage da ist.
static EINER: Mutex<()> = Mutex::new(());
static NEIN: Mutex<Option<Nein>> = Mutex::new(None);
static DATEI: OnceLock<PathBuf> = OnceLock::new();

/// Hier merkt sich die App abgelehnte Passwörter über den Neustart hinaus.
pub fn merken_in(datei: PathBuf) {
    let _ = DATEI.set(datei);
}

pub(super) struct Schluessel {
    pub ziel: Adresse,
    pub name: String,
    geheim: Geheim,
    /// Worauf der Ausweis gilt: die Mails oder das Adressbuch.
    recht: String,
    /// Zeigt mit einer frischen Anmeldung, dass das Passwort noch stimmt, bevor es für etwas anderes hinausgeht.
    vorher: Option<Arc<Schluessel>>,
    /// Bis wann er gilt und seit wann.
    da: Mutex<Option<(Geheim, Instant, Instant)>>,
}

const MAIL: &str = "MAIL";
/// So lange zählt eine Anmeldung als Beweis, dass das Passwort stimmt.
const EBEN: Duration = Duration::from_secs(60);

impl Schluessel {
    pub fn neu(ziel: Adresse, name: &str, geheim: &Geheim) -> Self {
        Self { ziel, name: name.into(), geheim: geheim.clone(), recht: MAIL.into(), vorher: None, da: Mutex::new(None) }
    }

    /// Dieselbe Person mit dem Recht auf das Adressbuch. Sagt der Server dazu nein, gilt das nur hierfür.
    pub fn fuers_adressbuch(mails: &Arc<Self>, recht: &str) -> Self {
        let s = Self::neu(mails.ziel.clone(), &mails.name, &mails.geheim);
        Self { recht: recht.into(), vorher: Some(mails.clone()), ..s }
    }

    /// Meldet sich neu an, wenn die letzte Anmeldung schon etwas her ist.
    fn bestaetigen(&self) -> Erg<()> {
        let alt = {
            let da = self.da.lock().unwrap_or_else(PoisonError::into_inner);
            da.as_ref().filter(|(_, _, seit)| seit.elapsed() > EBEN).map(|(a, ..)| a.clone())
        };
        self.ausweis(alt.as_ref()).map(|_| ())
    }

    pub fn gleich(&self, a: &Self) -> bool {
        self.ziel == a.ziel && self.name == a.name && self.geheim.zeichen() == a.geheim.zeichen()
    }

    fn mit_nein<T>(&self, was: impl FnOnce(&mut Nein, u64) -> T) -> T {
        let mut n = NEIN.lock().unwrap_or_else(PoisonError::into_inner);
        let n = n.get_or_insert_with(|| {
            let zufall = || RandomState::new().hash_one(Instant::now());
            DATEI
                .get()
                .and_then(|d| lager::geheim_lesen(d).ok())
                .unwrap_or_else(|| Nein { salz: [zufall(), zufall()], weg: vec![] })
        });
        let mut h = DefaultHasher::new();
        (n.salz, &self.ziel.host, self.ziel.port, self.name.to_lowercase(), self.geheim.zeichen()).hash(&mut h);
        if self.recht != MAIL {
            self.recht.hash(&mut h);
        }
        was(n, h.finish())
    }

    /// Jemand gibt ein abgelehntes Passwort selbst noch einmal ein, vielleicht war nur das Konto gesperrt. Beim ersten Mal
    /// fragt die App nach, beim zweiten darf es wieder hinaus. Von allein tut sie das nie.
    pub fn von_hand(&self) -> Erg<()> {
        static GEFRAGT: Mutex<Vec<u64>> = Mutex::new(vec![]);
        if !self.abgelehnt() {
            return Ok(());
        }
        let mut gefragt = GEFRAGT.lock().unwrap_or_else(PoisonError::into_inner);
        let ich = self.mit_nein(|_, ich| ich);
        if !gefragt.contains(&ich) {
            gefragt.push(ich);
            return Err(Fehler::Fehlt(super::schon_abgelehnt().into()));
        }
        gefragt.retain(|g| *g != ich);
        self.mit_nein(|n, ich| {
            n.weg.retain(|w| *w != ich);
            if let Some(d) = DATEI.get() {
                let _ = lager::geheim_sichern(d, n);
            }
        });
        Ok(())
    }

    pub fn abgelehnt(&self) -> bool {
        self.mit_nein(|n, ich| n.weg.contains(&ich))
    }

    fn ablehnen(&self) {
        self.mit_nein(|n, ich| {
            n.weg.push(ich);
            if let Some(d) = DATEI.get() {
                // Klappt das nicht, gilt es wenigstens bis zum Beenden.
                let _ = lager::geheim_sichern(d, n);
            }
        });
    }

    /// Der Ausweis, der gerade gilt. `alt`: Diesen nahm der Server eben nicht mehr.
    pub fn ausweis(&self, alt: Option<&Geheim>) -> Erg<Geheim> {
        let mut da = self.da.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((a, bis, _)) = &*da
            && Instant::now() < *bis
            && alt.is_none_or(|x| x.zeichen() != a.zeichen())
        {
            return Ok(a.clone());
        }
        *da = None;
        if let Some(v) = self.vorher.as_ref().filter(|_| !self.abgelehnt()) {
            v.bestaetigen()?;
        }
        let _einer = EINER.lock().unwrap_or_else(PoisonError::into_inner);
        if self.abgelehnt() {
            return Err(Fehler::Anmeldung);
        }
        let mut r = anmelden(&mut WinHttp::neu(&self.ziel, Anmeldung::Keine)?, &self.name, &self.geheim, &self.recht);
        // Das Passwort stimmte eben noch. Jede Absage heißt hier: Dieses Recht gibt es nicht.
        if self.vorher.is_some() && matches!(r, Err(Fehler::Fehlt(_) | Fehler::Abgelehnt(..))) {
            r = Err(Fehler::Anmeldung);
        }
        if r == Err(Fehler::Anmeldung) {
            self.ablehnen();
        }
        let (ausweis, gilt) = r?;
        let ausweis = Geheim::neu(ausweis.encode_utf16().collect());
        *da = Some((ausweis.clone(), Instant::now() + gilt, Instant::now()));
        Ok(ausweis)
    }
}

/// Einmal anmelden. Verlangt nur dieses eine Recht, nicht das auf jede Datenbank.
pub(super) fn anmelden(l: &mut dyn Leitung, name: &str, geheim: &Geheim, recht: &str) -> Erg<(String, Duration)> {
    let was = super::ascii(&json!({"username": name, "password": geheim.als_text(), "scope": recht}));
    let a = l.senden(&Frage { pfad: "/api/v1/auth", inhalt: Some(("application/json", &was)), ..Frage::default() })?;
    let v: Option<Value> = serde_json::from_str(&a.text).ok();
    match (a.status, v) {
        (200..=299, Some(v)) if !text(&v, "bearer").is_empty() => {
            let gilt = v["expSeconds"].as_u64().unwrap_or(LAENGSTENS).min(LAENGSTENS);
            Ok((text(&v, "bearer").into(), Duration::from_secs(gilt * 9 / 10)))
        }
        (300..=399, _) => Err(umgeleitet(&a.ziel)),
        (401, _) => Err(Fehler::Anmeldung),
        (403, _) => Err(gesperrt()),
        (status @ (429 | 500..), _) => Err(Fehler::Netz(tf!("Der Server ist gerade nicht erreichbar ({status})."; status))),
        (400, Some(v)) => Err(Fehler::Abgelehnt("400".into(), text(&v, "message").chars().take(300).collect())),
        _ => Err(api_aus()),
    }
}

/// Zeigt bei jeder Frage den Ausweis vor.
pub(super) struct MitAusweis {
    pub schluessel: Arc<Schluessel>,
    da: Option<(Geheim, WinHttp)>,
}

impl MitAusweis {
    pub fn neu(schluessel: Arc<Schluessel>) -> Self {
        Self { schluessel, da: None }
    }

    fn los<T>(&mut self, mut was: impl FnMut(&mut WinHttp) -> Erg<T>) -> Erg<T> {
        let mut alt: Option<Geheim> = None;
        loop {
            let a = self.schluessel.ausweis(alt.as_ref())?;
            if self.da.as_ref().is_none_or(|(da, _)| da.zeichen() != a.zeichen()) {
                self.da = Some((a.clone(), WinHttp::neu(&self.schluessel.ziel, Anmeldung::Kopf(a.mit("Bearer ")))?));
            }
            let Some((_, w)) = &mut self.da else { return Err(Fehler::Anmeldung) };
            match was(w) {
                // Bei 401 hat der Server nichts getan, ein zweiter Versuch ist also auch beim Senden ungefährlich.
                Err(Fehler::Anmeldung) if alt.is_none() => alt = Some(a),
                // Name und Passwort stimmen ja, sonst gäbe es keinen neuen Ausweis.
                Err(Fehler::Anmeldung) => {
                    return Err(Fehler::Antwort(t!("der Server nimmt seine eigene Anmeldung nicht an").into()));
                }
                r => return r,
            }
        }
    }
}

impl Leitung for MitAusweis {
    fn senden(&mut self, frage: &Frage) -> Erg<Antwort> {
        self.los(|w| w.senden(frage))
    }

    fn laden(&mut self, frage: &Frage) -> Erg<(u32, Vec<u8>)> {
        self.los(|w| w.laden(frage))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Auch nach einem Neustart geht ein abgelehntes Passwort nicht noch einmal hinaus, ein neues schon.
    #[test]
    fn abgelehnt_bleibt_abgelehnt() {
        let datei = std::env::temp_dir().join(format!("deskpulse-domino-{}", std::process::id()));
        merken_in(datei.clone());
        let mit = |name: &str, wort: &str| {
            let ziel = Adresse::lesen("https://mail.firma.example").unwrap();
            Schluessel::neu(ziel, name, &Geheim::neu(wort.encode_utf16().collect()))
        };
        mit("jana@firma.example", "alt-und-falsch").ablehnen();
        *NEIN.lock().unwrap() = None;
        assert!(mit("Jana@firma.example", "alt-und-falsch").abgelehnt());
        assert_eq!(mit("jana@firma.example", "alt-und-falsch").ausweis(None).map(|_| ()), Err(Fehler::Anmeldung));
        assert!(!mit("jana@firma.example", "neu").abgelehnt() && !mit("tom@firma.example", "alt-und-falsch").abgelehnt());
        // Nur wer es selbst zweimal will, schickt es noch einmal. Ein neues Nein gilt danach wieder.
        let jana = || mit("jana@firma.example", "alt-und-falsch");
        assert!(matches!(jana().von_hand(), Err(Fehler::Fehlt(_))) && jana().abgelehnt());
        assert!(jana().von_hand().is_ok() && !jana().abgelehnt());
        jana().ablehnen();
        assert!(jana().von_hand().is_err() && jana().abgelehnt());
        assert!(mit("tom@firma.example", "neu").von_hand().is_ok());
        let roh = std::fs::read(&datei).unwrap();
        assert!(!String::from_utf8_lossy(&roh).contains("falsch"));
        let _ = std::fs::remove_file(datei);
    }
}
