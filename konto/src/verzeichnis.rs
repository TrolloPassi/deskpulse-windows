//! Das Adressbuch der Firma, direkt aus der Windows-Domäne. Dort stehen auch die Räume
//! und welcher Server die Mails hat. Fragt mit der Windows-Anmeldung und liest nur.

use crate::{Erg, Fehler, Person, Raum};
use deskpulse_kern::{t, tf};
use std::ptr::{null, null_mut};
use windows::{
    Win32::{
        NetworkManagement::NetManagement::NetApiBufferFree,
        Networking::{ActiveDirectory::DsGetSiteNameW, Ldap::*},
        Security::Authentication::Identity::{GetUserNameExW, NameFullyQualifiedDN},
    },
    core::{HSTRING, PCWSTR, PWSTR},
};

/// Fehlt in den Windows-Bindungen: `LDAP_AUTH_OTHERKIND | 0x0400` aus winldap.h.
const LDAP_AUTH_NEGOTIATE: u32 = 0x0486;

pub struct Verzeichnis {
    ld: *mut LDAP,
    wurzel: String,
    einstellungen: String,
    mehrere: bool,
}

// SAFETY: Die Verbindung gehört nur diesem Wert, benutzt wird sie immer nur von einem Thread.
unsafe impl Send for Verzeichnis {}

#[derive(Clone, Debug)]
pub struct Ich {
    pub name: String,
    pub adresse: String,
}

fn wahl(ld: *mut LDAP, was: u32, wert: u32) -> bool {
    // SAFETY: Alle hier benutzten Einstellungen lesen eine Zahl.
    unsafe { ldap_set_optionW(ld, was as i32, (&raw const wert).cast()) == LDAP_SUCCESS.0 as u32 }
}

/// Text in einem Filter. Sonst könnte eine Eingabe den Filter umbauen.
fn filtertext(s: &str) -> String {
    s.chars().fold(String::new(), |mut o, c| {
        if matches!(c, '*' | '(' | ')' | '\\' | '\0') {
            o.push_str(&format!("\\{:02x}", c as u32))
        } else {
            o.push(c)
        }
        o
    })
}

/// Was im Adressbuch von Outlook steht, also ohne ausgeblendete Konten.
const SICHTBAR: &str = "(mail=*)(showInAddressBook=*)(!(msExchHideFromAddressLists=TRUE))";
const RAUM: &str = "(msExchResourceMetaData=ResourceType:Room)";

/// Wie Outlook: Namen, Adresse und Büro, jeweils der Anfang. Dafür hat die Domäne ein Register. Die andere Suche liest
/// jeden Eintrag, das merkt sie bei vielen Tausend Leuten.
fn schneller_filter(text: &str) -> String {
    let worte: String = text.split_whitespace().map(|w| format!("(anr={})", filtertext(w))).collect();
    format!("(&(objectCategory=person){SICHTBAR}(!{RAUM}){worte})")
}

/// Alle Wörter müssen vorkommen, in Name, Adresse, Abteilung oder Büro.
fn personenfilter(text: &str) -> String {
    let worte: String = text
        .split_whitespace()
        .map(|w| {
            let w = filtertext(w);
            format!("(|(displayName=*{w}*)(mail={w}*)(sn={w}*)(department={w}*)(physicalDeliveryOfficeName={w}*))")
        })
        .collect();
    format!("(&(objectCategory=person){SICHTBAR}(!{RAUM}){worte})")
}

/// Wie der Standort dieses PCs in der Domäne heißt. Leer, wenn er keinen hat.
fn standort() -> String {
    let mut name = PWSTR::null();
    // SAFETY: Windows legt den Text an. Er endet mit 0, wird kopiert und danach genau einmal freigegeben.
    unsafe {
        if DsGetSiteNameW(PCWSTR::null(), &mut name) != 0 || name.is_null() {
            return String::new();
        }
        let s = name.to_string().unwrap_or_default();
        NetApiBufferFree(Some(name.0.cast_const().cast()));
        s
    }
}

/// Je Eintrag Adressen und Stichwörter. Zuerst die Server vom eigenen Standort, dann die ohne, dann die von anderswo.
/// Sonst fragte ein PC in München womöglich einen Server in Übersee.
fn nach_standort(mut da: Vec<Vec<Vec<String>>>, hier: &str) -> Vec<String> {
    da.sort_by_cached_key(|e| {
        let orte: Vec<&str> = e
            .get(1)
            .into_iter()
            .flatten()
            .filter_map(|w| w.split_once('=').filter(|(k, _)| k.eq_ignore_ascii_case("Site")).map(|(_, o)| o))
            .collect();
        match orte.iter().any(|o| !hier.is_empty() && o.eq_ignore_ascii_case(hier)) {
            true => 0,
            false if orte.is_empty() => 1,
            false => 2,
        }
    });
    let mut aus: Vec<String> = Vec::new();
    for url in da.into_iter().filter_map(|e| e.into_iter().next()).flatten() {
        if !aus.contains(&url) {
            aus.push(url);
        }
    }
    aus
}

