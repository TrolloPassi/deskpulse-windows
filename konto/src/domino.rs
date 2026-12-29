//! HCL Domino über dessen REST API. Ein Versuch: Geprüft ist er nur an `werkzeug/dominoserver.py`, noch nie an einem echten
//! Server. Grundlage sind HCLs Beschreibung der Schnittstelle (Version 1.0.2) und das, was andere an echten Servern sahen.
//!
//! Drei Dinge sind anders als sonst. Domino meldet neue Mails nicht von selbst, darum fragt die `Wache` nach, siehe `bestand`.
//! Eine Mail geht immer fertig verpackt (MIME) hinaus, denn Umlaute in JSON kommen in manchen Versionen kaputt an.
//! Und endgültig löschen lässt sich hier nichts.

mod ausweis;
mod bestand;
mod kalender;
mod suchen;

use crate::{
    Ausgang, Brief, Eintrag, Erg, Fehler, Meldung, Ordner, Person, Raum, Server, Spanne, Stueck, Treffer, Wache, Zweite, baum,
    ews::{GeteilteOrdner, Horcht, wachen},
    imap::{brief, name_und_anmeldung, schreiben},
    mehrere::Mehrere,
    netz::{Adresse, Frage, Geheim, Leitung},
    ruhe,
    termin::{Details, Tun},
    tresor::Zugang,
    verzeichnis::Ich,
    zeit::{Zone, jetzt},
};
pub use ausweis::merken_in;
use ausweis::{MitAusweis, Schluessel};
use base64::prelude::*;
use bestand::{Fach, Gelernt, NEUESTE, Stand, Zeile, faecher, mensch, ordnen, wahr, zeilen};
use deskpulse_kern::{
    datum::Datum,
    mail::{Art, Fahne, Filter, Reihe, Sortierung, Tat, Wer},
    t, tf,
};
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    sync::{Arc, Mutex, MutexGuard, PoisonError, Weak},
    time::{Duration, Instant},
};

/// So steht es in der Adresse eines Zugangs.
pub const DOMINO: &str = "domino://";
const PIM: &str = "/api/pim-v1";

/// So heißen die Ordner, die jedes Postfach hat, auch in der App.
const EINGANG: &str = "($Inbox)";
const ENTWUERFE: &str = "($Drafts)";
const GESENDET: &str = "($Sent)";
const PAPIERKORB: &str = "($SoftDeletions)";
const JUNK: &str = "($JunkMail)";

/// Mehr Mails fasst eine Anfrage nicht an.
const VIELE: usize = 100;
/// So viele Zeilen kommen mit einer Liste. Danach fragt die App weiter.
const SEITE: usize = 10_000;
/// Dauert die kleine Liste länger, hat der Server gerade zu viel zu tun.
const LANGSAM: Duration = Duration::from_secs(2);
/// So lange ist eine Liste frisch genug, um nicht gleich noch einmal zu fragen.
const FRISCH: Duration = Duration::from_secs(5);
const FRISCH_SONST: Duration = Duration::from_secs(30);
/// Die ganze Liste kommt höchstens so oft, auch wenn jemand dauernd das Fenster wechselt.
const VORN: Duration = Duration::from_secs(60);
/// Was die App beim Laden der Mails lernt, meldet sie gesammelt.
const GELERNT: Duration = Duration::from_secs(10);

fn text<'a>(v: &'a Value, name: &str) -> &'a str {
    v[name].as_str().unwrap_or("")
}

fn liste(v: &Value) -> &[Value] {
    v.as_array().map_or(&[], |a| a)
}

/// JSON ohne ein einziges Zeichen außerhalb von ASCII. So kann unterwegs niemand die Umlaute falsch lesen.
fn ascii(v: &Value) -> String {
    let mut aus = String::new();
    for c in v.to_string().chars() {
        if c.is_ascii() {
            aus.push(c);
        } else {
            c.encode_utf16(&mut [0; 2]).iter().for_each(|u| aus += &format!("\\u{u:04x}"));
        }
    }
    aus
}

fn api_aus() -> Fehler {
    let satz = t!("Die Domino REST API ist auf diesem Server aus oder nicht erreichbar. Der Domino-Admin muss sie einschalten.");
    Fehler::Fehlt(satz.into())
}

fn gesperrt() -> Fehler {
    Fehler::Fehlt(t!("Dein Admin hat Mails und Kalender für die REST API nicht freigegeben.").into())
}

fn umgeleitet(ziel: &str) -> Fehler {
    let wohin = Adresse::lesen(ziel).map_or(String::new(), |a| a.host);
    Fehler::Unsicher(tf!("Der Server schickt weiter zu {}.", wohin))
}

fn weg() -> Fehler {
    Fehler::Fehlt(t!("Diese Mail gibt es nicht mehr.").into())
}

fn ordner_weg() -> Fehler {
    Fehler::Fehlt(t!("Den Ordner gibt es nicht mehr.").into())
}

fn nie_endgueltig() -> Fehler {
    Fehler::Fehlt(t!("Die Domino REST API löscht nichts endgültig. Domino leert den Papierkorb nach einiger Zeit selbst.").into())
}

/// Die Antwort auf das Senden ging verloren. Die App sagt dann nicht, die Mail sei nicht gesendet.
pub fn vielleicht_gesendet() -> &'static str {
    t!("Vielleicht ist die Mail schon hinaus. Sieh unter „Gesendete Elemente“ nach, bevor du sie noch einmal schickst.")
}

pub fn schon_abgelehnt() -> &'static str {
    t!("Dieses Passwort hat der Server schon abgelehnt. War nur dein Konto gesperrt, versuch es noch einmal.")
}

fn nicht_deins() -> Fehler {
    Fehler::Fehlt(t!("Dieses Postfach ist auf dem Domino-Server nicht für dich freigegeben.").into())
}

/// Für Adressen im Netz: alles außer Buchstaben und Ziffern als `%xx`.
fn maskiert(s: &str) -> String {
    let je =
        |b: u8| if b.is_ascii_alphanumeric() || b"-._~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") };
    s.bytes().map(je).collect()
}

/// Was der Server nicht wollte, in Worten.
fn grund(status: u32, ziel: &str, inhalt: &[u8]) -> Fehler {
    let v: Option<Value> = serde_json::from_slice(inhalt).ok();
    match (status, v) {
        (300..=399, _) => umgeleitet(ziel),
        (401, _) => Fehler::Anmeldung,
        (403, _) => gesperrt(),
        (404, Some(_)) => Fehler::Fehlt(t!("Das gibt es auf dem Server nicht mehr.").into()),
        (404, None) => api_aus(),
        (413, _) => Fehler::Fehlt(t!("Das ist größer, als der Server erlaubt.").into()),
        (429 | 500.., _) => Fehler::Netz(tf!("Der Server ist gerade nicht erreichbar ({status})."; status)),
        (s, v) => {
            let satz = v.map_or(String::new(), |v| text(&v, "message").chars().take(300).collect());
            Fehler::Abgelehnt(s.to_string(), satz)
        }
    }
}

