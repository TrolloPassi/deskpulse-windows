//! Was an Mails und Ordnern etwas ändert, und das Senden.

use super::*;
use crate::{
    Ausgang,
    ews::schreiben::{html as neuer_text, kennung, sauber},
    jmap::schreiben::{darueber, dateiart},
    zeit::{iana, iso, jetzt},
};
use deskpulse_kern::{kategorie::Kategorie, mail::Antwort as Art_, text::zeigbar};

/// Bis hierhin passt eine Datei in eine einzige Anfrage.
const KLEIN: usize = 3 << 20;
/// Größere gehen in Stücken. Microsoft will ein Vielfaches von 320 KiB und höchstens 4 MiB.
const STUECK: usize = 10 * (320 << 10);
/// So viele Mails fasst eine Runde beim Leeren an.
const RUNDE: usize = 200;

pub(super) fn adressen(l: &[String]) -> Value {
    l.iter().map(|a| json!({"emailAddress": {"address": a.trim()}})).collect()
}

fn fahne_json(f: Fahne) -> Value {
    match f {
        Fahne::Keine => json!({"flagStatus": "notFlagged"}),
        Fahne::Erledigt => json!({"flagStatus": "complete"}),
        Fahne::Offen(None) => json!({"flagStatus": "flagged"}),
        Fahne::Offen(Some(tag)) => {
            let wann = json!({"dateTime": iso(Zeit::neu(tag, 0)), "timeZone": iana()});
            json!({"flagStatus": "flagged", "startDateTime": wann, "dueDateTime": wann})
        }
    }
}

fn kategorien_neu(da: &Value, k: Kategorie, an: bool) -> Value {
    let mut neu: Vec<&str> = liste(da).iter().filter_map(Value::as_str).filter(|n| !k.ist(&zeigbar(n))).collect();
    if an {
        neu.push(k.name());
    }
    json!(neu)
}

pub(super) fn ungewiss(f: Fehler) -> Fehler {
    match f {
        Fehler::Netz(s) | Fehler::Antwort(s) => Fehler::Netz(tf!(
            "{}. Vielleicht ist es trotzdem angekommen. Sieh nach, bevor du es noch einmal versuchst.",
            s.trim_end_matches('.')
        )),
        f => f,
    }
}

impl Graph {
    pub(super) fn mails_aendern(&mut self, ids: &[String], tat: Tat, ziel: &str) -> Erg<Vec<Erg<Option<String>>>> {
        let pfad = |id: &String| format!("/me/messages/{}", maskiert(id));
        let alle = |was: Value| ids.iter().map(|id| ("PATCH", pfad(id), Some(was.clone()))).collect::<Vec<_>>();
        let fragen = match tat {
            Tat::Gelesen(ja) => alle(json!({"isRead": ja})),
            Tat::Fahne(f) => alle(json!({"flag": fahne_json(f)})),
            Tat::Nach(_) | Tat::Junk(..) => {
                let was = json!({"destinationId": ziel});
                ids.iter().map(|id| ("POST", pfad(id) + "/move", Some(was.clone()))).collect()
            }
            Tat::Weg => ids.iter().map(|id| ("DELETE", pfad(id), None)).collect(),
            Tat::Kategorie(k, an) => {
                let gefragt: Vec<_> = ids.iter().map(|id| ("GET", pfad(id) + "?$select=categories", None)).collect();
                let da = self.buendel(&gefragt)?;
                let mut aus: Vec<Erg<Option<String>>> = vec![Ok(None); ids.len()];
                let (mut wer, mut fragen) = (vec![], vec![]);
                for (i, r) in da.into_iter().enumerate() {
                    match r {
                        Ok(m) => {
                            let neu = json!({"categories": kategorien_neu(&m["categories"], k, an)});
                            wer.push(i);
                            fragen.push(("PATCH", pfad(&ids[i]), Some(neu)));
                        }
                        Err(f) => aus[i] = Err(f),
                    }
                }
                for (i, r) in wer.into_iter().zip(self.buendel(&fragen)?) {
                    aus[i] = r.map(|_| None);
                }
                return Ok(aus);
            }
        };
        let r = self.buendel(&fragen)?;
        Ok(ids
            .iter()
            .zip(r)
            .map(|(id, r)| match r {
                Ok(m) => Ok(m["id"].as_str().filter(|n| n != id).map(String::from)),
                // Schon weg ist auch weg.
                Err(Fehler::Fehlt(s)) if tat == Tat::Weg && s == t!("Das gibt es auf dem Server nicht mehr.") => Ok(None),
                Err(f) => Err(f),
            })
            .collect())
    }

