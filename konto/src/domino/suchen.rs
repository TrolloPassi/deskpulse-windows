//! Suchen in Mails und im Adressbuch der Firma. Beides kann der Admin weglassen, dann hilft, was die App schon weiß.

use super::*;
use crate::{Kopf, Treffer, zeit::heute};
use deskpulse_kern::suche;
use std::collections::HashMap;

/// So heißt der Zugang zum Adressbuch an dem Server, den andere beobachtet haben. HCLs Beispiele sagen „dominodirectory“.
const BUCH: &str = "directory";
/// Ab so vielen Leuten holt die App nicht mehr das ganze Buch.
const LEUTE: usize = 5000;
const TAG: Duration = Duration::from_secs(24 * 3600);
/// So lange fragt niemand mehr nach etwas, das der Server gerade nicht konnte.
const SPAETER: Duration = Duration::from_secs(600);
const GLEICH: Duration = Duration::from_secs(30);
/// Mehr Vorschläge liest niemand.
const ZEIGEN: usize = 50;

/// Der Name des Zugangs steht hinter der Adresse: `domino://mail.firma.example?adressbuch=namen`.
pub(super) fn buch_aus(dazu: &str) -> String {
    dazu.split('&').find_map(|d| d.strip_prefix("adressbuch=")).unwrap_or(BUCH).trim().into()
}

#[derive(Default)]
enum Leute {
    #[default]
    Unbekannt,
    /// Der Server gibt das Adressbuch nicht her. Danach fragt niemand mehr, bis jemand Name oder Passwort ändert.
    Nein,
    /// Alle, seit wann.
    Alle(Instant, Vec<Person>),
    /// Zu viele, die App fragt beim Tippen.
    Viele,
    Spaeter(Instant),
}

#[derive(Default)]
pub(super) struct Buch {
    schluessel: Option<Arc<Schluessel>>,
    da: Leute,
}

/// Was die letzte Suche fand, damit die nächsten Ordner nicht noch einmal fragen.
#[derive(Default)]
pub(super) struct Volltext {
    letzte: Option<(String, Instant, Vec<String>, bool)>,
    ohne: Option<Instant>,
}

/// Die Wörter in der Sprache der Volltextsuche von Notes.
pub(super) fn suchtext(f: &suche::Frage) -> String {
    let wort = |w: &String| {
        let w: String = w.chars().map(|c| if c.is_alphanumeric() { c } else { ' ' }).collect();
        let w = w.split_whitespace().collect::<Vec<_>>().join(" ");
        let befehl =
            matches!(w.as_str(), "and" | "or" | "not" | "contains" | "near" | "field" | "sentence" | "paragraph" | "accrue");
        if w.is_empty() || !w.contains(' ') && !befehl { (w.clone(), format!("{w}*")) } else { (w.clone(), format!("\"{w}\"")) }
    };
    let feld = |alle: &[String], vor: &str| {
        alle.iter().map(&wort).filter(|(w, _)| !w.is_empty()).map(|(_, s)| format!("{vor}{s}")).collect::<Vec<_>>()
    };
    let mut was = feld(&f.worte, "");
    was.extend(feld(&f.von, "[From] CONTAINS "));
    was.extend(feld(&f.betreff, "[Subject] CONTAINS "));
    was.join(" AND ")
}

fn passt(f: &suche::Frage, k: &Kopf) -> bool {
    let (von, betreff) = (k.von.to_lowercase(), k.betreff.to_lowercase());
    let alles = format!("{von} {betreff} {}", k.vorschau.to_lowercase());
    f.worte.iter().all(|w| alles.contains(w.as_str()))
        && f.von.iter().all(|w| von.contains(w.as_str()))
        && f.betreff.iter().all(|w| betreff.contains(w.as_str()))
}

fn person(v: &Value) -> Option<Person> {
    // Manche Felder kommen als Liste.
    let eins = |n: &str| v[n].as_str().or_else(|| v[n][0].as_str()).unwrap_or("").trim().to_string();
    let adresse = [eins("InternetAddress"), eins("MailAddress")].into_iter().find(|a| a.contains('@'))?;
    let ganz = format!("{} {}", eins("FirstName"), eins("LastName"));
    let name = [ganz.trim().to_string(), mensch(&eins("FullName")), adresse.clone()].into_iter().find(|n| !n.is_empty())?;
    let telefon = [eins("OfficePhoneNumber"), eins("CellPhoneNumber")].into_iter().find(|t| !t.is_empty()).unwrap_or_default();
    Some(Person { name, adresse, abteilung: eins("Department"), telefon })
}

