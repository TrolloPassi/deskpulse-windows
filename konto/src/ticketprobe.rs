//! Ein erfundenes Zammad. Die App spricht damit durch denselben Client wie mit einem echten,
//! nur verlässt keine Anfrage den PC.

use crate::{
    Erg,
    netz::{Antwort, Frage, Leitung},
    zeit::{self, Zeit},
};
use base64::prelude::*;
use deskpulse_kern::t;
use serde_json::{Map, Value, json};

const ICH: u64 = 2;
const TEAMS: [&str; 5] = ["IT", "Buchhaltung", "Einkauf", "Vertrieb", "Lager"];
const STATUS: [&str; 6] = ["new", "open", "pending reminder", "closed", "merged", "pending close"];
const PRIOS: [&str; 3] = ["1 low", "2 normal", "3 high"];
const GRUPPEN: [&str; 3] = ["Support", "Infrastruktur", "Einkauf"];

/// Nummer, Vorname, Nachname, Kürzel vor dem @ und Team.
const LEUTE: [(u64, &str, &str, &str, usize); 7] = [
    (2, "Pascal", "Beispiel", "pascal", 1),
    (3, "Tom", "Öztürk", "tom", 1),
    (4, "Jana", "Weber", "jana", 2),
    (5, "Mia", "Köhler", "mia", 3),
    (6, "Zoë", "Lang", "zoe", 4),
    (7, "Ben", "Albrecht", "ben", 5),
    (8, "Ida", "Sommer", "ida", 1),
];

struct Beilage {
    id: u64,
    name: String,
    daten: Vec<u8>,
}

struct Beitrag {
    id: u64,
    von: u64,
    text: String,
    html: bool,
    intern: bool,
    art: String,
    vom_kunden: bool,
    an: String,
    zeit: Zeit,
    beilagen: Vec<Beilage>,
}

struct Fall {
    id: u64,
    titel: String,
    /// Von 1 an gezählt, so wie bei Zammad.
    status: u64,
    prio: u64,
    gruppe: u64,
    besitzer: u64,
    kunde: u64,
    tags: Vec<String>,
    beitraege: Vec<Beitrag>,
    schritte: Vec<Value>,
    abo: Option<u64>,
    checkliste: Option<u64>,
    warten: Option<Zeit>,
    frist: Option<Zeit>,
    angelegt: Zeit,
    geaendert: Zeit,
}

impl Fall {
    fn nummer(&self) -> String {
        format!("48{:03}", self.id)
    }

    fn offen(&self) -> bool {
        matches!(self.status, 1..=3 | 6)
    }
}

struct Punkt {
    id: u64,
    liste: u64,
    text: String,
    erledigt: bool,
}

