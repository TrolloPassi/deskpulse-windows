//! Was die App vom Postfach weiß. Domino meldet nichts von selbst und kennt keine Marke für Änderungen, also vergleicht
//! sie Listen: oft die neuesten Mails, selten alle. Alle Leitungen zum selben Postfach teilen sich diesen Bestand.

use super::{EINGANG, ENTWUERFE, GESENDET, liste, text};
use crate::{
    Erg, Fehler, Kopf,
    zeit::{Zeit, Zone, aus_utc},
};
use deskpulse_kern::{mail::Fahne, t};
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    time::{Duration, Instant},
};

/// So viele der neuesten Mails kommen mit der kleinen Frage.
pub(super) const NEUESTE: usize = 50;

/// Eine Zeile aus einer Liste.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Zeile {
    pub unid: String,
    pub von: String,
    pub betreff: String,
    pub eingang: Zeit,
    pub gelesen: bool,
    pub wichtig: bool,
}

/// Was erst die ganze Mail verrät. Die Listen von Domino nennen es nicht.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Gelernt {
    pub von: String,
    pub betreff: String,
    pub vorschau: String,
    pub fahne: Fahne,
    pub anhang: bool,
    pub beantwortet: bool,
}

/// Ein Ordner aus `/labels`.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Fach {
    pub id: String,
    /// Der Name der Sicht. Bei Unterordnern steht der ganze Weg darin, getrennt mit `\`.
    pub sicht: String,
    pub name: String,
    pub eltern: Option<String>,
    pub gesamt: usize,
    pub ungelesen: usize,
}

/// Die Abstände beim Nachfragen. Ist der Server langsam, werden sie doppelt so lang.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Takt {
    stufe: u32,
    schnell: u32,
}

impl Takt {
    pub fn kurz(self) -> Duration {
        Duration::from_secs((30 << self.stufe).min(300))
    }

    pub fn lang(self) -> Duration {
        Duration::from_secs((600 << self.stufe).min(3600))
    }

    pub fn langsam(self) -> bool {
        self.stufe > 0
    }

    pub fn antwort(&mut self, langsam: bool) {
        if langsam {
            *self = Self { stufe: (self.stufe + 1).min(4), schnell: 0 };
        } else if self.stufe > 0 {
            self.schnell += 1;
            if self.schnell >= 5 {
                *self = Self::default();
            }
        }
    }
}

#[derive(Default)]
pub(super) struct Stand {
    /// Der Posteingang, das Neueste zuerst. Nichts, solange ihn noch niemand geholt hat.
    pub eingang: Option<Vec<Zeile>>,
    /// Wann zuletzt überhaupt und wann zuletzt die ganze Liste kam.
    pub gefragt: Option<Instant>,
    pub ganz: Option<Instant>,
    pub listen: HashMap<String, (Instant, Vec<Zeile>)>,
    pub faecher: Option<(Instant, Vec<Fach>)>,
    /// Ungelesene außerhalb des Posteingangs, denn deren Listen sagen es nicht.
    pub ungelesen: Option<HashSet<String>>,
    pub gelernt: HashMap<String, Gelernt>,
    pub gelernt_neu: bool,
    /// Wer in geladenen Mails vorkam: Adresse und Name. Daraus kommen Vorschläge, wenn das Adressbuch zu ist.
    pub leute: HashMap<String, String>,
    /// Zählt eigene Änderungen, dazu die, auf deren Antwort noch jemand wartet.
    taten: u64,
    laufend: usize,
    /// Zählt, was sich am Server tat.
    pub neu: u64,
    /// So weit hat die Oberfläche den Posteingang schon geholt.
    pub umfang: usize,
    pub takt: Takt,
    /// Macht der Server eine Mail gelesen, nur weil sie jemand holt?
    pub lesen_markiert: Option<bool>,
}

impl Stand {
    /// Der Zählerstand vor einer Frage.
    pub fn vorher(&self) -> u64 {
        self.taten
    }

