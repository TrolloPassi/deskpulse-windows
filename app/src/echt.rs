//! Holt echte Mails und Termine im Hintergrund, damit das Fenster nie auf den Server wartet.
//! Was etwas ändert, kommt immer von einem Klick und läuft genau einmal.

use crate::{
    datei,
    hinten::{Geholt, Geliefert, Hinten, WACHHALTEN, taugt},
    protokoll, system, viren,
};
use deskpulse_kern::{
    datum::Datum,
    frei::{self, Zeitraum},
    kalender::Termin,
    mail::{Antwort, Art, Mail, Ordner, Reihe, Schritt, Tat, dateiname},
    text::zeigbar,
};
use deskpulse_kern::{t, tf};
use deskpulse_konto::{
    Abwesend, Aufgabe, AufgabeTat, Ausgang, Brief, Ende, Fehler, Geteilt, Kontakt, KontaktTat, Meldung, Person, Raum, Regel,
    Server, Treffer, anzeige,
    ews::GeteilteOrdner,
    finden,
    lager::{self, Abgleich, Bedarf, Lager, Zustand},
    launisch::Launisch,
    mehrere::{self, Grund, Mehrere},
    netz::Geheim,
    probe::Probe,
    ruhe, termin, testserver,
    tresor::{self, Dienst},
    verzeichnis::Ich,
    zeit,
};
use futures::channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
use std::{
    cell::Cell,
    collections::HashMap,
    hash::{DefaultHasher, Hash, Hasher},
    path::PathBuf,
    sync::{
        Arc, Mutex, OnceLock, PoisonError,
        atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed},
        mpsc::{Receiver, RecvTimeoutError, Sender, channel},
    },
    time::{Duration, Instant},
};

/// So viele Ordner durchsucht der Server auf einmal. Exchange lehnt eine Suche über mehrere Ordner ab.
const SUCHE_ORDNER: usize = 1;
/// So viele Treffer je Ordner. Mehr als 250 auf eine Suche gibt Exchange nicht her.
const SUCHE_JE: usize = 50;
/// So viele Mails ändert eine Anfrage höchstens. Dazwischen kommt anderes an die Reihe.
const AUF_EINMAL: usize = 50;
/// So oft schaut die App in den geteilten Postfächern nach, wenn sonst nichts los ist. Neue Mails meldet Exchange
/// sofort, aber nicht, was andere dort lesen und markieren.
const GETEILT_ALLE: Duration = Duration::from_secs(120);
/// Für so viele geteilte Postfächer bleibt eine eigene Leitung offen. Exchange erlaubt je Nutzer nur wenige.
const GETEILT_SOFORT: usize = 5;
/// Kommt in geteilten Postfächern viel auf einmal, holt die App es höchstens so oft.
const GETEILT_ABSTAND: Duration = Duration::from_secs(5);

#[derive(Clone, Debug, PartialEq)]
pub enum Auftrag {
    /// Ob Mails auch auf diesem PC liegen sollen. Nein löscht, was da ist.
    Lokal(bool),
    /// Mit den geteilten Postfächern aus den Einstellungen.
    Verbinden(Vec<String>),
    /// Eine geöffnete Mail.
    Mail(String),
    /// Eine Mail, die wohl gleich jemand öffnen wird. Kommt erst dran, wenn sonst nichts zu tun ist.
    Vorrat(String),
    /// Die Oberfläche hat eine neue Verbindung übernommen und nennt Ordner ab jetzt nach deren Nummern.
    Gesehen,
    /// Ordner und ab der wievielten Mail.
    Mails(usize, usize),
    /// Dasselbe in einer anderen Reihenfolge oder mit Filter.
    Sortiert(Reihe, usize, usize),
    Ordner,
    /// Wann jemand mit dieser Adresse frei ist.
    Person(String),
    /// Sucht im Adressbuch.
    Leute(String),
    /// Durchsucht alle Mails auf dem Server, ab dem soundsovielten Ordner.
    Suche(String, usize),
    /// Der Monat, der an diesem Tag beginnt.
    Monat(Datum),
    /// Der Monat aus dem Kalender eines anderen.
    Fremd(String, Datum),
    /// Eine Änderung an einer Mail.
    Schritt(Schritt),
    Anhang(Box<Holen>),
    Hinaus(Box<Post>),
    /// Wann die Räume mit diesen Adressen in dem Monat belegt sind.
    Belegt(Vec<String>, Datum),
    /// Alles rund um einen Termin: öffnen, ändern, wer Zeit hat.
    Termin(termin::Frage),
    /// Die automatische Antwort holen, oder erst ändern und dann holen.
    Abwesend(Option<Box<Abwesend>>),
    /// Die Regeln holen, oder erst eine ändern und dann holen.
    Regeln(Option<RegelTat>),
    /// Erst etwas ändern oder gleich nachsehen. Ebenso bei den Kontakten.
    Aufgaben(Option<AufgabeTat>),
    Kontakte(Option<KontaktTat>),
    /// Eine neue Kategorie mit der Nummer ihrer Farbe.
    Kategorie(String, i32),
    /// Ein neuer Ordner in diesem Ordner oder ganz oben in diesem Postfach.
    /// Ganze Mails als Dateien, je mit Kennung und Betreff.
    AlsAnhang(Vec<(String, String)>),
    NeuerOrdner {
        eltern: Option<usize>,
        konto: usize,
        name: String,
    },
    /// Der soundsovielte Ordner bekommt einen anderen Namen oder geht weg.
    OrdnerAendern(usize, OrdnerTat),
}

#[derive(Clone, Debug, PartialEq)]
pub enum RegelTat {
    /// Alles von dieser Adresse in den soundsovielten Ordner.
    Neu(String, usize),
    Weg(String),
}

#[derive(Clone, Debug, PartialEq)]
pub enum OrdnerTat {
    Umbenennen(String),
    /// In diesen Ordner zu den gelöschten. Ohne ihn ganz weg.
    Loeschen(Option<usize>),
    AlleGelesen,
    Leeren,
}

/// Ein Anhang, der auf die Platte soll.
#[derive(Clone, Debug, PartialEq)]
pub struct Holen {
    pub id: String,
    pub name: String,
    /// Wohin jemand ihn speichern will.
    pub ziel: Option<PathBuf>,
    /// Jemand hat ihn angeklickt. Sonst gehört er zu einem Entwurf und geht nie von selbst auf.
    pub oeffnen: bool,
}

/// Eine Mail, die hinaus oder zu den Entwürfen soll.
#[derive(Clone, Debug, PartialEq)]
pub struct Post {
    pub nummer: usize,
    pub senden: bool,
    pub mail: Ausgang,
    pub auf: Option<(String, Antwort)>,
    pub dateien: Vec<PathBuf>,
}

impl Auftrag {
    /// Worauf jemand gerade wartet, kommt zuerst.
    fn rang(&self) -> u8 {
        match self {
            // Alles der Reihe nach: Änderungen nennen Ordner nach ihrer Nummer, und die ist nach dem Verbinden
            // vielleicht eine andere. Sie kommen vor jedem Nachladen, sonst zeigte die Liste kurz wieder den alten Stand.
            Self::Lokal(_)
            | Self::Verbinden(_)
            | Self::Schritt(_)
            | Self::Hinaus(_)
            | Self::Abwesend(Some(_))
            | Self::Regeln(Some(_))
            | Self::Aufgaben(Some(_))
            | Self::Kontakte(Some(_))
            | Self::Kategorie(..)
            | Self::NeuerOrdner { .. }
            | Self::OrdnerAendern(..) => 0,
            Self::Mail(_) | Self::Person(_) | Self::Leute(_) | Self::Anhang(_) | Self::AlsAnhang(_) | Self::Termin(_) => 1,
            Self::Mails(..) | Self::Sortiert(..) | Self::Suche(_, 0) => 2,
            Self::Monat(_) => 3,
            Self::Ordner | Self::Abwesend(None) | Self::Regeln(None) | Self::Aufgaben(None) | Self::Kontakte(None) => 4,
            // Eine Suche geht durch alle Ordner, solange soll niemand auf den Kalender warten.
            Self::Belegt(..) | Self::Fremd(..) | Self::Suche(..) => 5,
            Self::Vorrat(_) | Self::Gesehen => 6,
        }
    }

    /// Wie es im Protokoll heißt. Was die App von selbst nachlädt, steht dort nicht.
    fn name(&self) -> Option<&'static str> {
        Some(match self {
            Self::Verbinden(_) => "Verbinden",
            Self::Mail(_) => "Mail öffnen",
            Self::Person(_) => "Person ansehen",
            Self::Leute(_) => "Im Adressbuch suchen",
            Self::Suche(_, 0) => "Auf dem Server suchen",
            Self::Schritt(s) => tat_name(s.tat),
            Self::Anhang(h) if h.ziel.is_some() => "Anhang speichern",
            Self::Anhang(_) => "Anhang öffnen",
            Self::Hinaus(p) if p.senden => "Senden",
            Self::Hinaus(_) => "Entwurf sichern",
            Self::Termin(termin::Frage::Oeffnen(_)) => "Termin öffnen",
            Self::Termin(termin::Frage::Tun(t)) => termin_name(t),
            Self::Termin(termin::Frage::Suche(..)) => "Im Kalender suchen",
            Self::Abwesend(Some(a)) if a.an => "Abwesenheit einschalten",
            Self::Abwesend(Some(_)) => "Abwesenheit ausschalten",
            Self::NeuerOrdner { .. } => "Ordner anlegen",
            Self::OrdnerAendern(_, t) => ordner_name(t),
            Self::AlsAnhang(_) => "Als Anhang weiterleiten",
            Self::Regeln(Some(RegelTat::Neu(..))) => "Regel anlegen",
            Self::Regeln(Some(RegelTat::Weg(_))) => "Regel löschen",
            Self::Kategorie(..) => "Kategorie anlegen",
            Self::Aufgaben(Some(AufgabeTat::Neu(..))) => "Aufgabe anlegen",
            Self::Aufgaben(Some(AufgabeTat::Erledigt(..))) => "Aufgabe abhaken",
            Self::Kontakte(Some(KontaktTat::Neu(_))) => "Kontakt anlegen",
            Self::Kontakte(Some(KontaktTat::Aendern { .. })) => "Kontakt ändern",
            Self::Kontakte(Some(KontaktTat::Weg(_))) => "Kontakt löschen",
            Self::Abwesend(None)
            | Self::Regeln(None)
            | Self::Aufgaben(None)
            | Self::Kontakte(None)
            | Self::Vorrat(_)
            | Self::Gesehen => return None,
            Self::Termin(_)
            | Self::Lokal(_)
            | Self::Suche(..)
            | Self::Sortiert(..)
            | Self::Fremd(..)
            | Self::Mails(..)
            | Self::Ordner
            | Self::Monat(_)
            | Self::Belegt(..) => {
                return None;
            }
        })
    }

    /// Zweimal dasselbe holen lohnt nicht, zweimal dasselbe ändern kann gewollt sein.
    fn aendert(&self) -> bool {
        matches!(
            self,
            Self::NeuerOrdner { .. }
                | Self::OrdnerAendern(..)
                | Self::Schritt(_)
                | Self::Hinaus(_)
                | Self::Abwesend(Some(_))
                | Self::Regeln(Some(_))
                | Self::Aufgaben(Some(_))
                | Self::Kontakte(Some(_))
                | Self::Kategorie(..)
                | Self::Termin(termin::Frage::Tun(_))
        )
    }
}

fn ordner_name(t: &OrdnerTat) -> &'static str {
    match t {
        OrdnerTat::Umbenennen(_) => "Ordner umbenennen",
        OrdnerTat::Loeschen(_) => "Ordner löschen",
        OrdnerTat::AlleGelesen => "Alle als gelesen",
        OrdnerTat::Leeren => "Ordner leeren",
    }
}

fn tat_name(t: Tat) -> &'static str {
    match t {
        Tat::Gelesen(true) => "Als gelesen merken",
        Tat::Gelesen(false) => "Als ungelesen merken",
        Tat::Fahne(_) => "Fahne ändern",
        Tat::Kategorie(..) => "Kategorie ändern",
        Tat::Nach(_) => "In einen Ordner legen",
        Tat::Junk(..) => "Als Junk melden",
        Tat::Weg => "Endgültig löschen",
    }
}

fn termin_name(t: &termin::Tun) -> &'static str {
    match t {
        termin::Tun::Anlegen(_) => "Termin anlegen",
        termin::Tun::Aendern { .. } => "Termin ändern",
        termin::Tun::Loeschen { .. } => "Termin löschen",
        termin::Tun::Antworten { .. } => "Einladung beantworten",
        termin::Tun::Weiterleiten { .. } => "Termin weiterleiten",
    }
}

/// Was die App über jemanden weiß.
#[derive(Clone)]
pub struct Auskunft {
    /// Abteilung und Telefon aus dem Adressbuch, soweit bekannt.
    pub info: String,
    /// Oder der Grund, warum es nichts zu sehen gibt.
    pub zeiten: Result<Vec<Zeitraum>, String>,
}

/// Ein geteiltes Postfach, das nicht aufgeht.
#[derive(Clone, Debug, PartialEq)]
pub struct Fehlend {
    pub adresse: String,
    pub warum: String,
    /// Mit einem anderen Benutzer ginge es vielleicht.
    pub frage: Option<Grund>,
}