/// Eine Mail heißt nach ihrer Nummer und dem Ordner, denn in Notes kann sie in mehreren zugleich liegen.
fn zerlegt(id: &str) -> Erg<(&str, &str)> {
    let (unid, ordner) = id.split_once('.').ok_or_else(weg)?;
    if unid.is_empty() || !unid.bytes().all(|b| b.is_ascii_alphanumeric()) { Err(weg()) } else { Ok((unid, ordner)) }
}

fn kennung(v: &Value) -> Erg<String> {
    [text(&v["@meta"], "unid"), text(v, "unid"), text(v, "@unid"), text(v, "id")]
        .into_iter()
        .find(|u| !u.is_empty() && u.bytes().all(|b| b.is_ascii_alphanumeric()))
        .map(String::from)
        .ok_or_else(|| Fehler::Antwort(t!("keine Kennung zur Mail").into()))
}

/// HCL nennt zwei Arten, die rohe Mail zu schicken: wie sie ist oder in Base64.
fn mime(roh: Vec<u8>) -> Erg<Vec<u8>> {
    // In der rohen Mail steht im Kopf immer ein Doppelpunkt, in Base64 nie.
    if roh.iter().take(2000).any(|b| *b == b':') {
        return Ok(roh);
    }
    let dicht: Vec<u8> = roh.into_iter().filter(|b| !b.is_ascii_whitespace() && *b != b'"').collect();
    BASE64_STANDARD.decode(dicht).ok().filter(|m| !m.is_empty()).ok_or_else(|| Fehler::Antwort(t!("eine leere Mail").into()))
}

/// Was sich alle Leitungen zum selben Postfach teilen.
struct Gemeinsam {
    schluessel: Option<Arc<Schluessel>>,
    /// Die Adresse eines geteilten Postfachs. Ohne ist es das eigene.
    postfach: Option<String>,
    /// So heißt der Zugang zum Adressbuch. Leer heißt: keins.
    buch_name: String,
    buch: Mutex<suchen::Buch>,
    volltext: Mutex<suchen::Volltext>,
    kalender: Mutex<kalender::Kalender>,
    stand: Mutex<Stand>,
    /// Wer gerade eine Liste holt. Zwei zugleich nützten niemandem.
    holt: Mutex<()>,
    /// Wer gerade etwas ändert.
    aendert: Mutex<()>,
}

/// Verbindet sich die App neu, macht sie da weiter, wo sie war.
static OFFEN: Mutex<Vec<Weak<Gemeinsam>>> = Mutex::new(vec![]);

fn auf<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Solange es das gibt, gilt keine Liste, die in dieser Zeit gefragt wurde oder ankommt.
struct Laeuft<'a>(&'a Gemeinsam, #[allow(dead_code)] MutexGuard<'a, ()>);

impl<'a> Laeuft<'a> {
    fn neu(g: &'a Gemeinsam) -> Self {
        let zu = auf(&g.aendert);
        auf(&g.stand).tat_beginnt();
        Self(g, zu)
    }
}

impl Drop for Laeuft<'_> {
    fn drop(&mut self) {
        auf(&self.0.stand).tat_fertig();
    }
}

pub struct Domino {
    leitung: Box<dyn Leitung>,
    /// Eine eigene, denn das Adressbuch braucht ein anderes Recht.
    buch: Option<Box<dyn Leitung>>,
    g: Arc<Gemeinsam>,
    zone: Zone,
    ich: Ich,
    /// Daran arbeitet der Mensch. Die anderen Leitungen laufen im Hintergrund.
    haupt: bool,
    /// Die letzte Antwort hieß „zu viel“ oder „gerade nicht“.
    gebremst: bool,
    /// Es kam überhaupt eine Antwort.
    beantwortet: bool,
}

fn ziel_von(z: &Zugang) -> Erg<(Adresse, &str)> {
    let ganz = z.adresse.strip_prefix(DOMINO).unwrap_or(&z.adresse);
    let (host, dazu) = ganz.split_once('?').unwrap_or((ganz, ""));
    Ok((Adresse::lesen(&format!("https://{}", host.trim_end_matches('/')))?, dazu))
}

/// Jemand gibt den Zugang gerade selbst ein.
pub fn einrichten(z: &Zugang, zone: Zone) -> Erg<(Domino, Ich)> {
    Schluessel::neu(ziel_von(z)?.0, name_und_anmeldung(&z.name).1, &z.geheim).von_hand()?;
    anmelden(z, zone)
}

pub fn anmelden(z: &Zugang, zone: Zone) -> Erg<(Domino, Ich)> {
    let (ziel, dazu) = ziel_von(z)?;
    let (name, login) = name_und_anmeldung(&z.name);
    let (mut d, mut ich) = anmelden_bei(ziel, login, &z.geheim, &suchen::buch_aus(dazu), zone, true)?;
    if !name.is_empty() && name != login {
        ich.name = name.into();
        d.ich = ich.clone();
    }
    Ok((d, ich))
}

/// Was andere Leitungen zu diesem Postfach schon wissen, oder etwas Neues.
fn gemeinsam(schluessel: Arc<Schluessel>, postfach: Option<String>, buch: &str, weiter: bool) -> Arc<Gemeinsam> {
    let mut offen = auf(&OFFEN);
    offen.retain(|w| w.strong_count() > 0);
    let gleich = |g: &Arc<Gemeinsam>| {
        g.postfach == postfach && g.buch_name == buch && g.schluessel.as_ref().is_some_and(|s| s.gleich(&schluessel))
    };
    if let Some(g) = offen.iter().filter_map(Weak::upgrade).find(|g| weiter && gleich(g)) {
        return g;
    }
    let g = Arc::new(Gemeinsam { postfach, buch_name: buch.into(), ..Gemeinsam::neu(Some(schluessel)) });
    if weiter {
        offen.push(Arc::downgrade(&g));
    }
    g
}

/// `weiter`: Mit dem, was eine frühere Verbindung schon weiß.
pub(crate) fn anmelden_bei(
    ziel: Adresse,
    name: &str,
    geheim: &Geheim,
    buch: &str,
    zone: Zone,
    weiter: bool,
) -> Erg<(Domino, Ich)> {
    let neu = Arc::new(Schluessel::neu(ziel, name, geheim));
    let g = gemeinsam(neu, None, buch, weiter);
    let mut d = Domino::zu(g, zone)?;
    d.haupt = true;
    d.ich = d.wer_bin_ich(name)?;
    // Ohne Postfach nützt die schönste Anmeldung nichts. Das soll schon beim Einrichten auffallen.
    zeilen(&d.frage("/inbox?count=1")?, EINGANG, zone)?;
    let ich = d.ich.clone();
    Ok((d, ich))
}

