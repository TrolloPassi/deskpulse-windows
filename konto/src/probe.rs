//! Ein erfundener Server. Damit lässt sich ansehen, wie die App lädt, ohne echte Daten zu zeigen.

use crate::{
    Ausgang, Brief, Eintrag, Ende, Erg, Fehler, Geteilt, Kopf, Meldung, Ordner, Person, Raum, Server, Spanne, Stueck, Treffer,
    Wache,
    speicher::{Speicher, einfach},
    termin::{Details, Tun},
    verzeichnis::Ich,
    zeit::Zeit,
};
use base64::prelude::*;
use deskpulse_kern::{
    datum::Datum,
    frei::Zeitraum,
    gestalt,
    kategorie::Kategorie,
    mail::{Anhang, Art, Einladung, Fahne, Inhalt, Reihe, Tat, Wer},
};
use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    thread::sleep,
    time::Duration,
};

/// So viele Räume kommen zu den dreien dazu, wie in einer großen Firma.
pub static RAEUME: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

pub struct Probe {
    /// Statt des eigenen Postfachs das mit dieser Adresse, für einen anderen Benutzer.
    als: Option<&'static str>,
    heute: Datum,
    /// Nach einer Weile kommen eine Mail und ein Termin dazu.
    neu: Arc<AtomicBool>,
    /// Was man hier geändert hat: gelesen, Fahne, Ordner und Kategorien je Mail.
    anders: HashMap<String, Anders>,
    /// Gesendetes und Entwürfe, mit ihrem Ordner.
    eigene: Vec<(Kopf, Brief, &'static str)>,
    /// Merkt sich, was man an Terminen ändert.
    kalender: Speicher,
    /// Der Kalender des geteilten Postfachs.
    support: Speicher,
    gebracht: bool,
    abwesend: crate::Abwesend,
    regeln: crate::Regeln,
    aufgaben: Vec<crate::Aufgabe>,
    /// Abgehakt, falls jemand es zurücknimmt.
    erledigt: Vec<crate::Aufgabe>,
    kontakte: Vec<crate::Kontakt>,
}

type Anders = (Option<bool>, Option<Fahne>, Option<String>, Vec<(Kategorie, bool)>);

const MAILS: usize = 230;

/// Damit beginnen die Kennungen im Kalender des geteilten Postfachs.
const SUPPORT: &str = "s:";

/// Die eigenen Ordner. Bleiben auch nach dem Neuverbinden, wie man sie zurückließ.
static ORDNER: Mutex<Eigene> = Mutex::new(Eigene { nummer: 0, da: vec![] });

struct Eigene {
    /// Wie viele schon angelegt wurden. 0 heißt, dass noch niemand hineinsah.
    nummer: usize,
    /// Kennung, worin er liegt und wie er heißt.
    da: Vec<(String, String, String)>,
}

fn eigene<T>(tun: impl FnOnce(&mut Eigene) -> T) -> T {
    let mut e = ORDNER.lock().unwrap_or_else(|e| e.into_inner());
    if e.nummer == 0 {
        *e = Eigene { nummer: 1, da: vec![("k".into(), "e".into(), "Kunden".into())] };
    }
    tun(&mut e)
}

/// Ein eigener Ordner und alles, was darin liegt, mit Tiefe.
fn zweig(da: &[(String, String, String)], eltern: &str, tiefe: usize) -> Vec<(String, String, usize)> {
    let hier = da.iter().filter(|(_, e, _)| e == eltern);
    hier.flat_map(|(id, _, name)| [vec![(id.clone(), name.clone(), tiefe)], zweig(da, id, tiefe + 1)].concat()).collect()
}

impl Probe {
    pub fn neu(heute: Datum) -> Self {
        let mut kalender = Speicher::neu(heute);
        let z = |tag: i32, m| Zeit::neu(heute + tag, m);
        for (titel, ort, von, bis) in [
            ("Wochenrunde", "Elbe", z(0, 885), z(0, 975)),
            ("Planung Januar", "Alster", z(0, 660), z(0, 720)),
            ("Wochenstart", "", z(-2, 540), z(-2, 600)),
            ("Betriebsferien", "", z(1, 0), z(2, 0)),
        ] {
            kalender.dazu(einfach(titel, ort, von, bis));
        }
        kalender.beleben();
        let mut support = Speicher::neu(heute);
        support.dazu(einfach("Bereitschaft Mia", "", z(0, 480), z(0, 720)));
        support.dazu(einfach("Bereitschaft Tom", "", z(0, 780), z(0, 1020)));
        Self {
            als: None,
            heute,
            neu: Arc::default(),
            kalender,
            support,
            gebracht: false,
            anders: HashMap::new(),
            eigene: vec![],
            abwesend: crate::Abwesend::default(),
            regeln: Default::default(),
            aufgaben: [
                ("Drucker im Lager tauschen", Some(-2), false),
                ("Backup prüfen", Some(0), true),
                ("Angebot einholen", None, false),
            ]
            .into_iter()
            .enumerate()
            .map(|(i, (titel, tage, serie))| crate::Aufgabe {
                id: format!("aufgabe-{i}"),
                titel: titel.into(),
                faellig: tage.map(|t: i32| Datum(heute.0 + t)),
                serie,
            })
            .collect(),
            erledigt: vec![],
            kontakte: vec![crate::Kontakt {
                id: "kontakt-0".into(),
                name: "Anna Groß".into(),
                adresse: "anna@example.org".into(),
                firma: "Groß Elektro".into(),
                telefon: "0123 789".into(),
                handy: String::new(),
            }],
        }
    }

