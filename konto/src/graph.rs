//! Microsoft Graph, für Outlook.com und Microsoft 365. Angemeldet wird im Browser, siehe `ausweis`.
//! Anders als über IMAP muss niemand vorher etwas erlauben, und Kalender und Kontakte gehen auch.

mod kalender;
mod sachen;
mod schreiben;

use crate::{
    Abwesend, Aufgabe, AufgabeTat, Brief, Eintrag, Erg, Fehler, Kontakt, KontaktTat, Kopf, Meldung, Ordner, Person, Raum, Regeln,
    Server, Spanne, Stueck, Treffer, Wache, Zweite,
    ausweis::{self, Bei},
    baum,
    ews::{BILDER, Horcht, bildart, wachen},
    netz::{Adresse, Anmeldung, Antwort, Frage, Geheim, Leitung, WinHttp},
    termin::{Details, Tun},
    tresor::Zugang,
    verzeichnis::Ich,
    zeit::{Zeit, Zone, heute, lokal},
};
use base64::prelude::*;
use deskpulse_kern::{
    datum::Datum,
    frei::{Lage, Zeitraum},
    html,
    mail::{Anhang, Art, Fahne, Filter, Inhalt, Reihe, Sortierung, Tat, Wer},
    schutz, suche, t, tf,
};
use serde_json::{Value, json};
use std::time::Duration;

/// So steht es in der Adresse eines Zugangs.
pub const GRAPH: &str = "graph://";
pub const RECHNER: &str = "graph.microsoft.com";
const ICH: &str = "/v1.0/me";
/// Mehr Fragen nimmt Graph nicht auf einmal.
const BUENDEL: usize = 20;
/// Sonst hieße eine Mail nach dem Verschieben anders.
const FEST: &str = "IdType=\"ImmutableId\"";
/// Was man zuletzt mit der Mail tat: 102 bis 104 heißt beantwortet oder weitergeleitet.
const VERB: &str = "Integer 0x1081";
/// Erst dann geht sie hinaus.
const SPAETER: &str = "SystemTime 0x3FEF";
const TAKT: Duration = Duration::from_secs(20);

const BEKANNT: [(&str, Art); 6] = [
    ("inbox", Art::Eingang),
    ("drafts", Art::Entwuerfe),
    ("sentitems", Art::Gesendet),
    ("archive", Art::Archiv),
    ("junkemail", Art::Junk),
    ("deleteditems", Art::Geloescht),
];

const KOPF: &str = "id,parentFolderId,from,subject,bodyPreview,receivedDateTime,lastModifiedDateTime,isRead,isDraft,flag,categories,hasAttachments,importance,conversationId";

fn text<'a>(v: &'a Value, name: &str) -> &'a str {
    v[name].as_str().unwrap_or("")
}

fn liste(v: &Value) -> &[Value] {
    v.as_array().map_or(&[], |a| a)
}

fn zahl(v: &Value, name: &str) -> usize {
    v[name].as_u64().unwrap_or(0) as usize
}

/// Für Adressen im Netz: alles außer Buchstaben und Ziffern als `%xx`.
fn maskiert(s: &str) -> String {
    let je =
        |b: u8| if b.is_ascii_alphanumeric() || b"-._~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") };
    s.bytes().map(je).collect()
}

fn person(v: &Value) -> Wer {
    let a = &v["emailAddress"];
    Wer { name: text(a, "name").into(), adresse: text(a, "address").into() }
}

fn leute(v: &Value) -> Vec<Wer> {
    liste(v).iter().map(person).collect()
}

/// Was Microsoft nicht wollte, in Worten.
fn grund(status: u32, v: &Value) -> Fehler {
    let f = &v["error"];
    let satz = match (text(f, "code"), status) {
        (_, 401) => return Fehler::Anmeldung,
        (_, 429 | 500..) => return Fehler::Netz(tf!("Der Server ist gerade nicht erreichbar ({status})."; status)),
        ("ErrorItemNotFound" | "ErrorFolderNotFound" | "itemNotFound", _) | (_, 404) => {
            t!("Das gibt es auf dem Server nicht mehr.")
        }
        ("ErrorSendAsDenied", _) => t!("Mit diesem Absender darfst du nicht senden."),
        ("ErrorQuotaExceeded", _) => t!("Dein Postfach ist voll."),
        ("ErrorMessageSizeExceeded" | "ErrorAttachmentSizeLimitExceeded", _) | (_, 413) => {
            t!("Das ist größer, als der Server erlaubt.")
        }
        ("ErrorFolderExists", _) => t!("Diesen Namen gibt es dort schon."),
        ("ErrorInvalidRecipients", _) => t!("Eine der Adressen stimmt nicht. Es ging nichts hinaus."),
        // Trifft vor allem neue Konten bei Outlook.com, wenn Microsoft sie für Spam hält.
        ("ErrorAccountSuspend" | "ErrorAccountSuspendShowTierUpgrade", _) => {
            t!("Microsoft lässt dein Konto gerade nichts senden. Öffne outlook.com im Browser und bestätige es dort.")
        }
        ("ErrorAccessDenied" | "accessDenied", _) => t!("Dafür fehlt dem Konto das Recht."),
        (code, _) => return Fehler::Abgelehnt(code.into(), text(f, "message").chars().take(300).collect()),
    };
    Fehler::Fehlt(satz.into())
}

fn weg() -> Fehler {
    Fehler::Fehlt(t!("Diese Mail gibt es nicht mehr.").into())
}

/// Zeigt bei jeder Frage den Zugriff vor, der gerade gilt. Er hält nur etwa eine Stunde.
struct MitAusweis {
    ausweis: Geheim,
    da: Option<(Geheim, WinHttp)>,
}