impl Gemeinsam {
    fn neu(schluessel: Option<Arc<Schluessel>>) -> Self {
        Self {
            schluessel,
            postfach: None,
            buch_name: String::new(),
            buch: Mutex::default(),
            volltext: Mutex::default(),
            kalender: Mutex::default(),
            stand: Mutex::default(),
            holt: Mutex::new(()),
            aendert: Mutex::new(()),
        }
    }
}

impl Domino {
    fn neu(leitung: Box<dyn Leitung>, g: Arc<Gemeinsam>, zone: Zone) -> Self {
        Self {
            leitung,
            buch: None,
            g,
            zone,
            ich: Ich { name: String::new(), adresse: String::new() },
            haupt: false,
            gebremst: false,
            beantwortet: false,
        }
    }

    fn zu(g: Arc<Gemeinsam>, zone: Zone) -> Erg<Self> {
        let s = g.schluessel.clone().ok_or(Fehler::Anmeldung)?;
        Ok(Self::neu(Box::new(MitAusweis::neu(s)), g, zone))
    }

    /// Öffnet geteilte Postfächer mit derselben Anmeldung.
    pub fn geteilt_oeffnen(&self) -> impl Fn(&str) -> Erg<Self> + use<> {
        let (s, zone, haupt, ich) = (self.g.schluessel.clone(), self.zone, self.haupt, self.ich.clone());
        move |adresse| {
            let s = s.clone().ok_or(Fehler::Anmeldung)?;
            let mut d = Self::zu(gemeinsam(s, Some(adresse.to_lowercase()), "", true), zone)?;
            (d.haupt, d.ich) = (haupt, ich.clone());
            Ok(d)
        }
    }

    /// Der Pfad eines Aufrufs. Bei einem geteilten Postfach steht dabei, welches gemeint ist.
    fn pim(&self, pfad: &str) -> String {
        match &self.g.postfach {
            Some(p) => format!("{PIM}{pfad}{}mailboxid={}", if pfad.contains('?') { '&' } else { '?' }, maskiert(p)),
            None => format!("{PIM}{pfad}"),
        }
    }

    /// Bei einem geteilten Postfach heißt ein Nein: nicht freigegeben. Der Rest der REST API geht ja.
    fn nein(&self, status: u32, ziel: &str, inhalt: &[u8]) -> Fehler {
        if status == 403 && self.g.postfach.is_some() { nicht_deins() } else { grund(status, ziel, inhalt) }
    }