pub enum Nachricht {
    /// Auf dem Server hat sich etwas getan.
    Neues(Meldung),
    Verbunden {
        ich: Ich,
        /// Name im Netz und Version, zum Anzeigen.
        server: String,
        ordner: Vec<Ordner>,
        zahlen: Vec<(usize, usize)>,
        raeume: Vec<Raum>,
        geteilt: Vec<Geteilt>,
        /// Geteilte Postfächer, die nicht aufgingen.
        fehlen: Vec<Fehlend>,
        /// Die Kategorien aus Outlook mit der Nummer ihrer Farbe.
        kategorien: Vec<(String, i32)>,
        /// Das Postfach hat keinen Kalender.
        nur_mails: bool,
    },
    Getrennt(Fehler),
    /// Ein Postfach mit eigenem Benutzer nimmt dessen Passwort nicht mehr.
    Abgelehnt(Fehlend),
    /// Ab jetzt kommt alles von diesem PC: von wann es ist und warum.
    OhneNetz(Option<zeit::Zeit>, String),
    /// Beim Start: Es kommt erst einmal alles von diesem PC, die Verbindung entsteht gerade.
    ErstVonHier(Option<zeit::Zeit>),
    /// Was auf diesem PC liegt, und ob es dabei klemmt.
    Lokal(Zustand, Option<String>),
    Zahlen(Vec<(usize, usize)>),
    Mails {
        ordner: usize,
        ab: usize,
        /// Und ob dahinter nichts mehr kommt.
        erg: Result<(Vec<Mail>, bool), Fehler>,
    },
    Sortiert {
        wie: Reihe,
        ordner: usize,
        erg: Result<(Vec<Mail>, bool), Fehler>,
    },
    Mail(String, Result<Brief, Fehler>),
    /// Niemand wartet darauf, aber vielleicht liest sie gleich jemand.
    Voraus(String, Box<Brief>),
    Person(String, Auskunft),
    /// Wonach gesucht wurde und wer passt.
    Leute(String, Result<Vec<Person>, Fehler>),
    /// Ein Stück der Suche nach diesem Text.
    Gefunden {
        text: String,
        erg: Result<Vec<Mail>, Fehler>,
        /// Danach kommt nichts mehr.
        fertig: bool,
        /// Manche Ordner haben mehr Treffer, als hier ankommen.
        mehr: bool,
        /// So viele Ordner ließen sich nicht durchsuchen.
        fehlen: usize,
    },
    Termine(Datum, Result<Vec<Termin>, Fehler>),
    Fremd(String, Datum, Result<Vec<Termin>, Fehler>),
    /// Raum, Monat und die belegten Zeiten. Nichts, wenn der Server es nicht sagt.
    /// Dahinter, ob es nur an der Leitung lag.
    Belegt(String, Datum, Option<Vec<Termin>>, bool),
    /// Die Änderung ist auf dem Server, vielleicht mit neuer Kennung.
    Schritt(Schritt, Result<Option<String>, Fehler>),
    /// Wo der Anhang jetzt liegt.
    Anhang(Holen, Result<PathBuf, String>),
    /// Die Nummer der Mail und ob sie hinaus sollte.
    Hinaus(usize, bool, Result<(), String>),
    Termin(Box<termin::Ergebnis>),
    /// So steht es jetzt auf dem Server. Dahinter, ob gerade etwas geändert wurde.
    Abwesend(Result<Abwesend, Fehler>, bool),
    /// Alle Regeln mit der Nummer ihres Ordners, ob Outlook sie führt, und was gerade geändert wurde.
    Regeln(Result<Stand, Fehler>, Option<RegelTat>),
    Kategorie(String, i32, Result<(), Fehler>),
    /// Was geändert wurde und ob es klappte, dann der neue Stand.
    Aufgaben(Getan<AufgabeTat>, Result<Vec<Aufgabe>, Fehler>),
    Kontakte(Getan<KontaktTat>, Result<Vec<Kontakt>, Fehler>),
    /// Wie der neue Ordner heißt.
    NeuerOrdner(String, Result<(), Fehler>),
    OrdnerGeaendert(usize, OrdnerTat, Result<(), Fehler>),
    /// Wo die Mails als Dateien liegen.
    AlsAnhang(Result<Vec<PathBuf>, String>),
}

pub type Getan<T> = Option<(T, Result<(), Fehler>)>;

pub type Stand = (Vec<(Option<usize>, Regel)>, bool);

impl Nachricht {
    /// Schreibt auf, was nicht ging und was der Server bestätigt hat.
    pub fn protokollieren(&self) {
        use protokoll::{anzahl, fehler, notiz};
        match self {
            Self::Verbunden { ordner, .. } => anzahl("Postfach", "Verbunden, Ordner", ordner.len()),
            Self::Getrennt(f) => fehler("Postfach", "Verbinden", f),
            Self::Mails { erg: Err(f), .. } | Self::Sortiert { erg: Err(f), .. } => fehler("Mails", "Liste laden", f),
            Self::Mail(_, Err(f)) => fehler("Mails", "Mail öffnen", f),
            Self::Leute(_, Err(f)) => fehler("Mails", "Im Adressbuch suchen", f),
            Self::Gefunden { erg: Err(f), .. } => fehler("Mails", "Auf dem Server suchen", f),
            Self::Termine(_, Err(f)) => fehler("Kalender", "Monat laden", f),
            Self::Fremd(_, _, Err(f)) => fehler("Kalender", "Kalender eines anderen laden", f),
            Self::Schritt(s, Err(f)) => fehler("Mails", tat_name(s.tat), f),
            Self::NeuerOrdner(_, Err(f)) => fehler("Mails", "Ordner anlegen", f),
            Self::OrdnerGeaendert(_, t, Err(f)) => fehler("Mails", ordner_name(t), f),
            Self::Kategorie(_, _, Err(f)) => fehler("Mails", "Kategorie anlegen", f),
            Self::Aufgaben(Some((_, Err(f))), _) | Self::Aufgaben(_, Err(f)) => fehler("Mails", t!("Aufgaben"), f),
            Self::Kontakte(Some((_, Err(f))), _) | Self::Kontakte(_, Err(f)) => fehler("Mails", "Kontakte", f),
            Self::Regeln(Err(f), _) => fehler("Mails", "Regeln", f),
            Self::Regeln(Ok(_), Some(_)) => notiz("Mails", "Der Server hat die Regel übernommen"),
            Self::Abwesend(Err(f), _) => fehler("Mails", "Abwesenheit", f),
            Self::Abwesend(Ok(_), true) => notiz("Mails", "Der Server hat die Abwesenheit übernommen"),
            Self::AlsAnhang(Err(_)) => protokoll::schlug_fehl("Mails", "Als Anhang weiterleiten"),
            Self::Anhang(_, Err(_)) => protokoll::schlug_fehl("Mails", "Anhang"),
            Self::Hinaus(_, true, Ok(())) => notiz("Mails", "Der Server hat sie angenommen"),
            Self::Termin(e) => match &**e {
                termin::Ergebnis::Offen(_, Err(f)) => fehler("Kalender", "Termin öffnen", f),
                termin::Ergebnis::Getan(t, Err(f)) => fehler("Kalender", termin_name(t), f),
                termin::Ergebnis::Getan(_, Ok(())) => notiz("Kalender", "Der Server hat es bestätigt"),
                _ => {}
            },
            _ => {}
        }
    }
}

impl Nachricht {
    /// Bei der Antwort auf eine Änderung, ob sie geklappt hat.
    pub fn geaendert(&self) -> Option<bool> {
        Some(match self {
            Self::Schritt(_, r) => r.is_ok(),
            Self::Hinaus(_, _, r) => r.is_ok(),
            Self::NeuerOrdner(_, r) => r.is_ok(),
            Self::OrdnerGeaendert(_, _, r) => r.is_ok(),
            Self::Abwesend(r, true) => r.is_ok(),
            Self::Regeln(r, Some(_)) => r.is_ok(),
            Self::Aufgaben(Some((_, r)), _) => r.is_ok(),
            Self::Kontakte(Some((_, r)), _) => r.is_ok(),
            Self::Kategorie(_, _, r) => r.is_ok(),
            Self::Termin(e) => match &**e {
                termin::Ergebnis::Getan(_, r) => r.is_ok(),
                _ => return None,
            },
            _ => return None,
        })
    }
}

const EXCHANGE: &str = "mails";
const SERVER: &str = "mails-server-";

/// Woher Mails und Termine kommen.
#[derive(Clone, Copy)]
pub enum Quelle {
    Exchange,
    /// Mit Name und Passwort aus den Einstellungen, ohne Exchange.
    Mailserver,
    /// Erfunden. Mit einer Startzahl ist der Server mal langsam und lehnt mal ab.
    Erfunden(Option<u64>),
    /// Der Mailserver aus `werkzeug/testserver.py` auf diesem PC.
    Testserver,
    /// Derselbe, aber ohne alles, was von Exchange kommt.
    TestserverJmap,
    /// Derselbe über IMAP und SMTP, also nur Mails.
    TestserverImap,
    /// Der nachgestellte Domino aus `werkzeug/dominoserver.py` auf diesem PC.
    TestserverDomino,
    /// Erfunden, und nicht zu erreichen, solange das auf wahr steht. So sieht man, was ohne Verbindung bleibt.
    Weg(&'static AtomicBool),
}

/// Der Zugang, mit dem die App angefangen hat. Ein anderer gilt erst nach dem Neustart: Alles, was offen ist,
/// trägt noch die Kennungen vom alten Server.
fn mailserver() -> Option<&'static tresor::Zugang> {
    static ZUGANG: OnceLock<Option<tresor::Zugang>> = OnceLock::new();
    ZUGANG.get_or_init(|| tresor::alle(Dienst::Mailserver).into_iter().next()).as_ref()
}

impl Quelle {
    /// Das echte Postfach. Wer einen Mailserver eingetragen hat, will den.
    pub fn echt() -> Self {
        let q = if mailserver().is_some() { Self::Mailserver } else { Self::Exchange };
        // Was vom anderen Postfach noch auf diesem PC liegt, braucht niemand mehr.
        if let Some(ordner) = system::ordner() {
            let bleibt = q.lager();
            let da = std::fs::read_dir(ordner).into_iter().flatten().flatten().map(|d| d.path());
            let mails = |p: &PathBuf| p.file_name().is_some_and(|n| n == EXCHANGE || n.to_string_lossy().starts_with(SERVER));
            for p in da.filter(|p| mails(p) && Some(p) != bleibt.as_ref()) {
                let _ = Lager::loeschen(&p);
            }
        }
        q
    }

    /// Jede hat ihren eigenen Platz, sonst löschte eine Probe die echten Mails.
    fn lager(self) -> Option<PathBuf> {
        let name = match self {
            Self::Exchange => EXCHANGE.into(),
            // Je Server und Konto, denn Kennungen gelten nur dort.
            Self::Mailserver => {
                let mut h = DefaultHasher::new();
                mailserver().map(|z| (&z.adresse, z.name.to_lowercase())).hash(&mut h);
                format!("{SERVER}{:016x}", h.finish())
            }
            Self::Testserver => "mails-testserver".into(),
            Self::TestserverJmap => "mails-testserver-jmap".into(),
            Self::TestserverImap => "mails-testserver-imap".into(),
            Self::TestserverDomino => "mails-testserver-domino".into(),
            Self::Erfunden(_) | Self::Weg(_) => "mails-probe".to_string(),
        };
        system::ordner().map(|o| o.join(name))
    }
}

/// Dahinter, wie viele Änderungen noch keine Antwort haben.
#[derive(Clone)]
pub struct Draht(Sender<Auftrag>, Arc<AtomicUsize>);

impl Draht {
    pub fn neu(quelle: Quelle) -> (Self, UnboundedReceiver<Nachricht>) {
        Self::mit_lager(quelle, quelle.lager())
    }

    pub fn mit_lager(quelle: Quelle, ort: Option<PathBuf>) -> (Self, UnboundedReceiver<Nachricht>) {
        let (hin, auftraege) = channel();
        let (melden, her) = unbounded();
        std::thread::spawn(move || arbeiten(&auftraege, &melden, quelle, Hier::neu(ort)));
        (Self(hin, Arc::default()), her)
    }

    pub fn holen(&self, a: Auftrag) {
        if let Some(n) = a.name() {
            protokoll::notiz(if matches!(a, Auftrag::Termin(_)) { t!("Kalender") } else { t!("Mails") }, n);
        }
        let aendert = a.aendert();
        // Schlägt nur fehl, wenn die App gerade zugeht.
        if self.0.send(a).is_ok() && aendert {
            self.1.fetch_add(1, Relaxed);
        }
    }

    /// Eine Änderung ist beantwortet.
    pub fn beantwortet(&self) {
        let _ = self.1.try_update(Relaxed, Relaxed, |n| n.checked_sub(1));
    }

    /// Ob noch Änderungen unterwegs sind. Ginge die App jetzt zu, wären sie weg.
    pub fn offen(&self) -> bool {
        self.1.load(Relaxed) > 0
    }
}

struct Verbindung {
    /// Kein Server da, alles kommt aus dem Lager auf diesem PC.
    nur_hier: bool,
    /// Von wann das Lager ist.
    zeit: Option<zeit::Zeit>,
    ich: Ich,
    server: Box<dyn Server>,
    ordner: Vec<String>,
    /// Der eigene Posteingang.
    eingang: Option<String>,
    /// Zu welchem Postfach der Ordner gehört, 0 ist das eigene.
    konto_von: Vec<usize>,
    geteilt: Vec<Geteilt>,
    /// Was zuletzt in jedem Ordner lag, gesamt und ungelesen.
    zahlen: Vec<(usize, usize)>,
    raeume: Vec<Raum>,
    /// Alles hinter dem @ der eigenen Adresse.
    firma: String,
    /// Verschobene Mails heißen auf dem Server danach anders. Aufträge von vorher kennen nur den alten Namen.
    neue_namen: HashMap<String, String>,
}

