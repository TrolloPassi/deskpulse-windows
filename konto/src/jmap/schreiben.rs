//! Was an Mails und Ordnern etwas ändert, und das Senden.

use super::*;
use crate::{
    ews::schreiben::{html as neuer_text, kennung, sauber},
    zeit::jetzt,
};
use deskpulse_kern::{datum::uhr, mail::Antwort};
use deskpulse_kern::{t, tf};

/// So viele Mails ändert eine Anfrage höchstens. Mehr als 500 lehnen Server ab.
const VIELE: usize = 200;

/// `202612280715` in UTC, so passt es in ein Schlagwort.
fn um(z: Zeit, zone: Zone) -> String {
    z.als_utc(zone).chars().filter(char::is_ascii_digit).take(12).collect()
}

pub(super) fn um_lesen(t: &str, zone: Zone) -> Option<Zeit> {
    if t.len() != 12 || !t.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    lokal(&format!("{}-{}-{}T{}:{}:00Z", &t[..4], &t[4..6], &t[6..8], &t[8..10], &t[10..]), zone)
}

/// Die Art einer Datei nach ihrer Endung. Manche Programme öffnen sie nur damit richtig.
pub(crate) fn dateiart(name: &str) -> &'static str {
    let endung = name.rsplit_once('.').map_or(String::new(), |(_, e)| e.to_lowercase());
    match endung.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "bmp" => "image/bmp",
        "pdf" => "application/pdf",
        "txt" | "log" => "text/plain",
        "csv" => "text/csv",
        "htm" | "html" => "text/html",
        "eml" => "message/rfc822",
        "zip" => "application/zip",
        "doc" => "application/msword",
        "xls" => "application/vnd.ms-excel",
        "ppt" => "application/vnd.ms-powerpoint",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        "ics" => "application/ics",
        _ => "application/octet-stream",
    }
}

/// Setzt den neuen Text oben in die alte Mail. So bleibt deren Gestaltung, wie sie ist.
pub(crate) fn darueber(neu: &str, alt: &str) -> String {
    let i = alt.to_ascii_lowercase().find("<body").and_then(|i| Some(i + alt[i..].find('>')? + 1));
    let i = i.unwrap_or(0);
    format!("{}{neu}{}", &alt[..i], &alt[i..])
}

/// Was über der alten Mail steht, wie in Outlook.
pub(crate) fn vorspann(m: &Value, zone: Zone) -> String {
    let wer = |v: &Value| -> String {
        let je = |w: Wer| if w.name.is_empty() { w.adresse } else { format!("{} <{}>", w.name, w.adresse) };
        leute(v).into_iter().map(je).collect::<Vec<_>>().join("; ")
    };
    let wann = lokal(text(m, "receivedAt"), zone).map_or(String::new(), |z| format!("{} {}", z.tag.lang(), uhr(z.minute)));
    let zeilen = [
        (t!("Von"), wer(&m["from"])),
        (t!("Gesendet"), wann),
        (t!("An"), wer(&m["to"])),
        (t!("Cc"), wer(&m["cc"])),
        (t!("Betreff"), text(m, "subject").into()),
    ];
    let je = |(was, wert): &(&str, String)| format!("<b>{was}:</b> {}<br>", crate::xml::sicher(wert));
    let zeilen: String = zeilen.iter().filter(|(_, w)| !w.is_empty()).map(je).collect();
    format!(
        r#"<br><div style="border-top:1px solid #E1E1E1;padding-top:3pt;font-family:'Segoe UI',Calibri,sans-serif;font-size:11pt">{zeilen}</div><br>"#
    )
}

/// Die Mail, auf die geantwortet wird.
#[derive(Default)]
struct Alte {
    vorspann: String,
    html: String,
    /// Bilder im Text und beim Weiterleiten auch die Dateien.
    teile: Vec<Value>,
    faden: Map<String, Value>,
}

fn adressen(l: &[String]) -> Value {
    l.iter().map(|a| json!({"email": a.trim()})).collect()
}