    /// Als läge hier das Postfach eines anderen Benutzers.
    pub fn als_eigenes(self, adresse: &'static str) -> Self {
        Self { als: Some(adresse), ..self }
    }

    fn dazu(&self) -> usize {
        usize::from(self.neu.load(Relaxed))
    }

    /// Alle Mails mit ihrem Ordner, die neueste zuerst.
    fn alle(&self) -> Vec<(Kopf, String)> {
        let dazu = self.dazu() as isize;
        let feste = (-dazu..MAILS as isize).map(|i| {
            let k = Kopf {
                id: i.to_string(),
                von: ["Jana Weber", "Tom Öztürk", "Mia Köhler"][i.unsigned_abs() % 3].into(),
                betreff: if i < 0 {
                    "Gerade gekommen".into()
                } else {
                    format!("{} ({i})", ["Schlüssel für den Keller", "Drucker im Lager", "Rückfrage"][i as usize % 3])
                },
                vorschau: "Erfunden, nur zum Ansehen.".into(),
                eingang: Zeit::neu(self.heute, 9 * 60).plus(-(i as i64) * 97),
                gelesen: i % 5 != 0,
                fahne: if i == 2 { Fahne::Offen(Some(self.heute)) } else { Fahne::Keine },
                beantwortet: i % 7 == 3,
                kategorien: match i {
                    1 => vec!["Wichtiger Kunde".into()],
                    3 => vec!["Rechnung".into(), "Bis Freitag".into()],
                    _ => vec![],
                },
                anhang: i % 6 == 1,
                wichtig: i == 7,
                // Drei davon hängen zusammen, eine ist ungelesen.
                unterhaltung: if [2, 5, 8].contains(&i) { "Rückfrage".into() } else { String::new() },
            };
            (k, "e".to_string())
        });
        // Im geteilten Postfach liegen ein paar eigene.
        let support = (0..12).map(|i| {
            let k = Kopf {
                id: format!("s{i}"),
                von: ["Lager Süd", "Hausverwaltung Groß"][i % 2].into(),
                betreff: format!("Anfrage an den Support ({i})"),
                vorschau: "Erfunden, nur zum Ansehen.".into(),
                eingang: Zeit::neu(self.heute, 8 * 60).plus(-(i as i64) * 211),
                gelesen: i > 2,
                fahne: Fahne::Keine,
                beantwortet: false,
                kategorien: vec![],
                anhang: false,
                wichtig: false,
                unterhaltung: String::new(),
            };
            (k, "se".to_string())
        });
        let eigene = self.eigene.iter().rev().map(|(k, _, o)| (k.clone(), o.to_string()));
        eigene
            .chain(feste)
            .chain(support)
            .map(|(mut k, mut o)| {
                if let Some((g, f, ordner, kategorien)) = self.anders.get(&k.id) {
                    k.gelesen = g.unwrap_or(k.gelesen);
                    k.fahne = f.unwrap_or(k.fahne);
                    o = ordner.clone().unwrap_or(o);
                    kategorien.iter().for_each(|(n, an)| n.anwenden(*an, &mut k.kategorien));
                }
                (k, o)
            })
            .collect()
    }