impl MitAusweis {
    fn los<T>(&mut self, mut was: impl FnMut(&mut WinHttp) -> Erg<T>) -> Erg<T> {
        for frisch in [false, true] {
            let z = ausweis::zugriff(Bei::Microsoft, &self.ausweis, frisch)?;
            if self.da.as_ref().is_none_or(|(alt, _)| alt.zeichen() != z.zeichen()) {
                let ziel = Adresse { host: RECHNER.into(), port: 443, tls: true, pfad: "/".into() };
                self.da = Some((z.clone(), WinHttp::neu(&ziel, Anmeldung::Kopf(z.mit("Bearer ")))?));
            }
            let Some((_, w)) = &mut self.da else { break };
            match was(w) {
                // Bei 401 hat der Server nichts getan, ein zweiter Versuch ist also ungefährlich.
                Err(Fehler::Anmeldung) if !frisch => {}
                r => return r,
            }
        }
        Err(Fehler::Anmeldung)
    }
}

impl Leitung for MitAusweis {
    fn senden(&mut self, frage: &Frage) -> Erg<Antwort> {
        self.los(|w| w.senden(frage))
    }

    fn laden(&mut self, frage: &Frage) -> Erg<(u32, Vec<u8>)> {
        self.los(|w| w.laden(frage))
    }

    fn verfahren(&self) -> &'static str {
        "OAuth"
    }
}

pub struct Graph {
    leitung: Box<dyn Leitung>,
    ausweis: Option<Geheim>,
    zone: Zone,
    ich: Ich,
    /// Die Kennungen der Ordner, die jedes Postfach hat.
    bekannt: Vec<(String, Art)>,
}

pub fn anmelden(z: &Zugang, zone: Zone) -> Erg<(Graph, Ich)> {
    let mut g = Graph::mit_ausweis(&z.geheim, zone);
    let ich = g.wer_bin_ich()?;
    // Ohne Postfach nützt die schönste Anmeldung nichts. Das soll schon beim Einrichten auffallen.
    g.frage(&format!("{ICH}/mailFolders/inbox?$select=id"))?;
    g.ich = ich.clone();
    Ok((g, ich))
}

impl Graph {
    pub fn neu(leitung: Box<dyn Leitung>, zone: Zone) -> Self {
        let ich = Ich { name: String::new(), adresse: String::new() };
        Self { leitung, ausweis: None, zone, ich, bekannt: vec![] }
    }

    fn mit_ausweis(ausweis: &Geheim, zone: Zone) -> Self {
        let mut g = Self::neu(Box::new(MitAusweis { ausweis: ausweis.clone(), da: None }), zone);
        g.ausweis = Some(ausweis.clone());
        g
    }

    fn wer_bin_ich(&mut self) -> Erg<Ich> {
        let v = self.frage(&format!("{ICH}?$select=displayName,mail,userPrincipalName"))?;
        let adresse = [text(&v, "mail"), text(&v, "userPrincipalName")].into_iter().find(|a| a.contains('@'));
        let adresse = adresse.ok_or_else(|| Fehler::Antwort(t!("keine Mailadresse zu diesem Konto").into()))?;
        let name = text(&v, "displayName").trim();
        Ok(Ich { name: if name.is_empty() { adresse } else { name }.into(), adresse: adresse.into() })
    }

    fn ruf(&mut self, verb: &str, pfad: &str, inhalt: Option<&Value>) -> Erg<Value> {
        let inhalt = inhalt.map(Value::to_string);
        let kopf = format!("Prefer: {FEST}\r\n");
        let frage = Frage {
            verb: Some(verb),
            pfad,
            inhalt: inhalt.as_deref().map(|i| ("application/json", i)),
            kopf: &kopf,
            ..Frage::default()
        };
        let a = self.leitung.senden(&frage)?;
        let v: Value = serde_json::from_str(&a.text).unwrap_or_default();
        if (200..300).contains(&a.status) { Ok(v) } else { Err(grund(a.status, &v)) }
    }

    fn frage(&mut self, pfad: &str) -> Erg<Value> {
        self.ruf("GET", pfad, None)
    }

    fn datei(&mut self, pfad: &str) -> Erg<Vec<u8>> {
        match self.leitung.laden(&Frage { pfad, ..Frage::default() })? {
            (200, d) => Ok(d),
            (s, d) => Err(grund(s, &serde_json::from_slice(&d).unwrap_or_default())),
        }
    }

    /// Alle Seiten einer Liste.
    fn alle(&mut self, pfad: &str) -> Erg<Vec<Value>> {
        let (mut aus, mut pfad) = (vec![], pfad.to_string());
        loop {
            let mut v = self.frage(&pfad)?;
            aus.extend(v["value"].as_array_mut().map(std::mem::take).unwrap_or_default());
            match naechste(&v)? {
                Some(p) if p != pfad => pfad = p,
                _ => return Ok(aus),
            }
        }
    }

    /// Viele Fragen in wenigen Anfragen, die Antworten in derselben Reihenfolge. Die Pfade beginnen mit `/me`.
    fn buendel(&mut self, fragen: &[(&str, String, Option<Value>)]) -> Erg<Vec<Erg<Value>>> {
        let mut aus: Vec<Erg<Value>> = vec![Err(Fehler::Antwort(t!("nichts zu dieser Frage").into())); fragen.len()];
        for (n, stueck) in fragen.chunks(BUENDEL).enumerate() {
            let mut offen: Vec<usize> = (0..stueck.len()).collect();
            for versuch in 0..4 {
                let je = |i: &usize| {
                    let (verb, url, inhalt) = &stueck[*i];
                    let mut f = json!({"id": i.to_string(), "method": verb, "url": url, "headers": {"Prefer": FEST}});
                    if let Some(w) = inhalt {
                        f["body"] = w.clone();
                        f["headers"]["Content-Type"] = json!("application/json");
                    }
                    f
                };
                let v = self.ruf("POST", "/v1.0/$batch", Some(&json!({"requests": offen.iter().map(je).collect::<Vec<_>>()})))?;
                let (mut noch, mut pause) = (vec![], 1);
                for a in liste(&v["responses"]) {
                    let Some(i) = text(a, "id").parse().ok().filter(|i: &usize| offen.contains(i)) else { continue };
                    let status = a["status"].as_u64().unwrap_or(0) as u32;
                    // Zu viel auf einmal. Diese Frage hat Microsoft noch nicht angefasst.
                    if status == 429 && versuch < 3 {
                        pause = pause.max(text(&a["headers"], "Retry-After").parse().unwrap_or(1));
                        noch.push(i);
                        continue;
                    }
                    let gut = (200..300).contains(&status);
                    aus[n * BUENDEL + i] = if gut { Ok(a["body"].clone()) } else { Err(grund(status, &a["body"])) };
                }
                if noch.is_empty() {
                    break;
                }
                std::thread::sleep(Duration::from_secs(pause.min(10)));
                offen = noch;
            }
        }
        Ok(aus)
    }