/// Kam sie bei niemandem an, geht sie in der App wieder auf. Kam sie nur bei manchen an, darf sie nicht noch einmal an alle.
fn zugestellt(je: &Value) -> Erg<()> {
    let alle: Vec<_> = je.as_object().into_iter().flatten().collect();
    let nicht: Vec<_> = alle.iter().filter(|(_, s)| s["delivered"] == "no").collect();
    let Some((_, erster)) = nicht.first() else { return Ok(()) };
    let grund = text(erster, "smtpReply");
    let grund = if grund.to_lowercase().contains("rate limit") {
        t!("Zu viele Mails in kurzer Zeit. Versuch es später noch einmal.").to_string()
    } else {
        tf!("Der Server sagt: {}", grund.chars().filter(|c| !c.is_control()).take(200).collect::<String>())
    };
    if nicht.len() == alle.len() {
        return Err(Fehler::Fehlt(grund));
    }
    let wer = nicht.iter().map(|(w, _)| w.as_str()).collect::<Vec<_>>().join(", ");
    Err(Fehler::Antwort(tf!("Nicht angekommen bei {wer}. {grund}"; wer, grund)))
}

impl Jmap {
    /// Holt das Konto und die Kennung, unter der es sendet.
    fn absender(&mut self, postfach: Option<&str>) -> Erg<(String, Value)> {
        let eigen = self.konto(MAIL, t!("Mails"))?;
        let konto = match postfach {
            None => eigen.clone(),
            Some(a) => self.konto_von(a).map_or(eigen.clone(), |k| k.id.clone()),
        };
        let adresse = postfach.map_or_else(|| self.name.clone(), String::from);
        let a = self.rufen(&[MAIL, SENDEN], &[("Identity/get", json!({"accountId": konto, "ids": null}))])?;
        let alle = liste(&a[0]["list"]);
        let passt = alle.iter().find(|i| text(i, "email").eq_ignore_ascii_case(&adresse));
        // Ohne eigene Kennung im geteilten Postfach darf niemand still im eigenen Namen senden.
        let ich = passt.or(alle.first().filter(|_| postfach.is_none()));
        ich.map(|i| (konto, i.clone())).ok_or_else(|| Fehler::Fehlt(t!("Mit diesem Absender darfst du nicht senden.").into()))
    }

    fn alte(&mut self, id: &str, art: Antwort, ziel: &str) -> Erg<Alte> {
        let (k, id) = self.trennen(MAIL, id)?;
        let a = self.rufen(
            &[MAIL],
            &[(
                "Email/get",
                json!({"accountId": k, "ids": [id], "properties": ["from", "to", "cc", "subject", "receivedAt", "messageId", "references", "htmlBody", "bodyValues", "attachments"], "bodyProperties": ["partId", "blobId", "type", "name", "size", "disposition", "cid"], "fetchHTMLBodyValues": true}),
            )],
        )?;
        let m = a[0]["list"]
            .get(0)
            .ok_or_else(|| Fehler::Fehlt(t!("Die Mail, auf die du antwortest, gibt es nicht mehr.").into()))?;
        let (html, text_) = inhalt(m);
        let text_ = if html { text_ } else { html::aus_text(&text_) };
        let cids = html::cids(&text_);
        let mut teile = vec![];
        for t in liste(&m["attachments"]) {
            let im_text = cids.iter().any(|c| c == cid(t));
            if !im_text && art != Antwort::Weiter {
                continue;
            }
            // Dateien gelten nur in ihrem Postfach.
            let blob = if k == ziel {
                text(t, "blobId").to_string()
            } else {
                let daten = self.herunterladen(&k, text(t, "blobId"))?;
                self.hochladen(ziel, text(t, "type"), &daten)?
            };
            let name = t["name"].as_str().or((t["type"] == "message/rfc822").then_some("Mail.eml"));
            let mut teil = json!({"blobId": blob, "type": t["type"], "name": name});
            teil["disposition"] = json!(if im_text { "inline" } else { "attachment" });
            if im_text {
                teil["cid"] = json!(cid(t));
            }
            teile.push(teil);
        }
        let mut faden = Map::new();
        if let Some(nr) = m["messageId"].get(0) {
            let mut kette = liste(&m["references"]).to_vec();
            kette.push(nr.clone());
            faden.insert("references".into(), kette.into());
            if art != Antwort::Weiter {
                faden.insert("inReplyTo".into(), json!([nr]));
            }
        }
        Ok(Alte { vorspann: vorspann(m, self.zone), html: text_, teile, faden })
    }