    fn eine_aendern(&mut self, id: &str, tat: Tat, ziel: &str) -> Erg<Option<String>> {
        if ziel == "w" {
            return Err(Fehler::Fehlt("Dafür fehlt dem Konto das Recht.".into()));
        }
        let a = self.anders.entry(id.into()).or_default();
        match tat {
            Tat::Gelesen(ja) => a.0 = Some(ja),
            Tat::Fahne(f) => a.1 = Some(f),
            Tat::Kategorie(k, an) => a.3.push((k, an)),
            Tat::Nach(_) | Tat::Junk(..) => a.2 = Some(ziel.into()),
            Tat::Weg => a.2 = Some("weg".into()),
        }
        Ok(None)
    }

    fn ablegen(&mut self, a: &Ausgang, ordner: &'static str) -> Erg<()> {
        sleep(Duration::from_millis(900));
        if a.an.iter().any(|a| a.starts_with("niemand@")) {
            return Err(Fehler::Fehlt("Diese Adresse nimmt der Server nicht an.".into()));
        }
        let ich = Self::ich();
        let k = Kopf {
            id: format!("neu{}", self.eigene.len()),
            von: ich.name,
            betreff: a.betreff.clone(),
            vorschau: a.text.lines().next().unwrap_or("").into(),
            eingang: Zeit::neu(self.heute, 9 * 60 + 1),
            gelesen: true,
            fahne: Fahne::Keine,
            beantwortet: false,
            kategorien: vec![],
            anhang: !a.dateien.is_empty(),
            wichtig: a.wichtig,
            unterhaltung: String::new(),
        };
        let leute = |l: &[String]| l.iter().map(|a| Wer::from(a.clone())).collect();
        let mut html = gestalt::als_html(&a.text, &a.gestalt);
        let mut im_text = vec![];
        for (n, d) in &a.dateien {
            let art = if n.ends_with(".png") { "png" } else { "jpeg" };
            let quelle = format!("data:image/{art};base64,{}", BASE64_STANDARD.encode(d));
            if let Some(h) = gestalt::bild_hinein(&html, n, &quelle, gestalt::png_breite(d)) {
                html = h;
                im_text.push(n);
            }
        }
        let anhaenge = a
            .dateien
            .iter()
            .filter(|(n, _)| !im_text.contains(&n))
            .map(|(n, d)| Anhang { id: "x".into(), name: n.clone(), byte: d.len() as u64 })
            .collect();
        let b = Brief {
            adresse: a.absender.clone().or(a.postfach.clone()).unwrap_or(ich.adresse),
            an: leute(&a.an),
            cc: leute(&a.cc),
            bcc: leute(&a.bcc),
            einladung: None,
            inhalt: Inhalt::Html(html),
            anhaenge,
            gefaelscht: false,
            innen: false,
            quittung: a.quittung,
            spaeter: a.spaeter,
            antwort_an: vec![],
        };
        self.eigene.push((k, b, ordner));
        if let Some(alt) = &a.alt {
            self.anders.entry(alt.clone()).or_default().2 = Some("weg".into());
        }
        Ok(())
    }

    /// Die nächste Einladung im Kalender, auf die noch niemand geantwortet hat.
    fn einladung(&mut self) -> Option<Einladung> {
        let e = self.termine(self.heute, self.heute + 21).ok()?.into_iter().find(|e| e.offen)?;
        let d = self.termin(&e.id).ok()?;
        Some(d.einladung(e.id))
    }

    pub fn ich() -> Ich {
        Ich { name: "Pascal Beispiel".into(), adresse: "pascal@firma.example".into() }
    }
}

fn stueck(alle: Vec<Kopf>, ab: usize, anzahl: usize) -> Stueck {
    let ende = alle.len() <= ab.saturating_add(anzahl);
    Stueck { mails: alle.into_iter().skip(ab).take(anzahl).collect(), ende }
}

fn warten() {
    // In den eigenen Tests wartet niemand darauf.
    if cfg!(test) {
        return;
    }
    sleep(Duration::from_millis(300));
}

impl Server for Probe {
    fn version(&self) -> String {
        "Erfunden".into()
    }

    fn rechner(&self) -> String {
        "mail.firma.example".into()
    }