impl Verzeichnis {
    pub fn oeffnen() -> Erg<Self> {
        let keins = || Fehler::Fehlt(t!("Dieser PC erreicht keine Firmen-Domäne.").into());
        // SAFETY: Ohne Namen sucht Windows selbst einen Server der Domäne.
        let ld = unsafe { ldap_initW(PCWSTR::null(), 389) };
        if ld.is_null() {
            return Err(keins());
        }
        let mut v = Self { ld, wurzel: String::new(), einstellungen: String::new(), mehrere: false };
        // Unterschrieben und verschlüsselt, damit unterwegs niemand einen falschen Server unterschiebt.
        if !(wahl(ld, LDAP_OPT_PROTOCOL_VERSION, 3)
            && wahl(ld, LDAP_OPT_REFERRALS, 0)
            && wahl(ld, LDAP_OPT_SIGN, 1)
            && wahl(ld, LDAP_OPT_ENCRYPT, 1))
        {
            return Err(Fehler::Unsicher(t!("Die Domäne lässt sich nicht verschlüsselt fragen.").into()));
        }
        let mut frist = LDAP_TIMEVAL { tv_sec: 5, tv_usec: 0 };
        // SAFETY: `ld` ist gültig. Ohne Namen meldet sich der angemeldete Windows-Nutzer an.
        let r = unsafe {
            match ldap_connect(ld, &mut frist) {
                0 => ldap_bind_sW(ld, PCWSTR::null(), PCWSTR::null(), LDAP_AUTH_NEGOTIATE),
                r => r,
            }
        };
        if r != 0 {
            return Err(keins());
        }
        let w = v.suchen("", false, "(objectClass=*)", &["defaultNamingContext", "configurationNamingContext"], 1)?;
        let mut w = w.into_iter().next().ok_or_else(keins)?.into_iter().map(|w| w.into_iter().next().unwrap_or_default());
        (v.wurzel, v.einstellungen) = (w.next().unwrap_or_default(), w.next().unwrap_or_default());
        // Flag 2 haben nur Domänen, keine anderen Teile des Verzeichnisses.
        let domaenen = "(&(objectClass=crossRef)(systemFlags:1.2.840.113556.1.4.803:=2))";
        v.mehrere = v.suchen(&v.einstellungen, true, domaenen, &["nCName"], 5).is_ok_and(|d| d.len() > 1);
        Ok(v)
    }

    /// Ob die Firma noch andere Domänen hat. Deren Leute und Räume stehen hier nicht.
    pub(crate) fn mehrere(&self) -> bool {
        self.mehrere
    }

    /// Wie die Domäne heißt.
    pub(crate) fn firma(&self) -> &str {
        &self.wurzel
    }

    /// Je Treffer die Werte aller gefragten Felder.
    fn suchen(&self, basis: &str, tief: bool, filter: &str, felder: &[&str], hoechstens: u32) -> Erg<Vec<Vec<Vec<String>>>> {
        let (basis, filter) = (HSTRING::from(basis), HSTRING::from(filter));
        let felder: Vec<HSTRING> = felder.iter().map(|f| HSTRING::from(*f)).collect();
        let zeiger: Vec<*const u16> = felder.iter().map(|f| f.as_ptr()).chain([null()]).collect();
        let mut frist = LDAP_TIMEVAL { tv_sec: 15, tv_usec: 0 };
        let mut antwort = null_mut();
        let mut aus = Vec::new();
        // SAFETY: Texte und Liste enden mit 0 und leben bis zum Ende. Alles, was Windows
        // zurückgibt, wird genau einmal freigegeben, auch die Antwort bei einem Fehler.
        unsafe {
            let r = ldap_search_ext_sW(
                self.ld,
                &basis,
                if tief { LDAP_SCOPE_SUBTREE } else { LDAP_SCOPE_BASE },
                &filter,
                zeiger.as_ptr(),
                0,
                None,
                None,
                &mut frist,
                hoechstens,
                &mut antwort,
            );
            // Mehr Treffer als gewünscht sind kein Fehler, die ersten kommen trotzdem.
            if r == LDAP_SUCCESS.0 as u32 || r == LDAP_SIZELIMIT_EXCEEDED.0 as u32 {
                let mut e = ldap_first_entry(self.ld, antwort);
                while !e.is_null() {
                    aus.push(felder.iter().map(|f| self.werte(e, f)).collect());
                    e = ldap_next_entry(self.ld, e);
                }
            }
            if !antwort.is_null() {
                ldap_msgfree(antwort);
            }
            if r != LDAP_SUCCESS.0 as u32 && r != LDAP_SIZELIMIT_EXCEEDED.0 as u32 {
                return Err(Fehler::Netz(tf!("Das Adressbuch meldet Fehler {r}."; r)));
            }
        }
        Ok(aus)
    }