    fn stand(&self) -> MutexGuard<'_, Stand> {
        auf(&self.g.stand)
    }

    fn wer_bin_ich(&mut self, login: &str) -> Erg<Ich> {
        let v = match self.ruf("GET", "/api/v1/userinfo", None) {
            // Mit dem Recht nur für Mails darf man das vielleicht nicht fragen. Dann genügt, womit man sich anmeldet.
            Err(Fehler::Fehlt(_) | Fehler::Abgelehnt(..)) if login.contains('@') => Value::Null,
            v => v?,
        };
        let adresse = [text(&v, "email"), login].into_iter().find(|a| a.contains('@'));
        let adresse = adresse.ok_or_else(|| Fehler::Antwort(t!("keine Mailadresse zu diesem Konto").into()))?;
        let ganz = format!("{} {}", text(&v, "given_name"), text(&v, "family_name"));
        let name = [mensch(text(&v, "name")), ganz.trim().into(), adresse.into()].into_iter().find(|n| !n.is_empty());
        Ok(Ich { name: name.unwrap_or_default(), adresse: adresse.into() })
    }

    fn merken(&mut self, status: u32) {
        self.gebremst = matches!(status, 429 | 503);
        if self.gebremst {
            self.stand().takt.antwort(true);
            ruhe::verlangt(None);
        }
    }

    fn ruf(&mut self, verb: &str, pfad: &str, inhalt: Option<(&str, &str)>) -> Erg<Value> {
        (self.gebremst, self.beantwortet) = (false, false);
        let a = self.leitung.senden(&Frage { verb: Some(verb), pfad, inhalt, ..Frage::default() })?;
        self.beantwortet = true;
        self.merken(a.status);
        if !(200..300).contains(&a.status) {
            return Err(self.nein(a.status, &a.ziel, a.text.as_bytes()));
        }
        if verb != "GET" && a.text.trim().is_empty() {
            return Ok(Value::Null);
        }
        serde_json::from_str(&a.text).map_err(|_| Fehler::Antwort(t!("kein JSON").into()))
    }

    fn frage(&mut self, pfad: &str) -> Erg<Value> {
        self.ruf("GET", &self.pim(pfad), None)
    }

    fn tun(&mut self, verb: &str, pfad: &str, was: &Value) -> Erg<Value> {
        self.ruf(verb, &self.pim(pfad), Some(("application/json", &ascii(was))))
    }

    fn roh(&mut self, unid: &str) -> Erg<Vec<u8>> {
        self.gebremst = false;
        let pfad = self.pim(&format!("/message/{unid}/mime"));
        let (s, d) =
            self.leitung.laden(&Frage { pfad: &pfad, kopf: "Accept: text/base64, text/plain\r\n", ..Frage::default() })?;
        self.merken(s);
        match s {
            200..=299 => mime(d),
            404 if serde_json::from_slice::<Value>(&d).is_ok() => Err(weg()),
            _ => Err(self.nein(s, "", &d)),
        }
    }

    // Listen

    /// Alle Zeilen, auch wenn der Server sie in mehreren Stücken schickt.
    fn alle_zeilen(&mut self, pfad: &str, mehr: &str, ordner: &str) -> Erg<Vec<Zeile>> {
        let mut aus: Vec<Zeile> = vec![];
        let mut ab = 0;
        loop {
            let ueber = if ab == 0 { String::new() } else { format!("&skip={ab}") };
            let v = self.frage(&format!("{pfad}?count={SEITE}{mehr}{ueber}"))?;
            aus.extend(zeilen(&v, ordner, self.zone)?);
            let kam = liste(&v).len();
            if kam < SEITE {
                break;
            }
            ab += kam;
        }
        let mut da = HashSet::new();
        aus.retain(|z| da.insert(z.unid.clone()));
        Ok(ordnen(aus))
    }

    /// Bringt den Posteingang auf den neuesten Stand. Was jemand währenddessen ändert, macht keine alte Liste rückgängig.
    fn auffrischen(&mut self, ganz: bool) -> Erg<()> {
        let g = self.g.clone();
        let beginn = Instant::now();
        let _zu = auf(&g.holt);
        let mut ganz = {
            let s = self.stand();
            // In der Zwischenzeit war schon jemand fragen.
            if if ganz { s.ganz } else { s.gefragt }.is_some_and(|w| w >= beginn) {
                return Ok(());
            }
            ganz || s.eingang.is_none()
        };
        for _ in 0..4 {
            let vorher = self.stand().vorher();
            if ganz {
                let neu = self.alle_zeilen("/inbox", "&unread=true", EINGANG)?;
                let mut s = self.stand();
                if s.gilt(vorher) {
                    s.alle(neu);
                    return Ok(());
                }
            } else {
                let los = Instant::now();
                let v = self.frage(&format!("/inbox?column=$70&direction=des&count={NEUESTE}&unread=true"))?;
                let neu = zeilen(&v, EINGANG, self.zone)?;
                let mut s = self.stand();
                s.takt.antwort(los.elapsed() > LANGSAM);
                if s.gilt(vorher) {
                    ganz = s.neueste(neu);
                    if !ganz {
                        return Ok(());
                    }
                }
            }
        }
        // Es ändert gerade dauernd jemand etwas. Beim nächsten Mal klappt es.
        let schon = self.stand().eingang.is_some();
        if schon { Ok(()) } else { Err(Fehler::Netz(t!("Der Server antwortet nicht.").into())) }
    }

    fn eingang_holen(&mut self) -> Erg<()> {
        let g = self.g.clone();
        let frisch = {
            let s = self.stand();
            // Einen langsamen Server fragt nur die Wache.
            let genug = if s.takt.langsam() { s.takt.kurz() * 2 } else { FRISCH };
            s.eingang.is_some() && s.gefragt.is_some_and(|w| w.elapsed() < genug)
        };
        // Holt sie gerade schon jemand, wartet hier niemand darauf: Was sich ändert, meldet die Wache.
        let schon = self.stand().eingang.is_some() && g.holt.try_lock().is_err();
        if frisch || schon { Ok(()) } else { self.auffrischen(false) }
    }

    fn faecher_holen(&mut self) -> Erg<()> {
        let vorher = self.stand().vorher();
        let v = faecher(&self.frage("/labels?includeUnreadCount=true")?)?;
        let mut s = self.stand();
        if s.gilt(vorher) || s.faecher.is_none() {
            if s.faecher.as_ref().is_some_and(|(_, alt)| *alt != v) {
                s.neu += 1;
            }
            s.faecher = Some((Instant::now(), v));
        }
        let braucht = s.ungelesen.is_some();
        drop(s);
        if braucht { self.ungelesene_holen() } else { Ok(()) }
    }

    /// Listen eigener Ordner sagen nicht, was ungelesen ist. Die von allen Mails sagt es.
    fn ungelesene_holen(&mut self) -> Erg<()> {
        let g = self.g.clone();
        let _zu = auf(&g.holt);
        let vorher = self.stand().vorher();
        let v = self.alle_zeilen("/messages", "&unread=true", "")?;
        let neu: HashSet<String> = v.into_iter().filter(|z| !z.gelesen).map(|z| z.unid).collect();
        let mut s = self.stand();
        if s.gilt(vorher) || s.ungelesen.is_none() {
            s.ungelesen = Some(neu);
        }
        Ok(())
    }

    fn fach(&mut self, was: impl Fn(&Fach) -> bool) -> Erg<Option<Fach>> {
        if self.stand().faecher.is_none() {
            self.faecher_holen()?;
        }
        Ok(self.stand().faecher.iter().flat_map(|(_, f)| f).find(|f| was(f)).cloned())
    }

    /// Die Nummer, unter der Domino den Ordner beim Verschieben kennt.
    fn nummer(&mut self, ordner: &str) -> Erg<String> {
        self.fach(|f| f.id == ordner || f.sicht == ordner)?.map(|f| f.id).ok_or_else(ordner_weg)
    }

    fn eigener(&mut self, id: &str) -> Erg<Fach> {
        let fest = |f: &Fach| f.sicht.starts_with("($");
        match self.fach(|f| f.id == id)? {
            Some(f) if !fest(&f) => Ok(f),
            None if !id.starts_with("($") => Err(ordner_weg()),
            _ => Err(Fehler::Fehlt(t!("Diesen Ordner braucht das Postfach.").into())),
        }
    }

    fn liste_holen(&mut self, ordner: &str, immer: bool) -> Erg<()> {
        let da = self.stand().listen.get(ordner).is_some_and(|(w, _)| !immer || w.elapsed() < FRISCH_SONST);
        if !da {
            let pfad = if ordner == ENTWUERFE { "/drafts".into() } else { format!("/messages/{ordner}") };
            for versuch in 0..3 {
                let vorher = self.stand().vorher();
                let neu = self.alle_zeilen(&pfad, "", ordner)?;
                let mut s = self.stand();
                if s.gilt(vorher) || versuch == 2 {
                    let zahl = neu.len();
                    let vorher = s.listen.insert(ordner.into(), (Instant::now(), neu)).map_or(0, |(_, l)| l.len());
                    // Wie viele in den festen Ordnern liegen, sagt nur diese Liste. Die Wache meldet es weiter.
                    if ordner.starts_with('(') && zahl != vorher {
                        s.neu += 1;
                    }
                    break;
                }
            }
        }
        let mut s = self.stand();
        let braucht =
            s.ungelesen.is_none() && s.faecher.iter_mut().flat_map(|(_, f)| f.iter()).any(|f| f.id == ordner && f.ungelesen > 0);
        drop(s);
        if braucht {
            // Geht das nicht, sieht eben alles gelesen aus.
            let _ = self.ungelesene_holen();
        }
        Ok(())
    }

    // Lesen

    fn holen(&mut self, id: &str) -> Erg<(Vec<u8>, Brief)> {
        let (unid, ordner) = zerlegt(id)?;
        let ungelesen = self.stand().ist_ungelesen(unid);
        let roh = self.roh(unid)?;
        let mut b = brief::lesen(&roh, &[], id)?;
        // Fahne und heimliche Empfänger stehen nur hier. Ohne geht die Mail trotzdem auf.
        let felder = self.frage(&format!("/message/{unid}"));
        // Erst jetzt, denn beide Fragen könnten sie gelesen machen.
        if ungelesen {
            self.bleibt_ungelesen(unid, ordner == EINGANG)?;
        }
        let felder = match felder {
            Err(f @ (Fehler::Netz(_) | Fehler::Anmeldung)) => return Err(f),
            v => v.ok(),
        };
        if let Some(v) = &felder
            && ordner != ENTWUERFE
        {
            b.einladung = self.einladung(v);
        }
        if let Some(v) = &felder
            && ordner == ENTWUERFE
        {
            let bcc = liste(&v["bccto"]).iter().filter_map(Value::as_str);
            b.bcc = bcc.map(|a| Wer { name: String::new(), adresse: a.into() }).collect();
        }
        let m = brief::zerlegen(&roh)?;
        let k = m.root().headers();
        let wer = brief::leute(k.from())
            .into_iter()
            .next()
            .map_or(String::new(), |w| if w.name.is_empty() { w.adresse } else { w.name });
        let (mut s, vorher) = {
            let s = self.stand();
            let g = s.gelernt.get(unid).cloned();
            (s, g)
        };
        let fahne = match &felder {
            // Beides kommt laut Beobachtung erst dazu, wenn eine Fahne da ist.
            Some(v) => {
                let an = |n: &str| wahr(&v[n]) || matches!(text(v, n), "2") || v[n].as_u64() == Some(2);
                if an("FollowUpStatus") || an("quickFlagStatus") { Fahne::Offen(None) } else { Fahne::Keine }
            }
            None => vorher.as_ref().map_or(Fahne::Keine, |g| g.fahne),
        };
        s.lernen(
            unid,
            Gelernt {
                von: wer,
                betreff: k.subject().unwrap_or("").trim().into(),
                vorschau: brief::vorschau(&m),
                fahne,
                anhang: !b.anhaenge.is_empty(),
                beantwortet: vorher.is_some_and(|g| g.beantwortet),
            },
        );
        for w in b.an.iter().chain(&b.cc).chain(&brief::leute(k.from())).filter(|w| w.adresse.contains('@')) {
            let name = if w.name.is_empty() { &w.adresse } else { &w.name };
            s.leute.insert(w.adresse.to_lowercase(), name.clone());
        }
        drop(s);
        drop(m);
        Ok((roh, b))
    }

    /// Eine Mail zu holen, sollte sie nicht gelesen machen. Ob sich der Server daran hält, prüft die App an der ersten
    /// ungelesenen. Tut er es nicht, setzt sie danach jedes Mal zurück, was niemand gelesen hat.
    fn bleibt_ungelesen(&mut self, unid: &str, eingang: bool) -> Erg<()> {
        let weiss = self.stand().lesen_markiert;
        let markiert = match weiss {
            Some(m) => m,
            None if !eingang => return Ok(()),
            None => {
                let vorher = self.stand().vorher();
                let da = self.alle_zeilen("/inbox", "&unread=true", EINGANG)?;
                let Some(z) = da.iter().find(|z| z.unid == unid) else { return Ok(()) };
                let mut s = self.stand();
                if !s.gilt(vorher) {
                    return Ok(());
                }
                s.lesen_markiert = Some(z.gelesen);
                z.gelesen
            }
        };
        if !markiert {
            return Ok(());
        }
        let g = self.g.clone();
        let _l = Laeuft::neu(&g);
        // Vielleicht hat sie inzwischen wirklich jemand gelesen.
        if self.stand().ist_ungelesen(unid) {
            self.tun("PATCH", "/messages", &json!({"unreadOn": [unid]}))?;
        }
        Ok(())
    }

    // Ändern

    /// Ein Schritt für höchstens `VIELE` Mails. Lehnt der Server alle ab, weil eine fehlt, geht jede einzeln.
    fn eigenschaft(&mut self, unids: &[&str], was: &str) -> Vec<Erg<()>> {
        match self.tun("PATCH", "/messages", &json!({ was: unids })) {
            Ok(_) => vec![Ok(()); unids.len()],
            Err(Fehler::Fehlt(_) | Fehler::Abgelehnt(..)) if unids.len() > 1 => {
                unids.iter().flat_map(|u| self.eigenschaft(&[u], was)).collect()
            }
            Err(Fehler::Fehlt(s)) if s == t!("Das gibt es auf dem Server nicht mehr.") => vec![Err(weg()); unids.len()],
            Err(f) => vec![Err(f); unids.len()],
        }
    }

    fn schieben(&mut self, unids: &[&str], nummer: &str) -> Vec<Erg<()>> {
        match self.tun("PATCH", &format!("/messages/{nummer}"), &json!({"move": unids})) {
            Ok(v) => {
                let einzeln: Vec<&Value> = ["movedIds", "addedIds"].iter().flat_map(|n| liste(&v[*n])).collect();
                let je = |u: &&str| match einzeln.iter().find(|e| text(e, "unid").eq_ignore_ascii_case(u)) {
                    Some(e) if e["statusCode"].as_u64().is_some_and(|s| s >= 300) => Err(weg()),
                    _ => Ok(()),
                };
                unids.iter().map(je).collect()
            }
            Err(f) => vec![Err(f); unids.len()],
        }
    }

    fn mails_aendern(&mut self, ids: &[String], tat: Tat, ziel: &str) -> Erg<Vec<Erg<Option<String>>>> {
        let ziel_nummer = match tat {
            Tat::Weg => return Err(nie_endgueltig()),
            Tat::Kategorie(..) => return Err(Fehler::Fehlt(t!("Kategorien gehen bei Domino noch nicht.").into())),
            Tat::Nach(_) | Tat::Junk(..) => match ziel {
                PAPIERKORB => None,
                ENTWUERFE | GESENDET => return Err(Fehler::Fehlt(t!("In diesen Ordner legt nur Domino selbst Mails.").into())),
                _ => Some(self.nummer(ziel)?),
            },
            _ => None,
        };
        let g = self.g.clone();
        let _l = Laeuft::neu(&g);
        let mut aus: Vec<Erg<Option<String>>> = vec![Ok(None); ids.len()];
        // Was aus dem Papierkorb kommt, muss erst wieder heraus.
        let (mut sonst, mut korb) = (vec![], vec![]);
        for (i, id) in ids.iter().enumerate() {
            match zerlegt(id) {
                Ok((u, PAPIERKORB)) => korb.push((i, u, PAPIERKORB)),
                Ok((u, o)) => sonst.push((i, u, o)),
                Err(f) => aus[i] = Err(f),
            }
        }
        for (alle, im_korb) in [(sonst, false), (korb, true)] {
            for teil in alle.chunks(VIELE) {
                let unids: Vec<&str> = teil.iter().map(|(_, u, _)| *u).collect();
                let r = match (tat, &ziel_nummer) {
                    (Tat::Gelesen(ja), _) => self.eigenschaft(&unids, if ja { "unreadOff" } else { "unreadOn" }),
                    (Tat::Fahne(f), _) => {
                        self.eigenschaft(&unids, if matches!(f, Fahne::Offen(_)) { "quickFlagOn" } else { "quickFlagOff" })
                    }
                    (_, None) if im_korb => vec![Ok(()); unids.len()],
                    (_, None) => self.eigenschaft(&unids, "softDeleteOn"),
                    (_, Some(n)) if im_korb => {
                        let zurueck = self.eigenschaft(&unids, "softDeleteOff");
                        if ziel == EINGANG {
                            zurueck
                        } else {
                            let dann = self.schieben(&unids, n);
                            zurueck.into_iter().zip(dann).map(|(a, b)| a.and(b)).collect()
                        }
                    }
                    (_, Some(n)) => self.schieben(&unids, n),
                };
                let mut s = self.stand();
                for ((i, u, von), r) in teil.iter().zip(r) {
                    aus[*i] = r.map(|()| match tat {
                        Tat::Gelesen(ja) => {
                            s.gelesen(u, von, ja);
                            None
                        }
                        Tat::Fahne(f) => {
                            if let Some(g) = s.gelernt.get_mut(*u) {
                                g.fahne = if matches!(f, Fahne::Offen(_)) { Fahne::Offen(None) } else { Fahne::Keine };
                            }
                            None
                        }
                        _ => {
                            s.verschoben(u, von, ziel);
                            Some(format!("{u}.{ziel}")).filter(|n| n != &ids[*i])
                        }
                    });
                }
            }
        }
        Ok(aus)
    }

    /// Legt alles aus dem Ordner in den Papierkorb und nimmt ihn dann weg. Von allein ließe Domino die Mails ohne Ordner zurück.
    fn ordner_aufloesen(&mut self, id: &str) -> Erg<()> {
        self.eigener(id)?;
        let kinder: Vec<String> = self
            .stand()
            .faecher
            .iter()
            .flat_map(|(_, f)| f)
            .filter(|f| f.eltern.as_deref() == Some(id))
            .map(|f| f.id.clone())
            .collect();
        for k in kinder {
            self.ordner_aufloesen(&k)?;
        }
        let ids: Vec<String> =
            self.alle_zeilen(&format!("/messages/{id}"), "", id)?.into_iter().map(|z| format!("{}.{id}", z.unid)).collect();
        self.mails_aendern(&ids, Tat::Nach(0), PAPIERKORB)?.into_iter().collect::<Erg<Vec<_>>>()?;
        self.ruf("DELETE", &self.pim(&format!("/label/{id}?documentdeletion=NONE")), None)?;
        let mut s = self.stand();
        s.listen.remove(id);
        s.faecher.iter_mut().for_each(|(_, f)| f.retain(|f| f.id != id));
        Ok(())
    }

    // Schreiben

    fn hinaus(&mut self, a: &Ausgang, senden: bool) -> Erg<()> {
        if self.g.postfach.is_some() {
            return Err(Fehler::Fehlt(t!("Im Namen eines geteilten Postfachs schreibt DeskPulse bei Domino noch nicht.").into()));
        }
        if a.postfach.as_ref().is_some_and(|p| !p.eq_ignore_ascii_case(&self.ich.adresse)) {
            return Err(Fehler::Fehlt(t!("Mit diesem Absender darfst du nicht senden.").into()));
        }
        if senden && a.spaeter.is_some_and(|z| z > jetzt(self.zone)) {
            return Err(Fehler::Fehlt(t!("Dieser Server kann Mails nicht später senden.").into()));
        }
        if senden && a.betreff.trim().is_empty() {
            return Err(Fehler::Fehlt(t!("Domino verschickt keine Mail ohne Betreff.").into()));
        }
        // Alles, was fehlschlagen kann, kommt vor dem Senden.
        let alt = match &a.auf {
            Some((id, _)) => {
                let (unid, _) = zerlegt(id)?;
                let wann = self.stand().eingang_von(unid).map_or(String::new(), |z| z.als_utc(self.zone));
                Some((self.roh(unid)?, wann))
            }
            None => None,
        };
        let auf_ = alt.as_ref().map(|(roh, wann)| schreiben::Auf { roh, eingang: wann.clone() });
        let von = Wer { name: self.ich.name.clone(), adresse: self.ich.adresse.clone() };
        let mail = schreiben::mime(a, &von, auf_.as_ref(), false, self.zone)?;
        let leute = |l: &[String]| json!(l.iter().map(|a| a.trim()).collect::<Vec<_>>());
        // Domino schickt an die Leute aus dem Entwurf, nicht an die aus der Mail. So sieht auch niemand die heimlichen.
        // Betreff und Text stehen gleich darauf in der fertigen Mail.
        let huelle = json!({
            "from": self.ich.adresse, "to": leute(&a.an), "copyto": leute(&a.cc), "bccto": leute(&a.bcc),
            "subject": a.betreff.trim().chars().filter(char::is_ascii).collect::<String>(),
            "body": {"message": "", "content-type": "text/plain", "encoding": "Base64"},
        });
        let unid = kennung(&self.tun("POST", "/message", &huelle)?)?;
        let ziel = format!("{PIM}/message/{unid}/mime{}", if senden { "?send=true" } else { "" });
        if let Err(f) = self.ruf("PUT", &ziel, Some(("text/base64", &BASE64_STANDARD.encode(&mail)))) {
            // Riss die Verbindung ab, kann sie trotzdem unterwegs sein. Dann bleibt alles, wie es ist, und niemand sendet noch einmal.
            if !matches!(f, Fehler::Netz(_) | Fehler::Antwort(_)) || !senden {
                let _ = self.eigenschaft(&[&unid], "softDeleteOn");
            }
            // Eine Antwort, die niemand versteht, ist auch keine Absage.
            self.stand().listen.clear();
            let ungewiss = senden && matches!(f, Fehler::Netz(_) | Fehler::Antwort(_));
            return Err(if ungewiss { Fehler::Fehlt(vielleicht_gesendet().into()) } else { f });
        }
        // Ab hier ist sie hinaus oder gesichert. Klappt der Rest nicht, bleibt nur der alte Entwurf liegen.
        if let Some(alt) = &a.alt {
            let _ = self.aendern(alt, Tat::Nach(0), PAPIERKORB);
        }
        let mut s = self.stand();
        for o in [ENTWUERFE, GESENDET] {
            s.listen.remove(o);
        }
        if senden
            && let Some((id, _)) = &a.auf
            && let Some(g) = zerlegt(id).ok().and_then(|(u, _)| s.gelernt.get_mut(u))
        {
            g.beantwortet = true;
            s.gelernt_neu = true;
        }
        Ok(())
    }
}