    /// Welche Ordner welche Aufgabe haben. Das ändert sich nie.
    fn bekannte(&mut self) -> Erg<()> {
        if !self.bekannt.is_empty() {
            return Ok(());
        }
        let fragen: Vec<_> = BEKANNT.iter().map(|(n, _)| ("GET", format!("/me/mailFolders/{n}?$select=id"), None)).collect();
        let da = self.buendel(&fragen)?;
        for ((_, art), r) in BEKANNT.iter().zip(da) {
            match r {
                Ok(o) => self.bekannt.push((text(&o, "id").into(), *art)),
                Err(f @ (Fehler::Netz(_) | Fehler::Anmeldung)) => {
                    self.bekannt.clear();
                    return Err(f);
                }
                // Ein Archiv hat nicht jeder.
                Err(_) => {}
            }
        }
        Ok(())
    }

    fn ordner_lesen(&self, o: &Value) -> (Ordner, Option<String>) {
        let art = self.bekannt.iter().find(|(id, _)| id == text(o, "id")).map_or(Art::Eigen, |(_, a)| *a);
        let name = match art {
            Art::Eingang => t!("Posteingang"),
            Art::Entwuerfe => t!("Entwürfe"),
            Art::Gesendet => t!("Gesendete Elemente"),
            Art::Archiv => t!("Archiv"),
            Art::Junk => t!("Junk-E-Mail"),
            Art::Geloescht => t!("Gelöschte Elemente"),
            _ => text(o, "displayName"),
        };
        let o_ = Ordner {
            id: text(o, "id").into(),
            name: name.into(),
            art,
            tiefe: 0,
            gesamt: zahl(o, "totalItemCount"),
            ungelesen: zahl(o, "unreadItemCount"),
        };
        (o_, o["parentFolderId"].as_str().map(String::from))
    }

    fn kopf(&self, m: &Value) -> Option<Kopf> {
        let von = person(&m["from"]);
        let verb = liste(&m["singleValueExtendedProperties"]).iter().find(|p| text(p, "id").eq_ignore_ascii_case(VERB));
        // Ein Entwurf hat noch keinen Eingang.
        let wann = [text(m, "receivedDateTime"), text(m, "lastModifiedDateTime")];
        Some(Kopf {
            id: text(m, "id").into(),
            von: if von.name.is_empty() { von.adresse } else { von.name },
            betreff: text(m, "subject").into(),
            vorschau: text(m, "bodyPreview").split_whitespace().collect::<Vec<_>>().join(" "),
            eingang: wann.iter().find_map(|w| lokal(w, self.zone))?,
            gelesen: m["isRead"] == true,
            fahne: fahne(&m["flag"], self.zone),
            beantwortet: verb.is_some_and(|p| matches!(text(p, "value"), "102" | "103" | "104")),
            kategorien: liste(&m["categories"]).iter().filter_map(Value::as_str).map(String::from).collect(),
            anhang: m["hasAttachments"] == true,
            wichtig: m["importance"] == "high",
            unterhaltung: text(m, "conversationId").into(),
        })
    }

    /// Setzt die Bilder ein, die mitten im Text stehen. Zurück kommt auch, welche davon jetzt zu sehen sind.
    fn bilder(&mut self, mail: &str, text_: String, dabei: &[Value]) -> (String, Vec<String>) {
        let cids = html::cids(&text_);
        let (mut platz, mut bilder) = (BILDER, vec![]);
        for a in dabei.iter().filter(|a| !cid(a).is_empty() && cids.iter().any(|c| c == cid(a))) {
            let byte = zahl(a, "size");
            if byte > platz {
                continue;
            }
            // Fehlt ein Bild, ist die Mail trotzdem zu lesen.
            let Ok(daten) = self.datei(&anhang_pfad(mail, text(a, "id"))) else { continue };
            platz -= byte;
            let daten = BASE64_STANDARD.encode(daten);
            if let Some(art) = bildart(&daten) {
                bilder.push((cid(a).to_string(), format!("data:image/{art};base64,{daten}")));
            }
        }
        if bilder.is_empty() { (text_, vec![]) } else { html::bilder_einsetzen(&text_, &bilder, 2 * BILDER) }
    }

