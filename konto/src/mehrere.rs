//! Das eigene Postfach und daneben welche, die einen eigenen Benutzer brauchen. Jedes davon hat seine eigene Leitung.
//!
//! Kennungen aus so einem Postfach beginnen mit `@adresse `. Daran ist immer zu sehen, welche Leitung zuständig ist,
//! auch nach neuem Verbinden. Ein falsches Passwort geht nur einmal hinaus, sonst wäre das Konto bald gesperrt.

use crate::{
    Abwesend, Aufgabe, AufgabeTat, Ausgang, Brief, Eintrag, Ende, Erg, Fehler, Geteilt, Kontakt, KontaktTat, Ordner, Person,
    Raum, Regeln, Server, Spanne, Stueck, Treffer, Wache, Zweite,
    domino::Domino,
    ews::{Ews, GeteilteOrdner},
    netz::{Anmeldung, Geheim},
    termin::{Details, Tun},
    tresor::{self, Dienst, Zugang},
};
use deskpulse_kern::{
    datum::Datum,
    frei::Zeitraum,
    mail::{Reihe, Tat},
};
use deskpulse_kern::{t, tf};
use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
};

/// Warum ein Postfach nicht aufging, wenn Benutzer und Passwort helfen könnten.
#[derive(Clone, Debug, PartialEq)]
pub enum Grund {
    /// Die eigene Anmeldung reicht nicht, eine andere kennt die App nicht.
    Neu,
    /// Der Server nimmt sie nicht. Dahinter der Benutzer.
    Falsch(String),
    /// Sie stimmt, gilt aber nicht für dieses Postfach.
    KeinRecht(String),
}

/// Zugänge, die nur gelten, bis die App zugeht.
static JETZT: Mutex<Vec<Zugang>> = Mutex::new(vec![]);

fn jetzt() -> std::sync::MutexGuard<'static, Vec<Zugang>> {
    JETZT.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Merkt sich Benutzer und Passwort für dieses Postfach. `sichern`: verschlüsselt in Windows, sonst nur bis zum Ende.
pub fn merken(adresse: &str, name: &str, geheim: Geheim, sichern: bool) -> Erg<()> {
    let z = Zugang { dienst: Dienst::Postfach, adresse: adresse.to_lowercase(), name: name.into(), geheim };
    vergessen(adresse)?;
    if sichern {
        return tresor::sichern(&z);
    }
    jetzt().push(z);
    Ok(())
}

pub fn vergessen(adresse: &str) -> Erg<()> {
    let adresse = adresse.to_lowercase();
    jetzt().retain(|z| z.adresse != adresse);
    tresor::loeschen(Dienst::Postfach, &adresse)
}

fn gemerkt(adresse: &str) -> Option<Zugang> {
    let adresse = adresse.to_lowercase();
    let hier = jetzt().iter().find(|z| z.adresse == adresse).cloned();
    hier.or_else(|| tresor::alle(Dienst::Postfach).into_iter().find(|z| z.adresse == adresse))
}

/// Der Benutzer bleibt stehen, das falsche Passwort nicht. Hat inzwischen jemand ein neues eingegeben, bleibt das.
fn verwerfen(falsch: &Zugang) {
    if let Some(z) = gemerkt(&falsch.adresse).filter(|z| z.geheim.zeichen() == falsch.geheim.zeichen()) {
        let dauerhaft = !jetzt().iter().any(|j| j.adresse == z.adresse);
        let _ = merken(&z.adresse, &z.name, Geheim::neu(vec![]), dauerhaft);
    }
}

/// Woher Zugänge kommen und wie eine Leitung damit entsteht.
pub struct Fach {
    pub finden: Box<dyn Fn(&str) -> Option<Zugang>>,
    pub verwerfen: Arc<dyn Fn(&Zugang) + Send + Sync>,
    pub oeffnen: Box<dyn Fn(&Zugang) -> Erg<Box<dyn Server>>>,
    /// Alle Postfächer gehen mit der eigenen Anmeldung auf. Dann fragt niemand nach einer anderen, und jede Leitung
    /// öffnet selbst, was sie braucht.
    pub gleiche: bool,
}

struct Anderes {
    adresse: String,
    zugang: Zugang,
    server: Box<dyn Server>,
    /// Der Server hat die Anmeldung abgelehnt. Ab dann fragt ihn niemand mehr damit.
    zu: Arc<AtomicBool>,
    gesagt: bool,
}

pub struct Mehrere {
    eigen: Box<dyn Server>,
    andere: Vec<Anderes>,
    fach: Fach,
    gruende: HashMap<String, Grund>,
}

fn vorn(adresse: &str, id: &str) -> String {
    if id.is_empty() { String::new() } else { format!("@{} {id}", adresse.to_lowercase()) }
}

