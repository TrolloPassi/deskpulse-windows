//! Echte Postfächer und Kalender.
//!
//! Oben steht `Server`, darunter ist austauschbar, womit gesprochen wird: `ews` für
//! Exchange, `jmap` für den offenen Standard, `imap` für alle anderen, dann nur mit Mails. Wer den Server wechselt, wechselt nur das.
//! Daneben stehen `zammad` für Tickets und `proxmox` für Server, ihre Zugänge liegen im `tresor`.

pub mod anzeige;
pub mod ausweis;
pub mod domino;
pub mod ews;
pub mod fernstart;
pub mod finden;
pub mod graph;
pub mod imap;
pub mod jmap;
pub mod lager;
pub mod launisch;
pub mod mehrere;
pub mod meldung;
pub mod netz;
pub mod neues;
pub mod probe;
pub mod proxmox;
pub mod proxmox_probe;
pub mod royal;
pub mod ruhe;
pub mod seiten;
pub mod siegel;
pub mod speicher;
pub mod termin;
pub mod testserver;
pub mod ticketprobe;
pub mod tresor;
pub mod verzeichnis;
pub mod wegweiser;
mod xml;
pub mod zammad;
pub mod zeit;

use deskpulse_kern::{
    datum::Datum,
    gestalt::{self, Link, Marke},
    mail::{Anhang, Antwort, Art, Einladung, Fahne, Inhalt, Reihe, Tat},
};
use deskpulse_kern::{frei::Zeitraum, mail::Wer};
use deskpulse_kern::{t, tf};
use zeit::Zeit;

#[derive(Clone, Debug, PartialEq)]
pub enum Fehler {
    /// Der Server ist nicht zu erreichen, mit dem Grund.
    Netz(String),
    /// Die Verbindung wäre nicht sicher.
    Unsicher(String),
    Anmeldung,
    /// Der Server kann oder erlaubt das nicht.
    Fehlt(String),
    /// Die Antwort war anders als erwartet.
    Antwort(String),
    /// Der Server lehnt ab: sein Kürzel und sein Wortlaut. Darin können Namen stehen.
    Abgelehnt(String, String),
}

impl Fehler {
    pub fn text(&self) -> String {
        match self {
            Self::Netz(s) => tf!("Keine Verbindung: {s}"; s),
            Self::Unsicher(s) => tf!("Nicht sicher: {s}"; s),
            Self::Anmeldung => t!("Der Server nimmt diese Anmeldung nicht an.").into(),
            // Diese Sätze stehen für sich, es ging ja nicht um etwas, das es nicht gibt.
            Self::Fehlt(s) if [domino::vielleicht_gesendet(), domino::schon_abgelehnt()].contains(&s.as_str()) => s.clone(),
            Self::Fehlt(s) => tf!("Geht hier nicht: {s}"; s),
            Self::Antwort(s) => tf!("Unerwartete Antwort: {s}"; s),
            Self::Abgelehnt(k, s) => tf!("Der Server lehnt ab: {k} {s}"; k, s),
        }
    }
}

pub type Erg<T> = Result<T, Fehler>;

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Ordner {
    pub id: String,
    pub name: String,
    pub art: Art,
    /// 0 liegt direkt im Postfach. Unterordner folgen gleich auf ihren Ordner.
    pub tiefe: usize,
    pub gesamt: usize,
    pub ungelesen: usize,
}

/// Was in der Liste steht.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Kopf {
    pub id: String,
    pub von: String,
    pub betreff: String,
    pub vorschau: String,
    pub eingang: Zeit,
    pub gelesen: bool,
    pub fahne: Fahne,
    pub beantwortet: bool,
    pub kategorien: Vec<String>,
    pub anhang: bool,
    pub wichtig: bool,
    /// Gleich bei allen Mails, die zusammengehören.
    pub unterhaltung: String,
}

