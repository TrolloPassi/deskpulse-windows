//! Regeln für den Posteingang. Sie laufen auf dem Server, auch wenn die App zu ist.

use super::{Befehl, Ews, pruefen};
use crate::{
    Erg, Fehler, Regel, Regeln,
    xml::{Knoten, sicher},
};
use deskpulse_kern::{t, tf};

fn antwort(k: &Knoten, was: Befehl) -> Erg<&Knoten> {
    let alle = k.alle(&format!("{}Response", was.name()));
    let a = *alle.first().ok_or_else(|| Fehler::Antwort(t!("nichts zu den Regeln").into()))?;
    match a.wert(&["ResponseCode"]) {
        "ErrorOutlookRuleBlobExists" => Err(Fehler::Fehlt(t!(AUS_OUTLOOK).into())),
        "ErrorRulesOverQuota" => Err(Fehler::Fehlt(t!("Mehr Regeln passen nicht in dein Postfach.").into())),
        _ => pruefen(a).map(|()| a),
    }
}

/// Outlook legt eigene Daten zu seinen Regeln ab. Exchange ändert dann nur etwas, wenn man sie löscht.
/// Dabei gingen Regeln verloren, die nur Outlook kennt. Das macht die App nie.
const AUS_OUTLOOK: &str = "Deine Regeln verwaltet Outlook. Ändere sie dort, sonst gingen welche verloren.";

fn lesen(r: &Knoten) -> Regel {
    let namen = |k: &Knoten| -> Vec<String> {
        k.kinder.iter().map(|a| if a.kinder.is_empty() { a.text.clone() } else { wer(a) }).filter(|t| !t.is_empty()).collect()
    };
    let mut wenn = vec![];
    let mut tut = vec![];
    let mut nach = None;
    for b in r.kind("Conditions").map_or(&[][..], |k| &k.kinder) {
        wenn.push(match b.name.as_str() {
            "FromAddresses" | "ContainsSenderStrings" => tf!("von {}", namen(b).join(t!(" oder "))),
            "SentToAddresses" | "ContainsRecipientStrings" => tf!("an {}", namen(b).join(t!(" oder "))),
            "ContainsSubjectStrings" => tf!("im Betreff „{}“", namen(b).join(t!("“ oder „"))),
            "ContainsSubjectOrBodyStrings" => tf!("im Text „{}“", namen(b).join(t!("“ oder „"))),
            "HasAttachments" => t!("mit Anhang").into(),
            _ => t!("weitere Bedingungen").into(),
        });
    }
    if r.kind("Exceptions").is_some_and(|k| !k.kinder.is_empty()) {
        wenn.push(t!("mit Ausnahmen").into());
    }
    for a in r.kind("Actions").map_or(&[][..], |k| &k.kinder) {
        match a.name.as_str() {
            "MoveToFolder" => nach = a.kind("FolderId").map(|f| f.attribut("Id").to_string()),
            "StopProcessingRules" => {}
            "Delete" | "PermanentDelete" => tut.push(t!("löschen").to_string()),
            "ForwardToRecipients" | "ForwardAsAttachmentToRecipients" | "RedirectToRecipients" => {
                tut.push(tf!("weiterleiten an {}", namen(a).join(", ")))
            }
            "MarkAsRead" => tut.push(t!("als gelesen merken").into()),
            _ => tut.push("mehr".into()),
        }
    }
    wenn.dedup();
    tut.dedup();
    Regel {
        id: r.wert(&["RuleId"]).into(),
        name: r.wert(&["DisplayName"]).into(),
        an: r.wahr("IsEnabled") && !r.wahr("IsInError"),
        wenn: wenn.join(", "),
        nach,
        tut: tut.join(", "),
        rang: r.wert(&["Priority"]).parse().unwrap_or(0),
    }
}

/// Bei Leuten aus dem Haus steht als Adresse manchmal nur ein langer interner Name.
fn wer(a: &Knoten) -> String {
    let (adresse, name) = (a.wert(&["EmailAddress"]), a.wert(&[t!("Name")]));
    if adresse.contains('@') || name.is_empty() { adresse } else { name }.into()
}

impl Ews {
    fn mein(&self) -> String {
        self.postfach.as_deref().map_or(String::new(), |p| format!("<m:MailboxSmtpAddress>{}</m:MailboxSmtpAddress>", sicher(p)))
    }

    pub(super) fn regeln_holen(&mut self) -> Erg<Regeln> {
        let k = self.fragen(Befehl::GetInboxRules, "", &self.mein())?;
        let a = antwort(&k, Befehl::GetInboxRules)?;
        let mut liste: Vec<_> = a.alle("Rule").into_iter().map(lesen).collect();
        liste.sort_by_key(|r| r.rang);
        Ok(Regeln { liste, von_outlook: a.wahr("OutlookRuleBlobExists") })
    }