    pub(super) fn hinaus(&mut self, a: &Ausgang, senden: bool) -> Erg<()> {
        let (konto, ich) = self.absender(a.postfach.as_deref())?;
        // Erst aufhalten: Ging der alte Entwurf schon hinaus, käme die Mail sonst zweimal an.
        if let Some(alt) = &a.alt {
            let (k, id) = self.trennen(MAIL, alt)?;
            self.aufhalten(&k, &[id])?;
        }
        let alte = match &a.auf {
            Some((id, art)) => self.alte(id, *art, &konto)?,
            None => Alte::default(),
        };
        let neu = neuer_text(a);
        let mut teile = vec![];
        for (name, daten) in &a.dateien {
            let art = dateiart(name);
            let blob = self.hochladen(&konto, art, daten)?;
            let cid = kennung(name, daten);
            // Was im Text zu sehen ist, soll nicht noch einmal als Anhang dastehen.
            teile.push(if neu.contains(&cid) {
                json!({"blobId": blob, "type": art, "name": sauber(name), "disposition": "inline", "cid": cid})
            } else {
                json!({"blobId": blob, "type": art, "name": sauber(name), "disposition": "attachment"})
            });
        }
        teile.extend(alte.teile);
        let ganz = darueber(&(neu + &alte.vorspann), &alte.html);
        let spaeter = a.spaeter.filter(|z| *z > jetzt(self.zone));
        let entwuerfe = self.rolle(&konto, "drafts")?;
        let von = match &a.absender {
            Some(wer) => json!([{"email": wer}]),
            None => json!([{"name": ich["name"], "email": ich["email"]}]),
        };
        let mut worte = json!({"$draft": true, "$seen": true});
        if let Some(z) = a.spaeter.filter(|_| !senden || spaeter.is_some()) {
            worte[format!("{UM}{}", um(z, self.zone))] = json!(true);
        }
        let mut m = json!({
            "mailboxIds": {&entwuerfe: true},
            "keywords": worte,
            "from": von,
            "to": adressen(&a.an),
            "cc": adressen(&a.cc),
            "bcc": adressen(&a.bcc),
            "subject": sauber(a.betreff.trim()),
            "htmlBody": [{"partId": "h", "type": "text/html"}],
            "textBody": [{"partId": "t", "type": "text/plain"}],
            "bodyValues": {"h": {"value": ganz}, "t": {"value": html::als_text(&ganz)}},
        });
        m.as_object_mut().into_iter().for_each(|o| o.extend(alte.faden.clone()));
        if !teile.is_empty() {
            m["attachments"] = teile.into();
        }
        if a.wichtig {
            m[WICHTIG] = json!("high");
        }
        if a.quittung {
            m[QUITTUNG] = json!([{"email": ich["email"]}]);
        }
        let mail = self.tun(&[MAIL], &[("Email/set", json!({"accountId": konto, "create": {"m": m}}))])?;
        let mail = text(&mail[0]["created"]["m"], "id").to_string();
        if mail.is_empty() {
            return Err(Fehler::Antwort(t!("keine Kennung zur Mail").into()));
        }
        if senden && let Err(f) = self.abschicken(&konto, &mail, text(&ich, "id"), text(&ich, "email"), a, spaeter) {
            // Lehnt der Server ab, geht die Mail in der App wieder auf. Ein halber Entwurf daneben würde nur verwirren.
            if !matches!(f, Fehler::Netz(_) | Fehler::Antwort(_)) {
                let _ = self.tun(&[MAIL], &[("Email/set", json!({"accountId": konto, "destroy": [mail]}))]);
            }
            return Err(f);
        }
        // Ab hier ist sie hinaus oder gesichert. Klappt der Rest nicht, fehlt nur eine Markierung.
        if senden && let Some((id, art)) = &a.auf {
            let wort = if *art == Antwort::Weiter { "$forwarded" } else { "$answered" };
            let (k, id) = self.trennen(MAIL, id)?;
            let neu = json!({"accountId": k, "update": {id: {format!("keywords/{wort}"): true}}});
            let _ = self.tun(&[MAIL], &[("Email/set", neu)]);
        }
        if let Some(alt) = &a.alt {
            let (k, id) = self.trennen(MAIL, alt)?;
            let _ = self.tun(&[MAIL], &[("Email/set", json!({"accountId": k, "destroy": [id]}))]);
        }
        Ok(())
    }

