//! Was an Mails etwas ändert: gelesen, Fahne, verschieben, löschen, senden. Dazu das Holen von Anhängen.

use super::{Befehl, Ews, pruefen, stamm_in};
use crate::{
    Ausgang, Erg, Fehler,
    xml::{Knoten, sicher},
    zeit::{Zeit, Zone},
};
use base64::prelude::*;
use deskpulse_kern::t;
use deskpulse_kern::{
    gestalt,
    kategorie::Kategorie,
    mail::{Antwort, Fahne, Tat},
    text::zeigbar,
};

/// Kennung und Stand. Ohne den Stand lehnt Exchange manches ab.
type Marke = (String, String);

fn marke(k: &Knoten) -> Erg<Marke> {
    let ids = k.alle("ItemId");
    let i = ids.first().ok_or_else(|| Fehler::Antwort(t!("keine Kennung").into()))?;
    Ok((i.attribut("Id").into(), i.attribut("ChangeKey").into()))
}

/// PidTagDeferredSendTime: Bis dahin behält Exchange die Mail in den Entwürfen.
pub(super) const SPAETER: &str = r#"<t:ExtendedFieldURI PropertyTag="0x3FEF" PropertyType="SystemTime"/>"#;

fn spaeter(z: Zeit, zone: Zone) -> String {
    format!("<t:ExtendedProperty>{SPAETER}<t:Value>{}</t:Value></t:ExtendedProperty>", z.als_utc(zone))
}

const WICHTIG: &str = "<t:Importance>High</t:Importance>";

