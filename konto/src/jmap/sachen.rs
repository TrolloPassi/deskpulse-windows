//! Kontakte und das Adressbuch der Firma.

use super::*;
use deskpulse_kern::t;
use std::time::{Duration, Instant};

/// Mehr Kontakte auf einmal gibt kaum ein Server her.
const JE: usize = 250;
/// Bis zu dieser Größe merkt sich die App das ganze Adressbuch.
const LEUTE: usize = 500;
const FRISCH: Duration = Duration::from_secs(600);

fn erster<'a>(k: &'a Value, was: &str, passt: impl Fn(&Value) -> bool) -> Option<(&'a String, &'a Value)> {
    k[was].as_object()?.iter().find(|(_, v)| passt(v))
}

fn handy(v: &Value) -> bool {
    v["features"]["mobile"] == true || v["features"]["cell"] == true
}

fn telefon(v: &Value) -> bool {
    !handy(v) && v["features"]["fax"] != true
}

fn egal(_: &Value) -> bool {
    true
}

fn name(k: &Value) -> String {
    let n = &k["name"];
    if !text(n, "full").trim().is_empty() {
        return text(n, "full").trim().into();
    }
    let teile = |art: &str| {
        liste(&n["components"]).iter().filter(|c| text(c, "kind") == art).map(|c| text(c, "value")).collect::<Vec<_>>()
    };
    [teile("given"), teile("surname")].concat().join(" ")
}

fn kontakt(id: String, k: &Value) -> Kontakt {
    let wert = |was: &str, feld: &str, passt: fn(&Value) -> bool| {
        erster(k, was, passt).map_or("", |(_, v)| text(v, feld)).trim_start_matches("tel:").trim().to_string()
    };
    Kontakt {
        id,
        name: name(k),
        adresse: wert("emails", "address", egal),
        firma: wert("organizations", "name", egal),
        telefon: wert("phones", "number", telefon),
        handy: wert("phones", "number", handy),
    }
}

impl Jmap {
    pub(super) fn kontakte_holen(&mut self) -> Erg<Vec<Kontakt>> {
        let k = self.konto(KONTAKTE, "Kontakte")?;
        let (mut aus, mut ab) = (vec![], 0);
        loop {
            let a = self.rufen(
                &[KONTAKTE],
                &[
                    ("ContactCard/query", json!({"accountId": k, "position": ab, "limit": JE})),
                    (
                        "ContactCard/get",
                        json!({"accountId": k, "#ids": {"resultOf": "0", "name": "ContactCard/query", "path": "/ids"}, "properties": ["id", "kind", "name", "emails", "phones", "organizations"]}),
                    ),
                ],
            )?;
            let n = liste(&a[0]["ids"]).len();
            let einer = |c: &&Value| !matches!(text(c, "kind"), "group" | "location" | "device");
            aus.extend(liste(&a[1]["list"]).iter().filter(einer).map(|c| kontakt(text(c, "id").into(), c)));
            ab += n;
            if n < JE {
                break;
            }
        }
        aus.sort_by_cached_key(|k| k.name.to_lowercase());
        Ok(aus)
    }

    pub(super) fn kontakt_aendern(&mut self, tat: &KontaktTat) -> Erg<()> {
        let k = self.konto(KONTAKTE, "Kontakte")?;
        let was = match tat {
            KontaktTat::Neu(n) => {
                let gefragt = json!({"accountId": k, "ids": null, "properties": ["id", "isDefault"]});
                let a = self.rufen(&[KONTAKTE], &[("AddressBook/get", gefragt)])?;
                let alle = liste(&a[0]["list"]);
                let buch = alle.iter().find(|b| b["isDefault"] == true).or(alle.first());
                let buch = buch
                    .map(|b| text(b, "id"))
                    .ok_or_else(|| Fehler::Fehlt(t!("In diesem Konto gibt es kein Adressbuch.").into()))?;
                let mut c = json!({"@type": "Card", "version": "1.0", "kind": "individual", "addressBookIds": {buch: true}});
                aendern(&Value::Null, &Kontakt::default(), n).into_iter().for_each(|(k, v)| c[k] = v);
                json!({"accountId": k, "create": {"k": c}})
            }
            KontaktTat::Aendern { alt, neu } => {
                let gefragt = json!({"accountId": k, "ids": [alt.id], "properties": ["emails", "phones", "organizations"]});
                let a = self.rufen(&[KONTAKTE], &[("ContactCard/get", gefragt)])?;
                let da = a[0]["list"].get(0).ok_or_else(|| Fehler::Fehlt(t!("Den Kontakt gibt es nicht mehr.").into()))?;
                let was = aendern(da, alt, neu);
                if was.is_empty() {
                    return Ok(());
                }
                json!({"accountId": k, "update": {&alt.id: was}})
            }
            KontaktTat::Weg(id) => json!({"accountId": k, "destroy": [id]}),
        };
        self.tun(&[KONTAKTE], &[("ContactCard/set", was)]).map(|_| ())
    }

    /// Der Server findet nur ganze Wörter. „Ja“ soll aber schon Jana finden, darum sucht die App selbst.
    pub(super) fn leute_suchen(&mut self, suche: &str) -> Erg<Vec<Person>> {
        let k = self.konto(PERSONEN, t!("Personen"))?;
        let worte: Vec<String> = suche.split_whitespace().map(str::to_lowercase).collect();
        if self.leute.as_ref().is_none_or(|(seit, _)| seit.elapsed() > FRISCH) {
            let da = self.leute_holen(&k, json!({"type": "individual"}))?;
            self.leute = Some((Instant::now(), da));
        }
        let gemerkt = self.leute.as_ref().map_or(&[][..], |(_, l)| l);
        let voll = gemerkt.len() >= LEUTE;
        let mut aus: Vec<Person> = gemerkt.iter().filter(|p| passt(p, &worte)).cloned().collect();
        // In einer großen Firma fehlt in der Liste jemand. Dann hilft nur das längste ganze Wort.
        if let Some(w) = worte.iter().max_by_key(|w| w.len()).filter(|_| voll) {
            for p in self.leute_holen(&k, json!({"type": "individual", "text": w}))? {
                if passt(&p, &worte) && !aus.contains(&p) {
                    aus.push(p);
                }
            }
        }
        aus.truncate(50);
        Ok(aus)
    }