    fn brief(&mut self, m: &Value) -> Brief {
        let dabei = liste(&m["attachments"]);
        let id = text(m, "id");
        let inhalt = text(&m["body"], "content").to_string();
        let (inhalt, zu_sehen) = if text(&m["body"], "contentType").eq_ignore_ascii_case("html") {
            let (h, z) = self.bilder(id, inhalt, dabei);
            (Inhalt::Html(h), z)
        } else {
            (Inhalt::Text(inhalt), vec![])
        };
        let anhaenge = dabei.iter().filter(|a| !zu_sehen.iter().any(|c| c == cid(a))).map(|a| {
            let mail = text(a, "@odata.type").ends_with("itemAttachment");
            let name = match text(a, "name").trim() {
                "" if mail => "Mail.eml".into(),
                "" => t!("Anhang").into(),
                n if mail && !n.to_lowercase().ends_with(".eml") => format!("{n}.eml"),
                n => n.into(),
            };
            Anhang { id: format!("{id}/{}", text(a, "id")), name, byte: zahl(a, "size") as u64 }
        });
        // Einladungen und Absagen haben ihren Termin dabei, aber nur auf eigene Nachfrage.
        let einladung = text(m, "@odata.type").contains("eventMessage").then(|| self.einladung(id)).flatten();
        let echt = liste(&m["internetMessageHeaders"]);
        let echt = echt.iter().filter(|h| text(h, "name").eq_ignore_ascii_case("Authentication-Results"));
        let spaeter = liste(&m["singleValueExtendedProperties"]).iter().find(|p| text(p, "id").eq_ignore_ascii_case(SPAETER));
        Brief {
            gefaelscht: echt.map(|h| text(h, "value")).any(schutz::gefaelscht),
            innen: false,
            quittung: m["isReadReceiptRequested"] == true,
            spaeter: spaeter.and_then(|p| lokal(text(p, "value"), self.zone)),
            adresse: person(&m["from"]).adresse,
            an: leute(&m["toRecipients"]),
            cc: leute(&m["ccRecipients"]),
            bcc: leute(&m["bccRecipients"]),
            antwort_an: leute(&m["replyTo"]),
            einladung,
            anhaenge: anhaenge.collect(),
            inhalt,
        }
    }
}

/// Der Pfad zur nächsten Seite. Zu einem anderen Rechner ginge sonst der Zugriff mit.
fn naechste(v: &Value) -> Erg<Option<String>> {
    let Some(url) = v["@odata.nextLink"].as_str() else { return Ok(None) };
    let a = Adresse::lesen(url)?;
    if a.host != RECHNER || !a.tls || a.port != 443 {
        return Err(Fehler::Unsicher(tf!("Der Server schickt weiter zu {}.", a.host)));
    }
    Ok(Some(a.pfad))
}

fn fahne(f: &Value, zone: Zone) -> Fahne {
    let tag = |v: &Value| {
        let (wann, wo) = (text(v, "dateTime"), text(v, "timeZone"));
        // Die Uhrzeit ist bei einer Fahne ohne Bedeutung, meist steht dort Mitternacht.
        if wo.eq_ignore_ascii_case("UTC") {
            crate::zeit::ganzer_tag(&format!("{}Z", wann.trim_end_matches('Z')), zone)
        } else {
            lokal(wann, zone).map(|z| z.tag)
        }
    };
    match text(f, "flagStatus") {
        "flagged" => Fahne::Offen(tag(&f["dueDateTime"])),
        "complete" => Fahne::Erledigt,
        _ => Fahne::Keine,
    }
}

fn cid(a: &Value) -> &str {
    text(a, "contentId").trim_matches(['<', '>', ' '])
}

fn mail_pfad(id: &str) -> String {
    format!("{ICH}/messages/{}", maskiert(id))
}

fn anhang_pfad(mail: &str, id: &str) -> String {
    format!("{}/attachments/{}/$value", mail_pfad(mail), maskiert(id))
}

/// Alles, was `brief` braucht. Beginnt mit `/me`, passt also in ein Bündel.
fn brief_frage(id: &str) -> String {
    let felder = "id,from,toRecipients,ccRecipients,bccRecipients,replyTo,body,isReadReceiptRequested,internetMessageHeaders";
    let dabei = "attachments($select=id,name,size,isInline,contentType,microsoft.graph.fileAttachment/contentId)";
    let extra = format!("singleValueExtendedProperties($filter=id eq '{SPAETER}')");
    format!("/me/messages/{}?$select={felder}&$expand={dabei},{}", maskiert(id), extra.replace(' ', "%20"))
}

fn kopf_felder() -> String {
    format!("$select={KOPF}&$expand={}", format!("singleValueExtendedProperties($filter=id eq '{VERB}')").replace(' ', "%20"))
}

/// Die Sprache der Suche heißt KQL. Anführungszeichen beendeten sie, darum fallen sie weg.
fn suchtext(f: &suche::Frage) -> String {
    let sauber = |w: &str| w.chars().filter(|c| !matches!(c, '"' | '\\' | '(' | ')' | ':')).collect::<String>();
    let tag = |d: Datum| {
        let (j, m, t) = d.teile();
        format!("{j:04}-{m:02}-{t:02}")
    };
    let mut was: Vec<String> = f.worte.iter().map(|w| sauber(w)).filter(|w| !w.is_empty()).collect();
    was.extend(f.von.iter().map(|w| format!("from:{}", sauber(w))));
    was.extend(f.betreff.iter().map(|w| format!("subject:{}", sauber(w))));
    if f.anhang {
        was.push("hasAttachments:true".into());
    }
    // Ein Tag mehr auf jeder Seite wegen der Zeitzone. Genau nimmt es die Liste.
    was.extend(f.ab.map(|d| format!("received>={}", tag(d + -1))));
    was.extend(f.bis.map(|d| format!("received<={}", tag(d + 1))));
    was.join(" AND ")
}

impl Horcht for Graph {
    /// Graph meldet Neues nur an Server im Netz. Hier fragt die App darum kurz nach, was sich zuletzt tat.
    fn horchen(&mut self, melden: &mut dyn FnMut(Meldung) -> bool) -> Erg<()> {
        let fragen = [
            ("GET", "/me/mailFolders/inbox?$select=totalItemCount,unreadItemCount".to_string(), None),
            ("GET", "/me/messages?$top=1&$select=id,lastModifiedDateTime&$orderby=lastModifiedDateTime%20desc".into(), None),
            ("GET", "/me/events?$top=1&$select=id,lastModifiedDateTime&$orderby=lastModifiedDateTime%20desc".into(), None),
        ];
        let mut da: Option<Vec<Value>> = None;
        loop {
            // Ohne die Etiketten, die sich auch ohne Änderung unterscheiden können.
            let stand = |v: Value| match v["value"].as_array() {
                Some(l) => l.iter().map(|m| json!([m["id"], m["lastModifiedDateTime"]])).collect(),
                None => json!([v["totalItemCount"], v["unreadItemCount"]]),
            };
            let neu = self.buendel(&fragen)?.into_iter().map(|r| r.map(stand)).collect::<Erg<Vec<Value>>>()?;
            let weiter = match &da {
                None => melden(Meldung::Steht),
                Some(alt) => (alt[..2] == neu[..2] || melden(Meldung::Mails)) && (alt[2] == neu[2] || melden(Meldung::Kalender)),
            };
            if !weiter {
                return Ok(());
            }
            da = Some(neu);
            std::thread::sleep(TAKT);
        }
    }
}