impl Horcht for Domino {
    fn horchen(&mut self, melden: &mut dyn FnMut(Meldung) -> bool) -> Erg<()> {
        let (geweckt, mut vorn) = (ruhe::geweckt(), ruhe::vorn());
        let alt = self.stand().ganz.is_none_or(|w| w.elapsed() > VORN);
        self.auffrischen(alt)?;
        let mut gemeldet = self.stand().neu;
        let mut gesammelt = Instant::now();
        if !melden(Meldung::Steht) {
            return Ok(());
        }
        loop {
            std::thread::sleep(Duration::from_millis(500));
            if geweckt != ruhe::geweckt() {
                return Ok(());
            }
            let nach_vorn = std::mem::replace(&mut vorn, ruhe::vorn()) != vorn;
            if ruhe::rest().is_zero() || nach_vorn {
                let (ganz, kurz, ordner) = {
                    let s = self.stand();
                    let seit = |w: Option<Instant>| w.map_or(Duration::MAX, |w| w.elapsed());
                    let ganz = seit(s.ganz) >= s.takt.lang() || nach_vorn && seit(s.ganz) >= VORN;
                    let kurz = seit(s.gefragt) >= s.takt.kurz() || nach_vorn && seit(s.gefragt) >= FRISCH;
                    (ganz, kurz, s.faecher.as_ref().is_some_and(|(w, _)| w.elapsed() >= s.takt.lang()))
                };
                let mut r = if ganz || kurz { self.auffrischen(ganz) } else { Ok(()) };
                if ordner && r.is_ok() {
                    r = self.faecher_holen();
                }
                match r {
                    // Der Server ist nur überlastet. Die Abstände sind schon länger.
                    Err(Fehler::Netz(_)) if self.gebremst => {}
                    r => r?,
                }
            }
            let neu = {
                let mut s = self.stand();
                let gelernt = s.gelernt_neu && gesammelt.elapsed() >= GELERNT;
                if gelernt {
                    (s.gelernt_neu, gesammelt) = (false, Instant::now());
                }
                gelernt || std::mem::replace(&mut gemeldet, s.neu) != gemeldet
            };
            if neu && !melden(Meldung::Mails) {
                return Ok(());
            }
        }
    }
}

