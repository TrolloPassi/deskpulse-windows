//! Kontakte, Aufgaben, Regeln, Abwesenheit, Kategorien und die Leute, mit denen man zu tun hat.

use super::{kalender::punkt, *};
use crate::{
    Abwesend, Aufgabe, AufgabeTat, Aussen, Kontakt, KontaktTat, Person, Regel, Regeln,
    zeit::{ganzer_tag, iana, iso},
};

const KONTAKT: &str = "id,displayName,emailAddresses,companyName,businessPhones,homePhones,mobilePhone";

fn worte(v: &Value) -> Vec<&str> {
    liste(v).iter().filter_map(Value::as_str).filter(|t| !t.is_empty()).collect()
}

fn kontakt(k: &Value) -> Kontakt {
    let erstes = |n: &str| worte(&k[n]).first().map_or(String::new(), |t| t.to_string());
    let telefon = erstes("businessPhones");
    Kontakt {
        id: text(k, "id").into(),
        name: text(k, "displayName").into(),
        adresse: k["emailAddresses"].get(0).map_or("", |a| text(a, "address")).into(),
        firma: text(k, "companyName").into(),
        telefon: if telefon.is_empty() { erstes("homePhones") } else { telefon },
        handy: text(k, "mobilePhone").into(),
    }
}

/// Nur was sich geändert hat. Weitere Adressen und Nummern bleiben, wie sie sind.
fn kontakt_json(da: &Value, alt: &Kontakt, neu: &Kontakt) -> Value {
    let mut aus = json!({});
    let (name, adresse) = (neu.name.trim(), neu.adresse.trim());
    if alt.name != neu.name {
        aus["displayName"] = json!(name);
        // Sonst zeigte Outlook weiter den alten.
        let (vorn, hinten) = name.rsplit_once(' ').unwrap_or((name, ""));
        aus["givenName"] = json!(vorn);
        aus["surname"] = json!(hinten);
    }
    let ersetzt = |feld: &str, erster: Option<Value>| {
        let rest = liste(&da[feld]).iter().skip(1).cloned();
        json!(erster.into_iter().chain(rest).collect::<Vec<_>>())
    };
    if alt.adresse != neu.adresse || (alt.name != neu.name && !adresse.is_empty()) {
        let erster =
            (!adresse.is_empty()).then(|| json!({"address": adresse, "name": if name.is_empty() { adresse } else { name }}));
        aus["emailAddresses"] = ersetzt("emailAddresses", erster);
    }
    if alt.firma != neu.firma {
        aus["companyName"] = json!(neu.firma.trim());
    }
    if alt.telefon != neu.telefon {
        let privat = worte(&da["businessPhones"]).is_empty() && !worte(&da["homePhones"]).is_empty();
        let feld = if privat { "homePhones" } else { "businessPhones" };
        let nummer = neu.telefon.trim();
        aus[feld] = ersetzt(feld, (!nummer.is_empty()).then(|| json!(nummer)));
    }
    if alt.handy != neu.handy {
        let h = neu.handy.trim();
        aus["mobilePhone"] = if h.is_empty() { Value::Null } else { json!(h) };
    }
    aus
}

fn regel(r: &Value) -> Regel {
    let (mut wenn, mut tut, mut nach) = (vec![], vec![], None);
    let leute = |v: &Value| -> String {
        let je = |w: Wer| if w.name.is_empty() { w.adresse } else { w.name };
        leute(v).into_iter().map(je).collect::<Vec<_>>().join(t!(" oder "))
    };
    let gesetzt = |v: &&Value| !v.is_null() && **v != json!(false) && v.as_array().is_none_or(|a| !a.is_empty());
    for (was, v) in r["conditions"].as_object().into_iter().flatten().filter(|(_, v)| gesetzt(v)) {
        let oder = || worte(v).join(t!(" oder "));
        let zitat = || worte(v).join(t!("“ oder „"));
        wenn.push(match was.as_str() {
            "fromAddresses" => tf!("von {}", leute(v)),
            "senderContains" => tf!("von {}", oder()),
            "sentToAddresses" => tf!("an {}", leute(v)),
            "recipientContains" => tf!("an {}", oder()),
            "subjectContains" => tf!("im Betreff „{}“", zitat()),
            "bodyOrSubjectContains" => tf!("im Text „{}“", zitat()),
            "hasAttachments" => t!("mit Anhang").into(),
            _ => t!("weitere Bedingungen").into(),
        });
    }
    if r["exceptions"].as_object().is_some_and(|e| e.values().any(|v| gesetzt(&v))) {
        wenn.push(t!("mit Ausnahmen").into());
    }
    for (was, v) in r["actions"].as_object().into_iter().flatten().filter(|(_, v)| gesetzt(v)) {
        match was.as_str() {
            "moveToFolder" => nach = v.as_str().map(String::from),
            "stopProcessingRules" => {}
            "delete" | "permanentDelete" => tut.push(t!("löschen").to_string()),
            "forwardTo" | "forwardAsAttachmentTo" | "redirectTo" => tut.push(tf!("weiterleiten an {}", leute(v))),
            "markAsRead" => tut.push(t!("als gelesen merken").into()),
            _ => tut.push("mehr".into()),
        }
    }
    wenn.dedup();
    tut.dedup();
    Regel {
        id: text(r, "id").into(),
        name: text(r, "displayName").into(),
        an: r["isEnabled"] == true && r["hasError"] != true,
        wenn: wenn.join(", "),
        nach,
        tut: tut.join(", "),
        rang: r["sequence"].as_i64().unwrap_or(0) as i32,
    }
}