    pub(super) fn fester_ordner(&mut self, id: &str) -> Erg<()> {
        self.bekannte()?;
        if self.bekannt.iter().any(|(b, _)| b == id) {
            return Err(Fehler::Fehlt(t!("Diesen Ordner braucht das Postfach.").into()));
        }
        Ok(())
    }

    pub(super) fn ordner_weg(&mut self, id: &str) -> Erg<()> {
        self.ruf("DELETE", &format!("{ICH}/mailFolders/{}", maskiert(id)), None).map(|_| ())
    }

    pub(super) fn leeren(&mut self, id: &str) -> Erg<()> {
        self.bekannte()?;
        let kinder = self.alle(&format!("{ICH}/mailFolders/{}/childFolders?$top=100&$select=id", maskiert(id)))?;
        for k in kinder.iter().map(|k| text(k, "id")) {
            if !self.bekannt.iter().any(|(b, _)| b == k) {
                self.ordner_weg(k)?;
            }
        }
        self.runden(id, "", |id| ("DELETE", format!("/me/messages/{id}"), None))
    }

    pub(super) fn alles_gelesen(&mut self, id: &str) -> Erg<()> {
        let je = |id: String| ("PATCH", format!("/me/messages/{id}"), Some(json!({"isRead": true})));
        self.runden(id, "&$filter=isRead%20eq%20false", je)
    }