/// Ein Stück einer Mailliste.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stueck {
    pub mails: Vec<Kopf>,
    /// Dahinter kommt nichts mehr.
    pub ende: bool,
}

/// Was eine Suche fand.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Treffer {
    /// Mit der Kennung des Ordners, in dem die Mail liegt.
    pub mails: Vec<(String, Kopf)>,
    /// Es gibt noch ältere, die der Server nicht mitgeschickt hat.
    pub mehr: bool,
    /// So viele Ordner ließen sich nicht durchsuchen.
    pub fehlen: usize,
}

/// Was dazukommt, wenn man eine Mail öffnet.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Brief {
    pub adresse: String,
    pub an: Vec<Wer>,
    pub cc: Vec<Wer>,
    pub bcc: Vec<Wer>,
    pub inhalt: Inhalt,
    pub anhaenge: Vec<Anhang>,
    /// Der Mailserver hält den Absender für gefälscht.
    pub gefaelscht: bool,
    /// Exchange weiß sicher, dass sie jemand aus der Firma schrieb, auch mit einer anderen Domäne in der Adresse.
    #[serde(default)]
    pub innen: bool,
    /// Nur bei Entwürfen wichtig: Lesebestätigung und spätere Sendezeit. Ältere Dateien im Zwischenspeicher kennen beides nicht.
    #[serde(default)]
    pub quittung: bool,
    #[serde(default)]
    pub spaeter: Option<Zeit>,
    /// Wohin Antworten sollen, wenn der Absender es anders möchte (Reply-To).
    pub antwort_an: Vec<Wer>,
    pub einladung: Option<Einladung>,
}

/// Eine Mail auf dem Weg hinaus oder in die Entwürfe.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ausgang {
    pub an: Vec<String>,
    pub cc: Vec<String>,
    pub bcc: Vec<String>,
    pub betreff: String,
    pub text: String,
    /// Was darin fett, kursiv oder unterstrichen ist.
    pub gestalt: Vec<Marke>,
    pub links: Vec<Link>,
    /// Wie breit ein Bild im Text zu sehen sein soll, nach dem Namen der Datei.
    pub breiten: Vec<(String, u32)>,
    pub wichtig: bool,
    /// Wer sie liest, soll das bestätigen.
    pub quittung: bool,
    /// Erst dann schickt der Server sie ab, auch wenn die App zu ist.
    pub spaeter: Option<Zeit>,
    /// Name und Inhalt.
    pub dateien: Vec<(String, Vec<u8>)>,
    /// Die Mail, auf der sie aufbaut. Ihr Text hängt danach darunter.
    pub auf: Option<(String, Antwort)>,
    /// Der Entwurf, den sie ersetzt.
    pub alt: Option<String>,
    /// Das geteilte Postfach, in dessen Namen sie hinausgeht. Ohne das eigene.
    pub postfach: Option<String>,
    /// Nur beim Sichern: Von wem sie kommen soll, wenn dieses Postfach gerade fehlt. Der Entwurf liegt dann im eigenen.
    pub absender: Option<String>,
}

impl Ausgang {
    /// Der Text als HTML, mit den Bildern darin. `quelle` sagt, wo eins liegt. Dazu die Stellen derer, die im Text stehen.
    pub(crate) fn html(&self, quelle: impl Fn(&str, &[u8]) -> String) -> (String, Vec<usize>) {
        let (mut html, mut drin) = (gestalt::als_html_mit(&self.text, &self.gestalt, &self.links), vec![]);
        for (i, (name, daten)) in self.dateien.iter().enumerate() {
            let soll = self.breiten.iter().find(|(n, _)| n == name).map(|(_, b)| *b);
            if let Some(h) = gestalt::bild_hinein(&html, name, &quelle(name, daten), gestalt::png_breite(daten), soll) {
                html = h;
                drin.push(i);
            }
        }
        (html, drin)
    }
}