impl Server for Domino {
    fn version(&self) -> String {
        t!("HCL Domino REST API (Versuch)").into()
    }

    fn rechner(&self) -> String {
        self.g.schluessel.as_ref().map_or(String::new(), |s| s.ziel.host.clone())
    }

    fn ordner(&mut self) -> Erg<Vec<Ordner>> {
        // Auf `/labels` wartet man etwa zwei Sekunden. Das übernimmt sonst die Wache.
        let alt = {
            let s = self.stand();
            s.faecher.as_ref().is_none_or(|(w, _)| w.elapsed() > s.takt.lang() * 2)
        };
        if alt {
            self.faecher_holen()?;
        }
        let s = self.stand();
        let fest = |id: &str, name: &str, art, (gesamt, ungelesen)| {
            (Ordner { id: id.into(), name: name.into(), art, tiefe: 0, gesamt, ungelesen }, None)
        };
        let da: Vec<&Fach> = s.faecher.iter().flat_map(|(_, f)| f).collect();
        let eingang = match &s.eingang {
            Some(e) => (e.len(), e.iter().filter(|z| !z.gelesen).count()),
            None => da.iter().find(|f| f.sicht == EINGANG).map_or((0, 0), |f| (f.gesamt, f.ungelesen)),
        };
        let zahl = |id: &str| (s.listen.get(id).map_or(0, |(_, l)| l.len()), 0);
        let mut flach = vec![
            fest(EINGANG, t!("Posteingang"), Art::Eingang, eingang),
            fest(ENTWUERFE, t!("Entwürfe"), Art::Entwuerfe, zahl(ENTWUERFE)),
            fest(GESENDET, t!("Gesendete Elemente"), Art::Gesendet, zahl(GESENDET)),
            fest(PAPIERKORB, t!("Gelöschte Elemente"), Art::Geloescht, zahl(PAPIERKORB)),
        ];
        for f in da {
            if f.sicht == JUNK {
                flach.push(fest(&f.id, t!("Junk-E-Mail"), Art::Junk, (f.gesamt, f.ungelesen)));
            } else if !f.sicht.starts_with('(') {
                // Alles andere in Klammern sind Ansichten, die Notes für sich braucht. Darin liegt jede Mail noch einmal.
                let (o, _) = fest(&f.id, &f.name, Art::Eigen, (f.gesamt, f.ungelesen));
                flach.push((o, f.eltern.clone()));
            }
        }
        Ok(baum(flach))
    }

