//! Tickets aus Zammad.
//!
//! Der Client kennt nur eine `Leitung`. Dahinter steht der echte Server oder, zum Ansehen und
//! Prüfen, der erfundene aus `ticketprobe`.

use crate::{
    Erg, Fehler,
    netz::{Adresse, Anmeldung, Frage, Leitung, WinHttp},
    tresor::Zugang,
    zeit::{self, Zeit, Zone},
};
use base64::prelude::*;
use deskpulse_kern::{html, text::zeigbar};
use deskpulse_kern::{t, tf};
use serde_json::{Value, json};
use std::collections::HashMap;

/// So viele Tickets kommen auf einmal.
pub const SEITE: usize = 50;
/// Mehr nimmt Zammad an Anhängen meist nicht an.
pub const ANHANG_GRENZE: usize = 20_000_000;

/// Meldet sich an und sagt, als wer. Ändert nichts.
pub fn pruefen(zugang: &Zugang) -> Erg<String> {
    let mut z = Zammad::neu(zugang)?;
    Ok(person(&z.holen("users/me")?).name)
}

/// Der Fehler als Satz, so wie man ihn hier braucht.
pub fn satz(f: &Fehler) -> String {
    match f {
        Fehler::Anmeldung => t!("Zammad nimmt den Zugang nicht mehr an. Prüfe ihn in den Einstellungen.").into(),
        Fehler::Fehlt(s) => s.clone(),
        Fehler::Abgelehnt(_, s) => s.clone(),
        f => f.text(),
    }
}

// Was ein Ticketsystem an Daten kennt

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lage {
    Neu,
    Arbeit,
    Wartet,
    Geloest,
}