/// Zu welchem Postfach eine Kennung gehört und wie sie dort heißt. Ohne Adresse ist es das eigene.
fn zerlegt(id: &str) -> (Option<&str>, &str) {
    match id.strip_prefix('@').and_then(|r| r.split_once(' ')) {
        Some((a, id)) => (Some(a), id),
        None => (None, id),
    }
}

/// Die Kennung, wie sie der Server kennt.
pub(crate) fn ohne(id: &str) -> &str {
    zerlegt(id).1
}

fn falsch(adresse: &str) -> Fehler {
    Fehler::Fehlt(tf!("Benutzer oder Passwort für {adresse} stimmen nicht. Melde dich dort neu an."; adresse))
}

fn getrennte() -> Fehler {
    Fehler::Fehlt(t!("Diese beiden Postfächer haben verschiedene Benutzer. Dazwischen kann DeskPulse nichts verschieben.").into())
}

impl Mehrere {
    /// Neben einem Postfach auf Exchange. Die anderen liegen auf demselben Server.
    pub fn exchange(eigen: Ews) -> Self {
        let wo = eigen.wo();
        let oeffnen = move |z: &Zugang| -> Erg<Box<dyn Server>> {
            let (a, zone) = wo.as_ref().ok_or(Fehler::Anmeldung)?;
            let wer = Anmeldung::Name(z.name.clone(), z.geheim.clone());
            Ok(Box::new(Ews::mit_anmeldung(a, &z.adresse, wer, *zone)?))
        };
        let fach = Fach { finden: Box::new(gemerkt), verwerfen: Arc::new(verwerfen), oeffnen: Box::new(oeffnen), gleiche: false };
        Self::neu(Box::new(eigen), fach)
    }

    /// Neben einem Postfach auf Domino. Dort öffnet die eigene Anmeldung auch die geteilten.
    pub fn domino(eigen: Domino) -> Self {
        let wo = eigen.geteilt_oeffnen();
        let finden = |a: &str| {
            // Der Zugang nennt nur das Postfach. Das Passwort steckt schon in der Leitung.
            let geheim = Geheim::neu("-".encode_utf16().collect());
            Some(Zugang { dienst: Dienst::Postfach, adresse: a.into(), name: String::new(), geheim })
        };
        let oeffnen = move |z: &Zugang| -> Erg<Box<dyn Server>> { Ok(Box::new(wo(&z.adresse)?)) };
        let fach = Fach { finden: Box::new(finden), verwerfen: Arc::new(|_| ()), oeffnen: Box::new(oeffnen), gleiche: true };
        Self::neu(Box::new(eigen), fach)
    }

    pub fn neu(eigen: Box<dyn Server>, fach: Fach) -> Self {
        Self { eigen, andere: vec![], fach, gruende: HashMap::new() }
    }

    fn stelle(&self, adresse: &str) -> Option<usize> {
        self.andere.iter().position(|a| a.adresse.eq_ignore_ascii_case(adresse))
    }

    fn oeffnen(&mut self, z: Zugang) -> Erg<()> {
        let server = (self.fach.oeffnen)(&z)?;
        let adresse = z.adresse.to_lowercase();
        self.andere.push(Anderes { adresse, zugang: z, server, zu: Default::default(), gesagt: false });
        Ok(())
    }

    fn getrennt(&self) -> Fehler {
        if self.fach.gleiche {
            return Fehler::Fehlt(t!("Zwischen zwei Postfächern verschiebt DeskPulse bei Domino noch nichts.").into());
        }
        getrennte()
    }

    /// Dorthin, wohin die Kennung gehört.
    fn wohin(&mut self, id: &str) -> Erg<Option<usize>> {
        match zerlegt(id).0 {
            None => Ok(None),
            Some(a) if self.fach.gleiche && self.stelle(a).is_none() => {
                let z = (self.fach.finden)(a).ok_or(Fehler::Anmeldung)?;
                self.oeffnen(z).map(|()| self.stelle(a))
            }
            Some(a) => self.stelle(a).map(Some).ok_or_else(|| Fehler::Fehlt(tf!("{a} ist gerade nicht verbunden."; a))),
        }
    }

    /// Fragt eine der anderen Leitungen. Ihr Nein zur Anmeldung gilt nie für das eigene Postfach.
    fn dort<T>(&mut self, i: usize, f: impl FnOnce(&mut dyn Server) -> Erg<T>) -> Erg<T> {
        let a = &mut self.andere[i];
        if a.zu.load(Relaxed) {
            return Err(falsch(&a.adresse));
        }
        let gleiche = self.fach.gleiche;
        f(&mut *a.server).map_err(|f| match f {
            Fehler::Anmeldung if !gleiche => {
                if !a.zu.swap(true, Relaxed) {
                    (self.fach.verwerfen)(&a.zugang);
                }
                falsch(&a.adresse)
            }
            f => f,
        })
    }