    fn mails(&mut self, ordner: &str, ab: usize, anzahl: usize) -> Erg<Stueck> {
        if ordner != EINGANG {
            self.liste_holen(ordner, ab == 0)?;
        } else if ab == 0 || self.stand().eingang.is_none() {
            self.eingang_holen()?;
        }
        let haupt = self.haupt;
        let mut s = self.stand();
        let mut bis = ab + anzahl;
        if ordner == EINGANG && haupt {
            s.umfang = s.umfang.max(bis);
            // Woanders kann sich auch weiter hinten etwas getan haben. Es liegt schon da, also kommt es gleich mit.
            if ab == 0 {
                bis = s.umfang;
            }
        }
        let alle = if ordner == EINGANG { s.eingang.as_ref() } else { s.listen.get(ordner).map(|(_, l)| l) };
        let alle = alle.map_or(&[][..], |l| l);
        let mails = alle.iter().skip(ab).take(bis - ab).map(|z| s.kopf(z, ordner, &self.ich.name)).collect();
        Ok(Stueck { mails, ende: bis >= alle.len() })
    }

    fn mails_sortiert(&mut self, ordner: &str, wie: Reihe, ab: usize, anzahl: usize) -> Erg<Stueck> {
        if wie == Reihe::default() {
            return self.mails(ordner, ab, anzahl);
        }
        if wie.1 == Filter::Fahne {
            // In der Liste steht keine Fahne, es fehlten also immer welche.
            return Err(Fehler::Fehlt(t!("Domino nennt in der Liste keine Fahnen.").into()));
        }
        if ordner == EINGANG {
            self.eingang_holen()?
        } else {
            self.liste_holen(ordner, ab == 0)?
        }
        let s = self.stand();
        let alle = if ordner == EINGANG { s.eingang.as_ref() } else { s.listen.get(ordner).map(|(_, l)| l) };
        let mut mails: Vec<_> = alle.into_iter().flatten().map(|z| s.kopf(z, ordner, &self.ich.name)).collect();
        mails.retain(|m| wie.1 != Filter::Ungelesen || !m.gelesen);
        match wie.0 {
            Sortierung::Neueste => {}
            Sortierung::Aelteste => mails.reverse(),
            Sortierung::Absender => mails.sort_by_cached_key(|m| m.von.to_lowercase()),
            Sortierung::Betreff => mails.sort_by_cached_key(|m| m.betreff.to_lowercase()),
        }
        let ende = ab + anzahl >= mails.len();
        Ok(Stueck { mails: mails.into_iter().skip(ab).take(anzahl).collect(), ende })
    }

    fn suchen(&mut self, text: &str, ordner: &[String], je: usize) -> Erg<Treffer> {
        self.mails_suchen(text, ordner, je)
    }