    /// Hat seit der Frage niemand etwas geändert? Sonst zeigt die Antwort womöglich den Stand von davor.
    pub fn gilt(&self, vorher: u64) -> bool {
        self.laufend == 0 && self.taten == vorher
    }

    pub fn tat_beginnt(&mut self) {
        self.laufend += 1;
        self.taten += 1;
    }

    pub fn tat_fertig(&mut self) {
        self.laufend -= 1;
        self.taten += 1;
    }

    /// Nimmt die neuesten Mails auf. Zurück kommt, ob dazwischen welche fehlen könnten. Was darin nicht steht, bleibt
    /// trotzdem: Ob es noch da ist, sagt nur die ganze Liste.
    pub fn neueste(&mut self, neu: Vec<Zeile>) -> bool {
        self.gefragt = Some(Instant::now());
        let Some(alt) = &mut self.eingang else { return true };
        let da: HashMap<&str, &Zeile> = alt.iter().map(|z| (z.unid.as_str(), z)).collect();
        let luecke = neu.len() >= NEUESTE && !alt.is_empty() && neu.last().is_some_and(|z| !da.contains_key(z.unid.as_str()));
        if neu.iter().all(|z| da.get(z.unid.as_str()) == Some(&z)) {
            return luecke;
        }
        self.neu += 1;
        let drin: HashSet<&str> = neu.iter().map(|z| z.unid.as_str()).collect();
        let rest: Vec<Zeile> = alt.iter().filter(|z| !drin.contains(z.unid.as_str())).cloned().collect();
        let mut alle = neu;
        alle.extend(rest);
        alle.sort_by_key(|z| std::cmp::Reverse(z.eingang));
        *alt = alle;
        luecke
    }

    pub fn alle(&mut self, neu: Vec<Zeile>) {
        self.gefragt = Some(Instant::now());
        self.ganz = self.gefragt;
        if self.eingang.as_ref() != Some(&neu) {
            self.neu += 1;
            self.eingang = Some(neu);
        }
    }

    fn zeile(&mut self, unid: &str) -> impl Iterator<Item = &mut Zeile> {
        let listen = self.listen.values_mut().map(|(_, l)| l);
        self.eingang.iter_mut().chain(listen).flatten().filter(move |z| z.unid == unid)
    }

    pub fn eingang_von(&mut self, unid: &str) -> Option<Zeit> {
        self.zeile(unid).next().map(|z| z.eingang)
    }

    pub fn ist_ungelesen(&self, unid: &str) -> bool {
        // Der Posteingang weiß es am genauesten.
        if let Some(z) = self.eingang.iter().flatten().find(|z| z.unid == unid) {
            return !z.gelesen;
        }
        self.ungelesen.as_ref().is_some_and(|u| u.contains(unid))
    }

    fn fach(&mut self, ordner: &str) -> Option<&mut Fach> {
        self.faecher.as_mut()?.1.iter_mut().find(|f| f.id == ordner)
    }

    pub fn gelesen(&mut self, unid: &str, ordner: &str, ja: bool) {
        let war = !self.ist_ungelesen(unid);
        self.zeile(unid).for_each(|z| z.gelesen = ja);
        if let Some(u) = &mut self.ungelesen {
            if ja {
                u.remove(unid)
            } else {
                u.insert(unid.into())
            };
        }
        if war != ja
            && let Some(f) = self.fach(ordner)
        {
            f.ungelesen = if ja { f.ungelesen.saturating_sub(1) } else { f.ungelesen + 1 };
        }
    }