impl Verbindung {
    fn name(&self, id: &str) -> String {
        let mut id = id;
        // Höchstens so oft, wie es Einträge gibt, falls doch einmal zwei aufeinander zeigen.
        for _ in 0..self.neue_namen.len() {
            match self.neue_namen.get(id) {
                Some(neu) => id = neu,
                None => break,
            }
        }
        id.into()
    }

    /// Dieselbe Änderung an mehreren Mails, in einer Anfrage.
    fn schritte(&mut self, alle: Vec<Schritt>) -> Vec<(Schritt, Result<Option<String>, Fehler>)> {
        let Some(tat) = alle.first().map(|s| s.tat) else { return vec![] };
        let ziel = match tat {
            Tat::Nach(i) | Tat::Junk(_, i) => match self.ordner.get(i) {
                Some(o) => o.clone(),
                None => {
                    let f = Fehler::Fehlt(t!("Diesen Ordner gibt es nicht mehr.").into());
                    return alle.into_iter().map(|s| (s, Err(f.clone()))).collect();
                }
            },
            _ => String::new(),
        };
        let ids: Vec<String> = alle.iter().map(|s| self.name(&s.id)).collect();
        let erg = self.server.aendern_viele(&ids, tat, &ziel);
        let mut aus = vec![];
        for ((s, id), erg) in alle.into_iter().zip(ids).zip(erg) {
            let erg = erg.map(|neu| neu.filter(|n| *n != id && *n != s.id));
            if let Ok(Some(neu)) = &erg {
                // Der neue gilt ab jetzt. Zeigte er noch von früher woandershin, liefe die Kette im Kreis.
                self.neue_namen.remove(neu);
                self.neue_namen.insert(id, neu.clone());
            }
            aus.push((s, erg));
        }
        aus
    }

    /// Antwortet ein Postfach nicht, bleiben seine Zahlen, wie sie waren. Das fällt beim nächsten Klick sowieso auf.
    fn zaehlen(&mut self) {
        for konto in 0..=self.geteilt.len() {
            let neu = match konto {
                0 => self.server.ordner(),
                k => self.server.ordner_von(&self.geteilt[k - 1].adresse),
            };
            let Ok(neu) = neu else { continue };
            for (i, id) in self.ordner.iter().enumerate().filter(|(i, _)| self.konto_von[*i] == konto) {
                self.zahlen[i] = neu.iter().find(|o| o.id == *id).map_or((0, 0), |o| (o.gesamt, o.ungelesen));
            }
        }
    }

    fn anhang(&mut self, h: &Holen) -> Result<PathBuf, String> {
        let daten = self.server.anhang(&h.id).map_err(|f| {
            protokoll::fehler(t!("Mails"), t!("Anhang holen"), &f);
            f.text()
        })?;
        viren::pruefen(&h.name, &daten)?;
        let weg = |e: anyhow::Error| tf!("Speichern ging nicht: {e}"; e);
        match &h.ziel {
            Some(p) => datei::schreiben(p, &daten).map(|()| p.clone()).map_err(weg),
            None => datei::ablegen(&h.name, &daten).map_err(weg),
        }
    }

    /// Fehlt eine, geht gar nichts weiter. Sonst merkt niemand, dass sie nicht dabei ist.
    fn als_dateien(&mut self, mails: &[(String, String)]) -> Result<Vec<PathBuf>, String> {
        let (mut aus, mut summe) = (vec![], 0);
        for (id, betreff) in mails {
            let id = self.name(id);
            let daten = self.server.mail_datei(&id).map_err(|f| {
                protokoll::fehler(t!("Mails"), t!("Als Anhang weiterleiten"), &f);
                f.text()
            })?;
            summe += daten.len();
            if summe > MAIL_GROESSE {
                return Err(t!("Die Mails sind zusammen größer als 25 MB, das nimmt kaum ein Mailserver an.").into());
            }
            let kurz: String = betreff.chars().take(80).collect();
            let name = format!("{}.eml", kurz.trim());
            aus.push(datei::ablegen(&name, &daten).map_err(|e| tf!("Speichern ging nicht: {e}"; e))?);
        }
        Ok(aus)
    }

    fn hinaus(&mut self, p: Post) -> Result<(), String> {
        let mut mail = p.mail;
        let mut summe = 0;
        for d in &p.dateien {
            let daten = std::fs::read(d).map_err(|_| tf!("„{}“ lässt sich nicht lesen.", dateiname(d)))?;
            summe += daten.len();
            mail.dateien.push((dateiname(d), daten));
        }
        if summe > MAIL_GROESSE {
            return Err(t!("Die Dateien sind zusammen größer als 25 MB, das nimmt kaum ein Mailserver an.").into());
        }
        mail.alt = mail.alt.map(|id| self.name(&id));
        mail.auf = p.auf.map(|(id, art)| (self.name(&id), art));
        let r = if p.senden { self.server.senden(&mail) } else { self.server.entwurf(&mail) };
        r.inspect_err(|f| protokoll::fehler(t!("Mails"), if p.senden { t!("Senden") } else { "Entwurf sichern" }, f)).map_err(
            |f| match f {
                // Brach die Verbindung erst nach dem Abschicken ab, ist sie vielleicht doch draußen.
                Fehler::Netz(_) | Fehler::Antwort(_) if p.senden => {
                    tf!("{} Schau unter „Gesendete Elemente“ nach, bevor du sie noch einmal schickst.", f.text())
                }
                f => f.text(),
            },
        )
    }
}

/// Größer dürfen die Dateien an einer Mail zusammen nicht sein, in Byte.
pub const MAIL_GROESSE: usize = 25 << 20;

/// Nach Leuten außerhalb der Firma fragt die App nicht, sonst ginge die Frage womöglich nach draußen.
fn auskunft(v: &mut Verbindung, adresse: &str) -> Auskunft {
    let fremd = !adresse.rsplit_once('@').is_some_and(|(_, d)| d.eq_ignore_ascii_case(&v.firma));
    if fremd && !v.server.kollege(adresse) {
        return Auskunft {
            info: String::new(),
            zeiten: Err(t!("Nicht aus deiner Firma. Den Kalender siehst du hier nicht.").into()),
        };
    }
    let person = v.server.personen(adresse).unwrap_or_default().into_iter().find(|p| p.adresse.eq_ignore_ascii_case(adresse));
    let info = person.map_or(vec![], |p| vec![p.abteilung, p.telefon]);
    let info = info.into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join(", ");
    let heute = zeit::heute(zeit::windows_zone);
    let zeiten = v.server.zeiten(adresse, heute, heute + frei::TAGE).map_err(|f| match f {
        Fehler::Netz(_) => f.text(),
        _ => t!("Der Kalender ist nicht zu sehen.").into(),
    });
    Auskunft { info, zeiten }
}

/// Alle Ordner, erst die eigenen, dann die geteilten Postfächer, die aufgehen. Dahinter die anderen mit dem Grund.
type Alles = (Vec<(usize, deskpulse_konto::Ordner)>, Vec<Geteilt>, Vec<Fehlend>);

fn alle_ordner(server: &mut dyn Server, ich: &str, von_hand: &[String]) -> Result<Alles, Fehler> {
    let mut ordner: Vec<_> = server.ordner()?.into_iter().map(|o| (0, o)).collect();
    let mut wunsch = server.geteilte();
    wunsch.extend(von_hand.iter().map(|a| Geteilt { name: a.clone(), adresse: a.clone() }));
    let (mut da, mut fehlen): (Vec<Geteilt>, Vec<_>) = (vec![], vec![]);
    for g in wunsch {
        let schon = |a: &str| a.eq_ignore_ascii_case(&g.adresse);
        if schon(ich) || da.iter().any(|d| schon(&d.adresse)) || fehlen.iter().any(|f: &Fehlend| schon(&f.adresse)) {
            continue;
        }
        // Eins, das nicht aufgeht, darf die anderen nicht aufhalten.
        match server.ordner_von(&g.adresse) {
            Ok(o) => {
                da.push(g);
                ordner.extend(o.into_iter().map(|o| (da.len(), o)));
            }
            Err(f) => {
                protokoll::fehler(t!("Postfach"), t!("Geteiltes Postfach"), &f);
                let frage = server.anmeldung_fehlt(&g.adresse);
                fehlen.push(Fehlend { adresse: g.adresse, warum: f.text(), frage });
            }
        }
    }
    Ok((ordner, da, fehlen))
}

/// Zum erfundenen Server mit Launen gehört ein zweites Postfach mit eigenem Benutzer. So laufen die virtuellen Nutzer
/// auch über dessen Leitung, und mal nimmt sie das Passwort nicht.
fn mit_eigenem_benutzer(probe: Probe, start: u64) -> Mehrere {
    let zugang = |a: &str| {
        let geheim = Geheim::neu("erfunden".encode_utf16().collect());
        let name = r"FIRMA\lager".into();
        (a == EIGENER_BENUTZER).then(|| tresor::Zugang { dienst: Dienst::Postfach, adresse: a.into(), name, geheim })
    };
    let fach = mehrere::Fach {
        finden: Box::new(zugang),
        verwerfen: Arc::new(|_| ()),
        oeffnen: Box::new(move |_| {
            let probe = Probe::neu(zeit::heute(zeit::windows_zone)).als_eigenes(EIGENER_BENUTZER);
            Ok(Box::new(Launisch::neu(probe, start.wrapping_add(1))))
        }),
        gleiche: false,
    };
    Mehrere::neu(Box::new(Launisch::neu(probe, start)), fach)
}

const EIGENER_BENUTZER: &str = "lager@firma.example";

fn verbinden(quelle: Quelle, von_hand: &[String]) -> Result<(Verbindung, Nachricht), Fehler> {
    let (server, ich): (Box<dyn Server>, Ich) = match quelle {
        Quelle::Weg(weg) if weg.load(Relaxed) => return Err(ohne_antwort()),
        Quelle::Weg(weg) => {
            let probe = Probe::neu(zeit::heute(zeit::windows_zone));
            (Box::new(Launisch::mit_schalter(probe, weg)), Probe::ich())
        }
        Quelle::Erfunden(launen) => {
            let probe = Probe::neu(zeit::heute(zeit::windows_zone));
            match launen {
                Some(start) => (Box::new(mit_eigenem_benutzer(probe, start)), Probe::ich()),
                None => (Box::new(probe), Probe::ich()),
            }
        }
        Quelle::Testserver => {
            let (s, ich) = testserver::als("pascal", zeit::windows_zone)?;
            (Box::new(s), ich)
        }
        Quelle::TestserverJmap => {
            let (s, ich) = testserver::als_jmap("pascal", zeit::windows_zone)?;
            (Box::new(s), ich)
        }
        Quelle::TestserverImap => {
            let (s, ich) = testserver::als_imap("pascal", zeit::windows_zone)?;
            (Box::new(s), ich)
        }
        Quelle::TestserverDomino => {
            let (s, ich) = testserver::als_domino("pascal", zeit::windows_zone, true)?;
            (Box::new(Mehrere::domino(s)), ich)
        }
        Quelle::Mailserver => {
            let z = mailserver().ok_or_else(|| Fehler::Fehlt(t!("Der Zugang ist nicht mehr in Windows gespeichert.").into()))?;
            finden::postfach(z, zeit::windows_zone)?
        }
        Quelle::Exchange => {
            let (s, ich) = finden::exchange(zeit::windows_zone)?;
            let s = s.mit_raumliste(crate::system::ordner().map(|o| o.join("raeume")));
            (Box::new(Mehrere::exchange(s)), ich)
        }
    };
    let mut von_hand = von_hand.to_vec();
    if matches!(quelle, Quelle::Erfunden(Some(_))) {
        von_hand.push(EIGENER_BENUTZER.into());
    }
    aufstellen(server, ich, &von_hand, false)
}

fn aufstellen(
    mut server: Box<dyn Server>,
    ich: Ich,
    von_hand: &[String],
    nur_hier: bool,
) -> Result<(Verbindung, Nachricht), Fehler> {
    let (ordner, geteilt, fehlen) = alle_ordner(&mut *server, &ich.adresse, von_hand)?;
    // Ohne Räume geht der Rest trotzdem.
    let raeume = server.raeume().unwrap_or_default();
    let kategorien =
        server.kategorien().inspect_err(|f| protokoll::fehler(t!("Postfach"), t!("Kategorien"), f)).unwrap_or_default();
    let kategorien = kategorien.into_iter().map(|(n, f)| (zeigbar(&n), f)).filter(|(n, _)| !n.is_empty()).collect();
    let zahlen: Vec<_> = ordner.iter().map(|(_, o)| (o.gesamt, o.ungelesen)).collect();
    let ids = ordner.iter().map(|(_, o)| o.id.clone()).collect();
    let eingang = ordner.iter().find(|(k, o)| *k == 0 && o.art == Art::Eingang).map(|(_, o)| o.id.clone());
    let konto_von = ordner.iter().map(|(k, _)| *k).collect();
    // Unterordner sind am Anfang zu, wie in Outlook. Der Baum ist sonst oft länger als der Bildschirm.
    let tiefen: Vec<usize> = ordner.iter().map(|(_, o)| o.tiefe).collect();
    let zu = |i: usize| tiefen.get(i + 1).is_some_and(|t| *t > tiefen[i]);
    let ordner = ordner.into_iter().enumerate();
    let ordner = ordner.map(|(i, (konto, o))| Ordner { konto, name: o.name, art: o.art, tiefe: o.tiefe, zu: zu(i) }).collect();
    let firma = ich.adresse.rsplit_once('@').map_or(String::new(), |(_, d)| d.into());
    // Hinter dem Komma steht, wie die Anmeldung lief. Das gehört nicht in die App.
    let version = server.version().split(", ").next().unwrap_or_default().to_string();
    let genannt = [server.rechner(), version].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join(", ");
    let genannt = server.hinweis().map_or(genannt.clone(), |h| format!("{genannt}\n{h}"));
    let n = Nachricht::Verbunden {
        ich: ich.clone(),
        server: genannt,
        ordner,
        zahlen: zahlen.clone(),
        raeume: raeume.clone(),
        geteilt: geteilt.clone(),
        fehlen,
        kategorien,
        nur_mails: server.nur_mails(),
    };
    Ok((
        Verbindung {
            nur_hier,
            zeit: None,
            ich,
            server,
            ordner: ids,
            eingang,
            konto_von,
            geteilt,
            zahlen,
            raeume,
            firma,
            neue_namen: HashMap::new(),
        },
        n,
    ))
}

