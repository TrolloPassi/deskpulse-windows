//! Ein virtueller Nutzer ohne Oberfläche: Er klickt sich zufällig durchs Postfach, während der Server
//! langsam ist, Dinge ablehnt, Mails umbenennt und alte Listen schickt. Am Ende muss die App dasselbe
//! zeigen wie der Server. Länger: `NUTZER_LAEUFE=200000 cargo test --release -p deskpulse-kern --test nutzer`

use deskpulse_kern::{
    demo,
    kategorie::Kategorie,
    mail::{Art, Fahne, Filter, Konto, Lesen, Mail, Ordner, Postfach, Schritt, Tat},
    zufall::Zufall,
};
use std::collections::{HashMap, VecDeque};

const ORDNER: usize = 6;

#[derive(Clone, Debug, PartialEq)]
struct Stand {
    ordner: usize,
    gelesen: bool,
    fahne: Fahne,
    kategorien: Vec<String>,
}

struct Server {
    mails: Vec<(String, Stand)>,
    /// Alte Kennungen, wie in `app/src/echt.rs`.
    neue_namen: HashMap<String, String>,
    umbenannt: usize,
}

impl Server {
    fn tun(&mut self, s: &Schritt, z: &mut Zufall) -> Result<Option<String>, ()> {
        if z.prozent(15) {
            return Err(());
        }
        let mut id = s.id.clone();
        while let Some(n) = self.neue_namen.get(&id) {
            id = n.clone();
        }
        let m = self.mails.iter_mut().find(|m| m.0 == id).ok_or(())?;
        match s.tat {
            Tat::Gelesen(g) => m.1.gelesen = g,
            Tat::Fahne(f) => m.1.fahne = f,
            Tat::Kategorie(k, an) => k.anwenden(an, &mut m.1.kategorien),
            Tat::Weg => m.1.ordner = usize::MAX,
            Tat::Nach(o) | Tat::Junk(_, o) => {
                m.1.ordner = o;
                // Exchange gibt einer verschobenen Mail eine neue Kennung.
                self.umbenannt += 1;
                let neu = format!("n{}", self.umbenannt);
                self.neue_namen.insert(id, neu.clone());
                m.0.clone_from(&neu);
                return Ok(Some(neu));
            }
        }
        Ok(None)
    }
}

enum Auftrag {
    Schritt(Schritt),
    Liste(usize),
}

enum Antwort {
    Schritt(Schritt, Result<Option<String>, ()>),
    Liste(usize, Vec<Mail>),
}

fn ordner() -> (Vec<Konto>, Vec<Ordner>) {
    let arten = [Art::Eingang, Art::Entwuerfe, Art::Gesendet, Art::Archiv, Art::Geloescht, Art::Junk];
    let o = arten.iter().map(|a| Ordner { konto: 0, name: format!("{a:?}"), art: *a, tiefe: 0, zu: false });
    (vec![Konto { name: "Pascal".into(), adresse: "pascal@firma.example".into(), zu: false }], o.collect())
}

fn liste(vorlagen: &[Mail], server: &Server, o: usize) -> Vec<Mail> {
    let mit = |(i, (id, s)): (usize, &(String, Stand))| {
        (s.ordner == o).then(|| Mail {
            id: id.clone(),
            ordner: o,
            gelesen: s.gelesen,
            fahne: s.fahne,
            kategorien: s.kategorien.clone(),
            ..vorlagen[i].clone()
        })
    };
    server.mails.iter().enumerate().filter_map(mit).collect()
}