    /// Die Mail liegt jetzt woanders.
    pub fn verschoben(&mut self, unid: &str, von: &str, nach: &str) {
        let ungelesen = usize::from(self.ist_ungelesen(unid));
        let da = self.zeile(unid).next().cloned();
        if let Some(e) = &mut self.eingang {
            e.retain(|z| z.unid != unid);
            if nach == EINGANG
                && let Some(z) = da
            {
                let stelle = e.partition_point(|x| x.eingang > z.eingang);
                e.insert(stelle, z);
            }
        }
        if ungelesen == 1 && nach != EINGANG {
            self.ungelesen.get_or_insert_default().insert(unid.into());
        }
        if let Some((_, l)) = self.listen.get_mut(von) {
            l.retain(|z| z.unid != unid);
        }
        self.listen.remove(nach);
        if let Some(f) = self.fach(von) {
            (f.gesamt, f.ungelesen) = (f.gesamt.saturating_sub(1), f.ungelesen.saturating_sub(ungelesen));
        }
        if let Some(f) = self.fach(nach) {
            (f.gesamt, f.ungelesen) = (f.gesamt + 1, f.ungelesen + ungelesen);
        }
    }

    pub fn lernen(&mut self, unid: &str, was: Gelernt) {
        if self.gelernt.get(unid) != Some(&was) {
            self.gelernt.insert(unid.into(), was);
            self.gelernt_neu = true;
        }
    }

    pub fn kopf(&self, z: &Zeile, ordner: &str, ich: &str) -> Kopf {
        let g = self.gelernt.get(&z.unid).cloned().unwrap_or_default();
        let oder = |a: &String, b: String| if a.is_empty() { b } else { a.clone() };
        // Nur die Liste des Posteingangs sagt selbst, was ungelesen ist.
        let gelesen = if ordner == EINGANG { z.gelesen } else { !self.ungelesen.as_ref().is_some_and(|u| u.contains(&z.unid)) };
        Kopf {
            id: format!("{}.{ordner}", z.unid),
            // Bei eigenen Mails nennt Domino hier die Empfänger. Im Kopf der Mail stünde dann ein fremder Name vor der eigenen Adresse.
            von: if matches!(ordner, GESENDET | ENTWUERFE) { ich.into() } else { oder(&z.von, g.von) },
            betreff: oder(&z.betreff, g.betreff),
            vorschau: g.vorschau,
            eingang: z.eingang,
            gelesen,
            fahne: g.fahne,
            beantwortet: g.beantwortet,
            kategorien: vec![],
            anhang: g.anhang,
            wichtig: z.wichtig,
            unterhaltung: String::new(),
        }
    }
}

/// `CN=Jana Weber/O=Firma` heißt für Menschen Jana Weber.
pub(super) fn mensch(name: &str) -> String {
    let n = name.trim().trim_matches('"');
    match n.get(..3).filter(|v| v.eq_ignore_ascii_case("cn=")) {
        Some(_) => n[3..].split('/').next().unwrap_or("").trim().into(),
        None => n.into(),
    }
}

fn wert(v: &Value) -> String {
    match v {
        Value::Array(l) => {
            l.iter().filter_map(Value::as_str).map(mensch).filter(|t| !t.is_empty()).collect::<Vec<_>>().join(", ")
        }
        v => mensch(v.as_str().unwrap_or("")),
    }
}

pub(super) fn wahr(v: &Value) -> bool {
    v.as_bool().unwrap_or_else(|| matches!(v.as_str(), Some("true" | "1")) || v.as_u64() == Some(1))
}

fn datum(v: &Value, zone: Zone) -> Option<Zeit> {
    v.as_str().filter(|t| t.len() >= 16 && t.contains('T')).and_then(|t| aus_utc(t, zone))
}