pub struct Probe {
    faelle: Vec<Fall>,
    punkte: Vec<Punkt>,
    /// Art und die beiden Tickets.
    verknuepft: Vec<(String, u64, u64)>,
    /// Nummer, Ticket, Art, gesehen und wann.
    glocken: Vec<(u64, u64, &'static str, bool, Zeit)>,
    naechste: u64,
    langsam: bool,
}

fn jetzt() -> Zeit {
    zeit::jetzt(zeit::windows_zone)
}

fn stempel(z: Zeit) -> Value {
    z.als_utc(zeit::windows_zone).into()
}

fn person(id: u64) -> Option<Value> {
    let (id, vor, nach, k, team) = LEUTE.iter().find(|l| l.0 == id)?;
    Some(json!({
        "id": id, "login": format!("{k}@firma.example"), "firstname": vor, "lastname": nach, "email": format!("{k}@firma.example"),
        "phone": format!("0123 45{id}"), "vip": *id == 4, "organization_id": team, "active": true,
    }))
}

fn name(id: u64) -> String {
    LEUTE.iter().find(|l| l.0 == id).map_or("-".into(), |l| format!("{} {}", l.1, l.2))
}

fn benannt(namen: &[&str]) -> Value {
    namen.iter().enumerate().map(|(i, n)| json!({"id": i + 1, "name": n, "active": true})).collect()
}

fn entziffern(t: &str) -> String {
    let (mut aus, b, mut i) = (vec![], t.as_bytes(), 0);
    while i < b.len() {
        let hex = t.get(i + 1..i + 3).filter(|_| b[i] == b'%').and_then(|h| u8::from_str_radix(h, 16).ok());
        aus.push(hex.unwrap_or(b[i]));
        i += if hex.is_some() { 3 } else { 1 };
    }
    String::from_utf8_lossy(&aus).into_owned()
}

fn zeigen(f: &Fall) -> Value {
    let team = LEUTE.iter().find(|l| l.0 == f.kunde).map_or(1, |l| l.4);
    json!({
        "id": f.id, "number": f.nummer(), "title": f.titel, "state": STATUS[f.status as usize - 1], "state_id": f.status,
        "priority_id": f.prio, "group_id": f.gruppe, "owner_id": f.besitzer, "customer_id": f.kunde, "customer": name(f.kunde),
        "organization": t!(TEAMS[team - 1]), "organization_id": team, "checklist_id": f.checkliste, "pending_time": f.warten.map(stempel),
        "escalation_at": f.frist.filter(|_| f.offen()).map(stempel), "created_at": stempel(f.angelegt), "updated_at": stempel(f.geaendert),
    })
}

fn beitrag_zeigen(b: &Beitrag) -> Value {
    let l = LEUTE.iter().find(|l| l.0 == b.von);
    let von = l.map_or(t!("Support").into(), |l| format!("{} {} <{}@firma.example>", l.1, l.2, l.3));
    let dateien: Vec<Value> =
        b.beilagen.iter().map(|d| json!({"id": d.id, "filename": d.name, "size": d.daten.len().to_string()})).collect();
    json!({
        "id": b.id, "from": von, "to": b.an, "body": b.text, "content_type": if b.html { "text/html" } else { "text/plain" },
        "internal": b.intern, "type": b.art, "sender": if b.vom_kunden { "Customer" } else { "Agent" },
        "created_at": stempel(b.zeit), "attachments": dateien,
    })
}

fn assets<'a>(l: impl Iterator<Item = &'a Fall>) -> Value {
    let tickets: Map<String, Value> = l.map(|f| (f.id.to_string(), zeigen(f))).collect();
    let leute: Map<String, Value> = LEUTE.iter().filter_map(|l| Some((l.0.to_string(), person(l.0)?))).collect();
    json!({"Ticket": tickets, "User": leute})
}

type Sieb = fn(&Fall, Zeit) -> bool;
const UEBERSICHTEN: [(&str, &str, Sieb); 6] = [
    ("My Assigned Tickets", "my_assigned", |f, _| f.besitzer == ICH && f.offen()),
    ("Unassigned & Open Tickets", "all_unassigned", |f, _| f.besitzer == 1 && f.status < 3),
    ("My Subscribed Tickets", "my_subscribed", |f, _| f.abo.is_some()),
    ("Open Tickets", "all_open", |f, _| f.status < 3),
    ("Pending Reached Tickets", "all_pending_reached", |f, j| f.status == 3 && f.warten.is_some_and(|w| w < j)),
    ("Escalated Tickets", "all_escalated", |f, j| f.offen() && f.frist.is_some_and(|w| w < j)),
];

impl Default for Probe {
    fn default() -> Self {
        Self::neu()
    }
}

impl Probe {
    pub fn neu() -> Self {
        let mut p = Self { faelle: vec![], punkte: vec![], verknuepft: vec![], glocken: vec![], naechste: 1_000, langsam: false };
        p.fuellen();
        p
    }

    /// Antwortet nicht ganz sofort, wie ein echter Server.
    pub fn gemaechlich() -> Self {
        Self { langsam: true, ..Self::neu() }
    }

    fn neue_id(&mut self) -> u64 {
        self.naechste += 1;
        self.naechste
    }

    fn fall(&mut self, id: u64) -> Option<&mut Fall> {
        self.faelle.iter_mut().find(|f| f.id == id)
    }

