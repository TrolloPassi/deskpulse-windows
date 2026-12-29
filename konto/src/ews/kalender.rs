//! Termine auf Exchange: ansehen, anlegen, ändern, löschen, zusagen.
//!
//! Die Reihenfolge der Elemente steht im Schema (types.xsd, CalendarItemType) und muss genau stimmen.
//! Geschrieben wird immer auf den Stand, der gerade frisch geholt wurde.

use super::{Befehl, Ews, KEIN_RECHT, felder, pruefen, stamm_in};
use crate::{
    Erg, Fehler,
    termin::{Details, Gast, Planung, Rolle, Tun, Umfang, Versand, Zusage, auf_serie, geaendert, nicht_dort, weg},
    xml::{Knoten, sicher},
    zeit::{self, Zeit, Zone, ganzer_tag, lokal},
};
use deskpulse_kern::{
    datum::Datum,
    frei::Lage,
    mail::{Einladung, Wer},
    serie::{Ende, Serie, Takt},
};
use deskpulse_kern::{t, tf};

const LAGEN: [(Lage, &str); 5] = [
    (Lage::Frei, "Free"),
    (Lage::Vorbehalt, "Tentative"),
    (Lage::Beschaeftigt, "Busy"),
    (Lage::Abwesend, "OOF"),
    (Lage::Anderswo, "WorkingElsewhere"),
];
const TAGE: [&str; 7] = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];
const MONATE: [&str; 12] =
    ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
const WIEVIELTER: [&str; 5] = ["First", "Second", "Third", "Fourth", "Last"];
const LISTEN: [(Rolle, &str); 3] =
    [(Rolle::Muss, "RequiredAttendees"), (Rolle::Kann, "OptionalAttendees"), (Rolle::Raum, "Resources")];

/// Ein Termin mit seiner Kennung und dem Stand, auf den sich eine Änderung bezieht.
struct Frisch {
    details: Details,
    id: String,
    stand: String,
}