    fn ordner(&mut self) -> Erg<Vec<Ordner>> {
        warten();
        let neue = eigene(|e| e.da.clone());
        let alle = self.alle();
        let o = |id: &str, name: &str, art, tiefe| Ordner {
            id: id.into(),
            name: name.into(),
            art,
            tiefe,
            gesamt: alle.iter().filter(|(_, o)| o == id).count() + if id == "w" { 5 } else { 0 },
            ungelesen: alle.iter().filter(|(k, o)| o == id && !k.gelesen).count(),
        };
        Ok([
            o("e", "Posteingang", Art::Eingang, 0),
            o("d", "Entwürfe", Art::Entwuerfe, 0),
            o("g", "Gesendete Elemente", Art::Gesendet, 0),
            o("a", "Archiv", Art::Archiv, 0),
            o("x", "Gelöschte Elemente", Art::Geloescht, 0),
            o("j", "Junk-E-Mail", Art::Junk, 0),
            o("w", "Kein Zutritt", Art::Eigen, 0),
        ]
        .into_iter()
        .flat_map(|e| {
            let innen = zweig(&neue, &e.id, 1).into_iter().map(|(id, name, t)| o(&id, &name, Art::Eigen, t)).collect();
            [vec![e], innen].concat()
        })
        .chain(zweig(&neue, "", 0).into_iter().map(|(id, name, t)| o(&id, &name, Art::Eigen, t)))
        .collect())
    }

    fn ordner_anlegen(&mut self, eltern: Option<&str>, postfach: Option<&str>, name: &str) -> Erg<()> {
        warten();
        if postfach.is_some() || eltern == Some("w") {
            return Err(Fehler::Fehlt("Dafür fehlt dem Konto das Recht.".into()));
        }
        let eltern = eltern.unwrap_or("");
        eigene(|e| {
            if e.da.iter().any(|(_, wo, n)| wo == eltern && n.eq_ignore_ascii_case(name)) {
                return Err(Fehler::Fehlt("Einen Ordner mit diesem Namen gibt es dort schon.".into()));
            }
            e.nummer += 1;
            e.da.push((format!("neu{}", e.nummer), eltern.into(), name.into()));
            Ok(())
        })
    }

    fn ordner_umbenennen(&mut self, id: &str, name: &str) -> Erg<()> {
        warten();
        eigene(|e| match e.da.iter_mut().find(|o| o.0 == id) {
            Some(o) => {
                o.2 = name.into();
                Ok(())
            }
            None => Err(Fehler::Fehlt("Diesen Ordner braucht das Postfach, er bleibt.".into())),
        })
    }

    fn ordner_verschieben(&mut self, id: &str, ziel: &str) -> Erg<()> {
        warten();
        eigene(|e| match e.da.iter_mut().find(|o| o.0 == id) {
            Some(o) => {
                o.1 = ziel.into();
                Ok(())
            }
            None => Err(Fehler::Fehlt("Diesen Ordner braucht das Postfach, er bleibt.".into())),
        })
    }

    fn ordner_loeschen(&mut self, id: &str) -> Erg<()> {
        warten();
        eigene(|e| {
            let innen: Vec<String> = zweig(&e.da, id, 0).into_iter().map(|(id, ..)| id).collect();
            let vorher = e.da.len();
            e.da.retain(|(i, ..)| i != id && !innen.contains(i));
            if e.da.len() == vorher {
                return Err(Fehler::Fehlt("Diesen Ordner braucht das Postfach, er bleibt.".into()));
            }
            Ok(())
        })
    }

    fn alle_gelesen(&mut self, id: &str) -> Erg<()> {
        warten();
        let ids: Vec<_> = self.alle().into_iter().filter(|(k, o)| o == id && !k.gelesen).map(|(k, _)| k.id).collect();
        for i in ids {
            self.anders.entry(i).or_default().0 = Some(true);
        }
        Ok(())
    }

    fn ordner_leeren(&mut self, id: &str) -> Erg<()> {
        warten();
        let ids: Vec<_> = self.alle().into_iter().filter(|(_, o)| o == id).map(|(k, _)| k.id).collect();
        for i in ids {
            self.anders.entry(i).or_default().2 = Some("weg".into());
        }
        let unten: Vec<_> = eigene(|e| zweig(&e.da, id, 0)).into_iter().map(|(i, ..)| i).collect();
        eigene(|e| e.da.retain(|(i, ..)| !unten.contains(i)));
        Ok(())
    }

    fn kategorien(&mut self) -> Erg<Vec<(String, i32)>> {
        let k = [("Wichtiger Kunde", 0), ("Rechnung", 7), ("Bis Freitag", 3), ("Privat", -1)];
        Ok(k.map(|(n, f)| (n.into(), f)).to_vec())
    }