    fn notieren(&mut self, ticket: u64, art: &str, objekt: &str, feld: &str, von: &str, nach: &str) {
        let id = self.neue_id();
        if let Some(f) = self.fall(ticket) {
            f.geaendert = jetzt();
            f.schritte.push(json!({
                "id": id, "type": art, "object": objekt, "attribute": feld, "value_from": von, "value_to": nach,
                "created_by_id": ICH, "created_at": stempel(jetzt()),
            }));
        }
    }

    /// Nichts heißt: gibt es nicht. Dann antwortet der Server mit 404.
    fn antworten(&mut self, verb: &str, pfad: &str, frage: &[(String, String)], v: &Value) -> Option<Value> {
        let w: Vec<&str> = pfad.split('/').collect();
        let q = |n: &str| frage.iter().find(|(k, _)| k == n).map_or("", |(_, w)| w.as_str());
        let id = w.get(1).and_then(|i| i.parse::<u64>().ok()).unwrap_or(0);
        Some(match (verb, w[0], w.get(1).copied().unwrap_or("")) {
            ("GET", "users", "me") => person(ICH)?,
            ("GET", "users", "search") => {
                let wort = q("query").to_lowercase();
                LEUTE
                    .iter()
                    .filter(|l| if wort == "*" { l.4 == 1 } else { format!("{} {} {}@", l.1, l.2, l.3).to_lowercase().contains(&wort) })
                    .filter_map(|l| person(l.0))
                    .collect()
            }
            ("GET", "users", _) => person(id)?,
            ("GET", "ticket_states", _) => benannt(&STATUS),
            ("GET", "ticket_priorities", _) => benannt(&PRIOS),
            // Die Gruppe Einkauf hat keine Absenderadresse.
            ("GET", "groups", _) => GRUPPEN
                .iter()
                .enumerate()
                .map(|(i, n)| json!({"id": i + 1, "name": t!(n), "active": true, "email_address_id": if i < 2 { json!(1) } else { Value::Null }}))
                .collect(),
            ("GET", "macros", _) => benannt(&[t!("Lösen"), t!("Selbst übernehmen")]),
            ("GET", "text_modules", _) => json!([
                {"id": 1, "name": t!("Begrüßung"), "content": t!("Hallo #{ticket.customer.firstname},<br><br>danke für deine Nachricht."), "active": true},
                {"id": 2, "name": "Neustart", "content": t!("Starte das Gerät bitte einmal neu und sag mir, ob es danach klappt."), "active": true},
            ]),
            ("GET", "tickets", "search") => {
                let (n, s) = (q("per_page").parse().unwrap_or(50), q("page").parse::<usize>().unwrap_or(1).max(1) - 1);
                self.suchen(q("query"), q("sort_by"), q("order_by") == "desc").into_iter().skip(n * s).take(n).map(zeigen).collect()
            }
            ("GET", "tickets", _) => zeigen(self.fall(id)?),
            ("POST", "tickets", "mass_macro") => {
                for t in v["ticket_ids"].as_array()?.iter().filter_map(Value::as_u64) {
                    let was = if v["macro_id"] == 1 { json!({"state_id": 4}) } else { json!({"state_id": 2, "owner_id": ICH}) };
                    self.aendern(t, &was, false);
                }
                json!({})
            }
            ("POST", "tickets", "") => self.anlegen(v)?,
            ("POST", "tickets", _) => self.fall(id).map(|_| json!({}))?,
            ("PUT", "tickets", _) => {
                self.fall(id)?;
                self.aendern(id, v, false);
                zeigen(self.fall(id)?)
            }
            ("GET", "ticket_overviews", _) => self.uebersicht(q("view"))?,
            ("GET", "ticket_customer", _) => {
                let k = q("customer_id").parse::<u64>().ok()?;
                let von = |offen: bool| {
                    self.faelle.iter().filter(move |f| f.kunde == k && f.status != 5 && f.offen() == offen).map(|f| f.id).collect::<Vec<_>>()
                };
                json!({"ticket_ids_open": von(true), "ticket_ids_closed": von(false), "assets": assets(self.faelle.iter().filter(|f| f.kunde == k))})
            }
            ("GET", "ticket_articles", _) => {
                let f = self.fall(w.get(2)?.parse().ok()?)?;
                f.beitraege.iter().map(beitrag_zeigen).collect()
            }
            ("GET", "ticket_history", _) => {
                let s = self.fall(id)?.schritte.clone();
                json!({"history": s, "assets": assets([].into_iter())})
            }
            ("PUT", "ticket_merge", _) => self.zusammen(id, w.get(2)?),
            ("GET", "tags", _) => json!({"tags": self.fall(q("o_id").parse().ok()?)?.tags}),
            (_, "tags", _) => {
                let (t, tag) = (v["o_id"].as_u64()?, v["item"].as_str()?.to_string());
                let f = self.fall(t)?;
                f.tags.retain(|x| *x != tag);
                if verb == "POST" {
                    f.tags.push(tag.clone());
                }
                self.notieren(t, if verb == "POST" { "added" } else { "removed" }, "Ticket", "tag", "", &tag);
                json!(true)
            }
            ("GET", "links", _) => {
                let t = q("link_object_value").parse::<u64>().ok()?;
                let l: Vec<(String, u64)> = self
                    .verknuepft
                    .iter()
                    .filter(|(_, a, b)| *a == t || *b == t)
                    .map(|(k, a, b)| (k.clone(), if *a == t { *b } else { *a }))
                    .collect();
                let da = self.faelle.iter().filter(|f| l.iter().any(|(_, i)| *i == f.id));
                let links: Vec<Value> =
                    l.iter().map(|(k, i)| json!({"link_type": k, "link_object": "Ticket", "link_object_value": i})).collect();
                json!({"links": links, "assets": assets(da)})
            }
            (_, "links", _) => {
                let ziel = v["link_object_target_value"].as_u64()?;
                let nummer = v["link_object_source_number"].as_str();
                let quelle = v["link_object_source_value"]
                    .as_u64()
                    .or_else(|| self.faelle.iter().find(|f| Some(f.nummer().as_str()) == nummer).map(|f| f.id))?;
                self.verknuepft.retain(|(_, a, b)| !((*a, *b) == (quelle, ziel) || (*a, *b) == (ziel, quelle)));
                if verb == "POST" {
                    self.verknuepft.push((v["link_type"].as_str()?.into(), quelle, ziel));
                }
                json!(true)
            }
            ("GET", "mentions", _) => {
                let abo = self.fall(q("mentionable_id").parse().ok()?)?.abo;
                json!({"mentions": abo.map(|a| json!({"id": a, "user_id": ICH})).into_iter().collect::<Vec<_>>()})
            }
            ("POST", "mentions", _) => {
                let abo = self.neue_id();
                self.fall(v["mentionable_id"].as_u64()?)?.abo = Some(abo);
                json!(true)
            }
            (_, "mentions", _) => {
                self.faelle.iter_mut().find(|f| f.abo == Some(id))?.abo = None;
                json!(true)
            }
            ("GET", "checklists", _) => {
                let l: Vec<&Punkt> = self.punkte.iter().filter(|p| p.liste == id).collect();
                let da: Map<String, Value> = l
                    .iter()
                    .map(|p| (p.id.to_string(), json!({"id": p.id, "text": p.text, "checked": p.erledigt})))
                    .collect();
                let ids: Vec<String> = l.iter().map(|p| p.id.to_string()).collect();
                json!({"id": id, "sorted_item_ids": ids, "assets": {"ChecklistItem": da}})
            }
            ("POST", "checklists", _) => {
                let neu = self.neue_id();
                self.fall(v["ticket_id"].as_u64()?)?.checkliste = Some(neu);
                json!({"id": neu})
            }
            ("POST", "checklist_items", _) => {
                let (neu, liste, text) = (self.neue_id(), v["checklist_id"].as_u64()?, v["text"].as_str()?.to_string());
                self.punkte.push(Punkt { id: neu, liste, text: text.clone(), erledigt: false });
                let t = self.faelle.iter().find(|f| f.checkliste == Some(liste))?.id;
                self.notieren(t, "created", "ChecklistItem", "", "", &text);
                json!({"id": neu})
            }
            ("PUT", "checklist_items", _) => {
                let p = self.punkte.iter_mut().find(|p| p.id == id)?;
                p.erledigt = v["checked"].as_bool()?;
                let (liste, text, an) = (p.liste, p.text.clone(), p.erledigt);
                let t = self.faelle.iter().find(|f| f.checkliste == Some(liste))?.id;
                self.notieren(t, "checklist_item_checked", "Ticket", "", &text, &an.to_string());
                json!({"id": id})
            }
            ("DELETE", "checklist_items", _) => {
                self.punkte.retain(|p| p.id != id);
                json!({})
            }
            ("GET", "online_notifications", _) => self
                .glocken
                .iter()
                .map(|(id, t, art, da, z)| {
                    json!({"id": id, "o_id": t, "object": "Ticket", "type": art, "seen": da, "created_at": stempel(*z)})
                })
                .collect(),
            ("POST", "online_notifications", _) => {
                for g in &mut self.glocken {
                    g.3 = true;
                }
                json!({})
            }
            _ => return None,
        })
    }

