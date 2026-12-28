//! Exchange über EWS (Exchange Web Services). Auf eigenen Servern bleibt das der Weg,
//! nur in der Cloud von Microsoft wird es abgeschaltet.

mod kalender;
mod regeln;
mod sachen;

use crate::{
    Ausgang, Brief, Eintrag, Ende, Erg, Fehler, Geteilt, Kopf, Meldung, Ordner, Person, Raum, Server, Spanne, Stueck, Treffer,
    Wache, baum,
    netz::{Adresse, Anmeldung, Frage, Leitung, Schnitt, WinHttp},
    verzeichnis::Verzeichnis,
    xml::{Knoten, sicher},
    zeit::{Zeit, Zone, aus_utc, ganzer_tag, heute, lokal},
};
use base64::prelude::*;
use deskpulse_kern::{
    datum::Datum,
    frei::{Lage, Zeitraum},
    html,
    mail::{Anhang, Art, Fahne, Filter, Inhalt, Reihe, Sortierung, Tat, Wer},
    schutz, suche,
};
use deskpulse_kern::{t, tf};

mod abwesend;
pub(crate) mod schreiben;

pub const PFAD: &str = "/EWS/Exchange.asmx";

/// Alles, was diese App von Exchange verlangen kann. Was hier nicht steht, lässt sich nicht senden.
/// Ab `CreateItem` ändern sie etwas und laufen nur, wenn jemand in der App darauf klickt.
#[derive(Clone, Copy)]
enum Befehl {
    FindFolder,
    GetFolder,
    FindItem,
    GetItem,
    GetAttachment,
    GetRoomLists,
    GetRooms,
    GetUserAvailability,
    ResolveNames,
    Subscribe,
    GetStreamingEvents,
    GetUserConfiguration,
    CreateItem,
    UpdateItem,
    MoveItem,
    DeleteItem,
    CreateAttachment,
    SendItem,
    GetUserOofSettings,
    SetUserOofSettings,
    CreateFolder,
    UpdateFolder,
    MoveFolder,
    DeleteFolder,
    EmptyFolder,
    MarkAllItemsAsRead,
    MarkAsJunk,
    GetInboxRules,
    UpdateInboxRules,
    UpdateUserConfiguration,
    CreateUserConfiguration,
}

impl Befehl {
    fn name(self) -> &'static str {
        match self {
            Self::FindFolder => "FindFolder",
            Self::GetFolder => "GetFolder",
            Self::FindItem => "FindItem",
            Self::GetItem => "GetItem",
            Self::GetAttachment => "GetAttachment",
            Self::GetRoomLists => "GetRoomLists",
            Self::GetRooms => "GetRooms",
            Self::GetUserAvailability => "GetUserAvailabilityRequest",
            Self::ResolveNames => "ResolveNames",
            Self::Subscribe => "Subscribe",
            Self::GetStreamingEvents => "GetStreamingEvents",
            Self::CreateItem => "CreateItem",
            Self::UpdateItem => "UpdateItem",
            Self::MoveItem => "MoveItem",
            Self::DeleteItem => "DeleteItem",
            Self::CreateAttachment => "CreateAttachment",
            Self::SendItem => "SendItem",
            Self::MarkAsJunk => "MarkAsJunk",
            Self::GetInboxRules => "GetInboxRules",
            Self::UpdateInboxRules => "UpdateInboxRules",
            Self::UpdateUserConfiguration => "UpdateUserConfiguration",
            Self::CreateUserConfiguration => "CreateUserConfiguration",
            Self::GetUserOofSettings => "GetUserOofSettingsRequest",
            Self::SetUserOofSettings => "SetUserOofSettingsRequest",
            Self::CreateFolder => "CreateFolder",
            Self::UpdateFolder => "UpdateFolder",
            Self::MoveFolder => "MoveFolder",
            Self::DeleteFolder => "DeleteFolder",
            Self::EmptyFolder => "EmptyFolder",
            Self::MarkAllItemsAsRead => "MarkAllItemsAsRead",
            Self::GetUserConfiguration => "GetUserConfiguration",
        }
    }
}

pub struct Ews {
    leitung: Box<dyn Leitung>,
    pfad: String,
    zone: Zone,
    version: String,
    /// Das Adressbuch der Domäne. Es kennt auch Räume, die in keiner Raumliste stehen.
    verzeichnis: Option<Verzeichnis>,
    /// Je Domäne, ob dort Kollegen sind, sonst wie oft niemand zu finden war. Siehe `kollege`.
    kollegen: std::collections::HashMap<String, Result<(), u8>>,
    /// Für die zweite Verbindung, die auf Neues wartet.
    lauschen: Option<(Adresse, Anmeldung)>,
    /// Wessen Postfach. Ohne das nimmt Exchange das der Anmeldung, und Windows schickt manchmal
    /// eine andere mit als die, mit der man angemeldet ist.
    postfach: Option<String>,
    /// Es sind auch Ordner aus anderen Postfächern im Spiel.
    fremde: bool,
    /// Zusätzliche Kopfzeilen, etwa zu welchem Postfach die Frage soll.
    kopf: String,
    raumliste: Option<std::path::PathBuf>,
    /// Was Autodiscover an geteilten Postfächern nennt.
    geteilt: Vec<Geteilt>,
}

const BEKANNT: [(&str, Art); 5] = [
    ("inbox", Art::Eingang),
    ("drafts", Art::Entwuerfe),
    ("sentitems", Art::Gesendet),
    ("junkemail", Art::Junk),
    ("deleteditems", Art::Geloescht),
];

/// PidTagLastVerbExecuted: was man zuletzt mit der Mail tat. 102 und 103 heißen beantwortet.
const ZULETZT: &str = r#"<t:ExtendedFieldURI PropertyTag="0x1081" PropertyType="Integer"/>"#;