impl Graph {
    pub(super) fn kontakte_holen(&mut self) -> Erg<Vec<Kontakt>> {
        let da = self.alle(&format!("{ICH}/contacts?$top=500&$select={KONTAKT}"))?;
        let mut aus: Vec<_> = da.iter().map(kontakt).collect();
        aus.sort_by_cached_key(|k| k.name.to_lowercase());
        Ok(aus)
    }

    pub(super) fn kontakt_aendern(&mut self, tat: &KontaktTat) -> Erg<()> {
        let pfad = |id: &str| format!("{ICH}/contacts/{}", maskiert(id));
        match tat {
            KontaktTat::Neu(n) => {
                let was = kontakt_json(&Value::Null, &Kontakt::default(), n);
                self.ruf("POST", &format!("{ICH}/contacts"), Some(&was))
            }
            KontaktTat::Aendern { alt, neu } => {
                let da = self.frage(&format!("{}?$select={KONTAKT}", pfad(&alt.id)))?;
                let was = kontakt_json(&da, alt, neu);
                if was == json!({}) {
                    return Ok(());
                }
                self.ruf("PATCH", &pfad(&alt.id), Some(&was))
            }
            KontaktTat::Weg(id) => self.ruf("DELETE", &pfad(id), None),
        }
        .map(|_| ())
    }

    /// Die Leute, mit denen man zu tun hat, in einer Firma auch die Kollegen.
    pub(super) fn leute_suchen(&mut self, suche: &str) -> Erg<Vec<Person>> {
        let was = suche.replace(['"', '\\'], " ");
        if was.trim().is_empty() {
            return Ok(vec![]);
        }
        let felder = "displayName,department,phones,scoredEmailAddresses";
        let v =
            self.frage(&format!("{ICH}/people?$top=50&$select={felder}&$search={}", maskiert(&format!("\"{}\"", was.trim()))))?;
        let je = |p: &Value| {
            let adresse = p["scoredEmailAddresses"].get(0).map_or("", |a| text(a, "address"));
            adresse.contains('@').then(|| Person {
                name: text(p, "displayName").into(),
                adresse: adresse.into(),
                abteilung: text(p, "department").into(),
                telefon: p["phones"].get(0).map_or("", |t| text(t, "number")).into(),
            })
        };
        Ok(liste(&v["value"]).iter().filter_map(je).collect())
    }

    pub(super) fn aufgaben_holen(&mut self) -> Erg<Vec<Aufgabe>> {
        let listen = self.alle(&format!("{ICH}/todo/lists"))?;
        let mut aus = vec![];
        // Mails mit Fahne stehen schon in der App.
        for l in listen.iter().filter(|l| l["wellknownListName"] != "flaggedEmails").map(|l| text(l, "id")) {
            let pfad = format!("{ICH}/todo/lists/{}/tasks?$top=100&$filter=status%20ne%20'completed'", maskiert(l));
            aus.extend(self.alle(&pfad)?.iter().map(|a| Aufgabe {
                id: format!("{l}/{}", text(a, "id")),
                titel: text(a, "title").into(),
                faellig: ganzer_tag(&format!("{}Z", text(&a["dueDateTime"], "dateTime")), self.zone),
                serie: a["recurrence"].is_object(),
            }));
        }
        aus.sort_by_key(|a| (a.faellig.is_none(), a.faellig));
        Ok(aus)
    }