    fn suchen(&self, frage: &str, nach: &str, abwaerts: bool) -> Vec<&Fall> {
        let wort = frage.to_lowercase();
        let mut l: Vec<&Fall> = self
            .faelle
            .iter()
            .filter(|f| {
                if wort.starts_with("state.name:") {
                    return if wort.contains("closed") { f.status == 4 } else { f.offen() };
                }
                let texte = [f.titel.clone(), f.nummer(), name(f.kunde)];
                let mut texte = texte.iter().map(String::as_str).chain(f.beitraege.iter().map(|b| b.text.as_str()));
                f.status != 5 && texte.any(|t| t.to_lowercase().contains(&wort))
            })
            .collect();
        let fern = Zeit::neu(deskpulse_kern::datum::Datum(i32::MAX / 2), 0);
        match nach {
            "created_at" => l.sort_by_key(|f| f.angelegt),
            "priority_id" => l.sort_by_key(|f| (f.prio, f.geaendert)),
            "escalation_at" => l.sort_by_key(|f| f.frist.unwrap_or(fern)),
            "state_id" => l.sort_by_key(|f| f.status),
            _ => l.sort_by_key(|f| f.geaendert),
        }
        if abwaerts {
            l.reverse();
        }
        l
    }

    fn uebersicht(&self, welche: &str) -> Option<Value> {
        let j = jetzt();
        if welche.is_empty() {
            let zeile = |(n, l, passt): &(&str, &str, Sieb)| json!({"name": n, "link": l, "count": self.faelle.iter().filter(|f| passt(f, j)).count()});
            return Some(UEBERSICHTEN.iter().map(zeile).collect());
        }
        let (.., passt) = UEBERSICHTEN.iter().find(|u| u.1 == welche)?;
        let mut l: Vec<&Fall> = self.faelle.iter().filter(|f| passt(f, j)).collect();
        l.sort_by_key(|f| std::cmp::Reverse(f.geaendert));
        let ids: Vec<Value> = l.iter().map(|f| json!({"id": f.id})).collect();
        Some(json!({"index": {"tickets": ids, "count": ids.len()}, "assets": assets(l.into_iter())}))
    }