    fn abschicken(&mut self, konto: &str, mail: &str, ich: &str, von: &str, a: &Ausgang, spaeter: Option<Zeit>) -> Erg<()> {
        let mut auftrag = json!({"emailId": mail, "identityId": ich});
        let danach;
        if let Some(z) = spaeter {
            let mut an: Vec<&String> = vec![];
            for wer in a.an.iter().chain(&a.cc).chain(&a.bcc) {
                if !an.iter().any(|w| w.eq_ignore_ascii_case(wer)) {
                    an.push(wer);
                }
            }
            let an: Vec<_> = an.into_iter().map(|w| json!({"email": w.trim()})).collect();
            auftrag["envelope"] =
                json!({"mailFrom": {"email": von, "parameters": {"HOLDUNTIL": z.als_utc(self.zone)}}, "rcptTo": an});
            // Erst jetzt. Nimmt der Server den Auftrag nicht an, bleibt sie ein gewöhnlicher Entwurf.
            danach = json!({"#s": {format!("keywords/{GEPLANT}"): true}});
        } else {
            let gesendet = self.rolle(konto, "sent")?;
            danach = json!({"#s": {"mailboxIds": {gesendet: true}, "keywords/$draft": null}});
        }
        let ruf = json!({"accountId": konto, "create": {"s": auftrag}, "onSuccessUpdateEmail": danach});
        self.beauftragen(konto, ruf)
    }

    /// Manche Server nehmen den Auftrag an und stellen dann doch nicht zu, etwa bei zu vielen Mails in kurzer Zeit.
    fn beauftragen(&mut self, konto: &str, ruf: Value) -> Erg<()> {
        let a = self.tun(&[MAIL, SENDEN], &[("EmailSubmission/set", ruf)])?;
        let id = &a[0]["created"]["s"]["id"];
        let gefragt = json!({"accountId": konto, "ids": [id], "properties": ["deliveryStatus"]});
        // Ab hier ist der Auftrag angenommen. Eine fehlende Auskunft ist kein Fehler.
        let Ok(a) = self.rufen(&[MAIL, SENDEN], &[("EmailSubmission/get", gefragt)]) else { return Ok(()) };
        zugestellt(&a[0]["list"][0]["deliveryStatus"])
    }

    /// Eine fertige Mail, so wie sie hinausgeht. Für Einladungen, die anders nicht zusammenzusetzen sind.
    pub(super) fn roh_senden(&mut self, an: &[String], mime: &str) -> Erg<()> {
        let (konto, ich) = self.absender(None)?;
        let gesendet = self.rolle(&konto, "sent")?;
        let blob = self.hochladen(&konto, "message/rfc822", mime.as_bytes())?;
        let an: Vec<_> = an.iter().map(|a| json!({"email": a.trim()})).collect();
        let neu = json!({"blobId": blob, "mailboxIds": {gesendet: true}, "keywords": {"$seen": true}});
        let mail = self.tun(&[MAIL], &[("Email/import", json!({"accountId": konto, "emails": {"m": neu}}))])?;
        let mail = text(&mail[0]["created"]["m"], "id").to_string();
        let s =
            json!({"emailId": mail, "identityId": ich["id"], "envelope": {"mailFrom": {"email": ich["email"]}, "rcptTo": an}});
        let r = self.beauftragen(&konto, json!({"accountId": konto, "create": {"s": s}}));
        if matches!(r, Err(Fehler::Fehlt(_) | Fehler::Abgelehnt(..))) {
            let _ = self.tun(&[MAIL], &[("Email/set", json!({"accountId": konto, "destroy": [mail]}))]);
        }
        r.map(|_| ())
    }

    /// Nur für den Testserver: eine Mail, die sonst von draußen käme.
    pub(crate) fn einlegen(&mut self, mime: &str) -> Erg<()> {
        let konto = self.konto(MAIL, t!("Mails"))?;
        let ein = self.rolle(&konto, "inbox")?;
        let blob = self.hochladen(&konto, "message/rfc822", mime.as_bytes())?;
        let neu = json!({"blobId": blob, "mailboxIds": {ein: true}, "keywords": {}});
        self.tun(&[MAIL], &[("Email/import", json!({"accountId": konto, "emails": {"m": neu}}))]).map(|_| ())
    }

    /// Nur für den Testserver: gibt den Posteingang oder den Kalender zum Lesen frei.
    pub(crate) fn lesen_lassen(&mut self, wen: &str, kalender: bool) -> Erg<()> {
        let wen = self.person_id(wen)?;
        if kalender {
            let konto = self.konto(KALENDER, t!("Kalender"))?;
            let id = self.haupt(&konto)?;
            let neu = json!({"shareWith": {wen: {"mayReadItems": true, "mayReadFreeBusy": true}}});
            self.tun(&[KALENDER, PERSONEN], &[("Calendar/set", json!({"accountId": konto, "update": {id: neu}}))]).map(|_| ())
        } else {
            let konto = self.konto(MAIL, t!("Mails"))?;
            let id = self.rolle(&konto, "inbox")?;
            let neu = json!({"shareWith": {wen: {"mayReadItems": true}}});
            self.tun(&[MAIL, TEILEN, PERSONEN], &[("Mailbox/set", json!({"accountId": konto, "update": {id: neu}}))]).map(|_| ())
        }
    }