fn gesucht(p: &Person, worte: &[String]) -> bool {
    let alles = format!("{} {} {}", p.name, p.adresse, p.abteilung).to_lowercase();
    worte.iter().all(|w| alles.contains(w.as_str()))
}

/// Fragt nach allen, bei denen ein Name mit dem Getippten beginnt. Das Getippte steht nie in der Abfrage selbst.
pub(super) fn tippfrage(wort: &str) -> Value {
    let mut c = wort.chars();
    let gross: String = c.next().into_iter().flat_map(char::to_uppercase).chain(c).collect();
    let nach = |w: &str| format!("{w}\u{ffff}");
    json!({
        "query": "Form = 'Person' and ((LastName >= ?ab and LastName < ?bis) or (FirstName >= ?ab and FirstName < ?bis) or (ShortName >= ?klein and ShortName < ?kleinbis))",
        "variables": {"ab": gross, "bis": nach(&gross), "klein": wort, "kleinbis": nach(wort)},
    })
}

impl Domino {
    /// Die Kennungen aller Mails, in denen das steht. Nichts, wenn das Postfach keinen Volltextindex hat.
    fn volltext(&mut self, was: &str, je: usize) -> Erg<Option<(Vec<String>, bool)>> {
        let g = self.g.clone();
        let mut v = auf(&g.volltext);
        if was.is_empty() || v.ohne.is_some_and(|w| w.elapsed() < SPAETER) {
            return Ok(None);
        }
        if let Some((alt, wann, ids, mehr)) = &v.letzte
            && alt == was
            && wann.elapsed() < GLEICH
        {
            return Ok(Some((ids.clone(), *mehr)));
        }
        let r = self.tun("POST", "/search", &json!({"query": was, "type": "FT", "count": je, "skip": 0}));
        let r = match r {
            Err(f @ Fehler::Anmeldung) => return Err(f),
            // Ohne Index lehnt der Server ab. Womit, ist nicht beschrieben, darum gilt hier jede Absage.
            Err(Fehler::Netz(_)) if self.gebremst => return Ok(None),
            Err(f @ Fehler::Netz(_)) if !self.beantwortet => return Err(f),
            Err(_) => {
                v.ohne = Some(Instant::now());
                return Ok(None);
            }
            Ok(r) => r,
        };
        let da = liste(&r["result"]);
        let ids: Vec<String> = da.iter().filter_map(|m| kennung(m).ok()).collect();
        if ids.is_empty() && !da.is_empty() {
            return Err(Fehler::Antwort(t!("eine Liste ohne Mails").into()));
        }
        let mehr = r["count"].as_u64().is_some_and(|n| n as usize > da.len()) || da.len() >= je;
        v.letzte = Some((was.into(), Instant::now(), ids.clone(), mehr));
        Ok(Some((ids, mehr)))
    }

    pub(super) fn mails_suchen(&mut self, was: &str, ordner: &[String], je: usize) -> Erg<Treffer> {
        let f = suche::Frage::lesen(was, heute(self.zone));
        if f.leer() || ordner.is_empty() {
            return Ok(Treffer::default());
        }
        let worte = suchtext(&f);
        let voll = self.volltext(&worte, 250)?;
        let mut aus = Treffer::default();
        // Ohne Index kommt nur, was in Absender, Betreff und Vorschau steht. Das soll man wissen.
        if voll.is_none() && !worte.is_empty() {
            aus.fehlen = ordner.len();
        }
        let (drin, mehr) = voll.unwrap_or_default();
        let drin: HashSet<String> = drin.into_iter().collect();
        aus.mehr = mehr;
        for o in ordner {
            let r = if o == EINGANG { self.eingang_holen() } else { self.liste_holen(o, false) };
            match r {
                Err(f @ (Fehler::Netz(_) | Fehler::Anmeldung)) => return Err(f),
                Err(_) => {
                    aus.fehlen += usize::from(aus.fehlen < ordner.len());
                    continue;
                }
                Ok(()) => {}
            }
            let s = self.stand();
            let alle = if o == EINGANG { s.eingang.as_ref() } else { s.listen.get(o).map(|(_, l)| l) };
            let mut da = alle
                .into_iter()
                .flatten()
                .filter(|z| f.ab.is_none_or(|d| z.eingang.tag >= d) && f.bis.is_none_or(|d| z.eingang.tag <= d))
                .map(|z| (drin.contains(&z.unid), s.kopf(z, o, &self.ich.name)))
                .filter(|(voll, k)| *voll || passt(&f, k))
                .map(|(_, k)| (o.clone(), k));
            aus.mails.extend(da.by_ref().take(je));
            aus.mehr |= da.next().is_some();
        }
        Ok(aus)
    }