fn lauf(start: u64, listen: bool) -> Result<(), String> {
    let mut z = Zufall::neu(start);
    let quelle = demo::postfach(200);
    let vorlagen: Vec<Mail> = (0..12).map(|i| quelle.mail(i).unwrap().clone()).rev().collect();
    let vorlagen: Vec<Mail> = vorlagen
        .into_iter()
        .enumerate()
        .map(|(i, m)| Mail { id: format!("m{i}"), ordner: 0, unterhaltung: ["", "a", "b"][i % 3].into(), ..m })
        .collect();
    let stand =
        |m: &Mail| (m.id.clone(), Stand { ordner: 0, gelesen: m.gelesen, fahne: m.fahne, kategorien: m.kategorien.clone() });
    let mut server = Server { mails: vorlagen.iter().map(stand).collect(), neue_namen: HashMap::new(), umbenannt: 0 };
    let zahlen = |s: &Server| -> Vec<(usize, usize)> {
        let je = |o| s.mails.iter().filter(move |m| m.1.ordner == o);
        (0..ORDNER).map(|o| (je(o).count(), je(o).filter(|m| !m.1.gelesen).count())).collect()
    };
    let (k, o) = ordner();
    let mut p = Postfach::vom_server(k, o, zahlen(&server), quelle.heute());
    p.lesen = *z.eins(&[Lesen::Sofort, Lesen::Weiter, Lesen::Selbst]);
    p.weiter = z.prozent(70);
    p.einordnen(0, liste(&vorlagen, &server, 0), true, true);
    let (mut hin, mut her): (VecDeque<Auftrag>, VecDeque<Antwort>) = Default::default();
    let mut getan = vec![];
    let bearbeiten =
        |hin: &mut VecDeque<Auftrag>, her: &mut VecDeque<Antwort>, server: &mut Server, z: &mut Zufall| match hin.pop_front() {
            Some(Auftrag::Schritt(s)) => {
                let r = server.tun(&s, z);
                her.push_back(Antwort::Schritt(s, r));
            }
            Some(Auftrag::Liste(o)) => her.push_back(Antwort::Liste(o, liste(&vorlagen, server, o))),
            None => {}
        };
    let ankommen = |p: &mut Postfach, her: &mut VecDeque<Antwort>| match her.pop_front() {
        Some(Antwort::Schritt(s, r)) => {
            p.bestaetigt(&s, r);
        }
        Some(Antwort::Liste(o, l)) => p.einordnen(o, l, true, true),
        None => {}
    };
    for _ in 0..z.bis(40) + 3 {
        let zeilen = p.zeilen().len();
        let zeile = z.bis(zeilen);
        let was = z.bis(20);
        getan.push((was, zeile));
        match was {
            0..=2 => p.oeffnen(zeile),
            3 => p.dazu(zeile),
            4 => p.bis(zeile, z.prozent(50)),
            5 => p.gelesen_merken(false),
            6 => p.gelesen_merken(true),
            7 => {
                let f = *z.eins(&[Fahne::Keine, Fahne::Erledigt, Fahne::Offen(None)]);
                p.kennzeichnen(&p.ausgewaehlt(), f);
            }
            8 | 9 => {
                let art = *z.eins(&[Art::Geloescht, Art::Archiv]);
                p.ablegen(&p.ausgewaehlt(), art);
            }
            10 => {
                p.verschieben(&p.ausgewaehlt(), z.bis(ORDNER));
            }
            11 => {
                p.zurueckholen();
            }
            12 => {
                p.vernichten(&p.ausgewaehlt());
            }
            13 => {
                let o = z.bis(ORDNER);
                p.ordner_oeffnen(o);
                if listen {
                    hin.push_back(Auftrag::Liste(o));
                }
            }
            14 if z.prozent(30) => p.unterhaltungen_zeigen(z.prozent(70)),
            14 if z.prozent(50) => {
                if let Some(i) = p.gewaehlt() {
                    p.faden_klappen(i, z.prozent(50));
                }
            }
            14 => p.filtern(*z.eins(&[Filter::Alle, Filter::Ungelesen, Filter::Fahne])),
            15 => p.suche(z.eins(&["", "jana", "zzz"])),
            16 | 17 => {
                let k = Kategorie::neu(z.eins(&["Wichtiger Kunde", "Rechnung", "rechnung", "Privat"]));
                p.kategorisieren(&p.ausgewaehlt(), k, z.prozent(60));
            }
            18 => {
                p.als_junk(&p.ausgewaehlt(), z.prozent(60));
            }
            _ => {}
        }
        hin.extend(p.schritte().into_iter().map(Auftrag::Schritt));
        p.stimmt().map_err(|f| format!("{f} nach {getan:?}"))?;
        for _ in 0..z.bis(3) {
            bearbeiten(&mut hin, &mut her, &mut server, &mut z);
        }
        for _ in 0..z.bis(3) {
            ankommen(&mut p, &mut her);
            hin.extend(p.schritte().into_iter().map(Auftrag::Schritt));
            p.stimmt().map_err(|f| format!("{f} nach {getan:?}"))?;
        }
    }
    while !hin.is_empty() || !her.is_empty() {
        bearbeiten(&mut hin, &mut her, &mut server, &mut z);
        ankommen(&mut p, &mut her);
    }
    let da: HashMap<&str, &Mail> = (0..).map_while(|i| p.mail(i)).map(|m| (m.id.as_str(), m)).collect();
    for (id, s) in &server.mails {
        let Some(m) = da.get(id.as_str()) else { return Err(format!("{id} fehlt nach {getan:?}")) };
        let app = Stand { ordner: m.ordner, gelesen: m.gelesen, fahne: m.fahne, kategorien: m.kategorien.clone() };
        if app != *s {
            return Err(format!("{id}: App {app:?}, Server {s:?}, nach {getan:?}"));
        }
    }
    if !listen {
        let app: Vec<_> = (0..ORDNER).map(|o| (p.gesamt(o).unwrap_or(0), p.ungelesen(o))).collect();
        if app != zahlen(&server) {
            return Err(format!("Zahlen: App {app:?}, Server {:?}, nach {getan:?}", zahlen(&server)));
        }
    }
    Ok(())
}

fn viele(listen: bool) {
    let laeufe = std::env::var("NUTZER_LAEUFE").ok().and_then(|n| n.parse().ok()).unwrap_or(3000);
    let ab = std::env::var("NUTZER_START").ok().and_then(|n| n.parse().ok()).unwrap_or(0);
    let schlecht: Vec<_> = (ab..ab + laeufe).filter_map(|s| lauf(s, listen).err().map(|f| (s, f))).collect();
    let kuerzester = schlecht.iter().min_by_key(|(_, f)| f.len());
    assert!(schlecht.is_empty(), "{} von {laeufe} Läufen falsch. Start {:?}", schlecht.len(), kuerzester);
}

#[test]
fn postfach_wie_der_server() {
    viele(false);
}

#[test]
fn postfach_wie_der_server_mit_alten_listen() {
    viele(true);
}