/// Die Spalten einer Liste heißen je nach Ordner anders, und ein Admin kann sie ändern. Was fehlt, bleibt leer und kommt
/// nach, sobald die Mail geladen ist. Geraten wird nicht, sonst stünde ein Name als Betreff da.
pub(super) fn zeilen(v: &Value, ordner: &str, zone: Zone) -> Erg<Vec<Zeile>> {
    if !v.is_array() {
        return Err(Fehler::Antwort(t!("keine Liste").into()));
    }
    let (von, betreff, wann): (&[&str], &[&str], &[&str]) = match ordner {
        ENTWUERFE => (&["$66"], &["$60"], &["$55"]),
        GESENDET => (&["$82", "AltWho"], &["$65"], &["$62"]),
        _ => (&["$98", "$102", "$107"], &["$73", "$74"], &["$70", "$68"]),
    };
    let je = |z: &Value| {
        let unid = [text(z, "@unid"), text(&z["@meta"], "unid")].into_iter().find(|u| !u.is_empty())?;
        // Eine Kennung mit anderen Zeichen könnte die Adresse einer Anfrage verbiegen.
        if !unid.bytes().all(|b| b.is_ascii_alphanumeric()) {
            return None;
        }
        // In manchen Ordnern steht in `$107` ein Datum statt eines Namens.
        let erster = |namen: &[&str]| {
            namen.iter().filter(|n| datum(&z[**n], zone).is_none()).map(|n| wert(&z[*n])).find(|t| !t.is_empty())
        };
        let eingang = wann.iter().find_map(|n| datum(&z[*n], zone));
        // Heißt die Spalte anders, zählt die erste, in der ein Datum steht.
        let eingang = eingang.or_else(|| z.as_object()?.values().find_map(|w| datum(w, zone)))?;
        Some(Zeile {
            unid: unid.into(),
            von: erster(von).unwrap_or_default(),
            betreff: erster(betreff).unwrap_or_default(),
            eingang,
            gelesen: !wahr(&z["@unread"]),
            wichtig: text(z, "$Importance").starts_with('1'),
        })
    };
    let alle = liste(v);
    let aus: Vec<Zeile> = alle.iter().filter_map(je).collect();
    // Kommt gar nichts Lesbares, ist das etwas anderes als ein leerer Ordner. Sonst verschwänden alle Mails.
    if aus.is_empty() && !alle.is_empty() {
        return Err(Fehler::Antwort(t!("eine Liste ohne Mails").into()));
    }
    Ok(aus)
}

/// Das Neueste zuerst, egal wie der Server sortiert. In derselben Minute zählt seine Reihenfolge.
pub(super) fn ordnen(mut l: Vec<Zeile>) -> Vec<Zeile> {
    if let (Some(a), Some(b)) = (l.first(), l.last())
        && a.eingang < b.eingang
    {
        l.reverse();
    }
    l.sort_by_key(|z| std::cmp::Reverse(z.eingang));
    l
}

pub(super) fn faecher(v: &Value) -> Erg<Vec<Fach>> {
    if !v.is_array() {
        return Err(Fehler::Antwort(t!("keine Liste").into()));
    }
    let zahl = |f: &Value, n: &str| f[n].as_u64().unwrap_or(0) as usize;
    let je = |f: &Value| {
        let (id, sicht, name) = (text(f, "FolderId"), text(f, "View"), text(f, "DisplayName"));
        let gut = !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric());
        let kurz = if name.is_empty() { sicht } else { name }.rsplit('\\').next().unwrap_or("");
        gut.then(|| Fach {
            id: id.into(),
            sicht: sicht.into(),
            name: kurz.into(),
            eltern: Some(text(f, "ParentId")).filter(|e| !e.is_empty()).map(String::from),
            gesamt: zahl(f, "DocumentCount"),
            ungelesen: zahl(f, "UnreadCount"),
        })
    };
    let mut aus: Vec<Fach> = liste(v).iter().filter_map(je).collect();
    // Nennt der Server keine Eltern, steht der Weg im Namen der Sicht.
    let wege: HashMap<String, String> = aus.iter().map(|f| (f.sicht.to_lowercase(), f.id.clone())).collect();
    for f in aus.iter_mut().filter(|f| f.eltern.is_none()) {
        f.eltern = f.sicht.rsplit_once('\\').and_then(|(e, _)| wege.get(&e.to_lowercase()).cloned());
    }
    Ok(aus)
}