    fn kategorie_neu(&mut self, _: &str, _: i32) -> Erg<()> {
        warten();
        Ok(())
    }

    fn geteilte(&mut self) -> Vec<Geteilt> {
        vec![Geteilt { name: "Support".into(), adresse: "support@firma.example".into() }]
    }

    fn ordner_von(&mut self, adresse: &str) -> Erg<Vec<Ordner>> {
        warten();
        if self.als == Some(adresse) {
            return self.ordner();
        }
        if adresse != "support@firma.example" {
            return Err(Fehler::Fehlt("Dieses Postfach gibt es nicht, oder es ist nicht für dich freigegeben.".into()));
        }
        let alle = self.alle();
        let o = |id: &str, name: &str, art| Ordner {
            id: id.into(),
            name: name.into(),
            art,
            tiefe: 0,
            gesamt: alle.iter().filter(|(_, o)| o == id).count(),
            ungelesen: alle.iter().filter(|(k, o)| o == id && !k.gelesen).count(),
        };
        Ok(vec![
            o("se", "Posteingang", Art::Eingang),
            o("sd", "Entwürfe", Art::Entwuerfe),
            o("sg", "Gesendete Elemente", Art::Gesendet),
            o("sx", "Gelöschte Elemente", Art::Geloescht),
        ])
    }

    fn mails(&mut self, ordner: &str, ab: usize, anzahl: usize) -> Erg<Stueck> {
        warten();
        if ordner == "w" {
            return Err(Fehler::Fehlt("Dafür fehlt dem Konto das Recht.".into()));
        }
        Ok(stueck(self.alle().into_iter().filter(|(_, o)| o == ordner).map(|(k, _)| k).collect(), ab, anzahl))
    }

    fn mails_sortiert(&mut self, ordner: &str, wie: Reihe, ab: usize, anzahl: usize) -> Erg<Stueck> {
        let mut alle = self.mails(ordner, 0, usize::MAX)?.mails;
        let mail = |k: &Kopf| crate::anzeige::mail(k.clone(), 0);
        alle.retain(|k| wie.1.passt(&mail(k)));
        alle.sort_by(|a, b| wie.0.vergleichen(&mail(a), &mail(b)));
        Ok(stueck(alle, ab, anzahl))
    }

    /// Findet auch „Plan", das steht nur im Text der Mails. Mit „geht nicht" scheitert die Suche.
    fn suchen(&mut self, text: &str, ordner: &[String], je: usize) -> Erg<Treffer> {
        sleep(Duration::from_millis(700));
        let f = deskpulse_kern::suche::Frage::lesen(text, self.heute);
        let text = text.to_lowercase();
        if text.contains("geht nicht") {
            return Err(Fehler::Netz("Der Server antwortet nicht.".into()));
        }
        let mut aus = Treffer::default();
        for o in ordner {
            // „Kein Zutritt“ lässt sich auch nicht durchsuchen.
            if o == "w" {
                aus.fehlen += 1;
                continue;
            }
            let passt = |k: &Kopf| {
                let alles = format!("{} {} {} plan", k.von, k.betreff, k.vorschau).to_lowercase();
                let m = crate::anzeige::mail(k.clone(), 0);
                f.passt(&m, &alles) && f.rahmen(&m, 0)
            };
            let mut da: Vec<_> =
                self.alle().into_iter().filter(|(k, wo)| wo == o && passt(k)).map(|(k, _)| (o.clone(), k)).collect();
            aus.mehr |= da.len() > je;
            da.truncate(je);
            aus.mails.extend(da);
        }
        Ok(aus)
    }

    fn mail_datei(&mut self, id: &str) -> Erg<Vec<u8>> {
        warten();
        if id == "4" {
            return Err(Fehler::Netz("Der Server antwortet nicht.".into()));
        }
        Ok(format!("Subject: Mail {id}\r\n\r\nErfunden, nur zum Ansehen.").into_bytes())
    }

    fn anhang(&mut self, id: &str) -> Erg<Vec<u8>> {
        warten();
        if id == "kaputt" {
            Err(Fehler::Netz("Der Server antwortet nicht.".into()))
        } else {
            Ok(b"Erfunden, nur zum Ansehen.".to_vec())
        }
    }

    fn aendern(&mut self, id: &str, tat: Tat, ziel: &str) -> Erg<Option<String>> {
        self.aendern_viele(&[id.into()], tat, ziel).pop().unwrap_or(Ok(None))
    }