    fn bei<T>(&mut self, id: &str, f: impl FnOnce(&mut dyn Server, &str) -> Erg<T>) -> Erg<T> {
        match self.wohin(id)? {
            None => f(&mut *self.eigen, id),
            Some(i) => self.dort(i, |s| f(s, ohne(id))),
        }
    }

    /// Wie `bei`, und was zurückkommt, bekommt die Adresse vor seine Kennungen.
    fn bei_mit<T>(
        &mut self,
        id: &str,
        f: impl FnOnce(&mut dyn Server, &str) -> Erg<T>,
        je: impl FnOnce(&mut T, &dyn Fn(&mut String)),
    ) -> Erg<T> {
        let mut t = self.bei(id, f)?;
        if let Some(a) = zerlegt(id).0 {
            je(&mut t, &|id: &mut String| *id = vorn(a, id));
        }
        Ok(t)
    }

    fn hinaus(&mut self, mail: &Ausgang, senden: bool) -> Erg<()> {
        let ziel = mail.postfach.as_deref().and_then(|p| self.stelle(p));
        let mut m = mail.clone();
        if let Some((id, _)) = &mut m.auf {
            let gleich = self.wohin(id).is_ok_and(|w| w == ziel);
            if !gleich && senden && self.fach.gleiche {
                return Err(Fehler::Fehlt(
                    t!("Auf Mails aus einem geteilten Postfach antwortet DeskPulse bei Domino noch nicht.").into(),
                ));
            }
            if !gleich && senden {
                let wer = zerlegt(id).0.map_or_else(|| t!("deinem eigenen Postfach").to_string(), String::from);
                return Err(Fehler::Fehlt(tf!("Auf diese Mail kannst du nur aus {wer} antworten. Stell „Von“ um."; wer)));
            }
            *id = ohne(id).to_string();
            if !gleich {
                // Der Text bleibt, als gewöhnlicher Entwurf.
                m.auf = None;
            }
        }
        // Lag der alte Entwurf woanders, geht er erst weg, wenn der neue sicher da ist.
        let alt = m.alt.take();
        let woanders = alt.filter(|id| {
            let gleich = self.wohin(id).is_ok_and(|w| w == ziel);
            if gleich {
                m.alt = Some(ohne(id).to_string());
            }
            !gleich
        });
        let tun = |s: &mut dyn Server| if senden { s.senden(&m) } else { s.entwurf(&m) };
        match ziel {
            None => tun(&mut *self.eigen),
            Some(i) => self.dort(i, tun),
        }?;
        if let Some(id) = woanders {
            let _ = self.aendern(&id, Tat::Weg, "");
        }
        Ok(())
    }
}