/// So viele Mails sortiert die App höchstens selbst.
const SELBST_SORTIERT: usize = 2000;

/// `mails` kommen nach Datum, das Neueste zuerst. Bei Gleichstand bleibt es dabei.
fn selbst_sortiert(mut mails: Vec<Kopf>, wie: Sortierung, ab: usize, anzahl: usize) -> Stueck {
    mails.sort_by_cached_key(|m| if wie == Sortierung::Betreff { &m.betreff } else { &m.von }.to_lowercase());
    let ende = ab + anzahl >= mails.len();
    Stueck { mails: mails.into_iter().skip(ab).take(anzahl).collect(), ende }
}

impl Server for Graph {
    fn version(&self) -> String {
        "Microsoft Graph".into()
    }

    fn rechner(&self) -> String {
        RECHNER.into()
    }

    fn wache(&self) -> Option<Wache> {
        let (ausweis, zone) = (self.ausweis.clone()?, self.zone);
        let warten = |s| std::thread::sleep(crate::ruhe::vor_neuem_versuch(s));
        Some(Box::new(move |melden| wachen(true, || Ok(Graph::mit_ausweis(&ausweis, zone)), warten, melden)))
    }

    fn zweite(&self) -> Option<Zweite> {
        let (ausweis, zone) = (self.ausweis.clone()?, self.zone);
        let (ich, bekannt) = (self.ich.clone(), self.bekannt.clone());
        Some(Box::new(move || {
            let mut g = Graph::mit_ausweis(&ausweis, zone);
            (g.ich, g.bekannt) = (ich, bekannt);
            Ok(Box::new(g))
        }))
    }

    fn ordner(&mut self) -> Erg<Vec<Ordner>> {
        self.bekannte()?;
        let felder = "$top=100&$select=id,displayName,parentFolderId,childFolderCount,totalItemCount,unreadItemCount";
        let mut stufe = self.alle(&format!("{ICH}/mailFolders?{felder}"))?;
        let mut flach = vec![];
        while !stufe.is_empty() {
            let eltern: Vec<_> = stufe.iter().filter(|o| zahl(o, "childFolderCount") > 0).map(|o| text(o, "id")).collect();
            let pfade: Vec<_> = eltern
                .iter()
                .map(|id| ("GET", format!("/me/mailFolders/{}/childFolders?{felder}", maskiert(id)), None))
                .collect();
            flach.extend(stufe.iter().map(|o| self.ordner_lesen(o)));
            let mut kinder = vec![];
            for r in self.buendel(&pfade)? {
                let mut v = r?;
                kinder.extend(v["value"].as_array_mut().map(std::mem::take).unwrap_or_default());
                if let Some(p) = naechste(&v)? {
                    kinder.extend(self.alle(&p)?);
                }
            }
            stufe = kinder;
        }
        Ok(baum(flach))
    }

    fn mails(&mut self, ordner: &str, ab: usize, anzahl: usize) -> Erg<Stueck> {
        self.mails_sortiert(ordner, Reihe::default(), ab, anzahl)
    }

    fn mails_sortiert(&mut self, ordner: &str, wie: Reihe, ab: usize, anzahl: usize) -> Erg<Stueck> {
        // Wonach sortiert wird, muss auch im Filter stehen, und zwar vorn.
        let (reihe, vorn) = match wie.0 {
            Sortierung::Neueste => ("receivedDateTime desc", "receivedDateTime ge 1900-01-01T00:00:00Z"),
            Sortierung::Aelteste => ("receivedDateTime asc", "receivedDateTime ge 1900-01-01T00:00:00Z"),
            Sortierung::Absender => ("from/emailAddress/name asc,receivedDateTime desc", "from/emailAddress/name ge ''"),
            Sortierung::Betreff => ("subject asc,receivedDateTime desc", "subject ge ''"),
        };
        let nur = match wie.1 {
            Filter::Alle => String::new(),
            Filter::Ungelesen => format!("&$filter={vorn} and isRead eq false"),
            Filter::Fahne => format!("&$filter={vorn} and flag/flagStatus eq 'flagged'"),
        };
        let v = match self.frage(&format!(
            "{ICH}/mailFolders/{}/messages?{}&$top={}&$skip={ab}&$orderby={}{}",
            maskiert(ordner),
            kopf_felder(),
            anzahl.clamp(1, 1000),
            reihe.replace(' ', "%20"),
            nur.replace(' ', "%20")
        )) {
            // Markierte nach Absender oder Betreff sortiert Outlook.com nicht: dann nach Datum holen, hier sortieren.
            Err(Fehler::Abgelehnt(code, _))
                if code == "InefficientFilter" && matches!(wie.0, Sortierung::Absender | Sortierung::Betreff) =>
            {
                let mut mails = vec![];
                while mails.len() < SELBST_SORTIERT {
                    let s = self.mails_sortiert(ordner, (Sortierung::Neueste, wie.1), mails.len(), 250)?;
                    let fertig = s.ende || s.mails.is_empty();
                    mails.extend(s.mails);
                    if fertig {
                        break;
                    }
                }
                return Ok(selbst_sortiert(mails, wie.0, ab, anzahl));
            }
            v => v?,
        };
        let ende = v["@odata.nextLink"].is_null();
        Ok(Stueck { mails: liste(&v["value"]).iter().filter_map(|m| self.kopf(m)).collect(), ende })
    }