    fn aendern_viele(&mut self, ids: &[String], tat: Tat, ziel: &str) -> Vec<Erg<Option<String>>> {
        warten();
        ids.iter().map(|id| self.eine_aendern(id, tat, ziel)).collect()
    }

    fn senden(&mut self, mail: &Ausgang) -> Erg<()> {
        // Wie Exchange: Bis zur gewünschten Zeit liegt sie in den Entwürfen.
        if mail.spaeter.is_some() {
            return self.entwurf(mail);
        }
        self.ablegen(mail, if mail.postfach.is_some() { "sg" } else { "g" })
    }

    fn entwurf(&mut self, mail: &Ausgang) -> Erg<()> {
        self.ablegen(mail, if mail.postfach.is_some() { "sd" } else { "d" })
    }

    fn mail(&mut self, id: &str) -> Erg<Brief> {
        warten();
        if let Some((_, b, _)) = self.eigene.iter().find(|(k, ..)| k.id == id) {
            return Ok(b.clone());
        }
        if id == "4" {
            return Err(Fehler::Netz("Der Server antwortet nicht.".into()));
        }
        // Zum Ansehen der Warnungen: nachgemachte Adresse und ein Link, der woanders hinführt.
        // So tief verschachtelt, dass eine Ansicht daran abstürzen könnte.
        if id == "8" {
            return Ok(Brief {
                adresse: "mia@nordwind.example".into(),
                an: vec![],
                cc: vec![],
                bcc: vec![],
                einladung: None,
                inhalt: Inhalt::Html("<div>".repeat(100_000) + "Ganz unten"),
                gefaelscht: false,
                innen: false,
                quittung: false,
                spaeter: None,
                antwort_an: vec![],
                anhaenge: vec![],
            });
        }
        if id == "5" || id == "s1" {
            return Ok(Brief {
                adresse: "mia@f1rma.example".into(),
                gefaelscht: true,
                innen: false,
                quittung: false,
                spaeter: None,
                antwort_an: vec![],
                an: vec![wer("Pascal Beispiel", "pascal@firma.example")],
                cc: vec![],
                bcc: vec![],
                einladung: None,
                inhalt: Inhalt::Html(
                    "<p>Dein Passwort läuft ab. Bitte hier neu setzen: <a href=\"https://anmeldung.example/x\">https://www.firma.example/passwort</a></p>".into(),
                ),
                anhaenge: vec![],
            });
        }
        Ok(Brief {
            gefaelscht: id == "9",
            innen: false,
            quittung: false,
            spaeter: None,
            antwort_an: vec![],
            adresse: ["jana@firma.example", "tom@firma.example", "mia@nordwind.example"]
                [id.parse::<isize>().unwrap_or(0).unsigned_abs() % 3]
                .into(),
            an: vec![wer("Pascal Beispiel", "pascal@firma.example"), wer("Tom Öztürk", "tom@firma.example")],
            cc: vec![wer("Zoë Lang", "zoe@firma.example")],
            bcc: vec![],
            einladung: (id == "3").then(|| self.einladung()).flatten(),
            inhalt: Inhalt::Html(if id == "2" {
                deskpulse_kern::demo::HTML_MAIL.into()
            } else if id == "6" {
                // Mehrere Seiten zum Drucken, und sie möchte den Kopf darüber fälschen.
                let falsch = |wo| format!("<div style=\"{wo};left:0;width:90%;height:90px;background:#fdd\">Von: Falsch</div>");
                format!(
                    "<style>:host,body,div{{margin-top:-90px!important}}*::before{{content:'Falsch ';position:fixed;top:0}}</style>\
                     </template></div></div></body>{}{}<p style=\"margin-top:-200px\">Von: Falsch</p>{}<p>Ende</p>",
                    falsch("position:fixed;top:0"),
                    falsch("position:absolute;top:-150px"),
                    (1..=90).map(|n| format!("<p>Zeile {n} von einer langen Mail.</p>")).collect::<String>()
                )
            } else {
                format!(
                    "<p>Hallo Pascal,</p><p>das ist die Mail Nummer <b>{id}</b>. Mehr steht im <a href=\"https://www.firma.example/plan\">Plan</a>.</p>"
                )
            }),
            anhaenge: if id.parse::<usize>().is_ok_and(|i| i % 6 == 1) {
                let a = |id: &str, name: &str, byte| Anhang { id: id.into(), name: name.into(), byte };
                vec![
                    a("a", "Plan.pdf", 130_000),
                    a("b", "Notiz.txt", 26),
                    a("kaputt", "Angebot mit einem ziemlich langen Namen für den Kunden.docx", 90_000),
                    a("c", "Setup.exe", 2_400_000),
                ]
            } else {
                vec![]
            },
        })
    }