    pub(super) fn regel_dazu(&mut self, von: &str, ordner: &str) -> Erg<()> {
        let da = self.regeln_holen()?;
        if da.von_outlook {
            return Err(Fehler::Fehlt(t!(AUS_OUTLOOK).into()));
        }
        // Die neue kommt nach allen anderen dran.
        let rang = da.liste.iter().map(|r| r.rang).max().unwrap_or(0).max(0) + 1;
        let von = sicher(von);
        self.regeln_aendern(&format!(
            "<t:CreateRuleOperation><t:Rule><t:DisplayName>{von}</t:DisplayName><t:Priority>{rang}</t:Priority><t:IsEnabled>true</t:IsEnabled><t:Conditions><t:FromAddresses><t:Address><t:EmailAddress>{von}</t:EmailAddress></t:Address></t:FromAddresses></t:Conditions><t:Actions><t:MoveToFolder><t:FolderId Id=\"{}\"/></t:MoveToFolder></t:Actions></t:Rule></t:CreateRuleOperation>",
            sicher(ordner)
        ))
    }

    pub(super) fn regel_loeschen(&mut self, id: &str) -> Erg<()> {
        self.regeln_aendern(&format!("<t:DeleteRuleOperation><t:RuleId>{}</t:RuleId></t:DeleteRuleOperation>", sicher(id)))
    }

    fn regeln_aendern(&mut self, was: &str) -> Erg<()> {
        let innen =
            format!("{}<m:RemoveOutlookRuleBlob>false</m:RemoveOutlookRuleBlob><m:Operations>{was}</m:Operations>", self.mein());
        let k = self.fragen(Befehl::UpdateInboxRules, "", &innen)?;
        antwort(&k, Befehl::UpdateInboxRules).map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::ews;
    use super::*;
    use crate::Server;

    fn da(outlook: bool) -> String {
        format!(
            r#"<m:GetInboxRulesResponse ResponseClass="Success"><m:ResponseCode>NoError</m:ResponseCode><m:OutlookRuleBlobExists>{outlook}</m:OutlookRuleBlobExists><m:InboxRules><t:Rule><t:RuleId>B</t:RuleId><t:DisplayName>Zwei</t:DisplayName><t:Priority>2</t:Priority><t:IsEnabled>false</t:IsEnabled><t:Conditions><t:HasAttachments>true</t:HasAttachments></t:Conditions><t:Actions><t:Delete>true</t:Delete></t:Actions></t:Rule><t:Rule><t:RuleId>A</t:RuleId><t:DisplayName>Eins</t:DisplayName><t:Priority>1</t:Priority><t:IsEnabled>true</t:IsEnabled><t:Conditions><t:ContainsSubjectStrings><t:String>Backup</t:String><t:String>Sicherung</t:String></t:ContainsSubjectStrings><t:FromAddresses><t:Address><t:Name>Jana Weber</t:Name><t:EmailAddress>/o=Firma/cn=jana</t:EmailAddress></t:Address></t:FromAddresses></t:Conditions><t:Actions><t:MoveToFolder><t:FolderId Id="O"/></t:MoveToFolder><t:StopProcessingRules>true</t:StopProcessingRules></t:Actions></t:Rule></m:InboxRules></m:GetInboxRulesResponse>"#
        )
    }
    const GUT: &str = r#"<m:UpdateInboxRulesResponse ResponseClass="Success"><m:ResponseCode>NoError</m:ResponseCode></m:UpdateInboxRulesResponse>"#;

    #[test]
    fn ansehen_anlegen_loeschen() {
        let (mut e, g) = ews(&[&da(false), &da(false), GUT, GUT]);
        let r = e.regeln().unwrap();
        assert!(!r.von_outlook);
        let (a, b) = (&r.liste[0], &r.liste[1]);
        assert_eq!((a.id.as_str(), a.an, a.nach.as_deref(), a.tut.as_str()), ("A", true, Some("O"), ""));
        assert_eq!(a.wenn, "im Betreff „Backup“ oder „Sicherung“, von Jana Weber");
        assert_eq!((b.an, b.wenn.as_str(), b.tut.as_str(), &b.nach), (false, "mit Anhang", "löschen", &None));
        e.regel_neu("tom&co@example.org", "Z").unwrap();
        e.regel_weg("A").unwrap();
        let g = g.borrow();
        assert!(g[2].contains("<t:Priority>3</t:Priority>") && g[2].contains("tom&amp;co@example.org"));
        assert!(g[3].contains("<t:DeleteRuleOperation><t:RuleId>A</t:RuleId>"));
        // Sonst wären Regeln weg, die nur Outlook kennt.
        assert!(g.iter().all(|f| !f.contains("RemoveOutlookRuleBlob>true")));
    }

    #[test]
    fn regeln_von_outlook_bleiben() {
        let nein = r#"<m:UpdateInboxRulesResponse ResponseClass="Error"><m:ResponseCode>ErrorOutlookRuleBlobExists</m:ResponseCode></m:UpdateInboxRulesResponse>"#;
        let (mut e, g) = ews(&[&da(true), nein]);
        assert_eq!(e.regel_neu("tom@example.org", "Z"), Err(Fehler::Fehlt(AUS_OUTLOOK.into())));
        assert_eq!(g.borrow().len(), 1, "gar nicht erst versucht");
        assert_eq!(e.regel_weg("A"), Err(Fehler::Fehlt(AUS_OUTLOOK.into())));
    }
}