    /// Ändert alle Mails, auf die der Filter passt. Danach passt er auf keine mehr.
    fn runden(&mut self, ordner: &str, filter: &str, je: impl Fn(String) -> (&'static str, String, Option<Value>)) -> Erg<()> {
        let pfad = format!("{ICH}/mailFolders/{}/messages?$top={RUNDE}&$select=id{filter}", maskiert(ordner));
        let mut vorher = vec![];
        loop {
            let v = self.frage(&pfad)?;
            let ids: Vec<String> = liste(&v["value"]).iter().map(|m| maskiert(text(m, "id"))).collect();
            if ids.is_empty() {
                return Ok(());
            }
            if ids == vorher {
                return Err(Fehler::Antwort(t!("der Server ändert die Mails nicht").into()));
            }
            let fragen: Vec<_> = ids.iter().cloned().map(&je).collect();
            let r = self.buendel(&fragen)?;
            // Ging gar keine, hilft auch die nächste Runde nicht.
            if r.iter().all(Result::is_err) {
                return r.into_iter().find_map(Result::err).map_or(Ok(()), Err);
            }
            vorher = ids;
        }
    }

    pub(super) fn hinaus(&mut self, a: &Ausgang, senden: bool) -> Erg<()> {
        if a.postfach.as_ref().is_some_and(|p| !p.eq_ignore_ascii_case(&self.ich.adresse)) {
            return Err(Fehler::Fehlt(t!("Mit diesem Absender darfst du nicht senden.").into()));
        }
        let entwurf = match &a.auf {
            Some((id, art)) => {
                let wie = match art {
                    Art_::Absender => "createReply",
                    Art_::Alle => "createReplyAll",
                    Art_::Weiter => "createForward",
                };
                self.ruf("POST", &format!("{}/{wie}", mail_pfad(id)), Some(&json!({})))?
            }
            None => self.ruf("POST", &format!("{ICH}/messages"), Some(&json!({"subject": ""})))?,
        };
        let id = text(&entwurf, "id").to_string();
        if id.is_empty() {
            return Err(Fehler::Antwort(t!("keine Kennung zur Mail").into()));
        }
        let fertig = self.ausfuellen(&id, &entwurf["body"], a, senden).and_then(|()| match &a.alt {
            // Der alte zuerst: Wartet er noch auf seine Zeit, käme die Mail sonst zweimal an.
            Some(alt) => self.mails_aendern(std::slice::from_ref(alt), Tat::Weg, "")?.pop().unwrap_or(Ok(None)).map(|_| ()),
            None => Ok(()),
        });
        let r = fertig.map_err(|f| (f, true)).and_then(|()| {
            if !senden {
                return Ok(());
            }
            self.ruf("POST", &format!("{}/send", mail_pfad(&id)), None).map(|_| ()).map_err(|f| {
                // Bricht es hier ab, kann sie trotzdem unterwegs sein. Dann bleibt alles, wie es ist.
                let sicher_nicht = !matches!(f, Fehler::Netz(_) | Fehler::Antwort(_));
                (ungewiss(f), sicher_nicht)
            })
        });
        r.map_err(|(f, aufraeumen)| {
            // Die Mail geht in der App wieder auf. Ein halber Entwurf daneben würde nur verwirren.
            if aufraeumen {
                let _ = self.ruf("DELETE", &mail_pfad(&id), None);
            }
            f
        })
    }

    fn ausfuellen(&mut self, id: &str, alt: &Value, a: &Ausgang, senden: bool) -> Erg<()> {
        let neu = neuer_text(a);
        for (name, daten) in &a.dateien {
            let cid = kennung(name, daten);
            // Was im Text zu sehen ist, soll nicht noch einmal als Anhang dastehen.
            self.anhaengen(id, &sauber(name), daten, neu.contains(&cid).then_some(&*cid))?;
        }
        let unten = text(alt, "content");
        let unten = if text(alt, "contentType").eq_ignore_ascii_case("text") { html::aus_text(unten) } else { unten.into() };
        let mut m = json!({
            "subject": sauber(a.betreff.trim()),
            "body": {"contentType": "html", "content": darueber(&neu, &unten)},
            "toRecipients": adressen(&a.an),
            "ccRecipients": adressen(&a.cc),
            "bccRecipients": adressen(&a.bcc),
            "importance": if a.wichtig { "high" } else { "normal" },
            "isReadReceiptRequested": a.quittung,
        });
        if let Some(z) = a.spaeter.filter(|z| !senden || *z > jetzt(self.zone)) {
            m["singleValueExtendedProperties"] = json!([{"id": SPAETER, "value": z.als_utc(self.zone)}]);
        }
        self.ruf("PATCH", &mail_pfad(id), Some(&m)).map(|_| ())
    }

    fn anhaengen(&mut self, mail: &str, name: &str, daten: &[u8], cid: Option<&str>) -> Erg<()> {
        let mut was = json!({"name": name, "contentType": dateiart(name), "isInline": cid.is_some()});
        if let Some(c) = cid {
            was["contentId"] = json!(c);
        }
        let pfad = format!("{}/attachments", mail_pfad(mail));
        if daten.len() < KLEIN {
            was["@odata.type"] = json!("#microsoft.graph.fileAttachment");
            was["contentBytes"] = json!(BASE64_STANDARD.encode(daten));
            return self.ruf("POST", &pfad, Some(&was)).map(|_| ());
        }
        was["attachmentType"] = json!("file");
        was["size"] = json!(daten.len());
        let v = self.ruf("POST", &format!("{pfad}/createUploadSession"), Some(&json!({"AttachmentItem": was})))?;
        // Diese Adresse gilt nur für diese eine Datei. Der eigene Zugriff geht dort nicht mit.
        let ziel = Adresse::lesen(text(&v, "uploadUrl"))?;
        if !ziel.tls {
            return Err(Fehler::Unsicher(tf!("Der Server schickt weiter zu {}.", ziel.host)));
        }
        stueckweise(&mut WinHttp::neu(&ziel, Anmeldung::Keine)?, &ziel.pfad, daten)
    }
}

fn stueckweise(leitung: &mut dyn Leitung, pfad: &str, daten: &[u8]) -> Erg<()> {
    for (n, stueck) in daten.chunks(STUECK).enumerate() {
        let ab = n * STUECK;
        let kopf = format!("Content-Range: bytes {ab}-{}/{}\r\n", ab + stueck.len() - 1, daten.len());
        let datei = Some(("application/octet-stream", stueck));
        let a = leitung.senden(&Frage { verb: Some("PUT"), pfad, datei, kopf: &kopf, ..Frage::default() })?;
        if !(200..300).contains(&a.status) {
            return Err(grund(a.status, &serde_json::from_str(&a.text).unwrap_or_default()));
        }
    }
    Ok(())
}