impl Frisch {
    fn kennung(&self, element: &str) -> String {
        format!(r#"<t:{element} Id="{}" ChangeKey="{}"/>"#, sicher(&self.id), sicher(&self.stand))
    }
}

fn eins(id: &str) -> String {
    format!(r#"<t:ItemId Id="{}"/>"#, sicher(id))
}

/// Die ganze Serie zu einem ihrer Termine.
fn serie_zu(id: &str) -> String {
    format!(r#"<t:RecurringMasterItemId OccurrenceId="{}"/>"#, sicher(id))
}

/// Was Exchange ablehnt, in Worten.
fn deutsch(f: Fehler) -> Fehler {
    let Fehler::Abgelehnt(code, _) = &f else { return f };
    let satz = match code.as_str() {
        "ErrorItemNotFound" | "ErrorCalendarOccurrenceIsDeletedFromRecurrence" => return weg(),
        "ErrorIrresolvableConflict" | "ErrorStaleObject" => return geaendert(),
        "ErrorOccurrenceCrossingBoundary" => {
            t!("Ein Termin einer Serie kann nicht vor den vorigen oder hinter den nächsten rutschen.")
        }
        "ErrorOccurrenceTimeSpanTooBig" => t!("Der Termin dauert länger als der Abstand der Serie."),
        "ErrorInvalidRecipients" | "ErrorInvalidSmtpAddress" => t!("Eine der Adressen stimmt nicht. Es ging nichts hinaus."),
        "ErrorCalendarInvalidRecurrence" => t!("So kann sich der Termin nicht wiederholen."),
        "ErrorCalendarEndDateIsEarlierThanStartDate" => t!("Das Ende muss nach dem Beginn liegen."),
        "ErrorCalendarIsCancelledForAccept" | "ErrorCalendarIsCancelledForTentative" | "ErrorCalendarIsCancelledForDecline" => {
            t!("Der Termin wurde abgesagt.")
        }
        "ErrorCalendarIsOrganizerForAccept" | "ErrorCalendarIsOrganizerForTentative" | "ErrorCalendarIsOrganizerForDecline" => {
            t!("Das ist dein eigener Termin.")
        }
        "ErrorQuotaExceeded" => t!("Dein Postfach ist voll."),
        _ => return f,
    };
    Fehler::Fehlt(satz.into())
}

/// Bricht es beim Schreiben ab, weiß niemand, ob es ankam. Dann nie so tun, als wäre nichts passiert.
fn ungewiss(f: Fehler) -> Fehler {
    match f {
        Fehler::Netz(s) | Fehler::Antwort(s) => Fehler::Netz(tf!(
            "{}. Vielleicht ist es trotzdem angekommen. Sieh nach, bevor du es noch einmal versuchst.",
            s.trim_end_matches('.')
        )),
        f => deutsch(f),
    }
}

fn wer(k: &Knoten) -> Wer {
    Wer { name: k.wert(&["Mailbox", "Name"]).trim().into(), adresse: k.wert(&["Mailbox", "EmailAddress"]).trim().into() }
}

fn zusage(text: &str) -> Zusage {
    match text {
        "Accept" => Zusage::Ja,
        "Tentative" => Zusage::Vorbehalt,
        "Decline" => Zusage::Nein,
        _ => Zusage::Offen,
    }
}

fn zahl(k: &Knoten, name: &str) -> u32 {
    k.wert(&[name]).trim().parse().unwrap_or(1)
}

fn stelle(liste: &[&str], text: &str) -> Option<usize> {
    liste.iter().position(|x| *x == text.trim())
}

fn serie_lesen(k: &Knoten, zone: Zone) -> Option<Serie> {
    let muster = k.kinder.iter().find(|k| {
        k.name.ends_with("Recurrence") && !matches!(&*k.name, "NoEndRecurrence" | "EndDateRecurrence" | "NumberedRecurrence")
    })?;
    let abstand = zahl(muster, "Interval");
    let monat = || stelle(&MONATE, muster.wert(&["Month"])).map(|m| m as u32 + 1);
    let takt = match muster.name.as_str() {
        "DailyRecurrence" => Some(Takt::Tage(abstand)),
        "WeeklyRecurrence" => {
            let tage: Vec<_> = muster.wert(&["DaysOfWeek"]).split_whitespace().filter_map(|t| stelle(&TAGE, t)).collect();
            (!tage.is_empty()).then_some(Takt::Wochen(abstand, tage))
        }
        "AbsoluteMonthlyRecurrence" => Some(Takt::Monate(abstand, zahl(muster, "DayOfMonth"))),
        "RelativeMonthlyRecurrence" => stelle(&WIEVIELTER, muster.wert(&["DayOfWeekIndex"]))
            .zip(stelle(&TAGE, muster.wert(&["DaysOfWeek"])))
            .map(|(w, t)| Takt::MonateAm(abstand, w as u32 + 1, t)),
        "AbsoluteYearlyRecurrence" => monat().map(|m| Takt::Jahre(m, zahl(muster, "DayOfMonth"))),
        _ => None,
    };
    let ende = k
        .wert(&["EndDateRecurrence", "EndDate"])
        .get(..10)
        .and_then(|t| ganzer_tag(t, zone))
        .map(Ende::Am)
        .or(k.kind("NumberedRecurrence").map(|n| Ende::Nach(zahl(n, "NumberOfOccurrences"))));
    Some(Serie { takt: takt.unwrap_or(Takt::Anders), ende: ende.unwrap_or(Ende::Nie) })
}

fn tag_xml(d: Datum) -> String {
    let (j, m, t) = d.teile();
    format!("{j:04}-{m:02}-{t:02}")
}

fn serie_xml(s: &Serie, beginn: Datum) -> Erg<String> {
    let tage = |t: &[usize]| t.iter().filter_map(|t| TAGE.get(*t).copied()).collect::<Vec<_>>().join(" ");
    let alle = |n: &u32| format!("<t:Interval>{n}</t:Interval>");
    let muster = match &s.takt {
        Takt::Tage(n) => format!("<t:DailyRecurrence>{}</t:DailyRecurrence>", alle(n)),
        Takt::Wochen(n, t) => {
            format!("<t:WeeklyRecurrence>{}<t:DaysOfWeek>{}</t:DaysOfWeek></t:WeeklyRecurrence>", alle(n), tage(t))
        }
        Takt::Monate(n, t) => {
            format!("<t:AbsoluteMonthlyRecurrence>{}<t:DayOfMonth>{t}</t:DayOfMonth></t:AbsoluteMonthlyRecurrence>", alle(n))
        }
        Takt::Jahre(m, t) => format!(
            "<t:AbsoluteYearlyRecurrence><t:DayOfMonth>{t}</t:DayOfMonth><t:Month>{}</t:Month></t:AbsoluteYearlyRecurrence>",
            MONATE.get((*m as usize).wrapping_sub(1)).unwrap_or(&"January")
        ),
        Takt::MonateAm(..) | Takt::Anders => return Err(Fehler::Fehlt(t!("So eine Serie legt die App nicht an.").into())),
    };
    let ab = format!("<t:StartDate>{}</t:StartDate>", tag_xml(beginn));
    let ende = match s.ende {
        Ende::Nie => format!("<t:NoEndRecurrence>{ab}</t:NoEndRecurrence>"),
        Ende::Am(d) => format!("<t:EndDateRecurrence>{ab}<t:EndDate>{}</t:EndDate></t:EndDateRecurrence>", tag_xml(d)),
        Ende::Nach(n) => {
            format!("<t:NumberedRecurrence>{ab}<t:NumberOfOccurrences>{n}</t:NumberOfOccurrences></t:NumberedRecurrence>")
        }
    };
    Ok(format!("<t:Recurrence>{muster}{ende}</t:Recurrence>"))
}

/// Leer, wenn niemand diese Rolle hat. Eine leere Liste erlaubt das Schema nicht.
fn gaeste_xml(p: &Planung, rolle: Rolle, element: &str) -> String {
    let einer = |g: &Gast| {
        let name = if g.wer.name.is_empty() { String::new() } else { format!("<t:Name>{}</t:Name>", sicher(&g.wer.name)) };
        // Ohne @ ist es ein interner Pfad von Exchange, das muss dabeistehen.
        let art = if g.wer.adresse.contains('@') { "" } else { "<t:RoutingType>EX</t:RoutingType>" };
        format!(
            "<t:Attendee><t:Mailbox>{name}<t:EmailAddress>{}</t:EmailAddress>{art}</t:Mailbox></t:Attendee>",
            sicher(&g.wer.adresse)
        )
    };
    let alle: String = p.gaeste.iter().filter(|g| g.rolle == rolle).map(einer).collect();
    if alle.is_empty() { alle } else { format!("<t:{element}>{alle}</t:{element}>") }
}

fn lage_xml(l: Lage) -> &'static str {
    LAGEN.iter().find(|(x, _)| *x == l).map_or("Busy", |(_, t)| t)
}

/// Beginn, Ende und die Zone dazu. Exchange rechnet Serien und ganze Tage in dieser Zone, auch über
/// die Zeitumstellung hinweg.
struct Wann {
    von: String,
    bis: String,
    ab_zone: String,
    bis_zone: String,
}

fn wann(von: Zeit, bis: Zeit, zone: Zone) -> Wann {
    let name = sicher(&zeit::zonenname());
    Wann {
        von: format!("<t:Start>{}</t:Start>", von.als_utc(zone)),
        bis: format!("<t:End>{}</t:End>", bis.als_utc(zone)),
        ab_zone: format!(r#"<t:StartTimeZone Id="{name}"/>"#),
        bis_zone: format!(r#"<t:EndTimeZone Id="{name}"/>"#),
    }
}

fn termin_xml(p: &Planung, zone: Zone) -> Erg<String> {
    let w = wann(p.von, p.bis, zone);
    let text = if p.text.is_empty() { String::new() } else { format!(r#"<t:Body BodyType="Text">{}</t:Body>"#, sicher(&p.text)) };
    let privat = if p.privat { "<t:Sensitivity>Private</t:Sensitivity>" } else { "" };
    let vorher =
        p.erinnerung.map_or(String::new(), |m| format!("<t:ReminderMinutesBeforeStart>{m}</t:ReminderMinutesBeforeStart>"));
    let leute: String = LISTEN.iter().map(|(r, e)| gaeste_xml(p, *r, e)).collect();
    let serie = p.serie.as_ref().map(|s| serie_xml(s, p.von.tag)).transpose()?.unwrap_or_default();
    Ok(format!(
        "<t:CalendarItem><t:Subject>{}</t:Subject>{privat}{text}<t:ReminderIsSet>{}</t:ReminderIsSet>{vorher}{}{}<t:IsAllDayEvent>{}</t:IsAllDayEvent><t:LegacyFreeBusyStatus>{}</t:LegacyFreeBusyStatus><t:Location>{}</t:Location>{leute}{serie}{}{}</t:CalendarItem>",
        sicher(p.titel.trim()),
        p.erinnerung.is_some(),
        w.von,
        w.bis,
        p.ganztags,
        lage_xml(p.zeigen),
        sicher(p.ort.trim()),
        w.ab_zone,
        w.bis_zone,
    ))
}

/// Nur, was sich geändert hat. So bleibt alles andere, wie es ist, auch die Gestaltung im Text.
fn aenderungen(v: &Planung, n: &Planung, zone: Zone) -> Erg<String> {
    let mut aus = String::new();
    let mut setzen = |feld: &str, inhalt: &str| {
        aus.push_str(&format!(
            r#"<t:SetItemField><t:FieldURI FieldURI="{feld}"/><t:CalendarItem>{inhalt}</t:CalendarItem></t:SetItemField>"#
        ));
    };
    if v.titel != n.titel {
        setzen("item:Subject", &format!("<t:Subject>{}</t:Subject>", sicher(n.titel.trim())));
    }
    if v.privat != n.privat {
        let wie = if n.privat { "Private" } else { "Normal" };
        setzen("item:Sensitivity", &format!("<t:Sensitivity>{wie}</t:Sensitivity>"));
    }
    if v.text != n.text {
        setzen("item:Body", &format!(r#"<t:Body BodyType="Text">{}</t:Body>"#, sicher(&n.text)));
    }
    if v.erinnerung != n.erinnerung {
        setzen("item:ReminderIsSet", &format!("<t:ReminderIsSet>{}</t:ReminderIsSet>", n.erinnerung.is_some()));
        if let Some(m) = n.erinnerung {
            setzen(
                "item:ReminderMinutesBeforeStart",
                &format!("<t:ReminderMinutesBeforeStart>{m}</t:ReminderMinutesBeforeStart>"),
            );
        }
    }
    let zeit_neu = (v.von, v.bis, v.ganztags) != (n.von, n.bis, n.ganztags);
    let serie_neu = n.serie.as_ref().filter(|_| n.takt_neu(v));
    let w = wann(n.von, n.bis, zone);
    if zeit_neu {
        setzen("calendar:Start", &w.von);
        setzen("calendar:End", &w.bis);
    }
    if v.ganztags != n.ganztags {
        setzen("calendar:IsAllDayEvent", &format!("<t:IsAllDayEvent>{}</t:IsAllDayEvent>", n.ganztags));
    }
    if v.zeigen != n.zeigen {
        setzen(
            "calendar:LegacyFreeBusyStatus",
            &format!("<t:LegacyFreeBusyStatus>{}</t:LegacyFreeBusyStatus>", lage_xml(n.zeigen)),
        );
    }
    if v.ort != n.ort {
        setzen("calendar:Location", &format!("<t:Location>{}</t:Location>", sicher(n.ort.trim())));
    }
    if let Some(s) = serie_neu {
        setzen("calendar:Recurrence", &serie_xml(s, n.von.tag)?);
    }
    if zeit_neu || serie_neu.is_some() {
        setzen("calendar:StartTimeZone", &w.ab_zone);
        setzen("calendar:EndTimeZone", &w.bis_zone);
    }
    for (rolle, element) in LISTEN.iter().filter(|(r, _)| !v.gaeste_gleich(n, *r)) {
        match gaeste_xml(n, *rolle, element) {
            leer if leer.is_empty() => aus.push_str(&format!(
                r#"<t:DeleteItemField><t:FieldURI FieldURI="calendar:{element}"/></t:DeleteItemField>"#
            )),
            liste => aus.push_str(&format!(
                r#"<t:SetItemField><t:FieldURI FieldURI="calendar:{element}"/><t:CalendarItem>{liste}</t:CalendarItem></t:SetItemField>"#
            )),
        }
    }
    Ok(aus)
}

fn koerper(text: &str) -> String {
    let text = text.trim();
    if text.is_empty() { String::new() } else { format!(r#"<t:Body BodyType="Text">{}</t:Body>"#, sicher(text)) }
}

impl Ews {
    fn frisch(&mut self, kennung: &str) -> Erg<Frisch> {
        let form = felder(&[
            "item:Subject",
            "item:Sensitivity",
            "item:Body",
            "item:EffectiveRights",
            "item:ReminderIsSet",
            "item:ReminderMinutesBeforeStart",
            "calendar:Start",
            "calendar:End",
            "calendar:IsAllDayEvent",
            "calendar:LegacyFreeBusyStatus",
            "calendar:Location",
            "calendar:IsMeeting",
            "calendar:IsCancelled",
            "calendar:CalendarItemType",
            "calendar:MyResponseType",
            "calendar:Organizer",
            "calendar:RequiredAttendees",
            "calendar:OptionalAttendees",
            "calendar:Resources",
            "calendar:Recurrence",
        ]);
        let k = self.fragen(
            Befehl::GetItem,
            "",
            &format!(
                "<m:ItemShape><t:BaseShape>IdOnly</t:BaseShape><t:BodyType>Text</t:BodyType><t:AdditionalProperties>{form}</t:AdditionalProperties></m:ItemShape><m:ItemIds>{kennung}</m:ItemIds>"
            ),
        )?;
        k.alle("GetItemResponseMessage").into_iter().try_for_each(pruefen).map_err(deutsch)?;
        let liste = k.alle("CalendarItem");
        let t = liste.first().ok_or_else(weg)?;
        let zone = self.zone;
        let ganztags = t.wahr("IsAllDayEvent");
        let zeit = |n| {
            let z = match ganztags {
                true => ganzer_tag(t.wert(&[n]), zone).map(|d| Zeit::neu(d, 0)),
                false => lokal(t.wert(&[n]), zone),
            };
            z.ok_or_else(|| Fehler::Antwort(t!("ein Termin ohne Uhrzeit").into()))
        };
        let gaeste = LISTEN
            .iter()
            .flat_map(|(rolle, element)| {
                let liste = t.kind(element).map_or(&[][..], |l| &l.kinder);
                liste.iter().filter(|a| a.wert(&["ResponseType"]) != "Organizer").map(|a| Gast {
                    wer: wer(a),
                    rolle: *rolle,
                    zusage: zusage(a.wert(&["ResponseType"])),
                })
            })
            .collect();
        let kennung = t.kind("ItemId").ok_or_else(weg)?;
        let meine = t.wert(&["MyResponseType"]);
        // Sagt der Server nichts dazu, entscheidet er eben erst beim Schreiben.
        let darf = |was: &str| t.wert(&["EffectiveRights", was]) != "false";
        let plan = Planung {
            // Im Formular fallen Leerzeichen am Rand weg. Blieben sie hier, sähe das wie eine Änderung aus und ginge an alle Gäste.
            titel: t.wert(&["Subject"]).trim().into(),
            ort: t.wert(&["Location"]).trim().into(),
            text: t.wert(&["Body"]).replace("\r\n", "\n").trim_end().into(),
            von: zeit("Start")?,
            bis: zeit("End")?,
            ganztags,
            gaeste,
            zeigen: LAGEN.iter().find(|(_, n)| *n == t.wert(&["LegacyFreeBusyStatus"])).map_or(Lage::Beschaeftigt, |(l, _)| *l),
            erinnerung: t.wahr("ReminderIsSet").then(|| t.wert(&["ReminderMinutesBeforeStart"]).trim().parse().unwrap_or(0)),
            privat: t.wert(&["Sensitivity"]) == "Private",
            serie: t.kind("Recurrence").and_then(|r| serie_lesen(r, zone)),
            kalender: 0,
            wo: String::new(),
        };
        Ok(Frisch {
            id: kennung.attribut("Id").into(),
            stand: kennung.attribut("ChangeKey").into(),
            details: Details {
                plan,
                organisator: t.kind("Organizer").map(wer).filter(|w| !w.text().is_empty()),
                ich_leite: !t.wahr("IsMeeting") || meine == "Organizer",
                meine: zusage(meine),
                abgesagt: t.wahr("IsCancelled"),
                darf_aendern: darf("Modify"),
                darf_loeschen: darf("Delete"),
                nur_lesen: None,
                in_den_korb: true,
                in_serie: !matches!(t.wert(&["CalendarItemType"]), "" | "Single"),
            },
        })
    }

    /// Der Termin zu einer Einladung oder Absage. Exchange trägt ihn schon beim Ankommen in den Kalender ein.
    /// Kommt er nicht, ist die Mail trotzdem zu lesen.
    pub(super) fn einladung(&mut self, mail: &str) -> Option<Einladung> {
        let form = felder(&["meeting:AssociatedCalendarItemId"]);
        let innen = format!(
            "<m:ItemShape><t:BaseShape>IdOnly</t:BaseShape><t:AdditionalProperties>{form}</t:AdditionalProperties></m:ItemShape><m:ItemIds>{}</m:ItemIds>",
            eins(mail)
        );
        let k = self.fragen(Befehl::GetItem, "", &innen).ok()?;
        let id = k.alle("AssociatedCalendarItemId").first()?.attribut("Id").to_string();
        let f = self.frisch(&eins(&id)).ok()?;
        Some(f.details.einladung(id))
    }

    /// Der Termin selbst oder die Serie, zu der er gehört.
    fn gemeint(&mut self, id: &str, umfang: Umfang) -> Erg<Frisch> {
        self.frisch(&if umfang == Umfang::Alle { serie_zu(id) } else { eins(id) })
    }

    pub(super) fn termin_holen(&mut self, id: &str) -> Erg<Details> {
        let mut d = self.frisch(&eins(id))?.details;
        if d.in_serie && d.plan.serie.is_none() {
            // Das Muster steht nur an der Serie. Kommt es nicht, ist der Termin trotzdem zu lesen.
            d.plan.serie = self.frisch(&serie_zu(id)).ok().and_then(|f| f.details.plan.serie);
        }
        Ok(d)
    }

    fn schreiben(&mut self, was: Befehl, attribute: &str, innen: &str) -> Erg<()> {
        let k = self.fragen(was, attribute, innen).map_err(ungewiss)?;
        let antworten = k.alle(&format!("{}ResponseMessage", was.name()));
        if antworten.is_empty() {
            return Err(ungewiss(Fehler::Antwort(t!("nichts zum Termin").into())));
        }
        antworten.into_iter().try_for_each(pruefen).map_err(ungewiss)
    }

    pub(super) fn termin_aendern(&mut self, was: &Tun) -> Erg<()> {
        match was {
            Tun::Anlegen(p) => {
                let an = if p.versand(None) == Versand::Niemand { "SendToNone" } else { "SendToAllAndSaveCopy" };
                let innen = format!(
                    "<m:SavedItemFolderId>{}</m:SavedItemFolderId><m:Items>{}</m:Items>",
                    if p.wo.is_empty() { self.stamm("calendar") } else { stamm_in(Some(&p.wo), "calendar") },
                    termin_xml(p, self.zone)?
                );
                let r = self.schreiben(Befehl::CreateItem, &format!(r#" SendMeetingInvitations="{an}""#), &innen);
                let zu = |f: &Fehler| match f {
                    Fehler::Fehlt(t) => t == t!(KEIN_RECHT) || *f == weg(),
                    Fehler::Abgelehnt(code, _) => code == "ErrorFolderNotFound",
                    _ => false,
                };
                r.map_err(|f| if !p.wo.is_empty() && zu(&f) { nicht_dort() } else { f })
            }
            Tun::Aendern { id, umfang, vorher, neu } => {
                let mut f = self.gemeint(id, Umfang::Dieser)?;
                if !f.details.plan.kern_gleich(vorher) {
                    return Err(geaendert());
                }
                let (mut alt, mut neu) = ((**vorher).clone(), (**neu).clone());
                if *umfang == Umfang::Alle {
                    f = self.gemeint(id, Umfang::Alle)?;
                    auf_serie(&mut alt, &mut neu, &f.details.plan)?;
                }
                // Wer die Gäste ändert, schickt die ganze Liste. Kam inzwischen jemand dazu, wäre er wieder ausgeladen.
                let dort = &f.details.plan;
                if LISTEN.iter().any(|(r, _)| !alt.gaeste_gleich(&neu, *r) && !alt.gaeste_gleich(dort, *r)) {
                    return Err(geaendert());
                }
                let an = match neu.versand(Some(&alt)) {
                    Versand::Niemand => "SendToNone",
                    Versand::Geaenderte => "SendToChangedAndSaveCopy",
                    Versand::Alle => "SendToAllAndSaveCopy",
                };
                let felder = aenderungen(&alt, &neu, self.zone)?;
                if felder.is_empty() {
                    return Ok(());
                }
                let innen = format!(
                    "<m:ItemChanges><t:ItemChange>{}<t:Updates>{felder}</t:Updates></t:ItemChange></m:ItemChanges>",
                    f.kennung("ItemId")
                );
                let wie = format!(
                    r#" MessageDisposition="SaveOnly" ConflictResolution="NeverOverwrite" SendMeetingInvitationsOrCancellations="{an}""#
                );
                self.schreiben(Befehl::UpdateItem, &wie, &innen)
            }
            Tun::Loeschen { id, umfang, absagen } => {
                let f = self.gemeint(id, *umfang)?;
                // Sonst verschwände der Termin, und die Gäste erführen es nicht.
                if !*absagen && f.details.ich_leite && !f.details.plan.gaeste.is_empty() {
                    return Err(geaendert());
                }
                let an = if *absagen { "SendToAllAndSaveCopy" } else { "SendToNone" };
                self.schreiben(
                    Befehl::DeleteItem,
                    &format!(r#" DeleteType="MoveToDeletedItems" SendMeetingCancellations="{an}""#),
                    &format!("<m:ItemIds>{}</m:ItemIds>", f.kennung("ItemId")),
                )
            }
            Tun::Antworten { id, umfang, zusage, text, vorschlag } => {
                let f = self.gemeint(id, *umfang)?;
                let art = match zusage {
                    Zusage::Ja => "AcceptItem",
                    Zusage::Vorbehalt => "TentativelyAcceptItem",
                    Zusage::Nein => "DeclineItem",
                    Zusage::Offen => return Err(Fehler::Fehlt(t!("Eine Antwort lässt sich nicht zurücknehmen.").into())),
                };
                let text = koerper(text);
                let zone = self.zone;
                let zeit = vorschlag.map_or(String::new(), |(von, bis)| {
                    let (a, b) = (von.als_utc(zone), bis.als_utc(zone));
                    format!("<t:ProposedStart>{a}</t:ProposedStart><t:ProposedEnd>{b}</t:ProposedEnd>")
                });
                self.schreiben(
                    Befehl::CreateItem,
                    r#" MessageDisposition="SendAndSaveCopy""#,
                    &format!("<m:Items><t:{art}>{text}{}{zeit}</t:{art}></m:Items>", f.kennung("ReferenceItemId")),
                )
            }
            Tun::Weiterleiten { id, an, text } => {
                let f = self.gemeint(id, Umfang::Dieser)?;
                let an: String =
                    an.iter().map(|a| format!("<t:Mailbox><t:EmailAddress>{}</t:EmailAddress></t:Mailbox>", sicher(a))).collect();
                let text = text.trim();
                let text = if text.is_empty() {
                    String::new()
                } else {
                    format!(r#"<t:NewBodyContent BodyType="Text">{}</t:NewBodyContent>"#, sicher(text))
                };
                let innen = format!(
                    "<m:Items><t:ForwardItem><t:ToRecipients>{an}</t:ToRecipients>{}{text}</t:ForwardItem></m:Items>",
                    f.kennung("ReferenceItemId")
                );
                self.schreiben(Befehl::CreateItem, r#" MessageDisposition="SendAndSaveCopy""#, &innen)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Server,
        netz::probe::{Band, Gefragt},
        speicher::einfach,
        termin::{andere_uhrzeit, anderer_tag},
        zeit::berlin,
    };
    use deskpulse_kern::serie::Art;

    fn ews(antworten: &[&str]) -> (Ews, Gefragt) {
        let h = |i: &&str| (200, format!(r#"<s:Envelope xmlns:s="s"><s:Body xmlns:m="m" xmlns:t="t">{i}</s:Body></s:Envelope>"#));
        let a: Vec<_> = antworten.iter().map(h).collect();
        let (b, g) = Band::neu(&a.iter().map(|(s, a)| (*s, a.as_str())).collect::<Vec<_>>());
        (Ews::neu(b, "", berlin), g)
    }

    fn d(m: u32, t: u32) -> Datum {
        Datum::neu(2026, m, t).unwrap()
    }

    #[test]
    fn einladung_in_der_mail() {
        let mail = |art: &str| {
            format!(
                r#"<m:GetItemResponseMessage ResponseClass="Success"><m:Items><t:{art}><t:Body BodyType="Text">Kommst du?</t:Body></t:{art}></m:Items></m:GetItemResponseMessage>"#
            )
        };
        let zu = r#"<m:GetItemResponseMessage ResponseClass="Success"><m:Items><t:MeetingRequest><t:AssociatedCalendarItemId Id="T1" ChangeKey="K"/></t:MeetingRequest></m:Items></m:GetItemResponseMessage>"#;
        let termin = da(
            "T1",
            "2026-12-28T09:00:00Z",
            "2026-12-28T10:00:00Z",
            "<t:IsMeeting>true</t:IsMeeting><t:MyResponseType>NoResponseReceived</t:MyResponseType>",
        );
        let ohne = mail("MeetingRequest");
        let (mut e, g) =
            ews(&[&mail("MeetingRequest"), zu, &termin, &ohne, &schlecht("GetItem", "ErrorItemNotFound"), &mail("Message")]);
        let x = e.mail("M").unwrap().einladung.unwrap();
        assert_eq!((x.termin.as_str(), x.ort.as_str(), x.meine, x.abgesagt), ("T1", "Elbe", Zusage::Offen, false));
        assert!(x.wann.ends_with("28. Dezember 2026, 10:00 bis 11:00"), "{}", x.wann);
        assert!(g.borrow()[1].contains(r#"FieldURI="meeting:AssociatedCalendarItemId""#));
        assert!(e.mail("M").unwrap().einladung.is_none(), "ohne Termin bleibt die Mail lesbar");
        assert!(e.mail("M").unwrap().einladung.is_none());
        assert_eq!(g.borrow().len(), 6, "bei gewöhnlichen Mails fragt niemand nach");
    }

    fn gut(was: &str) -> String {
        format!(
            r#"<m:{was}Response><m:ResponseMessages><m:{was}ResponseMessage ResponseClass="Success"><m:ResponseCode>NoError</m:ResponseCode></m:{was}ResponseMessage></m:ResponseMessages></m:{was}Response>"#
        )
    }

    fn schlecht(was: &str, code: &str) -> String {
        format!(
            r#"<m:{was}ResponseMessage ResponseClass="Error"><m:MessageText>x</m:MessageText><m:ResponseCode>{code}</m:ResponseCode></m:{was}ResponseMessage>"#
        )
    }

    fn da(id: &str, von: &str, bis: &str, mehr: &str) -> String {
        format!(
            r#"<m:GetItemResponseMessage ResponseClass="Success"><m:Items><t:CalendarItem><t:ItemId Id="{id}" ChangeKey="K&amp;{id}"/><t:Subject>Runde</t:Subject><t:Body BodyType="Text">Hallo&#xD;
du
</t:Body><t:ReminderIsSet>true</t:ReminderIsSet><t:ReminderMinutesBeforeStart>30</t:ReminderMinutesBeforeStart><t:Start>{von}</t:Start><t:End>{bis}</t:End><t:LegacyFreeBusyStatus>OOF</t:LegacyFreeBusyStatus><t:Location>Elbe</t:Location>{mehr}</t:CalendarItem></m:Items></m:GetItemResponseMessage>"#
        )
    }

    const GAESTE: &str = r#"<t:IsMeeting>true</t:IsMeeting><t:CalendarItemType>Single</t:CalendarItemType><t:MyResponseType>Organizer</t:MyResponseType><t:Organizer><t:Mailbox><t:Name>Pascal Beispiel</t:Name><t:EmailAddress>pascal@firma.example</t:EmailAddress></t:Mailbox></t:Organizer><t:RequiredAttendees><t:Attendee><t:Mailbox><t:Name>Pascal Beispiel</t:Name><t:EmailAddress>pascal@firma.example</t:EmailAddress></t:Mailbox><t:ResponseType>Organizer</t:ResponseType></t:Attendee><t:Attendee><t:Mailbox><t:Name>Jana Weber</t:Name><t:EmailAddress>jana@firma.example</t:EmailAddress></t:Mailbox><t:ResponseType>Accept</t:ResponseType></t:Attendee></t:RequiredAttendees><t:Resources><t:Attendee><t:Mailbox><t:Name>Elbe</t:Name><t:EmailAddress>elbe@firma.example</t:EmailAddress></t:Mailbox><t:ResponseType>Accept</t:ResponseType></t:Attendee></t:Resources>"#;

    /// Alle Elemente in `text` stehen in dieser Reihenfolge.
    fn der_reihe_nach(text: &str, elemente: &[&str]) {
        let mut ab = 0;
        for e in elemente {
            let i = text[ab..].find(&format!("<t:{e}")).unwrap_or_else(|| panic!("{e} fehlt oder steht falsch: {text}"));
            ab += i;
        }
    }

    #[test]
    fn anlegen_in_der_reihenfolge_des_schemas() {
        let (mut e, g) = ews(&[&gut("CreateItem"), &gut("CreateItem")]);
        let mut p = einfach("Plan & mehr", "Elbe", Zeit::neu(d(3, 25), 540), Zeit::neu(d(3, 25), 600));
        e.termin_tun(&Tun::Anlegen(p.clone().into())).unwrap();
        let f = g.borrow()[0].clone();
        assert!(f.contains(r#"SendMeetingInvitations="SendToNone""#) && !f.contains("Attendee") && !f.contains("Recurrence"));
        assert!(f.contains("<t:Subject>Plan &amp; mehr</t:Subject>") && f.contains("Id=\"calendar\""));
        p.text = "Bitte <pünktlich>".into();
        p.serie = Art::Woechentlich.serie(d(3, 25), 2, Some(d(6, 3))).ok();
        let gast = |n: &str, r| Gast::neu(Wer { name: n.into(), adresse: format!("{n}@firma.example") }, r);
        p.gaeste = vec![gast("elbe", Rolle::Raum), gast("tom", Rolle::Kann), gast("jana", Rolle::Muss)];
        e.termin_tun(&Tun::Anlegen(p.into())).unwrap();
        let f = &g.borrow()[1];
        assert!(f.contains(r#"SendMeetingInvitations="SendToAllAndSaveCopy""#));
        der_reihe_nach(
            f,
            &[
                "CalendarItem>",
                "Subject>",
                "Body ",
                "ReminderIsSet>",
                "ReminderMinutesBeforeStart>",
                "Start>",
                "End>",
                "IsAllDayEvent>",
                "LegacyFreeBusyStatus>",
                "Location>",
                "RequiredAttendees>",
                "OptionalAttendees>",
                "Resources>",
                "Recurrence>",
                "StartTimeZone ",
                "EndTimeZone ",
            ],
        );
        // Die Serie läuft über die Umstellung auf Sommerzeit, darum die Zone dazu.
        assert!(
            f.contains("<t:Start>2026-03-25T08:00:00Z</t:Start>")
                && f.contains(r#"<t:StartTimeZone Id="W. Europe Standard Time"/>"#)
        );
        assert!(f.contains("<t:WeeklyRecurrence><t:Interval>2</t:Interval><t:DaysOfWeek>Wednesday</t:DaysOfWeek></t:WeeklyRecurrence><t:EndDateRecurrence><t:StartDate>2026-03-25</t:StartDate><t:EndDate>2026-06-03</t:EndDate></t:EndDateRecurrence>"));
        assert!(f.contains("Bitte &lt;pünktlich&gt;"));
    }

    #[test]
    fn serien_hin_und_zurueck() {
        for (art, n, bis) in [
            (Art::Taeglich, 3, None),
            (Art::Arbeitstage, 1, Some(d(12, 1))),
            (Art::Woechentlich, 1, None),
            (Art::Monatlich, 2, None),
            (Art::Jaehrlich, 1, None),
        ] {
            let s = art.serie(d(10, 30), n, bis).unwrap();
            let x = serie_xml(&s, d(10, 30)).unwrap().replace("t:", "");
            let k = Knoten::lesen(&x).unwrap();
            assert_eq!(serie_lesen(k.kind("Recurrence").unwrap(), berlin), Some(s), "{x}");
        }
        let l = |x: &str| serie_lesen(Knoten::lesen(&format!("<R>{x}</R>")).unwrap().kind("R").unwrap(), berlin);
        let s = l(
            "<RelativeMonthlyRecurrence><Interval>1</Interval><DaysOfWeek>Friday</DaysOfWeek><DayOfWeekIndex>Last</DayOfWeekIndex></RelativeMonthlyRecurrence><NumberedRecurrence><StartDate>2026-01-01+01:00</StartDate><NumberOfOccurrences>4</NumberOfOccurrences></NumberedRecurrence>",
        );
        assert_eq!(s, Some(Serie { takt: Takt::MonateAm(1, 5, 4), ende: Ende::Nach(4) }));
        let s = l(
            "<WeeklyRecurrence><Interval>1</Interval><DaysOfWeek>Monday</DaysOfWeek></WeeklyRecurrence><EndDateRecurrence><EndDate>2026-06-22+02:00</EndDate></EndDateRecurrence>",
        );
        assert_eq!(s.unwrap().ende, Ende::Am(d(6, 22)));
        assert_eq!(l("<RelativeYearlyRecurrence/><NoEndRecurrence/>").unwrap().takt, Takt::Anders);
    }

    #[test]
    fn oeffnen() {
        let muster = r#"<t:CalendarItemType>RecurringMaster</t:CalendarItemType><t:Recurrence><t:DailyRecurrence><t:Interval>1</t:Interval></t:DailyRecurrence><t:NoEndRecurrence/></t:Recurrence>"#;
        let (mut e, g) = ews(&[
            &da("A", "2026-07-01T08:00:00Z", "2026-07-01T09:00:00Z", GAESTE),
            &da(
                "B",
                "2026-12-23T08:00:00Z",
                "2026-12-23T09:00:00Z",
                "<t:IsMeeting>true</t:IsMeeting><t:IsCancelled>true</t:IsCancelled><t:MyResponseType>NoResponseReceived</t:MyResponseType><t:CalendarItemType>Occurrence</t:CalendarItemType>",
            ),
            &da("S", "2026-12-01T08:00:00Z", "2026-12-01T09:00:00Z", muster),
            &schlecht("GetItem", "ErrorItemNotFound"),
        ]);
        let t = e.termin("A").unwrap();
        assert_eq!((t.plan.von, t.plan.text.as_str()), (Zeit::neu(d(7, 1), 600), "Hallo\ndu"));
        assert_eq!((t.plan.erinnerung, t.plan.zeigen, t.ich_leite, t.in_serie), (Some(30), Lage::Abwesend, true, false));
        let l: Vec<_> = t.plan.gaeste.iter().map(|g| (g.wer.text(), g.rolle, g.zusage)).collect();
        assert_eq!(l, [("Jana Weber", Rolle::Muss, Zusage::Ja), ("Elbe", Rolle::Raum, Zusage::Ja)], "ohne mich selbst");
        assert!(g.borrow()[0].contains("<t:BodyType>Text</t:BodyType>"));
        let t = e.termin("B").unwrap();
        assert!(!t.ich_leite && t.abgesagt && t.in_serie && t.meine == Zusage::Offen);
        assert_eq!(t.plan.serie.unwrap().text(), "Jeden Tag");
        assert!(g.borrow()[2].contains(r#"<t:RecurringMasterItemId OccurrenceId="B"/>"#));
        assert_eq!(e.termin("weg"), Err(weg()));
    }

    fn vorher(e: &mut Ews) -> Box<Planung> {
        Box::new(e.termin("A").unwrap().plan)
    }

    #[test]
    fn nur_die_aenderung_geht_hinaus() {
        let hier = da("A", "2026-12-23T08:00:00Z", "2026-12-23T09:00:00Z", GAESTE);
        let (mut e, g) = ews(&[&hier, &hier, &gut("UpdateItem"), &hier, &gut("UpdateItem"), &hier]);
        let v = vorher(&mut e);
        let mut n = v.clone();
        (n.von, n.bis) = (n.von.plus(60), n.bis.plus(60));
        n.gaeste.retain(|g| g.rolle != Rolle::Raum);
        let t = |neu: &Box<Planung>| Tun::Aendern { id: "A".into(), umfang: Umfang::Dieser, vorher: v.clone(), neu: neu.clone() };
        e.termin_tun(&t(&n)).unwrap();
        let f = g.borrow()[2].clone();
        assert!(f.contains(r#"<t:ItemId Id="A" ChangeKey="K&amp;A"/>"#), "mit dem frischen Stand");
        assert!(f.contains(r#"ConflictResolution="NeverOverwrite""#) && f.contains(r#"Cancellations="SendToAllAndSaveCopy""#));
        assert!(f.contains("<t:Start>2026-12-23T09:00:00Z</t:Start>") && f.contains("calendar:EndTimeZone"));
        assert!(f.contains(r#"<t:DeleteItemField><t:FieldURI FieldURI="calendar:Resources"/></t:DeleteItemField>"#));
        assert!(!f.contains("item:Subject") && !f.contains("item:Body") && !f.contains("RequiredAttendees"));
        // Nur für mich: niemand bekommt Post.
        let n = Box::new(Planung { erinnerung: None, ..(*v).clone() });
        e.termin_tun(&t(&n)).unwrap();
        assert!(g.borrow()[4].contains(r#"Cancellations="SendToNone""#) && !g.borrow()[4].contains("calendar:"));
        // Gar nichts geändert: nur nachgesehen.
        e.termin_tun(&t(&v)).unwrap();
        assert_eq!(g.borrow().len(), 6);
        // Privat geht auch niemanden sonst an.
        let n = Planung { privat: true, ..(*v).clone() };
        assert_eq!(n.versand(Some(&v)), Versand::Niemand);
        let felder = aenderungen(&v, &n, e.zone).unwrap();
        assert!(felder.contains("item:Sensitivity") && felder.contains(">Private<") && !felder.contains("item:Subject"));
        assert!(aenderungen(&n, &v, e.zone).unwrap().contains(">Normal<"));
        assert!(termin_xml(&n, e.zone).unwrap().contains("</t:Subject><t:Sensitivity>Private</t:Sensitivity>"));
        assert!(!termin_xml(&v, e.zone).unwrap().contains("Sensitivity"));
    }

    /// In Outlook kam ein Gast dazu, während der Termin hier offen war.
    #[test]
    fn neue_gaeste_gehen_nicht_verloren() {
        let hier = da("A", "2026-12-23T08:00:00Z", "2026-12-23T09:00:00Z", GAESTE);
        let jana =
            "<t:EmailAddress>jana@firma.example</t:EmailAddress></t:Mailbox><t:ResponseType>Accept</t:ResponseType></t:Attendee>";
        let tom = "<t:Attendee><t:Mailbox><t:EmailAddress>tom@firma.example</t:EmailAddress></t:Mailbox></t:Attendee>";
        let dort = da("A", "2026-12-23T08:00:00Z", "2026-12-23T09:00:00Z", &GAESTE.replace(jana, &format!("{jana}{tom}")));
        let ohne = da("A", "2026-12-23T08:00:00Z", "2026-12-23T09:00:00Z", "");
        let (mut e, g) = ews(&[&hier, &dort, &dort, &gut("UpdateItem"), &ohne, &hier]);
        let v = vorher(&mut e);
        let t = |neu: Planung| Tun::Aendern { id: "A".into(), umfang: Umfang::Dieser, vorher: v.clone(), neu: neu.into() };
        let mut mehr = (*v).clone();
        mehr.gaeste.push(Gast::neu(Wer { name: String::new(), adresse: "mia@firma.example".into() }, Rolle::Muss));
        assert_eq!(e.termin_tun(&t(mehr)), Err(geaendert()));
        assert_eq!(g.borrow().len(), 2, "nichts geschrieben");
        // Die Uhrzeit allein lässt die Gäste in Ruhe.
        e.termin_tun(&t(Planung { titel: "Neu".into(), ..(*v).clone() })).unwrap();
        assert!(!g.borrow()[3].contains("Attendee"));
        // Ohne Gäste geöffnet, inzwischen gibt es welche: nicht still löschen.
        assert!(vorher(&mut e).gaeste.is_empty());
        let weg = Tun::Loeschen { id: "A".into(), umfang: Umfang::Dieser, absagen: false };
        assert_eq!(e.termin_tun(&weg), Err(geaendert()));
        assert_eq!(g.borrow().len(), 6, "nichts gelöscht");
    }

    #[test]
    fn inzwischen_geaendert_schreibt_nicht() {
        let hier = da("A", "2026-12-23T08:00:00Z", "2026-12-23T09:00:00Z", "");
        let dort = da("A", "2026-12-23T10:00:00Z", "2026-12-23T11:00:00Z", "");
        let (mut e, g) = ews(&[&hier, &dort, &hier, &schlecht("UpdateItem", "ErrorIrresolvableConflict")]);
        let v = vorher(&mut e);
        let neu = Box::new(Planung { titel: "Neu".into(), ..(*v).clone() });
        let t = Tun::Aendern { id: "A".into(), umfang: Umfang::Dieser, vorher: v, neu };
        assert_eq!(e.termin_tun(&t), Err(geaendert()));
        assert_eq!(g.borrow().len(), 2, "nichts geschrieben");
        assert_eq!(e.termin_tun(&t), Err(geaendert()), "in der letzten Sekunde");
    }

    #[test]
    fn ganze_serie() {
        // Der Termin liegt im Winter, die Serie begann im Sommer.
        let einer =
            da("A", "2026-12-23T08:00:00Z", "2026-12-23T09:00:00Z", "<t:CalendarItemType>Occurrence</t:CalendarItemType>");
        let serie =
            da("S", "2026-07-01T07:00:00Z", "2026-07-01T08:00:00Z", "<t:CalendarItemType>RecurringMaster</t:CalendarItemType>");
        let (mut e, g) = ews(&[&einer, &serie, &einer, &serie, &gut("UpdateItem"), &einer, &serie, &serie, &gut("DeleteItem")]);
        let v = vorher(&mut e);
        let mut n = v.clone();
        n.von = n.von.plus(30);
        let t = |neu| Tun::Aendern { id: "A".into(), umfang: Umfang::Alle, vorher: v.clone(), neu };
        e.termin_tun(&t(n.clone())).unwrap();
        let f = g.borrow()[4].clone();
        assert!(f.contains(r#"<t:ItemId Id="S""#));
        assert!(
            f.contains("<t:Start>2026-07-01T07:30:00Z</t:Start>") && f.contains("<t:End>2026-07-01T08:00:00Z</t:End>"),
            "9:30 Uhr auch im Sommer: {f}"
        );
        n.von = n.von.plus(-1440);
        assert_eq!(e.termin_tun(&t(n)), Err(anderer_tag()));
        e.termin_tun(&Tun::Loeschen { id: "A".into(), umfang: Umfang::Alle, absagen: true }).unwrap();
        let f = &g.borrow()[8];
        assert!(f.contains(r#"DeleteType="MoveToDeletedItems" SendMeetingCancellations="SendToAllAndSaveCopy""#));
        assert!(f.contains(r#"<t:ItemId Id="S""#));
    }

    #[test]
    fn anderer_takt_gilt_fuer_die_serie() {
        let muster = "<t:CalendarItemType>RecurringMaster</t:CalendarItemType><t:Recurrence><t:WeeklyRecurrence><t:Interval>1</t:Interval><t:DaysOfWeek>Wednesday</t:DaysOfWeek></t:WeeklyRecurrence><t:NoEndRecurrence><t:StartDate>2026-12-02</t:StartDate></t:NoEndRecurrence></t:Recurrence>";
        let einer =
            da("A", "2026-12-23T08:00:00Z", "2026-12-23T09:00:00Z", "<t:CalendarItemType>Occurrence</t:CalendarItemType>");
        let serie = da("S", "2026-12-02T08:00:00Z", "2026-12-02T09:00:00Z", muster);
        let (mut e, g) = ews(&[&einer, &serie, &einer, &serie, &gut("UpdateItem")]);
        let v = vorher(&mut e);
        // Aus „jeden Mittwoch“ wird jeder zweite Donnerstag, vom 24. Dezember aus gesehen.
        let tag = v.von.tag + 1;
        let neu = Planung {
            von: v.von.plus(1440),
            bis: v.bis.plus(1440),
            serie: Art::Woechentlich.serie(tag, 2, None).ok(),
            ..(*v).clone()
        };
        e.termin_tun(&Tun::Aendern { id: "A".into(), umfang: Umfang::Alle, vorher: v, neu: neu.into() }).unwrap();
        let f = &g.borrow()[4];
        assert!(f.contains(r#"<t:ItemId Id="S""#));
        assert!(f.contains("<t:Interval>2</t:Interval><t:DaysOfWeek>Thursday</t:DaysOfWeek>"), "{f}");
        assert!(f.contains("<t:StartDate>2026-12-10</t:StartDate>") && f.contains("<t:Start>2026-12-10T08:00:00Z"), "{f}");
    }

    #[test]
    fn im_geteilten_kalender() {
        let nein = schlecht("CreateItem", "ErrorAccessDenied");
        let (mut e, g) = ews(&[&gut("CreateItem"), &nein]);
        let tag = d(12, 23);
        let p = Planung { wo: "support@firma.example".into(), ..einfach("Dienst", "", Zeit::neu(tag, 600), Zeit::neu(tag, 660)) };
        e.termin_tun(&Tun::Anlegen(p.clone().into())).unwrap();
        assert!(g.borrow()[0].contains(
            r#"<m:SavedItemFolderId><t:DistinguishedFolderId Id="calendar"><t:Mailbox><t:EmailAddress>support@firma.example<"#
        ));
        assert_eq!(e.termin_tun(&Tun::Anlegen(p.into())), Err(nicht_dort()));
    }

    #[test]
    fn verlegter_termin_verschiebt_die_serie_nicht() {
        let einer = da("A", "2026-12-23T13:00:00Z", "2026-12-23T14:00:00Z", "<t:CalendarItemType>Exception</t:CalendarItemType>");
        let serie =
            da("S", "2026-07-01T07:00:00Z", "2026-07-01T08:00:00Z", "<t:CalendarItemType>RecurringMaster</t:CalendarItemType>");
        let (mut e, g) = ews(&[&einer, &serie, &einer, &serie, &einer, &serie, &gut("UpdateItem")]);
        let v = vorher(&mut e);
        let t = |neu: Planung| Tun::Aendern { id: "A".into(), umfang: Umfang::Alle, vorher: v.clone(), neu: neu.into() };
        assert_eq!(e.termin_tun(&t(Planung { bis: v.bis.plus(30), ..(*v).clone() })), Err(andere_uhrzeit()));
        assert_eq!(g.borrow().len(), 4, "nichts geschrieben");
        // Der Titel darf für alle anders werden, die Uhrzeiten bleiben.
        e.termin_tun(&t(Planung { titel: "Neu".into(), ..(*v).clone() })).unwrap();
        assert!(!g.borrow()[6].contains("<t:Start>"));
    }

    #[test]
    fn ganzer_tag_bleibt_ein_ganzer_tag() {
        let (mut e, g) = ews(&[
            &gut("CreateItem"),
            &da("G", "2026-06-30T22:00:00Z", "2026-07-02T22:00:00Z", "<t:IsAllDayEvent>true</t:IsAllDayEvent>"),
        ]);
        let p = einfach("Urlaub", "", Zeit::neu(d(7, 1), 0), Zeit::neu(d(7, 3), 0));
        e.termin_tun(&Tun::Anlegen(p.clone().into())).unwrap();
        let f = &g.borrow()[0].clone();
        assert!(f.contains("<t:Start>2026-06-30T22:00:00Z</t:Start><t:End>2026-07-02T22:00:00Z</t:End><t:IsAllDayEvent>true<"));
        let t = e.termin("G").unwrap().plan;
        assert_eq!((t.von, t.bis, t.ganztags), (p.von, p.bis, true));
    }

    #[test]
    fn antworten() {
        let hier = da("A", "2026-12-23T08:00:00Z", "2026-12-23T09:00:00Z", "");
        let (mut e, g) = ews(&[
            &hier,
            &gut("CreateItem"),
            &hier,
            &gut("CreateItem"),
            &hier,
            &schlecht("CreateItem", "ErrorCalendarIsCancelledForAccept"),
        ]);
        let t = |zusage, text: &str| Tun::Antworten {
            id: "A".into(),
            umfang: Umfang::Dieser,
            zusage,
            text: text.into(),
            vorschlag: None,
        };
        e.termin_tun(&t(Zusage::Nein, "Bin <weg>")).unwrap();
        assert!(g.borrow()[1].contains(r#"MessageDisposition="SendAndSaveCopy"><m:Items><t:DeclineItem><t:Body BodyType="Text">Bin &lt;weg&gt;</t:Body><t:ReferenceItemId Id="A" ChangeKey="K&amp;A"/></t:DeclineItem></m:Items>"#));
        e.termin_tun(&t(Zusage::Vorbehalt, " ")).unwrap();
        assert!(g.borrow()[3].contains("<t:TentativelyAcceptItem><t:ReferenceItemId"));
        assert_eq!(e.termin_tun(&t(Zusage::Ja, "")), Err(Fehler::Fehlt("Der Termin wurde abgesagt.".into())));
    }

    #[test]
    fn andere_zeit_und_weiterleiten() {
        let hier = da("A", "2026-12-23T08:00:00Z", "2026-12-23T09:00:00Z", "");
        let (mut e, g) = ews(&[&hier, &gut("CreateItem"), &hier, &gut("CreateItem")]);
        let vorschlag = Some((Zeit::neu(d(12, 24), 600), Zeit::neu(d(12, 24), 660)));
        let (id, umfang, zusage) = ("A".to_string(), Umfang::Dieser, Zusage::Vorbehalt);
        e.termin_tun(&Tun::Antworten { id: id.clone(), umfang, zusage, text: String::new(), vorschlag }).unwrap();
        assert!(g.borrow()[1].contains(
            r#"<t:ReferenceItemId Id="A" ChangeKey="K&amp;A"/><t:ProposedStart>2026-12-24T09:00:00Z</t:ProposedStart><t:ProposedEnd>2026-12-24T10:00:00Z<"#
        ));
        e.termin_tun(&Tun::Weiterleiten { id, an: vec!["mia@example.org".into()], text: "Magst du?".into() }).unwrap();
        assert!(g.borrow()[3].contains(
            r#"<t:ForwardItem><t:ToRecipients><t:Mailbox><t:EmailAddress>mia@example.org</t:EmailAddress></t:Mailbox></t:ToRecipients><t:ReferenceItemId Id="A" ChangeKey="K&amp;A"/><t:NewBodyContent BodyType="Text">Magst du?<"#
        ));
    }

    #[test]
    fn abgebrochen_heisst_ungewiss() {
        let p = einfach("x", "", Zeit::neu(d(7, 1), 0), Zeit::neu(d(7, 1), 60));
        let (mut e, _) = ews(&[]);
        let f = e.termin_tun(&Tun::Anlegen(p.clone().into())).unwrap_err().text();
        assert!(f.contains("Vielleicht ist es trotzdem angekommen"), "{f}");
        let (mut e, _) = ews(&["<m:X/>"]);
        assert!(matches!(e.termin_tun(&Tun::Anlegen(p.into())), Err(Fehler::Netz(_))), "ohne Bestätigung gilt es nicht");
        // Beim bloßen Nachsehen ist nichts ungewiss.
        let (mut e, _) = ews(&[]);
        assert!(!e.termin("A").unwrap_err().text().contains("Vielleicht"));
    }

    #[test]
    fn rechte_in_fremden_kalendern() {
        let termin = |rechte: &str| {
            format!(
                r#"<m:GetItemResponseMessage ResponseClass="Success"><m:Items><t:CalendarItem><t:ItemId Id="T" ChangeKey="S"/><t:Subject>Bereitschaft</t:Subject>{rechte}<t:Start>2026-12-24T08:00:00Z</t:Start><t:End>2026-12-24T09:00:00Z</t:End></t:CalendarItem></m:Items></m:GetItemResponseMessage>"#
            )
        };
        let nur =
            "<t:EffectiveRights><t:Delete>false</t:Delete><t:Modify>true</t:Modify><t:Read>true</t:Read></t:EffectiveRights>";
        let (mut e, g) = ews(&[&termin(nur), &termin("")]);
        let d = e.termin("T").unwrap();
        assert_eq!((d.darf_aendern, d.darf_loeschen), (true, false));
        assert!(g.borrow()[0].contains("item:EffectiveRights"));
        let d = e.termin("T").unwrap();
        assert_eq!((d.darf_aendern, d.darf_loeschen), (true, true));
    }
}