    /// Was zu diesen Mails noch auf seine Zeit wartet, geht nicht mehr hinaus.
    fn aufhalten(&mut self, konto: &str, ids: &[String]) -> Erg<()> {
        if !self.konten[SENDEN].is_string() || ids.is_empty() {
            return Ok(());
        }
        let gefragt = [
            ("EmailSubmission/query", json!({"accountId": konto, "filter": {"emailIds": ids, "undoStatus": "pending"}})),
            (
                "EmailSubmission/get",
                json!({"accountId": konto, "#ids": {"resultOf": "0", "name": "EmailSubmission/query", "path": "/ids"}, "properties": ["id", "emailId", "sendAt"]}),
            ),
        ];
        let a = self.rufen(&[MAIL, SENDEN], &gefragt)?;
        // „pending“ heißt auch, dass sie gerade zu einem fremden Server unterwegs ist. Nur Geplantes liegt in der Zukunft.
        let wartet = |s: &&Value| lokal(text(s, "sendAt"), self.zone).is_some_and(|z| z > jetzt(self.zone));
        let da: Vec<_> = liste(&a[1]["list"]).iter().filter(wartet).cloned().collect();
        if da.is_empty() {
            return Ok(());
        }
        let halt: Map<_, _> = da.iter().map(|s| (text(s, "id").to_string(), json!({"undoStatus": "canceled"}))).collect();
        self.tun(&[MAIL, SENDEN], &[("EmailSubmission/set", json!({"accountId": konto, "update": halt}))])?;
        let ohne: Map<_, _> =
            da.iter().map(|s| (text(s, "emailId").to_string(), json!({format!("keywords/{GEPLANT}"): null}))).collect();
        let _ = self.tun(&[MAIL], &[("Email/set", json!({"accountId": konto, "update": ohne}))]);
        Ok(())
    }

    /// Geplante Mails liegen in den Entwürfen. Sind sie hinaus, kommen sie zu den gesendeten.
    pub(super) fn nachraeumen(&mut self, konto: &str) -> Erg<()> {
        if !self.konten[SENDEN].is_string() {
            return Ok(());
        }
        let gefragt = [("Email/query", json!({"accountId": konto, "filter": {"hasKeyword": GEPLANT}, "limit": VIELE}))];
        let a = self.rufen(&[MAIL], &gefragt)?;
        let ids = a[0]["ids"].clone();
        if liste(&ids).is_empty() {
            return Ok(());
        }
        let gefragt = [
            ("EmailSubmission/query", json!({"accountId": konto, "filter": {"emailIds": ids}})),
            (
                "EmailSubmission/get",
                json!({"accountId": konto, "#ids": {"resultOf": "0", "name": "EmailSubmission/query", "path": "/ids"}, "properties": ["emailId", "undoStatus", "sendAt"]}),
            ),
            ("Email/get", json!({"accountId": konto, "ids": ids, "properties": ["id", "keywords"]})),
        ];
        let a = self.rufen(&[MAIL, SENDEN], &gefragt)?;
        let hinaus = |id: &str| {
            let mut da = liste(&a[1]["list"]).iter().filter(|s| text(s, "emailId") == id).peekable();
            // Alte Aufträge vergisst der Server irgendwann. Dann zählt nur noch die Uhr.
            let ohne = da.peek().is_none();
            let vorbei = |s: &Value| lokal(text(s, "sendAt"), self.zone).is_none_or(|z| z <= jetzt(self.zone));
            ohne || da.any(|s| s["undoStatus"] == "final" || (s["undoStatus"] == "pending" && vorbei(s)))
        };
        let mut fertig = Map::new();
        for m in liste(&a[2]["list"]) {
            let zeit = worte(m).find(|w| w.starts_with(UM));
            let vorbei = zeit.and_then(|w| um_lesen(&w[UM.len()..], self.zone)).is_none_or(|z| z <= jetzt(self.zone));
            if vorbei && hinaus(text(m, "id")) {
                let mut neu = json!({"keywords/$draft": null, format!("keywords/{GEPLANT}"): null});
                if let Some(w) = zeit {
                    neu[format!("keywords/{}", schluessel(w))] = Value::Null;
                }
                fertig.insert(text(m, "id").into(), neu);
            }
        }
        if fertig.is_empty() {
            return Ok(());
        }
        let gesendet = self.rolle(konto, "sent")?;
        fertig.values_mut().for_each(|n| n["mailboxIds"] = json!({&gesendet: true}));
        self.tun(&[MAIL], &[("Email/set", json!({"accountId": konto, "update": fertig}))]).map(|_| ())
    }