/// Wer außerhalb der Firma eine automatische Antwort bekommt.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Aussen {
    #[default]
    Niemand,
    /// Nur wer in den eigenen Kontakten steht.
    Bekannte,
    Alle,
}

/// Die automatische Antwort, solange man weg ist. Die Texte sind HTML, so wie der Server sie hat.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Abwesend {
    pub an: bool,
    /// Nur in dieser Zeit. Ohne gilt sie, bis jemand sie ausschaltet.
    pub zeit: Option<Spanne>,
    pub innen: String,
    pub aussen: String,
    pub wer: Aussen,
}

impl Abwesend {
    /// Gehen jetzt Antworten hinaus oder später noch?
    pub fn gilt(&self, jetzt: Zeit) -> bool {
        self.an && self.zeit.is_none_or(|(_, bis)| bis > jetzt)
    }
}

/// Ein Postfach, das sich mehrere teilen.
#[derive(Clone, Debug, PartialEq)]
pub struct Geteilt {
    pub name: String,
    pub adresse: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Eintrag {
    pub id: String,
    pub titel: String,
    pub ort: String,
    pub von: Zeit,
    /// Bei ganzen Tagen der Anfang des Tages danach.
    pub bis: Zeit,
    pub ganztags: bool,
    /// Einer aus einer Serie.
    pub serie: bool,
    /// Eine Einladung ohne Antwort.
    pub offen: bool,
    /// So viele Minuten vorher erinnert der Kalender.
    pub erinnerung: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Raum {
    pub id: String,
    pub name: String,
    pub adresse: String,
    /// Plätze und Ort, soweit bekannt.
    pub info: String,
}

/// Jemand aus dem Adressbuch.
#[derive(Clone, Debug, PartialEq)]
pub struct Person {
    pub name: String,
    pub adresse: String,
    pub abteilung: String,
    pub telefon: String,
}

pub type Spanne = (Zeit, Zeit);

/// Hundert nimmt Exchange höchstens.
pub const LEUTE_JE_FRAGE: usize = 50;

/// Was der Server von sich aus sagt. Nur, dass sich etwas tat, nicht was.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Meldung {
    /// Ab jetzt kommt alles sofort. Was vorher war, muss man selbst nachholen.
    Steht,
    Mails,
    Kalender,
}

/// Warum eine Wache aufhört.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ende {
    /// Niemand hört mehr zu, oder es gibt nichts mehr zu melden.
    Zu,
    /// Der Server nimmt die Anmeldung nicht. `lief`: Vorher hat er sie genommen.
    Anmeldung { lief: bool },
    /// Er lehnt etwas anderes ab.
    Nein,
}

/// Läuft in einem eigenen Faden, bis die Funktion `false` sagt oder es keinen Sinn mehr hat.
pub type Wache = Box<dyn FnOnce(&mut dyn FnMut(Meldung) -> bool) -> Ende + Send>;

const NUR_LESEN: fn() -> Fehler = || Fehler::Fehlt(t!("Bei diesem Server liest DeskPulse bisher nur.").into());