    fn hinweis(&mut self) -> Option<&'static str> {
        (self.buch_offen() == Some(false)).then(|| t!("Firmen-Adressbuch: nicht freigegeben"))
    }

    /// Nur für das Postfach, das diese Leitung schon öffnet, siehe `Mehrere::domino`.
    fn ordner_von(&mut self, _: &str) -> Erg<Vec<Ordner>> {
        self.ordner()
    }

    fn mail(&mut self, id: &str) -> Erg<Brief> {
        self.holen(id).map(|(_, b)| b)
    }

    fn zweite(&self) -> Option<Zweite> {
        let (g, zone, ich) = (self.g.clone(), self.zone, self.ich.clone());
        g.schluessel.as_ref()?;
        Some(Box::new(move || {
            let mut d = Self::zu(g, zone)?;
            d.ich = ich;
            Ok(Box::new(Mehrere::domino(d)))
        }))
    }

    fn wache(&self) -> Option<Wache> {
        let (g, zone) = (self.g.clone(), self.zone);
        g.schluessel.as_ref()?;
        let warten = |s| std::thread::sleep(ruhe::vor_neuem_versuch(s));
        Some(Box::new(move |melden| wachen(true, || Self::zu(g.clone(), zone), warten, melden)))
    }

    fn wache_geteilt(&self, _: &str, _: GeteilteOrdner) -> Option<Wache> {
        let (g, zone) = (self.g.clone(), self.zone);
        g.schluessel.as_ref()?;
        let warten = |s| std::thread::sleep(ruhe::vor_neuem_versuch(s));
        Some(Box::new(move |melden| wachen(false, || Self::zu(g.clone(), zone), warten, melden)))
    }

    fn mail_datei(&mut self, id: &str) -> Erg<Vec<u8>> {
        let (unid, _) = zerlegt(id)?;
        self.roh(unid)
    }

    fn anhang(&mut self, id: &str) -> Erg<Vec<u8>> {
        let (nr, mail) = id.split_once('/').ok_or_else(weg)?;
        brief::anhang(&self.mail_datei(mail)?, nr.parse().map_err(|_| weg())?)
    }

    fn aendern(&mut self, id: &str, tat: Tat, ziel: &str) -> Erg<Option<String>> {
        self.aendern_viele(&[id.into()], tat, ziel).pop().unwrap_or(Ok(None))
    }

    fn aendern_viele(&mut self, ids: &[String], tat: Tat, ziel: &str) -> Vec<Erg<Option<String>>> {
        self.mails_aendern(ids, tat, ziel).unwrap_or_else(|f| vec![Err(f); ids.len()])
    }

    fn senden(&mut self, mail: &Ausgang) -> Erg<()> {
        self.hinaus(mail, true)
    }

    fn entwurf(&mut self, mail: &Ausgang) -> Erg<()> {
        self.hinaus(mail, false)
    }

    fn alle_gelesen(&mut self, id: &str) -> Erg<()> {
        if id == EINGANG {
            self.auffrischen(true)?
        } else {
            self.liste_holen(id, true)?
        }
        let ids: Vec<String> = {
            let s = self.stand();
            let alle = if id == EINGANG { s.eingang.clone() } else { s.listen.get(id).map(|(_, l)| l.clone()) };
            let offen = alle.unwrap_or_default().into_iter().filter(|z| s.ist_ungelesen(&z.unid));
            offen.map(|z| format!("{}.{id}", z.unid)).collect()
        };
        self.mails_aendern(&ids, Tat::Gelesen(true), "")?.into_iter().collect::<Erg<Vec<_>>>().map(|_| ())
    }

    fn ordner_leeren(&mut self, _: &str) -> Erg<()> {
        Err(nie_endgueltig())
    }

    fn ordner_anlegen(&mut self, eltern: Option<&str>, _: Option<&str>, name: &str) -> Erg<()> {
        let name = name.trim();
        if name.is_empty() || name.contains(['\\', '|']) {
            return Err(Fehler::Fehlt(t!("Der Name darf weder leer sein noch \\ oder | enthalten.").into()));
        }
        let eltern = eltern.map(|e| self.eigener(e)).transpose()?.map(|f| f.id);
        let gibt = self.fach(|f| f.eltern == eltern && f.name.to_lowercase() == name.to_lowercase())?;
        if gibt.is_some() {
            return Err(Fehler::Fehlt(t!("Diesen Namen gibt es dort schon.").into()));
        }
        let mut was = json!({"DisplayName": name});
        if let Some(e) = &eltern {
            was["ParentId"] = json!(e);
        }
        let v = self.tun("POST", "/label", &was)?;
        let neu = text(&v, "FolderId").to_string();
        let heisst = text(&v, "DisplayName").rsplit('\\').next().unwrap_or("").to_string();
        self.stand().faecher = None;
        if !neu.is_empty() && neu.bytes().all(|b| b.is_ascii_alphanumeric()) && !heisst.is_empty() && heisst != name {
            // Manche Versionen lesen Umlaute falsch. Ein Ordner mit kaputtem Namen nützt niemandem, und leer ist er noch.
            self.ruf("DELETE", &self.pim(&format!("/label/{neu}?documentdeletion=NONE")), None)?;
            return Err(Fehler::Fehlt(t!("Dieser Domino-Server verträgt in Ordnernamen keine Umlaute.").into()));
        }
        Ok(())
    }

    fn ordner_umbenennen(&mut self, id: &str, name: &str) -> Erg<()> {
        let name = name.trim();
        self.eigener(id)?;
        if name.is_empty() || name.contains(['\\', '|']) {
            return Err(Fehler::Fehlt(t!("Der Name darf weder leer sein noch \\ oder | enthalten.").into()));
        }
        // Hier käme ein kaputter Name erst danach heraus, und dann ist der alte schon weg.
        if !name.is_ascii() {
            return Err(Fehler::Fehlt(t!("Umlaute in Ordnernamen gehen bei Domino nur beim Anlegen.").into()));
        }
        self.tun("PUT", &format!("/label/{id}"), &json!({"labelRenameTo": name}))?;
        self.stand().faecher = None;
        Ok(())
    }

    fn ordner_verschieben(&mut self, id: &str, ziel: &str) -> Erg<()> {
        if ziel == PAPIERKORB {
            return self.ordner_aufloesen(id);
        }
        self.eigener(id)?;
        let ziel = self.eigener(ziel).map_err(|_| Fehler::Fehlt(t!("Dorthin lässt sich der Ordner nicht legen.").into()))?;
        let mut hoch = Some(ziel.id.clone());
        while let Some(h) = hoch {
            if h == id {
                return Err(Fehler::Fehlt(t!("Dorthin lässt sich der Ordner nicht legen.").into()));
            }
            hoch = self.fach(|f| f.id == h)?.and_then(|f| f.eltern);
        }
        self.tun("PATCH", &format!("/label/{}", ziel.id), &json!({"move": [id]}))?;
        self.stand().faecher = None;
        Ok(())
    }

    fn ordner_loeschen(&mut self, id: &str) -> Erg<()> {
        self.ordner_aufloesen(id)
    }

    fn termine(&mut self, von: Datum, bis: Datum) -> Erg<Vec<Eintrag>> {
        self.termine_holen(von, bis)
    }

    fn termin(&mut self, id: &str) -> Erg<Details> {
        self.termin_holen(id)
    }

    fn termin_tun(&mut self, was: &Tun) -> Erg<()> {
        self.termin_aendern(was)
    }

    fn raeume(&mut self) -> Erg<Vec<Raum>> {
        Ok(vec![])
    }

    fn personen(&mut self, text: &str) -> Erg<Vec<Person>> {
        self.leute_suchen(text)
    }

    fn belegt(&mut self, _: &Raum, _: Datum, _: Datum) -> Erg<Vec<(Spanne, String)>> {
        Err(Fehler::Fehlt(t!("Dieses Postfach kennt keine Räume.").into()))
    }
}

#[cfg(test)]
mod tests;
