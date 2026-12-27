//! Aufgaben und eigene Kontakte. Beides sind für Exchange nur andere Einträge in anderen Ordnern.

use super::{Befehl, Ews, felder, pruefen, schreiben::sauber};
use crate::{
    Aufgabe, AufgabeTat, Erg, Fehler, Kontakt, KontaktTat,
    xml::{Knoten, sicher},
    zeit::{Zeit, ganzer_tag, iso},
};

/// So viele Einträge kommen auf einmal, und so oft fragt die App höchstens weiter.
const SEITE: usize = 500;
const SEITEN: usize = 10;

fn indexfeld(art: &str, name: &str) -> String {
    format!(r#"<t:IndexedFieldURI FieldURI="contacts:{art}" FieldIndex="{name}"/>"#)
}

fn eintrag(name: &str, wert: &str) -> String {
    format!(r#"<t:Entry Key="{name}">{}</t:Entry>"#, text(wert))
}

fn text(t: &str) -> String {
    sicher(&sauber(t.trim()))
}

/// Outlook sortiert nach dem Nachnamen. Das letzte Wort ist er meistens.
fn teile(name: &str) -> (&str, &str) {
    name.trim().rsplit_once(' ').map_or((name.trim(), ""), |(v, n)| (v.trim(), n))
}

fn kontakt(k: &Knoten) -> Option<Kontakt> {
    let nummer = |art: &str, name: &str| {
        let alle = k.kind(art).map_or(&[][..], |k| &k.kinder);
        alle.iter().find(|e| e.attribut("Key") == name).map_or(String::new(), |e| e.text.trim().to_string())
    };
    let mail = nummer("EmailAddresses", "EmailAddress1");
    let firma = k.wert(&["CompanyName"]).trim();
    let name = [k.wert(&["DisplayName"]), k.wert(&["FileAs"]), firma, &mail].into_iter().find(|t| !t.trim().is_empty())?;
    Some(Kontakt {
        id: k.kind("ItemId")?.attribut("Id").into(),
        name: name.trim().into(),
        // Bei Leuten aus dem Haus steht hier manchmal nur ein langer interner Name.
        adresse: if mail.contains('@') { mail.clone() } else { String::new() },
        firma: firma.into(),
        telefon: nummer("PhoneNumbers", "BusinessPhone"),
        handy: nummer("PhoneNumbers", "MobilePhone"),
    })
}

impl Ews {
    /// Alles aus einem Ordner, Seite für Seite.
    fn alles_aus<T>(&mut self, ordner: &str, form: &str, dazu: &str, lesen: impl Fn(&Knoten) -> Option<T>) -> Erg<Vec<T>> {
        let wo = self.stamm(ordner);
        let mut aus = vec![];
        let mut ab = 0;
        for _ in 0..SEITEN {
            let k = self.fragen(
                Befehl::FindItem,
                r#" Traversal="Shallow""#,
                &format!(
                    r#"<m:ItemShape><t:BaseShape>IdOnly</t:BaseShape><t:AdditionalProperties>{form}</t:AdditionalProperties></m:ItemShape><m:IndexedPageItemView MaxEntriesReturned="{SEITE}" Offset="{ab}" BasePoint="Beginning"/>{dazu}<m:ParentFolderIds>{wo}</m:ParentFolderIds>"#
                ),
            )?;
            k.alle("FindItemResponseMessage").into_iter().try_for_each(pruefen)?;
            let hier: Vec<&Knoten> = k.alle("Items").into_iter().flat_map(|i| &i.kinder).collect();
            let letzte = k.alle("RootFolder").first().is_none_or(|w| w.attribut("IncludesLastItemInRange") != "false");
            ab += hier.len();
            aus.extend(hier.iter().filter_map(|k| lesen(k)));
            if letzte || hier.is_empty() {
                break;
            }
        }
        Ok(aus)
    }

    /// Alle offenen, die dringendste zuerst. Ohne Tag kommen sie zuletzt.
    pub(super) fn aufgaben_holen(&mut self) -> Erg<Vec<Aufgabe>> {
        let form = felder(&["item:Subject", "task:DueDate", "task:IsRecurring"]);
        let offen = r#"<m:Restriction><t:IsEqualTo><t:FieldURI FieldURI="task:IsComplete"/><t:FieldURIOrConstant><t:Constant Value="false"/></t:FieldURIOrConstant></t:IsEqualTo></m:Restriction>"#;
        let zone = self.zone;
        let mut aus = self.alles_aus("tasks", &form, offen, |k| {
            (k.name == "Task").then_some(())?;
            Some(Aufgabe {
                id: k.kind("ItemId")?.attribut("Id").into(),
                titel: k.wert(&["Subject"]).trim().into(),
                faellig: ganzer_tag(k.wert(&["DueDate"]), zone),
                serie: k.wahr("IsRecurring"),
            })
        })?;
        aus.sort_by_key(|a| (a.faellig.is_none(), a.faellig));
        Ok(aus)
    }

    pub(super) fn aufgabe_aendern(&mut self, tat: &AufgabeTat) -> Erg<()> {
        match tat {
            AufgabeTat::Neu(titel, faellig) => {
                // Ohne Zone: Exchange merkt sich bei Aufgaben nur den Tag. Umgerechnet wäre es der Tag davor.
                let bis = faellig.map_or(String::new(), |t| format!("<t:DueDate>{}</t:DueDate>", iso(Zeit::neu(t, 0))));
                self.anlegen("tasks", &format!("<t:Task><t:Subject>{}</t:Subject>{bis}</t:Task>", text(titel)))
            }
            AufgabeTat::Erledigt(id, ja) => {
                let stand = if *ja { "Completed" } else { "NotStarted" };
                self.eintrag_aendern(
                    id,
                    &format!(
                        r#"<t:SetItemField><t:FieldURI FieldURI="task:Status"/><t:Task><t:Status>{stand}</t:Status></t:Task></t:SetItemField>"#
                    ),
                )
            }
        }
    }

    pub(super) fn kontakte_holen(&mut self) -> Erg<Vec<Kontakt>> {
        let form = felder(&["contacts:FileAs", "contacts:DisplayName", "contacts:CompanyName"])
            + &indexfeld("EmailAddress", "EmailAddress1")
            + &indexfeld("PhoneNumber", "BusinessPhone")
            + &indexfeld("PhoneNumber", "MobilePhone");
        let mut aus = self.alles_aus("contacts", &form, "", |k| (k.name == "Contact").then(|| kontakt(k)).flatten())?;
        aus.sort_by_cached_key(|k| k.name.to_lowercase());
        Ok(aus)
    }

    pub(super) fn kontakt_aendern(&mut self, tat: &KontaktTat) -> Erg<()> {
        match tat {
            KontaktTat::Neu(k) => {
                let feld =
                    |n: &str, w: &str| if w.trim().is_empty() { String::new() } else { format!("<t:{n}>{}</t:{n}>", text(w)) };
                let liste = |n: &str, e: &[(&str, &String)]| {
                    let e: String = e.iter().filter(|(_, w)| !w.trim().is_empty()).map(|(k, w)| eintrag(k, w)).collect();
                    if e.is_empty() { e } else { format!("<t:{n}>{e}</t:{n}>") }
                };
                let (vor, nach) = teile(&k.name);
                let innen = [
                    feld("FileAs", &k.name),
                    feld("DisplayName", &k.name),
                    feld("GivenName", vor),
                    feld("CompanyName", &k.firma),
                    liste("EmailAddresses", &[("EmailAddress1", &k.adresse)]),
                    liste("PhoneNumbers", &[("BusinessPhone", &k.telefon), ("MobilePhone", &k.handy)]),
                    feld("Surname", nach),
                ]
                .concat();
                self.anlegen("contacts", &format!("<t:Contact>{innen}</t:Contact>"))
            }
            KontaktTat::Aendern { alt, neu } => {
                let mut was = String::new();
                let mut setzen = |stelle: &str, innen: Option<String>| {
                    was += &match innen {
                        Some(i) => format!("<t:SetItemField>{stelle}<t:Contact>{i}</t:Contact></t:SetItemField>"),
                        None => format!("<t:DeleteItemField>{stelle}</t:DeleteItemField>"),
                    };
                };
                // Nur was sich geändert hat. Zu einem Kontakt gehört in Outlook viel mehr, als hier steht.
                let voll = |w: &str| !w.trim().is_empty();
                let mut feld = |n: &str, w: &str| {
                    let stelle = format!(r#"<t:FieldURI FieldURI="contacts:{n}"/>"#);
                    setzen(&stelle, voll(w).then(|| format!("<t:{n}>{}</t:{n}>", text(w))));
                };
                if alt.name != neu.name {
                    let (vor, nach) = teile(&neu.name);
                    for (n, w) in [("FileAs", &*neu.name), ("DisplayName", &neu.name), ("GivenName", vor), ("Surname", nach)] {
                        feld(n, w);
                    }
                }
                if alt.firma != neu.firma {
                    feld("CompanyName", &neu.firma);
                }
                for (art, liste, key, a, n) in [
                    ("EmailAddress", "EmailAddresses", "EmailAddress1", &alt.adresse, &neu.adresse),
                    ("PhoneNumber", "PhoneNumbers", "BusinessPhone", &alt.telefon, &neu.telefon),
                    ("PhoneNumber", "PhoneNumbers", "MobilePhone", &alt.handy, &neu.handy),
                ] {
                    if a != n {
                        setzen(&indexfeld(art, key), voll(n).then(|| format!("<t:{liste}>{}</t:{liste}>", eintrag(key, n))));
                    }
                }
                if was.is_empty() { Ok(()) } else { self.eintrag_aendern(&alt.id, &was) }
            }
            // In die gelöschten Elemente, dort lässt er sich in Outlook zurückholen.
            KontaktTat::Weg(id) => {
                let innen = format!(r#"<m:ItemIds><t:ItemId Id="{}"/></m:ItemIds>"#, sicher(id));
                let k = self.fragen(Befehl::DeleteItem, r#" DeleteType="MoveToDeletedItems""#, &innen)?;
                k.alle("DeleteItemResponseMessage").into_iter().try_for_each(pruefen)
            }
        }
    }

    fn anlegen(&mut self, ordner: &str, was: &str) -> Erg<()> {
        let wo = self.stamm(ordner);
        let innen = format!("<m:SavedItemFolderId>{wo}</m:SavedItemFolderId><m:Items>{was}</m:Items>");
        let k = self.fragen(Befehl::CreateItem, "", &innen)?;
        k.alle("CreateItemResponseMessage").into_iter().try_for_each(pruefen)
    }

    fn eintrag_aendern(&mut self, id: &str, was: &str) -> Erg<()> {
        let ids = [id.to_string()];
        self.felder_aendern(&ids, "", |_| was.to_string())?
            .pop()
            .unwrap_or_else(|| Err(Fehler::Antwort("nichts".into())))
            .map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::ews;
    use super::*;
    use crate::Server;
    use deskpulse_kern::datum::Datum;

    fn gut(was: &str, innen: &str) -> String {
        format!(
            r#"<m:{was}Response><m:ResponseMessages><m:{was}ResponseMessage ResponseClass="Success"><m:ResponseCode>NoError</m:ResponseCode>{innen}</m:{was}ResponseMessage></m:ResponseMessages></m:{was}Response>"#
        )
    }

    fn liste(ende: bool, innen: &str) -> String {
        gut("FindItem", &format!(r#"<m:RootFolder IncludesLastItemInRange="{ende}"><t:Items>{innen}</t:Items></m:RootFolder>"#))
    }

    #[test]
    fn aufgaben() {
        let a = r#"<t:Task><t:ItemId Id="A"/><t:Subject>Ohne Tag</t:Subject></t:Task>"#;
        // Mitternacht in UTC und Mitternacht in Berlin meinen denselben Tag.
        let b = r#"<t:Task><t:ItemId Id="B"/><t:Subject>Morgen</t:Subject><t:DueDate>2026-12-27T00:00:00Z</t:DueDate></t:Task>"#;
        let c = r#"<t:Message><t:ItemId Id="X"/></t:Message><t:Task><t:ItemId Id="C"/><t:Subject>Heute</t:Subject><t:DueDate>2026-12-25T23:00:00Z</t:DueDate><t:IsRecurring>true</t:IsRecurring></t:Task>"#;
        let stand = gut("GetItem", r#"<m:Items><t:Task><t:ItemId Id="C" ChangeKey="S"/></t:Task></m:Items>"#);
        let (mut e, g) =
            ews(&[&liste(false, &format!("{a}{b}")), &liste(true, c), &gut("CreateItem", ""), &stand, &gut("UpdateItem", "")]);
        let l = e.aufgaben().unwrap();
        assert_eq!(l.iter().map(|a| a.id.as_str()).collect::<Vec<_>>(), ["C", "B", "A"]);
        assert_eq!((l[0].faellig, l[1].faellig), (Datum::neu(2026, 12, 26), Datum::neu(2026, 12, 27)));
        assert!(l[0].serie && !l[1].serie);
        e.aufgabe_tun(&AufgabeTat::Neu("Tür & Tor".into(), Datum::neu(2026, 12, 28))).unwrap();
        e.aufgabe_tun(&AufgabeTat::Erledigt("C".into(), true)).unwrap();
        let g = g.borrow();
        assert!(g[0].contains(r#"Offset="0""#) && g[1].contains(r#"Offset="2""#));
        assert!(g[2].contains("<t:Subject>Tür &amp; Tor</t:Subject><t:DueDate>2026-12-28T00:00:00</t:DueDate>"), "{}", g[2]);
        assert!(g[4].contains("<t:Task><t:Status>Completed<") && g[4].contains(r#"ChangeKey="S""#), "{}", g[4]);
    }

    #[test]
    fn kontakte() {
        let da = r#"<t:DistributionList><t:ItemId Id="V"/></t:DistributionList><t:Contact><t:ItemId Id="Z"/><t:FileAs>zoe</t:FileAs><t:EmailAddresses><t:Entry Key="EmailAddress1">/o=Firma/cn=zoe</t:Entry></t:EmailAddresses></t:Contact><t:Contact><t:ItemId Id="J"/><t:DisplayName>Jana Weber</t:DisplayName><t:CompanyName>Weber GmbH</t:CompanyName><t:EmailAddresses><t:Entry Key="EmailAddress1">jana@example.org</t:Entry></t:EmailAddresses><t:PhoneNumbers><t:Entry Key="MobilePhone">0170 1</t:Entry></t:PhoneNumbers></t:Contact>"#;
        let stand = gut("GetItem", r#"<m:Items><t:Contact><t:ItemId Id="J" ChangeKey="S"/></t:Contact></m:Items>"#);
        let (mut e, g) = ews(&[&liste(true, da), &gut("CreateItem", ""), &stand, &gut("UpdateItem", ""), &gut("DeleteItem", "")]);
        let l = e.kontakte().unwrap();
        assert_eq!((l.len(), l[0].name.as_str(), l[0].handy.as_str(), l[0].telefon.as_str()), (2, "Jana Weber", "0170 1", ""));
        assert_eq!((l[1].name.as_str(), l[1].adresse.as_str()), ("zoe", ""));
        let alt = l[0].clone();
        e.kontakt_tun(&KontaktTat::Neu(Kontakt { id: String::new(), name: "Anna Maria Groß".into(), ..alt.clone() })).unwrap();
        let neu = Kontakt { handy: String::new(), adresse: "j&w@example.org".into(), ..alt.clone() };
        e.kontakt_tun(&KontaktTat::Aendern { alt: alt.clone(), neu }).unwrap();
        // Nichts geändert, nichts gefragt.
        e.kontakt_tun(&KontaktTat::Aendern { alt: alt.clone(), neu: alt }).unwrap();
        e.kontakt_tun(&KontaktTat::Weg("J".into())).unwrap();
        let g = g.borrow();
        assert!(
            g[1].contains("<t:GivenName>Anna Maria</t:GivenName>") && g[1].contains("<t:Surname>Groß</t:Surname>"),
            "{}",
            g[1]
        );
        assert!(g[3].contains(r#"<t:Entry Key="EmailAddress1">j&amp;w@example.org<"#), "{}", g[3]);
        assert!(
            g[3].contains(r#"<t:DeleteItemField><t:IndexedFieldURI FieldURI="contacts:PhoneNumber" FieldIndex="MobilePhone"/>"#)
        );
        assert!(!g[3].contains("DisplayName") && !g[3].contains("CompanyName"));
        assert!(g[4].contains("MoveToDeletedItems") && g.len() == 5);
    }
}