impl Server for Mehrere {
    fn version(&self) -> String {
        self.eigen.version()
    }
    fn rechner(&self) -> String {
        self.eigen.rechner()
    }
    fn nur_mails(&self) -> bool {
        self.eigen.nur_mails()
    }
    fn hinweis(&mut self) -> Option<&'static str> {
        self.eigen.hinweis()
    }
    fn wachhalten(&mut self) {
        self.eigen.wachhalten();
    }
    fn zweite(&self) -> Option<Zweite> {
        // Mit anderen Benutzern gibt es nur diese eine Leitung.
        if self.fach.gleiche { self.eigen.zweite() } else { None }
    }
    fn ordner(&mut self) -> Erg<Vec<Ordner>> {
        self.eigen.ordner()
    }
    fn geteilte(&mut self) -> Vec<Geteilt> {
        self.eigen.geteilte()
    }
    fn anmeldung_fehlt(&self, adresse: &str) -> Option<Grund> {
        self.gruende.get(&adresse.to_lowercase()).cloned()
    }

    fn neu_abgelehnt(&mut self) -> Vec<(String, Grund)> {
        let mut aus = vec![];
        for a in self.andere.iter_mut().filter(|a| a.zu.load(Relaxed) && !a.gesagt) {
            a.gesagt = true;
            aus.push((a.adresse.clone(), Grund::Falsch(a.zugang.name.clone())));
        }
        aus
    }

    fn ordner_von(&mut self, adresse: &str) -> Erg<Vec<Ordner>> {
        let klein = adresse.to_lowercase();
        self.gruende.remove(&klein);
        if self.stelle(adresse).is_none() {
            let z = (self.fach.finden)(&klein);
            let Some(z) = z.clone().filter(|z| !z.geheim.leer()) else {
                // Vielleicht hat die IT es inzwischen freigegeben, dann braucht es gar kein Passwort.
                return self.eigen.ordner_von(adresse).map_err(|f| match (f, z) {
                    (Fehler::Fehlt(_) | Fehler::Abgelehnt(..), Some(z)) => {
                        self.gruende.insert(klein, Grund::Falsch(z.name));
                        falsch(adresse)
                    }
                    (f @ (Fehler::Fehlt(_) | Fehler::Abgelehnt(..)), None) => {
                        self.gruende.insert(klein, Grund::Neu);
                        f
                    }
                    (f, _) => f,
                });
            };
            self.oeffnen(z)?;
        }
        let Some(i) = self.stelle(adresse) else { return Err(falsch(adresse)) };
        match self.dort(i, |s| s.ordner_von(adresse)) {
            Ok(mut o) => {
                o.iter_mut().for_each(|o| o.id = vorn(adresse, &o.id));
                Ok(o)
            }
            Err(f) => {
                if self.fach.gleiche {
                    return Err(f);
                }
                // War es schon offen, kommt es vielleicht gleich wieder. Nur beim Verbinden fliegt es heraus.
                let a = &mut self.andere[i];
                let name = a.zugang.name.clone();
                if a.zu.load(Relaxed) {
                    a.gesagt = true;
                    self.gruende.insert(klein, Grund::Falsch(name));
                    return Err(f);
                }
                if !matches!(f, Fehler::Fehlt(_) | Fehler::Abgelehnt(..)) {
                    return Err(f);
                }
                let f = Fehler::Fehlt(tf!("Der Benutzer {name} darf nicht in das Postfach {adresse}."; name, adresse));
                self.gruende.insert(klein, Grund::KeinRecht(name));
                self.andere.remove(i);
                Err(f)
            }
        }
    }

    fn ordner_anlegen(&mut self, eltern: Option<&str>, postfach: Option<&str>, name: &str) -> Erg<()> {
        match (eltern, postfach.and_then(|p| self.stelle(p))) {
            (Some(id), _) => self.bei(id, |s, id| s.ordner_anlegen(Some(id), postfach, name)),
            (None, Some(i)) => self.dort(i, |s| s.ordner_anlegen(None, postfach, name)),
            (None, None) => self.eigen.ordner_anlegen(None, postfach, name),
        }
    }
    fn ordner_umbenennen(&mut self, id: &str, name: &str) -> Erg<()> {
        self.bei(id, |s, id| s.ordner_umbenennen(id, name))
    }
    fn ordner_verschieben(&mut self, id: &str, ziel: &str) -> Erg<()> {
        if self.wohin(id)? != self.wohin(ziel)? {
            return Err(self.getrennt());
        }
        self.bei(id, |s, id| s.ordner_verschieben(id, ohne(ziel)))
    }
    fn ordner_loeschen(&mut self, id: &str) -> Erg<()> {
        self.bei(id, |s, id| s.ordner_loeschen(id))
    }
    fn alle_gelesen(&mut self, id: &str) -> Erg<()> {
        self.bei(id, |s, id| s.alle_gelesen(id))
    }
    fn ordner_leeren(&mut self, id: &str) -> Erg<()> {
        self.bei(id, |s, id| s.ordner_leeren(id))
    }
    fn kategorien(&mut self) -> Erg<Vec<(String, i32)>> {
        self.eigen.kategorien()
    }
    fn kategorie_neu(&mut self, name: &str, farbe: i32) -> Erg<()> {
        self.eigen.kategorie_neu(name, farbe)
    }

    fn mails(&mut self, ordner: &str, ab: usize, anzahl: usize) -> Erg<Stueck> {
        self.bei_mit(ordner, |s, o| s.mails(o, ab, anzahl), |s, vorn| s.mails.iter_mut().for_each(|k| vorn(&mut k.id)))
    }
    fn mails_sortiert(&mut self, ordner: &str, wie: Reihe, ab: usize, anzahl: usize) -> Erg<Stueck> {
        self.bei_mit(
            ordner,
            |s, o| s.mails_sortiert(o, wie, ab, anzahl),
            |s, vorn| s.mails.iter_mut().for_each(|k| vorn(&mut k.id)),
        )
    }
    fn suchen(&mut self, text: &str, ordner: &[String], je: usize) -> Erg<Treffer> {
        let mut aus = Treffer::default();
        // Was nebeneinander im selben Postfach liegt, geht zusammen.
        for teil in ordner.chunk_by(|a, b| zerlegt(a).0 == zerlegt(b).0) {
            let dort: Vec<String> = teil.iter().map(|o| ohne(o).to_string()).collect();
            let t = self.bei_mit(
                &teil[0],
                |s, _| s.suchen(text, &dort, je),
                |t, vorn| {
                    t.mails.iter_mut().for_each(|(o, k)| {
                        vorn(o);
                        vorn(&mut k.id);
                    })
                },
            )?;
            aus.mails.extend(t.mails);
            aus.mehr |= t.mehr;
            aus.fehlen += t.fehlen;
        }
        Ok(aus)
    }
    fn mail(&mut self, id: &str) -> Erg<Brief> {
        self.bei_mit(
            id,
            |s, id| s.mail(id),
            |b, vorn| {
                b.anhaenge.iter_mut().for_each(|a| vorn(&mut a.id));
                b.einladung.iter_mut().for_each(|e| vorn(&mut e.termin));
            },
        )
    }
    fn mail_datei(&mut self, id: &str) -> Erg<Vec<u8>> {
        self.bei(id, |s, id| s.mail_datei(id))
    }
    fn anhang(&mut self, id: &str) -> Erg<Vec<u8>> {
        self.bei(id, |s, id| s.anhang(id))
    }
    fn aendern(&mut self, id: &str, tat: Tat, ziel: &str) -> Erg<Option<String>> {
        self.aendern_viele(&[id.to_string()], tat, ziel).pop().unwrap_or(Ok(None))
    }
    fn aendern_viele(&mut self, ids: &[String], tat: Tat, ziel: &str) -> Vec<Erg<Option<String>>> {
        let mut aus = vec![];
        for teil in ids.chunk_by(|a, b| zerlegt(a).0 == zerlegt(b).0) {
            let wohin = match self.wohin(&teil[0]) {
                Ok(_) if !ziel.is_empty() && zerlegt(ziel).0 != zerlegt(&teil[0]).0 => Err(self.getrennt()),
                w => w,
            };
            let dort: Vec<String> = teil.iter().map(|o| ohne(o).to_string()).collect();
            let r = wohin.and_then(|w| match w {
                None => Ok(self.eigen.aendern_viele(&dort, tat, ohne(ziel))),
                Some(i) => self.dort(i, |s| {
                    let r = s.aendern_viele(&dort, tat, ohne(ziel));
                    if r.contains(&Err(Fehler::Anmeldung)) { Err(Fehler::Anmeldung) } else { Ok(r) }
                }),
            });
            match (r, zerlegt(&teil[0]).0) {
                (Ok(r), None) => aus.extend(r),
                (Ok(r), Some(a)) => aus.extend(r.into_iter().map(|r| r.map(|neu| neu.map(|n| vorn(a, &n))))),
                (Err(f), _) => aus.extend(teil.iter().map(|_| Err(f.clone()))),
            }
        }
        aus
    }
    fn senden(&mut self, mail: &Ausgang) -> Erg<()> {
        self.hinaus(mail, true)
    }
    fn entwurf(&mut self, mail: &Ausgang) -> Erg<()> {
        self.hinaus(mail, false)
    }

    fn termine(&mut self, von: Datum, bis: Datum) -> Erg<Vec<Eintrag>> {
        self.eigen.termine(von, bis)
    }
    fn termine_von(&mut self, adresse: &str, von: Datum, bis: Datum) -> Erg<Vec<Eintrag>> {
        let Some(i) = self.stelle(adresse) else { return self.eigen.termine_von(adresse, von, bis) };
        let mut t = self.dort(i, |s| s.termine_von(adresse, von, bis))?;
        t.iter_mut().for_each(|e| e.id = vorn(adresse, &e.id));
        Ok(t)
    }
    fn termin(&mut self, id: &str) -> Erg<Details> {
        self.bei(id, |s, id| s.termin(id))
    }
    fn termin_tun(&mut self, was: &Tun) -> Erg<()> {
        let mut neu = was.clone();
        let id = match &mut neu {
            Tun::Anlegen(p) => {
                return match self.stelle(&p.wo) {
                    Some(i) => self.dort(i, |s| s.termin_tun(was)),
                    None => self.eigen.termin_tun(was),
                };
            }
            Tun::Aendern { id, .. } | Tun::Loeschen { id, .. } | Tun::Antworten { id, .. } | Tun::Weiterleiten { id, .. } => id,
        };
        let ganz = id.clone();
        *id = ohne(&ganz).to_string();
        self.bei(&ganz, |s, _| s.termin_tun(&neu))
    }

    fn raeume(&mut self) -> Erg<Vec<Raum>> {
        self.eigen.raeume()
    }
    fn personen(&mut self, text: &str) -> Erg<Vec<Person>> {
        self.eigen.personen(text)
    }
    fn kollege(&mut self, adresse: &str) -> bool {
        self.eigen.kollege(adresse)
    }
    fn belegt(&mut self, raum: &Raum, von: Datum, bis: Datum) -> Erg<Vec<(Spanne, String)>> {
        self.eigen.belegt(raum, von, bis)
    }
    fn raeume_je_frage(&self) -> usize {
        self.eigen.raeume_je_frage()
    }
    fn belegt_viele(&mut self, raeume: &[Raum], von: Datum, bis: Datum) -> Vec<Erg<Vec<(Spanne, String)>>> {
        self.eigen.belegt_viele(raeume, von, bis)
    }
    fn zeiten(&mut self, adresse: &str, von: Datum, bis: Datum) -> Erg<Vec<Zeitraum>> {
        self.eigen.zeiten(adresse, von, bis)
    }
    fn zeiten_viele(&mut self, adressen: &[&str], von: Datum, bis: Datum) -> Vec<Erg<Vec<Zeitraum>>> {
        self.eigen.zeiten_viele(adressen, von, bis)
    }
    fn regeln(&mut self) -> Erg<Regeln> {
        self.eigen.regeln()
    }
    fn regel_neu(&mut self, von: &str, ordner: &str) -> Erg<()> {
        // Regeln gelten für den eigenen Posteingang.
        if zerlegt(ordner).0.is_some() { Err(getrennte()) } else { self.eigen.regel_neu(von, ordner) }
    }
    fn regel_weg(&mut self, id: &str) -> Erg<()> {
        self.eigen.regel_weg(id)
    }
    fn aufgaben(&mut self) -> Erg<Vec<Aufgabe>> {
        self.eigen.aufgaben()
    }
    fn aufgabe_tun(&mut self, tat: &AufgabeTat) -> Erg<()> {
        self.eigen.aufgabe_tun(tat)
    }
    fn kontakte(&mut self) -> Erg<Vec<Kontakt>> {
        self.eigen.kontakte()
    }
    fn kontakt_tun(&mut self, tat: &KontaktTat) -> Erg<()> {
        self.eigen.kontakt_tun(tat)
    }
    fn abwesend(&mut self) -> Erg<Abwesend> {
        self.eigen.abwesend()
    }
    fn abwesend_setzen(&mut self, a: &Abwesend) -> Erg<()> {
        self.eigen.abwesend_setzen(a)
    }

    fn wache(&self) -> Option<Wache> {
        self.eigen.wache()
    }
    fn wache_geteilt(&self, adresse: &str, ordner: GeteilteOrdner) -> Option<Wache> {
        let Some(i) = self.stelle(adresse) else { return self.eigen.wache_geteilt(adresse, ordner) };
        let a = &self.andere[i];
        // Mit einem falschen Passwort hört auch hier niemand mehr zu.
        if a.zu.load(Relaxed) {
            return None;
        }
        let (zu, zugang, verwerfen) = (a.zu.clone(), a.zugang.clone(), self.fach.verwerfen.clone());
        let wache = a.server.wache_geteilt(adresse, ordner)?;
        Some(Box::new(move |melden| {
            let ende = wache(melden);
            if matches!(ende, Ende::Anmeldung { .. }) && !zu.swap(true, Relaxed) {
                verwerfen(&zugang);
            }
            ende
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{probe::Probe, zeit};
    use deskpulse_kern::mail::{Antwort, Art};
    use std::sync::atomic::AtomicUsize;

    const EIGEN: &str = "lager@firma.example";

    /// Ein Postfach, das nur mit dem richtigen Passwort aufgeht. Später kann es auch das nicht mehr nehmen.
    struct Zu {
        innen: Probe,
        passt: bool,
        versuche: Arc<AtomicUsize>,
        hinaus: Arc<Mutex<Vec<Ausgang>>>,
    }

    impl Server for Zu {
        fn version(&self) -> String {
            String::new()
        }
        fn ordner(&mut self) -> Erg<Vec<Ordner>> {
            unreachable!("nur mit Adresse")
        }
        fn ordner_von(&mut self, a: &str) -> Erg<Vec<Ordner>> {
            self.versuche.fetch_add(1, Relaxed);
            if !self.passt {
                return Err(Fehler::Anmeldung);
            }
            assert_eq!(a.to_lowercase(), EIGEN);
            self.innen.ordner()
        }
        fn mails(&mut self, o: &str, ab: usize, n: usize) -> Erg<Stueck> {
            self.versuche.fetch_add(1, Relaxed);
            if self.passt { self.innen.mails(o, ab, n) } else { Err(Fehler::Anmeldung) }
        }
        fn mail(&mut self, id: &str) -> Erg<Brief> {
            self.innen.mail(id)
        }
        fn aendern(&mut self, id: &str, tat: Tat, ziel: &str) -> Erg<Option<String>> {
            assert!(!id.starts_with('@') && !ziel.starts_with('@'));
            if matches!(tat, Tat::Weg) {
                self.passt = false;
            }
            Ok(Some(format!("neu-{id}")))
        }
        fn senden(&mut self, m: &Ausgang) -> Erg<()> {
            self.hinaus.lock().unwrap().push(m.clone());
            Ok(())
        }
        fn termine(&mut self, _: Datum, _: Datum) -> Erg<Vec<Eintrag>> {
            Ok(vec![])
        }
        fn raeume(&mut self) -> Erg<Vec<Raum>> {
            Ok(vec![])
        }
        fn personen(&mut self, _: &str) -> Erg<Vec<Person>> {
            Ok(vec![])
        }
        fn belegt(&mut self, _: &Raum, _: Datum, _: Datum) -> Erg<Vec<(Spanne, String)>> {
            Ok(vec![])
        }
    }

    type Da = Arc<Mutex<Option<Zugang>>>;

    fn mit(passwort: Option<&str>) -> (Mehrere, Da, Arc<AtomicUsize>, Arc<Mutex<Vec<Ausgang>>>) {
        let geheim = |p: &str| Geheim::neu(p.encode_utf16().collect());
        let z = passwort.map(|p| Zugang {
            dienst: Dienst::Postfach,
            adresse: EIGEN.into(),
            name: r"FIRMA\lager".into(),
            geheim: geheim(p),
        });
        let (da, versuche, hinaus): (Da, Arc<AtomicUsize>, Arc<Mutex<Vec<_>>>) =
            (Arc::new(Mutex::new(z)), Default::default(), Default::default());
        let heute = zeit::heute(zeit::windows_zone);
        let (a, b, v, h) = (da.clone(), da.clone(), versuche.clone(), hinaus.clone());
        let fach = Fach {
            finden: Box::new(move |adresse| a.lock().unwrap().clone().filter(|z| z.adresse == adresse)),
            verwerfen: Arc::new(move |_| b.lock().unwrap().as_mut().unwrap().geheim = Geheim::neu(vec![])),
            oeffnen: Box::new(move |z| {
                let passt = z.geheim.als_text() == "richtig";
                Ok(Box::new(Zu { innen: Probe::neu(heute), passt, versuche: v.clone(), hinaus: h.clone() }))
            }),
            gleiche: false,
        };
        (Mehrere::neu(Box::new(Probe::neu(heute)), fach), da, versuche, hinaus)
    }

    #[test]
    fn kennungen() {
        assert_eq!(vorn("Lager@Firma.example", "AAMk="), "@lager@firma.example AAMk=");
        assert_eq!(zerlegt("@lager@firma.example AAMk="), (Some(EIGEN), "AAMk="));
        assert_eq!((zerlegt("AAMk="), vorn(EIGEN, "")), ((None, "AAMk="), String::new()));
    }

    #[test]
    fn ohne_zugang_fragt_die_app_danach() {
        let (mut m, ..) = mit(None);
        assert!(matches!(m.ordner_von(EIGEN), Err(Fehler::Fehlt(_))));
        assert_eq!(m.anmeldung_fehlt("Lager@firma.example"), Some(Grund::Neu));
        // Was mit der eigenen Anmeldung aufgeht, braucht keine andere.
        assert!(m.ordner_von("support@firma.example").is_ok());
        assert_eq!(m.anmeldung_fehlt("support@firma.example"), None);
    }

    #[test]
    fn falsches_passwort_geht_nur_einmal_hinaus() {
        let (mut m, da, versuche, _) = mit(Some("falsch"));
        for _ in 0..3 {
            // Nie `Anmeldung`: Das hieße, das eigene Postfach zu trennen.
            assert!(matches!(m.ordner_von(EIGEN), Err(Fehler::Fehlt(t)) if t.contains("Passwort")));
            assert_eq!(m.anmeldung_fehlt(EIGEN), Some(Grund::Falsch(r"FIRMA\lager".into())));
        }
        assert_eq!(versuche.load(Relaxed), 1);
        assert!(m.neu_abgelehnt().is_empty(), "das steht schon beim Verbinden da");
        assert!(da.lock().unwrap().as_ref().unwrap().geheim.leer());
        assert!(m.ordner().is_ok());
        // Auch neu verbunden bleibt es dabei, bis jemand ein neues eingibt.
        let (mut neu, ..) = mit(Some(""));
        assert!(neu.ordner_von(EIGEN).is_err());
        assert_eq!(neu.anmeldung_fehlt(EIGEN), Some(Grund::Falsch(r"FIRMA\lager".into())));
    }

    #[test]
    fn jede_kennung_findet_ihr_postfach() {
        let (mut m, _, versuche, hinaus) = mit(Some("richtig"));
        let o = m.ordner_von("Lager@firma.example").unwrap();
        assert!(o.iter().all(|o| o.id.starts_with("@lager@firma.example ")));
        let eingang = o.iter().find(|o| o.art == Art::Eingang).unwrap().id.clone();
        let hier = m.ordner().unwrap().into_iter().find(|o| o.art == Art::Eingang).unwrap().id;
        assert_eq!(ohne(&eingang), hier, "auf beiden Servern heißt er gleich, nur vorn steht, welcher gemeint ist");
        let id = m.mails(&eingang, 0, 5).unwrap().mails[0].id.clone();
        assert!(id.starts_with("@lager@"));
        let meine = m.mails(&hier, 0, 5).unwrap().mails[0].id.clone();
        assert!(!meine.starts_with('@'));
        assert!(m.mail(&id).is_ok());
        // Gemischt bleibt die Reihenfolge, und nichts landet im falschen Postfach.
        let r = m.aendern_viele(&[id.clone(), meine.clone(), id.clone()], Tat::Gelesen(true), "");
        let neu = Ok(Some(vorn(EIGEN, &format!("neu-{}", ohne(&id)))));
        assert_eq!((&r[0], &r[2], r.len()), (&neu, &neu, 3));
        assert!(r[1].as_ref().is_ok_and(|n| n.as_ref().is_none_or(|n| !n.starts_with('@'))));
        assert!(matches!(m.aendern(&id, Tat::Nach(0), &hier), Err(Fehler::Fehlt(_))));
        assert!(matches!(m.aendern(&meine, Tat::Nach(0), &eingang), Err(Fehler::Fehlt(_))));
        assert!(m.aendern(&id, Tat::Nach(0), &eingang).is_ok());
        assert!(m.ordner_verschieben(&eingang, &hier).is_err() && m.regel_neu("tom@firma.example", &eingang).is_err());

        // Antworten gehen aus dem Postfach, in dem die Mail liegt.
        let auf = |id: &str, postfach: Option<&str>| Ausgang {
            auf: Some((id.into(), Antwort::Absender)),
            postfach: postfach.map(String::from),
            ..Ausgang::default()
        };
        assert!(m.senden(&auf(&id, None)).is_err() && m.senden(&auf(&meine, Some(EIGEN))).is_err());
        assert!(m.senden(&auf(&id, Some(EIGEN))).is_ok());
        assert_eq!(hinaus.lock().unwrap()[0].auf.as_ref().unwrap().0, ohne(&id));
        // Ein Entwurf, der bei den eigenen lag, ist danach dort weg. Das andere Postfach erfährt nichts davon.
        assert!(m.senden(&Ausgang { alt: Some(meine), postfach: Some(EIGEN.into()), ..Ausgang::default() }).is_ok());
        assert_eq!(hinaus.lock().unwrap()[1].alt, None);

        // Mittendrin gilt das Passwort nicht mehr: einmal, dann ist Ruhe, und das eigene läuft weiter.
        let _ = m.aendern(&id, Tat::Weg, "");
        let vorher = versuche.load(Relaxed);
        for _ in 0..3 {
            assert!(matches!(m.mails(&eingang, 0, 5), Err(Fehler::Fehlt(_))));
        }
        assert_eq!(versuche.load(Relaxed), vorher + 1);
        assert_eq!(m.neu_abgelehnt(), [(EIGEN.to_string(), Grund::Falsch(r"FIRMA\lager".into()))]);
        assert!(m.neu_abgelehnt().is_empty());
        assert!(m.mails(&hier, 0, 5).is_ok());
        assert!(matches!(m.mail("@weg@firma.example 1"), Err(Fehler::Fehlt(_))));
    }

    #[test]
    fn merken_bis_zum_ende() {
        // Mit der laufenden Nummer im Namen, damit kein echter Zugang berührt wird.
        let a = format!("Test-{}@firma.example", std::process::id());
        let g = |p: &str| Geheim::neu(p.encode_utf16().collect());
        merken(&a, "jana", g("x"), false).unwrap();
        let z = gemerkt(&a.to_uppercase()).unwrap();
        assert_eq!((z.name.as_str(), z.geheim.als_text().as_str()), ("jana", "x"));
        merken(&a, "jana", g("neu"), false).unwrap();
        verwerfen(&z);
        assert_eq!(gemerkt(&a).unwrap().geheim.als_text(), "neu", "ein altes Nein löscht kein neues Passwort");
        verwerfen(&gemerkt(&a).unwrap());
        assert!(gemerkt(&a).unwrap().geheim.leer());
        vergessen(&a).unwrap();
        assert!(gemerkt(&a).is_none());
    }
}