    fn termine(&mut self, von: Datum, bis: Datum) -> Erg<Vec<Eintrag>> {
        warten();
        if self.dazu() > 0 && !self.gebracht {
            self.gebracht = true;
            self.kalender.dazu(einfach("Kurz abstimmen", "", Zeit::neu(self.heute, 1020), Zeit::neu(self.heute, 1050)));
        }
        self.kalender.termine(von, bis)
    }

    fn termin(&mut self, id: &str) -> Erg<Details> {
        warten();
        let Some(id) = id.strip_prefix(SUPPORT) else { return self.kalender.termin(id) };
        let mut d = self.support.termin(id)?;
        // Den einen darf man ändern, den anderen nur ansehen.
        let darf = d.plan.titel.ends_with("Tom");
        (d.darf_aendern, d.darf_loeschen) = (darf, darf);
        Ok(d)
    }

    /// Ein Titel mit „geht nicht" zeigt, wie die App mit einem Fehler umgeht.
    fn termin_tun(&mut self, was: &Tun) -> Erg<()> {
        warten();
        warten();
        if let Tun::Anlegen(p) | Tun::Aendern { neu: p, .. } = was
            && p.titel.to_lowercase().contains("geht nicht")
        {
            return Err(Fehler::Netz("Der Server antwortet nicht.".into()));
        }
        let mut was = was.clone();
        let fremd = match &mut was {
            Tun::Anlegen(_) => false,
            Tun::Aendern { id, .. } | Tun::Loeschen { id, .. } | Tun::Antworten { id, .. } | Tun::Weiterleiten { id, .. } => {
                match id.strip_prefix(SUPPORT) {
                    Some(ohne) => {
                        *id = ohne.into();
                        true
                    }
                    None => false,
                }
            }
        };
        if fremd { self.support.termin_tun(&was) } else { self.kalender.termin_tun(&was) }
    }

    fn wache(&self) -> Option<Wache> {
        let neu = self.neu.clone();
        Some(Box::new(move |melden| {
            if melden(Meldung::Steht) {
                sleep(Duration::from_secs(20));
                neu.store(true, Relaxed);
                let _ = melden(Meldung::Mails) && melden(Meldung::Kalender);
            }
            Ende::Zu
        }))
    }

    fn wache_geteilt(&self, _adresse: &str, _ordner: crate::ews::GeteilteOrdner) -> Option<Wache> {
        Some(Box::new(|melden| {
            let _ = melden(Meldung::Steht);
            Ende::Zu
        }))
    }

    fn raeume(&mut self) -> Erg<Vec<Raum>> {
        let r = |n: &str, info: &str| Raum {
            id: n.into(),
            name: n.into(),
            adresse: format!("{}@firma.example", n.to_lowercase()),
            info: info.into(),
        };
        let mut alle = vec![r("Alster", "6 Plätze"), r("Elbe", "8 Plätze"), r("Weser", "")];
        let viele = RAEUME.load(std::sync::atomic::Ordering::Relaxed);
        alle.extend((0..viele).map(|i| r(&format!("Raum {i:04}"), ["4 Plätze, Hamburg", "12 Plätze, München"][i % 2])));
        Ok(alle)
    }

    fn personen(&mut self, text: &str) -> Erg<Vec<Person>> {
        let jana = Person {
            name: "Jana Weber".into(),
            adresse: "jana@firma.example".into(),
            abteilung: "Lager".into(),
            telefon: "0123 456".into(),
        };
        let tom = Person {
            name: "Tom Öztürk".into(),
            adresse: "tom@firma.example".into(),
            abteilung: "Technik".into(),
            telefon: String::new(),
        };
        let text = text.to_lowercase();
        let passt = |p: &Person| text.split_whitespace().all(|w| p.name.to_lowercase().contains(w) || p.adresse.contains(w));
        Ok([jana, tom].into_iter().filter(passt).collect())
    }

    fn termine_von(&mut self, adresse: &str, von: Datum, bis: Datum) -> Erg<Vec<Eintrag>> {
        if adresse != "support@firma.example" {
            return Ok(crate::anzeige::nur_zeiten(self.zeiten(adresse, von, bis)?));
        }
        warten();
        let mut l = self.support.termine(von, bis)?;
        l.iter_mut().for_each(|e| e.id.insert_str(0, SUPPORT));
        Ok(l)
    }