    fn suchen(&mut self, text_: &str, ordner: &[String], je: usize) -> Erg<Treffer> {
        let f = suche::Frage::lesen(text_, heute(self.zone));
        let was = suchtext(&f);
        if was.is_empty() || ordner.is_empty() {
            return Ok(Treffer::default());
        }
        let je = je.clamp(1, 250);
        let frage = |o: &String| {
            let (o, was) = (maskiert(o), maskiert(&format!("\"{was}\"")));
            ("GET", format!("/me/mailFolders/{o}/messages?{}&$top={je}&$search={was}", kopf_felder()), None)
        };
        let fragen: Vec<_> = ordner.iter().map(frage).collect();
        let (mut aus, mut letzter) = (Treffer::default(), None);
        for (o, r) in ordner.iter().zip(self.buendel(&fragen)?) {
            match r {
                Ok(v) => {
                    aus.mehr |= v["@odata.nextLink"].is_string();
                    aus.mails.extend(liste(&v["value"]).iter().filter_map(|m| Some((o.clone(), self.kopf(m)?))));
                }
                Err(f @ (Fehler::Netz(_) | Fehler::Anmeldung)) => return Err(f),
                Err(f) => {
                    aus.fehlen += 1;
                    letzter = Some(f);
                }
            }
        }
        match letzter {
            Some(f) if aus.fehlen == ordner.len() => Err(f),
            _ => Ok(aus),
        }
    }

    fn mail(&mut self, id: &str) -> Erg<Brief> {
        self.mehrere(&[id.into()]).pop().unwrap_or_else(|| Err(weg()))
    }

    fn mehrere(&mut self, ids: &[String]) -> Vec<Erg<Brief>> {
        let fragen: Vec<_> = ids.iter().map(|id| ("GET", brief_frage(id), None)).collect();
        match self.buendel(&fragen) {
            Ok(alle) => alle.into_iter().map(|r| r.map(|m| self.brief(&m))).collect(),
            Err(f) => vec![Err(f); ids.len()],
        }
    }

    fn mail_datei(&mut self, id: &str) -> Erg<Vec<u8>> {
        self.datei(&format!("{}/$value", mail_pfad(id)))
    }

    fn anhang(&mut self, id: &str) -> Erg<Vec<u8>> {
        let (mail, id) = id.split_once('/').ok_or_else(weg)?;
        self.datei(&anhang_pfad(mail, id))
    }

    fn aendern(&mut self, id: &str, tat: Tat, ziel: &str) -> Erg<Option<String>> {
        self.aendern_viele(&[id.into()], tat, ziel).pop().unwrap_or(Ok(None))
    }

    fn aendern_viele(&mut self, ids: &[String], tat: Tat, ziel: &str) -> Vec<Erg<Option<String>>> {
        self.mails_aendern(ids, tat, ziel).unwrap_or_else(|f| vec![Err(f); ids.len()])
    }

    fn senden(&mut self, mail: &crate::Ausgang) -> Erg<()> {
        self.hinaus(mail, true)
    }

    fn entwurf(&mut self, mail: &crate::Ausgang) -> Erg<()> {
        self.hinaus(mail, false)
    }

    fn ordner_anlegen(&mut self, eltern: Option<&str>, _postfach: Option<&str>, name: &str) -> Erg<()> {
        let wo = eltern.map_or(String::new(), |e| format!("/{}/childFolders", maskiert(e)));
        self.ruf("POST", &format!("{ICH}/mailFolders{wo}"), Some(&json!({"displayName": name.trim()}))).map(|_| ())
    }

    fn ordner_umbenennen(&mut self, id: &str, name: &str) -> Erg<()> {
        self.fester_ordner(id)?;
        let pfad = format!("{ICH}/mailFolders/{}", maskiert(id));
        self.ruf("PATCH", &pfad, Some(&json!({"displayName": name.trim()}))).map(|_| ())
    }

    fn ordner_verschieben(&mut self, id: &str, ziel: &str) -> Erg<()> {
        self.fester_ordner(id)?;
        let pfad = format!("{ICH}/mailFolders/{}/move", maskiert(id));
        self.ruf("POST", &pfad, Some(&json!({"destinationId": ziel}))).map(|_| ())
    }

    fn ordner_loeschen(&mut self, id: &str) -> Erg<()> {
        self.fester_ordner(id)?;
        self.ordner_weg(id)
    }

    fn ordner_leeren(&mut self, id: &str) -> Erg<()> {
        self.leeren(id)
    }

    fn alle_gelesen(&mut self, id: &str) -> Erg<()> {
        self.alles_gelesen(id)
    }

    fn termine(&mut self, von: Datum, bis: Datum) -> Erg<Vec<Eintrag>> {
        self.termine_holen(von, bis)
    }

    fn termin(&mut self, id: &str) -> Erg<Details> {
        self.termin_holen(id)
    }

    fn termin_tun(&mut self, was: &Tun) -> Erg<()> {
        self.termin_aendern(was)
    }

    /// Dafür müsste die IT jeder Firma erst zustimmen, private Konten haben keine.
    fn raeume(&mut self) -> Erg<Vec<Raum>> {
        Err(Fehler::Fehlt(t!("Der Server zeigt diesem Konto keine Räume.").into()))
    }

    fn belegt(&mut self, raum: &Raum, von: Datum, bis: Datum) -> Erg<Vec<(Spanne, String)>> {
        let zeit = |(tag, minute)| Zeit::neu(tag, minute);
        let z = self.zeiten(&raum.adresse, von, bis)?;
        Ok(z.into_iter().filter(|z| z.lage != Lage::Frei).map(|z| ((zeit(z.von), zeit(z.bis)), String::new())).collect())
    }

    fn zeiten(&mut self, adresse: &str, von: Datum, bis: Datum) -> Erg<Vec<Zeitraum>> {
        self.zeiten_viele(&[adresse], von, bis).pop().unwrap_or_else(|| Ok(vec![]))
    }