    pub(super) fn aufgabe_aendern(&mut self, tat: &AufgabeTat) -> Erg<()> {
        match tat {
            AufgabeTat::Neu(titel, faellig) => {
                let listen = self.alle(&format!("{ICH}/todo/lists"))?;
                let l = listen.iter().find(|l| l["wellknownListName"] == "defaultList").or(listen.first());
                let l = l.ok_or_else(|| Fehler::Fehlt(t!("Dieser Server kennt keine Aufgaben.").into()))?;
                let mut was = json!({"title": titel.trim()});
                if let Some(tag) = faellig {
                    was["dueDateTime"] = json!({"dateTime": iso(Zeit::neu(*tag, 0)), "timeZone": iana()});
                }
                self.ruf("POST", &format!("{ICH}/todo/lists/{}/tasks", maskiert(text(l, "id"))), Some(&was))
            }
            AufgabeTat::Erledigt(id, ja) => {
                let (l, id) = id.split_once('/').ok_or_else(|| Fehler::Antwort(t!("keine Kennung").into()))?;
                let was = json!({"status": if *ja { "completed" } else { "notStarted" }});
                self.ruf("PATCH", &format!("{ICH}/todo/lists/{}/tasks/{}", maskiert(l), maskiert(id)), Some(&was))
            }
        }
        .map(|_| ())
    }

    pub(super) fn regeln_holen(&mut self) -> Erg<Regeln> {
        let da = self.alle(&format!("{ICH}/mailFolders/inbox/messageRules"))?;
        let mut liste: Vec<_> = da.iter().map(regel).collect();
        liste.sort_by_key(|r| r.rang);
        Ok(Regeln { liste, von_outlook: false })
    }

    pub(super) fn regel_dazu(&mut self, von: &str, ordner: &str) -> Erg<()> {
        // Die neue kommt nach allen anderen dran.
        let rang = self.regeln_holen()?.liste.iter().map(|r| r.rang).max().unwrap_or(0).max(0) + 1;
        let was = json!({
            "displayName": von, "sequence": rang, "isEnabled": true,
            "conditions": {"fromAddresses": schreiben::adressen(&[von.into()])},
            "actions": {"moveToFolder": ordner},
        });
        self.ruf("POST", &format!("{ICH}/mailFolders/inbox/messageRules"), Some(&was)).map(|_| ())
    }

    pub(super) fn regel_loeschen(&mut self, id: &str) -> Erg<()> {
        self.ruf("DELETE", &format!("{ICH}/mailFolders/inbox/messageRules/{}", maskiert(id)), None).map(|_| ())
    }

    pub(super) fn abwesenheit(&mut self) -> Erg<Abwesend> {
        let a = self.frage(&format!("{ICH}/mailboxSettings/automaticRepliesSetting"))?;
        let zeit = || Some((punkt(&a["scheduledStartDateTime"], self.zone)?, punkt(&a["scheduledEndDateTime"], self.zone)?));
        Ok(Abwesend {
            an: !matches!(text(&a, "status"), "" | "disabled"),
            zeit: if a["status"] == "scheduled" { zeit() } else { None },
            innen: text(&a, "internalReplyMessage").into(),
            aussen: text(&a, "externalReplyMessage").into(),
            wer: match text(&a, "externalAudience") {
                "all" => Aussen::Alle,
                "contactsOnly" => Aussen::Bekannte,
                _ => Aussen::Niemand,
            },
        })
    }

    pub(super) fn abwesenheit_setzen(&mut self, a: &Abwesend) -> Erg<()> {
        let mut was = json!({
            "status": match (a.an, a.zeit) { (false, _) => "disabled", (_, None) => "alwaysEnabled", _ => "scheduled" },
            "externalAudience": match a.wer { Aussen::Alle => "all", Aussen::Bekannte => "contactsOnly", Aussen::Niemand => "none" },
            "internalReplyMessage": a.innen,
            "externalReplyMessage": a.aussen,
        });
        if let Some((von, bis)) = a.zeit {
            let je = |z: Zeit| json!({"dateTime": z.als_utc(self.zone).trim_end_matches('Z'), "timeZone": "UTC"});
            was["scheduledStartDateTime"] = je(von);
            was["scheduledEndDateTime"] = je(bis);
        }
        self.ruf("PATCH", &format!("{ICH}/mailboxSettings"), Some(&json!({"automaticRepliesSetting": was}))).map(|_| ())
    }