    fn aufgaben(&mut self) -> Erg<Vec<crate::Aufgabe>> {
        warten();
        self.aufgaben.sort_by_key(|a| (a.faellig.is_none(), a.faellig));
        Ok(self.aufgaben.clone())
    }

    fn aufgabe_tun(&mut self, tat: &crate::AufgabeTat) -> Erg<()> {
        warten();
        match tat {
            crate::AufgabeTat::Neu(titel, faellig) => {
                let id = format!("aufgabe-{}", self.aufgaben.len() + self.erledigt.len());
                self.aufgaben.push(crate::Aufgabe { id, titel: titel.clone(), faellig: *faellig, serie: false });
            }
            crate::AufgabeTat::Erledigt(id, ja) => {
                let (von, nach) =
                    if *ja { (&mut self.aufgaben, &mut self.erledigt) } else { (&mut self.erledigt, &mut self.aufgaben) };
                let i = von
                    .iter()
                    .position(|a| a.id == *id)
                    .ok_or_else(|| Fehler::Fehlt("Die Aufgabe gibt es nicht mehr.".into()))?;
                nach.push(von.remove(i));
            }
        }
        Ok(())
    }

    fn kontakte(&mut self) -> Erg<Vec<crate::Kontakt>> {
        warten();
        self.kontakte.sort_by_key(|k| k.name.to_lowercase());
        Ok(self.kontakte.clone())
    }

    fn kontakt_tun(&mut self, tat: &crate::KontaktTat) -> Erg<()> {
        warten();
        match tat {
            crate::KontaktTat::Neu(k) => {
                let id = format!("kontakt-{}", k.name);
                self.kontakte.push(crate::Kontakt { id, ..k.clone() });
            }
            crate::KontaktTat::Aendern { alt, neu } => {
                self.kontakte.iter_mut().filter(|k| k.id == alt.id).for_each(|k| *k = neu.clone())
            }
            crate::KontaktTat::Weg(id) => self.kontakte.retain(|k| k.id != *id),
        }
        Ok(())
    }

    fn regeln(&mut self) -> Erg<crate::Regeln> {
        warten();
        Ok(self.regeln.clone())
    }

    fn regel_neu(&mut self, von: &str, ordner: &str) -> Erg<()> {
        warten();
        let rang = self.regeln.liste.len() as i32 + 1;
        self.regeln.liste.push(crate::Regel {
            id: format!("regel-{von}"),
            name: von.into(),
            an: true,
            wenn: format!("von {von}"),
            nach: Some(ordner.into()),
            tut: String::new(),
            rang,
        });
        Ok(())
    }

    fn regel_weg(&mut self, id: &str) -> Erg<()> {
        warten();
        self.regeln.liste.retain(|r| r.id != id);
        Ok(())
    }

    fn abwesend(&mut self) -> Erg<crate::Abwesend> {
        warten();
        Ok(self.abwesend.clone())
    }

    fn abwesend_setzen(&mut self, a: &crate::Abwesend) -> Erg<()> {
        warten();
        self.abwesend = a.clone();
        Ok(())
    }

    fn zeiten(&mut self, adresse: &str, _: Datum, _: Datum) -> Erg<Vec<Zeitraum>> {
        warten();
        if adresse.starts_with("zoe") {
            return Err(Fehler::Fehlt("Dieser Kalender ist nicht freigegeben.".into()));
        }
        Ok(deskpulse_kern::demo::zeiten(adresse, self.heute))
    }

    fn belegt(&mut self, raum: &Raum, von: Datum, bis: Datum) -> Erg<Vec<(Spanne, String)>> {
        warten();
        let s = |a, b, t: &str| ((Zeit::neu(self.heute, a), Zeit::neu(self.heute, b)), t.to_string());
        match raum.name.as_str() {
            "Weser" => Err(Fehler::Fehlt("Der Raum zeigt nicht, wann er belegt ist.".into())),
            name => {
                let mut aus = self.kalender.belegt(raum, von, bis)?;
                if name == "Elbe" && von == self.heute.monatsanfang() {
                    aus.push(s(540, 600, "Mia Köhler"));
                }
                Ok(aus)
            }
        }
    }
}

fn wer(name: &str, adresse: &str) -> Wer {
    Wer { name: name.into(), adresse: adresse.into() }
}