    /// SAFETY: `e` muss ein Eintrag aus einer noch nicht freigegebenen Antwort sein.
    unsafe fn werte(&self, e: *mut LDAPMessage, feld: &HSTRING) -> Vec<String> {
        let mut aus = Vec::new();
        // SAFETY: Die Liste endet mit einem leeren Zeiger, die Texte mit 0.
        unsafe {
            let liste = ldap_get_valuesW(self.ld, e, feld);
            let mut p = liste;
            while !p.is_null() && !(*p).is_null() {
                aus.push((*p).to_string().unwrap_or_default());
                p = p.add(1);
            }
            if !liste.is_null() {
                ldap_value_freeW(Some(liste.cast::<PCWSTR>().cast_const()));
            }
        }
        aus
    }

    /// Wer gerade an Windows angemeldet ist.
    pub fn ich(&self) -> Erg<Ich> {
        let mut puffer = [0u16; 1024];
        let mut n = puffer.len() as u32;
        // SAFETY: Die Länge passt zum Puffer.
        if !unsafe { GetUserNameExW(NameFullyQualifiedDN, Some(PWSTR(puffer.as_mut_ptr())), &mut n) } {
            return Err(Fehler::Fehlt(t!("Du bist nicht mit einem Firmenkonto an Windows angemeldet.").into()));
        }
        let dn = String::from_utf16_lossy(&puffer[..(n as usize).min(puffer.len())]);
        let e = self.suchen(dn.trim_end_matches('\0'), false, "(objectClass=*)", &["displayName", "mail"], 1)?;
        let mut e = e.into_iter().flatten().map(|w| w.into_iter().next().unwrap_or_default());
        let (name, adresse) = (e.next().unwrap_or_default(), e.next().unwrap_or_default());
        if adresse.is_empty() {
            return Err(Fehler::Fehlt(t!("Zu deinem Windows-Konto gibt es keine Mailadresse.").into()));
        }
        Ok(Ich { name: if name.is_empty() { adresse.clone() } else { name }, adresse })
    }

    /// Wo Exchange seine Auskunft gibt. Outlook sucht im Firmennetz genauso.
    pub fn auskunft(&self) -> Erg<Vec<String>> {
        let filter = "(&(objectClass=serviceConnectionPoint)(keywords=77378F46-2C66-4aa9-A6A6-3E7A48B19596))";
        let da = self.suchen(&self.einstellungen, true, filter, &["serviceBindingInformation", "keywords"], 500)?;
        Ok(nach_standort(da, &standort()))
    }

    /// Je Seite holt es so viele, mehr gibt eine Domäne von sich aus nicht auf einmal her.
    fn seiten(&self, filter: &str, felder: &[&str], hoechstens: usize) -> Erg<Vec<Vec<Vec<String>>>> {
        const SEITE: u32 = 500;
        let (basis, filter) = (HSTRING::from(&self.wurzel), HSTRING::from(filter));
        let felder: Vec<HSTRING> = felder.iter().map(|f| HSTRING::from(*f)).collect();
        let zeiger: Vec<*const u16> = felder.iter().map(|f| f.as_ptr()).chain([null()]).collect();
        let mut frist = LDAP_TIMEVAL { tv_sec: 15, tv_usec: 0 };
        let mut aus = Vec::new();
        // SAFETY: Texte und Liste enden mit 0 und leben bis zum Ende. Jede Antwort und die Suche selbst
        // werden genau einmal freigegeben, auch bei einem Fehler.
        unsafe {
            let suche = ldap_search_init_pageW(
                self.ld,
                &basis,
                LDAP_SCOPE_SUBTREE,
                &filter,
                zeiger.as_ptr(),
                0,
                null_mut(),
                null_mut(),
                15,
                0,
                null_mut(),
            );
            if suche.0 == 0 {
                return Err(Fehler::Netz(t!("Das Adressbuch antwortet nicht.").into()));
            }
            let fertig = loop {
                let (mut zahl, mut antwort) = (0, null_mut());
                let r = ldap_get_next_page_s(self.ld, suche, &mut frist, SEITE, &mut zahl, &mut antwort);
                if r == LDAP_SUCCESS.0 as u32 && !antwort.is_null() {
                    let mut e = ldap_first_entry(self.ld, antwort);
                    while !e.is_null() {
                        aus.push(felder.iter().map(|f| self.werte(e, f)).collect());
                        e = ldap_next_entry(self.ld, e);
                    }
                }
                if !antwort.is_null() {
                    ldap_msgfree(antwort);
                }
                match r {
                    r if r == LDAP_SUCCESS.0 as u32 && aus.len() < hoechstens => {}
                    r if r == LDAP_SUCCESS.0 as u32 || r == LDAP_NO_RESULTS_RETURNED.0 as u32 => break Ok(()),
                    r => break Err(Fehler::Netz(tf!("Das Adressbuch meldet Fehler {r}."; r))),
                }
            };
            ldap_search_abandon_page(self.ld, suche);
            fertig.map(|()| aus)
        }
    }