    /// Eigene Anmeldung fürs Adressbuch. Lehnt der Server sie ab, laufen die Mails einfach weiter.
    fn buch_oeffnen(&mut self, b: &mut Buch) -> Erg<()> {
        if self.buch.is_some() || matches!(b.da, Leute::Nein) {
            return Ok(());
        }
        let Some(s) = self.g.schluessel.as_ref().filter(|_| !self.g.buch_name.is_empty()) else {
            b.da = Leute::Nein;
            return Ok(());
        };
        let s = b.schluessel.get_or_insert_with(|| Arc::new(Schluessel::fuers_adressbuch(s, &self.g.buch_name))).clone();
        match s.ausweis(None) {
            Ok(_) => self.buch = Some(Box::new(MitAusweis::neu(s))),
            // Stimmte das Passwort nicht mehr, sagte es die Anmeldung für die Mails, die geht immer voran.
            Err(Fehler::Anmeldung) if s.abgelehnt() => b.da = Leute::Nein,
            Err(f) => return Err(f),
        }
        Ok(())
    }

    fn buch_fragen(&mut self, was: &Value, hoechstens: usize) -> Erg<Vec<Person>> {
        let pfad = format!("/api/v1/query?dataSource={}&action=execute&count={hoechstens}", maskiert(&self.g.buch_name));
        let was = ascii(was);
        let Some(l) = &mut self.buch else { return Ok(vec![]) };
        let a =
            l.senden(&Frage { verb: Some("POST"), pfad: &pfad, inhalt: Some(("application/json", &was)), ..Frage::default() })?;
        if !(200..300).contains(&a.status) {
            return Err(grund(a.status, &a.ziel, a.text.as_bytes()));
        }
        let v: Value = serde_json::from_str(&a.text).map_err(|_| Fehler::Antwort(t!("kein JSON").into()))?;
        if !v.is_array() {
            return Err(Fehler::Antwort(t!("keine Liste").into()));
        }
        Ok(liste(&v).iter().filter_map(person).collect())
    }

    /// Ob das Adressbuch offen ist. Nichts, wenn es gerade niemand weiß.
    pub(super) fn buch_offen(&mut self) -> Option<bool> {
        let g = self.g.clone();
        let mut b = auf(&g.buch);
        self.buch_oeffnen(&mut b).ok()?;
        Some(!matches!(b.da, Leute::Nein))
    }

    fn aus_dem_buch(&mut self, worte: &[String]) -> Erg<Option<Vec<Person>>> {
        let g = self.g.clone();
        let mut b = auf(&g.buch);
        if matches!(b.da, Leute::Spaeter(w) if w.elapsed() < SPAETER) {
            return Ok(None);
        }
        self.buch_oeffnen(&mut b)?;
        let alt = match &b.da {
            Leute::Nein => return Ok(None),
            Leute::Alle(w, _) => w.elapsed() > TAG,
            Leute::Viele => false,
            _ => true,
        };
        if alt {
            let alle = self.buch_fragen(&json!({"query": "Form = 'Person'"}), LEUTE + 1)?;
            b.da = if alle.len() > LEUTE { Leute::Viele } else { Leute::Alle(Instant::now(), alle) };
        }
        let da = match &b.da {
            Leute::Alle(_, l) => l.clone(),
            _ => self.buch_fragen(&tippfrage(&worte[0]), ZEIGEN * 4)?,
        };
        Ok(Some(da))
    }

    pub(super) fn leute_suchen(&mut self, text: &str) -> Erg<Vec<Person>> {
        let worte: Vec<String> = text.split_whitespace().map(str::to_lowercase).collect();
        if worte.is_empty() {
            return Ok(vec![]);
        }
        let buch = self.aus_dem_buch(&worte).unwrap_or_else(|_| {
            // Ohne Fehlerfenster: Beim Tippen helfen dann die Leute aus den Mails.
            let mut b = auf(&self.g.buch);
            if !matches!(b.da, Leute::Nein) {
                b.da = Leute::Spaeter(Instant::now());
            }
            None
        });
        let mut aus: Vec<Person> = buch.unwrap_or_default().into_iter().filter(|p| gesucht(p, &worte)).collect();
        let bekannt: HashMap<String, String> = self.stand().leute.clone();
        let mut mails: Vec<Person> = bekannt
            .into_iter()
            .map(|(adresse, name)| Person { name, adresse, abteilung: String::new(), telefon: String::new() })
            .filter(|p| gesucht(p, &worte) && !aus.iter().any(|a| a.adresse.eq_ignore_ascii_case(&p.adresse)))
            .collect();
        mails.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
        aus.extend(mails);
        aus.truncate(ZEIGEN);
        Ok(aus)
    }
}