    pub(super) fn mails_aendern(&mut self, ids: &[String], tat: Tat, ziel: &str) -> Vec<Erg<Option<String>>> {
        let mut aus: Vec<Erg<Option<String>>> = vec![Ok(None); ids.len()];
        let mut je_konto: Vec<(String, Vec<(usize, String)>)> = vec![];
        for (i, id) in ids.iter().enumerate() {
            match self.trennen(MAIL, id) {
                Ok((k, id)) => match je_konto.iter_mut().find(|(da, _)| *da == k) {
                    Some((_, l)) => l.push((i, id)),
                    None => je_konto.push((k, vec![(i, id)])),
                },
                Err(f) => aus[i] = Err(f),
            }
        }
        for (k, alle) in je_konto {
            for stueck in alle.chunks(VIELE) {
                let ids: Vec<String> = stueck.iter().map(|(_, id)| id.clone()).collect();
                match self.in_einem(&k, &ids, tat, ziel) {
                    Ok(erg) => stueck.iter().zip(erg).for_each(|((i, _), e)| aus[*i] = e),
                    Err(f) => stueck.iter().for_each(|(i, _)| aus[*i] = Err(f.clone())),
                }
            }
        }
        aus
    }

    fn in_einem(&mut self, konto: &str, ids: &[String], tat: Tat, ziel: &str) -> Erg<Vec<Erg<Option<String>>>> {
        if matches!(tat, Tat::Weg | Tat::Nach(_)) {
            self.aufhalten(konto, ids)?;
        }
        if tat == Tat::Weg {
            let a = self.schicken(&[MAIL], &[("Email/set", json!({"accountId": konto, "destroy": ids}))])?;
            let je = |id: &String| match a[0]["notDestroyed"].get(id) {
                // Schon weg ist auch weg.
                Some(f) if f["type"] != "notFound" => Err(grund(f)),
                _ => Ok(None),
            };
            return Ok(ids.iter().map(je).collect());
        }
        let mut neu: Vec<Value> = vec![json!({}); ids.len()];
        match tat {
            Tat::Gelesen(ja) => neu.iter_mut().for_each(|n| n["keywords/$seen"] = if ja { json!(true) } else { Value::Null }),
            Tat::Fahne(_) | Tat::Kategorie(..) => {
                let gefragt = json!({"accountId": konto, "ids": ids, "properties": ["id", "keywords"]});
                let a = self.rufen(&[MAIL], &[("Email/get", gefragt)])?;
                for (id, n) in ids.iter().zip(&mut neu) {
                    let Some(m) = liste(&a[0]["list"]).iter().find(|m| m["id"] == **id) else { continue };
                    let mut setzen = |w: &str, an: bool| {
                        n[format!("keywords/{}", schluessel(w))] = if an { json!(true) } else { Value::Null };
                    };
                    match tat {
                        Tat::Fahne(f) => {
                            worte(m).filter(|w| w.starts_with(BIS)).for_each(|w| setzen(w, false));
                            setzen("$flagged", matches!(f, Fahne::Offen(_)));
                            setzen(ERLEDIGT, f == Fahne::Erledigt);
                            if let Fahne::Offen(Some(tag)) = f {
                                let (j, m, t) = tag.teile();
                                setzen(&format!("{BIS}{j:04}{m:02}{t:02}"), true);
                            }
                        }
                        Tat::Kategorie(k, an) => {
                            worte(m)
                                .filter(|w| aus_wort(w).is_some_and(|n| k.ist(&deskpulse_kern::text::zeigbar(&n))))
                                .for_each(|w| setzen(w, false));
                            let wort = als_wort(k.name());
                            if an && wort.len() > 255 {
                                return Err(Fehler::Fehlt(t!("Der Name dieser Kategorie ist zu lang.").into()));
                            }
                            if an {
                                setzen(&wort, true);
                            }
                        }
                        _ => {}
                    }
                }
            }
            Tat::Nach(_) | Tat::Junk(..) => {
                let (dort, ordner) = self.trennen(MAIL, ziel)?;
                if dort != konto {
                    return self.ins_andere(konto, ids, &dort, &ordner);
                }
                neu.iter_mut().for_each(|n| n["mailboxIds"] = json!({&ordner: true}));
                if let Tat::Junk(ja, _) = tat {
                    for n in &mut neu {
                        n["keywords/$junk"] = if ja { json!(true) } else { Value::Null };
                        n["keywords/$notjunk"] = if ja { Value::Null } else { json!(true) };
                    }
                    // Die Mail zählt. Lässt sich der Absender nicht sperren, lernt der Server trotzdem daraus.
                    let _ = self.absender_sperren(konto, ids, ja);
                }
            }
            Tat::Weg => {}
        }
        let neu: Map<String, Value> = ids.iter().cloned().zip(neu).collect();
        let a = self.schicken(&[MAIL], &[("Email/set", json!({"accountId": konto, "update": neu}))])?;
        Ok(ids.iter().map(|id| a[0]["notUpdated"].get(id).map_or(Ok(None), |f| Err(grund(f)))).collect())
    }