    fn leute_holen(&mut self, k: &str, filter: Value) -> Erg<Vec<Person>> {
        let a = self.rufen(
            &[PERSONEN],
            &[
                ("Principal/query", json!({"accountId": k, "filter": filter, "limit": LEUTE})),
                (
                    "Principal/get",
                    json!({"accountId": k, "#ids": {"resultOf": "0", "name": "Principal/query", "path": "/ids"}, "properties": ["name", "description", "email"]}),
                ),
            ],
        )?;
        let person = |p: &Value| Person {
            name: [text(p, "description"), text(p, "name")].into_iter().find(|s| !s.is_empty()).unwrap_or("").into(),
            adresse: text(p, "email").into(),
            abteilung: String::new(),
            telefon: String::new(),
        };
        Ok(liste(&a[1]["list"]).iter().map(person).collect())
    }
}

/// Jedes Wort muss am Anfang eines Namens oder der Adresse stehen, egal in welcher Reihenfolge.
fn passt(p: &Person, worte: &[String]) -> bool {
    let da = format!("{} {}", p.name, p.adresse).to_lowercase();
    let mut teile = da.split(|c: char| !c.is_alphanumeric()).collect::<Vec<_>>();
    let ganz = p.adresse.to_lowercase();
    teile.push(&ganz);
    worte.iter().all(|w| teile.iter().any(|t| t.starts_with(w.as_str())))
}

/// Nur, was anders ist. Weitere Nummern und Adressen des Kontakts bleiben, wie sie sind.
fn aendern(da: &Value, alt: &Kontakt, neu: &Kontakt) -> Map<String, Value> {
    let mut aus = Map::new();
    if alt.name != neu.name {
        aus.insert("name".into(), json!({"full": neu.name.trim()}));
    }
    let mut feld = |was: &str, unter: &str, passt: fn(&Value) -> bool, a: &str, n: &str, dazu: Value| {
        if a == n {
            return;
        }
        let mut frisch = dazu;
        frisch[unter] = json!(n.trim());
        match (erster(da, was, passt), n.trim().is_empty()) {
            (Some((k, _)), true) => aus.insert(format!("{was}/{}", schluessel(k)), Value::Null),
            (Some((k, _)), false) => aus.insert(format!("{was}/{}/{unter}", schluessel(k)), json!(n.trim())),
            (None, true) => None,
            (None, false) => {
                let k = if unter == "number" && frisch["features"]["mobile"] == true { "dp-handy" } else { "dp" };
                if da[was].is_object() {
                    aus.insert(format!("{was}/{k}"), frisch)
                } else {
                    // Gibt es das Feld noch gar nicht, muss es als Ganzes kommen.
                    let mut ganz = aus.remove(was).unwrap_or_else(|| json!({}));
                    ganz[k] = frisch;
                    aus.insert(was.into(), ganz)
                }
            }
        };
    };
    feld("emails", "address", egal, &alt.adresse, &neu.adresse, json!({}));
    feld("organizations", "name", egal, &alt.firma, &neu.firma, json!({}));
    feld(
        "phones",
        "number",
        telefon,
        &alt.telefon,
        &neu.telefon,
        json!({"features": {"voice": true}, "contexts": {"work": true}}),
    );
    feld("phones", "number", handy, &alt.handy, &neu.handy, json!({"features": {"mobile": true}}));
    aus
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kontakt_lesen_und_aendern() {
        let da = json!({
            "name": {"components": [{"kind": "surname", "value": "Weber"}, {"kind": "given", "value": "Jana"}]},
            "emails": {"a": {"address": "jana@nord.example"}, "b": {"address": "privat@nord.example"}},
            "phones": {"f": {"number": "1", "features": {"fax": true}}, "m": {"number": "tel:0170 2", "features": {"mobile": true}}},
        });
        let alt = kontakt("1".into(), &da);
        assert_eq!((alt.name.as_str(), alt.adresse.as_str()), ("Jana Weber", "jana@nord.example"));
        assert_eq!((alt.telefon.as_str(), alt.handy.as_str(), alt.firma.as_str()), ("", "0170 2", ""));
        let neu = Kontakt {
            adresse: "neu@nord.example".into(),
            telefon: "0201".into(),
            handy: String::new(),
            firma: "Nord".into(),
            ..alt.clone()
        };
        let was = Value::from(aendern(&da, &alt, &neu));
        assert_eq!(was["emails/a/address"], "neu@nord.example");
        assert_eq!(was["phones/dp"]["number"], "0201");
        assert_eq!(was["organizations"]["dp"]["name"], "Nord");
        assert!(was.get("phones/m").is_some_and(Value::is_null) && was.get("name").is_none());
        assert!(aendern(&da, &alt, &alt).is_empty());
        let frisch =
            Value::from(aendern(&Value::Null, &Kontakt::default(), &Kontakt { telefon: "1".into(), handy: "2".into(), ..neu }));
        assert_eq!((&frisch["phones"]["dp"]["number"], &frisch["phones"]["dp-handy"]["number"]), (&json!("1"), &json!("2")));
    }
}