fn stelle(name: &str, (id, stand): &Marke) -> String {
    format!(r#"<{name} Id="{}" ChangeKey="{}"/>"#, sicher(id), sicher(stand))
}

/// Text aus dem Schreibfeld, wie Outlook ihn sonst auch schickt.
pub(crate) fn html(a: &Ausgang) -> String {
    let mut innen = gestalt::als_html(&a.text, &a.gestalt).replace("<p>", deskpulse_kern::html::ABSATZ);
    for (name, daten) in &a.dateien {
        let quelle = format!("cid:{}", kennung(name, daten));
        innen = gestalt::bild_hinein(&innen, name, &quelle, gestalt::png_breite(daten)).unwrap_or(innen);
    }
    format!(r#"<div style="font-family:'Segoe UI',Calibri,sans-serif;font-size:11pt">{innen}</div>"#)
}

fn koerper(a: &Ausgang) -> String {
    sicher(&html(a))
}

/// So heißt ein Bild im Text für den Empfänger. Zwei verschiedene dürfen nie gleich heißen,
/// auch nicht die aus der alten Mail unter einer Antwort.
pub(crate) fn kennung(name: &str, daten: &[u8]) -> String {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut h = DefaultHasher::new();
    (name, daten).hash(&mut h);
    format!("{:016x}@deskpulse", h.finish())
}

/// Steuerzeichen darf XML nicht enthalten, aus einer Zwischenablage kommen sie aber vor.
pub(crate) fn sauber(text: &str) -> String {
    text.chars().filter(|c| !c.is_control() || matches!(c, '\n' | '\t')).collect()
}

fn leute(feld: &str, wer: &[String]) -> String {
    if wer.is_empty() {
        return String::new();
    }
    let je = |a: &String| format!("<t:Mailbox><t:EmailAddress>{}</t:EmailAddress></t:Mailbox>", sicher(a));
    format!("<t:{feld}>{}</t:{feld}>", wer.iter().map(je).collect::<String>())
}

fn dateien(a: &Ausgang) -> String {
    let text = koerper(a);
    let je = |(name, daten): &(String, Vec<u8>)| {
        // Was im Text zu sehen ist, soll nicht noch einmal als Anhang dastehen.
        let bild = if text.contains(&kennung(name, daten)) {
            format!("<t:ContentId>{}</t:ContentId><t:IsInline>true</t:IsInline>", kennung(name, daten))
        } else {
            String::new()
        };
        format!(
            "<t:FileAttachment><t:Name>{}</t:Name>{bild}<t:Content>{}</t:Content></t:FileAttachment>",
            sicher(&sauber(name)),
            BASE64_STANDARD.encode(daten)
        )
    };
    a.dateien.iter().map(je).collect()
}

/// Was im Umschlag von `CreateItem` steht. Antworten bauen auf der alten Mail auf, die Exchange
/// samt Gestaltung und Bildern selbst darunter hängt.
fn nachricht(a: &Ausgang, auf: Option<&Marke>, anhaenge: bool, zone: Zone) -> String {
    let betreff = format!("<t:Subject>{}</t:Subject>", sicher(&sauber(a.betreff.trim())));
    let an = [
        leute("ToRecipients", &a.an),
        leute("CcRecipients", &a.cc),
        leute("BccRecipients", &a.bcc),
        if a.quittung { "<t:IsReadReceiptRequested>true</t:IsReadReceiptRequested>".into() } else { String::new() },
        leute("From", a.absender.as_ref().or(a.postfach.as_ref()).map_or(&[], std::slice::from_ref)),
    ]
    .concat();
    let text = koerper(a);
    let Some(marke) = auf else {
        let d = if anhaenge && !a.dateien.is_empty() {
            format!("<t:Attachments>{}</t:Attachments>", dateien(a))
        } else {
            String::new()
        };
        let w = if a.wichtig { WICHTIG } else { "" };
        let s = a.spaeter.map_or(String::new(), |z| spaeter(z, zone));
        return format!(r#"<t:Message>{betreff}<t:Body BodyType="HTML">{text}</t:Body>{d}{w}{s}{an}</t:Message>"#);
    };
    let art = match a.auf.as_ref().map(|(_, art)| *art) {
        // Auch „Allen antworten“: Wer dabei gestrichen wurde, den setzte `ReplyAllToItem` wieder ein.
        Some(Antwort::Weiter) => "ForwardItem",
        _ => "ReplyToItem",
    };
    format!(
        r#"<t:{art}>{betreff}{an}{}<t:NewBodyContent BodyType="HTML">{text}</t:NewBodyContent></t:{art}>"#,
        stelle("t:ReferenceItemId", marke)
    )
}

/// Exchange antwortet für jede Mail einzeln, in derselben Reihenfolge. Fehlt eine Antwort, passt keine mehr sicher.
fn je_mail(k: &Knoten, anzahl: usize) -> Erg<Vec<Erg<&Knoten>>> {
    let a = k.alle("ResponseMessages");
    let a = a.first().map(|r| &r.kinder).filter(|k| k.len() == anzahl);
    let einzeln = |m| {
        pruefen(m)?;
        // Bricht der Server mittendrin ab, ist das für den Rest nur eine Warnung. Getan ist es trotzdem nicht.
        if m.wert(&["ResponseCode"]) == "ErrorBatchProcessingStopped" {
            return Err(Fehler::Netz(t!("Der Server hat mittendrin aufgehört.").into()));
        }
        Ok(m)
    };
    Ok(a.ok_or_else(|| Fehler::Antwort(t!("keine Bestätigung").into()))?.iter().map(einzeln).collect())
}

/// Im Papierkorb liegen auch Termine und Aufgaben. Ohne die Angaben dazu lehnt Exchange sie ab.
const ENDGUELTIG: &str = r#" DeleteType="SoftDelete" SendMeetingCancellations="SendToNone" AffectedTaskOccurrences="AllOccurrences" SuppressReadReceipts="true""#;

/// Der Absender bekommt keine Lesebestätigung, ohne dass jemand zugestimmt hat.
const STILL: &str = r#" MessageDisposition="SaveOnly" ConflictResolution="AlwaysOverwrite" SendMeetingInvitationsOrCancellations="SendToNone" SuppressReadReceipts="true""#;

impl Ews {
    /// Holt erst den Stand jeder Mail: Ohne ihn lehnt Exchange Änderungen ab, sagt Microsoft, auch wenn die neue
    /// Fassung immer gelten soll. `dazu` kommt mit und hilft `was` beim Bauen der Änderung.
    pub(super) fn felder_aendern(
        &mut self,
        ids: &[String],
        dazu: &str,
        was: impl Fn(&Knoten) -> String,
    ) -> Erg<Vec<Erg<Option<String>>>> {
        let liste: String = ids.iter().map(|i| format!(r#"<t:ItemId Id="{}"/>"#, sicher(i))).collect();
        let k = self.fragen(
            Befehl::GetItem,
            "",
            &format!(r#"<m:ItemShape><t:BaseShape>IdOnly</t:BaseShape>{dazu}</m:ItemShape><m:ItemIds>{liste}</m:ItemIds>"#),
        )?;
        let aenderung = |m: &Knoten| -> Erg<String> {
            // Auch Einladungen sind gelesen oder haben eine Fahne, heißen bei Exchange aber anders.
            let art = m.alle("Items").first().and_then(|i| i.kinder.first()).map_or("", |i| i.name.as_str());
            let art = art.rsplit(':').next().filter(|a| a.starts_with("Meeting")).unwrap_or("Message");
            let was = was(m).replace("t:Message>", &format!("t:{art}>"));
            Ok(format!("<t:ItemChange>{}<t:Updates>{was}</t:Updates></t:ItemChange>", stelle("t:ItemId", &marke(m)?)))
        };
        let aenderungen: Vec<Erg<String>> = je_mail(&k, ids.len())?.into_iter().map(|m| aenderung(m?)).collect();
        let gut: Vec<&str> = aenderungen.iter().flatten().map(String::as_str).collect();
        if gut.is_empty() {
            return Ok(aenderungen.into_iter().map(|a| a.map(|_| None)).collect());
        }
        let k = self.fragen(Befehl::UpdateItem, STILL, &format!("<m:ItemChanges>{}</m:ItemChanges>", gut.concat()))?;
        let mut getan = je_mail(&k, gut.len())?.into_iter();
        Ok(aenderungen.into_iter().map(|a| a.and_then(|_| getan.next().unwrap_or(Ok(&k))).map(|_| None)).collect())
    }

    /// Exchange kennt nur die ganze Liste. Darum holt die App erst, was jetzt dort steht, sonst ginge verloren,
    /// was inzwischen jemand in Outlook eingeordnet hat.
    fn kategorie_aendern(&mut self, ids: &[String], kategorie: Kategorie, an: bool) -> Erg<Vec<Erg<Option<String>>>> {
        let dazu = r#"<t:AdditionalProperties><t:FieldURI FieldURI="item:Categories"/></t:AdditionalProperties>"#;
        self.felder_aendern(ids, dazu, |m| {
            let mut namen: Vec<String> =
                m.alle("Categories").iter().flat_map(|k| k.alle("String")).map(|s| s.text.trim().into()).collect();
            // Die App kennt nur den gesäuberten Namen.
            namen.retain(|n| !kategorie.ist(&zeigbar(n)));
            if an {
                namen.push(kategorie.name().into());
            }
            let feld = r#"<t:FieldURI FieldURI="item:Categories"/>"#;
            if namen.is_empty() {
                format!("<t:DeleteItemField>{feld}</t:DeleteItemField>")
            } else {
                let namen: String = namen.iter().map(|n| format!("<t:String>{}</t:String>", sicher(&sauber(n)))).collect();
                format!("<t:SetItemField>{feld}<t:Message><t:Categories>{namen}</t:Categories></t:Message></t:SetItemField>")
            }
        })
    }

    fn stand(&mut self, id: &str) -> Erg<Marke> {
        let k = self.fragen(
            Befehl::GetItem,
            "",
            &format!(
                r#"<m:ItemShape><t:BaseShape>IdOnly</t:BaseShape></m:ItemShape><m:ItemIds><t:ItemId Id="{}"/></m:ItemIds>"#,
                sicher(id)
            ),
        )?;
        k.alle("GetItemResponseMessage").into_iter().try_for_each(pruefen)?;
        marke(&k)
    }

    /// Zurück kommt die neue Kennung, wenn die Mail danach anders heißt. `ziel` ist der Ordner bei `Tat::Nach`.
    pub(super) fn mail_aendern(&mut self, id: &str, tat: Tat, ziel: &str) -> Erg<Option<String>> {
        self.mails_aendern(&[id.into()], tat, ziel)?.pop().unwrap_or(Ok(None))
    }

    /// Wer in einem fremden Postfach nur lesen darf, bekäme beim Verschieben eine Kopie, und Exchange meldete Erfolg.
    fn darf_weg(&mut self, ids: &[String]) -> Erg<Vec<Erg<()>>> {
        let liste: String = ids.iter().map(|i| format!(r#"<t:ItemId Id="{}"/>"#, sicher(i))).collect();
        let form = super::felder(&["item:EffectiveRights"]);
        let innen = format!(
            "<m:ItemShape><t:BaseShape>IdOnly</t:BaseShape><t:AdditionalProperties>{form}</t:AdditionalProperties></m:ItemShape><m:ItemIds>{liste}</m:ItemIds>"
        );
        let k = self.fragen(Befehl::GetItem, "", &innen)?;
        let darf = |m: &Knoten| match m.alle("EffectiveRights").first() {
            Some(r) if r.wert(&["Delete"]) == "false" => Err(Fehler::Fehlt(t!("Dafür fehlt dem Konto das Recht.").into())),
            _ => Ok(()),
        };
        Ok(je_mail(&k, ids.len())?.into_iter().map(|m| m.and_then(darf)).collect())
    }

    /// Ändert mehrere Mails. Zurück kommt je Mail eine Antwort, in derselben Reihenfolge.
    pub(super) fn mails_aendern(&mut self, ids: &[String], tat: Tat, ziel: &str) -> Erg<Vec<Erg<Option<String>>>> {
        if !self.fremde || !matches!(tat, Tat::Nach(_)) {
            return self.in_einem(ids, tat, ziel);
        }
        let darf = self.darf_weg(ids)?;
        let gut: Vec<String> = ids.iter().zip(&darf).filter(|(_, d)| d.is_ok()).map(|(i, _)| i.clone()).collect();
        let mut getan = if gut.is_empty() { vec![] } else { self.in_einem(&gut, tat, ziel)? }.into_iter();
        Ok(darf.into_iter().map(|d| d.and_then(|()| getan.next().unwrap_or(Ok(None)))).collect())
    }

    /// Alle in einer Anfrage. Der Server antwortet für jede Mail einzeln, in derselben Reihenfolge.
    fn in_einem(&mut self, ids: &[String], tat: Tat, ziel: &str) -> Erg<Vec<Erg<Option<String>>>> {
        let id = |id: &String| format!(r#"<t:ItemId Id="{}"/>"#, sicher(id));
        let feld = |uri: &str, innen: String| {
            format!(r#"<t:SetItemField><t:FieldURI FieldURI="{uri}"/><t:Message>{innen}</t:Message></t:SetItemField>"#)
        };
        let liste = format!("<m:ItemIds>{}</m:ItemIds>", ids.iter().map(id).collect::<String>());
        let (was, attribute, innen) = match tat {
            Tat::Gelesen(ja) => {
                let neu = feld("message:IsRead", format!("<t:IsRead>{ja}</t:IsRead>"));
                return self.felder_aendern(ids, "", |_| neu.clone());
            }
            Tat::Fahne(f) => {
                let innen = match f {
                    Fahne::Keine => "<t:FlagStatus>NotFlagged</t:FlagStatus>".into(),
                    Fahne::Offen(None) => "<t:FlagStatus>Flagged</t:FlagStatus>".into(),
                    Fahne::Offen(Some(tag)) => {
                        let bis = Zeit::neu(tag, 0).als_utc(self.zone);
                        format!(
                            "<t:FlagStatus>Flagged</t:FlagStatus><t:StartDate>{bis}</t:StartDate><t:DueDate>{bis}</t:DueDate>"
                        )
                    }
                    Fahne::Erledigt => "<t:FlagStatus>Complete</t:FlagStatus>".into(),
                };
                let neu = feld("item:Flag", format!("<t:Flag>{innen}</t:Flag>"));
                return self.felder_aendern(ids, "", |_| neu.clone());
            }
            Tat::Kategorie(k, an) => return self.kategorie_aendern(ids, k, an),
            Tat::Nach(_) => {
                let ordner = format!(r#"<m:ToFolderId><t:FolderId Id="{}"/></m:ToFolderId>"#, sicher(ziel));
                (Befehl::MoveItem, "", ordner + &liste)
            }
            Tat::Junk(ja, _) => (
                Befehl::MarkAsJunk,
                if ja { r#" IsJunk="true" MoveItem="true""# } else { r#" IsJunk="false" MoveItem="true""# },
                liste,
            ),
            // Auch das lässt sich in Outlook noch über „Gelöschte Elemente wiederherstellen“ holen.
            Tat::Weg => (Befehl::DeleteItem, ENDGUELTIG, liste),
        };
        let k = self.fragen(was, attribute, &innen)?;
        let kennung = |m: &Knoten| match tat {
            Tat::Nach(_) => marke(m).ok().map(|m| m.0),
            Tat::Junk(..) => m.alle("MovedItemId").first().map(|i| i.attribut("Id").to_string()),
            _ => None,
        };
        Ok(je_mail(&k, ids.len())?.into_iter().map(|m| m.map(kennung)).collect())
    }

    fn aendern_senden(&mut self, was: Befehl, attribute: &str, innen: &str) -> Erg<Knoten> {
        self.aendern_mit("", was, attribute, innen)
    }

    fn aendern_mit(&mut self, kopf: &str, was: Befehl, attribute: &str, innen: &str) -> Erg<Knoten> {
        let k = self.fragen_mit(kopf, was, attribute, innen)?;
        let a = k.alle("ResponseMessages");
        let a = a
            .first()
            .map(|r| &r.kinder)
            .filter(|k| !k.is_empty())
            .ok_or_else(|| Fehler::Antwort(t!("keine Bestätigung").into()))?;
        a.iter().try_for_each(pruefen)?;
        Ok(k)
    }

    /// Verschickt die Mail oder legt sie als Entwurf ab.
    pub(super) fn mail_hinaus(&mut self, a: &Ausgang, senden: bool) -> Erg<()> {
        let auf = match a.auf.as_ref().map(|(id, _)| self.stand(id)).transpose() {
            // Verschiebt oder löscht jemand die alte Mail, bleibt wenigstens der Text, als gewöhnlicher Entwurf.
            Err(Fehler::Abgelehnt(c, _)) if c == "ErrorItemNotFound" => {
                if senden {
                    return Err(Fehler::Fehlt(
                        t!("Die alte Mail dazu wurde verschoben oder gelöscht. Schließ hier, dann liegt dein Text bei den Entwürfen und geht von dort hinaus.").into(),
                    ));
                }
                None
            }
            r => r?,
        };
        // Dateien und Wichtigkeit gehen an einer Antwort erst, wenn es sie als Entwurf gibt. Eine geplante Mail bleibt nur
        // so bis zu ihrer Zeit in den Entwürfen. In einem Schritt läge gleich eine Kopie unter „Gesendet“,
        // und niemand könnte sie mehr aufhalten.
        let geplant = senden && a.spaeter.is_some();
        let in_schritten = geplant || (auf.is_some() && (!a.dateien.is_empty() || a.wichtig || a.spaeter.is_some()));
        let (wie, wohin) = if senden && !in_schritten { ("SendAndSaveCopy", "sentitems") } else { ("SaveOnly", "drafts") };
        // Gesendetes liegt dort, wo die anderen es auch sehen.
        let wer = a.postfach.clone().or_else(|| self.postfach.clone());
        let innen = format!(
            "<m:SavedItemFolderId>{}</m:SavedItemFolderId><m:Items>{}</m:Items>",
            stamm_in(wer.as_deref(), wohin),
            nachricht(a, auf.as_ref(), !in_schritten, self.zone)
        );
        // Über die alte Mail schreibt Exchange, von wem und wann sie war. Ohne das täte es das immer auf Englisch und in Weltzeit.
        let kopf = auf.as_ref().map_or(String::new(), |_| {
            format!(
                r#"<t:MailboxCulture>{}</t:MailboxCulture><t:TimeZoneContext><t:TimeZoneDefinition Id="{}"/></t:TimeZoneContext>"#,
                if deskpulse_kern::sprache::englisch() { "en-US" } else { "de-DE" },
                sicher(&crate::zeit::zonenname())
            )
        });
        let k = self.aendern_mit(&kopf, Befehl::CreateItem, &format!(r#" MessageDisposition="{wie}""#), &innen)?;
        if in_schritten {
            let halb = marke(&k)?;
            let fertig = self.anhaengen(halb.clone(), a);
            let r = match fertig {
                Ok(m) if senden => self.abschicken(&m, a).map_err(|f| (matches!(f, Fehler::Netz(_) | Fehler::Antwort(_)), f)),
                r => r.map(|_| ()).map_err(|f| (false, f)),
            };
            if let Err((vielleicht_draussen, f)) = r {
                // Die Mail geht in der App wieder auf. Ein halber Entwurf daneben würde nur verwirren.
                if !vielleicht_draussen {
                    let _ = self.mail_aendern(&halb.0, Tat::Weg, "");
                }
                return Err(f);
            }
        }
        if let Some(alt) = &a.alt {
            // Klappt das nicht, liegt der alte Entwurf eben noch da.
            let _ = self.mail_aendern(alt, Tat::Weg, "");
        }
        Ok(())
    }

    /// Dateien und Wichtigkeit an eine Antwort, die schon als Entwurf auf dem Server liegt.
    fn anhaengen(&mut self, mut entwurf: Marke, a: &Ausgang) -> Erg<Marke> {
        let feld = |was: &str, wert: &str| format!("<t:SetItemField>{was}<t:Message>{wert}</t:Message></t:SetItemField>");
        let mut neu = String::new();
        if a.wichtig {
            neu += &feld(r#"<t:FieldURI FieldURI="item:Importance"/>"#, WICHTIG);
        }
        if let Some(z) = a.spaeter {
            neu += &feld(SPAETER, &spaeter(z, self.zone));
        }
        if !neu.is_empty() {
            let innen = format!(
                r#"<m:ItemChanges><t:ItemChange>{}<t:Updates>{neu}</t:Updates></t:ItemChange></m:ItemChanges>"#,
                stelle("t:ItemId", &entwurf)
            );
            let k = self.aendern_senden(
                Befehl::UpdateItem,
                r#" MessageDisposition="SaveOnly" ConflictResolution="AutoResolve""#,
                &innen,
            )?;
            entwurf = marke(&k)?;
        }
        if a.dateien.is_empty() { Ok(entwurf) } else { self.dateien_dazu(entwurf, a) }
    }

    fn abschicken(&mut self, entwurf: &Marke, a: &Ausgang) -> Erg<()> {
        let innen = format!(
            "<m:ItemIds>{}</m:ItemIds><m:SavedItemFolderId>{}</m:SavedItemFolderId>",
            stelle("t:ItemId", entwurf),
            stamm_in(a.postfach.as_deref().or(self.postfach.as_deref()), "sentitems")
        );
        self.aendern_senden(Befehl::SendItem, r#" SaveItemToFolder="true""#, &innen).map(|_| ())
    }

    fn dateien_dazu(&mut self, entwurf: Marke, a: &Ausgang) -> Erg<Marke> {
        let innen = format!("{}<m:Attachments>{}</m:Attachments>", stelle("m:ParentItemId", &entwurf), dateien(a));
        let k = self.aendern_senden(Befehl::CreateAttachment, "", &innen)?;
        let ids = k.alle("AttachmentId");
        let neu = ids.last().filter(|i| !i.attribut("RootItemId").is_empty());
        Ok(neu.map_or(entwurf, |i| (i.attribut("RootItemId").into(), i.attribut("RootItemChangeKey").into())))
    }

    pub(super) fn mail_ganz(&mut self, id: &str) -> Erg<Vec<u8>> {
        let innen = format!(
            r#"<m:ItemShape><t:BaseShape>IdOnly</t:BaseShape><t:IncludeMimeContent>true</t:IncludeMimeContent></m:ItemShape><m:ItemIds><t:ItemId Id="{}"/></m:ItemIds>"#,
            sicher(id)
        );
        let k = self.fragen(Befehl::GetItem, "", &innen)?;
        k.alle("GetItemResponseMessage").into_iter().try_for_each(pruefen)?;
        let daten: String = k.alle("MimeContent").first().map_or("", |m| m.wert(&[])).split_ascii_whitespace().collect();
        match BASE64_STANDARD.decode(daten) {
            Ok(d) if !d.is_empty() => Ok(d),
            _ => Err(Fehler::Antwort(t!("Mail nicht lesbar").into())),
        }
    }

    pub(super) fn anhang_holen(&mut self, id: &str) -> Erg<Vec<u8>> {
        let innen = format!(
            r#"<m:AttachmentShape><t:IncludeMimeContent>true</t:IncludeMimeContent></m:AttachmentShape><m:AttachmentIds><t:AttachmentId Id="{}"/></m:AttachmentIds>"#,
            sicher(id)
        );
        let k = self.fragen(Befehl::GetAttachment, "", &innen)?;
        k.alle("GetAttachmentResponseMessage").into_iter().try_for_each(pruefen)?;
        // Nur der Anhang selbst. In einer angehängten Mail stecken vielleicht noch eigene.
        let oben = k.alle("Attachments");
        let a = oben.first().and_then(|a| a.kinder.first());
        let daten = a.and_then(|a| match a.name.as_str() {
            "FileAttachment" => a.kind("Content").or(Some(a).filter(|a| a.wert(&["Size"]).trim() == "0")),
            // Eine angehängte Mail kommt als Ganzes, so wie sie auch in einer .eml-Datei steht.
            _ => a.alle("MimeContent").first().copied(),
        });
        let daten = daten.ok_or_else(|| Fehler::Antwort(t!("Anhang ohne Inhalt").into()))?;
        let daten: String = if daten.name == "FileAttachment" { "" } else { daten.wert(&[]) }.split_ascii_whitespace().collect();
        BASE64_STANDARD.decode(daten).map_err(|_| Fehler::Antwort(t!("Anhang nicht lesbar").into()))
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::ews;
    use super::*;
    use crate::Server;
    use deskpulse_kern::datum::Datum;

    fn antwort(was: &str, innen: &str) -> String {
        format!(
            r#"<m:{was}Response><m:ResponseMessages><m:{was}ResponseMessage ResponseClass="Success"><m:ResponseCode>NoError</m:ResponseCode>{innen}</m:{was}ResponseMessage></m:ResponseMessages></m:{was}Response>"#
        )
    }

    const NEU: &str = r#"<m:Items><t:Message><t:ItemId Id="N&amp;1" ChangeKey="S1"/></t:Message></m:Items>"#;

    #[test]
    fn ganze_mail() {
        let da = antwort(
            "GetItem",
            r#"<m:Items><t:Message><t:MimeContent CharacterSet="UTF-8">SGFs bG8=</t:MimeContent></t:Message></m:Items>"#,
        );
        let (mut e, g) = ews(&[&da, &antwort("GetItem", "<m:Items/>")]);
        assert_eq!(e.mail_datei("A<1").unwrap(), b"Hallo");
        assert!(
            g.borrow()[0]
                .contains(r#"<t:IncludeMimeContent>true</t:IncludeMimeContent></m:ItemShape><m:ItemIds><t:ItemId Id="A&lt;1"/>"#)
        );
        assert!(matches!(e.mail_datei("A"), Err(Fehler::Antwort(_))), "eine leere Datei soll niemand verschicken");
    }

    #[test]
    fn gelesen_fahne_und_verschieben() {
        let nein = r#"<m:UpdateItemResponse><m:ResponseMessages><m:UpdateItemResponseMessage ResponseClass="Error"><m:ResponseCode>ErrorItemNotFound</m:ResponseCode></m:UpdateItemResponseMessage></m:ResponseMessages></m:UpdateItemResponse>"#;
        let (ok, da) = (antwort("UpdateItem", ""), antwort("GetItem", NEU));
        let (nach, weg) = (antwort("MoveItem", NEU), antwort("DeleteItem", ""));
        let (mut e, g) = ews(&[&da, &ok, &da, &ok, &da, &ok, &da, nein, &nach, &weg, &da, "<m:UpdateItemResponse/>"]);
        assert_eq!(e.aendern("A<1", Tat::Gelesen(true), ""), Ok(None));
        let tag = Datum::neu(2026, 12, 24).unwrap();
        e.aendern("A", Tat::Fahne(Fahne::Offen(Some(tag))), "").unwrap();
        e.aendern("A", Tat::Fahne(Fahne::Erledigt), "").unwrap();
        assert!(e.aendern("A", Tat::Fahne(Fahne::Keine), "").is_err());
        assert_eq!(e.aendern("A", Tat::Nach(3), "Ziel&"), Ok(Some("N&1".into())));
        assert_eq!(e.aendern("A", Tat::Weg, ""), Ok(None));
        assert!(e.aendern("A", Tat::Gelesen(true), "").is_err(), "ohne Bestätigung gilt es nicht");
        let g = g.borrow();
        assert!(
            g[0].contains(r#"Id="A&lt;1""#)
                && g[1].contains("<t:IsRead>true<")
                && g[1].contains(r#"SuppressReadReceipts="true""#)
        );
        // Ohne den frischen Stand lehnt Exchange es ab.
        assert!([1, 3, 5, 7].iter().all(|i| g[*i].contains(r#"ChangeKey="S1""#)), "{}", g[1]);
        // Mitternacht in Berlin.
        assert!(g[3].contains("<t:StartDate>2026-12-23T23:00:00Z</t:StartDate><t:DueDate>2026-12-23T23:00:00Z<"), "{}", g[3]);
        assert!(g[5].contains(">Complete<") && !g[5].contains("DueDate"));
        assert!(g[8].contains(r#"<t:FolderId Id="Ziel&amp;"/>"#) && g[9].contains("SoftDelete"));
    }

    #[test]
    fn alte_mail_ist_weg_und_einladung_gelesen() {
        let weg = r#"<m:R><m:ResponseMessages><m:GetItemResponseMessage ResponseClass="Error"><m:ResponseCode>ErrorItemNotFound</m:ResponseCode></m:GetItemResponseMessage></m:ResponseMessages></m:R>"#;
        let (mut e, g) = ews(&[weg, weg, &antwort("CreateItem", NEU)]);
        let a = Ausgang { auf: Some(("A".into(), Antwort::Absender)), betreff: "AW: Plan".into(), ..Ausgang::default() };
        assert!(matches!(e.senden(&a), Err(Fehler::Fehlt(t)) if t.contains("Entwürfen")));
        e.entwurf(&a).unwrap();
        assert!(g.borrow()[2].contains("<t:Message><t:Subject>AW: Plan<") && g.borrow()[2].contains("SaveOnly"));

        let da = r#"<m:R><m:ResponseMessages><m:GetItemResponseMessage ResponseClass="Success"><m:ResponseCode>NoError</m:ResponseCode><m:Items><t:MeetingRequest><t:ItemId Id="E" ChangeKey="S"/></t:MeetingRequest></m:Items></m:GetItemResponseMessage></m:ResponseMessages></m:R>"#;
        let (mut e, g) = ews(&[da, &antwort("UpdateItem", "")]);
        e.aendern("E", Tat::Gelesen(true), "").unwrap();
        assert!(g.borrow()[1].contains("<t:MeetingRequest><t:IsRead>true</t:IsRead></t:MeetingRequest>"));
    }

    #[test]
    fn kategorien() {
        let mail = |id: &str, k: &str| {
            format!(
                r#"<m:GetItemResponseMessage ResponseClass="Success"><m:ResponseCode>NoError</m:ResponseCode><m:Items><t:Message><t:ItemId Id="{id}" ChangeKey="S"/>{k}</t:Message></m:Items></m:GetItemResponseMessage>"#
            )
        };
        let weg = r#"<m:GetItemResponseMessage ResponseClass="Error"><m:ResponseCode>ErrorItemNotFound</m:ResponseCode></m:GetItemResponseMessage>"#;
        let alle = |innen: &str| format!("<m:R><m:ResponseMessages>{innen}</m:ResponseMessages></m:R>");
        let gut = r#"<m:UpdateItemResponseMessage ResponseClass="Success"><m:ResponseCode>NoError</m:ResponseCode></m:UpdateItemResponseMessage>"#;
        let nein = r#"<m:UpdateItemResponseMessage ResponseClass="Error"><m:ResponseCode>ErrorAccessDenied</m:ResponseCode></m:UpdateItemResponseMessage>"#;
        let zwei = "<t:Categories><t:String>A &amp; B</t:String><t:String>eilig</t:String></t:Categories>";
        let (mut e, g) = ews(&[
            &alle(&(mail("1", zwei) + weg + &mail("3", ""))),
            &alle(&(gut.to_string() + nein)),
            &alle(&mail("1", "<t:Categories><t:String>Eilig</t:String></t:Categories>")),
            &alle(gut),
            &alle(weg),
        ]);
        let eilig = Kategorie::neu("Eilig");
        let ids = ["1".to_string(), "2".into(), "3".into()];
        let r = e.aendern_viele(&ids, Tat::Kategorie(eilig, true), "");
        // Die Antworten gehören zur richtigen Mail, auch wenn in der Mitte eine fehlt.
        assert!(
            r.len() == 3
                && r[0] == Ok(None)
                && matches!(&r[1], Err(Fehler::Abgelehnt(..)))
                && matches!(&r[2], Err(Fehler::Fehlt(_)))
        );
        assert_eq!(e.aendern("1", Tat::Kategorie(eilig, false), ""), Ok(None));
        // Gibt es die Mail nicht mehr, geht keine leere Änderung hinaus.
        assert!(e.aendern("1", Tat::Kategorie(eilig, false), "").is_err());
        let g = g.borrow();
        assert_eq!(g.len(), 5);
        // Was sonst noch daran steht, bleibt.
        assert!(
            g[1].contains("<t:Categories><t:String>A &amp; B</t:String><t:String>Eilig</t:String></t:Categories>"),
            "{}",
            g[1]
        );
        assert!(g[1].contains(r#"<t:ItemId Id="3" ChangeKey="S"/>"#) && !g[1].contains(r#"Id="2""#));
        assert!(g[3].contains("<t:DeleteItemField><t:FieldURI FieldURI=\"item:Categories\"/></t:DeleteItemField>"));
    }

    #[test]
    fn viele_auf_einmal() {
        let m = |klasse: &str, code: &str, innen: &str| {
            format!(
                r#"<m:MoveItemResponseMessage ResponseClass="{klasse}"><m:ResponseCode>{code}</m:ResponseCode>{innen}</m:MoveItemResponseMessage>"#
            )
        };
        let alle =
            |innen: String| format!("<m:MoveItemResponse><m:ResponseMessages>{innen}</m:ResponseMessages></m:MoveItemResponse>");
        let drei = alle(
            m("Success", "NoError", NEU)
                + &m("Error", "ErrorItemNotFound", "")
                + &m("Warning", "ErrorBatchProcessingStopped", ""),
        );
        let (mut e, g) = ews(&[&drei, &alle(m("Success", "NoError", NEU))]);
        let ids = ["A".to_string(), "B<".into(), "C".into()];
        let r = e.aendern_viele(&ids, Tat::Nach(3), "Z");
        assert_eq!(r[0], Ok(Some("N&1".into())));
        assert!(r.len() == 3 && r[1].is_err() && r[2].is_err());
        // Fehlt eine Antwort, ist nicht klar, zu welcher Mail die anderen gehören.
        let r = e.aendern_viele(&ids, Tat::Nach(3), "Z");
        assert!(r.len() == 3 && r.iter().all(|r| r.is_err()));
        let g = g.borrow();
        assert!(g[0].contains(r#"<m:ItemIds><t:ItemId Id="A"/><t:ItemId Id="B&lt;"/><t:ItemId Id="C"/></m:ItemIds>"#));
    }

    #[test]
    fn nur_lesen_heisst_nicht_kopieren() {
        let recht = |darf: &str| {
            format!(
                r#"<m:GetItemResponseMessage ResponseClass="Success"><m:ResponseCode>NoError</m:ResponseCode><m:Items><t:Message><t:EffectiveRights><t:Delete>{darf}</t:Delete></t:EffectiveRights></t:Message></m:Items></m:GetItemResponseMessage>"#
            )
        };
        let rechte = format!("<m:R><m:ResponseMessages>{}{}</m:ResponseMessages></m:R>", recht("false"), recht("true"));
        let (mut e, g) = ews(&["<m:X/>", &rechte, &antwort("MoveItem", NEU)]);
        let _ = e.ordner_von("tom@firma.example");
        let vorher = g.borrow().len();
        let r = e.aendern_viele(&["A".into(), "B".into()], Tat::Nach(3), "Z");
        assert!(matches!(&r[0], Err(Fehler::Fehlt(_))) && r[1] == Ok(Some("N&1".into())), "{r:?}");
        let g = g.borrow();
        assert_eq!(g.len(), vorher + 2);
        assert!(g[vorher + 1].contains(r#"Id="B""#) && !g[vorher + 1].contains(r#"Id="A""#));
    }

    #[test]
    fn bild_im_text() {
        let png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\x0a\0".to_vec();
        let a = Ausgang {
            text: "Hier: [Bild 1.png]".into(),
            gestalt: vec![],
            dateien: vec![("Bild 1.png".into(), png.clone()), ("Plan.png".into(), vec![1])],
            ..ausgang()
        };
        let n = nachricht(&a, None, true, |_| 60);
        let cid = kennung("Bild 1.png", &png);
        assert!(n.contains(&format!("Hier: &lt;img src=&quot;cid:{cid}&quot;")), "{n}");
        assert!(n.contains(&format!("<t:Name>Bild 1.png</t:Name><t:ContentId>{cid}</t:ContentId><t:IsInline>true</t:IsInline>")));
        assert!(n.contains("<t:Name>Plan.png</t:Name><t:Content>"), "steht nicht im Text und bleibt ein Anhang");
        // Halb fett ist der Name kein Platzhalter mehr. Das Bild muss trotzdem zu sehen sein.
        let halb = gestalt::Marke { ort: 0..9, stil: gestalt::Stil::Fett };
        assert!(!nachricht(&Ausgang { gestalt: vec![halb], ..a }, None, true, |_| 60).contains("IsInline"));
    }

    fn ausgang() -> Ausgang {
        Ausgang {
            quittung: false,
            spaeter: None,
            wichtig: false,
            an: vec!["jana@firma.example".into()],
            cc: vec!["tom@firma.example".into()],
            bcc: vec![],
            betreff: "Schlüssel & <Tür>".into(),
            text: "Hallo\n<b>Jana</b>\u{1}\n\nGruß".into(),
            gestalt: vec![gestalt::Marke { ort: 0..5, stil: gestalt::Stil::Fett }],
            dateien: vec![],
            auf: None,
            alt: None,
            postfach: None,
            absender: None,
        }
    }

    #[test]
    fn im_namen_eines_geteilten_postfachs() {
        let stand = antwort("GetItem", r#"<m:Items><t:Message><t:ItemId Id="A" ChangeKey="S0"/></t:Message></m:Items>"#);
        let ok = antwort("CreateItem", "");
        let (mut e, g) = ews(&[&ok, &stand, &ok]);
        let a = Ausgang { postfach: Some("support@firma.example".into()), ..ausgang() };
        e.senden(&a).unwrap();
        e.senden(&Ausgang { auf: Some(("A".into(), Antwort::Absender)), ..a }).unwrap();
        let g = g.borrow();
        let von = "<t:From><t:Mailbox><t:EmailAddress>support@firma.example</t:EmailAddress></t:Mailbox></t:From>";
        // Exchange verlangt diese Reihenfolge.
        assert!(g[0].contains(&format!("</t:CcRecipients>{von}</t:Message>")), "{}", g[0]);
        assert!(g[2].contains(&format!("</t:CcRecipients>{von}<t:ReferenceItemId")), "{}", g[2]);
        let ablage = r#"Id="sentitems"><t:Mailbox><t:EmailAddress>support@firma.example<"#;
        assert!(g[0].contains(ablage) && g[2].contains(ablage));
    }

    #[test]
    fn neue_mail() {
        let (mut e, g) = ews(&[&antwort("CreateItem", ""), &antwort("DeleteItem", ""), &antwort("CreateItem", NEU)]);
        let a = Ausgang { dateien: vec![("Plan.pdf".into(), b"abc".to_vec())], alt: Some("Alt".into()), ..ausgang() };
        e.senden(&a).unwrap();
        e.entwurf(&ausgang()).unwrap();
        let g = g.borrow();
        assert!(g[0].contains(r#"MessageDisposition="SendAndSaveCopy""#) && g[0].contains(r#"Id="sentitems""#));
        assert!(g[0].contains("<t:Subject>Schlüssel &amp; &lt;Tür&gt;</t:Subject><t:Body"));
        // Im Text getippte Zeichen bleiben Zeichen, auch nach dem Auspacken beim Empfänger.
        assert!(g[0].contains("&amp;lt;b&amp;gt;Jana") && !g[0].contains('\u{1}'));
        assert!(g[0].contains("<t:Name>Plan.pdf</t:Name><t:Content>YWJj</t:Content>"));
        assert!(g[0].find("<t:Attachments>") < g[0].find("<t:ToRecipients>") && !g[0].contains("BccRecipients"));
        assert!(g[1].contains(r#"Id="Alt""#), "der alte Entwurf geht weg");
        assert!(g[2].contains("SaveOnly") && g[2].contains(r#"Id="drafts""#));
    }

    #[test]
    fn antwort_mit_datei() {
        let stand = antwort("GetItem", r#"<m:Items><t:Message><t:ItemId Id="A" ChangeKey="S0"/></t:Message></m:Items>"#);
        let da = antwort(
            "CreateAttachment",
            r#"<m:Attachments><t:FileAttachment><t:AttachmentId Id="D" RootItemId="N1" RootItemChangeKey="S2"/></t:FileAttachment></m:Attachments>"#,
        );
        let (mut e, g) =
            ews(&[&stand, &antwort("CreateItem", NEU), &da, &antwort("SendItem", ""), &stand, &antwort("CreateItem", "")]);
        let a = Ausgang { auf: Some(("A".into(), Antwort::Alle)), ..ausgang() };
        e.senden(&Ausgang { dateien: vec![("x.txt".into(), vec![1])], ..a.clone() }).unwrap();
        e.senden(&a).unwrap();
        let g = g.borrow();
        assert!(g[1].contains("SaveOnly") && g[1].contains("<t:ReplyToItem>"));
        assert!(g[1].contains(r#"<t:ReferenceItemId Id="A" ChangeKey="S0"/><t:NewBodyContent"#));
        assert!(g[2].contains(r#"<m:ParentItemId Id="N&amp;1" ChangeKey="S1"/>"#));
        assert!(g[3].contains(r#"<t:ItemId Id="N1" ChangeKey="S2"/>"#));
        assert!(g[5].contains("SendAndSaveCopy"));
    }

    #[test]
    fn weiterleiten() {
        let stand = antwort("GetItem", r#"<m:Items><t:Message><t:ItemId Id="A" ChangeKey="S0"/></t:Message></m:Items>"#);
        let (mut e, g) = ews(&[&stand, &antwort("CreateItem", "")]);
        e.senden(&Ausgang { auf: Some(("A".into(), Antwort::Weiter)), ..ausgang() }).unwrap();
        let g = g.borrow();
        assert!(g[1].contains("<t:ForwardItem>") && g[1].contains("SendAndSaveCopy"));
        assert!(g[1].contains(r#"<t:ReferenceItemId Id="A" ChangeKey="S0"/><t:NewBodyContent"#));
    }

    #[test]
    fn junk_melden() {
        let gut = &antwort("MarkAsJunk", r#"<m:MovedItemId Id="Neu"/>"#);
        let (mut e, g) = ews(&[gut]);
        assert_eq!(e.aendern("A", Tat::Junk(true, 3), "J").unwrap(), Some("Neu".into()));
        assert!(g.borrow()[0].contains(r#"<m:MarkAsJunk IsJunk="true" MoveItem="true"><m:ItemIds><t:ItemId Id="A"/>"#));
    }

    #[test]
    fn spaeter_und_mit_quittung() {
        let gut = &antwort("CreateItem", NEU);
        let spaeter = Some(Zeit::neu(deskpulse_kern::datum::Datum::neu(2026, 12, 28).unwrap(), 480));
        let a = Ausgang { quittung: true, spaeter, ..ausgang() };
        let (geaendert, raus) = (&antwort("UpdateItem", NEU), &antwort("SendItem", ""));
        let (mut e, g) = ews(&[gut, geaendert, raus]);
        e.senden(&a).unwrap();
        let eins = g.borrow()[0].clone();
        assert!(g.borrow()[2].contains("SendItem"));
        assert!(eins.contains(r#"PropertyTag="0x3FEF" PropertyType="SystemTime"/><t:Value>2026-12-28T"#), "{eins}");
        assert!(eins.contains("<t:IsReadReceiptRequested>true</t:IsReadReceiptRequested>") && eins.contains("SaveOnly"));
        // An einer Antwort geht die Zeit erst, wenn es sie als Entwurf gibt.
        let stand = &antwort("GetItem", NEU);
        let (mut e, g) = ews(&[stand, gut, geaendert, raus]);
        e.senden(&Ausgang { auf: Some(("A".into(), Antwort::Absender)), ..a }).unwrap();
        let g = g.borrow();
        // Datum und Wörter über der alten Mail wie hier, nicht auf Englisch und in Weltzeit.
        assert!(g[1].contains("<t:MailboxCulture>de-DE<") && g[1].contains("<t:TimeZoneContext><t:TimeZoneDefinition Id="));
        assert!(!eins.contains("MailboxCulture"));
        assert!(g[1].contains("SaveOnly") && g[2].contains("0x3FEF") && g[3].contains("SendItem"));
    }

    #[test]
    fn wichtig() {
        let stand = antwort("GetItem", r#"<m:Items><t:Message><t:ItemId Id="A" ChangeKey="S0"/></t:Message></m:Items>"#);
        let danach = antwort("UpdateItem", r#"<m:Items><t:Message><t:ItemId Id="N1" ChangeKey="S9"/></t:Message></m:Items>"#);
        let (mut e, g) =
            ews(&[&antwort("CreateItem", ""), &stand, &antwort("CreateItem", NEU), &danach, &antwort("SendItem", "")]);
        let a = Ausgang { wichtig: true, ..ausgang() };
        e.senden(&a).unwrap();
        // Eine Antwort nimmt die Angabe erst als Entwurf an.
        e.senden(&Ausgang { auf: Some(("A".into(), Antwort::Absender)), ..a }).unwrap();
        let g = g.borrow();
        assert!(g[0].contains("</t:Body><t:Importance>High</t:Importance><t:ToRecipients>"));
        assert!(g[2].contains("SaveOnly") && !g[2].contains("Importance"));
        assert!(g[3].contains(r#"<t:FieldURI FieldURI="item:Importance"/><t:Message><t:Importance>High<"#));
        assert!(g[4].contains(r#"<t:ItemId Id="N1" ChangeKey="S9"/>"#), "der Stand nach der Änderung");
    }

    #[test]
    fn anhang_als_datei() {
        let f = |innen: &str| antwort("GetAttachment", &format!("<m:Attachments>{innen}</m:Attachments>"));
        let (mut e, _) = ews(&[
            &f("<t:FileAttachment><t:Content>YW\nJj</t:Content></t:FileAttachment>"),
            &f("<t:ItemAttachment><t:Message><t:MimeContent>YQ==</t:MimeContent></t:Message></t:ItemAttachment>"),
            &f("<t:FileAttachment><t:Content>!</t:Content></t:FileAttachment>"),
            &f(
                "<t:ItemAttachment><t:Message><t:MimeContent>YQ==</t:MimeContent><t:Attachments><t:FileAttachment><t:Name>innen.pdf</t:Name></t:FileAttachment></t:Attachments></t:Message></t:ItemAttachment>",
            ),
            &f("<t:FileAttachment><t:Name>a</t:Name><t:Size>9</t:Size></t:FileAttachment>"),
            &f("<t:FileAttachment><t:Name>a</t:Name><t:Size>0</t:Size></t:FileAttachment>"),
        ]);
        assert_eq!(e.anhang("1").unwrap(), b"abc");
        assert_eq!(e.anhang("2").unwrap(), b"a");
        assert!(e.anhang("3").is_err());
        assert_eq!(e.anhang("4").unwrap(), b"a", "eine Mail mit eigenen Anhängen");
        assert!(e.anhang("5").is_err(), "nie still eine leere Datei");
        assert_eq!(e.anhang("6").unwrap(), b"");
    }
}