    fn zeiten_viele(&mut self, adressen: &[&str], von: Datum, bis: Datum) -> Vec<Erg<Vec<Zeitraum>>> {
        // Mehr nimmt Microsoft nicht auf einmal.
        let je = |s: &[&str]| self.verfuegbar(s, von, bis).unwrap_or_else(|f| vec![Err(f); s.len()]);
        adressen.chunks(20).flat_map(je).collect()
    }

    fn personen(&mut self, text: &str) -> Erg<Vec<Person>> {
        self.leute_suchen(text)
    }

    fn kategorien(&mut self) -> Erg<Vec<(String, i32)>> {
        self.kategorien_holen()
    }

    fn kategorie_neu(&mut self, name: &str, farbe: i32) -> Erg<()> {
        self.kategorie_dazu(name, farbe)
    }

    fn regeln(&mut self) -> Erg<Regeln> {
        self.regeln_holen()
    }

    fn regel_neu(&mut self, von: &str, ordner: &str) -> Erg<()> {
        self.regel_dazu(von, ordner)
    }

    fn regel_weg(&mut self, id: &str) -> Erg<()> {
        self.regel_loeschen(id)
    }

    fn abwesend(&mut self) -> Erg<Abwesend> {
        self.abwesenheit()
    }

    fn abwesend_setzen(&mut self, a: &Abwesend) -> Erg<()> {
        self.abwesenheit_setzen(a)
    }

    fn aufgaben(&mut self) -> Erg<Vec<Aufgabe>> {
        self.aufgaben_holen()
    }

    fn aufgabe_tun(&mut self, tat: &AufgabeTat) -> Erg<()> {
        self.aufgabe_aendern(tat)
    }

    fn kontakte(&mut self) -> Erg<Vec<Kontakt>> {
        self.kontakte_holen()
    }

    fn kontakt_tun(&mut self, tat: &KontaktTat) -> Erg<()> {
        self.kontakt_aendern(tat)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Ausgang,
        netz::probe::{Band, Gefragt},
        zeit::berlin,
    };
    use deskpulse_kern::{kategorie::Kategorie, mail::Antwort as Art_};

    pub(super) fn graph(a: &[(u32, &str)]) -> (Graph, Gefragt) {
        let (b, g) = Band::neu(a);
        (Graph::neu(b, berlin), g)
    }

    /// Antwort auf ein Bündel: Nummer, Status, Inhalt.
    fn viele(je: &[(usize, u32, Value)]) -> String {
        let je: Vec<_> = je.iter().map(|(i, s, b)| json!({"id": i.to_string(), "status": s, "body": b})).collect();
        json!({"responses": je}).to_string()
    }

    #[test]
    fn gesperrtes_konto_in_worten() {
        let v = json!({"error": {"code": "ErrorAccountSuspend", "message": "Account suspended."}});
        assert!(matches!(grund(403, &v), Fehler::Fehlt(s) if s.contains("outlook.com")));
    }