impl Nachricht {
    fn abgewiesen(&self) -> bool {
        let nein = |f: Option<&Fehler>| matches!(f, Some(Fehler::Anmeldung));
        match self {
            Self::Mails { erg, .. } | Self::Sortiert { erg, .. } => nein(erg.as_ref().err()),
            Self::Gefunden { erg, .. } => nein(erg.as_ref().err()),
            Self::Mail(_, e) => nein(e.as_ref().err()),
            Self::Termine(_, e) | Self::Fremd(_, _, e) => nein(e.as_ref().err()),
            Self::Schritt(_, e) => nein(e.as_ref().err()),
            Self::Abwesend(e, _) => nein(e.as_ref().err()),
            Self::Regeln(e, _) => nein(e.as_ref().err()),
            Self::Aufgaben(_, e) => nein(e.as_ref().err()),
            Self::Kontakte(_, e) => nein(e.as_ref().err()),
            Self::Kategorie(_, _, e) => nein(e.as_ref().err()),
            Self::NeuerOrdner(_, e) | Self::OrdnerGeaendert(_, _, e) => nein(e.as_ref().err()),
            // Hier ist der Fehler schon Text.
            Self::Hinaus(_, _, Err(t)) => t.starts_with(&Fehler::Anmeldung.text()),
            Self::Anhang(_, Err(t)) | Self::AlsAnhang(Err(t)) => t.starts_with(&Fehler::Anmeldung.text()),
            Self::Termin(e) => match &**e {
                termin::Ergebnis::Offen(_, e) => nein(e.as_ref().err()),
                termin::Ergebnis::Getan(_, e) => nein(e.as_ref().err()),
                termin::Ergebnis::Leute(_, e) => nein(e.as_ref().err()),
                termin::Ergebnis::Zeiten(..) => false,
                termin::Ergebnis::Suche(_, e) => nein(e.as_ref().err()),
            },
            _ => false,
        }
    }
}

/// Ohne Verbindung und ohne Lager.
fn ohne_antwort() -> Fehler {
    Fehler::Netz(t!("Der Server antwortet nicht.").into())
}

/// Stolpert die App über etwas in einer Mail, soll sie danach weiterlaufen.
const GESTOLPERT: &str = "Dabei ging in DeskPulse etwas schief. Sieh nach, ob es trotzdem angekommen ist.";

/// Die Antwort auf eine Änderung, wenn gar keine Verbindung da ist. Nachsehen im Hintergrund braucht keine.
fn absage(a: Auftrag, grund: &str) -> Option<Nachricht> {
    let f = || Fehler::Netz(grund.into());
    Some(match a {
        Auftrag::Schritt(s) => Nachricht::Schritt(s, Err(f())),
        Auftrag::Hinaus(p) => Nachricht::Hinaus(p.nummer, p.senden, Err(f().text())),
        Auftrag::Mail(id) => Nachricht::Mail(id, Err(f())),
        Auftrag::Termin(t) => match t {
            termin::Frage::Oeffnen(id) => Nachricht::Termin(Box::new(termin::Ergebnis::Offen(id, Err(f())))),
            termin::Frage::Tun(t) => Nachricht::Termin(Box::new(termin::Ergebnis::Getan(t, Err(f())))),
            termin::Frage::Zeiten(wer, von, bis) => {
                let wer = wer.into_iter().map(|w| (w, Err(f().text()))).collect();
                Nachricht::Termin(Box::new(termin::Ergebnis::Zeiten(wer, von, bis)))
            }
            termin::Frage::Leute(text) => Nachricht::Termin(Box::new(termin::Ergebnis::Leute(text, Err(f())))),
            termin::Frage::Suche(text, _) => Nachricht::Termin(Box::new(termin::Ergebnis::Suche(text, Err(f())))),
        },
        Auftrag::Monat(m) => Nachricht::Termine(m, Err(f())),
        Auftrag::NeuerOrdner { name, .. } => Nachricht::NeuerOrdner(name, Err(f())),
        Auftrag::OrdnerAendern(i, tat) => Nachricht::OrdnerGeaendert(i, tat, Err(f())),
        Auftrag::Abwesend(Some(_)) => Nachricht::Abwesend(Err(f()), true),
        Auftrag::Regeln(t) => Nachricht::Regeln(Err(f()), t),
        Auftrag::Aufgaben(Some(t)) => Nachricht::Aufgaben(Some((t, Err(f()))), Err(f())),
        Auftrag::Kontakte(Some(t)) => Nachricht::Kontakte(Some((t, Err(f()))), Err(f())),
        Auftrag::Kategorie(n, farbe) => Nachricht::Kategorie(n, farbe, Err(f())),
        Auftrag::Anhang(h) => Nachricht::Anhang(*h, Err(f().text())),
        Auftrag::AlsAnhang(_) => Nachricht::AlsAnhang(Err(f().text())),
        _ => return None,
    })
}

/// Holt aus der Warteschlange, was direkt dahinter kommt und dasselbe mit einer anderen Mail tut.
fn gleiche(s: Schritt, ab: usize, offen: &mut Vec<Auftrag>) -> Vec<Schritt> {
    let passt =
        |a: &Auftrag, da: &[Schritt]| matches!(a, Auftrag::Schritt(n) if n.tat == s.tat && da.iter().all(|d| d.id != n.id));
    let mut alle = vec![s.clone()];
    while alle.len() < AUF_EINMAL && offen.get(ab).is_some_and(|a| passt(a, &alle)) {
        if let Auftrag::Schritt(n) = offen.remove(ab) {
            alle.push(n);
        }
    }
    alle
}

/// Wann die Wache nach einem Nein des Servers wieder nachsehen darf.
#[derive(Default)]
struct Wieder {
    /// Schon das letzte Mal nahm er die Anmeldung nicht.
    abgelehnt: bool,
    ab: Option<Instant>,
}

/// So lange bleibt der Server nach einem Nein in Ruhe.
const NACH_NEIN: Duration = Duration::from_secs(900);

impl Wieder {
    /// Startet der Server neu, lehnt er manchmal kurz alles ab. Darum ein zweiter Versuch, aber nur einer am Stück:
    /// Immer neue mit einem falschen Passwort könnten das Konto sperren.
    fn geendet(&mut self, warum: Ende, jetzt: Instant) {
        let nochmal = match warum {
            Ende::Zu => false,
            Ende::Nein => true,
            Ende::Anmeldung { lief } => lief || !self.abgelehnt,
        };
        self.abgelehnt = matches!(warum, Ende::Anmeldung { .. });
        self.ab = nochmal.then(|| jetzt + ruhe::gestreut(NACH_NEIN));
    }
}

/// Fasst viele Meldungen zusammen: Die erste geht sofort hinaus, was kurz danach kommt, zusammen als eine.
struct Buendel {
    abstand: Duration,
    /// Ab wann wieder eine sofort hinausgeht, und ob schon eine darauf wartet.
    stand: Mutex<(Instant, bool)>,
}

impl Buendel {
    fn neu(abstand: Duration) -> Arc<Self> {
        Arc::new(Self { abstand, stand: Mutex::new((Instant::now(), false)) })
    }

    fn melden(self: &Arc<Self>, sagen: impl FnOnce() + Send + 'static) {
        let mut s = self.stand.lock().unwrap_or_else(PoisonError::into_inner);
        let rest = s.0.saturating_duration_since(Instant::now());
        if s.1 {
            return;
        }
        if rest.is_zero() {
            s.0 = Instant::now() + self.abstand;
            return sagen();
        }
        s.1 = true;
        let ich = self.clone();
        std::thread::spawn(move || {
            std::thread::sleep(rest);
            *ich.stand.lock().unwrap_or_else(PoisonError::into_inner) = (Instant::now() + ich.abstand, false);
            sagen();
        });
    }
}

/// Hört in einem geteilten Postfach zu.
struct Mithoerer {
    adresse: String,
    ordner: GeteilteOrdner,
    /// Niemand will es mehr wissen. Der Faden merkt das bei der nächsten Meldung.
    weg: Arc<AtomicBool>,
    faden: Option<std::thread::JoinHandle<Ende>>,
    wieder: Wieder,
}

/// Bringt die Leitungen zu den geteilten Postfächern auf den Stand dieser Verbindung. Läuft eine schon, bleibt sie.
fn mithoeren(da: &mut Vec<Mithoerer>, v: &Verbindung, melden: &UnboundedSender<Nachricht>, buendel: &Arc<Buendel>) {
    let gilt = |m: &Mithoerer| v.geteilt.iter().take(GETEILT_SOFORT).any(|g| g.adresse.eq_ignore_ascii_case(&m.adresse));
    da.retain(|m| {
        m.weg.store(!gilt(m), Relaxed);
        gilt(m)
    });
    for (i, g) in v.geteilt.iter().enumerate().take(GETEILT_SOFORT) {
        let ordner = v.ordner.iter().zip(&v.konto_von).filter(|(_, k)| **k == i + 1).map(|(o, _)| o.clone()).collect();
        let stelle = da.iter().position(|m| m.adresse.eq_ignore_ascii_case(&g.adresse)).unwrap_or_else(|| {
            let m = Mithoerer {
                adresse: g.adresse.clone(),
                ordner: Default::default(),
                weg: Default::default(),
                faden: None,
                wieder: Wieder { abgelehnt: false, ab: Some(Instant::now()) },
            };
            da.push(m);
            da.len() - 1
        });
        *da[stelle].ordner.lock().unwrap_or_else(PoisonError::into_inner) = ordner;
    }
    for m in da {
        if let Some(f) = m.faden.take_if(|f| f.is_finished()) {
            m.wieder.geendet(f.join().unwrap_or(Ende::Zu), Instant::now());
        }
        if m.faden.is_some() || m.wieder.ab.is_none_or(|ab| ab > Instant::now()) {
            continue;
        }
        m.wieder.ab = None;
        let (melden, buendel, weg) = (melden.clone(), buendel.clone(), m.weg.clone());
        m.faden = v.server.wache_geteilt(&m.adresse, m.ordner.clone()).map(|w| {
            std::thread::spawn(move || {
                w(&mut |_| {
                    let melden = melden.clone();
                    buendel.melden(move || _ = melden.unbounded_send(Nachricht::Neues(Meldung::Mails)));
                    !weg.load(Relaxed)
                })
            })
        });
    }
}

/// Nach einem Abgleich ist so lange Ruhe, nach einem Fehler kürzer.
const ABGLEICH_ALLE: Duration = Duration::from_secs(900);
const ABGLEICH_NOCHMAL: Duration = Duration::from_secs(300);
/// Über diese Zeit verteilt sich der erste Abgleich nach dem Verbinden.
const ABGLEICH_VERTEILT: Duration = Duration::from_secs(120);
/// Mindestens zwischen zwei Anfragen des Abgleichs. So bleibt der Server für alle anderen frei.
const ABGLEICH_PAUSE: Duration = Duration::from_millis(40);

/// Das Lager auf diesem PC und was damit gerade passiert.
struct Hier {
    ort: Option<PathBuf>,
    an: bool,
    /// Fehlt, solange es selbst der Server ist.
    lager: Option<Lager>,
    lauf: Option<Abgleich>,
    ab: Instant,
    gemeldet: Option<Instant>,
}

impl Hier {
    fn neu(ort: Option<PathBuf>) -> Self {
        Self { ort, an: false, lager: None, lauf: None, ab: Instant::now(), gemeldet: None }
    }

    fn schalten(&mut self, an: bool) -> Nachricht {
        (self.an, self.lager, self.lauf, self.ab) = (an, None, None, Instant::now());
        let Some(ort) = &self.ort else { return Nachricht::Lokal(Zustand::default(), None) };
        let erg = if an { Lager::oeffnen(ort).map(Some) } else { Lager::loeschen(ort).map(|()| None) };
        match erg {
            Ok(l) => {
                self.lager = l;
                self.stand(None)
            }
            Err(f) => Nachricht::Lokal(Zustand::default(), Some(f.text())),
        }
    }

    fn stand(&self, fehler: Option<String>) -> Nachricht {
        Nachricht::Lokal(self.lager.as_ref().map(Lager::zustand).unwrap_or_default(), fehler)
    }

    /// Die Verbindung steht: Ab jetzt füllt es sich.
    fn verbunden(&mut self, ich: &Ich) -> Option<Nachricht> {
        if !self.an {
            return None;
        }
        let ort = self.ort.as_ref()?;
        if self.lager.is_none() {
            self.lager = Lager::oeffnen(ort).ok();
        }
        // Liegt schon etwas hier, eilt es nicht. Sonst fragen nach einem Neustart des Servers alle zugleich.
        let gefuellt = self.lager.as_ref().is_some_and(|l| l.ich().is_some());
        let erst = if gefuellt { ruhe::irgendwann(ABGLEICH_VERTEILT) } else { Duration::ZERO };
        (self.lauf, self.ab) = (None, Instant::now() + erst);
        let f = self.lager.as_mut()?.fuer(ich).err().map(|f| f.text());
        Some(self.stand(f))
    }