    /// In ein anderes Postfach. Dort heißt die Mail anders.
    fn ins_andere(&mut self, von: &str, ids: &[String], nach: &str, ordner: &str) -> Erg<Vec<Erg<Option<String>>>> {
        let gefragt = json!({"accountId": von, "ids": ids, "properties": ["id", "keywords", "receivedAt"]});
        let a = self.rufen(&[MAIL], &[("Email/get", gefragt)])?;
        let mut neu = Map::new();
        for m in liste(&a[0]["list"]) {
            let id = text(m, "id");
            let k = json!({"id": id, "mailboxIds": {ordner: true}, "keywords": m["keywords"], "receivedAt": m["receivedAt"]});
            neu.insert(id.into(), k);
        }
        let kopie = json!({"fromAccountId": von, "accountId": nach, "create": neu});
        let a = self.schicken(&[MAIL], &[("Email/copy", kopie)])?;
        let da: Vec<&String> = ids.iter().filter(|id| a[0]["created"][id.as_str()]["id"].is_string()).collect();
        // Erst wenn sie drüben liegt, geht sie hier weg. Bleibt sie doch, gibt es sie eben zweimal.
        let weg = self.schicken(&[MAIL], &[("Email/set", json!({"accountId": von, "destroy": da}))]);
        let blieb = |id: &str| match &weg {
            Ok(w) => w[0]["notDestroyed"].get(id).map(grund),
            Err(f) => Some(f.clone()),
        };
        let je = |id: &String| match (a[0]["created"][id.as_str()]["id"].as_str(), blieb(id)) {
            (Some(_), Some(f)) => Err(f),
            (Some(n), None) => Ok(Some(self.mit_konto(nach, n))),
            (None, _) => Err(a[0]["notCreated"]
                .get(id)
                .map_or_else(|| Fehler::Fehlt(t!("Das gibt es auf dem Server nicht mehr.").into()), grund)),
        };
        Ok(ids.iter().map(je).collect())
    }

    pub(super) fn alles_gelesen(&mut self, ordner: &str) -> Erg<()> {
        let (k, o) = self.trennen(MAIL, ordner)?;
        self.runden(&k, json!({"inMailbox": o, "notKeyword": "$seen"}), |ids| {
            let neu: Map<_, _> =
                ids.iter().filter_map(|i| Some((i.as_str()?.to_string(), json!({"keywords/$seen": true})))).collect();
            json!({"update": neu})
        })
    }

    /// Ändert alle Mails, auf die der Filter passt. Danach passt er auf keine mehr.
    fn runden(&mut self, konto: &str, filter: Value, was: impl Fn(&[Value]) -> Value) -> Erg<()> {
        let mut vorher = Value::Null;
        loop {
            let gefragt = json!({"accountId": konto, "filter": filter, "limit": VIELE});
            let ids = self.rufen(&[MAIL], &[("Email/query", gefragt)])?.remove(0)["ids"].take();
            if liste(&ids).is_empty() {
                return Ok(());
            }
            if ids == vorher {
                return Err(Fehler::Antwort(t!("der Server ändert die Mails nicht").into()));
            }
            let mut neu = was(liste(&ids));
            neu["accountId"] = json!(konto);
            self.tun(&[MAIL], &[("Email/set", neu)])?;
            vorher = ids;
        }
    }