/// Eine offene Aufgabe.
#[derive(Clone, Debug, PartialEq)]
pub struct Aufgabe {
    pub id: String,
    pub titel: String,
    pub faellig: Option<Datum>,
    /// Ist sie erledigt, kommt die nächste.
    pub serie: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum AufgabeTat {
    Neu(String, Option<Datum>),
    Erledigt(String, bool),
}

/// Jemand aus den eigenen Kontakten.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Kontakt {
    pub id: String,
    pub name: String,
    pub adresse: String,
    pub firma: String,
    pub telefon: String,
    pub handy: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum KontaktTat {
    Neu(Kontakt),
    Aendern { alt: Kontakt, neu: Kontakt },
    Weg(String),
}

/// Eine Regel für den Posteingang, zum Ansehen.
#[derive(Clone, Debug, PartialEq)]
pub struct Regel {
    pub id: String,
    pub name: String,
    pub an: bool,
    /// Wann sie gilt, in Worten. Leer heißt immer.
    pub wenn: String,
    /// Die Kennung des Ordners, in den sie Mails legt.
    pub nach: Option<String>,
    /// Was sie sonst tut, in Worten.
    pub tut: String,
    /// Die kleinste kommt zuerst dran.
    pub rang: i32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Regeln {
    pub liste: Vec<Regel>,
    /// Outlook führt sie, von hier aus ändert sich dann nichts.
    pub von_outlook: bool,
}

/// Öffnet eine weitere Leitung zum selben Postfach. Dauert, also in einem eigenen Faden aufrufen.
pub type Zweite = Box<dyn FnOnce() -> Erg<Box<dyn Server>> + Send>;

pub trait Server {
    /// Name und Version, wie der Server sie nennt.
    fn version(&self) -> String;
    /// Der Name des Servers im Netz, zum Anzeigen. Leer, wenn es keinen gibt.
    fn rechner(&self) -> String {
        String::new()
    }
    /// Was hier fehlt, obwohl die Verbindung steht. Es steht in den Einstellungen neben dem Server.
    fn hinweis(&mut self) -> Option<&'static str> {
        None
    }
    /// Über IMAP gibt es weder Kalender noch Räume. Dann zeigt die App auch keinen.
    fn nur_mails(&self) -> bool {
        false
    }
    fn ordner(&mut self) -> Erg<Vec<Ordner>>;
    /// Geteilte Postfächer, die der Server von sich aus nennt.
    fn geteilte(&mut self) -> Vec<Geteilt> {
        vec![]
    }
    /// Ging dieses Postfach zuletzt nicht auf, und könnte ein anderer Benutzer das ändern?
    fn anmeldung_fehlt(&self, _adresse: &str) -> Option<mehrere::Grund> {
        None
    }
    /// Postfächer, deren Anmeldung der Server mittendrin nicht mehr nimmt. Jedes kommt nur einmal.
    fn neu_abgelehnt(&mut self) -> Vec<(String, mehrere::Grund)> {
        vec![]
    }
    /// Die Ordner eines geteilten Postfachs. Ihre Mails gehen danach wie die eigenen.
    fn ordner_von(&mut self, _adresse: &str) -> Erg<Vec<Ordner>> {
        Err(Fehler::Fehlt(t!("Dieser Server kennt keine geteilten Postfächer.").into()))
    }
    /// Legt einen Ordner in diesen hinein. Ohne Kennung ganz oben, ohne Adresse ins eigene Postfach.
    fn ordner_anlegen(&mut self, _in: Option<&str>, _postfach: Option<&str>, _name: &str) -> Erg<()> {
        Err(NUR_LESEN())
    }
    /// Gibt einem eigenen Ordner einen anderen Namen.
    fn ordner_umbenennen(&mut self, _id: &str, _name: &str) -> Erg<()> {
        Err(NUR_LESEN())
    }
    /// Legt einen Ordner samt Inhalt in einen anderen.
    fn ordner_verschieben(&mut self, _id: &str, _ziel: &str) -> Erg<()> {
        Err(NUR_LESEN())
    }
    /// Löscht einen Ordner samt Inhalt, er liegt danach nicht mehr unter den gelöschten.
    fn ordner_loeschen(&mut self, _id: &str) -> Erg<()> {
        Err(NUR_LESEN())
    }
    /// Alle Mails in diesem Ordner gelten danach als gelesen.
    fn alle_gelesen(&mut self, _id: &str) -> Erg<()> {
        Err(NUR_LESEN())
    }
    /// Löscht alles, was in dem Ordner liegt, auch seine Unterordner. Er selbst bleibt.
    fn ordner_leeren(&mut self, _id: &str) -> Erg<()> {
        Err(NUR_LESEN())
    }
    /// Die Kategorien, die jemand in Outlook angelegt hat, mit der Nummer ihrer Farbe.
    fn kategorien(&mut self) -> Erg<Vec<(String, i32)>> {
        Ok(vec![])
    }
    /// Legt eine Kategorie an, die auch Outlook kennt.
    fn kategorie_neu(&mut self, _name: &str, _farbe: i32) -> Erg<()> {
        Err(NUR_LESEN())
    }
    /// Die neuesten zuerst.
    fn mails(&mut self, ordner: &str, ab: usize, anzahl: usize) -> Erg<Stueck>;
    /// Dasselbe in einer anderen Reihenfolge oder nur ein Teil davon.
    fn mails_sortiert(&mut self, ordner: &str, wie: Reihe, ab: usize, anzahl: usize) -> Erg<Stueck> {
        if wie == Reihe::default() {
            return self.mails(ordner, ab, anzahl);
        }
        Err(Fehler::Fehlt(t!("Dieser Server kann nicht sortieren und filtern.").into()))
    }
    /// Sucht alle Wörter in diesen Ordnern, auch mitten in den Mails. Je Ordner höchstens `je`, die neuesten.
    /// Ein Ordner, der sich nicht durchsuchen lässt, fehlt nur.
    fn suchen(&mut self, _text: &str, _ordner: &[String], _je: usize) -> Erg<Treffer> {
        Err(Fehler::Fehlt(t!("Dieser Server kann nicht suchen.").into()))
    }
    fn mail(&mut self, id: &str) -> Erg<Brief>;
    /// Mehrere auf einmal, in derselben Reihenfolge. Wo jede Frage einzeln dauert, spart das fast die ganze Zeit.
    fn mehrere(&mut self, ids: &[String]) -> Vec<Erg<Brief>> {
        ids.iter().map(|id| self.mail(id)).collect()
    }
    /// Hält die Leitung offen, wenn länger niemand etwas wollte. Sonst wartet der nächste Klick auf eine neue Anmeldung.
    fn wachhalten(&mut self) {}
    /// Für alles im Hintergrund, damit niemand darauf wartet. Nichts, wo die eine genügt.
    fn zweite(&self) -> Option<Zweite> {
        None
    }
    /// Der eigene Kalender, `bis` gehört nicht mehr dazu. Serien kommen als einzelne Termine.
    fn termine(&mut self, von: Datum, bis: Datum) -> Erg<Vec<Eintrag>>;
    /// Der Kalender eines anderen, nur zum Ansehen. Ohne Freigabe bleiben die Zeiten, wann er beschäftigt ist.
    fn termine_von(&mut self, adresse: &str, von: Datum, bis: Datum) -> Erg<Vec<Eintrag>> {
        Ok(anzeige::nur_zeiten(self.zeiten(adresse, von, bis)?))
    }
    /// Alles zu einem Termin, erst wenn ihn jemand öffnet.
    fn termin(&mut self, _id: &str) -> Erg<termin::Details> {
        Err(Fehler::Fehlt(t!("Mehr zeigt dieser Server zu Terminen noch nicht.").into()))
    }
    /// Anlegen, ändern, löschen, antworten. Kommt erst zurück, wenn der Server es bestätigt hat.
    fn termin_tun(&mut self, _was: &termin::Tun) -> Erg<()> {
        Err(Fehler::Fehlt(t!("Auf diesem Server lassen sich Termine noch nicht ändern.").into()))
    }
    fn raeume(&mut self) -> Erg<Vec<Raum>>;
    /// Sucht im Adressbuch nach allen Wörtern. Kommt nur mit den ersten Treffern zurück.
    fn personen(&mut self, text: &str) -> Erg<Vec<Person>>;
    /// Ob hinter der Adresse ein Postfach der eigenen Firma steckt, auch wenn deren Ende anders lautet.
    fn kollege(&mut self, _adresse: &str) -> bool {
        false
    }
    /// Wann ein Raum belegt ist und wofür. Der Text ist leer, wenn der Server ihn nicht nennt oder der Termin privat ist.
    fn belegt(&mut self, raum: &Raum, von: Datum, bis: Datum) -> Erg<Vec<(Spanne, String)>>;
    /// So viele Räume beantwortet der Server mit einer einzigen Frage.
    fn raeume_je_frage(&self) -> usize {
        1
    }
    /// Wie `belegt`, für mehrere Räume in ihrer Reihenfolge.
    fn belegt_viele(&mut self, raeume: &[Raum], von: Datum, bis: Datum) -> Vec<Erg<Vec<(Spanne, String)>>> {
        raeume.iter().map(|r| self.belegt(r, von, bis)).collect()
    }
    /// Wann jemand aus der Firma beschäftigt ist. Nur die Zeiten, `bis` gehört nicht mehr dazu.
    fn zeiten(&mut self, _adresse: &str, _von: Datum, _bis: Datum) -> Erg<Vec<Zeitraum>> {
        Err(Fehler::Fehlt(t!("Dieser Server zeigt nicht, wer frei ist.").into()))
    }
    /// Wie `zeiten`, für mehrere in ihrer Reihenfolge. Höchstens `LEUTE_JE_FRAGE` auf einmal.
    fn zeiten_viele(&mut self, adressen: &[&str], von: Datum, bis: Datum) -> Vec<Erg<Vec<Zeitraum>>> {
        adressen.iter().map(|a| self.zeiten(a, von, bis)).collect()
    }
    /// Die ganze Mail, wie sie in einer .eml-Datei steht.
    fn mail_datei(&mut self, _id: &str) -> Erg<Vec<u8>> {
        Err(NUR_LESEN())
    }
    /// Der Inhalt eines Anhangs.
    fn anhang(&mut self, _id: &str) -> Erg<Vec<u8>> {
        Err(NUR_LESEN())
    }
    /// Ändert eine Mail. `ziel` ist der Ordner bei `Tat::Nach`. Heißt sie danach anders, kommt die neue Kennung zurück.
    fn aendern(&mut self, _id: &str, _tat: Tat, _ziel: &str) -> Erg<Option<String>> {
        Err(NUR_LESEN())
    }
    /// Ändert mehrere Mails gleich. Zurück kommt je Mail eine Antwort, in derselben Reihenfolge.
    fn aendern_viele(&mut self, ids: &[String], tat: Tat, ziel: &str) -> Vec<Erg<Option<String>>> {
        ids.iter().map(|id| self.aendern(id, tat, ziel)).collect()
    }
    fn senden(&mut self, _mail: &Ausgang) -> Erg<()> {
        Err(NUR_LESEN())
    }
    /// Legt die Mail zu den Entwürfen.
    fn entwurf(&mut self, _mail: &Ausgang) -> Erg<()> {
        Err(NUR_LESEN())
    }
    /// Die automatische Antwort des eigenen Postfachs.
    fn regeln(&mut self) -> Erg<Regeln> {
        Err(Fehler::Fehlt(t!("Dieser Server kennt keine Regeln.").into()))
    }
    /// Alles von dieser Adresse soll in diesen Ordner.
    fn regel_neu(&mut self, _von: &str, _ordner: &str) -> Erg<()> {
        Err(NUR_LESEN())
    }
    fn regel_weg(&mut self, _id: &str) -> Erg<()> {
        Err(NUR_LESEN())
    }
    /// Alle offenen Aufgaben, die dringendste zuerst.
    fn aufgaben(&mut self) -> Erg<Vec<Aufgabe>> {
        Err(Fehler::Fehlt(t!("Dieser Server kennt keine Aufgaben.").into()))
    }
    fn aufgabe_tun(&mut self, _tat: &AufgabeTat) -> Erg<()> {
        Err(NUR_LESEN())
    }
    /// Die eigenen Kontakte nach dem Alphabet.
    fn kontakte(&mut self) -> Erg<Vec<Kontakt>> {
        Err(Fehler::Fehlt(t!("Dieser Server kennt keine eigenen Kontakte.").into()))
    }
    fn kontakt_tun(&mut self, _tat: &KontaktTat) -> Erg<()> {
        Err(NUR_LESEN())
    }
    fn abwesend(&mut self) -> Erg<Abwesend> {
        Err(Fehler::Fehlt(t!("Dieser Server kennt keine automatischen Antworten.").into()))
    }
    fn abwesend_setzen(&mut self, _a: &Abwesend) -> Erg<()> {
        Err(NUR_LESEN())
    }
    /// Hört zu, ob sich etwas tut. Nichts, wenn der Server oder diese Anmeldung es nicht kann.
    fn wache(&self) -> Option<Wache> {
        None
    }