    /// Macht aus dem Lager den Server. Nichts, wenn noch nichts darin liegt.
    fn als_server(&mut self, grund: &Fehler) -> Option<(Verbindung, [Nachricht; 2])> {
        let lager = self.lager.take_if(|l| l.ich().is_some())?;
        let (ich, zeit) = (lager.ich()?, lager.zustand().zeit);
        self.lauf = None;
        let (mut v, n) = aufstellen(Box::new(lager), ich, &[], true).ok()?;
        v.zeit = zeit;
        Some((v, [n, Nachricht::OhneNetz(zeit, grund.text())]))
    }

    /// Wie lange bis zum nächsten Stück.
    fn wartet(&self) -> Option<Duration> {
        self.lager.as_ref()?;
        Some(self.ab.saturating_duration_since(Instant::now()).max(ruhe::rest()))
    }

    /// Dasselbe über die zweite Leitung: Erst fragen, und wenn die Antwort da ist, ein Stück weiter. `None`, wenn es sie
    /// nicht mehr gibt.
    fn weiter_hinten(&mut self, hinten: &mut Hinten) -> Option<(Option<Nachricht>, Option<Fehler>)> {
        let Some(lager) = &self.lager else { return Some((None, None)) };
        let bedarf = match &self.lauf {
            None => Some(Bedarf::Ordner),
            Some(a) => lager.braucht(a),
        };
        let mut mails = HashMap::new();
        let mut geholt = Geholt { liste: None, mails: &mut mails };
        let Some(bedarf) = bedarf else { return Some(self.schritt(&mut geholt, None, Duration::ZERO)) };
        let Some((antwort, dauer)) = hinten.fragen(&bedarf).ok()? else {
            self.ab = Instant::now() + ABGLEICH_PAUSE;
            return Some((None, None));
        };
        // Hier dauert vor allem der Weg. Der Server selbst hat mit einem Paket kaum Arbeit.
        let dauer = dauer / 4;
        Some(match antwort {
            Geliefert::Ordner(o) => self.schritt(&mut geholt, Some(o), dauer),
            Geliefert::Liste(s) => {
                geholt.liste = Some(s);
                self.schritt(&mut geholt, None, dauer)
            }
            Geliefert::Mails(da) => {
                *geholt.mails = da;
                let mut letzte = (None, None);
                while let (Some(l), Some(a)) = (&self.lager, &self.lauf)
                    && let Some(Bedarf::Mails(ids)) = l.braucht(a)
                    && ids.first().is_some_and(|id| geholt.mails.contains_key(id))
                {
                    let (n, f) = self.schritt(&mut geholt, None, dauer);
                    letzte = (n.or(letzte.0), f);
                    if letzte.1.is_some() {
                        break;
                    }
                }
                letzte
            }
        })
    }

    /// Ein Stück weiter, höchstens eine Anfrage. Ab und zu mit dem neuen Stand.
    fn weiter(&mut self, server: &mut dyn Server) -> (Option<Nachricht>, Option<Fehler>) {
        let los = Instant::now();
        let ordner = self.lauf.is_none().then(|| server.ordner());
        self.schritt(server, ordner, los.elapsed())
    }

    /// `ordner` nur am Anfang. `schon`: so lange brauchte der Server bereits.
    fn schritt<Q: lager::Quelle + ?Sized>(
        &mut self,
        server: &mut Q,
        ordner: Option<deskpulse_konto::Erg<Vec<deskpulse_konto::Ordner>>>,
        schon: Duration,
    ) -> (Option<Nachricht>, Option<Fehler>) {
        let Some(lager) = &mut self.lager else { return (None, None) };
        let jetzt = zeit::jetzt(zeit::windows_zone);
        let los = Instant::now();
        let lauf = &mut self.lauf;
        let tun = std::panic::AssertUnwindSafe(|| match lauf {
            Some(a) => lager.schritt(a, server, jetzt),
            None => {
                *lauf = Some(lager.abgleich(jetzt.tag, ordner.unwrap_or_else(|| Ok(vec![]))?));
                Ok(false)
            }
        });
        let erg = std::panic::catch_unwind(tun).unwrap_or_else(|_| Err(Fehler::Antwort(t!(GESTOLPERT).into())));
        let pause = match &erg {
            Ok(false) => {
                self.ab = Instant::now() + ruhe::nach_antwort(los.elapsed() + schon, ABGLEICH_PAUSE);
                if self.gemeldet.is_some_and(|g| g.elapsed() < Duration::from_secs(2)) {
                    return (None, None);
                }
                self.gemeldet = Some(Instant::now());
                return (Some(self.stand(None)), None);
            }
            Ok(true) => ruhe::gestreut(ABGLEICH_ALLE),
            Err(_) => ruhe::gestreut(ABGLEICH_NOCHMAL),
        };
        (self.lauf, self.ab) = (None, Instant::now() + pause);
        match erg {
            Err(f) => {
                protokoll::fehler(t!("Mails"), t!("Auf dem PC ablegen"), &f);
                // Fehlt nur das Netz, steht das schon woanders.
                let text = matches!(f, Fehler::Fehlt(_)).then(|| f.text());
                (Some(self.stand(text)), Some(f))
            }
            Ok(_) => (Some(self.stand(None)), None),
        }
    }
}

/// Eine fertige Verbindung auf dem Weg in einen anderen Faden.
struct Umzug(Verbindung, Nachricht);

// SAFETY: Sie zieht als Ganzes um, der alte Faden behält nichts davon. Die Griffe von WinHTTP und dem Verzeichnis
// darf jeder Faden benutzen, solange es immer nur einer zugleich tut.
unsafe impl Send for Umzug {}

type Klopft = std::thread::JoinHandle<Result<Umzug, Fehler>>;

/// Verbindet nebenher. Solange liest man ungestört weiter.
fn klopfen(quelle: Quelle, von_hand: Vec<String>) -> Klopft {
    std::thread::spawn(move || verbinden(quelle, &von_hand).map(|(v, n)| Umzug(v, n)))
}

/// So viele neue Mails holt die App im Voraus, und so viele hebt sie auf.
const VORRAT_NEU: usize = 5;
/// Über IMAP auch gelesene, etwa so viele, wie ohne Rollen zu sehen sind. Sie kommen im Paket über die zweite Leitung.
/// Ein Exchange der Firma hat dafür zu viele Leute.
const VORRAT_LISTE: usize = 25;
const VORRAT: usize = 10;
/// Ging die zweite Leitung zu, versucht es die App nicht gleich wieder.
const HINTEN_PAUSE: Duration = Duration::from_secs(120);