    pub(super) fn neuer_ordner(&mut self, eltern: Option<&str>, postfach: Option<&str>, name: &str) -> Erg<()> {
        let (k, eltern) = match (eltern, postfach.and_then(|p| self.konto_von(p))) {
            (Some(e), _) => {
                let (k, e) = self.trennen(MAIL, e)?;
                (k, json!(e))
            }
            (None, Some(k)) => (k.id.clone(), Value::Null),
            (None, None) => (self.konto(MAIL, t!("Mails"))?, Value::Null),
        };
        let neu = json!({"name": name.trim(), "parentId": eltern, "isSubscribed": true});
        self.tun(&[MAIL], &[("Mailbox/set", json!({"accountId": k, "create": {"o": neu}}))]).map(|_| ())
    }

    pub(super) fn ordner_setzen(&mut self, id: &str, neu: Value) -> Erg<()> {
        let (k, id) = self.trennen(MAIL, id)?;
        self.fester_ordner(&k, &id)?;
        self.tun(&[MAIL], &[("Mailbox/set", json!({"accountId": k, "update": {id: neu}}))]).map(|_| ())
    }

    fn fester_ordner(&mut self, konto: &str, id: &str) -> Erg<Vec<Value>> {
        let gefragt = json!({"accountId": konto, "ids": null, "properties": ["id", "parentId", "role"]});
        let mut a = self.rufen(&[MAIL], &[("Mailbox/get", gefragt)])?.remove(0);
        let alle = a["list"].as_array_mut().map(std::mem::take).unwrap_or_default();
        match alle.iter().find(|o| o["id"] == id) {
            None => Err(Fehler::Fehlt(t!("Diesen Ordner gibt es nicht mehr.").into())),
            Some(o) if o["role"].is_string() => Err(Fehler::Fehlt(t!("Diesen Ordner braucht das Postfach.").into())),
            _ => Ok(alle),
        }
    }

    /// Mit allem, was darin liegt. `selbst` heißt, der Ordner geht auch weg.
    pub(super) fn ordner_weg(&mut self, id: &str, selbst: bool) -> Erg<()> {
        let (k, id) = self.trennen(MAIL, id)?;
        let alle = if selbst {
            self.fester_ordner(&k, &id)?
        } else {
            let gefragt = json!({"accountId": k, "ids": null, "properties": ["id", "parentId", "role"]});
            liste(&self.rufen(&[MAIL], &[("Mailbox/get", gefragt)])?[0]["list"]).to_vec()
        };
        let mut baum = vec![id.clone()];
        let mut i = 0;
        while i < baum.len() {
            let kinder = alle.iter().filter(|o| o["parentId"] == baum[i].as_str() && o["role"].is_null());
            let neu: Vec<_> = kinder.map(|o| text(o, "id").to_string()).filter(|k| !baum.contains(k)).collect();
            baum.extend(neu);
            i += 1;
        }
        self.runden(&k, json!({"inMailbox": id}), |ids| json!({"destroy": ids}))?;
        if !selbst {
            baum.remove(0);
        }
        // Von unten nach oben, einen Ordner mit Unterordnern löscht der Server nicht.
        for o in baum.iter().rev() {
            self.tun(&[MAIL], &[("Mailbox/set", json!({"accountId": k, "destroy": [o], "onDestroyRemoveEmails": true}))])?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nicht_zugestellt() {
        let ja = json!({"delivered": "queued", "smtpReply": "250 OK"});
        let nein = |t: &str| json!({"delivered": "no", "smtpReply": t});
        assert_eq!(zugestellt(&Value::Null), Ok(()));
        assert_eq!(zugestellt(&json!({"a@x": ja})), Ok(()));
        // Bei niemandem: Die Mail geht wieder auf.
        let f = zugestellt(&json!({"a@x": nein("452 4.4.5 Rate limit exceeded")})).unwrap_err();
        assert!(matches!(&f, Fehler::Fehlt(t) if t.starts_with("Zu viele Mails")), "{f:?}");
        // Nur bei manchen: Noch einmal senden hieße, die anderen bekämen sie doppelt.
        let f = zugestellt(&json!({"a@x": ja, "b@x": nein("550 nein")})).unwrap_err();
        assert!(matches!(&f, Fehler::Antwort(t) if t.contains("bei b@x.") && t.contains("550 nein")), "{f:?}");
    }
}
