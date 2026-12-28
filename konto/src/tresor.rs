//! Zugänge zu anderen Diensten. Sie liegen in der Anmeldeinformationsverwaltung von Windows,
//! verschlüsselt und nur für den, der angemeldet ist. In Dateien und Meldungen stehen sie nie.

use crate::{Erg, Fehler, netz::Geheim};
use deskpulse_kern::tf;
use windows::{
    Win32::{Foundation::ERROR_NOT_FOUND, Security::Credentials::*},
    core::{Error, PCWSTR, PWSTR},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Dienst {
    /// Ein Postfach, das nicht auf Exchange liegt.
    Mailserver,
    Zammad,
    Proxmox,
    /// Ein anderer PC.
    Fern,
    /// Ein weiteres Postfach auf Exchange, das einen eigenen Benutzer hat.
    Postfach,
}

impl Dienst {
    fn name(self) -> &'static str {
        match self {
            Self::Mailserver => "mailserver",
            Self::Zammad => "zammad",
            Self::Proxmox => "proxmox",
            Self::Fern => "fern",
            Self::Postfach => "postfach",
        }
    }
}

/// Ein Zugang. Je Dienst und Adresse gibt es einen.
#[derive(Clone)]
pub struct Zugang {
    pub dienst: Dienst,
    /// Wie eingegeben, zum Beispiel `https://tickets.firma.example`.
    pub adresse: String,
    /// Beim Mailserver der eigene Name dort, bei Proxmox der des Tokens, bei Zammad leer.
    pub name: String,
    pub geheim: Geheim,
}

const WURZEL: &str = "DeskPulse";

fn ziel(wurzel: &str, dienst: Dienst, adresse: &str) -> Vec<u16> {
    format!("{wurzel}/{}/{adresse}\0", dienst.name()).encode_utf16().collect()
}

fn fehler(e: Error) -> Fehler {
    Fehler::Netz(tf!("Windows speichert den Zugang nicht, Fehler {}.", e.code().0 as u32 & 0xFFFF))
}

/// Speichert den Zugang. Einen alten mit derselben Adresse ersetzt er.
pub fn sichern(z: &Zugang) -> Erg<()> {
    sichern_in(WURZEL, z)
}

pub fn loeschen(dienst: Dienst, adresse: &str) -> Erg<()> {
    loeschen_in(WURZEL, dienst, adresse)
}

/// Alle gespeicherten Zugänge zu diesem Dienst, nach Adresse.
pub fn alle(dienst: Dienst) -> Vec<Zugang> {
    alle_in(WURZEL, dienst)
}

fn sichern_in(wurzel: &str, z: &Zugang) -> Erg<()> {
    let mut ziel = ziel(wurzel, z.dienst, &z.adresse);
    let mut name: Vec<u16> = z.name.encode_utf16().chain([0]).collect();
    let daten = z.geheim.zeichen();
    let c = CREDENTIALW {
        Type: CRED_TYPE_GENERIC,
        TargetName: PWSTR(ziel.as_mut_ptr()),
        CredentialBlobSize: size_of_val(daten) as u32,
        CredentialBlob: daten.as_ptr().cast_mut().cast(),
        Persist: CRED_PERSIST_LOCAL_MACHINE,
        UserName: PWSTR(name.as_mut_ptr()),
        ..Default::default()
    };
    // SAFETY: Alle Zeiger leben bis nach dem Aufruf, Windows liest nur.
    unsafe { CredWriteW(&c, 0) }.map_err(fehler)
}

fn loeschen_in(wurzel: &str, dienst: Dienst, adresse: &str) -> Erg<()> {
    let ziel = ziel(wurzel, dienst, adresse);
    // SAFETY: Der Text endet mit 0.
    match unsafe { CredDeleteW(PCWSTR(ziel.as_ptr()), CRED_TYPE_GENERIC, None) } {
        Err(e) if e.code() == ERROR_NOT_FOUND.to_hresult() => Ok(()),
        r => r.map_err(fehler),
    }
}

fn alle_in(wurzel: &str, dienst: Dienst) -> Vec<Zugang> {
    let vorn = format!("{wurzel}/{}/", dienst.name());
    let filter: Vec<u16> = format!("{vorn}*\0").encode_utf16().collect();
    let (mut anzahl, mut liste) = (0, std::ptr::null_mut());
    // SAFETY: Windows schreibt Anzahl und Liste, die Liste gibt `CredFree` unten wieder frei.
    if unsafe { CredEnumerateW(PCWSTR(filter.as_ptr()), None, &mut anzahl, &mut liste) }.is_err() {
        return vec![];
    }
    let mut aus = vec![];
    for i in 0..anzahl as usize {
        // SAFETY: `i` liegt in der Liste. Texte enden mit 0, das Geheimnis hat die genannte Länge.
        unsafe {
            let c = &**liste.add(i);
            let ziel = c.TargetName.to_string().unwrap_or_default();
            let Some(adresse) = ziel.strip_prefix(&vorn) else { continue };
            let name = if c.UserName.is_null() { String::new() } else { c.UserName.to_string().unwrap_or_default() };
            let paare = std::slice::from_raw_parts(
                if c.CredentialBlob.is_null() { std::ptr::NonNull::dangling().as_ptr() } else { c.CredentialBlob },
                if c.CredentialBlob.is_null() { 0 } else { c.CredentialBlobSize as usize },
            );
            let geheim = Geheim::neu(paare.chunks_exact(2).map(|b| u16::from_ne_bytes([b[0], b[1]])).collect());
            aus.push(Zugang { dienst, adresse: adresse.into(), name, geheim });
        }
    }
    // SAFETY: Die Liste kam von `CredEnumerateW` und wird danach nicht mehr benutzt.
    unsafe { CredFree(liste.cast()) };
    aus.sort_by(|a, b| a.adresse.cmp(&b.adresse));
    aus
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hin_und_zurueck() {
        // Eigene Wurzel, damit kein echter Zugang berührt wird.
        let wurzel = format!("DeskPulse-Test-{}", std::process::id());
        let z = |adresse: &str, g: &str| Zugang {
            dienst: Dienst::Zammad,
            adresse: adresse.into(),
            name: "jana".into(),
            geheim: Geheim::neu(g.encode_utf16().collect()),
        };
        sichern_in(&wurzel, &z("https://b.example", "alt")).unwrap();
        sichern_in(&wurzel, &z("https://b.example", "nür-Test")).unwrap();
        sichern_in(&wurzel, &z("https://a.example", "x")).unwrap();
        let l = alle_in(&wurzel, Dienst::Zammad);
        let andere = alle_in(&wurzel, Dienst::Proxmox).len();
        for a in ["https://a.example", "https://b.example", "https://gibt-es-nicht.example"] {
            loeschen_in(&wurzel, Dienst::Zammad, a).unwrap();
        }
        assert_eq!(l.iter().map(|z| z.adresse.as_str()).collect::<Vec<_>>(), ["https://a.example", "https://b.example"]);
        assert_eq!((l[1].name.as_str(), String::from_utf16_lossy(l[1].geheim.zeichen())), ("jana", "nür-Test".into()));
        assert_eq!(andere, 0);
        assert!(alle_in(&wurzel, Dienst::Zammad).is_empty());
    }
}