fn arbeiten(auftraege: &Receiver<Auftrag>, melden: &UnboundedSender<Nachricht>, quelle: Quelle, mut hier: Hier) {
    // Nimmt der Server die Anmeldung nicht mehr an, sperrt jeder weitere Versuch womöglich das Konto.
    let raus = Cell::new(false);
    let sagen = |n: Nachricht| {
        raus.set(raus.get() || n.abgewiesen());
        melden.unbounded_send(n).is_ok()
    };
    let mut offen: Vec<Auftrag> = Vec::new();
    let mut verbindung: Option<Verbindung> = None;
    let mut wache: Option<std::thread::JoinHandle<Ende>> = None;
    let mut wieder = Wieder::default();
    let (mut mithoerer, buendel): (Vec<Mithoerer>, _) = (vec![], Buendel::neu(GETEILT_ABSTAND));
    let mut geweckt = ruhe::geweckt();
    let wachen = |v: &Verbindung| {
        v.server.wache().map(|w| {
            let melden = melden.clone();
            std::thread::spawn(move || w(&mut |m| melden.unbounded_send(Nachricht::Neues(m)).is_ok()))
        })
    };
    // Was verschoben wurde, heißt auch nach neuem Verbinden anders.
    let mut namen = HashMap::new();
    let mut geteilt_ab = Instant::now() + GETEILT_ALLE;
    let mut klopft: Option<Klopft> = None;
    let mut von_hand_zuletzt: Vec<String> = vec![];
    // Es hat geklopft und jemand war da.
    let mut offen_da: Option<Umzug> = None;
    // Beim Start: Was nur der Server weiß, wartet hier auf ihn, statt für einen Moment als Fehler dazustehen.
    let mut warten_auf_server: Option<Vec<Auftrag>> = None;
    // Die Oberfläche kennt noch die Ordner von diesem PC. Ihre Nummern bedeuten am Server etwas anderes.
    let mut alte_nummern = false;
    let ungesehen = Cell::new(0usize);
    let sagen = |n: Nachricht| {
        ungesehen.set(ungesehen.get() + usize::from(matches!(n, Nachricht::Verbunden { .. })));
        sagen(n)
    };
    // Neue Mails, schon geholt, bevor jemand darauf klickt. Ohne Text: geholt, aber zu groß oder nicht zu lesen.
    let mut vorrat: std::collections::VecDeque<(String, Option<Brief>)> = Default::default();
    let mut hinten: Option<Hinten> = None;
    let mut hinten_ab = Instant::now();
    // Manche Server erlauben nur wenige Leitungen. Dann muss es mit einer gehen.
    let mut hinten_pech = 0;
    let mut wach_ab = Instant::now() + WACHHALTEN;
    loop {
        if let Some(k) = klopft.take_if(|k| k.is_finished()) {
            let nur_hier = verbindung.as_ref().is_some_and(|v| v.nur_hier);
            match k.join().unwrap_or_else(|_| Err(Fehler::Fehlt(t!(GESTOLPERT).into()))) {
                Ok(neu) if nur_hier => {
                    offen_da = Some(neu);
                    offen.push(Auftrag::Verbinden(von_hand_zuletzt.clone()));
                }
                Ok(_) => {}
                // Beim Start hat noch niemand davon erfahren.
                Err(Fehler::Anmeldung) if warten_auf_server.take().is_some() => {
                    namen = verbindung.take().map_or(namen, |v| v.neue_namen);
                    if !sagen(Nachricht::Getrennt(Fehler::Anmeldung)) {
                        return;
                    }
                    raus.set(false);
                }
                Err(Fehler::Anmeldung) => raus.set(true),
                Err(f) if nur_hier => {
                    offen.extend(warten_auf_server.take().unwrap_or_default());
                    let zeit = verbindung.as_ref().and_then(|v| v.zeit);
                    if !sagen(Nachricht::OhneNetz(zeit, f.text())) {
                        return;
                    }
                }
                // Der Server blieb weg: Weiter geht es mit dem, was hier liegt.
                Err(f) => {
                    if let Some((mut v, n)) = hier.als_server(&f) {
                        v.neue_namen = verbindung.take().map_or(HashMap::new(), |v| v.neue_namen);
                        verbindung = Some(v);
                        if !n.into_iter().all(sagen) {
                            return;
                        }
                    }
                }
            }
        }
        // Nach dem Aufwachen hängen die alten Leitungen noch minutenlang in der Luft. Neue warten nicht darauf.
        if std::mem::replace(&mut geweckt, ruhe::geweckt()) != ruhe::geweckt() && wache.take().is_some() {
            wieder.ab = Some(Instant::now());
            mithoerer.clear();
            hinten = None;
        }
        if let Some(w) = wache.take_if(|w| w.is_finished()) {
            wieder.geendet(w.join().unwrap_or(Ende::Zu), Instant::now());
        }
        if let Some(v) = verbindung.as_ref().filter(|_| wache.is_none() && wieder.ab.is_some_and(|ab| ab <= Instant::now())) {
            wieder.ab = None;
            wache = wachen(v);
        }
        if let Some(v) = verbindung.as_ref().filter(|v| !v.nur_hier) {
            mithoeren(&mut mithoerer, v, melden, &buendel);
        }
        match verbindung.as_ref().filter(|v| !v.nur_hier && !raus.get()) {
            None => hinten = None,
            Some(v) if hinten.is_none() && hinten_ab <= Instant::now() => {
                hinten = v.server.zweite().map(|z| Hinten::neu(z, melden.clone()));
                hinten_ab = Instant::now() + HINTEN_PAUSE;
            }
            Some(_) => {}
        }
        if offen.is_empty() {
            let online = verbindung.as_ref().is_some_and(|v| !v.nur_hier) && !raus.get();
            let mut warten = geteilt_ab.min(wach_ab).saturating_duration_since(Instant::now());
            if klopft.is_some() {
                warten = warten.min(Duration::from_millis(200));
            }
            let fuellen = hier.wartet().filter(|_| online);
            match auftraege.recv_timeout(fuellen.map_or(warten, |f| f.min(warten))) {
                Ok(a) => offen.push(a),
                // Der Server meldet nur, was im eigenen Postfach passiert.
                Err(RecvTimeoutError::Timeout) => {
                    if wach_ab <= Instant::now() {
                        wach_ab = Instant::now() + WACHHALTEN;
                        if let Some(v) = verbindung.as_mut().filter(|_| online && ruhe::rest().is_zero()) {
                            v.server.wachhalten();
                        }
                        continue;
                    }
                    if let Some(v) =
                        verbindung.as_mut().filter(|_| fuellen.is_some() && hier.wartet().is_some_and(|w| w <= ABGLEICH_PAUSE))
                    {
                        let (n, f) = match hinten.as_mut().map(|h| hier.weiter_hinten(h)) {
                            Some(Some(r)) => r,
                            Some(None) => {
                                hinten = None;
                                hinten_pech += 1;
                                continue;
                            }
                            // Dort gibt es die Leitung sonst, nur gerade nicht. Das Lager hat Zeit, ein Klick nicht.
                            None if v.server.nur_mails() && hinten_pech < 2 => {
                                hier.ab = Instant::now() + HINTEN_PAUSE / 4;
                                continue;
                            }
                            None => hier.weiter(&mut *v.server),
                        };
                        raus.set(raus.get() || f == Some(Fehler::Anmeldung));
                        if n.is_some_and(|n| !sagen(n)) {
                            return;
                        }
                    }
                    if geteilt_ab > Instant::now() {
                        continue;
                    }
                    geteilt_ab = Instant::now() + GETEILT_ALLE;
                    let geteilt = verbindung.as_ref().is_some_and(|v| !v.geteilt.is_empty());
                    if geteilt && !sagen(Nachricht::Neues(Meldung::Mails)) {
                        return;
                    }
                    continue;
                }
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
        // Auch der erste zählt, auf den es eben gewartet hat.
        let schon = std::mem::take(&mut offen);
        for a in schon.into_iter().chain(auftraege.try_iter()) {
            if a == Auftrag::Gesehen {
                ungesehen.set(ungesehen.get().saturating_sub(1));
                alte_nummern &= ungesehen.get() > 0;
                continue;
            }
            if alte_nummern && a.aendert() {
                if absage(a, t!("Jetzt geht nur Lesen.")).is_some_and(|n| !sagen(n)) {
                    return;
                }
                continue;
            }
            // Wer schnell durch Mails blättert, wartet nur auf die letzte.
            if matches!(a, Auftrag::Mail(_)) {
                offen.retain(|b| !matches!(b, Auftrag::Mail(_)));
            }
            if matches!(a, Auftrag::Leute(_)) {
                offen.retain(|b| !matches!(b, Auftrag::Leute(_)));
            }
            if matches!(a, Auftrag::Suche(..)) {
                offen.retain(|b| !matches!(b, Auftrag::Suche(..)));
            }
            if a.aendert() || !offen.contains(&a) {
                offen.push(a);
            }
        }
        // Was gleich jemand liest, holt die zweite Leitung, ohne sich anzustellen.
        if let (Some(h), Some(v)) = (&mut hinten, &verbindung)
            && !v.nur_hier
        {
            let mut mails = vec![];
            offen.retain(|a| {
                let Auftrag::Vorrat(id) = a else { return true };
                let name = v.name(id);
                // Was hier liegt, liest der Faden selbst, das geht schnell.
                let da = hier.lager.as_ref().is_some_and(|l| l.liegt_da(&name));
                if !da {
                    mails.push((id.clone(), name));
                }
                da
            });
            if !h.voraus(mails) {
                hinten = None;
                hinten_pech += 1;
            }
        }
        let klick = offen.iter().position(|a| matches!(a, Auftrag::Mail(_)));
        // „Gelesen“ melden kann warten, der Klick nicht. Nur ein neues Verbinden geht vor.
        let klick = klick.filter(|_| !offen.iter().any(|a| matches!(a, Auftrag::Lokal(_) | Auftrag::Verbinden(_))));
        let Some(i) = klick.or_else(|| (0..offen.len()).min_by_key(|&i| offen[i].rang())) else { continue };
        let a = offen.remove(i);
        if let Auftrag::Lokal(an) = a {
            if !sagen(hier.schalten(an)) {
                return;
            }
            // Was gerade zu sehen war, gibt es nicht mehr.
            if !an && verbindung.take_if(|v| v.nur_hier).is_some() && !sagen(Nachricht::Getrennt(ohne_antwort())) {
                return;
            }
            if let Some(v) = verbindung.as_ref().filter(|v| !v.nur_hier)
                && hier.verbunden(&v.ich).is_some_and(|n| !sagen(n))
            {
                return;
            }
            continue;
        }
        if let Auftrag::Verbinden(von_hand) = &a {
            von_hand_zuletzt.clone_from(von_hand);
            // Beim Start steht gleich da, was auf dem PC liegt.
            if verbindung.is_none()
                && offen_da.is_none()
                && let Some((mut v, [n, _])) = hier.als_server(&ohne_antwort())
            {
                let zeit = v.zeit;
                v.neue_namen = std::mem::take(&mut namen);
                verbindung = Some(v);
                warten_auf_server = Some(vec![]);
                raus.set(false);
                if !sagen(n) || !sagen(Nachricht::ErstVonHier(zeit)) {
                    return;
                }
            }
            if verbindung.as_ref().is_some_and(|v| v.nur_hier) && offen_da.is_none() {
                if klopft.is_none() {
                    klopft = Some(klopfen(quelle, von_hand.clone()));
                }
                continue;
            }
            raus.set(false);
            // Eine Suche von vorher zählt die Ordner noch anders. Die Oberfläche fängt sie neu an.
            offen.retain(|b| !matches!(b, Auftrag::Suche(..)));
            let fertig = offen_da.take().map(|Umzug(v, n)| (v, n));
            let n = match fertig.map_or_else(|| verbinden(quelle, von_hand), Ok) {
                Ok((mut v, n)) => {
                    alte_nummern = verbindung.as_ref().is_some_and(|v| v.nur_hier);
                    warten_auf_server = None;
                    v.neue_namen = verbindung.take().map_or(std::mem::take(&mut namen), |v| v.neue_namen);
                    // Eine genügt, auch nach „Nochmal versuchen".
                    if wache.as_ref().is_none_or(|w| w.is_finished()) {
                        wieder = Wieder::default();
                        wache = wachen(&v);
                    }
                    let stand = hier.verbunden(&v.ich);
                    verbindung = Some(v);
                    if stand.is_some_and(|n| !sagen(n)) {
                        return;
                    }
                    n
                }
                Err(f) if f != Fehler::Anmeldung && verbindung.as_ref().is_some_and(|v| v.nur_hier) => {
                    Nachricht::OhneNetz(verbindung.as_ref().and_then(|v| v.zeit), f.text())
                }
                Err(f) => match Some(&f).filter(|f| **f != Fehler::Anmeldung).and_then(|f| hier.als_server(f)) {
                    Some((mut v, [n, ohne])) => {
                        v.neue_namen = verbindung.take().map_or(std::mem::take(&mut namen), |v| v.neue_namen);
                        verbindung = Some(v);
                        if !sagen(n) {
                            return;
                        }
                        ohne
                    }
                    None => Nachricht::Getrennt(f),
                },
            };
            if !sagen(n) {
                return;
            }
            continue;
        }
        if raus.take() {
            namen = verbindung.take().map_or(namen, |v| v.neue_namen);
            if !sagen(Nachricht::Getrennt(Fehler::Anmeldung)) {
                return;
            }
            raus.set(false);
        }
        let Some(v) = &mut verbindung else {
            // Wer etwas ändern wollte, muss erfahren, dass es nicht ging.
            if absage(a, t!("Das Postfach ist gerade nicht verbunden.")).is_some_and(|n| !sagen(n)) {
                return;
            }
            continue;
        };
        if let Some(w) = warten_auf_server.as_mut().filter(|_| {
            use Auftrag::*;
            matches!(a, Monat(_) | Fremd(..) | Belegt(..) | Abwesend(None) | Aufgaben(None) | Kontakte(None) | Regeln(None))
        }) {
            w.push(a);
            continue;
        }
        if v.nur_hier
            && (a.aendert() || matches!(a, Auftrag::Termin(_) | Auftrag::Anhang(_) | Auftrag::AlsAnhang(_) | Auftrag::Regeln(_)))
        {
            if absage(a, t!("Jetzt geht nur Lesen.")).is_some_and(|n| !sagen(n)) {
                return;
            }
            continue;
        }
        if matches!(a, Auftrag::NeuerOrdner { .. } | Auftrag::OrdnerAendern(..)) {
            // Sie kennt nur die alten Namen.
            (hinten, hinten_ab) = (None, Instant::now());
        }
        let fuer = a.clone();
        let stapel = if let Auftrag::Schritt(s) = &a { gleiche(s.clone(), i, &mut offen) } else { vec![] };
        let alle = stapel.clone();
        let netz_weg = Cell::new(false);
        let tun = std::panic::AssertUnwindSafe(|| match a {
            Auftrag::Verbinden(_) | Auftrag::Lokal(_) => true,
            Auftrag::Mail(id) => {
                let name = v.name(&id);
                let da = vorrat.iter_mut().find(|(i, _)| *i == name).and_then(|(_, b)| b.take());
                // Was hier genauso liegt wie auf dem Server, steht sofort da.
                if let Some(b) = da.or_else(|| hier.lager.as_ref()?.unveraendert(&name)) {
                    return sagen(Nachricht::Mail(id, Ok(b)));
                }
                let r = match v.server.mail(&name) {
                    // Liegt sie hier, muss niemand auf das Netz warten.
                    Err(f @ Fehler::Netz(_)) => {
                        netz_weg.set(true);
                        hier.lager.as_mut().and_then(|l| l.mail(&name).ok()).ok_or(f)
                    }
                    r => r,
                };
                sagen(Nachricht::Mail(id, r))
            }
            Auftrag::Gesehen => true,
            Auftrag::Vorrat(id) => {
                let name = v.name(&id);
                let da = vorrat.iter().any(|(i, b)| *i == name && b.is_some())
                    || hier.lager.as_ref().is_some_and(|l| l.liegt_da(&name));
                // Liegt sie hier, kommt sie gleich in die Liste. Dann wartet der Klick auf gar nichts.
                if let Some(b) = hier.lager.as_ref().and_then(|l| l.unveraendert(&name)).filter(taugt) {
                    return sagen(Nachricht::Voraus(id, Box::new(b)));
                }
                if da || v.nur_hier {
                    return true;
                }
                let id = name;
                vorrat.retain(|(i, _)| *i != id);
                let b = v.server.mail(&id).ok().filter(taugt);
                vorrat.truncate(VORRAT - 1);
                vorrat.push_front((id, b));
                true
            }
            Auftrag::Schritt(_) => v.schritte(alle).into_iter().all(|(s, r)| sagen(Nachricht::Schritt(s, r))),
            Auftrag::Anhang(h) => {
                let r = v.anhang(&h);
                sagen(Nachricht::Anhang(*h, r))
            }
            Auftrag::Hinaus(p) => {
                let (nummer, senden) = (p.nummer, p.senden);
                sagen(Nachricht::Hinaus(nummer, senden, v.hinaus(*p)))
            }
            Auftrag::Person(adresse) => {
                let a = auskunft(v, &adresse);
                sagen(Nachricht::Person(adresse, a))
            }
            Auftrag::Abwesend(neu) => {
                let geaendert = neu.is_some();
                let erg = match neu {
                    // Hat der Server es angenommen, gilt es, auch wenn das Nachsehen danach nicht klappt.
                    Some(a) => v.server.abwesend_setzen(&a).map(|()| v.server.abwesend().unwrap_or(*a)),
                    None => v.server.abwesend(),
                };
                sagen(Nachricht::Abwesend(erg, geaendert))
            }
            Auftrag::Kategorie(name, farbe) => {
                let erg = v.server.kategorie_neu(&name, farbe);
                sagen(Nachricht::Kategorie(name, farbe, erg))
            }
            Auftrag::Aufgaben(tat) => {
                let getan = tat.map(|t| {
                    let erg = v.server.aufgabe_tun(&t);
                    (t, erg)
                });
                sagen(Nachricht::Aufgaben(getan, v.server.aufgaben()))
            }
            Auftrag::Kontakte(tat) => {
                let getan = tat.map(|t| {
                    let erg = v.server.kontakt_tun(&t);
                    (t, erg)
                });
                sagen(Nachricht::Kontakte(getan, v.server.kontakte()))
            }
            Auftrag::Regeln(tat) => {
                let getan = match &tat {
                    Some(RegelTat::Neu(von, i)) => match v.ordner.get(*i).cloned() {
                        Some(o) => v.server.regel_neu(von, &o),
                        None => Err(Fehler::Fehlt(t!("Den Ordner gibt es nicht mehr.").into())),
                    },
                    Some(RegelTat::Weg(id)) => v.server.regel_weg(id),
                    None => Ok(()),
                };
                let erg = getan.and_then(|()| v.server.regeln()).map(|r| {
                    let wo = |r: &Regel| r.nach.as_ref().and_then(|n| v.ordner.iter().position(|o| o == n));
                    (r.liste.into_iter().map(|r| (wo(&r), r)).collect(), r.von_outlook)
                });
                sagen(Nachricht::Regeln(erg, tat))
            }
            Auftrag::AlsAnhang(mails) => {
                let r = v.als_dateien(&mails);
                sagen(Nachricht::AlsAnhang(r))
            }
            Auftrag::NeuerOrdner { eltern, konto, name } => {
                let eltern = eltern.and_then(|i| v.ordner.get(i)).cloned();
                let postfach = konto.checked_sub(1).and_then(|k| v.geteilt.get(k)).map(|g| g.adresse.clone());
                let erg = v.server.ordner_anlegen(eltern.as_deref(), postfach.as_deref(), &name);
                sagen(Nachricht::NeuerOrdner(name, erg))
            }
            Auftrag::OrdnerAendern(i, tat) => {
                let stelle =
                    |i: usize| v.ordner.get(i).ok_or_else(|| Fehler::Fehlt(t!("Diesen Ordner gibt es nicht mehr.").into()));
                let erg = match &tat {
                    OrdnerTat::Umbenennen(name) => stelle(i).and_then(|id| v.server.ordner_umbenennen(id, name)),
                    OrdnerTat::Loeschen(None) => stelle(i).and_then(|id| v.server.ordner_loeschen(id)),
                    OrdnerTat::AlleGelesen => stelle(i).and_then(|id| v.server.alle_gelesen(id)),
                    OrdnerTat::Leeren => stelle(i).and_then(|id| v.server.ordner_leeren(id)),
                    OrdnerTat::Loeschen(Some(z)) => {
                        stelle(i).and_then(|id| Ok((id, stelle(*z)?))).and_then(|(id, z)| v.server.ordner_verschieben(id, z))
                    }
                };
                sagen(Nachricht::OrdnerGeaendert(i, tat, erg))
            }
            Auftrag::Leute(text) => {
                let erg = v.server.personen(&text);
                sagen(Nachricht::Leute(text, erg))
            }
            Auftrag::Suche(text, ab) => {
                let ab = ab.min(v.ordner.len());
                // Immer nur ein Postfach auf einmal.
                let ende = v.konto_von.iter().skip(ab).take_while(|k| Some(*k) == v.konto_von.get(ab)).count();
                let bis = ab + ende.min(SUCHE_ORDNER);
                let erg = v.server.suchen(&text, &v.ordner[ab.min(bis)..bis], SUCHE_JE);
                // Lehnt der Server ein Stück ab, etwa weil nur der Posteingang freigegeben ist, geht es dahinter weiter.
                let erg = match erg {
                    Err(Fehler::Fehlt(_) | Fehler::Abgelehnt(..)) if ab > 0 || bis < v.ordner.len() => {
                        Ok(Treffer { fehlen: bis - ab, ..Treffer::default() })
                    }
                    e => e,
                };
                let fertig = erg.is_err() || bis == v.ordner.len();
                let (mehr, fehlen) = erg.as_ref().map_or((false, 0), |t| (t.mehr, t.fehlen));
                let stelle = |id: &String| v.ordner.iter().position(|o| o == id);
                let erg = erg.map(|t| t.mails.into_iter().filter_map(|(o, k)| Some(anzeige::mail(k, stelle(&o)?))).collect());
                if !fertig {
                    offen.push(Auftrag::Suche(text.clone(), bis));
                }
                sagen(Nachricht::Gefunden { text, erg, fertig, mehr, fehlen })
            }
            Auftrag::Mails(ordner, ab) => {
                let Some(id) = v.ordner.get(ordner) else { return true };
                let erg = v.server.mails(id, ab, deskpulse_kern::blaettern::SEITE);
                netz_weg.set(matches!(erg, Err(Fehler::Netz(_))));
                // Neue Mails öffnet gleich jemand. Ihr Text kommt mit, sobald sonst nichts zu tun ist.
                let ohne = v.server.nur_mails();
                let gleich = v.eingang.as_ref() == Some(id) || ohne;
                if let (0, false, true, Ok(s)) = (ab, v.nur_hier, gleich, &erg) {
                    let da =
                        |id: &String| vorrat.iter().any(|(i, _)| i == id) || hier.lager.as_ref().is_some_and(|l| l.liegt_da(id));
                    let neu = s
                        .mails
                        .iter()
                        .take(if ohne { VORRAT_LISTE } else { VORRAT_NEU })
                        .filter(|k| (ohne || !k.gelesen) && !da(&k.id));
                    let neu: Vec<_> = neu.map(|k| Auftrag::Vorrat(k.id.clone())).filter(|a| !offen.contains(a)).collect();
                    offen.extend(neu);
                }
                let erg = erg.map(|s| (s.mails.into_iter().map(|k| anzeige::mail(k, ordner)).collect(), s.ende));
                sagen(Nachricht::Mails { ordner, ab, erg })
            }
            Auftrag::Sortiert(wie, ordner, ab) => {
                let Some(id) = v.ordner.get(ordner) else { return true };
                let erg = v.server.mails_sortiert(id, wie, ab, deskpulse_kern::blaettern::SEITE);
                netz_weg.set(matches!(erg, Err(Fehler::Netz(_))));
                let erg = erg.map(|s| (s.mails.into_iter().map(|k| anzeige::mail(k, ordner)).collect(), s.ende));
                sagen(Nachricht::Sortiert { wie, ordner, erg })
            }
            Auftrag::Ordner => {
                v.zaehlen();
                sagen(Nachricht::Zahlen(v.zahlen.clone()))
            }
            Auftrag::Monat(ab) => {
                let ende = ab.plus_monate(1);
                let t = v.server.termine(ab, ende).map(|t| anzeige::termine(t, ab, ende));
                sagen(Nachricht::Termine(ab, t))
            }
            Auftrag::Fremd(adresse, ab) => {
                let ende = ab.plus_monate(1);
                let t = v.server.termine_von(&adresse, ab, ende).map(|t| anzeige::termine(t, ab, ende));
                sagen(Nachricht::Fremd(adresse, ab, t))
            }
            Auftrag::Belegt(mut adressen, ab) => {
                // Stück für Stück, damit ein Klick nicht auf alle Räume warten muss.
                let rest = adressen.split_off(adressen.len().min(v.server.raeume_je_frage()));
                let weiter = Auftrag::Belegt(rest, ab);
                if !matches!(&weiter, Auftrag::Belegt(r, _) if r.is_empty()) && !offen.contains(&weiter) {
                    offen.push(weiter);
                }
                let raeume: Vec<Raum> = v.raeume.iter().filter(|r| adressen.contains(&r.adresse)).cloned().collect();
                if raeume.is_empty() {
                    return true;
                }
                let ende = ab.plus_monate(1);
                let alle = v.server.belegt_viele(&raeume, ab, ende);
                raeume.into_iter().zip(alle).all(|(r, b)| {
                    let netz = matches!(b, Err(Fehler::Netz(_)));
                    sagen(Nachricht::Belegt(r.adresse, ab, b.ok().map(|b| anzeige::belegung(b, ab, ende)), netz))
                })
            }
            Auftrag::Termin(f) => {
                let e = f.ausfuehren(&mut *v.server, Some(&v.firma));
                sagen(Nachricht::Termin(Box::new(e)))
            }
        });
        let da = std::panic::catch_unwind(tun).unwrap_or_else(|_| {
            let f = || Fehler::Fehlt(t!(GESTOLPERT).into());
            let n = match fuer {
                Auftrag::Schritt(_) => return stapel.into_iter().all(|s| sagen(Nachricht::Schritt(s, Err(f())))),
                Auftrag::Mail(id) => {
                    Some(Nachricht::Mail(id, Err(Fehler::Fehlt(t!("Diese Mail kann DeskPulse nicht lesen.").into()))))
                }
                Auftrag::Mails(ordner, ab) => Some(Nachricht::Mails { ordner, ab, erg: Err(f()) }),
                Auftrag::Sortiert(wie, ordner, _) => Some(Nachricht::Sortiert { wie, ordner, erg: Err(f()) }),
                Auftrag::Fremd(adresse, ab) => Some(Nachricht::Fremd(adresse, ab, Err(f()))),
                Auftrag::Leute(text) => Some(Nachricht::Leute(text, Err(f()))),
                Auftrag::Suche(text, _) => {
                    Some(Nachricht::Gefunden { text, erg: Err(f()), fertig: true, mehr: false, fehlen: 0 })
                }
                a => absage(a, t!(GESTOLPERT)),
            };
            n.is_none_or(sagen)
        });
        if !da {
            return;
        }
        for (adresse, frage) in v.server.neu_abgelehnt() {
            let warum = t!("Benutzer oder Passwort stimmen nicht.").into();
            if !sagen(Nachricht::Abgelehnt(Fehlend { adresse, warum, frage: Some(frage) })) {
                return;
            }
        }
        // Vielleicht hakt es nur kurz. Erst wenn auch ein neuer Versuch scheitert, kommt alles von hier.
        // Bittet der Server um Ruhe, wäre das nur noch mehr Arbeit für ihn.
        if netz_weg.get() && klopft.is_none() && ruhe::rest().is_zero() && hier.lager.as_ref().is_some_and(|l| l.ich().is_some())
        {
            klopft = Some(klopfen(quelle, von_hand_zuletzt.clone()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unbeantwortete_aenderungen() {
        let (d, mut her) = Draht::neu(Quelle::Erfunden(None));
        d.holen(Auftrag::Ordner);
        assert!(!d.offen());
        let s = |id: &str| Schritt { id: id.into(), tat: Tat::Gelesen(true), davor: Tat::Gelesen(false) };
        d.holen(Auftrag::Schritt(s("1")));
        d.holen(Auftrag::Schritt(s("2")));
        for noch in [true, false] {
            // Ohne Verbindung geht es nicht, eine Antwort gibt es trotzdem für jede.
            let n = loop {
                match her.try_recv() {
                    Ok(n) => break n,
                    Err(_) => std::thread::sleep(Duration::from_millis(5)),
                }
            };
            assert_eq!(n.geaendert(), Some(false));
            assert!(d.offen());
            d.beantwortet();
            assert_eq!(d.offen(), noch);
        }
        d.beantwortet();
        assert!(!d.offen());
    }

    /// Was als Nächstes kommt und passt. Alles andere davor fällt weg.
    fn bis<T>(her: &mut UnboundedReceiver<Nachricht>, passt: impl Fn(Nachricht) -> Option<T>) -> T {
        let ende = Instant::now() + Duration::from_secs(60);
        loop {
            match her.try_recv() {
                Ok(n) => {
                    if let Some(t) = passt(n) {
                        return t;
                    }
                }
                Err(_) if Instant::now() < ende => std::thread::sleep(Duration::from_millis(5)),
                Err(_) => panic!("kommt nicht"),
            }
        }
    }

    #[test]
    fn lesen_ohne_verbindung() {
        let ort = std::env::temp_dir().join(format!("deskpulse-ohne-netz-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&ort);
        let ordner = |n| match n {
            Nachricht::Verbunden { ordner, .. } => Some(ordner),
            _ => None,
        };
        static WEG: AtomicBool = AtomicBool::new(false);
        // Erst mit Verbindung: Die neuesten Mails kommen auf den PC.
        let (d, mut her) = Draht::mit_lager(Quelle::Weg(&WEG), Some(ort.clone()));
        d.holen(Auftrag::Lokal(true));
        d.holen(Auftrag::Verbinden(vec![]));
        assert!(bis(&mut her, ordner).iter().any(|o| o.konto == 1));
        bis(&mut her, |n| matches!(n, Nachricht::Lokal(z, None) if z.da >= 20).then_some(()));
        // Mittendrin ist der Server weg. Die neueste Mail geht trotzdem auf, danach kommt alles von hier.
        WEG.store(true, Relaxed);
        d.holen(Auftrag::Mail("0".into()));
        assert!(bis(&mut her, |n| if let Nachricht::Mail(_, r) = n { Some(r.is_ok()) } else { None }));
        // Dafür brauchte es ihn gar nicht. Erst die nächste Liste merkt, dass er fehlt.
        d.holen(Auftrag::Mails(0, 0));
        assert!(bis(&mut her, ordner).iter().all(|o| o.konto == 0));
        bis(&mut her, |n| matches!(n, Nachricht::OhneNetz(Some(_), _)).then_some(()));
        // Und wieder da: Ein Versuch genügt, auch die geteilten Postfächer sind zurück.
        WEG.store(false, Relaxed);
        d.holen(Auftrag::Verbinden(vec![]));
        assert!(bis(&mut her, ordner).iter().any(|o| o.konto == 1));
        drop((d, her));
        std::thread::sleep(Duration::from_millis(400));

        // Nach einem Neustart steht gleich da, was hier liegt, und kurz darauf alles vom Server.
        let (d, mut her) = Draht::mit_lager(Quelle::Weg(&WEG), Some(ort.clone()));
        d.holen(Auftrag::Lokal(true));
        d.holen(Auftrag::Verbinden(vec![]));
        d.holen(Auftrag::Monat(zeit::heute(zeit::windows_zone)));
        assert!(bis(&mut her, ordner).iter().all(|o| o.konto == 0));
        bis(&mut her, |n| matches!(n, Nachricht::ErstVonHier(Some(_))).then_some(()));
        let da = bis(&mut her, |n| match n {
            Nachricht::Verbunden { ordner, .. } => Some(ordner),
            Nachricht::Termine(..) | Nachricht::OhneNetz(..) => panic!("nichts davon, solange der Server gleich da ist"),
            _ => None,
        });
        assert!(da.iter().any(|o| o.konto == 1));
        // Die Oberfläche kennt noch die alten Nummern der Ordner: Verschoben wird erst, wenn sie die neuen hat.
        let nach = || Schritt { id: "0".into(), tat: Tat::Nach(2), davor: Tat::Nach(0) };
        let ging = |her: &mut _| bis(her, |n| if let Nachricht::Schritt(_, r) = n { Some(r.is_ok()) } else { None });
        d.holen(Auftrag::Schritt(nach()));
        assert!(!ging(&mut her));
        // Einmal für die Liste von hier, einmal für die vom Server.
        d.holen(Auftrag::Gesehen);
        d.holen(Auftrag::Schritt(nach()));
        assert!(!ging(&mut her));
        d.holen(Auftrag::Gesehen);
        d.holen(Auftrag::Schritt(nach()));
        assert!(ging(&mut her));
        drop((d, her));
        std::thread::sleep(Duration::from_millis(400));

        // Ohne Server steht die Liste auch da, geändert wird nichts.
        WEG.store(true, Relaxed);
        let (d, mut her) = Draht::mit_lager(Quelle::Weg(&WEG), Some(ort.clone()));
        d.holen(Auftrag::Lokal(true));
        d.holen(Auftrag::Verbinden(vec![]));
        let da = bis(&mut her, ordner);
        assert!(!da.is_empty() && da.iter().all(|o| o.konto == 0));
        bis(&mut her, |n| matches!(n, Nachricht::OhneNetz(..)).then_some(()));
        let eingang = da.iter().position(|o| o.art == deskpulse_kern::mail::Art::Eingang).unwrap();
        d.holen(Auftrag::Mails(eingang, 0));
        let mails = bis(&mut her, |n| if let Nachricht::Mails { erg, .. } = n { erg.ok() } else { None }).0;
        assert!(!mails.is_empty());
        let s = Schritt { id: mails[0].id.clone(), tat: Tat::Gelesen(true), davor: Tat::Gelesen(false) };
        d.holen(Auftrag::Schritt(s));
        assert!(bis(&mut her, |n| if let Nachricht::Schritt(_, r) = n { Some(r.is_err()) } else { None }));
        // Noch ein Versuch läuft nebenher und ändert nichts an der Liste.
        d.holen(Auftrag::Verbinden(vec![]));
        assert!(bis(&mut her, |n| match n {
            Nachricht::OhneNetz(..) => Some(true),
            Nachricht::Verbunden { .. } | Nachricht::Getrennt(_) => Some(false),
            _ => None,
        }));
        // Ausschalten löscht alles.
        d.holen(Auftrag::Lokal(false));
        bis(&mut her, |n| matches!(n, Nachricht::Getrennt(_)).then_some(()));
        assert!(!ort.exists());
    }

    #[test]
    fn vorausgeladenes_ist_gleich_da() {
        static WEG: AtomicBool = AtomicBool::new(false);
        let (d, mut her) = Draht::mit_lager(Quelle::Weg(&WEG), None);
        d.holen(Auftrag::Verbinden(vec![]));
        bis(&mut her, |n| matches!(n, Nachricht::Verbunden { .. }).then_some(()));
        d.holen(Auftrag::Gesehen);
        d.holen(Auftrag::Vorrat("7".into()));
        // Vorausgeladenes kommt zuletzt dran. Ist danach noch etwas beantwortet, liegt es da.
        for _ in 0..2 {
            std::thread::sleep(Duration::from_millis(300));
            d.holen(Auftrag::Ordner);
            bis(&mut her, |n| matches!(n, Nachricht::Zahlen(_)).then_some(()));
        }
        WEG.store(true, Relaxed);
        let mail = |her: &mut _| bis(her, |n| if let Nachricht::Mail(_, r) = n { Some(r.is_ok()) } else { None });
        d.holen(Auftrag::Mail("7".into()));
        assert!(mail(&mut her), "sie war schon geholt");
        d.holen(Auftrag::Mail("8".into()));
        assert!(!mail(&mut her), "diese hat niemand geholt");
    }

    /// Ein Umweg zum Testserver, auf dem jede Richtung `je` braucht. Zurück kommt sein Port.
    fn umweg(ziel: u16, je: Duration) -> u16 {
        use std::{
            io::{Read, Write},
            net::{TcpListener, TcpStream},
        };
        let tuer = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = tuer.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for a in tuer.incoming().flatten() {
                let b = TcpStream::connect(("127.0.0.1", ziel)).unwrap();
                for (mut von, mut nach) in [(a.try_clone().unwrap(), b.try_clone().unwrap()), (b, a)] {
                    let (hin, her) = channel::<(Instant, Vec<u8>)>();
                    std::thread::spawn(move || {
                        let mut puffer = vec![0; 1 << 16];
                        while let Ok(n @ 1..) = von.read(&mut puffer) {
                            if hin.send((Instant::now() + je, puffer[..n].to_vec())).is_err() {
                                return;
                            }
                        }
                    });
                    std::thread::spawn(move || {
                        for (ab, daten) in her {
                            std::thread::sleep(ab.saturating_duration_since(Instant::now()));
                            if nach.write_all(&daten).is_err() {
                                return;
                            }
                        }
                        let _ = nach.shutdown(std::net::Shutdown::Both);
                    });
                }
            }
        });
        port
    }

    /// Klickt sich durch einen frisch eingerichteten Posteingang, während im Hintergrund alles auf den PC kommt.
    #[test]
    #[ignore = "braucht werkzeug/testserver.py"]
    fn klicken_ueber_eine_lange_leitung() {
        deskpulse_konto::testserver::fuellen("pascal", "INBOX", 300).unwrap();
        // SAFETY: Dieser Test läuft allein, siehe `docs/entwickeln.md`.
        unsafe { std::env::set_var("DESKPULSE_IMAP_UMWEG", umweg(18143, Duration::from_millis(75)).to_string()) };
        let ort = std::env::temp_dir().join(format!("deskpulse-lang-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&ort);
        let (d, mut her) = Draht::mit_lager(Quelle::TestserverImap, Some(ort.clone()));
        d.holen(Auftrag::Lokal(true));
        d.holen(Auftrag::Verbinden(vec![]));
        let ordner = bis(&mut her, |n| if let Nachricht::Verbunden { ordner, .. } = n { Some(ordner) } else { None });
        d.holen(Auftrag::Gesehen);
        let ein = ordner.iter().position(|o| o.art == Art::Eingang).unwrap();
        d.holen(Auftrag::Mails(ein, 0));
        let mails = bis(&mut her, |n| if let Nachricht::Mails { erg, .. } = n { erg.ok() } else { None }).0;
        let da = Instant::now();
        let mut voraus: HashMap<String, Duration> = HashMap::new();
        let mut zeiten = vec![];
        for (i, m) in mails.iter().take(60).enumerate() {
            // Die Oberfläche fragt nach dem, was zu sehen ist.
            if i % 12 == 0 {
                mails.iter().skip(i).take(15).for_each(|m| d.holen(Auftrag::Vorrat(m.id.clone())));
            }
            let naechster = Instant::now() + Duration::from_millis(400);
            while Instant::now() < naechster {
                match her.try_recv() {
                    Ok(Nachricht::Voraus(id, _)) => drop(voraus.entry(id).or_insert(da.elapsed())),
                    Ok(_) => {}
                    Err(_) => std::thread::sleep(Duration::from_millis(5)),
                }
            }
            let los = Instant::now();
            if !voraus.contains_key(&m.id) {
                d.holen(Auftrag::Mail(m.id.clone()));
                bis(&mut her, |n| match n {
                    Nachricht::Mail(id, r) if id == m.id => Some(assert!(r.is_ok())),
                    Nachricht::Voraus(id, _) if id == m.id => Some(()),
                    _ => None,
                });
            }
            zeiten.push(los.elapsed().as_millis());
            d.holen(Auftrag::Schritt(Schritt { id: m.id.clone(), tat: Tat::Gelesen(true), davor: Tat::Gelesen(false) }));
        }
        println!("Erste Texte nach {:?}, je Klick in ms: {zeiten:?}", voraus.values().min());
        let sofort = zeiten.iter().filter(|z| **z < 20).count();
        bis(&mut her, |n| matches!(n, Nachricht::Lokal(z, None) if z.da >= 300).then_some(()));
        println!("Alles auf dem PC nach {:?}", da.elapsed());
        drop((d, her));
        let _ = std::fs::remove_dir_all(&ort);
        assert!(sofort >= 55, "sofort da: {sofort} von 60");
        assert!(zeiten.iter().all(|z| *z < 1000));
    }

    #[test]
    fn wache_nach_einem_nein() {
        let (jetzt, mut w) = (Instant::now(), Wieder::default());
        let mut darf = |warum| {
            w.geendet(warum, jetzt);
            w.ab.is_some_and(|ab| (jetzt + NACH_NEIN..=jetzt + NACH_NEIN * 2).contains(&ab))
        };
        // Dasselbe Passwort geht am Stück nur zweimal hinaus. Lief es dazwischen, zählt es neu.
        assert!(darf(Ende::Anmeldung { lief: false }) && !darf(Ende::Anmeldung { lief: false }));
        assert!(darf(Ende::Anmeldung { lief: true }) && !darf(Ende::Anmeldung { lief: false }));
        assert!(darf(Ende::Nein) && darf(Ende::Nein) && !darf(Ende::Zu));
    }

    /// Auch wenn in einem Postfach für viele dauernd etwas ankommt, fragt nicht jeder PC pausenlos nach.
    #[test]
    fn viele_meldungen_werden_eine() {
        let (b, zahl) = (Buendel::neu(Duration::from_millis(300)), Arc::new(AtomicUsize::new(0)));
        let melden = || {
            let zahl = zahl.clone();
            b.melden(move || _ = zahl.fetch_add(1, Relaxed));
        };
        melden();
        assert_eq!(zahl.load(Relaxed), 1, "die erste geht sofort");
        (0..50).for_each(|_| melden());
        assert_eq!(zahl.load(Relaxed), 1);
        std::thread::sleep(Duration::from_millis(500));
        assert_eq!(zahl.load(Relaxed), 2, "die letzte geht nicht verloren");
    }

    #[test]
    fn geteilte_postfaecher_melden_sich() {
        let (d, mut her) = Draht::neu(Quelle::Erfunden(None));
        d.holen(Auftrag::Verbinden(vec![]));
        let beginn = Instant::now();
        // Von selbst sagt der erfundene Server erst nach zwanzig Sekunden etwas über das eigene Postfach.
        bis(&mut her, |n| matches!(n, Nachricht::Neues(Meldung::Mails)).then_some(()));
        assert!(beginn.elapsed() < Duration::from_secs(15));
        // Nach dem Aufwachen fängt auch diese Leitung neu an.
        ruhe::aufgewacht();
        d.holen(Auftrag::Ordner);
        bis(&mut her, |n| matches!(n, Nachricht::Neues(Meldung::Steht)).then_some(()));
        bis(&mut her, |n| matches!(n, Nachricht::Neues(Meldung::Mails)).then_some(()));
        assert!(beginn.elapsed() < Duration::from_secs(18));
    }

    #[test]
    fn geteilte_postfaecher() {
        let hand = ["SUPPORT@firma.example".to_string(), "gibtsnicht@firma.example".into(), "pascal@firma.example".into()];
        let (v, n) = verbinden(Quelle::Erfunden(None), &hand).ok().unwrap();
        let Nachricht::Verbunden { ordner, geteilt, fehlen, .. } = n else { panic!() };
        // Zweimal genannt ist einmal da, das eigene kommt nicht noch einmal.
        assert_eq!(geteilt.iter().map(|g| g.name.as_str()).collect::<Vec<_>>(), ["Support"]);
        assert_eq!(fehlen.iter().map(|f| f.adresse.as_str()).collect::<Vec<_>>(), ["gibtsnicht@firma.example"]);
        assert_eq!(ordner.iter().filter(|o| o.konto == 1).count(), 4);
        assert_eq!((v.konto_von.first(), v.konto_von.last(), v.zahlen.len()), (Some(&0), Some(&1), ordner.len()));
        let mut v = v;
        v.zahlen.fill((7, 7));
        v.zaehlen();
        assert!(!v.zahlen.contains(&(7, 7)));
    }

    /// Nach dem Verbinden können die Ordner andere Nummern haben. Überholt es eine Änderung, trifft sie den falschen.
    #[test]
    fn verbinden_ueberholt_keine_aenderung() {
        let (hin, auftraege) = channel();
        let (melden, mut her) = unbounded();
        hin.send(Auftrag::Verbinden(vec![])).unwrap();
        let neu = |name: &str| Auftrag::NeuerOrdner { eltern: Some(0), konto: 0, name: name.into() };
        // „Aaa“ steht danach vor oder hinter „Kunden“, auf jeden Fall verschiebt sich etwas.
        for a in [
            neu("Aaa"),
            Auftrag::OrdnerAendern(1, OrdnerTat::Umbenennen("Kunden neu".into())),
            Auftrag::Verbinden(vec!["zoe@firma.example".into()]),
        ] {
            hin.send(a).unwrap();
        }
        drop(hin);
        arbeiten(&auftraege, &melden, Quelle::Erfunden(None), Hier::neu(None));
        drop(melden);
        let mut folge = vec![];
        while let Ok(n) = her.try_recv() {
            match n {
                Nachricht::Verbunden { ordner, .. } => {
                    folge.push(ordner.into_iter().map(|o| o.name).collect::<Vec<_>>().join("|"))
                }
                Nachricht::NeuerOrdner(_, r) | Nachricht::OrdnerGeaendert(_, _, r) => folge.push(format!("{r:?}")),
                _ => {}
            }
        }
        assert_eq!(folge.len(), 4, "{folge:?}");
        assert_eq!((folge[1].as_str(), folge[2].as_str()), ("Ok(())", "Ok(())"));
        assert!(folge[3].contains("Kunden neu") && folge[3].contains("Aaa"), "{folge:?}");
    }

    #[test]
    fn gleiche_aenderungen_gehen_zusammen() {
        let s = |id: &str, tat| Schritt { id: id.into(), tat, davor: Tat::Nach(0) };
        let a = |id: &str, tat| Auftrag::Schritt(s(id, tat));
        let mut offen =
            vec![Auftrag::Ordner, a("2", Tat::Nach(1)), a("3", Tat::Nach(1)), a("1", Tat::Nach(0)), a("4", Tat::Nach(1))];
        // Nur was direkt folgt. Das Zurückholen dazwischen darf niemand überholen.
        let ids = |l: Vec<Schritt>| l.into_iter().map(|s| s.id).collect::<Vec<_>>();
        assert_eq!(ids(gleiche(s("1", Tat::Nach(1)), 1, &mut offen)), ["1", "2", "3"]);
        assert_eq!(offen, [Auftrag::Ordner, a("1", Tat::Nach(0)), a("4", Tat::Nach(1))]);
        // Zweimal dieselbe Mail geht nicht in eine Anfrage, und irgendwann ist sie voll.
        let mut offen = vec![a("1", Tat::Weg)];
        assert_eq!(gleiche(s("1", Tat::Weg), 0, &mut offen).len(), 1);
        let mut offen: Vec<_> = (0..80).map(|i| a(&i.to_string(), Tat::Weg)).collect();
        assert_eq!((gleiche(s("x", Tat::Weg), 0, &mut offen).len(), offen.len()), (AUF_EINMAL, 31));
    }
}