    pub fn raeume(&self) -> Erg<Vec<Raum>> {
        let filter = format!("(&{SICHTBAR}{RAUM})");
        let felder = ["mail", "displayName", "msExchResourceCapacity", "physicalDeliveryOfficeName"];
        // Kennt der Server keine Seiten, sind die ersten neunhundert besser als nichts.
        let da = self.seiten(&filter, &felder, 20_000).or_else(|_| self.suchen(&self.wurzel, true, &filter, &felder, 900))?;
        let mut aus: Vec<Raum> = da
            .into_iter()
            .map(|w| {
                let mut w = w.into_iter().map(|w| w.into_iter().next().unwrap_or_default());
                let mut n = || w.next().unwrap_or_default();
                let (adresse, name, plaetze, wo) = (n(), n(), n(), n());
                let plaetze = match plaetze.as_str() {
                    "" | "0" => String::new(),
                    "1" => t!("1 Platz").into(),
                    p => tf!("{p} Plätze"; p),
                };
                let info = [plaetze, wo].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", ");
                Raum { id: adresse.clone(), name: if name.is_empty() { adresse.clone() } else { name }, adresse, info }
            })
            .collect();
        aus.sort_by_cached_key(|r| r.name.to_lowercase());
        Ok(aus)
    }

    /// Höchstens fünfzig, wer mehr sucht, tippt einen Buchstaben mehr.
    pub fn personen(&self, text: &str) -> Erg<Vec<Person>> {
        let felder = ["displayName", "mail", "department", "telephoneNumber"];
        let mut da = self.suchen(&self.wurzel, true, &schneller_filter(text), &felder, 50).unwrap_or_default();
        if da.is_empty() {
            // Vielleicht steht das Wort mitten im Namen, oder es ist eine Abteilung.
            da = self.suchen(&self.wurzel, true, &personenfilter(text), &felder, 50)?;
        }
        let mut aus: Vec<Person> = da
            .into_iter()
            .map(|w| {
                let mut w = w.into_iter().map(|w| w.into_iter().next().unwrap_or_default());
                let mut n = || w.next().unwrap_or_default();
                Person { name: n(), adresse: n(), abteilung: n(), telefon: n() }
            })
            .collect();
        aus.sort_by_cached_key(|p| p.name.to_lowercase());
        Ok(aus)
    }
}

impl Drop for Verzeichnis {
    fn drop(&mut self) {
        // SAFETY: Die Verbindung wird nur hier geschlossen.
        unsafe { ldap_unbind(self.ld) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eigener_standort_zuerst() {
        let e = |url: &str, w: &[&str]| vec![vec![url.to_string()], w.iter().map(|w| w.to_string()).collect::<Vec<_>>()];
        let da = || {
            vec![
                e("https://fern.example/a", &["77378F46", "Site=Uebersee"]),
                e("https://ohne.example/a", &["77378F46"]),
                e("https://hier.example/a", &["site=muenchen", "77378F46"]),
                e("https://hier.example/a", &["Site=Uebersee", "Site=Muenchen"]),
            ]
        };
        let (fern, ohne, hier) = ("https://fern.example/a", "https://ohne.example/a", "https://hier.example/a");
        assert_eq!(nach_standort(da(), "Muenchen"), [hier, ohne, fern]);
        assert_eq!(nach_standort(da(), ""), [ohne, fern, hier]);
        // Auf einem PC ohne Domäne stürzt nichts ab.
        standort();
    }

    #[test]
    fn eingaben_bleiben_text() {
        assert_eq!(filtertext("a*)(mail=\\"), "a\\2a\\29\\28mail=\\5c");
        let f = personenfilter("Jana  )(x=*");
        assert_eq!(f.matches("(|").count(), 2);
        assert!(f.contains("(sn=Jana*)") && f.contains("\\29\\28x=\\2a"));
        let g = schneller_filter("Jana  )(x=*");
        assert!(g.contains("(anr=Jana)(anr=\\29\\28x=\\2a)"), "{g}");
        for f in [f, g] {
            assert_eq!(f.matches('(').count(), f.matches(')').count());
        }
    }
}