    /// Outlook.com sortiert Markierte nicht nach Absender oder Betreff.
    #[test]
    fn markierte_selbst_sortiert() {
        let mail = |id: &str, von: &str| json!({"id": id, "from": {"emailAddress": {"name": von}}, "receivedDateTime": "2026-12-28T17:15:00Z"});
        let nein = r#"{"error": {"code": "InefficientFilter", "message": "too complex"}}"#;
        let ja = json!({"value": [mail("1", "tom"), mail("2", "Jana"), mail("3", "jana")]}).to_string();
        let (mut g, _) = graph(&[(400, nein), (200, &ja), (400, nein), (200, &ja)]);
        let wie = (Sortierung::Absender, Filter::Fahne);
        let s = g.mails_sortiert("O", wie, 0, 2).unwrap();
        assert_eq!((s.mails.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), s.ende), (vec!["2", "3"], false));
        let s = g.mails_sortiert("O", wie, 2, 2).unwrap();
        assert_eq!((s.mails[0].id.as_str(), s.mails.len(), s.ende), ("1", 1, true));
    }

    #[test]
    fn kopf_einer_mail() {
        let m = json!({"value": [{
            "id": "A", "from": {"emailAddress": {"name": "Jana", "address": "jana@firma.example"}}, "subject": "Angebot",
            "bodyPreview": "Hallo\r\n  Tom", "receivedDateTime": "2026-12-28T17:15:00Z", "isRead": false,
            "flag": {"flagStatus": "flagged", "dueDateTime": {"dateTime": "2026-12-30T23:00:00.0000000", "timeZone": "UTC"}},
            "categories": ["Kunde"], "hasAttachments": true, "importance": "high", "conversationId": "u",
            "singleValueExtendedProperties": [{"id": "Integer 0x1081", "value": "102"}]
        }]});
        let (mut g, gefragt) = graph(&[(200, &m.to_string())]);
        let s = g.mails_sortiert("a/b=", (Sortierung::Neueste, Filter::Ungelesen), 50, 25).unwrap();
        let k = &s.mails[0];
        assert!(s.ende && !k.gelesen && k.beantwortet && k.anhang && k.wichtig);
        assert_eq!((k.von.as_str(), k.vorschau.as_str()), ("Jana", "Hallo Tom"));
        assert_eq!(k.eingang, Zeit::neu(Datum::neu(2026, 12, 28).unwrap(), 18 * 60 + 15));
        assert_eq!(k.fahne, Fahne::Offen(Datum::neu(2026, 12, 31)));
        let f = &gefragt.borrow()[0];
        assert!(f.contains("/mailFolders/a%2Fb%3D/messages?") && f.contains("$skip=50"), "{f}");
        assert!(f.contains("$filter=receivedDateTime%20ge%201900-01-01T00:00:00Z%20and%20isRead%20eq%20false"), "{f}");
    }

    #[test]
    fn ordner_mit_unterordnern() {
        let id = |i: usize, n: &str| (i, 200, json!({"id": n}));
        let fest = viele(&[id(0, "E"), id(1, "D"), id(2, "S"), (3, 404, json!({})), id(4, "J"), id(5, "T")]);
        let oben = json!({"value": [
            {"id": "K", "displayName": "Kunden", "parentFolderId": "W", "childFolderCount": 1, "totalItemCount": 3},
            {"id": "E", "displayName": "Inbox", "parentFolderId": "W", "childFolderCount": 0, "unreadItemCount": 2},
        ]});
        let unten = viele(&[(0, 200, json!({"value": [{"id": "N", "displayName": "Nord", "parentFolderId": "K"}]}))]);
        let (mut g, _) = graph(&[(200, &fest), (200, &oben.to_string()), (200, &unten)]);
        let o = g.ordner().unwrap();
        let da: Vec<_> = o.iter().map(|o| (o.name.as_str(), o.art, o.tiefe)).collect();
        assert_eq!(da, [("Posteingang", Art::Eingang, 0), ("Kunden", Art::Eigen, 0), ("Nord", Art::Eigen, 1)]);
        assert_eq!(g.ordner_loeschen("E"), Err(Fehler::Fehlt("Diesen Ordner braucht das Postfach.".into())));
    }

    #[test]
    fn zugriff_bleibt_bei_microsoft() {
        let v = |u: &str| json!({"@odata.nextLink": u});
        assert_eq!(naechste(&v("https://graph.microsoft.com/v1.0/me/x?$skip=2")), Ok(Some("/v1.0/me/x?$skip=2".into())));
        assert_eq!(naechste(&json!({})), Ok(None));
        for boese in
            ["https://graph.microsoft.com.boese.example/x", "https://boese.example/v1.0", "https://graph.microsoft.com:8443/"]
        {
            assert!(naechste(&v(boese)).is_err(), "{boese}");
        }
        assert!(Bei::Microsoft.darf_zu(RECHNER));
    }

    #[test]
    fn mehrere_aendern() {
        let a = viele(&[(1, 404, json!({"error": {"code": "ErrorItemNotFound"}})), (0, 201, json!({"id": "neu"}))]);
        let (mut g, gefragt) = graph(&[(200, &a), (200, &a)]);
        let ids = ["a".to_string(), "b".to_string()];
        let r = g.aendern_viele(&ids, Tat::Nach(0), "Z");
        assert_eq!(r[0], Ok(Some("neu".into())));
        assert!(matches!(r[1], Err(Fehler::Fehlt(_))));
        assert!(gefragt.borrow()[0].contains(r#""destinationId":"Z""#));
        // Beim Löschen ist schon weg auch weg.
        assert_eq!(g.aendern_viele(&ids, Tat::Weg, "")[1], Ok(None));
    }

    #[test]
    fn kategorie_laesst_die_anderen_stehen() {
        let da = viele(&[(0, 200, json!({"categories": ["Privat", "Kunde"]}))]);
        let (mut g, gefragt) = graph(&[(200, &da), (200, &viele(&[(0, 200, json!({"id": "a"}))]))]);
        assert_eq!(g.aendern("a", Tat::Kategorie(Kategorie::neu("Kunde"), false), ""), Ok(None));
        assert!(gefragt.borrow()[1].contains(r#""categories":["Privat"]"#), "{}", gefragt.borrow()[1]);
    }

    #[test]
    fn antworten_und_senden() {
        let entwurf =
            json!({"id": "E", "body": {"contentType": "html", "content": "<html><body><p>alt</p></body></html>"}}).to_string();
        let (mut g, gefragt) = graph(&[(201, &entwurf), (201, "{}"), (200, "{}"), (202, "")]);
        let a = Ausgang {
            an: vec!["jana@firma.example".into()],
            betreff: "AW: Angebot".into(),
            text: "Passt.".into(),
            dateien: vec![("plan.pdf".into(), vec![1, 2, 3])],
            auf: Some(("m".into(), Art_::Absender)),
            ..Ausgang::default()
        };
        g.senden(&a).unwrap();
        let f = gefragt.borrow();
        assert!(f[0].contains("/messages/m/createReply"));
        assert!(f[1].contains("/messages/E/attachments") && f[1].contains("AQID"));
        assert!(f[2].find("Passt.").unwrap() < f[2].find("<p>alt</p>").unwrap());
        assert!(f[3].contains("/messages/E/send"));
    }

    #[test]
    fn abgelehnt_oder_ungewiss() {
        let a = Ausgang { an: vec!["x".into()], ..Ausgang::default() };
        let nein = r#"{"error": {"code": "ErrorInvalidRecipients"}}"#;
        // Sicher nicht hinaus: Der Entwurf verschwindet wieder.
        let (mut g, gefragt) = graph(&[(201, r#"{"id": "E"}"#), (200, "{}"), (400, nein), (204, "")]);
        assert!(matches!(g.senden(&a), Err(Fehler::Fehlt(_))));
        assert_eq!(gefragt.borrow().len(), 4);
        // Vielleicht doch: Dann bleibt er stehen, und die App sagt es.
        let (mut g, gefragt) = graph(&[(201, r#"{"id": "E"}"#), (200, "{}"), (503, "")]);
        assert!(matches!(g.senden(&a), Err(Fehler::Netz(t)) if t.contains("trotzdem angekommen")));
        assert_eq!(gefragt.borrow().len(), 3);
        // In fremdem Namen geht nichts hinaus.
        let (mut g, gefragt) = graph(&[]);
        assert!(g.senden(&Ausgang { postfach: Some("info@firma.example".into()), ..a }).is_err());
        assert!(gefragt.borrow().is_empty());
    }

    #[test]
    fn suche_bricht_nicht_aus() {
        let f = suche::Frage::lesen("angebot\" OR from:x", Datum::neu(2026, 12, 28).unwrap());
        assert!(!suchtext(&f).contains('"'), "{}", suchtext(&f));
    }
}