fn felder(namen: &[&str]) -> String {
    namen.iter().map(|n| format!(r#"<t:FieldURI FieldURI="{n}"/>"#)).collect()
}

/// Was die Liste von jeder Mail braucht.
fn kopfform() -> String {
    let form = felder(&[
        "item:Subject",
        "message:From",
        "item:DateTimeReceived",
        "message:IsRead",
        "item:HasAttachments",
        "item:Preview",
        "item:Flag",
        "item:Categories",
        "item:Importance",
        "item:ConversationId",
    ]);
    format!(
        "<m:ItemShape><t:BaseShape>IdOnly</t:BaseShape><t:AdditionalProperties>{form}{ZULETZT}</t:AdditionalProperties></m:ItemShape>"
    )
}

const NEUESTE: &str = r#"<m:SortOrder><t:FieldOrder Order="Descending"><t:FieldURI FieldURI="item:DateTimeReceived"/></t:FieldOrder></m:SortOrder>"#;

/// Was der Server über einen Kalender sagt.
fn belegungen(a: &Knoten, zone: Zone) -> Erg<Vec<(Spanne, Lage, String)>> {
    a.kinder.iter().try_for_each(pruefen)?;
    if matches!(a.wert(&["FreeBusyView", "FreeBusyViewType"]), "" | "None") {
        return Err(Fehler::Fehlt(t!("Dieser Kalender ist nicht freigegeben.").into()));
    }
    let mut aus: Vec<_> = a
        .alle("CalendarEvent")
        .into_iter()
        .filter_map(|e| {
            let lage = match e.wert(&["BusyType"]) {
                "Busy" => Lage::Beschaeftigt,
                "Tentative" => Lage::Vorbehalt,
                "OOF" => Lage::Abwesend,
                "WorkingElsewhere" => Lage::Anderswo,
                _ => return None,
            };
            let d = |feld| e.wert(&["CalendarEventDetails", feld]);
            let titel = if d("IsPrivate") == "true" { "" } else { d("Subject").trim() };
            let spanne = (aus_utc(e.wert(&["StartTime"]), zone)?, aus_utc(e.wert(&["EndTime"]), zone)?);
            Some((spanne, lage, titel.to_string()))
        })
        .collect();
    aus.sort();
    Ok(aus)
}

/// Alle Mails in einer Antwort auf `FindItem`.
fn koepfe(k: &Knoten, zone: Zone) -> Vec<Kopf> {
    k.alle("Items")
        .iter()
        .flat_map(|i| &i.kinder)
        .filter_map(|m| {
            Some(Kopf {
                id: m.kind("ItemId")?.attribut("Id").into(),
                von: m.wert(&["From", "Mailbox", "Name"]).into(),
                betreff: m.wert(&["Subject"]).into(),
                vorschau: m.wert(&["Preview"]).split_whitespace().collect::<Vec<_>>().join(" "),
                // Outlook rundet auf die Minute, sonst stünde hier oft eine weniger.
                eingang: lokal(m.wert(&["DateTimeReceived"]), zone)?
                    .plus(i64::from(m.wert(&["DateTimeReceived"]).get(17..19).is_some_and(|s| s >= "30"))),
                // Besprechungen und Berichte ohne diese Angabe gelten als gelesen.
                gelesen: m.kind("IsRead").is_none() || m.wahr("IsRead"),
                fahne: match m.wert(&["Flag", "FlagStatus"]) {
                    "Flagged" => Fahne::Offen(lokal(m.wert(&["Flag", "DueDate"]), zone).map(|z| z.tag)),
                    "Complete" => Fahne::Erledigt,
                    _ => Fahne::Keine,
                },
                beantwortet: matches!(m.wert(&["ExtendedProperty", "Value"]), "102" | "103"),
                kategorien: m
                    .kind("Categories")
                    .map_or(vec![], |k| k.alle("String").iter().map(|s| s.text.trim().into()).collect()),
                anhang: m.wahr("HasAttachments"),
                wichtig: m.wert(&["Importance"]) == "High",
                unterhaltung: m.kind("ConversationId").map_or(String::new(), |u| u.attribut("Id").into()),
            })
        })
        .collect()
}

/// Macht aus getippten Wörtern eine Suche in der Sprache von Exchange (AQS). Alle müssen vorkommen,
/// der Anfang eines Worts genügt. Was dort eine Bedeutung hätte, etwa „von:" oder „OR", bleibt normaler Text.
fn suchfrage(text: &str, heute: Datum) -> String {
    let f = suche::Frage::lesen(text, heute);
    let rein = |w: &str| w.chars().filter(|c| *c != '"' && !c.is_control()).collect::<String>();
    let wort = |w: &str| {
        let w = rein(w);
        match w.chars().any(char::is_alphanumeric) {
            false => None,
            true if w.chars().all(char::is_alphanumeric) => Some(format!("{w}*")),
            true => Some(format!("\"{w}\"")),
        }
    };
    let mut aus: Vec<String> = f.worte.iter().filter_map(|w| wort(w)).collect();
    for (feld, werte) in [("from", &f.von), ("subject", &f.betreff)] {
        aus.extend(
            werte.iter().map(|w| rein(w)).filter(|w| w.chars().any(char::is_alphanumeric)).map(|w| format!("{feld}:\"{w}\"")),
        );
    }
    if f.anhang {
        aus.push("hasattachment:true".into());
    }
    if f.ab.is_some() || f.bis.is_some() {
        // Ein Tag mehr auf jeder Seite, falls der Server anders rechnet. Genau nimmt es die Liste.
        // Nur so findet Exchange 2019 etwas, mit 12/27/2026 kommt immer nichts.
        let iso = |d: Datum| {
            let (j, m, t) = d.teile();
            format!("{j:04}-{m:02}-{t:02}")
        };
        let ab = f.ab.map_or("1990-01-01".into(), |d| iso(d + -1));
        aus.push(format!("received:{ab}..{}", iso(f.bis.unwrap_or(heute) + 1)));
    }
    aus.join(" ")
}

fn zahl(k: &Knoten, name: &str) -> usize {
    k.wert(&[name]).trim().parse().unwrap_or(0)
}

const KEIN_RECHT: &str = "Dafür fehlt dem Konto das Recht.";

/// Eine Antwort, die selbst sagt, ob es geklappt hat.
fn pruefen(k: &Knoten) -> Erg<()> {
    if k.attribut("ResponseClass") != "Error" {
        return Ok(());
    }
    let code = k.wert(&["ResponseCode"]);
    Err(match code {
        "ErrorAccessDenied" | "ErrorNoFreeBusyAccess" | "ErrorCannotDeleteObject" => Fehler::Fehlt(t!(KEIN_RECHT).into()),
        "ErrorMessageSizeExceeded" => Fehler::Fehlt(t!("Die Mail ist größer, als euer Mailserver annimmt.").into()),
        "ErrorNonExistentMailbox" | "ErrorMissingEmailAddress" => {
            Fehler::Fehlt(t!("Zu dieser Anmeldung gibt es kein Postfach.").into())
        }
        "ErrorSendAsDenied" => Fehler::Fehlt(t!("Du darfst nicht im Namen dieses Postfachs senden. Frag deine IT.").into()),
        _ if gerade_nicht(code).is_some() => {
            ruhe_geben(code, k);
            return gerade_nicht(code).map_or(Ok(()), Err);
        }
        _ => Fehler::Abgelehnt(code.into(), k.wert(&["MessageText"]).into()),
    })
}

/// Das liegt nicht an der Anfrage. Später geht dieselbe vielleicht, und eine Änderung kann trotzdem angekommen sein.
fn gerade_nicht(code: &str) -> Option<Fehler> {
    let text = match code {
        "ErrorServerBusy" | "ErrorExceededConnectionCount" => t!("Der Server ist gerade überlastet."),
        "ErrorTimeoutExpired" | "ErrorInternalServerTransientError" | "ErrorMailboxStoreUnavailable" => {
            t!("Der Server antwortet gerade nicht.")
        }
        _ => return None,
    };
    Some(Fehler::Netz(text.into()))
}

/// Wie lange der Server Ruhe möchte, in Millisekunden. Steht bei einer Absage im Fehler oder in der Antwort.
fn wunsch(k: &Knoten) -> Option<u64> {
    k.alle("Value").into_iter().find(|v| v.attribut("Name") == "BackOffMilliseconds")?.wert(&[]).trim().parse().ok()
}

fn ruhe_geben(code: &str, k: &Knoten) {
    if matches!(code, "ErrorServerBusy" | "ErrorExceededConnectionCount") {
        crate::ruhe::verlangt(wunsch(k));
    }
}

/// So fängt die Liste an, wenn Outlook sie anlegt.
const LEERE_KATEGORIEN: &str = r#"<?xml version="1.0"?>
<categories default="" lastSavedSession="0" lastSavedTime="1601-01-01T00:00:00.000" xmlns="CategoryList.xsd"></categories>"#;

/// Ein fester Ordner in diesem Postfach, ohne Angabe in dem der Anmeldung.
fn stamm_in(wer: Option<&str>, name: &str) -> String {
    let wer = wer.map(|p| format!("<t:Mailbox><t:EmailAddress>{}</t:EmailAddress></t:Mailbox>", sicher(p)));
    format!(r#"<t:DistinguishedFolderId Id="{name}">{}</t:DistinguishedFolderId>"#, wer.unwrap_or_default())
}

/// Eine neue Kennung, wie Windows sie schreibt.
fn kennung() -> String {
    use std::hash::{BuildHasher, RandomState};
    let z = || RandomState::new().hash_one(std::time::SystemTime::now());
    let (a, b) = (z(), z());
    format!(
        "{{{:08X}-{:04X}-4{:03X}-{:04X}-{:012X}}}",
        a >> 32,
        (a >> 16) & 0xFFFF,
        a & 0xFFF,
        (b >> 48) & 0x3FFF | 0x8000,
        b & 0xFFFF_FFFF_FFFF
    )
}

impl Ews {
    /// Outlook legt sie als XML zum Kalender. Wer nie Outlook benutzt hat, hat dort nichts.
    fn kategorien_xml(&mut self) -> Erg<Option<String>> {
        let innen = format!(
            r#"<m:UserConfigurationName Name="CategoryList">{}</m:UserConfigurationName><m:UserConfigurationProperties>XmlData</m:UserConfigurationProperties>"#,
            stamm_in(self.postfach.as_deref(), "calendar")
        );
        let k = self.fragen(Befehl::GetUserConfiguration, "", &innen)?;
        match k.alle("GetUserConfigurationResponseMessage").into_iter().try_for_each(pruefen) {
            Err(Fehler::Abgelehnt(c, _)) if c == "ErrorItemNotFound" => return Ok(None),
            r => r?,
        }
        let daten: String = k.alle("XmlData").first().map_or("", |x| x.wert(&[])).split_ascii_whitespace().collect();
        let daten = BASE64_STANDARD.decode(daten).map_err(|_| Fehler::Antwort(t!("Kategorien nicht lesbar").into()))?;
        if daten.is_empty() {
            return Ok(None);
        }
        String::from_utf8(daten).map(Some).map_err(|_| Fehler::Antwort(t!("Kategorien nicht lesbar").into()))
    }

    pub fn neu(leitung: Box<dyn Leitung>, pfad: &str, zone: Zone) -> Self {
        let pfad = if pfad.len() > 1 { pfad } else { PFAD };
        Self {
            leitung,
            pfad: pfad.into(),
            zone,
            version: String::new(),
            verzeichnis: None,
            kollegen: Default::default(),
            raumliste: None,
            lauschen: None,
            postfach: None,
            geteilt: vec![],
            fremde: false,
            kopf: String::new(),
        }
    }

    /// Räume und Leute gehen gleich. Bei Räumen auch, worum es geht. Bei Personen fragt die App nur nach den Zeiten.
    /// Je Adresse eine Antwort, in derselben Reihenfolge.
    fn verfuegbar_viele(
        &mut self,
        adressen: &[&str],
        art: &str,
        von: Datum,
        bis: Datum,
    ) -> Erg<Vec<Erg<Vec<(Spanne, Lage, String)>>>> {
        let genau = if art == "Room" { "Detailed" } else { "FreeBusy" };
        // Zone ohne Abstand, auch im Sommer: Die Antwort kommt in UTC, ohne es zu sagen.
        // Exchange verlangt trotzdem zwei verschiedene Umstelltage.
        let ab = |monat: u32| {
            format!(
                "<t:Bias>0</t:Bias><t:Time>02:00:00</t:Time><t:DayOrder>5</t:DayOrder><t:Month>{monat}</t:Month><t:DayOfWeek>Sunday</t:DayOfWeek>"
            )
        };
        let (winter, sommer) = (ab(10), ab(3));
        let zone = self.zone;
        let utc = |d| Zeit::neu(d, 0).als_utc(zone).trim_end_matches('Z').to_string();
        let wer: String = adressen
            .iter()
            .map(|a| {
                format!(
                    "<t:MailboxData><t:Email><t:Address>{}</t:Address></t:Email><t:AttendeeType>{art}</t:AttendeeType></t:MailboxData>",
                    sicher(a)
                )
            })
            .collect();
        let innen = format!(
            "<t:TimeZone><t:Bias>0</t:Bias><t:StandardTime>{winter}</t:StandardTime><t:DaylightTime>{sommer}</t:DaylightTime></t:TimeZone><m:MailboxDataArray>{wer}</m:MailboxDataArray><t:FreeBusyViewOptions><t:TimeWindow><t:StartTime>{}</t:StartTime><t:EndTime>{}</t:EndTime></t:TimeWindow><t:RequestedView>{genau}</t:RequestedView></t:FreeBusyViewOptions>",
            utc(von),
            utc(bis)
        );
        let k = self.fragen(Befehl::GetUserAvailability, "", &innen)?;
        let antworten = k.alle("FreeBusyResponse");
        // Lieber gar nichts als der falsche Raum.
        if antworten.len() != adressen.len() {
            return Err(Fehler::Antwort(t!("nichts über den Kalender").into()));
        }
        Ok(antworten.into_iter().map(|a| belegungen(a, zone)).collect())
    }

    /// Prüft, ob es wirklich in das verlangte Postfach geht.
    pub fn hinein(&mut self) -> Erg<()> {
        let innen = format!(
            "<m:FolderShape><t:BaseShape>IdOnly</t:BaseShape></m:FolderShape><m:FolderIds>{}</m:FolderIds>",
            self.stamm("inbox")
        );
        let k = self.fragen(Befehl::GetFolder, "", &innen)?;
        let a = k.alle("GetFolderResponseMessage");
        match pruefen(a.first().ok_or_else(|| Fehler::Antwort(t!("keine Ordner").into()))?) {
            Err(Fehler::Abgelehnt(..) | Fehler::Fehlt(_)) => Err(Fehler::Fehlt(
                t!("Die Anmeldung passt nicht zu deinem Postfach. Vielleicht hat Windows für den Mailserver eine andere gespeichert.")
                    .into(),
            )),
            r => r,
        }
    }

    fn ordner_in(&mut self, wer: Option<&str>) -> Erg<Vec<Ordner>> {
        let ids: String = BEKANNT.iter().map(|(n, _)| stamm_in(wer, n)).collect();
        let k = self.fragen(
            Befehl::GetFolder,
            "",
            &format!("<m:FolderShape><t:BaseShape>IdOnly</t:BaseShape></m:FolderShape><m:FolderIds>{ids}</m:FolderIds>"),
        )?;
        // Eine Antwort je Ordner, in der gefragten Reihenfolge. Fehlen darf jeder außer dem Eingang.
        let antworten = k.alle("GetFolderResponseMessage");
        pruefen(antworten.first().ok_or_else(|| Fehler::Antwort(t!("keine Ordner").into()))?)?;
        let arten: Vec<(String, Art)> = antworten
            .iter()
            .zip(BEKANNT)
            .filter_map(|(a, (_, art))| Some((a.alle("FolderId").first()?.attribut("Id").to_string(), art)))
            .collect();

        let form = felder(&[
            "folder:ParentFolderId",
            "folder:FolderClass",
            "folder:DisplayName",
            "folder:TotalCount",
            "folder:UnreadCount",
        ]);
        let mut flach = Vec::new();
        loop {
            let ab = flach.len();
            let k = self.fragen(
                Befehl::FindFolder,
                r#" Traversal="Deep""#,
                &format!(
                    r#"<m:FolderShape><t:BaseShape>IdOnly</t:BaseShape><t:AdditionalProperties>{form}</t:AdditionalProperties></m:FolderShape><m:IndexedPageFolderView MaxEntriesReturned="500" Offset="{ab}" BasePoint="Beginning"/><m:ParentFolderIds>{}</m:ParentFolderIds>"#,
                    stamm_in(wer, "msgfolderroot")
                ),
            )?;
            k.alle("FindFolderResponseMessage").into_iter().try_for_each(pruefen)?;
            let wurzel = k.alle("RootFolder");
            let w = wurzel.first().ok_or_else(|| Fehler::Antwort(t!("keine Ordner").into()))?;
            for f in w.kind("Folders").map_or(&[][..], |f| &f.kinder) {
                let id = f.weg(&["FolderId"]).map_or("", |i| i.attribut("Id")).to_string();
                let klasse = f.wert(&["FolderClass"]);
                let o = Ordner {
                    art: arten.iter().find(|(i, _)| *i == id).map_or(Art::Eigen, |(_, a)| *a),
                    name: f.wert(&["DisplayName"]).into(),
                    tiefe: 0,
                    gesamt: zahl(f, "TotalCount"),
                    ungelesen: zahl(f, "UnreadCount"),
                    id,
                };
                let eltern = f.weg(&["ParentFolderId"]).map(|i| i.attribut("Id").to_string());
                // Kalender, Kontakte und Aufgaben sind in Exchange auch Ordner.
                let mails = f.name == "Folder" && (klasse.is_empty() || klasse.starts_with("IPF.Note"));
                flach.push((mails, o, eltern));
            }
            if w.wahr_attribut("IncludesLastItemInRange") || flach.len() == ab {
                break;
            }
        }
        let mut flach: Vec<_> = flach.into_iter().filter(|(m, ..)| *m).map(|(_, o, e)| (o, e)).collect();
        // Einen festen Platz fürs Archiv kennt Exchange hier nicht, Outlook legt einen Ordner mit dem Namen an.
        if let Some((o, _)) =
            flach.iter_mut().find(|(o, _)| o.art == Art::Eigen && matches!(o.name.as_str(), "Archiv" | "Archive"))
        {
            o.art = Art::Archiv;
        }
        // Darin steht nur Technik, und wer hineinsieht, erschrickt.
        let technik: Vec<String> = flach
            .iter()
            .filter(|(o, _)| matches!(o.name.as_str(), "Synchronisierungsprobleme" | "Sync Issues"))
            .map(|(o, _)| o.id.clone())
            .collect();
        flach.retain(|(o, e)| !technik.contains(&o.id) && !e.as_ref().is_some_and(|e| technik.contains(e)));
        Ok(baum(flach))
    }

    fn nur_eingang(&mut self, adresse: &str) -> Erg<Vec<Ordner>> {
        let form = felder(&["folder:DisplayName", "folder:TotalCount", "folder:UnreadCount"]);
        let k = self.fragen(
            Befehl::GetFolder,
            "",
            &format!(
                "<m:FolderShape><t:BaseShape>IdOnly</t:BaseShape><t:AdditionalProperties>{form}</t:AdditionalProperties></m:FolderShape><m:FolderIds>{}</m:FolderIds>",
                stamm_in(Some(adresse), "inbox")
            ),
        )?;
        k.alle("GetFolderResponseMessage").into_iter().try_for_each(pruefen).map_err(|f| match f {
            Fehler::Abgelehnt(..) | Fehler::Fehlt(_) => {
                Fehler::Fehlt(t!("Dieses Postfach gibt es nicht, oder es ist nicht für dich freigegeben.").into())
            }
            f => f,
        })?;
        let alle = k.alle("Folder");
        let f = alle.first().ok_or_else(|| Fehler::Antwort(t!("keine Ordner").into()))?;
        Ok(vec![Ordner {
            id: f.weg(&["FolderId"]).map_or("", |i| i.attribut("Id")).into(),
            name: f.wert(&["DisplayName"]).into(),
            art: Art::Eingang,
            tiefe: 0,
            gesamt: zahl(f, "TotalCount"),
            ungelesen: zahl(f, "UnreadCount"),
        }])
    }

    /// Ein fester Ordner wie „inbox", im verlangten Postfach.
    fn stamm(&self, name: &str) -> String {
        stamm_in(self.postfach.as_deref(), name)
    }

    /// Mit der Anmeldung von Windows, in genau dieses Postfach.
    pub fn mit_windows(a: &Adresse, postfach: &str, zone: Zone) -> Erg<Self> {
        Self::mit_anmeldung(a, postfach, Anmeldung::Windows, zone)
    }

    pub fn mit_anmeldung(a: &Adresse, postfach: &str, wer: Anmeldung, zone: Zone) -> Erg<Self> {
        let w = WinHttp::neu(a, wer.clone())?;
        Ok(Self { lauschen: Some((a.clone(), wer)), postfach: Some(postfach.into()), ..Self::neu(Box::new(w), &a.pfad, zone) })
    }

    /// Wo dieser Server steht. Nichts, wenn die Leitung von jemand anderem kommt.
    pub(crate) fn wo(&self) -> Option<(Adresse, Zone)> {
        self.lauschen.as_ref().map(|(a, _)| (a.clone(), self.zone))
    }

    pub fn mit_verzeichnis(self, v: Verzeichnis) -> Self {
        Self { verzeichnis: Some(v), ..self }
    }

    /// Wo sich die App die Räume merkt.
    pub fn mit_raumliste(self, datei: Option<std::path::PathBuf>) -> Self {
        Self { raumliste: datei, ..self }
    }

    pub fn mit_geteilten(self, geteilt: Vec<Geteilt>) -> Self {
        Self { geteilt, ..self }
    }

    fn frage(was: Befehl, attribute: &str, innen: &str) -> String {
        Self::frage_mit("", was, attribute, innen)
    }

    fn frage_mit(kopf: &str, was: Befehl, attribute: &str, innen: &str) -> String {
        let n = was.name();
        format!(
            r#"<?xml version="1.0" encoding="utf-8"?><s:Envelope xmlns:s="http://schemas.xmlsoap.org/soap/envelope/" xmlns:t="http://schemas.microsoft.com/exchange/services/2006/types" xmlns:m="http://schemas.microsoft.com/exchange/services/2006/messages"><s:Header><t:RequestServerVersion Version="Exchange2013_SP1"/>{kopf}</s:Header><s:Body><m:{n}{attribute}>{innen}</m:{n}></s:Body></s:Envelope>"#
        )
    }

    /// Gibt den Inhalt von `Body` zurück.
    fn fragen(&mut self, was: Befehl, attribute: &str, innen: &str) -> Erg<Knoten> {
        self.fragen_mit("", was, attribute, innen)
    }

    fn fragen_mit(&mut self, kopf: &str, was: Befehl, attribute: &str, innen: &str) -> Erg<Knoten> {
        let text = Self::frage_mit(kopf, was, attribute, innen);
        let a =
            self.leitung.senden(&Frage { pfad: &self.pfad, inhalt: Some((TYP, &text)), kopf: &self.kopf, ..Frage::default() })?;
        let (version, k) = auspacken(a.status, &a.text)?;
        self.version = version.unwrap_or(std::mem::take(&mut self.version));
        Ok(k)
    }

    fn bestellen(&mut self, attribute: &str, ordner: &str, arten: &[&str]) -> Erg<String> {
        let arten: String = arten.iter().map(|a| format!("<t:EventType>{a}Event</t:EventType>")).collect();
        let innen = format!(
            "<m:StreamingSubscriptionRequest{attribute}>{ordner}<t:EventTypes>{arten}</t:EventTypes></m:StreamingSubscriptionRequest>"
        );
        let k = self.fragen(Befehl::Subscribe, "", &innen)?;
        k.alle("SubscribeResponseMessage").into_iter().try_for_each(pruefen)?;
        let id = k.alle("SubscriptionId").first().map(|i| i.wert(&[]).to_string());
        id.filter(|i| !i.is_empty()).ok_or_else(|| Fehler::Antwort(t!("keine Meldungen").into()))
    }
}

/// Alles, was sich an einer Mail oder einem Termin ändern kann.
const EREIGNISSE: [&str; 6] = ["NewMail", "Created", "Deleted", "Moved", "Modified", "Copied"];
/// In einem Postfach für viele liest und markiert ständig jemand. Das meldet der Server nicht jedem sofort.
const EREIGNISSE_GETEILT: usize = 4;
/// So viele Ordner eines geteilten Postfachs meldet der Server sofort. Die bekannten stehen vorne.
const ORDNER_GETEILT: usize = 300;

/// Die Ordner eines geteilten Postfachs. Nach neuem Verbinden können es andere sein.
pub type GeteilteOrdner = std::sync::Arc<std::sync::Mutex<Vec<String>>>;

/// Hört in einem geteilten Postfach zu.
struct Geteiltes {
    ews: Ews,
    adresse: String,
    ordner: Vec<String>,
}

impl Geteiltes {
    fn neu(ews: Ews, adresse: &str, ordner: Vec<String>) -> Self {
        // Liegt das Postfach auf einem anderen Server als das eigene, kommt die Frage so gleich dort an.
        let sauber = adresse.bytes().all(|b| b.is_ascii_graphic());
        let kopf = if sauber { format!("X-AnchorMailbox: {adresse}\r\nX-PreferServerAffinity: true\r\n") } else { String::new() };
        Self { ews: Ews { kopf, ..ews }, adresse: adresse.into(), ordner }
    }
}

impl Horcht for Geteiltes {
    fn horchen(&mut self, melden: &mut dyn FnMut(Meldung) -> bool) -> Erg<()> {
        // „Alle Ordner“ gibt es nur im eigenen Postfach, hier muss jeder einzeln dastehen.
        let arten = &EREIGNISSE[..EREIGNISSE_GETEILT];
        let mut bestellen = |ids: String| self.ews.bestellen("", &format!("<t:FolderIds>{ids}</t:FolderIds>"), arten);
        let alle = self.ordner.iter().take(ORDNER_GETEILT).map(|i| format!(r#"<t:FolderId Id="{}"/>"#, sicher(i))).collect();
        // Fehlt inzwischen einer, lehnt der Server alle ab. Der Posteingang ist das Wichtigste.
        let nummer = match bestellen(alle) {
            Err(Fehler::Abgelehnt(..)) => bestellen(stamm_in(Some(&self.adresse), "inbox")),
            r => r,
        }?;
        self.ews.zuhoeren(&[(nummer, Meldung::Mails)], melden)
    }
}

impl Horcht for Ews {
    fn horchen(&mut self, melden: &mut dyn FnMut(Meldung) -> bool) -> Erg<()> {
        // Zwei Bestellungen: So sagt schon die Nummer, ob es der Kalender war.
        let alles = self.bestellen(r#" SubscribeToAllFolders="true""#, "", &EREIGNISSE)?;
        let kalender = format!("<t:FolderIds>{}</t:FolderIds>", self.stamm("calendar"));
        let kalender = self.bestellen("", &kalender, &EREIGNISSE)?;
        self.zuhoeren(&[(alles, Meldung::Mails), (kalender, Meldung::Kalender)], melden)
    }
}

impl Ews {
    /// Höchstens eine halbe Stunde, danach macht der Server Schluss.
    fn zuhoeren(&mut self, bestellt: &[(String, Meldung)], melden: &mut dyn FnMut(Meldung) -> bool) -> Erg<()> {
        let nummern: String =
            bestellt.iter().map(|(i, _)| format!("<t:SubscriptionId>{}</t:SubscriptionId>", sicher(i))).collect();
        let text = Self::frage(
            Befehl::GetStreamingEvents,
            "",
            &format!("<m:SubscriptionIds>{nummern}</m:SubscriptionIds><m:ConnectionTimeout>29</m:ConnectionTimeout>"),
        );
        let (mut steht, mut erg) = (false, Ok(()));
        let frage = Frage { pfad: &self.pfad, inhalt: Some((TYP, &text)), kopf: &self.kopf, ..Frage::default() };
        self.leitung.strom(&frage, Schnitt::Umschlag, &mut |status, u| {
            let k = auspacken(status, u)
                .and_then(|(_, k)| k.alle("GetStreamingEventsResponseMessage").into_iter().try_for_each(pruefen).map(|()| k));
            let k = match k {
                Ok(k) => k,
                Err(f) => {
                    erg = Err(f);
                    return false;
                }
            };
            if !std::mem::replace(&mut steht, true) && !melden(Meldung::Steht) {
                return false;
            }
            // Das Lebenszeichen zwischendurch ist auch ein Ereignis, aber keine Änderung.
            let von = |id: &str| {
                k.alle("Notification").iter().any(|n| {
                    n.wert(&["SubscriptionId"]) == id
                        && n.kinder.iter().any(|e| e.name.ends_with("Event") && e.name != "StatusEvent")
                })
            };
            bestellt.iter().all(|(id, was)| !von(id) || melden(*was))
        })?;
        match erg {
            Ok(()) if !steht => Err(Fehler::Antwort(t!("keine Meldungen").into())),
            e => e,
        }
    }
}

/// Mehr eingebettete Bilder holt die App für eine Mail nicht, in Byte.
pub(crate) const BILDER: usize = 20 << 20;

/// Die Art eines Bilds, erkannt an seinen ersten Zeichen in Base64. Was der Absender dazu
/// schreibt, stimmt oft nicht. Etwas anderes als diese Bilder kommt nicht in die Seite.
pub(crate) fn bildart(daten: &str) -> Option<&'static str> {
    if daten.bytes().any(|b| !(b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'='))) {
        return None;
    }
    [("iVBORw", "png"), ("/9j/", "jpeg"), ("R0lGOD", "gif"), ("UklGR", "webp"), ("Qk", "bmp")]
        .into_iter()
        .find_map(|(anfang, art)| daten.starts_with(anfang).then_some(art))
}

const TYP: &str = "text/xml; charset=utf-8";

pub(crate) trait Horcht {
    /// Wartet auf Änderungen, bis der Server Schluss macht oder die Funktion `false` sagt.
    fn horchen(&mut self, melden: &mut dyn FnMut(Meldung) -> bool) -> Erg<()>;
}

/// Stand eine Leitung so lange, war mit ihr alles in Ordnung.
const LANG: std::time::Duration = std::time::Duration::from_secs(60);

/// Hört zu und fängt nach jeder Unterbrechung von vorn an, mit immer längeren Pausen. Nach einem Nein hört sie auf:
/// Wann es weitergeht, entscheidet, wer auch ein neues Passwort kennt. `eigen`: Es geht um das eigene Postfach.
pub(crate) fn wachen<S: Horcht>(
    eigen: bool,
    verbinden: impl Fn() -> Erg<S>,
    warten: impl Fn(u64),
    melden: &mut dyn FnMut(Meldung) -> bool,
) -> Ende {
    let (mut pause, mut lief) = (5, false);
    let geweckt = crate::ruhe::geweckt();
    loop {
        let beginn = std::time::Instant::now();
        let (mut stand, mut weiter) = (false, true);
        let r = verbinden().and_then(|mut e| {
            e.horchen(&mut |m| {
                if eigen && !stand {
                    crate::ruhe::meldet_jetzt(true, geweckt);
                }
                stand = true;
                weiter = geweckt == crate::ruhe::geweckt() && melden(m);
                weiter
            })
        });
        if eigen && stand {
            crate::ruhe::meldet_jetzt(false, geweckt);
        }
        lief |= stand;
        match r {
            // Nach dem Aufwachen hört längst eine neue zu.
            _ if !weiter || geweckt != crate::ruhe::geweckt() => return Ende::Zu,
            Err(Fehler::Anmeldung) => return Ende::Anmeldung { lief },
            Err(Fehler::Fehlt(_) | Fehler::Unsicher(_)) => return Ende::Nein,
            // Der Server macht regelmäßig Schluss, das ist kein Fehler. Gleich weiter, sonst käme eine Mail in der Pause später.
            Ok(()) if stand && beginn.elapsed() >= LANG => {
                pause = 5;
                warten(0);
            }
            _ => {
                pause = if stand { 5 } else { (pause * 2).min(300) };
                warten(pause);
            }
        }
    }
}

/// Nimmt den Umschlag ab: die Version des Servers und den Inhalt von `Body`.
fn auspacken(status: u32, text: &str) -> Erg<(Option<String>, Knoten)> {
    match status {
        200 | 500 => {}
        301..=399 | 404 => return Err(Fehler::Fehlt(t!("Unter dieser Adresse gibt es kein EWS.").into())),
        403 => return Err(Fehler::Fehlt(t!("EWS ist für dieses Konto gesperrt.").into())),
        // Exchange startet gerade neu oder bekommt Updates. Wie ohne Netz, dann springen die gesicherten Mails ein.
        502..=504 => return Err(Fehler::Netz(tf!("Exchange ist gerade nicht erreichbar ({status})."; status))),
        s => return Err(Fehler::Antwort(format!("Status {s}"))),
    }
    let mut k = match Knoten::lesen(text) {
        Err(_) if status == 500 => return Err(Fehler::Antwort("Status 500".into())),
        k => k?,
    };
    let version = k.weg(&["Envelope", "Header", "ServerVersionInfo"]).map(|v| {
        let z = |n| v.attribut(n);
        format!("{}.{}.{}.{}", z("MajorVersion"), z("MinorVersion"), z("MajorBuildNumber"), z("MinorBuildNumber"))
    });
    if let Some(f) = k.weg(&["Envelope", "Body", "Fault"]) {
        let code = f.wert(&["detail", "ResponseCode"]);
        ruhe_geben(code, f);
        return Err(gerade_nicht(code).unwrap_or_else(|| Fehler::Abgelehnt(code.into(), f.wert(&["faultstring"]).into())));
    }
    let umschlag = k.kinder.iter_mut().find(|k| k.name == "Envelope");
    umschlag
        .and_then(|u| u.kinder.iter_mut().find(|k| k.name == "Body"))
        .map(|b| (version, std::mem::take(b)))
        .ok_or_else(|| Fehler::Antwort(t!("kein EWS").into()))
}

impl Ews {
    /// `fremd`: Im Kalender von jemand anderem bleibt Privates privat. Exchange schickt es bei Leserecht trotzdem mit,
    /// verbergen muss es das Programm.
    fn termine_in(&mut self, wo: &str, fremd: bool, von: Datum, bis: Datum) -> Erg<Vec<Eintrag>> {
        if let Some(alle) = self.termine_stueck(wo, fremd, von, bis)? {
            return Ok(alle);
        }
        // Mehr als tausend, etwa im Kalender eines ganzen Teams. Dann in zwei Hälften.
        let mitte = von + (bis.0 - von.0) / 2;
        if mitte == von {
            // Lieber gar nichts zeigen als still etwas weglassen.
            return Err(Fehler::Antwort(t!("mehr als 1000 Termine auf einmal").into()));
        }
        let mut aus = self.termine_in(wo, fremd, von, mitte)?;
        // Was über die Mitte reicht, steht schon in der ersten.
        aus.extend(self.termine_in(wo, fremd, mitte, bis)?.into_iter().filter(|e| e.von.tag >= mitte));
        Ok(aus)
    }

    /// Nichts, wenn es zu viele für eine Antwort sind.
    fn termine_stueck(&mut self, wo: &str, fremd: bool, von: Datum, bis: Datum) -> Erg<Option<Vec<Eintrag>>> {
        let zone = self.zone;
        let form = felder(&[
            "item:Subject",
            "item:Sensitivity",
            "calendar:Start",
            "calendar:End",
            "calendar:Location",
            "calendar:IsAllDayEvent",
            "calendar:CalendarItemType",
            "calendar:MyResponseType",
            "calendar:IsCancelled",
            "item:ReminderIsSet",
            "item:ReminderMinutesBeforeStart",
        ]);
        let (a, b) = (Zeit::neu(von, 0).als_utc(zone), Zeit::neu(bis, 0).als_utc(zone));
        let k = self.fragen(
            Befehl::FindItem,
            r#" Traversal="Shallow""#,
            &format!(
                r#"<m:ItemShape><t:BaseShape>IdOnly</t:BaseShape><t:AdditionalProperties>{form}</t:AdditionalProperties></m:ItemShape><m:CalendarView MaxEntriesReturned="1000" StartDate="{a}" EndDate="{b}"/><m:ParentFolderIds>{}</m:ParentFolderIds>"#,
                wo
            ),
        )?;
        k.alle("FindItemResponseMessage").into_iter().try_for_each(pruefen)?;
        if k.alle("RootFolder").iter().any(|w| !w.wahr_attribut("IncludesLastItemInRange")) {
            return Ok(None);
        }
        let mut aus: Vec<_> = k
            .alle("CalendarItem")
            .into_iter()
            .filter_map(|t| {
                let ganztags = t.wahr("IsAllDayEvent");
                let zeit = |n| match ganztags {
                    true => ganzer_tag(t.wert(&[n]), zone).map(|d| Zeit::neu(d, 0)),
                    false => lokal(t.wert(&[n]), zone),
                };
                let privat = fremd && t.wert(&["Sensitivity"]) == "Private";
                let zeigen = |t: &str| if privat { String::new() } else { t.to_string() };
                Some(Eintrag {
                    // Ohne Kennung lässt er sich auch nicht öffnen.
                    id: zeigen(t.kind("ItemId")?.attribut("Id")),
                    titel: if privat { t!("Privater Termin").into() } else { t.wert(&["Subject"]).into() },
                    ort: zeigen(t.wert(&["Location"])),
                    von: zeit("Start")?,
                    bis: zeit("End")?,
                    ganztags,
                    serie: !matches!(t.wert(&["CalendarItemType"]), "" | "Single"),
                    offen: t.wert(&["MyResponseType"]) == "NoResponseReceived",
                    // An etwas Abgesagtes muss niemand denken.
                    erinnerung: (t.wahr("ReminderIsSet") && !t.wahr("IsCancelled"))
                        .then(|| zahl(t, "ReminderMinutesBeforeStart") as u32),
                })
            })
            .collect();
        aus.sort_by_key(|e| (e.von, e.bis));
        Ok(Some(aus))
    }
}

impl Ews {
    /// Genau eine Änderung an einem Ordner. Ohne Bestätigung gilt sie nicht.
    fn ordner_tun(&mut self, was: Befehl, attribute: &str, innen: &str) -> Erg<()> {
        let k = self.fragen(was, attribute, innen)?;
        let a = k.alle(&format!("{}ResponseMessage", was.name()));
        match pruefen(a.first().ok_or_else(|| Fehler::Antwort(t!("keine Bestätigung").into()))?) {
            Err(Fehler::Abgelehnt(c, t)) => Err(match c.as_str() {
                "ErrorFolderExists" if matches!(was, Befehl::MoveFolder) => {
                    Fehler::Fehlt(t!("Dort liegt schon ein Ordner mit diesem Namen. Benenne diesen erst um.").into())
                }
                "ErrorFolderExists" => Fehler::Fehlt(t!("Einen Ordner mit diesem Namen gibt es dort schon.").into()),
                "ErrorDeleteDistinguishedFolder" | "ErrorMoveDistinguishedFolder" => {
                    Fehler::Fehlt(t!("Diesen Ordner braucht das Postfach, er bleibt.").into())
                }
                _ => Fehler::Abgelehnt(c, t),
            }),
            r => r,
        }
    }
}

impl Ews {
    /// Alle Räume aus den Raumlisten von Exchange.
    fn raumlisten(&mut self) -> Erg<Vec<Raum>> {
        let k = self.fragen(Befehl::GetRoomLists, "", "")?;
        k.kinder.iter().try_for_each(pruefen)?;
        let listen: Vec<String> = k.alle("Address").iter().map(|a| a.wert(&["EmailAddress"]).to_string()).collect();
        if listen.is_empty() {
            return Err(Fehler::Fehlt(t!("Auf dem Server sind keine Raumlisten angelegt.").into()));
        }
        let mut aus: Vec<Raum> = Vec::new();
        for l in listen {
            let innen = format!("<m:RoomList><t:EmailAddress>{}</t:EmailAddress></m:RoomList>", sicher(&l));
            let k = self.fragen(Befehl::GetRooms, "", &innen)?;
            k.kinder.iter().try_for_each(pruefen)?;
            for r in k.alle("Id") {
                let adresse = r.wert(&["EmailAddress"]).to_string();
                // Ein Raum darf in mehreren Listen stehen.
                if !adresse.is_empty() && !aus.iter().any(|x| x.adresse == adresse) {
                    aus.push(Raum { id: adresse.clone(), name: r.wert(&["Name"]).into(), adresse, info: String::new() });
                }
            }
        }
        aus.sort_by_cached_key(|r| r.name.to_lowercase());
        Ok(aus)
    }
}

impl Server for Ews {
    fn version(&self) -> String {
        tf!("Exchange {}, Anmeldung: {}", self.version, self.leitung.verfahren())
    }

    fn rechner(&self) -> String {
        self.lauschen.as_ref().map_or(String::new(), |(a, _)| a.host.clone())
    }

    fn wache(&self) -> Option<Wache> {
        let ((a, mit), wer, zone) = (self.lauschen.clone()?, self.postfach.clone()?, self.zone);
        let warten = |s| std::thread::sleep(crate::ruhe::vor_neuem_versuch(s));
        Some(Box::new(move |melden| wachen(true, || Ews::mit_anmeldung(&a, &wer, mit.clone(), zone), warten, melden)))
    }

    fn wache_geteilt(&self, adresse: &str, ordner: GeteilteOrdner) -> Option<Wache> {
        let ((a, mit), wer, zone, adresse) = (self.lauschen.clone()?, self.postfach.clone()?, self.zone, adresse.to_string());
        let warten = |s| std::thread::sleep(crate::ruhe::vor_neuem_versuch(s));
        let verbinden = move || {
            // Erst muss die Leitung zum eigenen Postfach stehen. Stimmt das Passwort nicht mehr, probiert es so nur sie,
            // sonst gingen für jedes geteilte Postfach falsche Versuche hinaus und das Konto wäre gesperrt.
            let geweckt = crate::ruhe::geweckt();
            std::thread::sleep(std::time::Duration::from_secs(1));
            while !crate::ruhe::meldet() {
                if geweckt != crate::ruhe::geweckt() {
                    return Err(Fehler::Netz(String::new()));
                }
                std::thread::sleep(std::time::Duration::from_secs(1));
            }
            let e = Ews::mit_anmeldung(&a, &wer, mit.clone(), zone)?;
            let ordner = ordner.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let ordner = ordner.iter().map(|o| crate::mehrere::ohne(o).to_string()).collect();
            Ok(Geteiltes::neu(e, &adresse, ordner))
        };
        Some(Box::new(move |melden| wachen(false, verbinden, warten, melden)))
    }

    fn ordner(&mut self) -> Erg<Vec<Ordner>> {
        self.ordner_in(self.postfach.clone().as_deref())
    }

    fn geteilte(&mut self) -> Vec<Geteilt> {
        self.geteilt.clone()
    }

    fn ordner_von(&mut self, adresse: &str) -> Erg<Vec<Ordner>> {
        self.fremde = true;
        match self.ordner_in(Some(adresse)) {
            // Manchmal ist nur der Posteingang freigegeben.
            Err(Fehler::Fehlt(_) | Fehler::Abgelehnt(..)) => self.nur_eingang(adresse),
            r => r,
        }
    }

    fn ordner_anlegen(&mut self, eltern: Option<&str>, postfach: Option<&str>, name: &str) -> Erg<()> {
        let wo = eltern.map_or_else(|| stamm_in(postfach, "msgfolderroot"), |id| format!(r#"<t:FolderId Id="{}"/>"#, sicher(id)));
        let innen = format!(
            "<m:ParentFolderId>{wo}</m:ParentFolderId><m:Folders><t:Folder><t:DisplayName>{}</t:DisplayName></t:Folder></m:Folders>",
            sicher(name)
        );
        self.ordner_tun(Befehl::CreateFolder, "", &innen)
    }

    fn ordner_umbenennen(&mut self, id: &str, name: &str) -> Erg<()> {
        // Auch hier will Exchange den Stand sehen.
        let frage = format!(
            r#"<m:FolderShape><t:BaseShape>IdOnly</t:BaseShape></m:FolderShape><m:FolderIds><t:FolderId Id="{}"/></m:FolderIds>"#,
            sicher(id)
        );
        let k = self.fragen(Befehl::GetFolder, "", &frage)?;
        k.alle("GetFolderResponseMessage").into_iter().try_for_each(pruefen)?;
        let stand = k.alle("FolderId").first().map_or("", |i| i.attribut("ChangeKey")).to_string();
        let innen = format!(
            r#"<m:FolderChanges><t:FolderChange><t:FolderId Id="{}" ChangeKey="{}"/><t:Updates><t:SetFolderField><t:FieldURI FieldURI="folder:DisplayName"/><t:Folder><t:DisplayName>{}</t:DisplayName></t:Folder></t:SetFolderField></t:Updates></t:FolderChange></m:FolderChanges>"#,
            sicher(id),
            sicher(&stand),
            sicher(name)
        );
        self.ordner_tun(Befehl::UpdateFolder, "", &innen)
    }

    fn ordner_verschieben(&mut self, id: &str, ziel: &str) -> Erg<()> {
        let innen = format!(
            r#"<m:ToFolderId><t:FolderId Id="{}"/></m:ToFolderId><m:FolderIds><t:FolderId Id="{}"/></m:FolderIds>"#,
            sicher(ziel),
            sicher(id)
        );
        self.ordner_tun(Befehl::MoveFolder, "", &innen)
    }

    /// Wie bei den Mails: Die IT kann ihn noch eine Weile zurückholen.
    fn ordner_loeschen(&mut self, id: &str) -> Erg<()> {
        let innen = format!(r#"<m:FolderIds><t:FolderId Id="{}"/></m:FolderIds>"#, sicher(id));
        self.ordner_tun(Befehl::DeleteFolder, r#" DeleteType="SoftDelete""#, &innen)
    }

    fn alle_gelesen(&mut self, id: &str) -> Erg<()> {
        // Ohne Lesebestätigungen: Gelesen hat sie ja niemand.
        let innen = format!(
            r#"<m:ReadFlag>true</m:ReadFlag><m:SuppressReadReceipts>true</m:SuppressReadReceipts><m:FolderIds><t:FolderId Id="{}"/></m:FolderIds>"#,
            sicher(id)
        );
        self.ordner_tun(Befehl::MarkAllItemsAsRead, "", &innen)
    }

    fn ordner_leeren(&mut self, id: &str) -> Erg<()> {
        let innen = format!(r#"<m:FolderIds><t:FolderId Id="{}"/></m:FolderIds>"#, sicher(id));
        self.ordner_tun(Befehl::EmptyFolder, r#" DeleteType="SoftDelete" DeleteSubFolders="true""#, &innen)
    }

    fn kategorien(&mut self) -> Erg<Vec<(String, i32)>> {
        let Some(xml) = self.kategorien_xml()? else { return Ok(vec![]) };
        let liste = Knoten::lesen(xml.trim_start_matches('\u{FEFF}'))?;
        let eine = |k: &&Knoten| (k.attribut("name").to_string(), k.attribut("color").trim().parse().unwrap_or(-1));
        Ok(liste.alle("category").iter().map(eine).filter(|(n, _)| !n.is_empty()).collect())
    }

    /// Alles andere in der Liste bleibt Zeichen für Zeichen stehen, sie gehört Outlook.
    fn kategorie_neu(&mut self, name: &str, farbe: i32) -> Erg<()> {
        let da = self.kategorien_xml()?;
        let (befehl, bestaetigt) = match da {
            Some(_) => (Befehl::UpdateUserConfiguration, "UpdateUserConfigurationResponseMessage"),
            // Wer nie Outlook benutzt hat, bekommt die Liste hier.
            None => (Befehl::CreateUserConfiguration, "CreateUserConfigurationResponseMessage"),
        };
        let xml = da.unwrap_or_else(|| LEERE_KATEGORIEN.into());
        let da = Knoten::lesen(xml.trim_start_matches('\u{FEFF}'))?;
        if da.alle("category").iter().any(|k| k.attribut("name").to_lowercase() == name.to_lowercase()) {
            return Err(Fehler::Fehlt(t!("Die Kategorie gibt es schon.").into()));
        }
        let (vorn, hinten) =
            xml.rsplit_once("</categories>").ok_or_else(|| Fehler::Antwort(t!("Kategorien nicht lesbar").into()))?;
        let nie: String = ["Notes", "Journal", "Contacts", "Tasks", "Calendar", "Mail", ""]
            .iter()
            .map(|w| format!(r#" lastTimeUsed{w}="1601-01-01T00:00:00.000""#))
            .collect();
        let neu = format!(
            r#"{vorn}<category name="{}" color="{farbe}" keyboardShortcut="0" usageCount="0"{nie} lastSessionUsed="0" guid="{}"/></categories>{hinten}"#,
            sicher(name),
            kennung()
        );
        let innen = format!(
            r#"<m:UserConfiguration><t:UserConfigurationName Name="CategoryList">{}</t:UserConfigurationName><t:XmlData>{}</t:XmlData></m:UserConfiguration>"#,
            stamm_in(self.postfach.as_deref(), "calendar"),
            BASE64_STANDARD.encode(neu)
        );
        let k = self.fragen(befehl, "", &innen)?;
        let alle = k.alle(bestaetigt);
        pruefen(alle.first().ok_or_else(|| Fehler::Antwort(t!("nichts zur Kategorie").into()))?)
    }

    fn mails(&mut self, ordner: &str, ab: usize, anzahl: usize) -> Erg<Stueck> {
        self.mails_sortiert(ordner, Reihe::default(), ab, anzahl)
    }

    fn mails_sortiert(&mut self, ordner: &str, wie: Reihe, ab: usize, anzahl: usize) -> Erg<Stueck> {
        let (nach, filter) = wie;
        let gleich = |was: &str, wert: &str| {
            format!(
                r#"<m:Restriction><t:IsEqualTo>{was}<t:FieldURIOrConstant><t:Constant Value="{wert}"/></t:FieldURIOrConstant></t:IsEqualTo></m:Restriction>"#
            )
        };
        let nur = match filter {
            Filter::Alle => String::new(),
            Filter::Ungelesen => gleich(r#"<t:FieldURI FieldURI="message:IsRead"/>"#, "false"),
            // PidTagFlagStatus, 2 heißt offen. Nach `item:Flag` lässt sich nicht suchen.
            Filter::Fahne => gleich(r#"<t:ExtendedFieldURI PropertyTag="0x1090" PropertyType="Integer"/>"#, "2"),
        };
        let feld = |auf: bool, name: &str| {
            let r = if auf { "Ascending" } else { "Descending" };
            format!(r#"<t:FieldOrder Order="{r}"><t:FieldURI FieldURI="{name}"/></t:FieldOrder>"#)
        };
        let reihe = match nach {
            Sortierung::Neueste => NEUESTE.to_string(),
            Sortierung::Aelteste => format!("<m:SortOrder>{}</m:SortOrder>", feld(true, "item:DateTimeReceived")),
            Sortierung::Absender | Sortierung::Betreff => {
                let was = if nach == Sortierung::Absender { "message:From" } else { "item:Subject" };
                format!("<m:SortOrder>{}{}</m:SortOrder>", feld(true, was), feld(false, "item:DateTimeReceived"))
            }
        };
        let k = self.fragen(
            Befehl::FindItem,
            r#" Traversal="Shallow""#,
            &format!(
                r#"{}<m:IndexedPageItemView MaxEntriesReturned="{anzahl}" Offset="{ab}" BasePoint="Beginning"/>{nur}{reihe}<m:ParentFolderIds><t:FolderId Id="{}"/></m:ParentFolderIds>"#,
                kopfform(),
                sicher(ordner)
            ),
        )?;
        k.alle("FindItemResponseMessage").into_iter().try_for_each(pruefen)?;
        let mails = koepfe(&k, self.zone);
        // Der Server darf weniger schicken als gefragt, obwohl noch etwas kommt. Nur wenn er nichts dazu sagt, zählt die Anzahl.
        let ende = match k.alle("RootFolder").first().map_or("", |w| w.attribut("IncludesLastItemInRange")) {
            "" => mails.len() < anzahl,
            letzte => letzte == "true",
        };
        Ok(Stueck { mails, ende })
    }

    fn suchen(&mut self, text: &str, ordner: &[String], je: usize) -> Erg<Treffer> {
        let frage = suchfrage(text, heute(self.zone));
        if frage.is_empty() || ordner.is_empty() {
            return Ok(Treffer::default());
        }
        let ids: String = ordner.iter().map(|o| format!(r#"<t:FolderId Id="{}"/>"#, sicher(o))).collect();
        // Sonst läse ein deutscher Server 12/1 als 12. Januar.
        let k = self.fragen_mit(
            "<t:MailboxCulture>en-US</t:MailboxCulture>",
            Befehl::FindItem,
            r#" Traversal="Shallow""#,
            &format!(
                r#"{}<m:IndexedPageItemView MaxEntriesReturned="{je}" Offset="0" BasePoint="Beginning"/>{NEUESTE}<m:ParentFolderIds>{ids}</m:ParentFolderIds><m:QueryString>{}</m:QueryString>"#,
                kopfform(),
                sicher(&frage)
            ),
        )?;
        // Eine Antwort je Ordner, in der gefragten Reihenfolge.
        let antworten = k.alle("FindItemResponseMessage");
        if antworten.len() != ordner.len() {
            return Err(Fehler::Antwort(t!("nicht zu jedem Ordner etwas").into()));
        }
        let mut aus = Treffer::default();
        let mut fehler = vec![];
        for (o, a) in ordner.iter().zip(&antworten) {
            if let Err(f) = pruefen(a) {
                fehler.push(f);
                continue;
            }
            aus.mehr |= a.alle("RootFolder").iter().any(|w| w.attribut("IncludesLastItemInRange") == "false");
            aus.mails.extend(koepfe(a, self.zone).into_iter().map(|m| (o.clone(), m)));
        }
        // Geht es nirgends, liegt es nicht am Ordner.
        match fehler.pop() {
            Some(f) if fehler.len() + 1 == ordner.len() => Err(f),
            Some(_) => Ok(Treffer { fehlen: fehler.len() + 1, ..aus }),
            None => Ok(aus),
        }
    }

    fn mail(&mut self, id: &str) -> Erg<Brief> {
        let form = felder(&[
            "message:From",
            "message:ToRecipients",
            "message:CcRecipients",
            "message:BccRecipients",
            "message:ReplyTo",
            "item:Body",
            "item:Attachments",
            "item:InternetMessageHeaders",
            "message:IsReadReceiptRequested",
        ]) + schreiben::SPAETER;
        let k = self.fragen(
            Befehl::GetItem,
            "",
            &format!(
                r#"<m:ItemShape><t:BaseShape>IdOnly</t:BaseShape><t:BodyType>Best</t:BodyType><t:AdditionalProperties>{form}</t:AdditionalProperties></m:ItemShape><m:ItemIds><t:ItemId Id="{}"/></m:ItemIds>"#,
                sicher(id)
            ),
        )?;
        k.alle("GetItemResponseMessage").into_iter().try_for_each(pruefen)?;
        let liste = k.alle("Items");
        let m = liste.first().and_then(|i| i.kinder.first()).ok_or_else(|| Fehler::Antwort(t!("keine Mail").into()))?;
        let leute = |feld: &str| -> Vec<Wer> {
            let alle = m.kind(feld).map_or(vec![], |r| r.alle("Mailbox"));
            alle.into_iter().map(|b| Wer { name: b.wert(&["Name"]).into(), adresse: b.wert(&["EmailAddress"]).into() }).collect()
        };
        let (an, cc, bcc) = (leute("ToRecipients"), leute("CcRecipients"), leute("BccRecipients"));
        let einladung = matches!(m.name.as_str(), "MeetingRequest" | "MeetingCancellation").then(|| self.einladung(id)).flatten();
        let mut text = m.wert(&["Body"]).to_string();
        let html = m.kind("Body").is_some_and(|b| b.attribut("BodyType") == "HTML");
        // Bilder mitten im Text hängen als Anhang an der Mail und kommen erst auf Nachfrage.
        let cids: Vec<String> = if html { html::cids(&text) } else { vec![] };
        let cid = |a: &Knoten| a.wert(&["ContentId"]).trim_matches(['<', '>', ' ']).to_string();
        let im_text = |a: &Knoten| cids.contains(&cid(a));
        // Was der Text nicht zeigt, steht als Anhang da, auch wenn es „inline“ heißt: Apple schickt so auch PDFs.
        let mut platz = BILDER;
        let dabei = m.kind("Attachments").map_or(&[][..], |a| &a.kinder);
        let im_bild: Vec<bool> = dabei
            .iter()
            .map(|a| {
                let passt = a.name == "FileAttachment" && im_text(a) && zahl(a, "Size") <= platz;
                platz -= if passt { zahl(a, "Size") } else { 0 };
                passt
            })
            .collect();
        let adresse = m.wert(&["From", "Mailbox", "EmailAddress"]).to_string();
        let koepfe = m.alle("InternetMessageHeader");
        let kopf = |name: &str, passt: &dyn Fn(&str) -> bool| {
            koepfe.iter().any(|h| h.attribut("HeaderName").eq_ignore_ascii_case(name) && passt(&h.text))
        };
        let gefaelscht = kopf("Authentication-Results", &schutz::gefaelscht);
        // Schreibt Exchange nur, wenn sich der Absender angemeldet hat. Aus Mails von draußen nimmt es die Zeile heraus.
        let innen = !gefaelscht && kopf("X-MS-Exchange-Organization-AuthAs", &|t| t.trim().eq_ignore_ascii_case("Internal"));
        let mut zu_sehen: Vec<String> = vec![];
        let ids: String = dabei
            .iter()
            .zip(&im_bild)
            .filter(|(_, im)| **im)
            .filter_map(|(a, _)| Some(format!(r#"<t:AttachmentId Id="{}"/>"#, sicher(a.kind("AttachmentId")?.attribut("Id")))))
            .collect();
        if !ids.is_empty() {
            // Fehlt ein Bild, ist die Mail trotzdem zu lesen.
            if let Ok(k) = self.fragen(Befehl::GetAttachment, "", &format!("<m:AttachmentIds>{ids}</m:AttachmentIds>")) {
                let bilder: Vec<(String, String)> = k
                    .alle("FileAttachment")
                    .into_iter()
                    .filter_map(|a| {
                        let daten: String = a.wert(&["Content"]).split_ascii_whitespace().collect();
                        let art = bildart(&daten)?;
                        Some((cid(a), format!("data:image/{art};base64,{daten}")))
                    })
                    .filter(|(cid, _)| !cid.is_empty())
                    .collect();
                (text, zu_sehen) = html::bilder_einsetzen(&text, &bilder, 2 * BILDER as usize);
            }
        }
        let anhaenge = dabei
            .iter()
            .zip(im_bild)
            .filter(|(a, im)| !im || !zu_sehen.contains(&cid(a)))
            .map(|(a, _)| Anhang {
                id: a.kind("AttachmentId").map_or("", |i| i.attribut("Id")).into(),
                // Eine angehängte Mail hat nur ihren Betreff als Namen.
                name: format!("{}{}", a.wert(&["Name"]), if a.name == "ItemAttachment" { ".eml" } else { "" }),
                byte: a.wert(&["Size"]).trim().parse().unwrap_or(0),
            })
            .collect();
        let inhalt = if html { Inhalt::Html(text) } else { Inhalt::Text(text) };
        let quittung = m.wert(&["IsReadReceiptRequested"]) == "true";
        let spaeter = crate::zeit::aus_utc(m.wert(&["ExtendedProperty", "Value"]), self.zone);
        Ok(Brief {
            adresse,
            an,
            cc,
            bcc,
            inhalt,
            anhaenge,
            gefaelscht,
            innen,
            quittung,
            spaeter,
            antwort_an: leute("ReplyTo"),
            einladung,
        })
    }

    fn mail_datei(&mut self, id: &str) -> Erg<Vec<u8>> {
        self.mail_ganz(id)
    }

    fn anhang(&mut self, id: &str) -> Erg<Vec<u8>> {
        self.anhang_holen(id)
    }

    fn aendern(&mut self, id: &str, tat: Tat, ziel: &str) -> Erg<Option<String>> {
        self.mail_aendern(id, tat, ziel)
    }

    fn aendern_viele(&mut self, ids: &[String], tat: Tat, ziel: &str) -> Vec<Erg<Option<String>>> {
        match self.mails_aendern(ids, tat, ziel) {
            Ok(a) => a,
            Err(f) => vec![Err(f); ids.len()],
        }
    }

    fn senden(&mut self, mail: &Ausgang) -> Erg<()> {
        self.mail_hinaus(mail, true)
    }

    fn entwurf(&mut self, mail: &Ausgang) -> Erg<()> {
        self.mail_hinaus(mail, false)
    }

    fn regeln(&mut self) -> Erg<crate::Regeln> {
        self.regeln_holen()
    }

    fn regel_neu(&mut self, von: &str, ordner: &str) -> Erg<()> {
        self.regel_dazu(von, ordner)
    }

    fn regel_weg(&mut self, id: &str) -> Erg<()> {
        self.regel_loeschen(id)
    }

    fn abwesend(&mut self) -> Erg<crate::Abwesend> {
        self.abwesenheit()
    }

    fn abwesend_setzen(&mut self, a: &crate::Abwesend) -> Erg<()> {
        self.abwesenheit_setzen(a)
    }

    fn termine(&mut self, von: Datum, bis: Datum) -> Erg<Vec<Eintrag>> {
        let wo = self.stamm("calendar");
        self.termine_in(&wo, false, von, bis)
    }

    fn termine_von(&mut self, adresse: &str, von: Datum, bis: Datum) -> Erg<Vec<Eintrag>> {
        match self.termine_in(&stamm_in(Some(adresse), "calendar"), true, von, bis) {
            // Nicht freigegeben. Wann jemand beschäftigt ist, sagt Exchange meist trotzdem.
            Err(Fehler::Fehlt(_) | Fehler::Abgelehnt(..)) => Ok(crate::anzeige::nur_zeiten(self.zeiten(adresse, von, bis)?)),
            r => r,
        }
    }
    fn termin(&mut self, id: &str) -> Erg<crate::termin::Details> {
        self.termin_holen(id)
    }

    fn termin_tun(&mut self, was: &crate::termin::Tun) -> Erg<()> {
        self.termin_aendern(was)
    }

    fn aufgaben(&mut self) -> Erg<Vec<crate::Aufgabe>> {
        self.aufgaben_holen()
    }

    fn aufgabe_tun(&mut self, tat: &crate::AufgabeTat) -> Erg<()> {
        self.aufgabe_aendern(tat)
    }

    fn kontakte(&mut self) -> Erg<Vec<crate::Kontakt>> {
        self.kontakte_holen()
    }

    fn kontakt_tun(&mut self, tat: &crate::KontaktTat) -> Erg<()> {
        self.kontakt_aendern(tat)
    }

    fn personen(&mut self, text: &str) -> Erg<Vec<Person>> {
        // Bei mehreren Domänen kennt nur Exchange alle Leute, das eigene Verzeichnis bloß die der eigenen.
        if let Some(v) = self.verzeichnis.as_ref().filter(|v| !v.mehrere()) {
            return v.personen(text);
        }
        let innen = format!("<m:UnresolvedEntry>{}</m:UnresolvedEntry>", sicher(text));
        let k = self.fragen(Befehl::ResolveNames, r#" ReturnFullContactData="true" SearchScope="ActiveDirectory""#, &innen)?;
        for a in k.alle("ResolveNamesResponseMessage") {
            if a.wert(&["ResponseCode"]) == "ErrorNameResolutionNoResults" {
                return Ok(vec![]);
            }
            pruefen(a)?;
        }
        let person = |r: &Knoten| Person {
            name: r.wert(&["Mailbox", "Name"]).into(),
            adresse: r.wert(&["Mailbox", "EmailAddress"]).into(),
            abteilung: r.wert(&["Contact", "Department"]).into(),
            telefon: String::new(),
        };
        Ok(k.alle("Resolution").into_iter().map(person).collect())
    }

    fn kollege(&mut self, adresse: &str) -> bool {
        let adresse = adresse.trim().to_lowercase();
        let Some((_, domaene)) = adresse.rsplit_once('@') else { return false };
        // Einer reicht, dann gehört die ganze Domäne zur Firma. Eine Fehlanzeige kann auch ein Verteiler sein.
        let bisher = self.kollegen.get(domaene).copied().unwrap_or(Err(0));
        if !matches!(bisher, Err(n) if n < 3) {
            return bisher.is_ok();
        }
        let innen = format!("<m:UnresolvedEntry>smtp:{}</m:UnresolvedEntry>", sicher(&adresse));
        // Sucht nur im Verzeichnis der Firma. Fremde stehen dort höchstens als Kontakt, nicht mit einem Postfach.
        let Ok(k) = self.fragen(Befehl::ResolveNames, r#" ReturnFullContactData="false" SearchScope="ActiveDirectory""#, &innen)
        else {
            return false;
        };
        let ja = k
            .alle("Mailbox")
            .iter()
            .any(|m| m.wert(&["MailboxType"]) == "Mailbox" && m.wert(&["EmailAddress"]).eq_ignore_ascii_case(&adresse));
        let stand = if ja { Ok(()) } else { bisher.map_err(|n| n + 1) };
        self.kollegen.insert(domaene.into(), stand);
        ja
    }

    fn raeume(&mut self) -> Erg<Vec<Raum>> {
        let Some(v) = self.verzeichnis.take() else { return self.raumlisten() };
        let mehrere = v.mehrere();
        let datei = self.raumliste.clone();
        let mut fragen = || {
            let mut r = v.raeume()?;
            // Die Räume der anderen Domänen kennt nur Exchange. Ohne Raumlisten bleiben die eigenen.
            if mehrere {
                for x in self.raumlisten().unwrap_or_default() {
                    if !r.iter().any(|a| a.adresse.eq_ignore_ascii_case(&x.adresse)) {
                        r.push(x);
                    }
                }
                r.sort_by_cached_key(|r| r.name.to_lowercase());
            }
            Ok(r)
        };
        let firma = format!("{}{}", v.firma(), if mehrere { " und andere" } else { "" });
        let r = match datei {
            Some(datei) => crate::lager::raeume_gemerkt(&datei, &firma, fragen),
            None => fragen(),
        };
        self.verzeichnis = Some(v);
        let r = r?;
        if r.is_empty() { self.raumlisten() } else { Ok(r) }
    }

    fn belegt(&mut self, raum: &Raum, von: Datum, bis: Datum) -> Erg<Vec<(Spanne, String)>> {
        self.belegt_viele(std::slice::from_ref(raum), von, bis).remove(0)
    }

    fn raeume_je_frage(&self) -> usize {
        // Hundert nimmt Exchange höchstens.
        50
    }

    fn belegt_viele(&mut self, raeume: &[Raum], von: Datum, bis: Datum) -> Vec<Erg<Vec<(Spanne, String)>>> {
        let adressen: Vec<&str> = raeume.iter().map(|r| r.adresse.as_str()).collect();
        match self.verfuegbar_viele(&adressen, "Room", von, bis) {
            Ok(alle) => alle
                .into_iter()
                .map(|z| z.map(|z| z.into_iter().filter(|(_, l, _)| *l > Lage::Anderswo).map(|(s, _, t)| (s, t)).collect()))
                .collect(),
            Err(f) => vec![Err(f); raeume.len()],
        }
    }

    fn zeiten(&mut self, adresse: &str, von: Datum, bis: Datum) -> Erg<Vec<Zeitraum>> {
        self.zeiten_viele(&[adresse], von, bis).remove(0)
    }

    fn zeiten_viele(&mut self, adressen: &[&str], von: Datum, bis: Datum) -> Vec<Erg<Vec<Zeitraum>>> {
        let p = |z: Zeit| (z.tag, z.minute);
        let alle = match self.verfuegbar_viele(adressen, "Required", von, bis) {
            Ok(alle) => alle,
            Err(f) => return vec![Err(f); adressen.len()],
        };
        let raum = |((a, b), lage, _): (Spanne, Lage, String)| Zeitraum { von: p(a), bis: p(b), lage };
        alle.into_iter().map(|z| Ok(z?.into_iter().map(raum).collect())).collect()
    }
}

impl Knoten {
    fn wahr_attribut(&self, name: &str) -> bool {
        matches!(self.attribut(name), "true" | "1")
    }
}

/// Für das Prüfprogramm: ein Raum, den man von Hand nennt.
pub fn raum_von_hand(adresse: &str) -> Raum {
    Raum { id: adresse.into(), name: adresse.into(), adresse: adresse.into(), info: String::new() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{netz::probe::Band, zeit::berlin};

    fn huelle(innen: &str) -> String {
        format!(
            r#"<?xml version="1.0"?><s:Envelope xmlns:s="s"><s:Header><h:ServerVersionInfo xmlns:h="h" MajorVersion="15" MinorVersion="2" MajorBuildNumber="1000" MinorBuildNumber="1"/></s:Header><s:Body xmlns:m="m" xmlns:t="t">{innen}</s:Body></s:Envelope>"#
        )
    }

    pub(super) fn ews(antworten: &[&str]) -> (Ews, crate::netz::probe::Gefragt) {
        let a: Vec<_> = antworten.iter().map(|a| huelle(a)).collect();
        let (b, g) = Band::neu(&a.iter().map(|a| (200, a.as_str())).collect::<Vec<_>>());
        (Ews::neu(b, "", berlin), g)
    }

    fn z(t: u32, h: u16, m: u16) -> Zeit {
        Zeit::neu(Datum::neu(2026, 12, t).unwrap(), h * 60 + m)
    }

    #[test]
    fn viele_raeume_mit_einer_frage() {
        let ok = r#"<FreeBusyResponse><ResponseMessage ResponseClass="Success"/><FreeBusyView><FreeBusyViewType>FreeBusy</FreeBusyViewType><CalendarEventArray><CalendarEvent><StartTime>2026-12-23T13:45:00</StartTime><EndTime>2026-12-23T15:15:00</EndTime><BusyType>Busy</BusyType></CalendarEvent></CalendarEventArray></FreeBusyView></FreeBusyResponse>"#;
        let nein = r#"<FreeBusyResponse><ResponseMessage ResponseClass="Error"><ResponseCode>ErrorNoFreeBusyAccess</ResponseCode></ResponseMessage></FreeBusyResponse>"#;
        let h = |i: String| {
            format!(
                "<GetUserAvailabilityResponse><FreeBusyResponseArray>{i}</FreeBusyResponseArray></GetUserAvailabilityResponse>"
            )
        };
        let (mut e, g) = ews(&[&h(format!("{nein}{ok}")), &h(ok.into())]);
        let r = [raum_von_hand("elbe@firma.example"), raum_von_hand("alster@firma.example")];
        let (von, bis) = (z(21, 0, 0).tag, z(28, 0, 0).tag);
        let da = e.belegt_viele(&r, von, bis);
        assert_eq!(g.borrow().len(), 1);
        // Einer ohne Auskunft hält den anderen nicht auf und gilt nie als frei.
        assert!(matches!(da[0], Err(Fehler::Fehlt(_) | Fehler::Abgelehnt(..))), "{da:?}");
        assert_eq!(da[1], Ok(vec![((z(23, 14, 45), z(23, 16, 15)), String::new())]));
        // Fehlt eine Antwort, weiß niemand, zu welchem Raum die andere gehört.
        assert!(e.belegt_viele(&r, von, bis).iter().all(|r| matches!(r, Err(Fehler::Antwort(_)))));
    }

    #[test]
    fn sehr_viele_termine_in_stuecken() {
        let seite = |letzte: bool, i: &str| {
            format!(
                r#"<m:FindItemResponse><m:FindItemResponseMessage ResponseClass="Success"><m:RootFolder IncludesLastItemInRange="{letzte}"><t:Items>{i}</t:Items></m:RootFolder></m:FindItemResponseMessage></m:FindItemResponse>"#
            )
        };
        let t = |id: &str, von: u32, bis: u32| {
            format!(
                r#"<t:CalendarItem><t:ItemId Id="{id}"/><t:Subject>{id}</t:Subject><t:Start>2026-12-{von:02}T09:00:00Z</t:Start><t:End>2026-12-{bis:02}T10:00:00Z</t:End></t:CalendarItem>"#
            )
        };
        let d = |t| Datum::neu(2026, 12, t).unwrap();
        let (viel, lang) = (seite(false, ""), t("lang", 4, 6));
        let (vorn, hinten) = (seite(true, &(t("a", 2, 2) + &lang)), seite(true, &(lang + &t("b", 8, 8))));
        let (mut e, g) = ews(&[&viel, &vorn, &hinten]);
        let da = e.termine(d(1), d(11)).unwrap();
        assert_eq!(da.iter().map(|e| e.titel.as_str()).collect::<Vec<_>>(), ["a", "lang", "b"]);
        assert_eq!(g.borrow().len(), 3);
        // An einem einzigen Tag geht es nicht weiter auseinander.
        let (mut e, _) = ews(&[&viel]);
        assert!(matches!(e.termine(d(1), d(2)), Err(Fehler::Antwort(_))));
    }

    #[test]
    fn ordner_ohne_kalender() {
        let g = |id: &str| {
            format!(
                r#"<m:GetFolderResponseMessage ResponseClass="Success"><m:Folders><t:Folder><t:FolderId Id="{id}"/></t:Folder></m:Folders></m:GetFolderResponseMessage>"#
            )
        };
        let weg = r#"<m:GetFolderResponseMessage ResponseClass="Error"><m:ResponseCode>ErrorFolderNotFound</m:ResponseCode><m:Folders/></m:GetFolderResponseMessage>"#;
        let f = |art: &str, id: &str, e: &str, n: &str, k: &str| {
            format!(
                r#"<t:{art}><t:FolderId Id="{id}"/><t:ParentFolderId Id="{e}"/><t:FolderClass>{k}</t:FolderClass><t:DisplayName>{n}</t:DisplayName><t:TotalCount>7</t:TotalCount><t:UnreadCount>2</t:UnreadCount></t:{art}>"#
            )
        };
        let seite = |letzte: bool, i: &str| {
            format!(
                r#"<m:FindFolderResponse><m:FindFolderResponseMessage ResponseClass="Success"><m:RootFolder IncludesLastItemInRange="{letzte}"><t:Folders>{i}</t:Folders></m:RootFolder></m:FindFolderResponseMessage></m:FindFolderResponse>"#
            )
        };
        let (mut e, gefragt) = ews(&[
            &[g("A"), weg.into(), g("C"), g("D"), g("E")].concat(),
            &seite(
                false,
                &[
                    f("CalendarFolder", "K", "W", "Kalender", "IPF.Appointment"),
                    f("Folder", "U", "A", "Kunden &amp; mehr", "IPF.Note"),
                ]
                .concat(),
            ),
            &seite(
                true,
                &[
                    f("Folder", "E", "W", "Gelöscht", "IPF.Note"),
                    f("Folder", "A", "W", "Posteingang", "IPF.Note"),
                    f("Folder", "Z", "W", "Aufgaben", "IPF.Task"),
                ]
                .concat(),
            ),
        ]);
        let o = e.ordner().unwrap();
        let s: Vec<_> = o.iter().map(|o| (o.name.as_str(), o.art, o.tiefe, o.ungelesen)).collect();
        assert_eq!(
            s,
            [("Posteingang", Art::Eingang, 0, 2), ("Kunden & mehr", Art::Eigen, 1, 2), ("Gelöscht", Art::Geloescht, 0, 2)]
        );
        // Die zweite Seite beginnt nach allen Ordnern der ersten, auch den ausgelassenen.
        assert!(gefragt.borrow()[2].contains(r#"Offset="2""#));
        assert!(gefragt.borrow()[0].starts_with(PFAD));
        assert!(e.version().starts_with("Exchange 15.2.1000.1"));
    }

    #[test]
    fn sortiert() {
        let leer = r#"<m:FindItemResponseMessage ResponseClass="Success"/>"#;
        let (mut e, g) = ews(&[leer; 6]);
        for s in Sortierung::ALLE {
            e.mails_sortiert("A", (s, Filter::Alle), 0, 5).unwrap();
        }
        for (f, was) in [
            (Filter::Ungelesen, r#"IsRead"/><t:FieldURIOrConstant><t:Constant Value="false"/>"#),
            (Filter::Fahne, r#"0x1090" PropertyType="Integer"/><t:FieldURIOrConstant><t:Constant Value="2"/>"#),
        ] {
            e.mails_sortiert("A", (Sortierung::Neueste, f), 0, 5).unwrap();
            let g = g.borrow();
            let f = g.last().unwrap();
            // Exchange nimmt die Angaben nur in dieser Reihenfolge.
            let ort = |t: &str| f.find(t).unwrap_or_else(|| panic!("{t} fehlt: {f}"));
            assert!(
                ort(was) > 0
                    && ort("IndexedPageItemView") < ort("<m:Restriction>")
                    && ort("<m:Restriction>") < ort("<m:SortOrder>")
            );
        }
        let reihe = |i: usize| {
            let f = &g.borrow()[i];
            let r = f.split("<m:SortOrder>").nth(1).unwrap().split("</m:SortOrder>").next().unwrap();
            r.split("Order=\"")
                .skip(1)
                .map(|t| t[..1].to_string() + t.split("URI=\"").nth(1).unwrap().split('"').next().unwrap())
                .collect::<Vec<_>>()
        };
        assert_eq!(reihe(0), ["Ditem:DateTimeReceived"]);
        assert_eq!(reihe(1), ["Aitem:DateTimeReceived"]);
        assert_eq!(reihe(2), ["Amessage:From", "Ditem:DateTimeReceived"]);
        assert_eq!(reihe(3), ["Aitem:Subject", "Ditem:DateTimeReceived"]);
    }

    #[test]
    fn kalender_von_anderen() {
        let nein = r#"<m:FindItemResponseMessage ResponseClass="Error"><m:ResponseCode>ErrorAccessDenied</m:ResponseCode></m:FindItemResponseMessage>"#;
        let zeiten = "<GetUserAvailabilityResponse><FreeBusyResponseArray><FreeBusyResponse><FreeBusyView><FreeBusyViewType>FreeBusy</FreeBusyViewType><CalendarEventArray><CalendarEvent><StartTime>2026-12-23T08:00:00</StartTime><EndTime>2026-12-23T09:00:00</EndTime><BusyType>Busy</BusyType></CalendarEvent></CalendarEventArray></FreeBusyView></FreeBusyResponse></FreeBusyResponseArray></GetUserAvailabilityResponse>";
        let da = r#"<m:FindItemResponseMessage ResponseClass="Success"><m:RootFolder IncludesLastItemInRange="true"/></m:FindItemResponseMessage>"#;
        let (mut e, g) = ews(&[da, nein, zeiten]);
        let tag = Datum::neu(2026, 12, 23).unwrap();
        assert!(e.termine_von("jana&co@firma.example", tag, tag + 1).unwrap().is_empty());
        assert!(g.borrow()[0].contains(r#"Id="calendar"><t:Mailbox><t:EmailAddress>jana&amp;co@firma.example<"#));
        // Nicht freigegeben: dann wenigstens, wann jemand beschäftigt ist.
        let l = e.termine_von("jana@firma.example", tag, tag + 1).unwrap();
        assert_eq!((l[0].titel.as_str(), l[0].von, l[0].id.as_str()), ("Beschäftigt", z(23, 9, 0), ""));

        // Bei Leserecht kommt Privates mit. Zu sehen ist es nur im eigenen Kalender.
        let t = |art: &str| {
            format!(
                r#"<t:CalendarItem><t:ItemId Id="K"/><t:Subject>Arzt</t:Subject><t:Sensitivity>{art}</t:Sensitivity><t:Start>2026-12-23T08:00:00Z</t:Start><t:End>2026-12-23T09:00:00Z</t:End><t:Location>Praxis</t:Location></t:CalendarItem>"#
            )
        };
        let alle = format!(
            r#"<m:FindItemResponseMessage ResponseClass="Success"><m:RootFolder IncludesLastItemInRange="true"><t:Items>{}{}</t:Items></m:RootFolder></m:FindItemResponseMessage>"#,
            t("Private"),
            t("Normal")
        );
        let (mut e, g) = ews(&[&alle, &alle]);
        let was = |l: Vec<Eintrag>| l.into_iter().map(|e| [e.id, e.titel, e.ort].join("|")).collect::<Vec<_>>();
        assert_eq!(was(e.termine_von("jana@firma.example", tag, tag + 1).unwrap()), ["|Privater Termin|", "K|Arzt|Praxis"]);
        assert!(g.borrow()[0].contains("item:Sensitivity"));
        assert_eq!(was(e.termine(tag, tag + 1).unwrap()), ["K|Arzt|Praxis", "K|Arzt|Praxis"]);
    }

    #[test]
    fn liste_und_mail() {
        let (mut e, g) = ews(&[
            r#"<m:FindItemResponseMessage ResponseClass="Success"><m:RootFolder><t:Items><t:Message><t:ItemId Id="M1"/><t:Subject>Schlüssel</t:Subject><t:HasAttachments>true</t:HasAttachments><t:ExtendedProperty><t:ExtendedFieldURI/><t:Value>102</t:Value></t:ExtendedProperty><t:Flag><t:FlagStatus>Flagged</t:FlagStatus></t:Flag><t:Categories><t:String>Rechnung</t:String><t:String>Bis Freitag</t:String></t:Categories><t:Preview>Hallo&#xD;
 du</t:Preview><t:DateTimeReceived>2026-12-23T07:46:00Z</t:DateTimeReceived><t:From><t:Mailbox><t:Name>Jana Weber</t:Name></t:Mailbox></t:From><t:IsRead>false</t:IsRead></t:Message><t:MeetingRequest><t:ItemId Id="M2"/><t:DateTimeReceived>2026-12-22T07:45:30Z</t:DateTimeReceived></t:MeetingRequest></t:Items></m:RootFolder></m:FindItemResponseMessage>"#,
            r#"<m:GetItemResponseMessage ResponseClass="Success"><m:Items><t:Message><t:Body BodyType="HTML">&lt;p&gt;Hallo&lt;/p&gt;</t:Body><t:Attachments><t:FileAttachment><t:Name>logo.png</t:Name><t:IsInline>true</t:IsInline></t:FileAttachment><t:FileAttachment><t:AttachmentId Id="P"/><t:Name>Plan.pdf</t:Name><t:Size>2048</t:Size></t:FileAttachment></t:Attachments><t:ToRecipients><t:Mailbox><t:Name>Pascal</t:Name></t:Mailbox></t:ToRecipients><t:CcRecipients><t:Mailbox><t:EmailAddress>mia@nordwind.example</t:EmailAddress></t:Mailbox></t:CcRecipients><t:InternetMessageHeaders><t:InternetMessageHeader HeaderName="Received">dmarc=fail</t:InternetMessageHeader><t:InternetMessageHeader HeaderName="authentication-results">mx.firma.example; dmarc=fail</t:InternetMessageHeader></t:InternetMessageHeaders><t:From><t:Mailbox><t:EmailAddress>jana@firma.example</t:EmailAddress></t:Mailbox></t:From><t:ReplyTo><t:Mailbox><t:Name>Kundin</t:Name><t:EmailAddress>kundin@nordwind.example</t:EmailAddress></t:Mailbox></t:ReplyTo></t:Message></m:Items></m:GetItemResponseMessage>"#,
        ]);
        let l = e.mails("A\"><x", 0, 50).unwrap().mails;
        assert!(g.borrow()[0].contains(r#"Id="A&quot;&gt;&lt;x""#));
        assert_eq!(l.len(), 2);
        assert_eq!((l[0].von.as_str(), l[0].vorschau.as_str(), l[0].eingang), ("Jana Weber", "Hallo du", z(23, 8, 46)));
        assert!(!l[0].gelesen && l[0].fahne == Fahne::Offen(None) && l[0].beantwortet && l[0].anhang);
        assert!(l[1].gelesen && !l[1].beantwortet && l[1].eingang == z(22, 8, 46));
        assert_eq!((l[0].kategorien.join("|").as_str(), l[1].kategorien.len()), ("Rechnung|Bis Freitag", 0));
        let m = e.mail("M1").unwrap();
        assert!(m.gefaelscht && !m.innen);
        assert_eq!(m.antwort_an.iter().map(|w| w.adresse.as_str()).collect::<Vec<_>>(), ["kundin@nordwind.example"]);
        assert_eq!(m.inhalt, Inhalt::Html("<p>Hallo</p>".into()));
        assert_eq!((m.an.len(), m.an[0].text(), m.cc.len(), m.cc[0].text()), (1, "Pascal", 1, "mia@nordwind.example"));
        // Das Logo zeigt der Text nicht, also steht es daneben.
        assert_eq!(m.anhaenge.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(), ["logo.png", "Plan.pdf"]);
        assert_eq!(m.anhaenge[1], Anhang { id: "P".into(), name: "Plan.pdf".into(), byte: 2048 });
    }

    #[test]
    fn listenende_sagt_der_server() {
        let seite = |wie: &str| {
            format!(
                r#"<m:FindItemResponseMessage ResponseClass="Success"><m:RootFolder{wie}><t:Items><t:Message><t:ItemId Id="M"/><t:DateTimeReceived>2026-12-23T07:46:00Z</t:DateTimeReceived></t:Message></t:Items></m:RootFolder></m:FindItemResponseMessage>"#
            )
        };
        let (weiter, letzte) = (r#" IncludesLastItemInRange="false""#, r#" IncludesLastItemInRange="true""#);
        let (mut e, _) = ews(&[&seite(weiter), &seite(letzte), &seite(""), &seite("")]);
        // Weniger als gefragt und trotzdem nicht das Ende, und genau so viele wie gefragt und doch das Ende.
        assert!(!e.mails("A", 0, 50).unwrap().ende);
        assert!(e.mails("A", 0, 1).unwrap().ende);
        assert!(e.mails("A", 0, 50).unwrap().ende && !e.mails("A", 0, 1).unwrap().ende);
    }

    #[test]
    fn bilder_verwechseln_sich_nicht() {
        let bild = |id: &str, cid: &str, byte: usize| {
            format!(
                r#"<t:FileAttachment><t:AttachmentId Id="{id}"/><t:Name>{id}.png</t:Name><t:ContentType>image/png</t:ContentType><t:ContentId>{cid}</t:ContentId><t:Size>{byte}</t:Size><t:IsInline>true</t:IsInline></t:FileAttachment>"#
            )
        };
        let mail = format!(
            r#"<m:GetItemResponseMessage ResponseClass="Success"><m:Items><t:Message><t:Body BodyType="HTML">&lt;img src="cid:bild1"&gt;&lt;img src="cid:bild10"&gt;&lt;img src="cid:riesig"&gt;</t:Body><t:Attachments>{}{}{}</t:Attachments></t:Message></m:Items></m:GetItemResponseMessage>"#,
            bild("A", "bild1", 1),
            bild("B", "bild10", 1),
            bild("C", "riesig", BILDER + 1),
        );
        let da = |cid: &str, daten: &str| {
            format!(
                "<t:FileAttachment><t:ContentType>image/png</t:ContentType><t:ContentId>{cid}</t:ContentId><t:Content>{daten}</t:Content></t:FileAttachment>"
            )
        };
        let teile = format!(
            r#"<m:GetAttachmentResponseMessage ResponseClass="Success"><m:ResponseCode>NoError</m:ResponseCode><m:Attachments>{}{}</m:Attachments></m:GetAttachmentResponseMessage>"#,
            da("bild1", "iVBORwAA"),
            da("bild10", "iVBORwBB"),
        );
        let (mut e, g) = ews(&[&mail, &teile]);
        let m = e.mail("M").unwrap();
        let Inhalt::Html(h) = m.inhalt else { panic!() };
        assert!(h.contains("base64,iVBORwAA\"") && h.contains("base64,iVBORwBB\""), "{h}");
        // Zu groß für den Text heißt nicht weg.
        assert_eq!(m.anhaenge.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(), ["C.png"]);
        assert!(!g.borrow()[1].contains(r#"Id="C""#));
    }

    #[test]
    fn neuer_ordner() {
        let gut = r#"<m:CreateFolderResponseMessage ResponseClass="Success"><m:ResponseCode>NoError</m:ResponseCode></m:CreateFolderResponseMessage>"#;
        let da = r#"<m:CreateFolderResponseMessage ResponseClass="Error"><m:ResponseCode>ErrorFolderExists</m:ResponseCode></m:CreateFolderResponseMessage>"#;
        let (mut e, g) = ews(&[gut, gut, da, ""]);
        e.ordner_anlegen(Some("A\"<"), None, "Kunden & <Co>").unwrap();
        assert!(g.borrow()[0].contains(
            r#"<m:ParentFolderId><t:FolderId Id="A&quot;&lt;"/></m:ParentFolderId><m:Folders><t:Folder><t:DisplayName>Kunden &amp; &lt;Co&gt;<"#
        ));
        e.ordner_anlegen(None, Some("support@firma.example"), "Neu").unwrap();
        assert!(g.borrow()[1].contains(r#"Id="msgfolderroot"><t:Mailbox><t:EmailAddress>support@firma.example<"#));
        assert!(matches!(e.ordner_anlegen(None, None, "Neu"), Err(Fehler::Fehlt(t)) if t.contains("schon")));
        assert!(matches!(e.ordner_anlegen(None, None, "Neu"), Err(Fehler::Antwort(_))));
    }

    #[test]
    fn ordner_umbenennen_und_loeschen() {
        let r = |was: &str, klasse: &str, code: &str| {
            format!(
                r#"<m:{was}ResponseMessage ResponseClass="{klasse}"><m:ResponseCode>{code}</m:ResponseCode></m:{was}ResponseMessage>"#
            )
        };
        let gut = |was: &str| r(was, "Success", "NoError");
        let da = r#"<m:GetFolderResponseMessage ResponseClass="Success"><m:ResponseCode>NoError</m:ResponseCode><m:Folders><t:Folder><t:FolderId Id="A&lt;" ChangeKey="S&amp;"/></t:Folder></m:Folders></m:GetFolderResponseMessage>"#;
        let (mut e, g) = ews(&[
            da,
            &gut("UpdateFolder"),
            &gut("MoveFolder"),
            &gut("DeleteFolder"),
            &r("MoveFolder", "Error", "ErrorFolderExists"),
            &r("DeleteFolder", "Error", "ErrorDeleteDistinguishedFolder"),
            "",
        ]);
        e.ordner_umbenennen("A<", "Kunden & Co").unwrap();
        e.ordner_verschieben("A", "Z&").unwrap();
        e.ordner_loeschen("A").unwrap();
        assert!(matches!(e.ordner_verschieben("A", "Z"), Err(Fehler::Fehlt(t)) if t.contains("um")));
        assert!(matches!(e.ordner_loeschen("A"), Err(Fehler::Fehlt(t)) if t.contains("bleibt")));
        assert!(e.ordner_loeschen("A").is_err(), "ohne Bestätigung gilt es nicht");
        let g = g.borrow();
        assert!(g[1].contains(r#"Id="A&lt;" ChangeKey="S&amp;""#) && g[1].contains("<t:DisplayName>Kunden &amp; Co<"));
        // Erst das Ziel, dann der Ordner. Andersherum läge „Gelöschte Elemente“ im Ordner.
        assert!(g[2].contains(r#"<m:ToFolderId><t:FolderId Id="Z&amp;"/></m:ToFolderId><m:FolderIds><t:FolderId Id="A"/>"#));
        assert!(g[3].contains(r#"DeleteType="SoftDelete""#));
    }

    #[test]
    fn ordner_gelesen_und_leer() {
        let gut = |was: &str| {
            format!(
                r#"<m:{was}ResponseMessage ResponseClass="Success"><m:ResponseCode>NoError</m:ResponseCode></m:{was}ResponseMessage>"#
            )
        };
        let (mut e, g) = ews(&[&gut("MarkAllItemsAsRead"), &gut("EmptyFolder"), ""]);
        e.alle_gelesen("A&").unwrap();
        e.ordner_leeren("P").unwrap();
        assert!(e.ordner_leeren("P").is_err(), "ohne Bestätigung gilt es nicht");
        let g = g.borrow();
        assert!(g[0].contains("<m:ReadFlag>true</m:ReadFlag><m:SuppressReadReceipts>true</m:SuppressReadReceipts><m:FolderIds>"));
        assert!(g[0].contains(r#"Id="A&amp;""#));
        assert!(g[1].contains(r#"<m:EmptyFolder DeleteType="SoftDelete" DeleteSubFolders="true">"#));
    }

    #[test]
    fn neue_kategorie_laesst_den_rest_stehen() {
        let xml = "\u{FEFF}<?xml version=\"1.0\"?>\r\n<categories default=\"Rot\" xmlns=\"CategoryList.xsd\"><category name=\"Rot\" color=\"0\" eigen=\"x\"/>\r\n</categories>\r\n";
        let da = |xml: &str| {
            format!(
                r#"<m:GetUserConfigurationResponseMessage ResponseClass="Success"><m:ResponseCode>NoError</m:ResponseCode><m:UserConfiguration><t:XmlData>{}</t:XmlData></m:UserConfiguration></m:GetUserConfigurationResponseMessage>"#,
                BASE64_STANDARD.encode(xml)
            )
        };
        let gut = r#"<m:UpdateUserConfigurationResponseMessage ResponseClass="Success"><m:ResponseCode>NoError</m:ResponseCode></m:UpdateUserConfigurationResponseMessage>"#;
        let (mut e, g) = ews(&[&da(xml), gut, &da(xml), &da("<categories/>")]);
        e.kategorie_neu("Haus & Hof", 7).unwrap();
        let f = g.borrow()[1].clone();
        let neu = f.split("<t:XmlData>").nth(1).unwrap().split('<').next().unwrap();
        let neu = String::from_utf8(BASE64_STANDARD.decode(neu).unwrap()).unwrap();
        let (vorn, hinten) = xml.split_once("</categories>").unwrap();
        assert!(neu.starts_with(vorn) && neu.ends_with(&format!("</categories>{hinten}")), "{neu}");
        assert!(neu.contains(r#"<category name="Haus &amp; Hof" color="7""#));
        assert_eq!(neu.split("guid=\"").nth(1).unwrap().split('"').next().unwrap().len(), 38);
        assert_eq!(e.kategorie_neu("rot", 1), Err(Fehler::Fehlt("Die Kategorie gibt es schon.".into())));
        assert!(e.kategorie_neu("Neu", 1).is_err(), "ohne Liste lieber gar nicht");
        assert_eq!(g.borrow().len(), 4);
    }

    #[test]
    fn erste_kategorie_ohne_outlook() {
        let nichts = r#"<m:GetUserConfigurationResponseMessage ResponseClass="Error"><m:ResponseCode>ErrorItemNotFound</m:ResponseCode></m:GetUserConfigurationResponseMessage>"#;
        let gut = r#"<m:CreateUserConfigurationResponseMessage ResponseClass="Success"><m:ResponseCode>NoError</m:ResponseCode></m:CreateUserConfigurationResponseMessage>"#;
        let (mut e, g) = ews(&[nichts, gut]);
        e.kategorie_neu("Rot", 0).unwrap();
        let f = g.borrow()[1].clone();
        assert!(f.contains("<m:CreateUserConfiguration>"));
        let neu = f.split("<t:XmlData>").nth(1).unwrap().split('<').next().unwrap();
        let neu = Knoten::lesen(&String::from_utf8(BASE64_STANDARD.decode(neu).unwrap()).unwrap()).unwrap();
        assert_eq!(neu.alle("category").iter().map(|k| k.attribut("name")).collect::<Vec<_>>(), ["Rot"]);
    }

    #[test]
    fn kategorien_aus_outlook() {
        let xml = "\u{FEFF}<?xml version=\"1.0\"?><categories default=\"Rot\" xmlns=\"CategoryList.xsd\"><category name=\"Rot &amp; eilig\" color=\"0\" guid=\"{1}\"/><category name=\"Übergabe\" color=\"-1\"/><category name=\"Neu\" color=\"x\"/></categories>";
        let antwort = format!(
            r#"<m:GetUserConfigurationResponseMessage ResponseClass="Success"><m:ResponseCode>NoError</m:ResponseCode><m:UserConfiguration><t:XmlData>{}</t:XmlData></m:UserConfiguration></m:GetUserConfigurationResponseMessage>"#,
            BASE64_STANDARD.encode(xml)
        );
        let fehlt = r#"<m:GetUserConfigurationResponseMessage ResponseClass="Error"><m:ResponseCode>ErrorItemNotFound</m:ResponseCode></m:GetUserConfigurationResponseMessage>"#;
        let verboten = fehlt.replace("ItemNotFound", "AccessDenied");
        let (mut e, g) = ews(&[&antwort, fehlt, &verboten]);
        assert_eq!(e.kategorien().unwrap(), [("Rot & eilig".into(), 0), ("Übergabe".into(), -1), ("Neu".into(), -1)]);
        assert!(
            g.borrow()[0].contains(r#"<m:UserConfigurationName Name="CategoryList"><t:DistinguishedFolderId Id="calendar">"#)
        );
        assert_eq!(e.kategorien(), Ok(vec![]), "wer nie Outlook hatte");
        assert!(e.kategorien().is_err());
    }

    #[test]
    fn suchen() {
        let tag = Datum::neu(2026, 12, 26).unwrap();
        let suchfrage = |t: &str| suchfrage(t, tag);
        assert_eq!(
            suchfrage(r#"plan von:"Jana Weber" betreff:druck mit:anhang ab:1.12. bis:24.12."#),
            r#"plan* from:"jana weber" subject:"druck" hasattachment:true received:2026-11-30..2026-12-25"#
        );
        assert_eq!(suchfrage("bis:1.2.2026"), "received:1990-01-01..2026-02-02");
        assert_eq!(suchfrage("von: in:ordner"), "");
        assert_eq!(suchfrage("  Schlüssel  KELLER 7"), "schlüssel* keller* 7*");
        // Nichts davon darf Exchange als Befehl verstehen.
        assert_eq!(suchfrage(r#"to:jana OR "x" - "" a-b"#), r#""to:jana" or* x* "a-b""#);
        assert_eq!(suchfrage(r#" "" * "#), "");

        let gut = |id: &str, letzte: bool| {
            format!(
                r#"<m:FindItemResponseMessage ResponseClass="Success"><m:RootFolder IncludesLastItemInRange="{letzte}"><t:Items><t:Message><t:ItemId Id="{id}"/><t:DateTimeReceived>2026-12-22T07:45:00Z</t:DateTimeReceived></t:Message></t:Items></m:RootFolder></m:FindItemResponseMessage>"#
            )
        };
        let nein = r#"<m:FindItemResponseMessage ResponseClass="Error"><m:ResponseCode>ErrorAccessDenied</m:ResponseCode></m:FindItemResponseMessage>"#;
        let (mut e, g) = ews(&[&[gut("M1", true), nein.into(), gut("M2", false)].concat(), nein, &gut("M1", true)]);
        let o = ["A", "B", "C<"].map(String::from);
        let t = e.suchen("a&b keller", &o, 50).unwrap();
        // Der gesperrte Ordner fehlt, die anderen behalten ihren Platz.
        assert_eq!(t.mails.iter().map(|(o, m)| (o.as_str(), m.id.as_str())).collect::<Vec<_>>(), [("A", "M1"), ("C<", "M2")]);
        assert_eq!((t.mehr, t.fehlen), (true, 1));
        let f = g.borrow()[0].clone();
        assert!(f.contains(
            r#"<t:FolderId Id="C&lt;"/></m:ParentFolderIds><m:QueryString>&quot;a&amp;b&quot; keller*</m:QueryString>"#
        ));
        assert!(matches!(e.suchen("x", &o[..1], 50), Err(Fehler::Fehlt(_))));
        assert!(matches!(e.suchen("x", &o, 50), Err(Fehler::Antwort(_))));
        // Ohne ein Wort geht nichts hinaus, die Antworten wären hier längst aufgebraucht.
        assert_eq!(e.suchen("\"", &o, 50), Ok(Treffer::default()));
    }

    #[test]
    fn wer_ist_frei() {
        let e = |art: &str| {
            format!(
                "<CalendarEvent><StartTime>2026-12-23T08:00:00</StartTime><EndTime>2026-12-23T09:00:00</EndTime><BusyType>{art}</BusyType><CalendarEventDetails><Subject>Geheim</Subject><IsPrivate>true</IsPrivate></CalendarEventDetails></CalendarEvent>"
            )
        };
        let alle = ["Free", "Busy", "Tentative", "OOF", "WorkingElsewhere", "NoData"].map(e).concat();
        let antwort = format!(
            "<GetUserAvailabilityResponse><FreeBusyResponseArray><FreeBusyResponse><FreeBusyView><FreeBusyViewType>FreeBusy</FreeBusyViewType><CalendarEventArray>{alle}</CalendarEventArray></FreeBusyView></FreeBusyResponse></FreeBusyResponseArray></GetUserAvailabilityResponse>"
        );
        let (mut e, g) = ews(&[&antwort, &antwort]);
        let tag = Datum::neu(2026, 12, 23).unwrap();
        let z = e.zeiten("jana&co@firma.example", tag, tag + 1).unwrap();
        assert_eq!(
            z.iter().map(|z| z.lage).collect::<Vec<_>>(),
            [Lage::Anderswo, Lage::Vorbehalt, Lage::Beschaeftigt, Lage::Abwesend]
        );
        assert_eq!((z[0].von, z[0].bis), ((tag, 540), (tag, 600)));
        assert!(g.borrow()[0].contains("jana&amp;co@firma.example") && g.borrow()[0].contains(">Required<"));
        let raum = Raum { id: String::new(), name: String::new(), adresse: "r@firma.example".into(), info: String::new() };
        let b = e.belegt(&raum, tag, tag + 1).unwrap();
        assert_eq!(b.len(), 3, "woanders arbeiten belegt keinen Raum");
        assert!(b.iter().all(|(_, t)| t.is_empty()), "Privates bleibt privat");
        assert!(g.borrow()[0].contains(">FreeBusy<") && g.borrow()[1].contains(">Detailed<"));
    }

    #[test]
    fn nur_das_eigene_postfach() {
        let nein = r#"<m:GetFolderResponseMessage ResponseClass="Error"><m:ResponseCode>ErrorItemNotFound</m:ResponseCode></m:GetFolderResponseMessage>"#;
        let ja = r#"<m:GetFolderResponseMessage ResponseClass="Success"><m:ResponseCode>NoError</m:ResponseCode></m:GetFolderResponseMessage>"#;
        let (e, g) = ews(&[nein, ja, "<m:RootFolder IncludesLastItemInRange=\"true\"/>"]);
        let mut e = Ews { postfach: Some("ich&du@firma.example".into()), ..e };
        assert!(matches!(e.hinein(), Err(Fehler::Fehlt(_))));
        assert!(e.hinein().is_ok());
        let _ = e.termine(Datum(0), Datum(1));
        for f in g.borrow().iter() {
            assert!(f.contains("<t:EmailAddress>ich&amp;du@firma.example</t:EmailAddress>"), "{f}");
        }
    }

    #[test]
    fn geteiltes_postfach() {
        let nein = |c: &str| {
            format!(
                r#"<m:GetFolderResponseMessage ResponseClass="Error"><m:ResponseCode>{c}</m:ResponseCode></m:GetFolderResponseMessage>"#
            )
        };
        let ja = r#"<m:GetFolderResponseMessage ResponseClass="Success"><m:Folders><t:Folder><t:FolderId Id="S"/><t:DisplayName>Posteingang</t:DisplayName><t:TotalCount>9</t:TotalCount><t:UnreadCount>4</t:UnreadCount></t:Folder></m:Folders></m:GetFolderResponseMessage>"#;
        let zu = r#"<m:FindFolderResponseMessage ResponseClass="Error"><m:ResponseCode>ErrorAccessDenied</m:ResponseCode></m:FindFolderResponseMessage>"#;
        let (e, g) = ews(&[ja, zu, ja, &nein("ErrorNonExistentMailbox"), &nein("ErrorNonExistentMailbox")]);
        let mut e = Ews { postfach: Some("ich@firma.example".into()), ..e };
        let o = e.ordner_von("support&co@firma.example").unwrap();
        assert_eq!((o.len(), o[0].id.as_str(), o[0].art, o[0].ungelesen), (1, "S", Art::Eingang, 4));
        assert!(
            matches!(e.ordner_von("gibtsnicht@firma.example"), Err(Fehler::Fehlt(t)) if t.contains("nicht für dich freigegeben"))
        );
        let g = g.borrow();
        assert!(g[..3].iter().all(|f| f.contains(">support&amp;co@firma.example<") && !f.contains("ich@firma.example")));
    }

    #[test]
    fn bilder_im_text() {
        let anhang = |id: &str, cid: &str, name: &str| {
            format!(
                r#"<t:FileAttachment><t:AttachmentId Id="{id}"/><t:Name>{name}</t:Name><t:ContentId>{cid}</t:ContentId><t:Size>9</t:Size><t:IsInline>false</t:IsInline></t:FileAttachment>"#
            )
        };
        let mail = format!(
            r#"<m:GetItemResponseMessage ResponseClass="Success"><m:Items><t:Message><t:Body BodyType="HTML">&lt;img src="cid:a@x"&gt;&lt;img src="cid:b"&gt;</t:Body><t:Attachments>{}{}{}</t:Attachments></t:Message></m:Items></m:GetItemResponseMessage>"#,
            anhang("A", "a@x", "logo.png"),
            anhang("B", "b", "boese.png"),
            anhang("C", "", "Plan.pdf")
        );
        let bilder = r#"<m:Attachments><t:FileAttachment><t:ContentId>&lt;a@x&gt;</t:ContentId><t:Content>iVBORw
0KGgo=</t:Content></t:FileAttachment><t:FileAttachment><t:ContentId>b</t:ContentId><t:Content>PHN2Zz4=</t:Content></t:FileAttachment></m:Attachments>"#;
        let (mut e, g) = ews(&[&mail, bilder, &mail]);
        let b = e.mail("M").unwrap();
        assert_eq!(b.inhalt, Inhalt::Html(r#"<img src="data:image/png;base64,iVBORw0KGgo="><img src="cid:b">"#.into()));
        assert_eq!(b.anhaenge.iter().map(|a| (a.name.as_str(), a.byte)).collect::<Vec<_>>(), [("boese.png", 9), ("Plan.pdf", 9)]);
        assert!(g.borrow()[1].contains(r#"<t:AttachmentId Id="A"/><t:AttachmentId Id="B"/></m:AttachmentIds>"#));
        // Kommen die Bilder nicht, kommt die Mail trotzdem.
        assert!(e.mail("M").is_ok());
    }

    #[test]
    fn kalender() {
        let t = |id: &str, a: &str, b: &str, g: bool| {
            format!(
                r#"<t:CalendarItem><t:ItemId Id="{id}"/><t:Subject>{id}</t:Subject><t:Start>{a}</t:Start><t:End>{b}</t:End><t:IsAllDayEvent>{g}</t:IsAllDayEvent><t:Location>Elbe</t:Location></t:CalendarItem>"#
            )
        };
        let seite = |l: bool, i: &str| {
            format!(
                r#"<m:FindItemResponseMessage ResponseClass="Success"><m:RootFolder IncludesLastItemInRange="{l}"><t:Items>{i}</t:Items></m:RootFolder></m:FindItemResponseMessage>"#
            )
        };
        let (mut e, g) = ews(&[
            &seite(
                true,
                &[
                    t("ganz", "2026-12-23T23:00:00Z", "2026-12-24T23:00:00Z", true),
                    t("runde", "2026-12-23T13:45:00Z", "2026-12-23T15:15:00Z", false),
                ]
                .concat(),
            ),
            &seite(false, ""),
        ]);
        let (von, bis) = (z(21, 0, 0).tag, z(28, 0, 0).tag);
        let l = e.termine(von, bis).unwrap();
        assert_eq!((l[0].id.as_str(), l[0].von, l[0].bis), ("runde", z(23, 14, 45), z(23, 16, 15)));
        assert!(!l[0].serie && !l[0].offen);
        assert_eq!((l[1].id.as_str(), l[1].von, l[1].bis, l[1].ganztags), ("ganz", z(24, 0, 0), z(25, 0, 0), true));
        assert!(g.borrow()[0].contains(r#"StartDate="2026-12-20T23:00:00Z" EndDate="2026-12-27T23:00:00Z""#));
        assert!(e.termine(von, bis).is_err());
    }

    #[test]
    fn raeume_und_belegung() {
        let r = |n: &str| {
            format!("<t:Room><t:Id><t:Name>{n}</t:Name><t:EmailAddress>{n}@firma.example</t:EmailAddress></t:Id></t:Room>")
        };
        let frei = |i: &str| {
            format!(
                r#"<GetUserAvailabilityResponse><FreeBusyResponseArray><FreeBusyResponse>{i}</FreeBusyResponse></FreeBusyResponseArray></GetUserAvailabilityResponse>"#
            )
        };
        let ok = r#"<ResponseMessage ResponseClass="Success"/>"#;
        let (mut e, _) = ews(&[
            r#"<m:GetRoomListsResponse ResponseClass="Success"><m:RoomLists><t:Address><t:EmailAddress>eg@firma.example</t:EmailAddress></t:Address><t:Address><t:EmailAddress>og@firma.example</t:EmailAddress></t:Address></m:RoomLists></m:GetRoomListsResponse>"#,
            &format!(
                r#"<m:GetRoomsResponse ResponseClass="Success"><m:Rooms>{}{}</m:Rooms></m:GetRoomsResponse>"#,
                r("Elbe"),
                r("Alster")
            ),
            &format!(r#"<m:GetRoomsResponse ResponseClass="Success"><m:Rooms>{}</m:Rooms></m:GetRoomsResponse>"#, r("Elbe")),
            &frei(&format!(
                "{ok}<FreeBusyView><FreeBusyViewType>FreeBusy</FreeBusyViewType><CalendarEventArray><CalendarEvent><StartTime>2026-12-23T13:45:00</StartTime><EndTime>2026-12-23T15:15:00</EndTime><BusyType>Busy</BusyType><CalendarEventDetails><ID>1</ID><Subject>Weber </Subject><IsPrivate>false</IsPrivate></CalendarEventDetails></CalendarEvent><CalendarEvent><StartTime>2026-12-24T13:45:00</StartTime><EndTime>2026-12-24T15:15:00</EndTime><BusyType>Free</BusyType></CalendarEvent></CalendarEventArray></FreeBusyView>"
            )),
            &frei(&format!("{ok}<FreeBusyView><FreeBusyViewType>None</FreeBusyViewType></FreeBusyView>")),
            &frei(
                r#"<ResponseMessage ResponseClass="Error"><ResponseCode>ErrorNoFreeBusyAccess</ResponseCode></ResponseMessage>"#,
            ),
            r#"<m:GetRoomListsResponse ResponseClass="Success"><m:RoomLists/></m:GetRoomListsResponse>"#,
        ]);
        let l = e.raeume().unwrap();
        assert_eq!(l.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(), ["Alster", "Elbe"]);
        let (von, bis) = (z(21, 0, 0).tag, z(28, 0, 0).tag);
        assert_eq!(e.belegt(&l[1], von, bis).unwrap(), [((z(23, 14, 45), z(23, 16, 15)), "Weber".to_string())]);
        // Ohne Auskunft darf ein Raum nie als frei gelten.
        assert!(matches!(e.belegt(&l[1], von, bis), Err(Fehler::Fehlt(_))));
        assert!(matches!(e.belegt(&l[1], von, bis), Err(Fehler::Fehlt(_))));
        assert!(matches!(e.raeume(), Err(Fehler::Fehlt(_))));
    }

    #[test]
    fn personen() {
        let (mut e, _) = ews(&[
            r#"<m:ResolveNamesResponseMessage ResponseClass="Warning"><m:ResponseCode>ErrorNameResolutionMultipleResults</m:ResponseCode><m:ResolutionSet><t:Resolution><t:Mailbox><t:Name>Jana Weber</t:Name><t:EmailAddress>jana@firma.example</t:EmailAddress></t:Mailbox><t:Contact><t:Department>Lager</t:Department></t:Contact></t:Resolution></m:ResolutionSet></m:ResolveNamesResponseMessage>"#,
            r#"<m:ResolveNamesResponseMessage ResponseClass="Error"><m:ResponseCode>ErrorNameResolutionNoResults</m:ResponseCode></m:ResolveNamesResponseMessage>"#,
        ]);
        let p = e.personen("jana").unwrap();
        assert_eq!((p[0].name.as_str(), p[0].abteilung.as_str()), ("Jana Weber", "Lager"));
        assert!(e.personen("x").unwrap().is_empty());
    }

    #[test]
    fn kollegen_mit_anderer_domaene() {
        let treffer = |art: &str| {
            format!(
                r#"<m:ResolveNamesResponseMessage ResponseClass="Success"><m:ResponseCode>NoError</m:ResponseCode><m:ResolutionSet><t:Resolution><t:Mailbox><t:Name>Tom</t:Name><t:EmailAddress>Tom@Tochter.example</t:EmailAddress><t:RoutingType>SMTP</t:RoutingType><t:MailboxType>{art}</t:MailboxType></t:Mailbox></t:Resolution></m:ResolutionSet></m:ResolveNamesResponseMessage>"#
            )
        };
        let (mut e, g) = ews(&[&treffer("Mailbox")]);
        assert!(e.kollege("tom@tochter.example") && e.kollege("Mia@tochter.example"));
        assert_eq!(g.borrow().len(), 1, "nur einmal gefragt");
        assert!(g.borrow()[0].contains(">smtp:tom@tochter.example<"));
        // Ein Kunde, den jemand als Kontakt ins Adressbuch schrieb.
        let (mut e, g) = ews(&[treffer("Contact").as_str(); 3]);
        assert!((0..9).all(|_| !e.kollege("tom@tochter.example")));
        assert_eq!(g.borrow().len(), 3, "bei lauter Fremden ist nach drei Fragen Schluss");
        assert!(!ews(&[&treffer("Mailbox")]).0.kollege("to@tochter.example"));
        let brief = |k: &str| {
            format!(
                r#"<m:GetItemResponseMessage ResponseClass="Success"><m:Items><t:Message><t:Body BodyType="Text">Hallo</t:Body><t:InternetMessageHeaders>{k}</t:InternetMessageHeaders></t:Message></m:Items></m:GetItemResponseMessage>"#
            )
        };
        let als = |t: &str| {
            format!(r#"<t:InternetMessageHeader HeaderName="X-MS-Exchange-Organization-AuthAs">{t}</t:InternetMessageHeader>"#)
        };
        let falsch = r#"<t:InternetMessageHeader HeaderName="Authentication-Results">mx; dmarc=fail</t:InternetMessageHeader>"#;
        for (k, soll) in
            [(als("Internal"), true), (als("Anonymous"), false), (als("Internal") + falsch, false), (String::new(), false)]
        {
            assert_eq!(ews(&[&brief(&k)]).0.mail("M").unwrap().innen, soll, "{k}");
        }
    }

    /// Ohne Umschlag drumherum, weil ein Strom mehrere davon hat.
    fn roh(antworten: &[&str]) -> (Ews, crate::netz::probe::Gefragt) {
        let a: Vec<_> = antworten.iter().map(|t| (200, *t)).collect();
        let (b, g) = crate::netz::probe::Band::neu(&a);
        (Ews::neu(b, PFAD, |_| 60), g)
    }

    fn meldung(innen: &str) -> String {
        huelle(&format!(
            r#"<m:GetStreamingEventsResponse><m:ResponseMessages><m:GetStreamingEventsResponseMessage ResponseClass="Success"><m:ResponseCode>NoError</m:ResponseCode>{innen}</m:GetStreamingEventsResponseMessage></m:ResponseMessages></m:GetStreamingEventsResponse>"#
        ))
    }

    fn bestellt(nummer: &str) -> String {
        huelle(&format!(
            r#"<m:SubscribeResponse><m:ResponseMessages><m:SubscribeResponseMessage ResponseClass="Success"><m:ResponseCode>NoError</m:ResponseCode><m:SubscriptionId>{nummer}</m:SubscriptionId></m:SubscribeResponseMessage></m:ResponseMessages></m:SubscribeResponse>"#
        ))
    }

    #[test]
    fn meldungen() {
        let n = |id: &str, art: &str| {
            format!(
                "<m:Notifications><m:Notification><t:SubscriptionId>{id}</t:SubscriptionId><t:{art}><t:TimeStamp>2026-12-23T09:00:00Z</t:TimeStamp></t:{art}></m:Notification></m:Notifications>"
            )
        };
        let strom = [
            meldung("<m:ConnectionStatus>OK</m:ConnectionStatus>"),
            meldung(&n("alles", "StatusEvent")),
            meldung(&n("alles", "NewMailEvent")),
            meldung(&n("kal", "ModifiedEvent")),
            meldung("<m:ConnectionStatus>Closed</m:ConnectionStatus>"),
        ]
        .concat();
        let (mut e, g) = roh(&[&bestellt("alles"), &bestellt("kal"), &strom]);
        let mut da = vec![];
        e.horchen(&mut |m| {
            da.push(m);
            true
        })
        .unwrap();
        assert_eq!(da, [Meldung::Steht, Meldung::Mails, Meldung::Kalender]);
        assert!(g.borrow()[2].contains("<t:SubscriptionId>alles</t:SubscriptionId><t:SubscriptionId>kal</t:SubscriptionId>"));
    }

    /// Ein geteiltes Postfach: jeder Ordner einzeln, und wenn einer davon weg ist, wenigstens der Posteingang.
    #[test]
    fn meldungen_aus_geteiltem_postfach() {
        let nein = huelle(
            r#"<m:SubscribeResponse><m:ResponseMessages><m:SubscribeResponseMessage ResponseClass="Error"><m:MessageText>x</m:MessageText><m:ResponseCode>ErrorItemNotFound</m:ResponseCode></m:SubscribeResponseMessage></m:ResponseMessages></m:SubscribeResponse>"#,
        );
        let strom = meldung("<m:ConnectionStatus>OK</m:ConnectionStatus>")
            + &meldung(
                "<m:Notifications><m:Notification><t:SubscriptionId>s</t:SubscriptionId><t:NewMailEvent><t:TimeStamp>2026-12-23T09:00:00Z</t:TimeStamp></t:NewMailEvent></m:Notification></m:Notifications>",
            );
        let lauf = |antworten: &[&str]| {
            let (e, g) = roh(antworten);
            let mut e = Geteiltes::neu(e, "support@firma.example", vec!["AAA=".into(), "BBB=".into()]);
            assert!(e.ews.kopf.contains("X-AnchorMailbox: support@firma.example\r\n"));
            let mut da = vec![];
            let r = e.horchen(&mut |m| {
                da.push(m);
                true
            });
            let g = g.borrow().clone();
            (r, da, g)
        };
        let (r, da, g) = lauf(&[&bestellt("s"), &strom]);
        assert_eq!((r, da), (Ok(()), vec![Meldung::Steht, Meldung::Mails]));
        assert!(g[0].contains(r#"<t:FolderId Id="AAA="/><t:FolderId Id="BBB="/>"#) && !g[0].contains("ModifiedEvent"));
        let (r, da, g) = lauf(&[&nein, &bestellt("s"), &strom]);
        assert_eq!((r, da.len(), g.len()), (Ok(()), 2, 3));
        assert!(g[1].contains(r#"Id="inbox""#) && g[1].contains("support@firma.example"));
        // Darf man dort gar nicht hinein, ist nach dem zweiten Nein Schluss.
        let (r, da, _) = lauf(&[&nein, &nein]);
        assert!(r.is_err() && da.is_empty());
        // Eine Adresse mit Zeilenumbruch schreibt keine eigenen Kopfzeilen.
        assert_eq!(Geteiltes::neu(roh(&[]).0, "a@b\r\nX: 1", vec![]).ews.kopf, "");
    }

    #[test]
    fn wache_gibt_nicht_auf_und_hoert_bei_falscher_anmeldung_auf() {
        let nein = huelle(
            r#"<m:X><m:GetStreamingEventsResponseMessage ResponseClass="Error"><m:ResponseCode>ErrorSubscriptionNotFound</m:ResponseCode></m:GetStreamingEventsResponseMessage></m:X>"#,
        );
        let gut = meldung("<m:ConnectionStatus>OK</m:ConnectionStatus>");
        let runde = std::cell::Cell::new(0);
        let pausen = std::cell::RefCell::new(vec![]);
        let verbinden = || {
            runde.set(runde.get() + 1);
            match runde.get() {
                1 | 2 => Err(Fehler::Netz(String::new())),
                3 => Ok(roh(&[&bestellt("a"), &bestellt("k"), &nein]).0),
                4 => Ok(roh(&[&bestellt("a"), &bestellt("k"), &gut]).0),
                6 => Err(Fehler::Fehlt(String::new())),
                _ => Err(Fehler::Anmeldung),
            }
        };
        let mut da = 0;
        let mut wache = || {
            wachen(true, verbinden, |s| pausen.borrow_mut().push(s), &mut |_| {
                da += 1;
                true
            })
        };
        assert_eq!([wache(), wache(), wache()], [Ende::Anmeldung { lief: true }, Ende::Nein, Ende::Anmeldung { lief: false }]);
        assert_eq!((da, runde.get()), (1, 7));
        assert_eq!(*pausen.borrow(), [10, 20, 40, 5]);
        // Hat der PC geschlafen, fragt die alte Leitung nicht noch einmal nach, und zählt auch nicht mehr mit.
        let mal = std::cell::Cell::new(0);
        let tot = || {
            mal.set(mal.get() + 1);
            crate::ruhe::aufgewacht();
            Err::<Ews, _>(Fehler::Netz(String::new()))
        };
        assert_eq!((wachen(true, tot, |_| (), &mut |_| true), mal.get()), (Ende::Zu, 1));
        let steht = || Ok(roh(&[&bestellt("a"), &bestellt("k"), &gut]).0);
        let mut noch = false;
        let ende = wachen(true, steht, |_| crate::ruhe::aufgewacht(), &mut |_| {
            noch = crate::ruhe::meldet();
            true
        });
        assert_eq!((ende, noch, crate::ruhe::meldet()), (Ende::Zu, true, false));
    }

    #[test]
    fn fehler_vom_server() {
        let falle = huelle(
            "<s:Fault><faultstring>So nicht.</faultstring><detail><e:ResponseCode>ErrorX</e:ResponseCode></detail></s:Fault>",
        );
        let (b, _) = Band::neu(&[(500, &falle), (302, ""), (403, ""), (200, "<html><p>Anmelden</html>"), (500, "x"), (503, "")]);
        let mut e = Ews::neu(b, "/", berlin);
        let mut f = || e.mails("A", 0, 1).unwrap_err();
        assert_eq!(f(), Fehler::Abgelehnt("ErrorX".into(), "So nicht.".into()));
        assert!(matches!(f(), Fehler::Fehlt(_)));
        assert!(matches!(f(), Fehler::Fehlt(_)));
        assert!(matches!(f(), Fehler::Antwort(_)));
        assert_eq!(f(), Fehler::Antwort("Status 500".into()));
        assert_eq!(f(), Fehler::Netz("Exchange ist gerade nicht erreichbar (503).".into()));
    }

    /// Exchange sagt es als Fehler oder in der Antwort. Beides muss die App lesen, sonst klopft sie zu früh.
    #[test]
    fn wartezeit_vom_server() {
        let xml = |innen: &str| Knoten::lesen(innen).unwrap();
        let zeit = r#"<t:MessageXml xmlns:t="t"><t:Value Name="BackOffMilliseconds">297749</t:Value></t:MessageXml>"#;
        assert_eq!(wunsch(&xml(&format!("<detail>{zeit}</detail>"))), Some(297_749));
        assert_eq!(wunsch(&xml(r#"<detail><Value Name="Anderes">5</Value></detail>"#)), None);
        assert_eq!(wunsch(&xml(r#"<detail><Value Name="BackOffMilliseconds">viel</Value></detail>"#)), None);

        let fehler = format!(
            r#"<s:Envelope xmlns:s="s"><s:Body><s:Fault><faultstring>x</faultstring><detail><e:ResponseCode xmlns:e="e">ErrorServerBusy</e:ResponseCode>{zeit}</detail></s:Fault></s:Body></s:Envelope>"#
        );
        assert!(matches!(auspacken(500, &fehler), Err(Fehler::Netz(_))));
        assert!(crate::ruhe::rest() > std::time::Duration::from_secs(280));
    }
}