    fn anlegen(&mut self, v: &Value) -> Option<Value> {
        let kunde = v["customer_id"].as_u64().or_else(|| {
            let m = v["customer_id"].as_str()?.strip_prefix("guess:")?;
            LEUTE.iter().find(|l| format!("{}@firma.example", l.3) == m).map(|l| l.0)
        });
        let id = self.faelle.iter().map(|f| f.id).max()? + 1;
        let tags =
            v["tags"].as_str().unwrap_or("").split(',').map(str::trim).filter(|t| !t.is_empty()).map(String::from).collect();
        self.faelle.push(Fall {
            id,
            titel: String::new(),
            status: 1,
            prio: 2,
            gruppe: 1,
            besitzer: 1,
            kunde: kunde.unwrap_or(6),
            tags,
            beitraege: vec![],
            schritte: vec![],
            abo: None,
            checkliste: None,
            warten: None,
            frist: None,
            angelegt: jetzt(),
            geaendert: jetzt(),
        });
        self.aendern(id, v, true);
        self.notieren(id, "created", "Ticket", "", "", "");
        self.fall(id).map(|f| zeigen(f))
    }

    fn aendern(&mut self, id: u64, v: &Value, still: bool) {
        let Some(f) = self.fall(id) else { return };
        let mut wandel: Vec<(&str, String, String)> = vec![];
        if let Some(t) = v["title"].as_str() {
            wandel.push(("title", std::mem::replace(&mut f.titel, t.into()), t.into()));
        }
        let mut setzen = |feld: &str, wie: &'static str, alt: &mut u64, name: &dyn Fn(u64) -> String| {
            if let Some(n) = v[feld].as_u64().filter(|n| n != alt) {
                wandel.push((wie, name(*alt), name(n)));
                *alt = n;
            }
        };
        let aus = |l: &'static [&'static str]| move |i: u64| l.get(i.wrapping_sub(1) as usize).map_or("-", |n| n).to_string();
        setzen("state_id", "state", &mut f.status, &aus(&STATUS));
        setzen("priority_id", "priority", &mut f.prio, &aus(&PRIOS));
        setzen("group_id", "group", &mut f.gruppe, &aus(&GRUPPEN));
        setzen("owner_id", "owner", &mut f.besitzer, &name);
        if let Some(z) = v["pending_time"].as_str() {
            f.warten = zeit::lokal(z, zeit::windows_zone);
        }
        f.geaendert = jetzt();
        let kunde = f.kunde;
        if v["article"].is_object() {
            let a = &v["article"];
            let vom_kunden = a["sender"] == "Customer";
            let mut beilagen = vec![];
            for d in a["attachments"].as_array().into_iter().flatten() {
                let daten = BASE64_STANDARD.decode(d["data"].as_str().unwrap_or("")).unwrap_or_default();
                beilagen.push(Beilage { id: self.neue_id(), name: d["filename"].as_str().unwrap_or("Datei").into(), daten });
            }
            let b = Beitrag {
                id: self.neue_id(),
                von: if vom_kunden { kunde } else { ICH },
                text: a["body"].as_str().unwrap_or("").into(),
                html: false,
                intern: a["internal"].as_bool().unwrap_or(false),
                art: a["type"].as_str().unwrap_or("note").into(),
                vom_kunden,
                an: a["to"].as_str().unwrap_or("").into(),
                zeit: jetzt(),
                beilagen,
            };
            if let Some(f) = self.fall(id) {
                f.beitraege.push(b);
            }
            if !still {
                self.notieren(id, "created", "Ticket::Article", "", "", "");
            }
        }
        if !still {
            for (feld, von, nach) in wandel {
                self.notieren(id, "updated", "Ticket", feld, &von, &nach);
            }
        }
    }

    fn zusammen(&mut self, id: u64, nummer: &str) -> Value {
        let ziel = self.faelle.iter().position(|f| f.nummer() == nummer);
        let (Some(von), Some(ziel)) = (self.faelle.iter().position(|f| f.id == id), ziel.filter(|z| self.faelle[*z].id != id))
        else {
            return json!({"result": "failed"});
        };
        let mut b = std::mem::take(&mut self.faelle[von].beitraege);
        self.faelle[von].status = 5;
        let z = &mut self.faelle[ziel];
        z.beitraege.append(&mut b);
        z.beitraege.sort_by_key(|b| b.zeit);
        let z = z.id;
        self.notieren(id, "merged_into", "Ticket", "", "", "");
        self.notieren(z, "received_merge", "Ticket", "", "", "");
        json!({"result": "success"})
    }

    // Anfangsdaten

    /// Wer, vor wie vielen Minuten, was, intern und auf welchem Weg.
    fn dazu(
        &mut self,
        id: u64,
        titel: &str,
        (status, prio, besitzer, kunde): (u64, u64, u64, u64),
        l: &[(u64, i64, &str, bool, &str)],
    ) -> &mut Fall {
        let vor = |m: i64| jetzt().plus(-m);
        let beitraege: Vec<Beitrag> = l
            .iter()
            .map(|(von, m, text, intern, art)| Beitrag {
                id: self.neue_id(),
                von: *von,
                text: (*text).into(),
                html: text.starts_with('<'),
                intern: *intern,
                art: (*art).into(),
                vom_kunden: *von == kunde,
                an: String::new(),
                zeit: vor(*m),
                beilagen: vec![],
            })
            .collect();
        let (von, bis) = (l.first().map_or(0, |l| l.1), l.last().map_or(0, |l| l.1));
        let schritt = json!({"id": self.neue_id(), "type": "created", "object": "Ticket", "attribute": "", "created_by_id": kunde, "created_at": stempel(vor(von))});
        self.faelle.push(Fall {
            id,
            titel: titel.into(),
            status,
            prio,
            gruppe: 1,
            besitzer,
            kunde,
            tags: vec![],
            beitraege,
            schritte: vec![schritt],
            abo: None,
            checkliste: None,
            warten: None,
            frist: None,
            angelegt: vor(von),
            geaendert: vor(bis),
        });
        let ende = self.faelle.len() - 1;
        &mut self.faelle[ende]
    }

    fn fuellen(&mut self) {
        let j = jetzt();
        let datei = |id, name: &str, daten: &[u8]| Beilage { id, name: name.into(), daten: daten.into() };
        let f = self.dazu(213, t!("Speichern auf Laufwerk D: nicht möglich"), (1, 3, 1, 4), &[
            (4, 46, t!("Hallo, seit heute Morgen kann die ganze Buchhaltung nicht mehr auf Laufwerk D: speichern. Es kommt „Nicht genügend Speicherplatz“."), false, "web"),
            (4, 44, t!("Der Monatsabschluss muss heute noch raus."), false, "web"),
        ]);
        f.tags = vec!["speicher".into()];
        f.frist = Some(j.plus(75));
        self.dazu(
            211,
            t!("Scanner im Lager liest keine Etiketten"),
            (1, 2, 1, 7),
            &[(
                7,
                95,
                t!("Moin, der Handscanner an Tor 2 piept nur noch, liest aber nichts. Der Akku ist voll."),
                false,
                "phone",
            )],
        );
        let f = self.dazu(190, t!("Arbeitsplatz für neue Kollegin einrichten"), (2, 2, 2, 5), &[
            (5, 2_900, t!("<p>Guten Morgen,</p><p>am Ersten f&auml;ngt eine neue Kollegin im Einkauf an. Sie braucht:</p><ul><li>Laptop und Dockingstation</li><li>ein Konto</li><li>Zugang zur Warenwirtschaft</li></ul><p>Viele Gr&uuml;&szlig;e<br>Mia</p>"), false, "email"),
            (2, 2_700, t!("Hallo Mia, das klappt. Ich sage Bescheid, sobald alles bereitsteht."), false, "email"),
            (2, 1_500, t!("Konto ist angelegt, der Laptop kommt morgen. Den alten bitte vorher noch löschen."), true, "note"),
            (5, 1_300, t!("Super, vielen Dank!"), false, "email"),
        ]);
        f.beitraege[0].beilagen = vec![
            datei(901, t!("Ausstattung.txt"), "Laptop 14 Zoll\r\nDockingstation\r\nZwei Bildschirme\r\nHeadset\r\n".as_bytes()),
            datei(908, t!("Einrichten.exe"), b"Nur ein Text, kein Programm."),
        ];
        f.beitraege[1].an = "mia@firma.example".into();
        (f.abo, f.checkliste) = (Some(902), Some(900));
        f.tags = vec!["onboarding".into()];
        for (id, text, erledigt) in [
            (903, t!("Konto anlegen"), true),
            (904, t!("Laptop einrichten"), false),
            (905, t!("Zugang zur Warenwirtschaft"), false),
        ] {
            self.punkte.push(Punkt { id, liste: 900, text: text.into(), erledigt });
        }
        let f = self.dazu(
            188,
            t!("Kein Netz im Besprechungsraum Elbe"),
            (2, 3, 2, 6),
            &[
                (6, 1_620, t!("Seit der letzten Woche fällt dort ständig das WLAN aus. Am Kabel geht es."), false, "email"),
                (2, 1_590, t!("Ich tausche heute den Zugangspunkt."), true, "note"),
            ],
        );
        f.gruppe = 2;
        f.frist = Some(j.plus(-130));
        let f = self.dazu(
            177,
            t!("Zertifikat für den Fernzugang erneuern"),
            (3, 2, 2, 8),
            &[
                (8, 7_300, t!("Das Zertifikat läuft Ende des Monats ab."), false, "note"),
                (2, 7_000, t!("Das neue ist beantragt, Antwort in zwei Tagen."), true, "note"),
            ],
        );
        f.gruppe = 2;
        f.warten = Some(j.plus(2_880));
        self.dazu(
            165,
            t!("Drucker im 3. Stock zieht kein Papier ein"),
            (3, 1, 3, 6),
            &[
                (6, 5_900, t!("Der Drucker neben der Küche zieht kein Papier mehr."), false, "web"),
                (3, 5_600, t!("Die Einzugsrolle ist bestellt und kommt morgen."), false, "note"),
            ],
        )
        .warten = Some(j.plus(-1_440));
        self.dazu(
            161,
            t!("Neue Lizenz für die Zeichensoftware"),
            (2, 1, 1, 7),
            &[(7, 6_800, t!("Unsere Lizenz endet bald. Könnt ihr ein Angebot einholen?"), false, "email")],
        )
        .gruppe = 3;
        self.dazu(
            158,
            t!("Passwort vergessen"),
            (4, 2, 2, 6),
            &[
                (6, 8_700, t!("Ich komme nach dem Urlaub nicht mehr rein."), false, "phone"),
                (2, 8_680, t!("Neues Passwort gesetzt, Anmeldung klappt wieder."), false, "note"),
            ],
        );
        // Genug, damit die Liste nachladen muss.
        let sachen = [
            "Maus tauschen",
            "Zugang zum Ordner Projekte",
            "Bildschirm flackert",
            "Telefon klingelt nicht",
            "Programm startet nicht",
        ];
        for i in 0..130u64 {
            let vor = 9_000 + 610 * i as i64;
            self.dazu(
                150 - i,
                t!(sachen[i as usize % sachen.len()]),
                (4, 2, 2 + i % 2, 4 + i % 4),
                &[
                    (4 + i % 4, vor + 90, t!("Könnt ihr euch das bitte ansehen?"), false, "email"),
                    (2 + i % 2, vor, t!("Ist erledigt."), false, "email"),
                ],
            );
        }
        self.verknuepft.push(("normal".into(), 211, 165));
        self.glocken = vec![(906, 213, "create", false, j.plus(-46)), (907, 190, "update", true, j.plus(-1_300))];
    }
}