    pub(super) fn kategorien_holen(&mut self) -> Erg<Vec<(String, i32)>> {
        let da = self.alle(&format!("{ICH}/outlook/masterCategories"))?;
        let farbe = |k: &Value| text(k, "color").strip_prefix("preset").and_then(|n| n.parse().ok()).unwrap_or(-1);
        Ok(da.iter().map(|k| (text(k, "displayName").to_string(), farbe(k))).collect())
    }

    pub(super) fn kategorie_dazu(&mut self, name: &str, farbe: i32) -> Erg<()> {
        let farbe = if (0..25).contains(&farbe) { format!("preset{farbe}") } else { "none".into() };
        let was = json!({"displayName": name.trim(), "color": farbe});
        self.ruf("POST", &format!("{ICH}/outlook/masterCategories"), Some(&was)).map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::graph;
    use super::*;

    #[test]
    fn kontakt_behaelt_den_rest() {
        let da = json!({"id": "K", "displayName": "Jana Weber", "companyName": "Firma", "businessPhones": ["1", "2"],
            "emailAddresses": [{"address": "jana@firma.example"}, {"address": "jana@privat.example"}]});
        let alt = kontakt(&da);
        let neu = Kontakt { adresse: "j.weber@firma.example".into(), telefon: "3".into(), ..alt.clone() };
        let (mut g, gefragt) = graph(&[(200, &da.to_string()), (200, "{}")]);
        g.kontakt_tun(&KontaktTat::Aendern { alt, neu }).unwrap();
        let f = &gefragt.borrow()[1];
        assert!(f.starts_with("PATCH") && f.contains("j.weber@firma.example") && f.contains("jana@privat.example"), "{f}");
        assert!(f.contains(r#""businessPhones":["3","2"]"#) && !f.contains("companyName") && !f.contains("displayName"), "{f}");
    }

    #[test]
    fn aufgaben() {
        let listen = json!({"value": [{"id": "F", "wellknownListName": "flaggedEmails"}, {"id": "L", "wellknownListName": "defaultList"}]}).to_string();
        let da = json!({"value": [{"id": "1", "title": "ohne"}, {"id": "2", "title": "bald", "dueDateTime": {"dateTime": "2026-12-29T23:00:00.0000000", "timeZone": "UTC"}}]}).to_string();
        let (mut g, gefragt) = graph(&[(200, &listen), (200, &da), (200, "{}")]);
        let a = g.aufgaben().unwrap();
        assert_eq!((a[0].id.as_str(), a[0].faellig, a[1].faellig), ("L/2", Datum::neu(2026, 12, 30), None));
        g.aufgabe_tun(&AufgabeTat::Erledigt("L/2".into(), true)).unwrap();
        assert!(gefragt.borrow()[2].starts_with("PATCH /v1.0/me/todo/lists/L/tasks/2 "));
    }

    #[test]
    fn regeln_und_abwesenheit() {
        let r = json!({"value": [{"id": "R", "displayName": "Backup", "sequence": 2, "isEnabled": true,
            "conditions": {"subjectContains": ["Backup", "Sicherung"], "hasAttachments": null}, "actions": {"moveToFolder": "O", "stopProcessingRules": true}}]});
        let (mut g, gefragt) = graph(&[(200, &r.to_string()), (200, &r.to_string()), (201, "{}"), (200, "{}")]);
        let l = g.regeln().unwrap().liste;
        assert_eq!(
            (l[0].wenn.as_str(), l[0].nach.as_deref(), l[0].tut.as_str()),
            ("im Betreff „Backup“ oder „Sicherung“", Some("O"), "")
        );
        g.regel_neu("tom@firma.example", "Z").unwrap();
        assert!(gefragt.borrow()[2].contains(r#""sequence":3"#));
        let tag = |t| Zeit::neu(Datum::neu(2026, 12, t).unwrap(), 540);
        g.abwesend_setzen(&Abwesend { an: true, zeit: Some((tag(29), tag(30))), ..Abwesend::default() }).unwrap();
        let f = &gefragt.borrow()[3];
        assert!(
            f.contains(r#""status":"scheduled""#)
                && f.contains("2026-12-29T08:00:00")
                && f.contains(r#""externalAudience":"none""#),
            "{f}"
        );
    }
}