    /// Dasselbe für ein geteiltes Postfach. Meldet die eigene Wache auch das, gibt es hier nichts.
    fn wache_geteilt(&self, _adresse: &str, _ordner: ews::GeteilteOrdner) -> Option<Wache> {
        None
    }
}

/// Eine flache Liste mit Eltern wird zum Baum: Unterordner hinter ihren Ordner, mit Tiefe.
/// Zuerst die bekannten Ordner, dann die eigenen nach Namen.
fn baum(flach: Vec<(Ordner, Option<String>)>) -> Vec<Ordner> {
    fn rang(a: Art) -> usize {
        [Art::Eingang, Art::Entwuerfe, Art::Gesendet, Art::Archiv, Art::Junk, Art::Geloescht]
            .iter()
            .position(|x| *x == a)
            .unwrap_or(6)
    }
    let da: std::collections::HashSet<String> = flach.iter().map(|(o, _)| o.id.clone()).collect();
    let mut offen = flach;
    offen.sort_by_cached_key(|(o, _)| (rang(o.art), o.name.to_lowercase()));
    let mut fertig: Vec<Ordner> = Vec::with_capacity(offen.len());
    // Von hinten auf den Stapel, damit der erste zuerst herauskommt.
    let (mut stapel, mut kinder): (Vec<_>, Vec<_>) =
        offen.into_iter().rev().partition(|(_, e)| e.as_ref().is_none_or(|e| !da.contains(e)));
    while let Some((o, _)) = stapel.pop() {
        let (meine, rest): (Vec<_>, Vec<_>) = kinder.into_iter().partition(|(_, e)| e.as_ref() == Some(&o.id));
        kinder = rest;
        stapel.extend(meine.into_iter().map(|(mut k, e)| {
            k.tiefe = o.tiefe + 1;
            (k, e)
        }));
        fertig.push(o);
    }
    fertig
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordner_als_baum() {
        let o = |id: &str, name: &str, art, e: Option<&str>| {
            (Ordner { id: id.into(), name: name.into(), art, tiefe: 0, gesamt: 0, ungelesen: 0 }, e.map(String::from))
        };
        let b = baum(vec![
            o("5", "Zoo", Art::Eigen, Some("wurzel")),
            o("3", "Nord", Art::Eigen, Some("2")),
            o("2", "Kunden", Art::Eigen, Some("1")),
            o("4", "Alt", Art::Eigen, Some("1")),
            o("6", "Papierkorb", Art::Geloescht, None),
            o("1", "Posteingang", Art::Eingang, Some("wurzel")),
            // Zeigen aufeinander: darf nicht hängen.
            o("8", "X", Art::Eigen, Some("9")),
            o("9", "Y", Art::Eigen, Some("8")),
        ]);
        let s: Vec<_> = b.iter().map(|o| (o.name.as_str(), o.tiefe)).collect();
        assert_eq!(s, [("Posteingang", 0), ("Alt", 1), ("Kunden", 1), ("Nord", 2), ("Papierkorb", 0), ("Zoo", 0)]);
    }
}