impl Leitung for Probe {
    fn senden(&mut self, f: &Frage) -> Erg<Antwort> {
        if self.langsam {
            std::thread::sleep(std::time::Duration::from_millis(60));
        }
        let pfad = f.pfad.strip_prefix("/api/v1/").unwrap_or(f.pfad);
        let (pfad, frage) = pfad.split_once('?').unwrap_or((pfad, ""));
        let frage: Vec<(String, String)> =
            frage.split('&').filter_map(|t| t.split_once('=')).map(|(n, w)| (n.into(), entziffern(w))).collect();
        let v = f.inhalt.and_then(|(_, t)| serde_json::from_str(t).ok()).unwrap_or(Value::Null);
        let verb = f.verb.unwrap_or(if f.inhalt.is_some() { "POST" } else { "GET" });
        Ok(match self.antworten(verb, pfad, &frage, &v) {
            Some(v) => Antwort { status: 200, ziel: String::new(), text: v.to_string() },
            None => Antwort { status: 404, ziel: String::new(), text: "{}".into() },
        })
    }

    fn laden(&mut self, f: &Frage) -> Erg<(u32, Vec<u8>)> {
        let id = f.pfad.rsplit('/').next().and_then(|i| i.parse::<u64>().ok());
        let da = self.faelle.iter().flat_map(|f| &f.beitraege).flat_map(|b| &b.beilagen).find(|d| Some(d.id) == id);
        Ok(da.map_or((404, vec![]), |d| (200, d.daten.clone())))
    }
}