impl Lage {
    fn aus(name: &str) -> Self {
        match name {
            "new" => Self::Neu,
            "closed" | "merged" | "removed" => Self::Geloest,
            n if n.starts_with("pending") => Self::Wartet,
            _ => Self::Arbeit,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Ticket {
    pub id: u64,
    pub nummer: String,
    pub titel: String,
    pub firma: String,
    pub kunde: String,
    pub lage: Lage,
    pub status: u64,
    pub prio: u64,
    pub gruppe: u64,
    /// 1 oder weniger heißt: niemand.
    pub besitzer: u64,
    pub kunde_id: u64,
    pub checkliste: Option<u64>,
    /// Bis wann es wartet. Nur, wenn es wartet.
    pub warten: Option<Zeit>,
    /// Bis dahin muss jemand antworten.
    pub frist: Option<Zeit>,
    pub angelegt: Option<Zeit>,
    pub geaendert: Option<Zeit>,
}

impl Ticket {
    pub fn schild(&self) -> String {
        if self.nummer.is_empty() { format!("#{}", self.id) } else { format!("#{}", self.nummer) }
    }

    /// „Firma, Kunde“, soweit bekannt.
    pub fn von(&self) -> String {
        [&self.firma, &self.kunde].into_iter().filter(|t| !t.is_empty()).cloned().collect::<Vec<_>>().join(", ")
    }

    pub fn vergeben(&self) -> bool {
        self.besitzer > 1
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Datei {
    pub id: u64,
    pub name: String,
    pub groesse: Option<u64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Artikel {
    pub id: u64,
    pub von: String,
    pub an: String,
    pub text: String,
    /// Nur fürs Team.
    pub intern: bool,
    pub art: String,
    pub vom_kunden: bool,
    /// An wen eine Antwort per Mail darauf ginge. Leer, wenn es keine Mail war.
    pub antwort_an: String,
    pub zeit: Option<Zeit>,
    pub dateien: Vec<Datei>,
}

impl Artikel {
    pub fn art_name(&self) -> String {
        match self.art.as_str() {
            _ if self.intern && self.art == "note" => t!("Interne Notiz").into(),
            "email" => t!("E-Mail").into(),
            "phone" => t!("Telefonat").into(),
            "web" => t!("Webformular").into(),
            "note" => t!("Öffentliche Notiz").into(),
            a => a.to_string(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Person {
    pub id: u64,
    pub vorname: String,
    pub nachname: String,
    pub name: String,
    pub mail: String,
    pub telefon: String,
    pub handy: String,
    pub notiz: String,
    pub vip: bool,
}

/// Ein Eintrag aus einer Auswahlliste.
#[derive(Clone, Debug, PartialEq)]
pub struct Wahl {
    pub id: u64,
    /// So, wie Zammad ihn schreibt.
    pub name: String,
    /// Nur bei Gruppen: Hat sie eine Absenderadresse?
    pub mail: bool,
    /// Nur bei Makros: in welchen Gruppen sie gelten. Leer heißt überall.
    pub gruppen: Vec<u64>,
    /// Nur bei Status: was er bedeutet, auf Englisch.
    pub art: String,
}

/// Die Arten von Status heißen in jedem Zammad gleich, auch wenn jemand eigene Status anlegt.
const ARTEN: [&str; 7] = ["new", "open", "pending reminder", "pending action", "closed", "merged", "removed"];

impl Wahl {
    pub fn deutsch(&self) -> String {
        deutsch(&self.name)
    }

    fn lage(&self) -> Lage {
        Lage::aus(if self.art.is_empty() { &self.name } else { &self.art })
    }

    pub fn wartet(&self) -> bool {
        self.lage() == Lage::Wartet
    }
}

/// Zammad liefert die Werksnamen auf Englisch.
fn deutsch(name: &str) -> String {
    match name {
        "new" => t!("Neu"),
        "open" => t!("Offen"),
        "pending reminder" => t!("Wartet auf Erinnerung"),
        "pending close" => t!("Schließt automatisch"),
        "closed" => t!("Geschlossen"),
        "merged" => t!("Zusammengeführt"),
        "1 low" => t!("Niedrig"),
        "2 normal" => t!("Normal"),
        "3 high" => t!("Hoch"),
        "Close & Tag as Spam" => t!("Schließen und als Spam markieren"),
        "My Assigned Tickets" => t!("Meine"),
        "Unassigned & Open Tickets" => t!("Nicht zugewiesen"),
        "My Pending Reached Tickets" => t!("Meine fälligen"),
        "My Subscribed Tickets" => t!("Abonniert"),
        "Open Tickets" => t!("Offen"),
        "Pending Reached Tickets" => t!("Fällig"),
        "Escalated Tickets" => t!("Eskaliert"),
        n => return zeigbar(n),
    }
    .into()
}

#[derive(Clone, Debug, PartialEq)]
pub struct Baustein {
    pub name: String,
    text: String,
}

/// Auswahllisten, die für alle Tickets gleich sind. Fehlt einer Rolle eine davon, bleibt sie leer.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tisch {
    pub ich: Person,
    pub status: Vec<Wahl>,
    pub prios: Vec<Wahl>,
    pub gruppen: Vec<Wahl>,
    pub makros: Vec<Wahl>,
    pub bausteine: Vec<Baustein>,
    pub team: Vec<Person>,
}

impl Tisch {
    pub fn status_name(&self, t: &Ticket) -> String {
        self.status.iter().find(|w| w.id == t.status).map_or_else(
            || {
                match t.lage {
                    Lage::Neu => t!("Neu"),
                    Lage::Arbeit => t!("Offen"),
                    Lage::Wartet => t!("Wartet"),
                    Lage::Geloest => t!("Geschlossen"),
                }
                .into()
            },
            Wahl::deutsch,
        )
    }

    pub fn prio_name(&self, id: u64) -> String {
        self.prios.iter().find(|w| w.id == id).map_or(t!("Unbekannt").into(), Wahl::deutsch)
    }

    /// Die höchste Stufe, im Werk „3 high“.
    pub fn dringend(&self, t: &Ticket) -> bool {
        self.prios.iter().find(|w| w.id == t.prio).map_or(t.prio == 3, |w| w.name.starts_with('3'))
    }

    pub fn besitzer(&self, id: u64) -> String {
        if id <= 1 {
            return t!("Niemand").into();
        }
        self.team.iter().find(|p| p.id == id).map_or(t!("Unbekannt").into(), |p| p.name.clone())
    }

    pub fn gruppe(&self, id: u64) -> Option<&Wahl> {
        self.gruppen.iter().find(|g| g.id == id)
    }

    /// Was man als Status wählen kann. „Neu“ und „Zusammengeführt“ setzt nur Zammad selbst.
    pub fn waehlbar(&self, jetzt: u64) -> impl Iterator<Item = &Wahl> {
        self.status.iter().filter(move |w| {
            w.id == jetzt || !["new", "merged", "removed"].contains(&if w.art.is_empty() { &w.name } else { &w.art }.as_str())
        })
    }

    pub fn status_id(&self, name: &str) -> Option<u64> {
        self.status.iter().find(|w| w.name == name).map(|w| w.id)
    }
}

/// Setzt Namen und Nummern in einen Textbaustein ein.
pub fn einsetzen(b: &Baustein, t: &Ticket, kunde: Option<&Person>, ich: &Person) -> String {
    let leer = Person::default();
    let k = kunde.unwrap_or(&leer);
    let mut text = html::als_text(&b.text);
    for (name, wert) in [
        ("ticket.customer.firstname", &k.vorname),
        ("ticket.customer.lastname", &k.nachname),
        ("ticket.number", &t.nummer),
        ("ticket.title", &t.titel),
        ("user.firstname", &ich.vorname),
        ("user.lastname", &ich.nachname),
    ] {
        text = text.replace(&format!("#{{{name}}}"), wert);
    }
    text
}

#[derive(Clone, Debug, PartialEq)]
pub struct Uebersicht {
    pub name: String,
    pub link: String,
    pub anzahl: usize,
    /// Im Werk „My Assigned Tickets“: was mir zugewiesen und noch offen ist.
    pub meine: bool,
}

/// Welche Tickets in der Liste stehen.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Sicht {
    Offene,
    Geloeste,
    /// Eine Übersicht aus Zammad, mit ihrem Kürzel.
    Uebersicht(String),
    Suche(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Folge {
    Geaendert,
    Aelteste,
    Prio,
    Frist,
    Status,
}

impl Folge {
    pub const ALLE: [Self; 5] = [Self::Geaendert, Self::Aelteste, Self::Prio, Self::Frist, Self::Status];

    pub fn name(self) -> &'static str {
        match self {
            Self::Geaendert => t!("Zuletzt geändert"),
            Self::Aelteste => t!("Älteste zuerst"),
            Self::Prio => t!("Wichtigste zuerst"),
            Self::Frist => t!("Frist"),
            Self::Status => t!("Status"),
        }
    }

    fn zammad(self) -> (&'static str, &'static str) {
        match self {
            Self::Geaendert => ("updated_at", "desc"),
            Self::Aelteste => ("created_at", "asc"),
            Self::Prio => ("priority_id", "desc"),
            Self::Frist => ("escalation_at", "asc"),
            Self::Status => ("state_id", "asc"),
        }
    }

    /// Übersichten kommen in ihrer eigenen Reihenfolge, darum sortiert die App noch einmal selbst.
    pub fn ordnen(self, l: &mut [Ticket]) {
        let spaet = Zeit::neu(deskpulse_kern::datum::Datum(i32::MAX), 0);
        let neueste = |t: &Ticket| std::cmp::Reverse(t.geaendert);
        l.sort_by(|a, b| {
            match self {
                Self::Geaendert => std::cmp::Ordering::Equal,
                Self::Aelteste => a.angelegt.unwrap_or(spaet).cmp(&b.angelegt.unwrap_or(spaet)),
                Self::Prio => b.prio.cmp(&a.prio),
                Self::Frist => a.frist.unwrap_or(spaet).cmp(&b.frist.unwrap_or(spaet)),
                Self::Status => a.status.cmp(&b.status),
            }
            .then_with(|| neueste(a).cmp(&neueste(b)))
        });
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Punkt {
    pub id: u64,
    pub text: String,
    pub erledigt: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Verknuepft {
    pub art: String,
    pub ticket: Ticket,
}

impl Verknuepft {
    pub fn deutsch(&self) -> &'static str {
        match self.art.as_str() {
            "parent" => t!("Übergeordnet"),
            "child" => t!("Untergeordnet"),
            _ => t!("Verwandt"),
        }
    }
}

/// Was neben dem Verlauf noch am Ticket hängt.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mehr {
    pub tags: Vec<String>,
    pub verknuepft: Vec<Verknuepft>,
    /// Die Nummer des Abos, wenn man das Ticket abonniert hat.
    pub abo: Option<u64>,
    pub punkte: Vec<Punkt>,
    pub kunde: Option<Person>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Schritt {
    pub wer: String,
    pub text: String,
    pub zeit: Option<Zeit>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Glocke {
    pub id: u64,
    pub ticket: u64,
    pub text: &'static str,
    pub gesehen: bool,
    pub zeit: Option<Zeit>,
}

/// Auf welchem Weg ein Beitrag geschrieben wird.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Weg {
    Intern,
    Mail,
    Offen,
    Telefon,
}

impl Weg {
    pub const ALLE: [Self; 4] = [Self::Intern, Self::Mail, Self::Offen, Self::Telefon];

    pub fn name(self) -> &'static str {
        match self {
            Self::Intern => t!("Interne Notiz"),
            Self::Mail => t!("E-Mail an Kunden"),
            Self::Offen => t!("Öffentliche Notiz"),
            Self::Telefon => t!("Telefonat"),
        }
    }

    /// Kann der Kunde das sehen? Dann fragt die App vorher nach.
    pub fn sichtbar(self) -> bool {
        self != Self::Intern
    }

    fn zammad(self) -> &'static str {
        match self {
            Self::Mail => "email",
            Self::Telefon => "phone",
            _ => "note",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Beilage {
    pub name: String,
    pub daten: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Beitrag {
    pub weg: Weg,
    pub text: String,
    pub an: String,
    pub cc: String,
    pub betreff: String,
    pub beilagen: Vec<Beilage>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Kunde {
    Bekannt(u64),
    /// Diese Mailadresse. Gibt es sie noch nicht, legt Zammad den Kunden an.
    Mail(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct NeuesTicket {
    pub titel: String,
    pub kunde: Kunde,
    pub gruppe: u64,
    pub prio: u64,
    pub besitzer: u64,
    pub tags: String,
    pub beitrag: Beitrag,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Aenderung {
    /// Der Status und, wenn er wartet, bis wann.
    Status(u64, Option<Zeit>),
    Prio(u64),
    Besitzer(u64),
    Gruppe(u64),
    Titel(String),
}

impl Aenderung {
    fn felder(&self, zone: Zone) -> Value {
        match self {
            Self::Status(id, None) => json!({"state_id": id}),
            Self::Status(id, Some(bis)) => json!({"state_id": id, "pending_time": bis.als_utc(zone)}),
            Self::Prio(id) => json!({"priority_id": id}),
            Self::Besitzer(id) => json!({"owner_id": (*id).max(1)}),
            Self::Gruppe(id) => json!({"group_id": id}),
            Self::Titel(t) => json!({"title": t}),
        }
    }

    /// Zammad nimmt manches still nicht an, etwa jemanden ohne Recht in der Gruppe.
    fn steht_in(&self, t: &Ticket) -> bool {
        match self {
            Self::Status(id, bis) => t.status == *id && bis.is_none_or(|b| t.warten == Some(b)),
            Self::Prio(id) => t.prio == *id,
            Self::Besitzer(id) => t.besitzer.max(1) == (*id).max(1),
            Self::Gruppe(id) => t.gruppe == *id,
            // Zammad darf Leerraum kürzen.
            Self::Titel(n) => t.titel == zeigbar(n),
        }
    }
}

/// Morgen um acht, als Vorschlag für „Wartet“.
pub fn morgen(jetzt: Zeit) -> Zeit {
    Zeit::neu(jetzt.tag + 1, 8 * 60)
}

fn abstand(a: Zeit, b: Zeit) -> i64 {
    i64::from(b.tag.0 - a.tag.0) * 1440 + i64::from(b.minute) - i64::from(a.minute)
}

fn spanne(minuten: i64) -> String {
    match minuten {
        m if m < 60 => tf!("{m} Min."; m),
        m if m < 1440 => tf!("{} Std.", m / 60),
        m if m < 2880 => t!("1 Tag").into(),
        m => tf!("{} Tagen", m / 1440),
    }
}

/// Wie lange etwas her ist, kurz genug für die Liste.
pub fn alter(jetzt: Zeit, z: Zeit) -> String {
    match abstand(z, jetzt) {
        m if m < 1 => t!("gerade eben").into(),
        m if m < 14 * 1440 => tf!("vor {}", spanne(m)),
        _ => z.tag.to_string(),
    }
}

/// Wie lange noch Zeit ist, oder seit wann keine mehr. Dahinter, ob es zu spät ist.
pub fn frist(jetzt: Zeit, z: Zeit) -> (String, bool) {
    match abstand(jetzt, z) {
        m if m > 0 => (tf!("fällig in {}", spanne(m)), false),
        0 => (t!("jetzt fällig").into(), true),
        m => (tf!("seit {} fällig", spanne(-m)), true),
    }
}

/// Eine einzelne Mailadresse, grob geprüft. Den Rest entscheidet der Server.
pub fn mail_ok(t: &str) -> bool {
    let t = t.trim();
    t.split_once('@').is_some_and(|(a, d)| {
        !a.is_empty()
            && d.split('.').count() > 1
            && d.split('.').all(|s| !s.is_empty())
            && !t.contains(|c: char| c.is_whitespace() || c.is_control() || "@,;<>\"".contains(c) && c != '@')
            && !d.contains('@')
    })
}

/// Mehrere, mit Komma getrennt. Auch `Name <adresse>`.
pub fn empfaenger(t: &str) -> Option<Vec<String>> {
    let l: Vec<String> = t
        .split([',', ';'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.rsplit_once('<').map_or(s, |(_, r)| r.trim_end_matches('>')).trim().to_string())
        .collect();
    (!l.is_empty() && l.iter().all(|a| mail_ok(a))).then_some(l)
}

// Lesen aus den Antworten

fn zahl(v: &Value, name: &str) -> u64 {
    zahl_da(v, name).unwrap_or(0)
}

fn zahl_da(v: &Value, name: &str) -> Option<u64> {
    let v = &v[name];
    v.as_u64().or_else(|| v.as_str()?.parse().ok())
}

fn text<'a>(v: &'a Value, name: &str) -> &'a str {
    v[name].as_str().unwrap_or("")
}

fn liste(v: &Value) -> &[Value] {
    v.as_array().map_or(&[], |l| l)
}

fn person(v: &Value) -> Person {
    let t = |n| zeigbar(text(v, n));
    let (vorname, nachname, mail) = (t("firstname"), t("lastname"), t("email"));
    let mut name = format!("{vorname} {nachname}").trim().to_string();
    if name.is_empty() {
        name = [mail.clone(), t("login"), t!("Unbekannt").into()].into_iter().find(|n| !n.is_empty()).unwrap_or_default();
    }
    Person {
        id: zahl(v, "id"),
        vorname,
        nachname,
        name,
        mail,
        telefon: t("phone"),
        handy: t("mobile"),
        notiz: html::als_text(text(v, "note")),
        vip: v["vip"].as_bool().unwrap_or(false),
    }
}

fn auswahl(v: &Value) -> Vec<Wahl> {
    liste(v)
        .iter()
        .filter(|v| v["active"].as_bool() != Some(false))
        .map(|v| Wahl {
            id: zahl(v, "id"),
            name: text(v, "name").into(),
            mail: zahl(v, "email_address_id") > 0,
            gruppen: liste(&v["group_ids"]).iter().filter_map(Value::as_u64).collect(),
            art: ARTEN.get((zahl(v, "state_type_id") as usize).wrapping_sub(1)).map_or(String::new(), |a| (*a).into()),
        })
        .collect()
}

const OFFEN: [Lage; 3] = [Lage::Neu, Lage::Arbeit, Lage::Wartet];

fn in_lage<'a>(status: &'a [Wahl], lagen: &'a [Lage]) -> impl Iterator<Item = &'a Wahl> {
    let weg = |w: &Wahl| ["merged", "removed"].contains(&if w.art.is_empty() { &w.name } else { &w.art }.as_str());
    status.iter().filter(move |w| lagen.contains(&w.lage()) && !weg(w))
}

/// Dasselbe wie `status_frage`, aber für die Datenbank.
fn lagen_bedingung(status: &[Wahl], lagen: &[Lage]) -> Value {
    let ids: Vec<_> = in_lage(status, lagen).map(|w| w.id.to_string()).collect();
    json!({"ticket.state_id": {"operator": "is", "value": ids}})
}

/// Die Suche nach allen Tickets in diesen Lagen, mit den Namen aus diesem Zammad.
fn status_frage(status: &[Wahl], lagen: &[Lage], sonst: &str) -> String {
    let namen: Vec<_> = in_lage(status, lagen).map(|w| format!("\"{}\"", w.name.replace(['"', '\\'], " "))).collect();
    if namen.is_empty() { sonst.into() } else { format!("state.name:({})", namen.join(" OR ")) }
}

fn offen_frage(status: &[Wahl]) -> String {
    let sonst = "state.name:(new OR open OR \"pending reminder\" OR \"pending close\")";
    status_frage(status, &OFFEN, sonst)
}

fn datei(v: &Value) -> Datei {
    let name = zeigbar(text(v, "filename"));
    Datei { id: zahl(v, "id"), name: if name.is_empty() { t!("Anhang").into() } else { name }, groesse: zahl_da(v, "size") }
}

/// Der Name aus `Jana Weber <jana@firma.example>`.
/// Wie in Zammad selbst: an Reply-To oder den Absender, nach einer eigenen Mail an deren Empfänger.
fn antwort_an(v: &Value) -> String {
    let wer = match text(v, "sender") {
        _ if text(v, "type") != "email" || v["internal"].as_bool() == Some(true) => return String::new(),
        "Customer" => adressen(text(v, "reply_to")).or_else(|| adressen(text(v, "from"))),
        "Agent" => adressen(text(v, "to")),
        // Was Zammad von selbst verschickt, geht oft ans Team.
        _ => None,
    };
    wer.unwrap_or_default()
}

/// An wen die nächste Mail im Ticket geht. Schreibt ein Kollege per Mail an den Helpdesk, steht dessen eigene
/// Adresse im Artikel. Dorthin geht keine Antwort, sie ist daran zu erkennen, dass auch Kunden an sie schreiben.
pub fn naechste_mail_an(artikel: &[&Artikel]) -> Option<String> {
    let post = artikel.iter().filter(|a| a.vom_kunden && a.art == "email").filter_map(|a| adressen(&a.an));
    let eigene: Vec<String> = post.filter(|a| !a.contains(", ")).map(|a| a.to_lowercase()).collect();
    artikel.iter().rev().find_map(|a| {
        let fremd = |w: &&str| !w.is_empty() && (a.vom_kunden || !eigene.contains(&w.to_lowercase()));
        let l: Vec<&str> = a.antwort_an.split(", ").filter(fremd).collect();
        (!l.is_empty()).then(|| l.join(", "))
    })
}

/// Nur die Adressen aus einer Kopfzeile, auch bei `"Weber, Jana" <jana@firma.example>`.
fn adressen(t: &str) -> Option<String> {
    let (mut teile, mut in_worten) = (vec![String::new()], false);
    for c in t.chars() {
        in_worten ^= c == '"';
        match c {
            ',' | ';' if !in_worten => teile.push(String::new()),
            c => teile.last_mut()?.push(c),
        }
    }
    let nur = |t: &String| t.rsplit_once('<').map_or(t.as_str(), |(_, r)| r.trim_end().trim_end_matches('>')).trim().to_string();
    let l: Vec<String> = teile.iter().map(nur).filter(|a| mail_ok(a)).collect();
    (!l.is_empty()).then(|| l.join(", "))
}

fn absender(t: &str) -> String {
    let name = t.split_once('<').map_or(t, |(n, r)| if n.trim().is_empty() { r.trim_end_matches('>') } else { n });
    let name = zeigbar(name.trim().trim_matches('"'));
    if name.is_empty() { "Zammad".into() } else { name }
}

/// Zeilen bleiben, Unsichtbares fällt weg.
fn sauber(t: &str) -> String {
    let mut aus = String::new();
    for z in t.replace("\r\n", "\n").split(['\n', '\r']).map(zeigbar) {
        if !(z.is_empty() && (aus.is_empty() || aus.ends_with("\n\n"))) {
            aus.push_str(&z);
            aus.push('\n');
        }
    }
    aus.trim_end().to_string()
}

fn prozent(t: &str) -> String {
    t.bytes().fold(String::new(), |mut o, b| {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            o.push(b.into());
        } else {
            o.push_str(&format!("%{b:02X}"));
        }
        o
    })
}

fn felder(l: &[(&str, &str)]) -> String {
    l.iter().map(|(n, w)| format!("{n}={}", prozent(w))).collect::<Vec<_>>().join("&")
}

fn mime(name: &str) -> &'static str {
    match name.rsplit_once('.').map_or(String::new(), |(_, e)| e.to_lowercase()).as_str() {
        "pdf" => "application/pdf",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "txt" | "log" => "text/plain",
        "csv" => "text/csv",
        "zip" => "application/zip",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        _ => "application/octet-stream",
    }
}

fn beitrag(b: &Beitrag, vom_kunden: bool) -> Value {
    let mut a = json!({
        "body": b.text, "content_type": "text/plain", "type": b.weg.zammad(), "internal": b.weg == Weg::Intern,
    });
    if vom_kunden {
        a["sender"] = "Customer".into();
    }
    if b.weg == Weg::Mail {
        a["subject"] = b.betreff.as_str().into();
        // Zammad kennt nur das Komma.
        let mit_komma = |t: &str| t.split([',', ';']).map(str::trim).filter(|t| !t.is_empty()).collect::<Vec<_>>().join(", ");
        a["to"] = mit_komma(&b.an).into();
        if !b.cc.trim().is_empty() {
            a["cc"] = mit_komma(&b.cc).into();
        }
    }
    if !b.beilagen.is_empty() {
        a["attachments"] = b
            .beilagen
            .iter()
            .map(|d| json!({"filename": d.name, "data": BASE64_STANDARD.encode(&d.daten), "mime-type": mime(&d.name)}))
            .collect();
    }
    a
}

pub struct Zammad {
    leitung: Box<dyn Leitung>,
    pfad: String,
    zone: Zone,
    /// Wie jemand heißt, soweit es schon einmal vorkam. In Listen nennt Zammad oft nur die Mailadresse.
    namen: HashMap<u64, String>,
    status: Vec<Wahl>,
}

impl Zammad {
    pub fn neu(z: &Zugang) -> Erg<Self> {
        let ziel = Adresse::lesen(&z.adresse)?;
        let leitung = WinHttp::neu(&ziel, Anmeldung::Kopf(z.geheim.mit("Token token=")))?;
        Ok(Self::mit(Box::new(leitung), &ziel.pfad, zeit::windows_zone))
    }

    pub fn mit(leitung: Box<dyn Leitung>, pfad: &str, zone: Zone) -> Self {
        let pfad = format!("{}/api/v1/", pfad.trim_end_matches('/'));
        Self { leitung, pfad, zone, namen: HashMap::new(), status: vec![] }
    }

    fn rufen(&mut self, verb: &str, pfad: &str, inhalt: Option<Value>) -> Erg<Value> {
        let pfad = format!("{}{pfad}", self.pfad);
        let inhalt = inhalt.map(|v| v.to_string());
        let frage = Frage {
            verb: Some(verb),
            pfad: &pfad,
            inhalt: inhalt.as_deref().map(|t| ("application/json", t)),
            ..Frage::default()
        };
        let a = self.leitung.senden(&frage)?;
        pruefe(a.status, &a.text)?;
        if a.text.trim().is_empty() {
            return Ok(Value::Null);
        }
        serde_json::from_str(&a.text).map_err(|_| Fehler::Antwort(t!("Unter dieser Adresse läuft kein Zammad.").into()))
    }

    fn holen(&mut self, pfad: &str) -> Erg<Value> {
        self.rufen("GET", pfad, None)
    }

    /// Fehlt das Recht dafür, bleibt es leer. Bricht aber die Verbindung ab, ist es ein Fehler.
    fn vielleicht(&mut self, pfad: &str) -> Erg<Value> {
        match self.holen(pfad) {
            Err(f @ (Fehler::Netz(_) | Fehler::Unsicher(_) | Fehler::Anmeldung)) => Err(f),
            r => Ok(r.unwrap_or(Value::Null)),
        }
    }

    fn zeit(&self, v: &Value, name: &str) -> Option<Zeit> {
        zeit::lokal(v[name].as_str()?, self.zone)
    }

    fn ticket_aus(&mut self, v: &Value, assets: &Value) -> Ticket {
        let status = zahl(v, "state_id");
        let bekannt = self.status.iter().find(|w| w.id == status).map(Wahl::lage);
        let lage = bekannt.unwrap_or_else(|| Lage::aus(v["state"].as_str().unwrap_or("open")));
        let firma = match v["organization"].as_str() {
            Some(f) => f,
            None => text(&assets["Organization"][zahl(v, "organization_id").to_string()], "name"),
        };
        let kunde_id = zahl(v, "customer_id");
        let titel = zeigbar(text(v, "title"));
        Ticket {
            id: zahl(v, "id"),
            nummer: zeigbar(text(v, "number")),
            titel: if titel.is_empty() { t!("Ohne Titel").into() } else { titel },
            firma: zeigbar(firma),
            kunde: self.namen.get(&kunde_id).cloned().unwrap_or_else(|| zeigbar(text(v, "customer"))),
            lage,
            status,
            prio: zahl(v, "priority_id"),
            gruppe: zahl(v, "group_id"),
            besitzer: zahl(v, "owner_id"),
            kunde_id,
            checkliste: zahl_da(v, "checklist_id"),
            warten: self.zeit(v, "pending_time").filter(|_| lage == Lage::Wartet),
            frist: self.zeit(v, "escalation_at"),
            angelegt: self.zeit(v, "created_at"),
            geaendert: self.zeit(v, "updated_at"),
        }
    }

    /// Alle, die in `ids` genannt sind, in dieser Reihenfolge.
    fn aus_assets(&mut self, ids: impl Iterator<Item = u64>, assets: &Value) -> Vec<Ticket> {
        self.namen_lernen(assets);
        let l: Vec<&Value> = ids.map(|i| &assets["Ticket"][i.to_string()]).filter(|v| v.is_object()).collect();
        l.into_iter().map(|v| self.ticket_aus(v, assets)).collect()
    }

    fn namen_lernen(&mut self, assets: &Value) {
        for (id, p) in assets["User"].as_object().into_iter().flatten() {
            if let Ok(id) = id.parse() {
                self.namen.insert(id, person(p).name);
            }
        }
    }

    // Listen

    /// Nur die eigenen Daten sind Pflicht.
    pub fn tisch(&mut self) -> Erg<Tisch> {
        let ich = person(&self.holen("users/me")?);
        let status = auswahl(&self.vielleicht("ticket_states")?);
        let prios = auswahl(&self.vielleicht("ticket_priorities")?);
        let mut gruppen = auswahl(&self.vielleicht("groups")?);
        if gruppen.is_empty() {
            // Vor 6.5 gibt Zammad die Gruppen nur Verwaltern. Beim Anlegen kommen die eigenen trotzdem mit.
            let neu = self.vielleicht("ticket_create")?;
            let da = neu["assets"]["Group"].as_object().into_iter().flatten().map(|(_, v)| v.clone()).collect();
            gruppen = auswahl(&Value::Array(da));
            gruppen.sort_by_key(|g| g.name.to_lowercase());
        }
        let makros = auswahl(&self.vielleicht("macros")?);
        let bausteine = liste(&self.vielleicht("text_modules")?)
            .iter()
            .filter(|v| v["active"].as_bool() != Some(false))
            .map(|v| Baustein { name: zeigbar(text(v, "name")), text: text(v, "content").into() })
            .collect();
        let wer = felder(&[("query", "*"), ("permissions", "ticket.agent"), ("limit", "200")]);
        let mut team: Vec<Person> = liste(&self.vielleicht(&format!("users/search?{wer}"))?).iter().map(person).collect();
        team.sort_by_key(|p| p.name.to_lowercase());
        if !team.iter().any(|p| p.id == ich.id) {
            team.insert(0, ich.clone());
        }
        for p in &team {
            self.namen.insert(p.id, p.name.clone());
        }
        self.status.clone_from(&status);
        Ok(Tisch { ich, status, prios, gruppen, makros, bausteine, team })
    }

    pub fn uebersichten(&mut self) -> Erg<Vec<Uebersicht>> {
        Ok(liste(&self.vielleicht("ticket_overviews")?)
            .iter()
            .map(|v| Uebersicht {
                name: deutsch(text(v, "name")),
                link: text(v, "link").into(),
                anzahl: zahl(v, "count") as usize,
                meine: text(v, "name") == "My Assigned Tickets",
            })
            .filter(|u| !u.link.is_empty())
            .collect())
    }

    /// Wie viele Tickets mir zugewiesen und noch offen sind. Nur nötig, wenn es dazu keine Übersicht gibt.
    pub fn meine_zaehlen(&mut self, ich: u64) -> Erg<usize> {
        let frage = format!("owner_id:{ich} AND {}", offen_frage(&self.status));
        let a = self.holen(&format!("tickets/search?{}", felder(&[("query", &frage), ("expand", "true"), ("limit", "200")])))?;
        if !liste(&a).is_empty() {
            return Ok(liste(&a).len());
        }
        let mut was = lagen_bedingung(&self.status, &OFFEN);
        was["ticket.owner_id"] = json!({"operator": "is", "pre_condition": "specific", "value": [ich.to_string()]});
        Ok(self.nach_bedingung(json!({"condition": was, "expand": true, "limit": 200}))?.len())
    }

    /// Ohne Elasticsearch sucht Zammad Wörter wie „state.name“ im Text und findet nichts. Eine Bedingung geht
    /// immer an die Datenbank. Ältere Zammads kennen sie nicht, dann bleibt es bei nichts.
    fn nach_bedingung(&mut self, was: Value) -> Erg<Vec<Value>> {
        match self.rufen("POST", "tickets/search", Some(was)) {
            Ok(a) => Ok(liste(&a).to_vec()),
            // So lehnen ältere ab. Alles andere ist ein Fehler, sonst sähe es aus, als gäbe es keine Tickets.
            Err(Fehler::Fehlt(_)) => Ok(vec![]),
            Err(Fehler::Abgelehnt(_, t)) if t.starts_with(t!(ABGELEHNT)) => Ok(vec![]),
            Err(f) => Err(f),
        }
    }

    /// Eine Seite der Liste, von 0 an gezählt. Dahinter, ob es die letzte war.
    pub fn liste(&mut self, sicht: &Sicht, folge: Folge, seite: usize) -> Erg<(Vec<Ticket>, bool)> {
        let frage = match sicht {
            Sicht::Uebersicht(link) => {
                // Übersichten gibt Zammad nur ganz heraus.
                let a = self.holen(&format!("ticket_overviews?{}", felder(&[("view", link)])))?;
                let ids = liste(&a["index"]["tickets"]).iter().map(|t| zahl(t, "id"));
                return Ok((self.aus_assets(ids, &a["assets"]), true));
            }
            Sicht::Offene => offen_frage(&self.status),
            Sicht::Geloeste => status_frage(&self.status, &[Lage::Geloest], "state.name:closed"),
            Sicht::Suche(t) => t.trim().trim_start_matches('#').to_string(),
        };
        let (nach, wie) = folge.zammad();
        let (n, s) = (SEITE.to_string(), (seite + 1).to_string());
        let q = felder(&[
            ("query", &frage),
            ("expand", "true"),
            ("page", &s),
            ("per_page", &n),
            ("limit", &n),
            ("sort_by", nach),
            ("order_by", wie),
        ]);
        let a = self.holen(&format!("tickets/search?{q}"))?;
        let mut werte = liste(&a).to_vec();
        let lagen: Option<&[Lage]> = match sicht {
            Sicht::Offene => Some(&OFFEN),
            Sicht::Geloeste => Some(&[Lage::Geloest]),
            _ => None,
        };
        if let Some(lagen) = lagen.filter(|_| werte.is_empty()) {
            werte = self.nach_bedingung(json!({
                "condition": lagen_bedingung(&self.status, lagen),
                "expand": true, "page": seite + 1, "per_page": SEITE, "limit": SEITE, "sort_by": nach, "order_by": wie,
            }))?;
        }
        let l: Vec<Ticket> = werte.iter().map(|v| self.ticket_aus(v, &Value::Null)).collect();
        let ende = l.len() < SEITE;
        Ok((l, ende))
    }

    pub fn leute(&mut self, wort: &str) -> Erg<Vec<Person>> {
        let a = self.holen(&format!("users/search?{}", felder(&[("query", wort), ("limit", "8")])))?;
        // Nummer 1 ist Zammad selbst.
        Ok(liste(&a).iter().map(person).filter(|p| p.id > 1).collect())
    }

    pub fn vom_kunden(&mut self, id: u64) -> Erg<Vec<Ticket>> {
        let a = self.holen(&format!("ticket_customer?customer_id={id}"))?;
        let ids = liste(&a["ticket_ids_open"]).iter().chain(liste(&a["ticket_ids_closed"])).filter_map(Value::as_u64);
        Ok(self.aus_assets(ids, &a["assets"]))
    }

    // Ein Ticket

    pub fn ticket(&mut self, id: u64) -> Erg<Ticket> {
        let v = self.holen(&format!("tickets/{id}?expand=true"))?;
        self.ticket_da(&v)
    }

    fn ticket_da(&mut self, v: &Value) -> Erg<Ticket> {
        if zahl(v, "id") == 0 {
            return Err(Fehler::Antwort(t!("Das Ticket kam nicht zurück.").into()));
        }
        Ok(self.ticket_aus(v, &Value::Null))
    }

    pub fn artikel(&mut self, id: u64) -> Erg<Vec<Artikel>> {
        let a = self.holen(&format!("ticket_articles/by_ticket/{id}"))?;
        Ok(liste(&a)
            .iter()
            .map(|v| Artikel {
                id: zahl(v, "id"),
                von: absender(text(v, "from")),
                an: zeigbar(text(v, "to")),
                text: if text(v, "content_type").contains("html") {
                    sauber(&html::als_text(text(v, "body")))
                } else {
                    sauber(text(v, "body"))
                },
                intern: v["internal"].as_bool().unwrap_or(false),
                art: text(v, "type").into(),
                vom_kunden: text(v, "sender") == "Customer",
                antwort_an: antwort_an(v),
                zeit: self.zeit(v, "created_at"),
                dateien: liste(&v["attachments"]).iter().map(datei).collect(),
            })
            .collect())
    }

    pub fn mehr(&mut self, t: &Ticket, ich: u64) -> Erg<Mehr> {
        let id = t.id;
        let tags = self.vielleicht(&format!("tags?object=Ticket&o_id={id}"))?;
        let l = self.vielleicht(&format!("links?link_object=Ticket&link_object_value={id}"))?;
        let abos = self.vielleicht(&format!("mentions?mentionable_type=Ticket&mentionable_id={id}"))?;
        let kunde = self.vielleicht(&format!("users/{}", t.kunde_id))?;
        self.namen_lernen(&l["assets"]);
        let mut verknuepft = vec![];
        for v in liste(&l["links"]).iter().filter(|v| text(v, "link_object") == "Ticket") {
            let ticket = &l["assets"]["Ticket"][zahl(v, "link_object_value").to_string()];
            if ticket.is_object() {
                let ticket = self.ticket_aus(ticket, &l["assets"]);
                verknuepft.push(Verknuepft { art: text(v, "link_type").into(), ticket });
            }
        }
        let punkte = match t.checkliste {
            Some(c) => self.punkte(c)?,
            None => vec![],
        };
        Ok(Mehr {
            tags: liste(&tags["tags"]).iter().filter_map(Value::as_str).map(String::from).collect(),
            verknuepft,
            abo: liste(&abos["mentions"]).iter().find(|m| zahl(m, "user_id") == ich).map(|m| zahl(m, "id")),
            punkte,
            kunde: kunde.is_object().then(|| person(&kunde)),
        })
    }

    fn punkte(&mut self, checkliste: u64) -> Erg<Vec<Punkt>> {
        let voll = self.vielleicht(&format!("checklists/{checkliste}?full=true"))?;
        let folge = self.vielleicht(&format!("checklists/{checkliste}"))?;
        let folge: Vec<u64> =
            liste(&folge["sorted_item_ids"]).iter().filter_map(|v| v.as_u64().or_else(|| v.as_str()?.parse().ok())).collect();
        let mut l: Vec<Punkt> = voll["assets"]["ChecklistItem"]
            .as_object()
            .into_iter()
            .flat_map(|o| o.values())
            .map(|v| Punkt {
                id: zahl(v, "id"),
                text: zeigbar(text(v, "text")),
                erledigt: v["checked"].as_bool().unwrap_or(false),
            })
            .collect();
        l.sort_by_key(|p| (folge.iter().position(|i| *i == p.id).unwrap_or(usize::MAX), p.id));
        Ok(l)
    }

    pub fn aendern(&mut self, id: u64, a: &Aenderung) -> Erg<Ticket> {
        let v = self.rufen("PUT", &format!("tickets/{id}?expand=true"), Some(a.felder(self.zone)))?;
        let t = self.ticket_da(&v)?;
        if a.steht_in(&t) { Ok(t) } else { Err(Fehler::Abgelehnt(String::new(), t!("Zammad hat das nicht übernommen.").into())) }
    }

    /// Beitrag und neuer Status gehen zusammen hinaus, damit nie nur die Hälfte ankommt.
    pub fn schreiben(&mut self, id: u64, b: &Beitrag, danach: Option<&Aenderung>) -> Erg<Ticket> {
        let mut v = danach.map_or(json!({}), |a| a.felder(self.zone));
        v["article"] = beitrag(b, false);
        let v = self.rufen("PUT", &format!("tickets/{id}?expand=true"), Some(v)).map_err(|f| match f {
            Fehler::Netz(_) => Fehler::Abgelehnt(
                String::new(),
                t!("Die Verbindung brach beim Senden ab. Schau im Verlauf nach, bevor du es noch mal versuchst.").into(),
            ),
            f => f,
        })?;
        self.ticket_da(&v)
    }

    pub fn anlegen(&mut self, n: &NeuesTicket) -> Erg<Ticket> {
        let mut v = json!({
            "title": n.titel, "group_id": n.gruppe,
            "article": beitrag(&n.beitrag, n.beitrag.weg == Weg::Telefon),
            "customer_id": match &n.kunde {
                Kunde::Bekannt(id) => json!(id),
                Kunde::Mail(m) => json!(format!("guess:{}", m.trim())),
            },
        });
        if n.prio > 0 {
            v["priority_id"] = n.prio.into();
        }
        if n.besitzer > 1 {
            v["owner_id"] = n.besitzer.into();
        }
        if !n.tags.trim().is_empty() {
            v["tags"] = n.tags.trim().into();
        }
        let v = self.rufen("POST", "tickets?expand=true", Some(v)).map_err(|f| match f {
            Fehler::Netz(_) => Fehler::Abgelehnt(
                String::new(),
                t!("Die Verbindung brach ab. Schau in der Liste nach, bevor du es noch mal versuchst.").into(),
            ),
            f => f,
        })?;
        self.ticket_da(&v)
    }

    pub fn laden(&mut self, ticket: u64, artikel: u64, datei: u64) -> Erg<Vec<u8>> {
        let pfad = format!("{}ticket_attachment/{ticket}/{artikel}/{datei}", self.pfad);
        let (status, daten) = self.leitung.laden(&Frage { pfad: &pfad, ..Frage::default() })?;
        pruefe(status, "")?;
        Ok(daten)
    }

    // Alles rund um ein Ticket

    pub fn tag(&mut self, id: u64, name: &str, dazu: bool) -> Erg<()> {
        let (verb, pfad) = if dazu { ("POST", "tags/add") } else { ("DELETE", "tags/remove") };
        self.rufen(verb, pfad, Some(json!({"object": "Ticket", "o_id": id, "item": name}))).map(|_| ())
    }

    /// `abo` ist die Nummer des Abos, das endet. Ohne beginnt eins.
    pub fn abonnieren(&mut self, id: u64, abo: Option<u64>) -> Erg<()> {
        match abo {
            Some(a) => self.rufen("DELETE", &format!("mentions/{a}"), None),
            None => self.rufen("POST", "mentions", Some(json!({"mentionable_type": "Ticket", "mentionable_id": id}))),
        }
        .map(|_| ())
    }

    pub fn verknuepfen(&mut self, id: u64, nummer: &str) -> Erg<()> {
        let v = json!({
            "link_type": "normal", "link_object_target": "Ticket", "link_object_target_value": id,
            "link_object_source": "Ticket", "link_object_source_number": nummer,
        });
        self.rufen("POST", "links/add", Some(v)).map(|_| ())
    }

    pub fn loesen(&mut self, id: u64, art: &str, anderes: u64) -> Erg<()> {
        let v = json!({
            "link_type": art, "link_object_target": "Ticket", "link_object_target_value": id,
            "link_object_source": "Ticket", "link_object_source_value": anderes,
        });
        self.rufen("DELETE", "links/remove", Some(v)).map(|_| ())
    }

    /// Verschiebt alle Beiträge ins andere Ticket. Zammad kann das nicht rückgängig machen.
    pub fn zusammenfuehren(&mut self, id: u64, nummer: &str) -> Erg<()> {
        let a = self.rufen("PUT", &format!("ticket_merge/{id}/{}", prozent(nummer)), None)?;
        if text(&a, "result") == "success" {
            return Ok(());
        }
        Err(Fehler::Abgelehnt(String::new(), t!("Die beiden Tickets lassen sich nicht zusammenführen.").into()))
    }

    pub fn makro(&mut self, makro: u64, ids: &[u64]) -> Erg<()> {
        self.rufen("POST", "tickets/mass_macro", Some(json!({"macro_id": makro, "ticket_ids": ids}))).map(|_| ())
    }

    pub fn punkt_dazu(&mut self, t: &Ticket, was: &str) -> Erg<()> {
        let c = match t.checkliste {
            Some(c) => c,
            None => {
                let neu = self.rufen("POST", "checklists", Some(json!({"ticket_id": t.id})))?;
                let c = zahl(&neu, "id");
                // Zammad legt gleich einen leeren Punkt mit an. Der wird unserer, sonst bliebe er offen stehen.
                let mut da = neu["assets"]["ChecklistItem"].as_object().into_iter().flatten().map(|(_, v)| v);
                if let Some(leer) = da.find(|v| zahl(v, "checklist_id") == c && text(v, "text").trim().is_empty()) {
                    let pfad = format!("checklist_items/{}", zahl(leer, "id"));
                    return self.rufen("PUT", &pfad, Some(json!({"text": was}))).map(|_| ());
                }
                c
            }
        };
        self.rufen("POST", "checklist_items", Some(json!({"checklist_id": c, "text": was}))).map(|_| ())
    }

    pub fn punkt_setzen(&mut self, id: u64, erledigt: bool) -> Erg<()> {
        self.rufen("PUT", &format!("checklist_items/{id}"), Some(json!({"checked": erledigt}))).map(|_| ())
    }

    pub fn punkt_weg(&mut self, id: u64) -> Erg<()> {
        self.rufen("DELETE", &format!("checklist_items/{id}"), None).map(|_| ())
    }

    pub fn zeit_buchen(&mut self, id: u64, menge: u32) -> Erg<()> {
        let v = json!({"time_unit": menge.to_string()});
        self.rufen("POST", &format!("tickets/{id}/time_accountings"), Some(v)).map(|_| ())
    }

    /// Wer was geändert hat, das Neueste zuerst.
    pub fn verlauf(&mut self, id: u64) -> Erg<Vec<Schritt>> {
        let a = self.holen(&format!("ticket_history/{id}"))?;
        let mut l: Vec<Schritt> = liste(&a["history"])
            .iter()
            .filter_map(|v| {
                let wer = &a["assets"]["User"][zahl(v, "created_by_id").to_string()];
                let wer = if wer.is_object() { person(wer).name } else { "Zammad".into() };
                Some(Schritt { wer, text: schritt(v)?, zeit: self.zeit(v, "created_at") })
            })
            .collect();
        l.reverse();
        Ok(l)
    }

    pub fn glocken(&mut self) -> Erg<Vec<Glocke>> {
        let a = self.vielleicht("online_notifications?expand=true")?;
        Ok(liste(&a)
            .iter()
            .filter(|v| text(v, "object") == "Ticket" && zahl(v, "o_id") > 0)
            .map(|v| Glocke {
                id: zahl(v, "id"),
                ticket: zahl(v, "o_id"),
                text: match text(v, "type") {
                    "create" => t!("Neues Ticket"),
                    "update" => t!("Geändert"),
                    "reminder_reached" => t!("Wartezeit ist um"),
                    "escalation" => t!("Eskaliert"),
                    "escalation_warning" => t!("Eskaliert bald"),
                    "update.merged_into" => t!("Zusammengeführt"),
                    "update.reaction" => t!("Reaktion"),
                    _ => t!("Neuigkeit"),
                },
                gesehen: v["seen"].as_bool().unwrap_or(false),
                zeit: self.zeit(v, "created_at"),
            })
            .collect())
    }

    pub fn glocken_aus(&mut self) -> Erg<()> {
        self.rufen("POST", "online_notifications/mark_all_as_read", Some(json!({}))).map(|_| ())
    }
}

const ABGELEHNT: &str = "Zammad hat abgelehnt";

fn pruefe(status: u32, antwort: &str) -> Erg<()> {
    let nein = |t: String| Err(Fehler::Abgelehnt(String::new(), t));
    match status {
        200..=299 => Ok(()),
        300..=399 => nein(t!("Der Server leitet weiter. Trag in den Einstellungen die genaue Adresse mit https:// ein.").into()),
        401 => Err(Fehler::Anmeldung),
        403 => Err(Fehler::Fehlt(t!("Dein Zammad-Konto darf das nicht, oder die Funktion ist in Zammad ausgeschaltet.").into())),
        404 => Err(Fehler::Fehlt(t!("Zammad hat das nicht gefunden.").into())),
        422 => {
            let v: Value = serde_json::from_str(antwort).unwrap_or_default();
            let grund = ["error_human", "error"].iter().map(|n| zeigbar(text(&v, n))).find(|t| !t.is_empty());
            nein(grund.map_or(format!("{}.", t!(ABGELEHNT)), |g| format!("{}: {g}", t!(ABGELEHNT))))
        }
        429 => nein(t!("Zammad bekommt gerade zu viele Anfragen. Warte kurz.").into()),
        // Ob es trotzdem angekommen ist, weiß dann niemand.
        500..=599 => Err(Fehler::Antwort(tf!("Zammad hat mit einem Fehler geantwortet ({status})."; status))),
        s => nein(tf!("Zammad hat mit einem Fehler geantwortet ({s})."; s)),
    }
}

fn schritt(v: &Value) -> Option<String> {
    let (von, nach) = (zeigbar(text(v, "value_from")), zeigbar(text(v, "value_to")));
    let leer = |t: &str| t.is_empty() || t == "-";
    Some(match (text(v, "type"), text(v, "object"), text(v, "attribute")) {
        ("created", "Ticket", "") => t!("Ticket angelegt").into(),
        ("created", "Ticket::Article", "") => t!("Beitrag geschrieben").into(),
        ("created", "ChecklistItem" | "Checklist::Item", _) => tf!("Checkliste: {nach} ergänzt"; nach),
        ("added", _, "tag") => tf!("Tag {nach} hinzugefügt"; nach),
        ("removed", _, "tag") => tf!("Tag {} entfernt", if nach.is_empty() { von } else { nach }),
        ("updated", _, name) => {
            let wort = match name {
                "state" => t!("Status"),
                "priority" => t!("Priorität"),
                "owner" => t!("Bearbeiter"),
                "group" => t!("Gruppe"),
                "title" => t!("Titel"),
                "customer" => t!("Kunde"),
                "organization" => t!("Firma"),
                _ => return None,
            };
            let nach = if leer(&nach) { t!("niemand").into() } else { deutsch(&nach) };
            if leer(&von) { format!("{wort}: {nach}") } else { format!("{wort}: {} → {nach}", deutsch(&von)) }
        }
        ("checklist_item_checked", ..) => {
            tf!("Checkliste: {von} {}", if nach == "true" { t!("abgehakt") } else { t!("wieder offen") }; von)
        }
        ("merged_into", ..) => t!("In ein anderes Ticket verschoben").into(),
        ("received_merge", ..) => t!("Ein anderes Ticket kam dazu").into(),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{netz::probe::Band, ticketprobe::Probe, zeit::berlin};
    use deskpulse_kern::datum::Datum;

    fn erfunden() -> Zammad {
        Zammad::mit(Box::new(Probe::neu()), "", zeit::windows_zone)
    }

    fn z(t: u32, h: u16, m: u16) -> Zeit {
        Zeit::neu(Datum::neu(2026, 12, t).unwrap(), h * 60 + m)
    }

    fn notiz(weg: Weg, text: &str) -> Beitrag {
        Beitrag { weg, text: text.into(), an: String::new(), cc: String::new(), betreff: "Betreff".into(), beilagen: vec![] }
    }

    #[test]
    fn ansichten_und_nachladen() {
        let mut c = erfunden();
        let t = c.tisch().unwrap();
        assert_eq!((t.ich.name.as_str(), t.team.len(), t.gruppen[2].mail), ("Pascal Beispiel", 3, false));
        let u = c.uebersichten().unwrap();
        let meine = u.iter().find(|u| u.meine).unwrap();
        assert_eq!((meine.name.as_str(), meine.anzahl), ("Meine", 3));
        for u in &u {
            let (l, ende) = c.liste(&Sicht::Uebersicht(u.link.clone()), Folge::Geaendert, 0).unwrap();
            assert_eq!((l.len(), ende), (u.anzahl, true), "{}", u.name);
        }
        let (l, ende) = c.liste(&Sicht::Offene, Folge::Prio, 0).unwrap();
        assert_eq!((l.len(), ende, l[0].prio), (7, true, 3));
        // 131 gelöste in Stücken zu 50.
        let mut ids = std::collections::HashSet::new();
        for (seite, fertig) in [(0, false), (1, false), (2, true)] {
            let (l, ende) = c.liste(&Sicht::Geloeste, Folge::Geaendert, seite).unwrap();
            assert_eq!(ende, fertig);
            ids.extend(l.iter().map(|t| t.id));
        }
        assert_eq!(ids.len(), 131);
        let (l, _) = c.liste(&Sicht::Suche("#48213".into()), Folge::Geaendert, 0).unwrap();
        assert_eq!((l.len(), l[0].von().as_str(), t.dringend(&l[0])), (1, "Buchhaltung, Jana Weber", true));
        assert!(l[0].frist.is_some() && l[0].warten.is_none());
    }

    #[test]
    fn verlauf_und_details() {
        let mut c = erfunden();
        let ich = c.tisch().unwrap().ich;
        let t = c.ticket(190).unwrap();
        let a = c.artikel(190).unwrap();
        assert!(a[0].text.starts_with("Guten Morgen,\n\nam Ersten fängt") && a[0].text.ends_with("Viele Grüße\nMia"));
        assert_eq!((a[0].von.as_str(), a[0].vom_kunden, a[0].art_name().as_str()), ("Mia Köhler", true, "E-Mail"));
        assert!(a[2].intern && a[2].art_name() == "Interne Notiz");
        assert_eq!(c.laden(190, a[0].id, a[0].dateien[0].id).unwrap()[..6], *b"Laptop");
        assert!(matches!(c.laden(190, a[0].id, 1), Err(Fehler::Fehlt(_))));
        let m = c.mehr(&t, ich.id).unwrap();
        assert_eq!((m.tags.len(), m.punkte.len(), m.abo), (1, 3, Some(902)));
        assert_eq!(m.kunde.unwrap().mail, "mia@firma.example");

        c.tag(190, "neu", true).unwrap();
        c.tag(190, "onboarding", false).unwrap();
        c.abonnieren(190, m.abo).unwrap();
        c.punkt_setzen(904, true).unwrap();
        c.punkt_weg(903).unwrap();
        c.punkt_dazu(&t, "Headset").unwrap();
        c.verknuepfen(190, "48211").unwrap();
        let m = c.mehr(&t, ich.id).unwrap();
        assert_eq!((m.tags, m.abo), (vec!["neu".to_string()], None));
        assert_eq!(
            m.punkte.iter().map(|p| (p.text.as_str(), p.erledigt)).collect::<Vec<_>>(),
            [("Laptop einrichten", true), ("Zugang zur Warenwirtschaft", false), ("Headset", false)]
        );
        assert_eq!(m.verknuepft[0].ticket.id, 211);
        c.loesen(190, "normal", 211).unwrap();
        assert!(c.mehr(&t, ich.id).unwrap().verknuepft.is_empty());
        let v = c.verlauf(190).unwrap();
        assert_eq!(v.last().unwrap().text, "Ticket angelegt");
        assert!(v.iter().any(|s| s.text == "Checkliste: Laptop einrichten abgehakt" && s.wer == "Pascal Beispiel"));
        assert_eq!(c.glocken().unwrap().iter().filter(|g| !g.gesehen).count(), 1);
        c.glocken_aus().unwrap();
        assert!(c.glocken().unwrap().iter().all(|g| g.gesehen));
    }

    #[test]
    fn eigene_status() {
        let l = auswahl(&json!([
            {"id": 1, "name": "new", "state_type_id": 1},
            {"id": 7, "name": "Beim \"Lieferanten\"", "state_type_id": 3},
            {"id": 8, "name": "Erledigt", "state_type_id": 5},
            {"id": 5, "name": "merged", "state_type_id": 6},
        ]));
        assert_eq!(offen_frage(&l), r#"state.name:("new" OR "Beim  Lieferanten ")"#);
        assert_eq!(status_frage(&l, &[Lage::Geloest], ""), r#"state.name:("Erledigt")"#);
        assert!(l[1].wartet() && l[2].lage() == Lage::Geloest);
        assert!(offen_frage(&[]).contains("pending close"));
    }

    #[test]
    fn mehrere_empfaenger_und_unklares() {
        let b = Beitrag { an: "a@b.example; c@d.example".into(), cc: " e@f.example ;".into(), ..notiz(Weg::Mail, "x") };
        let v = beitrag(&b, false);
        assert_eq!((text(&v, "to"), text(&v, "cc")), ("a@b.example, c@d.example", "e@f.example"));
        assert!(matches!(pruefe(502, ""), Err(Fehler::Antwort(_))));
    }

    #[test]
    fn aendern_schreiben_anlegen() {
        let mut c = erfunden();
        let tisch = c.tisch().unwrap();
        let bis = z(30, 9, 30);
        let warten = Aenderung::Status(tisch.status_id("pending reminder").unwrap(), Some(bis));
        assert_eq!(c.aendern(213, &warten).unwrap().warten, Some(bis));
        for a in [Aenderung::Prio(1), Aenderung::Besitzer(3), Aenderung::Gruppe(2), Aenderung::Titel("Neu".into())] {
            assert!(a.steht_in(&c.aendern(213, &a).unwrap()));
        }
        assert_eq!(c.verlauf(213).unwrap()[0].text, "Titel: Speichern auf Laufwerk D: nicht möglich → Neu");
        let zu = Aenderung::Status(tisch.status_id("closed").unwrap(), None);
        let mut b = notiz(Weg::Intern, "Nur für uns");
        b.beilagen = vec![Beilage { name: "bild.png".into(), daten: vec![0, 255, 128] }];
        assert_eq!(c.schreiben(213, &b, Some(&zu)).unwrap().lage, Lage::Geloest);
        let a = c.artikel(213).unwrap().pop().unwrap();
        assert!(a.intern && !a.vom_kunden);
        assert_eq!(c.laden(213, a.id, a.dateien[0].id).unwrap(), [0, 255, 128]);
        let neu = NeuesTicket {
            titel: "Maus fehlt".into(),
            kunde: Kunde::Mail("jana@firma.example".into()),
            gruppe: 1,
            prio: 3,
            besitzer: 2,
            tags: "a, b".into(),
            beitrag: notiz(Weg::Telefon, "Sie braucht eine Maus."),
        };
        let t = c.anlegen(&neu).unwrap();
        assert_eq!((t.kunde.as_str(), t.prio, t.besitzer, t.lage), ("Jana Weber", 3, 2, Lage::Neu));
        assert!(c.artikel(t.id).unwrap()[0].vom_kunden);
        c.makro(2, &[t.id]).unwrap();
        assert_eq!(c.ticket(t.id).unwrap().lage, Lage::Arbeit);
        c.zusammenfuehren(t.id, "48213").unwrap();
        assert!(c.zusammenfuehren(213, "48213").is_err());
        assert_eq!(c.leute("jan").unwrap()[0].mail, "jana@firma.example");
        assert!(c.vom_kunden(4).unwrap().len() > 10);
    }

    #[test]
    fn antworten_gehen_an_den_absender() {
        let v = |sender: &str, art: &str, intern: bool| {
            json!({"sender": sender, "type": art, "internal": intern, "from": "\"Weber, Jana\" <jana@firma.example>",
                "to": "Hilfe <hilfe@nordwind.example>, x", "reply_to": null})
        };
        assert_eq!(antwort_an(&v("Customer", "email", false)), "jana@firma.example");
        assert_eq!(antwort_an(&v("Agent", "email", false)), "hilfe@nordwind.example");
        for (wer, art, intern) in [("System", "email", false), ("Customer", "phone", false), ("Agent", "email", true)] {
            assert_eq!(antwort_an(&v(wer, art, intern)), "");
        }
        let mut a = v("Customer", "email", false);
        a["reply_to"] = json!("a@b.example, Tom <c@d.example>");
        assert_eq!(antwort_an(&a), "a@b.example, c@d.example");
        a["reply_to"] = json!("kaputt");
        assert_eq!(antwort_an(&a), "jana@firma.example");

        let artikel = |vom_kunden: bool, an: &str, antwort_an: &str| Artikel {
            id: 1,
            von: String::new(),
            an: an.into(),
            text: String::new(),
            intern: false,
            art: "email".into(),
            vom_kunden,
            antwort_an: antwort_an.into(),
            zeit: None,
            dateien: vec![],
        };
        let kunde = artikel(true, "Hilfe <hilfe@firma.example>", "jana@nord.example");
        let kollege = |an: &str| artikel(false, "", an);
        let an = |b: Artikel| naechste_mail_an(&[&kunde, &b]).unwrap();
        assert_eq!(an(kollege("Hilfe@firma.example")), "jana@nord.example");
        assert_eq!(an(kollege("hilfe@firma.example, tom@nord.example")), "tom@nord.example");
        assert_eq!(an(kollege("tom@nord.example")), "tom@nord.example");
        assert_eq!(naechste_mail_an(&[&kollege("")]), None);
    }

    #[test]
    fn erster_punkt_und_gruppen_ohne_verwalter() {
        let neu = r#"{"id":5,"assets":{"ChecklistItem":{"9":{"id":9,"checklist_id":5,"text":""}}}}"#;
        let (band, gefragt) = Band::neu(&[(200, r#"{"id":7,"state_id":2}"#), (201, neu), (200, "{}")]);
        let mut c = Zammad::mit(band, "", berlin);
        let t = c.ticket(7).unwrap();
        c.punkt_dazu(&t, "Headset").unwrap();
        assert_eq!(gefragt.borrow()[2], r#"PUT /api/v1/checklist_items/9 {"text":"Headset"}"#);
        assert_eq!(gefragt.borrow().len(), 3);

        let gruppen =
            r#"{"assets":{"Group":{"2":{"id":2,"name":"Lager","active":true},"1":{"id":1,"name":"IT","email_address_id":3}}}}"#;
        let (ich, leer) = (r#"{"id":3}"#, "[]");
        let (band, _) = Band::neu(&[
            (200, ich),
            (200, leer),
            (200, leer),
            (403, "{}"),
            (200, gruppen),
            (200, leer),
            (200, leer),
            (200, leer),
        ]);
        let g = Zammad::mit(band, "", berlin).tisch().unwrap().gruppen;
        assert_eq!(g.iter().map(|g| (g.id, g.mail)).collect::<Vec<_>>(), [(1, true), (2, false)]);
    }

    /// Eine Notiz darf nie ohne `internal` hinausgehen, eine Mail nie ohne Empfänger.
    #[test]
    fn was_genau_hinausgeht() {
        let t = r#"{"id":7,"state_id":2,"owner_id":1}"#;
        let (band, gefragt) = Band::neu(&[(200, t), (200, t), (200, t), (200, t)]);
        let mut c = Zammad::mit(band, "/hilfe/", berlin);
        c.schreiben(7, &notiz(Weg::Intern, "geheim"), None).unwrap();
        let mut m = notiz(Weg::Mail, "Hallo");
        m.an = "jana@firma.example".into();
        c.schreiben(7, &m, Some(&Aenderung::Status(3, Some(z(24, 8, 0))))).unwrap();
        // Zammad gibt den alten Besitzer zurück: Dann gilt es nicht als erledigt.
        assert!(matches!(c.aendern(7, &Aenderung::Besitzer(5)), Err(Fehler::Abgelehnt(..))));
        assert!(c.aendern(7, &Aenderung::Besitzer(0)).is_ok());
        let g = gefragt.borrow();
        let v = |i: usize| -> Value { serde_json::from_str(g[i].splitn(3, ' ').nth(2).unwrap()).unwrap() };
        assert!(g[0].starts_with("PUT /hilfe/api/v1/tickets/7?expand=true "));
        assert_eq!(v(0)["article"], json!({"body": "geheim", "content_type": "text/plain", "type": "note", "internal": true}));
        assert_eq!(v(1)["article"]["to"], "jana@firma.example");
        assert_eq!((&v(1)["article"]["internal"], &v(1)["article"]["type"]), (&json!(false), &json!("email")));
        assert_eq!(v(1)["pending_time"], "2026-12-24T07:00:00Z");
        assert_eq!(v(3), json!({"owner_id": 1}));
    }

    #[test]
    fn fehler_als_satz() {
        let mal = |status, antwort: &str| {
            let (band, _) = Band::neu(&[(status, antwort)]);
            satz(&Zammad::mit(band, "", berlin).ticket(1).unwrap_err())
        };
        assert_eq!(mal(422, r#"{"error":"x","error_human":"Titel fehlt"}"#), "Zammad hat abgelehnt: Titel fehlt");
        assert_eq!(mal(422, "<html>"), "Zammad hat abgelehnt.");
        assert!(mal(401, "").contains("Einstellungen"));
        assert!(mal(403, "").starts_with("Dein Zammad-Konto darf das nicht"));
        assert!(mal(302, "").contains("https://"));
        assert!(mal(500, "").contains("500"));
        assert!(mal(200, "<html>Hallo</html>").contains("kein Zammad"));
        assert!(mal(200, "[]").contains("kam nicht zurück"));
        // Ohne Recht auf eine Auswahlliste geht der Rest trotzdem, ohne Verbindung nicht.
        let (band, _) = Band::neu(&[(200, r#"{"id":2,"firstname":"Pascal"}"#), (403, "")]);
        assert!(matches!(Zammad::mit(band, "", berlin).tisch(), Err(Fehler::Netz(_))));
        let nein = [
            (200, r#"{"id":2,"firstname":"Pascal"}"#),
            (403, ""),
            (403, ""),
            (403, ""),
            (403, ""),
            (403, ""),
            (403, ""),
            (403, ""),
        ];
        let (band, _) = Band::neu(&nein);
        assert_eq!(Zammad::mit(band, "", berlin).tisch().unwrap().team.len(), 1);
        // Abgebrochen beim Senden: Niemand weiß, ob es ankam.
        let (band, _) = Band::neu(&[]);
        assert!(
            satz(&Zammad::mit(band, "", berlin).schreiben(1, &notiz(Weg::Intern, "x"), None).unwrap_err()).contains("Verlauf")
        );
    }

    #[test]
    fn fremde_texte_und_luecken() {
        let t = "{\"id\":\"9\",\"title\":\"\u{202E}a\\u0000b\",\"state_id\":99,\"created_at\":\"quatsch\",\"customer\":null}";
        let a = "[{\"id\":1,\"body\":\"<script>x()</script><b>Hallo</b><img src=//boese.example>\",\"content_type\":\"text/html\",\"attachments\":[{\"id\":3,\"size\":12},{}]},7]";
        let (band, _) = Band::neu(&[(200, t), (200, a)]);
        let mut c = Zammad::mit(band, "", berlin);
        let t = c.ticket(9).unwrap();
        assert_eq!((t.titel.as_str(), t.von().as_str(), t.angelegt, t.schild().as_str()), ("a b", "", None, "#9"));
        let a = c.artikel(9).unwrap();
        assert_eq!((a[0].text.as_str(), a[0].von.as_str(), a[0].dateien[0].groesse), ("Hallo", "Zammad", Some(12)));
        assert_eq!(a[0].dateien[1].name, "Anhang");
    }

    #[test]
    fn zeiten_und_adressen() {
        let j = z(23, 12, 0);
        for (w, s) in [
            (z(23, 12, 0), "gerade eben"),
            (z(23, 11, 1), "vor 59 Min."),
            (z(22, 13, 0), "vor 23 Std."),
            (z(22, 11, 0), "vor 1 Tag"),
            (z(20, 12, 0), "vor 3 Tagen"),
            (z(1, 12, 0), "1.12.2026"),
        ] {
            assert_eq!(alter(j, w), s);
        }
        assert_eq!(frist(j, z(23, 14, 5)), ("fällig in 2 Std.".into(), false));
        assert_eq!(frist(j, z(23, 11, 50)), ("seit 10 Min. fällig".into(), true));
        assert_eq!(morgen(j), z(24, 8, 0));
        for gut in ["a@b.example", " jana.weber@firma.example "] {
            assert!(mail_ok(gut), "{gut}");
        }
        for schlecht in
            ["", "a", "@b.example", "a@", "a@b", "a@b..example", "a b@c.example", "a@b.example,c@d.example", "a@@b.example"]
        {
            assert!(!mail_ok(schlecht), "{schlecht}");
        }
        assert_eq!(empfaenger("Jana <jana@b.example>, c@d.example;").unwrap(), ["jana@b.example", "c@d.example"]);
        assert_eq!(empfaenger("jana@b.example, unsinn"), None);
        assert_eq!(empfaenger(" , "), None);
        assert_eq!(felder(&[("q", "ä b&c")]), "q=%C3%A4%20b%26c");
    }

    #[test]
    fn textbausteine() {
        let mut c = erfunden();
        let tisch = c.tisch().unwrap();
        let (t, k) = (c.ticket(213).unwrap(), person(&json!({"id": 4, "firstname": "Jana"})));
        assert_eq!(einsetzen(&tisch.bausteine[0], &t, Some(&k), &tisch.ich), "Hallo Jana,\n\ndanke für deine Nachricht.");
        assert_eq!(einsetzen(&tisch.bausteine[0], &t, None, &tisch.ich), "Hallo ,\n\ndanke für deine Nachricht.");
    }
}
