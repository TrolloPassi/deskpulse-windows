//! Mails: Ordner, Liste, Lesebereich und Schreiben. Der Aufbau ist der, den man aus Outlook kennt.

use crate::stil::px;
use crate::{
    Bereich, Zurueck,
    abwesend::AntwortSetzen,
    angefangen::{Angefangen, Sicherung},
    datei, draussen,
    druck::{self, Heft, KOPIEN, Wie},
    echt::{Auftrag, Auskunft, Draht, Holen, MAIL_GROESSE, OrdnerTat, Post, RegelTat},
    feld,
    kalender::zusage_text,
    kontakte::{KontaktForm, KontaktTun},
    mailfenster, nutzer, protokoll, schreibfenster,
    stil::*,
    system,
    teile::*,
    web::{Browser, Meldung, Seite},
};
use base64::Engine as _;
use deskpulse_kern::{
    blaettern::{Geladen, SEITE},
    datei::{ausfuehrbar, sauberer_name},
    datum::{Datum, uhr, uhr_lesen, wochentag, wochentag_kurz},
    demo,
    einstellungen::BAUSTEINE,
    farbe::Farbe,
    frei::{self, Lage},
    gestalt,
    html::{self, Blatt},
    kategorie::Kategorie,
    mail::{
        Anhang, Antwort, Art as Ablage, Ast, Einladung, Entwurf, Faden, Fahne, Filter, Inhalt, Lesen, Mail, Postfach, Reihe,
        Schritt, Sortierung, Wer, Zeile, Zusage, baustein_dazu, dateiname, einsetzen, empfaenger, fertige_empfaenger, getippt,
        nennt_anhang, pfeil, wann, zeit as mailzeit,
    },
    schreibhilfe::Umfeld,
    schutz,
    signatur::Signaturen,
    suche::{self, setzen},
    text::zeigbar,
};
use deskpulse_kern::{t, tf};
use deskpulse_konto::{
    Abwesend, Ausgang, Brief, Fehler, Kontakt, KontaktTat, Person, anzeige,
    termin::{self, Frage, Umfang},
    zeit::{self, Zeit},
};
use futures::{StreamExt as _, channel::mpsc};
use gpui_kit::{
    base::{
        Button, Scrollbar, TextSelection, Theme, VirtualListScrollHandle,
        input::{
            Copy, InputAccessibility, InputEditsEvent, InputEvent, InputState, MoveDown, MoveUp, Paste, Position, Redo,
            SelectAll, Textarea, TextareaState, Undo,
        },
        text::{TextView, TextViewStyle},
        v_virtual_list,
    },
    prelude::*,
    *,
};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};
use windows::Win32::Foundation::RECT;

const ZEILE: f32 = 78.;
pub const BILDER_AUS: &str = "Bilder aus dem Netz sind aus. Sie verraten, dass du liest.";
const ZEILE_KOMPAKT: f32 = 56.;
/// So lange darf das WebView2 für eine Mail brauchen. Auf einem lahmen PC startet es viele Sekunden lang.
const WEB_GEDULD: Duration = Duration::from_secs(25);
/// Braucht es länger als das, steht so lange der Text da.
const WEB_TEXT_NACH: Duration = Duration::from_millis(900);
const GRUPPE: f32 = 34.;
/// Die Spalte neben der Druckvorschau.
const DRUCK_BREIT: f32 = 256.;
const OHNE_VORSCHAU: &str = "Die Vorschau geht hier nicht. Drucken kannst du trotzdem.";

/// Was man mit Mails tun kann, egal ob über Knopf, Taste oder Rechtsklick.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tun {
    Neu,
    Antwort(Antwort),
    Loeschen,
    Archiv,
    /// Nach der Rückfrage, oder gleich, wenn niemand gefragt werden will.
    Ablegen(Ablage),
    Verschieben(usize),
    /// Gezogene Mails in ein anderes Postfach, nach der Rückfrage.
    Hinueber(usize),
    VerschiebenWohin,
    Gelesen(bool),
    /// Setzt die Fahne oder nimmt sie weg.
    Fahne,
    FahneSetzen(Fahne),
    FahneWahl,
    /// Aus den gelöschten ganz weg.
    Endgueltig,
    AuswahlAufheben,
    AnhangOeffnen(usize),
    AnhangSpeichern(usize),
    AlleSpeichern,
    Zurueckholen,
    Posteingang,
    Adressbuch,
    Senden,
    FarbWahl,
    BausteinWahl,
    Baustein(usize),
    BausteinMerken,
    BausteinWegWahl,
    BausteinWeg(usize),
    SendeWahl,
    Quittung,
    /// Um diese Zeit senden. Ohne gleich.
    Spaeter(Option<frei::Punkt>),
    Junk(bool),
    RegelWohin,
    /// Alles von diesem Absender in den soundsovielten Ordner.
    Regel(usize),
    EigenesFenster,
    /// Die Mail, an der man schreibt, in ihr eigenes Fenster, und von dort zurück.
    SchreibFenster,
    Gestalten(gestalt::Stil),
    Liste(gestalt::Liste),
    GestaltWahl,
    /// Aus welchem Postfach die Mail kommt.
    VonWahl,
    Von(usize),
    SignaturWahl,
    Signatur(Option<u32>),
    /// Womit sich die Suche eingrenzen lässt.
    SuchWahl,
    Suchen(Such),
    SortierWahl,
    Unterhaltungen,
    Sortieren(Sortierung),
    /// Der Name wird im Baum eingetippt, gleich unter dieser Zeile.
    OrdnerNeu(Ast),
    OrdnerUmbenennen(Ast),
    /// Fragt nach, bevor der Ordner geht.
    OrdnerLoeschen(usize),
    OrdnerWeg(usize),
    KategorieWahl,
    Kategorie(Kategorie, bool),
    KategorienWeg,
    /// Hängt die gewählten Mails ganz an eine neue.
    AlsAnhang,
    Drucken,
    /// Der soundsovielte in der Liste neben der Vorschau.
    Drucker(usize),
    /// Im Text der Mail, ohne WebView2.
    TextKopieren,
    TextMarkieren,
    Zusagen(Zusage),
    AlleGelesen(usize),
    /// Fragt nach, bevor alles im Ordner endgültig geht.
    OrdnerLeeren(usize),
    OrdnerLeer(usize),
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Such {
    Von,
    Betreff,
    Anhang,
    Hier,
    /// So viele Tage zurück.
    Tage(i32),
    Zeitraum,
}

impl Tun {
    /// Wie es im Protokoll heißt, dahinter steht, wie viele Mails gewählt sind.
    fn name(self) -> &'static str {
        match self {
            Self::Neu => "Knopf Neu",
            Self::Antwort(Antwort::Absender) => "Knopf Antworten",
            Self::Antwort(Antwort::Alle) => "Knopf Allen antworten",
            Self::Antwort(Antwort::Weiter) => "Knopf Weiterleiten",
            Self::Loeschen => "Knopf Löschen",
            Self::Archiv => "Knopf Archiv",
            Self::Ablegen(_) => "Ablegen",
            Self::Verschieben(_) => "Knopf Verschieben",
            Self::Hinueber(_) => "In ein anderes Postfach verschieben",
            Self::VerschiebenWohin => "Verschieben, Ziele zeigen",
            Self::Gelesen(true) => "Knopf Gelesen",
            Self::Gelesen(false) => "Knopf Ungelesen",
            Self::Fahne | Self::FahneSetzen(_) => "Knopf Fahne",
            Self::FahneWahl => "Fahne, Auswahl zeigen",
            Self::Endgueltig => "Knopf Endgültig löschen",
            Self::AuswahlAufheben => "Auswahl aufheben",
            Self::AnhangOeffnen(_) => "Knopf Anhang öffnen",
            Self::AnhangSpeichern(_) | Self::AlleSpeichern => "Knopf Anhang speichern",
            Self::Zurueckholen => "Knopf Rückgängig",
            Self::Posteingang => "Posteingang zeigen",
            Self::Adressbuch => "Knopf Adressbuch",
            Self::Senden => "Knopf Senden",
            Self::Gestalten(_) | Self::Liste(_) => "Text gestalten",
            Self::GestaltWahl => "Text gestalten, Auswahl zeigen",
            Self::EigenesFenster => "In eigenem Fenster",
            Self::SchreibFenster => "Im eigenen Fenster schreiben",
            Self::SendeWahl => "Senden, Auswahl zeigen",
            Self::Quittung => "Lesebestätigung",
            Self::Spaeter(_) => "Später senden",
            Self::Junk(_) => "Junk melden",
            Self::RegelWohin | Self::Regel(_) => "Regel",
            Self::BausteinWahl | Self::Baustein(_) | Self::BausteinMerken | Self::BausteinWegWahl | Self::BausteinWeg(_) => {
                "Textbausteine"
            }
            Self::FarbWahl => "Farbe und Größe, Auswahl zeigen",
            Self::VonWahl => "Absender, Auswahl zeigen",
            Self::Von(_) => "Absender wählen",
            Self::SignaturWahl | Self::Signatur(_) => "Signatur wählen",
            Self::SuchWahl | Self::Suchen(_) => "Suche eingrenzen",
            Self::SortierWahl => "Sortieren, Auswahl zeigen",
            Self::Sortieren(_) => "Sortieren",
            Self::Unterhaltungen => "Unterhaltungen",
            Self::OrdnerNeu(_) => "Neuer Ordner",
            Self::OrdnerUmbenennen(_) => "Knopf Ordner umbenennen",
            Self::OrdnerLoeschen(_) => "Knopf Ordner löschen",
            Self::OrdnerWeg(_) => "Knopf Ordner wirklich löschen",
            Self::KategorieWahl => "Kategorien, Auswahl zeigen",
            Self::Kategorie(..) | Self::KategorienWeg => "Knopf Kategorie",
            Self::AlsAnhang => "Als Anhang weiterleiten",
            Self::Drucken => t!("Drucken"),
            Self::Drucker(_) => "Drucker wählen",
            Self::TextKopieren => "Text kopieren",
            Self::TextMarkieren => "Text markieren",
            Self::Zusagen(_) => "Knopf Einladung beantworten",
            Self::AlleGelesen(_) => "Alle als gelesen",
            Self::OrdnerLeeren(_) => t!("Knopf Ordner leeren"),
            Self::OrdnerLeer(_) => t!("Knopf Ordner wirklich leeren"),
        }
    }
}

/// Kleiner Bildschirm oder große Schrift: Dann rückt alles über dem Text zusammen.
fn ist_niedrig(window: &Window) -> bool {
    masse(window.viewport_size().height) < 620.
}

/// Wie eine gestaltete Mail gezeigt wird. Gilt für die offene Mail, die nächste beginnt wieder oben.
#[derive(Clone, Copy, PartialEq)]
pub enum Ansicht {
    /// Wie vom Absender gestaltet, im Dunkeln mit umgerechneten Farben.
    Original,
    /// Unverändert auf weißem Papier. Nur im Dunkeln ein Unterschied.
    Hell,
    /// Nur Text und Listen, ohne WebView2.
    Einfach,
}

/// Das WebView2 für gestaltete Mails. Es bleibt für die nächste Mail bereit.
struct Original {
    browser: Browser,
    /// Was es zeigt. Ändert sich etwas davon, lädt es neu.
    zeigt: Zeigt,
    laedt: bool,
    /// Es dauert, darum steht schon der Text da.
    solange_text: bool,
    _hoeren: Task<()>,
    _warten: Task<()>,
}

#[derive(Clone, Copy, PartialEq)]
struct Zeigt {
    lauf: usize,
    blatt: Blatt,
}

/// Die Anhänge eines Entwurfs, an dem gleich weitergeschrieben wird.
struct EntwurfHolt {
    mail: String,
    /// Der Text ist frisch vom Server.
    da: bool,
    dateien: Vec<(String, Option<PathBuf>)>,
}

impl EntwurfHolt {
    fn fertig(&self) -> bool {
        self.da && self.dateien.iter().all(|(_, p)| p.is_some())
    }
}

/// Die Druckvorschau. Der Browser dahinter ist nie zu sehen, er macht die Seiten und druckt sie.
struct Druck {
    /// Aus dem Kalender. Danach geht es dorthin zurück.
    kalender: bool,
    browser: Browser,
    melden: mpsc::UnboundedSender<Meldung>,
    _hoeren: Task<()>,
    betreff: String,
    drucker: Vec<String>,
    /// Was Windows ohne Zutun nimmt.
    standard: Option<String>,
    wahl: Option<String>,
    kopien: i32,
    /// Hier tippt man, welche Seiten es sein sollen.
    welche: Entity<InputState>,
    quer: bool,
    /// Edge macht gerade das PDF, so herum.
    macht: Option<bool>,
    /// Die Seiten sind unterwegs zum Drucker. Ein zweiter Klick druckt nicht doppelt.
    druckt: bool,
    /// Was nach dem Drucken zu sagen ist, und ob es schiefging.
    gesagt: Option<(SharedString, bool)>,
    /// Die Seite steht, das Druckfenster darf aufgehen.
    bereit: bool,
    hinweis: Option<&'static str>,
    heft: Option<Arc<Heft>>,
    /// Gezählt ab 0.
    seite: u32,
    /// Seite, Breite in Bildpunkten und das Bild dazu.
    bild: Option<(u32, u32, Arc<RenderImage>)>,
    /// Liest gerade das PDF oder malt eine Seite.
    holt: Option<Task<()>>,
    rollen: ScrollHandle,
}

impl Druck {
    /// Ist der zuletzt gewählte nicht mehr da, gilt wieder der Standard.
    fn gewaehlter(&self) -> Option<&str> {
        let da = |n: &Option<String>| n.clone().filter(|n| self.drucker.contains(n));
        let name = da(&self.wahl).or_else(|| da(&self.standard))?;
        self.drucker.iter().find(|n| **n == name).map(String::as_str)
    }

    /// Nichts, wenn sich das Getippte nicht drucken lässt.
    fn seiten(&self, cx: &App) -> Option<String> {
        druck::seiten_lesen(&self.welche.read(cx).value(), self.heft.as_ref().map_or(u32::MAX, |h| h.seiten))
    }
}

/// Ein Bild aus einer Signatur. Es hängt nur an, solange sein Name im Text steht.
struct Logo {
    /// Zu welcher Signatur es gehört.
    nr: u32,
    pfad: PathBuf,
    breite: Option<u32>,
}

struct Schreiben {
    titel: &'static str,
    konto: usize,
    /// Das Postfach, von dem aus sie gehen sollte, und das nach neuem Verbinden fehlt.
    von_weg: Option<String>,
    auf: Option<usize>,
    /// Nach neuem Verbinden gilt die Stelle in der Liste nicht mehr, nur noch die Kennung.
    auf_id: Option<String>,
    art: Option<Antwort>,
    alt: Option<String>,
    /// An, Cc und Bcc.
    an: [Entity<InputState>; 3],
    bcc_an: bool,
    dateien: Vec<PathBuf>,
    /// Auch die der Signaturen von vorhin. Rückgängig holt sie zurück.
    logos: Vec<Logo>,
    /// Aus dem Entwurf: wie breit seine Bilder zu sehen sind.
    breiten: Vec<(String, u32)>,
    /// Woher eine festgehaltene Datei kam.
    quellen: HashMap<PathBuf, PathBuf>,
    /// So viele eingefügte Bilder werden noch gepackt.
    packt: usize,
    wichtig: bool,
    /// Eine Lesebestätigung anfordern.
    quittung: bool,
    /// Tag und Uhrzeit, zu der sie erst hinausgehen soll.
    spaeter: Option<[Entity<InputState>; 2]>,
    vorschlag: Option<Vorschlag>,
    _abos: Vec<Subscription>,
    _warten: Task<()>,
    betreff: Entity<InputState>,
    text: Entity<TextareaState>,
    gestalter: feld::Gestalter,
    anfang: Entwurf,
    fehler: Option<String>,
    /// Sollte hinaus und kam zurück.
    gescheitert: bool,
    /// Wonach die App vor dem Senden gefragt hat, und seit wann die Frage dasteht.
    gefragt: Option<(Instant, String)>,
    /// Die Mail, auf die es geht, steht darunter. Nichts: offen, wenn genug Platz ist.
    alte_auf: Option<bool>,
    alte_text: std::cell::RefCell<Gemerkt>,
    /// Für diese Empfänger weiß die Rechtschreibprüfung schon Bescheid.
    geprueft_fuer: Option<SharedString>,
}

impl Schreiben {
    /// Bei einer Antwort steht der Empfänger schon fest, da schreibt man gleich los.
    fn fokus(&self, window: &mut Window, cx: &mut App) {
        if self.an[0].read(cx).value().is_empty() {
            self.an[0].update(cx, |x, cx| x.focus(window, cx));
        } else {
            self.text.update(cx, |x, cx| x.focus(window, cx));
        }
    }

    /// Nach neuem Verbinden: dieselbe Mail und dasselbe Postfach, auch wenn sie jetzt andere Nummern haben.
    fn umhaengen(&mut self, alt: &Postfach, konten: &[deskpulse_kern::mail::Konto]) {
        if let Some(i) = self.auf.take() {
            self.auf_id = alt.mail(i).map(|m| m.id.clone());
            self.anfang.auf = None;
        }
        let von = self.von_weg.take().or_else(|| alt.konten.get(self.konto).map(|k| k.adresse.clone()));
        let da = konten.iter().position(|k| Some(&k.adresse) == von.as_ref());
        // Fehlt das Postfach gerade, darf die Mail nicht still vom eigenen aus gehen.
        self.von_weg = von.filter(|_| da.is_none());
        self.konto = da.unwrap_or(0);
        self.anfang.konto = self.konto;
    }
}

/// Alles, was eine angefangene Mail in ein anderes Fenster mitnimmt. Die Felder selbst gehören zu ihrem Fenster.
pub struct Umzug {
    titel: &'static str,
    entwurf: Entwurf,
    zutat: feld::Zutat,
    logos: Vec<Logo>,
    quellen: HashMap<PathBuf, PathBuf>,
    von_weg: Option<String>,
    auf_id: Option<String>,
    fehler: Option<String>,
    gescheitert: bool,
    /// Tag und Uhrzeit zum Senden, so wie sie getippt sind.
    zeit: Option<[String; 2]>,
    /// Es steht etwas darin, das noch nirgends liegt.
    geaendert: bool,
}

impl Umzug {
    pub fn titel(&self) -> &'static str {
        self.titel
    }
}

/// Was mit einer Mail aus ihrem eigenen Fenster geschieht.
#[derive(Clone, Copy, PartialEq)]
enum Ende {
    Senden,
    Sichern,
    Verwerfen,
    Zurueck,
}

/// Wer aus dem Adressbuch zu dem passt, was gerade getippt wird.
struct Vorschlag {
    /// 0 ist An, 1 ist Cc, 2 ist Bcc.
    feld: usize,
    text: String,
    leute: Vec<Person>,
    /// Was dastand, als diese Leute gefunden wurden.
    zu: String,
    /// Wen Eingabe nimmt. Die Pfeiltasten wandern.
    wahl: usize,
}

const NUR_PROBE: &str = "Liegt unter „Gesendete Elemente“. Die Probe verschickt nichts wirklich.";

/// So lange lässt sich eine abgeschickte Mail noch zurückholen.
const BEDENKZEIT: Duration = Duration::from_secs(10);

const FARBEN: [(&str, gestalt::Stil); 5] = [
    ("Rot", gestalt::Stil::Rot),
    ("Grün", gestalt::Stil::Gruen),
    ("Blau", gestalt::Stil::Blau),
    ("Große Schrift", gestalt::Stil::Gross),
    ("Kleine Schrift", gestalt::Stil::Klein),
];

const GESTALTEN: [(&str, &str, &str, gestalt::Stil); 3] = [
    (zeichen::FETT, "Fett", "Strg+B", gestalt::Stil::Fett),
    (zeichen::KURSIV, "Kursiv", "Strg+I", gestalt::Stil::Kursiv),
    (zeichen::UNTERSTRICHEN, "Unterstrichen", "Strg+U", gestalt::Stil::Unterstrichen),
];

/// So schnell hintereinander ist das zweite Schließen keine Antwort auf eine Warnung.
pub const DOPPELKLICK: Duration = Duration::from_millis(1500);

/// Mehr Vorschläge verdecken nur das Schreiben.
const VORSCHLAEGE: usize = 5;

/// Was sonst jedes Bild eine Mail von vielen Megabyte neu durchsuchte.
#[derive(Default)]
struct Gemerkt {
    /// Welche Mail und wie lang ihr Text war.
    fuer: (usize, usize),
    netz: Option<bool>,
    einfach: Option<String>,
}

impl Gemerkt {
    fn passend(&mut self, lauf: usize, html: &str) {
        if self.fuer != (lauf, html.len()) {
            *self = Self { fuer: (lauf, html.len()), ..Self::default() };
        }
    }

    fn netz(&mut self, lauf: usize, html: &str) -> bool {
        self.passend(lauf, html);
        *self.netz.get_or_insert_with(|| html::bilder_im_netz(html))
    }

    fn einfach(&mut self, lauf: usize, html: &str) -> String {
        self.passend(lauf, html);
        self.einfach.get_or_insert_with(|| html::vereinfachen(html)).clone()
    }
}

/// Wie weit die neue Liste gerollt sein muss, damit die oberste sichtbare Mail stehen bleibt. Nichts, wenn alles bleibt.
fn nachruecken(alt: (&[Option<usize>], &[f32]), neu: (&[Option<usize>], &[f32]), gerollt: f32) -> Option<f32> {
    if gerollt < 1. {
        return None;
    }
    let mut oben = 0.;
    // Ist gerade die oberste weg, hält die nächste darunter die Stelle.
    for (mail, hoch) in alt.0.iter().zip(alt.1) {
        if oben + hoch > gerollt
            && let Some(stelle) = mail.and_then(|m| neu.0.iter().position(|n| *n == Some(m)))
        {
            let jetzt: f32 = neu.1[..stelle].iter().sum();
            return ((jetzt - oben).abs() > 0.5).then(|| (gerollt + jetzt - oben).max(0.));
        }
        oben += hoch;
    }
    None
}

/// Kam keine klare Antwort, kann es der Server trotzdem getan haben.
fn ungewiss(f: &Fehler) -> bool {
    matches!(f, Fehler::Netz(_) | Fehler::Antwort(_))
}

/// Hängt an der Rückfrage vor dem Löschen.
fn fuer_alle(postfach: Option<&str>) -> String {
    postfach.map_or(String::new(), |p| tf!(", für alle in „{p}“"; p))
}

/// Mails, die gerade mit der Maus gezogen werden.
#[derive(Clone)]
struct Zug {
    /// Nach neuem Verbinden zeigen die Stellen auf andere Mails.
    lauf: usize,
    mails: Vec<usize>,
    betreff: SharedString,
}

impl Render for Zug {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let s = Stil::von(cx);
        div()
            .max_w(px(260.))
            .px(px(ABSTAND_M))
            .py(px(8.))
            .rounded(px(ECKE_FIELD))
            .bg(s.solid)
            .text_color(s.on_solid)
            .schrift(SCHRIFT_SECONDARY)
            .truncate()
            .child(self.betreff.clone())
    }
}

/// Wie weit die Suche auf dem Server ist. Die geladenen Mails durchsucht die App immer sofort selbst.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Fernsuche {
    Keine,
    /// Ob schon ein Ordner mehr Treffer hatte, als ankamen, und wie viele sich nicht durchsuchen ließen.
    Laeuft(bool, usize),
    Fertig(bool, usize),
    Gescheitert,
}

const NUR_LESEN: &str = "Ohne Verbindung kannst du nur lesen.";

/// Wie es um die Verbindung steht. In der Demo gibt es keine.
#[derive(Clone, Debug, PartialEq)]
pub enum Stand {
    Demo,
    Verbindet,
    Da,
    /// Mit dem Grund, als Satz.
    Getrennt(String),
}

/// Jemand aus der offenen Mail, auf den man geklickt hat.
struct Angeklickt {
    wer: Wer,
    /// Kommt erst vom Server.
    auskunft: Option<Auskunft>,
    kopiert: bool,
}

/// Das offene Adressbuch. Es steht dort, wo sonst die Mail steht.
struct Adressbuch {
    suche: Entity<InputState>,
    /// Wonach gerade gesucht wird, sonst leer.
    text: String,
    /// Nichts, solange die Antwort noch fehlt.
    treffer: Option<Result<Vec<Person>, String>>,
    /// Ein eigener Kontakt wird angelegt oder geändert.
    form: Option<(Entity<KontaktForm>, Subscription)>,
    /// Das Formular ging eben zu. Ohne neuen Fokus wirkte keine Taste mehr.
    fokus: bool,
    _abo: Subscription,
    _warten: Task<()>,
}

/// So viele Treffer nennt der Server höchstens.
const TREFFER: usize = 50;

/// So viele Empfänger stehen da, bevor man die anderen aufklappt.
const EMPFAENGER: usize = 8;
/// Der Tag im Balken geht von 7 bis 19 Uhr.
const TAG_AB: u16 = 7 * 60;
const TAG_BIS: u16 = 19 * 60;

pub struct MailSeite {
    pub postfach: Postfach,
    suche: Entity<InputState>,
    fernsuche: Fernsuche,
    _suche_warten: Task<()>,
    pub liste: VirtualListScrollHandle,
    /// Die Mail, auf deren Text jemand wartet, und seit wann.
    wartet_auf: Option<(String, Instant)>,
    /// Wann die offene Mail angeklickt wurde, bis sie zu sehen ist.
    geoeffnet: Option<Instant>,
    /// Alles kommt über IMAP. Dann holt die App im Voraus, was zu sehen ist.
    pub nur_mails: bool,
    /// Holt die sichtbaren Mails, wenn die Liste kurz stillsteht. Davor, wo sie stand.
    voraus: (f32, usize, Option<Task<()>>),
    /// Höhe jeder Zeile, passend zu den Zeilen im Postfach.
    hoehen: Rc<Vec<Size<Pixels>>>,
    /// Was die Liste zuletzt zeigte und welche Mail in welcher Zeile stand.
    gezeigt: ((usize, String, Reihe), Vec<Option<usize>>),
    pub fokus: FocusHandle,
    baum_fokus: FocusHandle,
    baum_wahl: Ast,
    baum_rollen: ScrollHandle,
    schreib_rollen: ScrollHandle,
    /// Wo das Textfeld beim Schreiben zuletzt lag.
    text_platz: std::rc::Rc<std::cell::Cell<Bounds<Pixels>>>,
    ordner_an: bool,
    web_fokus: FocusHandle,
    original: Option<Original>,
    ansicht: Ansicht,
    /// Bilder aus dem Netz, nur für die offene Mail erlaubt.
    bilder: bool,
    /// Ohne WebView2 bleibt die einfache Ansicht, mit dem Grund darüber.
    web_fehler: Option<SharedString>,
    /// Das WebView2 hat schon einmal nicht geantwortet.
    web_neustart: bool,
    /// Wie oft Edge bei dieser Mail abgestürzt ist.
    web_weg: u8,
    /// Wie weit die Liste in anderer Reihenfolge ist.
    sicht: Geladen,
    schreiben: Option<Schreiben>,
    abwesend: Abwesend,
    /// Unterwegs zum Server, mit Nummer. Kommt eine zurück, geht sie wieder auf.
    unterwegs: Vec<(usize, Schreiben)>,
    /// Schon abgeschickt, aber noch hier. So lange lässt sich das Senden zurückholen.
    bedenkzeit: Vec<(usize, Schreiben, Task<()>)>,
    zurueck: Vec<Schreiben>,
    /// Zuletzt verworfen, solange „Rückgängig“ dafür dasteht.
    verworfen: Vec<Schreiben>,
    /// Verworfen wurde nach dem letzten Senden. Danach richtet sich, was Strg+Z zurückholt.
    zuletzt_verworfen: bool,
    /// Ein angefangener Kontakt, solange „Rückgängig“ dafür dasteht.
    kontakt_weg: Option<(Entity<KontaktForm>, Subscription)>,
    nummer: usize,
    /// Seit wann das Fenster nur noch wartet, bis alles auf dem Server ist.
    zumachen: Option<Instant>,
    /// Diese Mail geht auf, sobald sie in der Liste steht.
    pub soll_auf: Option<String>,
    gemerkt: std::cell::RefCell<Gemerkt>,
    /// Beim Schließen ging etwas schief. Das soll man auch aus einem anderen Bereich heraus sehen.
    pub herzeigen: bool,
    /// Betreff einer Mail, die nicht hinausging und jetzt bei den Entwürfen liegt.
    liegt: Option<String>,
    /// Anhänge, die gerade laden, und wo die schon geöffneten liegen.
    laden: HashSet<String>,
    offene_anhaenge: HashMap<String, PathBuf>,
    link: Option<String>,
    /// Welche der beiden Zeilen eines Favoriten man angeklickt hat.
    offen_als: Ast,
    /// Die Mail, deren Anhänge gerade alle zu sehen sind.
    anhaenge_auf: Option<String>,
    /// Was unter neue Mails und unter Antworten kommt.
    pub signaturen: Signaturen,
    pub bausteine: Vec<(String, String)>,
    pub kompakt: bool,
    pub anhang_pruefen: bool,
    /// Vor dem Löschen und Archivieren nachfragen.
    pub nachfragen: bool,
    /// Neue Mails und Antworten beginnen in ihrem eigenen Fenster.
    pub eigenes_schreiben: bool,
    /// Eben begonnen und noch hier. Beim nächsten Bild zieht sie um.
    gleich_heraus: bool,
    /// Nur im eigenen Fenster: die Seite, die sendet und sichert.
    haupt: Option<(WeakEntity<MailSeite>, AnyWindowHandle)>,
    /// Nur im Hauptfenster: woran gerade in eigenen Fenstern geschrieben wird.
    fenster: Vec<(AnyWindowHandle, Entity<MailSeite>)>,
    /// Über der Mail liegt das Menü eines Textfelds.
    pub verdeckt: bool,
    person: Option<Angeklickt>,
    alle_empfaenger: bool,
    adressbuch: Option<Adressbuch>,
    /// Die eigenen. Nichts, wenn der Server keine kennt.
    kontakte: Option<Vec<Kontakt>>,
    menue: Option<Menue<Tun>>,
    /// Was zuletzt passiert ist, steht unten. Dahinter, ob es sich zurücknehmen lässt.
    meldung: Option<(SharedString, bool)>,
    /// Zählt geöffnete Mails, damit der Lesebereich jedes Mal oben beginnt.
    lauf: usize,
    draht: Option<Draht>,
    neuer_ordner: Option<NeuerOrdner>,
    /// Was den Fokus hatte, gibt es nach dem Verbinden nicht mehr.
    fokus_zurueck: bool,
    /// Aus Outlook, mit der Nummer ihrer Farbe.
    pub kategorien: Vec<(String, i32)>,
    /// Was beim letzten Mal nicht mehr zum Server kam. Geht auf, sobald das Postfach da ist.
    wiedergefunden: Vec<Angefangen>,
    sicherung: Option<Sicherung>,
    /// Mails als Dateien. Das Formular dafür braucht ein Fenster, das gibt es erst beim Zeichnen.
    anzuhaengen: Vec<PathBuf>,
    entwurf_holt: Option<EntwurfHolt>,
    /// Diese Antwort geht auf, sobald die Mail da ist.
    antwort_wartet: Option<(String, Antwort)>,
    /// Wartet auf die Rückfrage, ob sie wirklich in ein anderes Postfach sollen.
    gezogen: Vec<usize>,
    /// Mail, Termin und Antwort, solange sie unterwegs ist.
    antwortet: Option<(String, String, Zusage)>,
    druck: Option<Druck>,
    /// Zuletzt gewählt, gilt auch für die nächste Mail.
    drucker: Option<String>,
    /// Wann nach dem Senden eine wartende Mail an ihre Stelle kam.
    nachgerueckt: Option<Instant>,
    /// Breite von Ordnerbaum und Liste, wenn jemand sie verschoben hat.
    pub spalten: [Option<u32>; 2],
    /// Geteilte Postfächer aus den Einstellungen, für das nächste Verbinden.
    pub postfaecher: Vec<String>,
    /// Diese brauchen einen eigenen Benutzer, den die App noch nicht kennt.
    pub zum_anmelden: Vec<String>,
    /// Je Ordner, wie viel schon da ist.
    geladen: HashMap<usize, Geladen>,
    pub stand: Stand,
    /// Ohne Verbindung: was unten steht und warum.
    pub ohne: Option<(String, String)>,
    lokal: Option<bool>,
    /// Wie eingestellt. Ohne Verbindung gilt es nicht.
    lesen: Lesen,
    /// Nach einer Trennung darf die App es selbst wieder versuchen. Nach einer falschen Anmeldung nicht.
    pub wieder: bool,
    verbindungen: usize,
    /// Seit wann dasteht, dass sich etwas nicht sichern ließ. Kurz danach geht das Fenster trotzdem zu.
    zu_trotzdem: Option<Instant>,
    _verworfen_weg: Task<()>,
    _kontakt_weg: Task<()>,
    _abos: Vec<Subscription>,
}

impl MitMenue<Tun> for MailSeite {
    fn menue(&mut self) -> &mut Option<Menue<Tun>> {
        &mut self.menue
    }
    fn menue_tun(&mut self, tun: Tun, window: &mut Window, cx: &mut Context<Self>) {
        self.tun(tun, window, cx);
    }
}

/// Die Liste geht jetzt danach, auch beim nächsten Start.
pub struct Sortiert(pub Sortierung);

impl EventEmitter<Sortiert> for MailSeite {}

/// Die Vorschau eines Kalenders ist zu.
pub struct ZumKalender;

impl EventEmitter<ZumKalender> for MailSeite {}

/// Texte, die man immer wieder braucht, auch beim nächsten Start.
pub struct Bausteine(pub Vec<(String, String)>);

impl EventEmitter<Bausteine> for MailSeite {}

/// Kompakt oder mit Vorschau, auch beim nächsten Start.
pub struct Dichte(pub bool);

impl EventEmitter<Dichte> for MailSeite {}

/// Mails einer Unterhaltung zusammen zeigen, oder jede für sich.
pub struct Unterhaltungen(pub bool);

impl EventEmitter<Unterhaltungen> for MailSeite {}

/// So viele Mails gehen höchstens auf einmal als Anhang weiter.
const ALS_ANHANG: usize = 20;

/// So breit sind Ordnerbaum und Liste jetzt.
pub struct Spalten(pub [Option<u32>; 2]);

impl EventEmitter<Spalten> for MailSeite {}

/// Jemand will Benutzer und Passwort für dieses Postfach eingeben.
pub struct Anmelden(pub String);

impl EventEmitter<Anmelden> for MailSeite {}

/// Die Kante rechts neben Ordnerbaum (0) oder Liste (1), an der gerade jemand zieht.
#[derive(Clone, Copy)]
struct Kante(usize);

impl Render for Kante {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

/// Der Name für einen Ordner wird gerade eingetippt.
struct NeuerOrdner {
    /// Der neue liegt darin. Beim Umbenennen ist es der Ordner selbst.
    unter: Ast,
    um: bool,
    name: Entity<InputState>,
    fehler: Option<SharedString>,
    laeuft: bool,
    _abo: Subscription,
}

impl EventEmitter<AntwortSetzen> for MailSeite {}

impl MailSeite {
    pub fn neu(postfach: Postfach, draht: Option<Draht>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let echt = draht.is_some();
        let suche = cx.new(|cx| {
            let mut s = InputState::new(window, cx).placeholder(t!("Alle Mails durchsuchen"));
            s.set_accessibility(InputAccessibility::new(Some(Role::SearchInput)).with_label(Some(t!("Mails suchen").into())));
            feld::mit_menue(&mut s, cx);
            s
        });
        // `tab_index` am Element gilt nicht, sobald es einen eigenen Griff hat.
        let web_fokus = cx.focus_handle().tab_stop(true);
        let abos = vec![
            cx.subscribe_in(&suche, window, |this, suche, ereignis, window, cx| match ereignis {
                InputEvent::Change => this.gesucht_wird(suche.read(cx).value().to_string(), window, cx),
                InputEvent::PressEnter { .. } => this.fokus.focus(window, cx),
                _ => {}
            }),
            cx.on_focus(&web_fokus, window, |this, window, _| {
                let vorwaerts = !window.modifiers().shift;
                if let Some(o) = &this.original {
                    o.browser.fokus(vorwaerts);
                }
            }),
        ];
        let mut this = Self {
            postfach,
            suche,
            fernsuche: Fernsuche::Keine,
            _suche_warten: Task::ready(()),
            liste: VirtualListScrollHandle::new(),
            wartet_auf: None,
            geoeffnet: None,
            nur_mails: false,
            voraus: (1., 0, None),
            hoehen: Rc::default(),
            gezeigt: Default::default(),
            fokus: cx.focus_handle().tab_stop(true),
            baum_fokus: cx.focus_handle().tab_stop(true),
            baum_wahl: Ast::Ordner(0),
            baum_rollen: ScrollHandle::new(),
            schreib_rollen: ScrollHandle::new(),
            text_platz: Default::default(),
            ordner_an: true,
            web_fokus,
            original: None,
            ansicht: Ansicht::Original,
            bilder: false,
            web_fehler: None,
            web_neustart: false,
            web_weg: 0,
            sicht: Geladen::default(),
            schreiben: None,
            abwesend: Abwesend::default(),
            unterwegs: vec![],
            bedenkzeit: vec![],
            zurueck: vec![],
            verworfen: vec![],
            zuletzt_verworfen: false,
            kontakt_weg: None,
            nummer: 0,
            zumachen: None,
            soll_auf: None,
            gemerkt: Default::default(),
            herzeigen: false,
            liegt: None,
            wieder: false,
            verbindungen: 0,
            zu_trotzdem: None,
            _verworfen_weg: Task::ready(()),
            _kontakt_weg: Task::ready(()),
            laden: HashSet::new(),
            offene_anhaenge: HashMap::new(),
            link: None,
            offen_als: Ast::Ordner(0),
            anhaenge_auf: None,
            signaturen: Signaturen::default(),
            bausteine: vec![],
            kompakt: false,
            anhang_pruefen: true,
            nachfragen: true,
            eigenes_schreiben: false,
            gleich_heraus: false,
            haupt: None,
            fenster: vec![],
            verdeckt: false,
            person: None,
            alle_empfaenger: false,
            adressbuch: None,
            kontakte: None,
            menue: None,
            meldung: None,
            lauf: 0,
            stand: if echt { Stand::Verbindet } else { Stand::Demo },
            ohne: None,
            lokal: None,
            lesen: Lesen::Sofort,
            draht,
            neuer_ordner: None,
            fokus_zurueck: false,
            kategorien: vec![],
            wiedergefunden: vec![],
            sicherung: None,
            anzuhaengen: vec![],
            entwurf_holt: None,
            antwort_wartet: None,
            gezogen: vec![],
            antwortet: None,
            druck: None,
            drucker: None,
            nachgerueckt: None,
            spalten: [None; 2],
            postfaecher: vec![],
            zum_anmelden: vec![],
            geladen: HashMap::new(),
            _abos: abos,
        };
        this.geaendert(cx);
        this
    }

    // Vom Server

    fn holen(&self, a: Auftrag) {
        if let Some(d) = &self.draht {
            d.holen(a);
        }
    }

    pub fn verbinden(&mut self, cx: &mut Context<Self>) {
        self.stand = Stand::Verbindet;
        self.holen(Auftrag::Verbinden(self.postfaecher.clone()));
        cx.notify();
    }

    /// Noch einmal, ohne dass jemand darauf wartet. Klappt es nicht, bleibt alles, wie es dasteht.
    pub fn verbinden_leise(&mut self) {
        if self.wieder && (self.ohne.is_some() || matches!(self.stand, Stand::Getrennt(_))) {
            self.holen(Auftrag::Verbinden(self.postfaecher.clone()));
        }
    }

    pub fn lokal_setzen(&mut self, an: bool) {
        if self.lokal != Some(an) {
            self.lokal = Some(an);
            self.holen(Auftrag::Lokal(an));
        }
    }

    /// Alles, was jetzt dasteht, kommt von diesem PC.
    pub fn ohne_netz(&mut self, zeit: Option<Zeit>, grund: String, cx: &mut Context<Self>) {
        let heute = zeit::heute(zeit::windows_zone);
        let wann = zeit.map(|z| {
            let uhr = uhr(z.minute);
            if z.tag == heute { tf!(", Stand {uhr} Uhr"; uhr) } else { tf!(", Stand {}, {uhr} Uhr", z.tag.lang(); uhr) }
        });
        self.ohne = Some((tf!("Ohne Verbindung{}", wann.unwrap_or_default()), grund));
        (self.stand, self.wieder) = (Stand::Da, true);
        self.lesen_anwenden();
        cx.notify();
    }

    /// Beim Start: Was auf dem PC liegt, steht schon da. Gleich kommt der Server dazu.
    pub fn erst_von_hier(&mut self, zeit: Option<Zeit>, cx: &mut Context<Self>) {
        self.ohne_netz(zeit, String::new(), cx);
        self.ohne = Some((t!("Ich hole gerade das Neueste").into(), String::new()));
    }

    pub fn getrennt(&mut self, f: &Fehler, cx: &mut Context<Self>) {
        self.wieder = !matches!(f, Fehler::Anmeldung);
        self.stand = Stand::Getrennt(f.text());
        self.ohne = None;
        cx.notify();
    }

    pub fn lesen_wie(&mut self, lesen: Lesen, weiter: bool) {
        (self.lesen, self.postfach.weiter) = (lesen, weiter);
        self.lesen_anwenden();
    }

    /// Ohne Verbindung merkt sich der Server nichts, dann bleibt auch hier alles ungelesen.
    fn lesen_anwenden(&mut self) {
        self.postfach.lesen = if self.ohne.is_some() { Lesen::Selbst } else { self.lesen };
    }

    pub fn verbunden(&mut self, postfach: Postfach, cx: &mut Context<Self>) {
        // Angefangenes bleibt offen und muss auch danach an derselben Mail und am selben Postfach hängen.
        let angefangen = self.schreiben.iter_mut().chain(self.unterwegs.iter_mut().map(|(_, s)| s)).chain(&mut self.zurueck);
        let angefangen = angefangen.chain(self.bedenkzeit.iter_mut().map(|(_, s, _)| s)).chain(&mut self.verworfen);
        for s in angefangen {
            s.umhaengen(&self.postfach, &postfach.konten);
        }
        for (_, f) in &self.fenster {
            f.update(cx, |f, cx| {
                if let Some(s) = &mut f.schreiben {
                    s.umhaengen(&f.postfach, &postfach.konten);
                }
                f.postfach.konten = postfach.konten.clone();
                cx.notify();
            });
        }
        // Aufgeklappt bleibt aufgeklappt. Die Nummern können andere sein, darum zählt der Weg dorthin.
        let offen = wege(&self.postfach).into_iter().filter(|(i, _)| self.postfach.ordner(*i).is_some_and(|o| !o.zu));
        let offen: HashSet<_> = offen.map(|(_, w)| w).collect();
        let hier = wege(&self.postfach).into_iter().find(|(i, _)| *i == self.postfach.offener()).map(|(_, w)| w);
        // Auch die offene Mail geht wieder auf, sobald die Liste da ist.
        if self.schreiben.is_none() && self.soll_auf.is_none() {
            self.soll_auf = self.postfach.offene().map(|m| m.id.clone());
        }
        let mut postfach = postfach;
        for (i, weg) in wege(&postfach) {
            if Some(&weg) == hier.as_ref() && !self.postfach.konten.is_empty() {
                postfach.ordner_oeffnen(i);
            }
            if offen.contains(&weg) {
                postfach.klappen(Ast::Ordner(i), false);
            }
        }
        // Menü und Namensfeld nennen Ordner und Mails noch nach den alten Nummern.
        self.fokus_zurueck |= self.menue.take().is_some() | self.neuer_ordner.take().is_some();
        self.baum_wahl = Ast::Ordner(postfach.offener());
        self.offen_als = Ast::Favorit(postfach.offener());
        let (nach, filter) = self.postfach.wie();
        postfach.unterhaltungen_zeigen(self.postfach.unterhaltungen());
        (self.postfach, self.postfach.lesen, self.postfach.weiter) = (postfach, self.postfach.lesen, self.postfach.weiter);
        self.postfach.sortieren(nach);
        self.postfach.filtern(filter);
        self.geladen.clear();
        self.sicht = Geladen::default();
        self.stand = Stand::Da;
        self.ohne = None;
        self.lesen_anwenden();
        self.verbindungen += 1;
        self.fernsuche = Fernsuche::Keine;
        self._suche_warten = Task::ready(());
        // Steht noch ein Wort im Suchfeld, zeigt die Liste auch weiter nur, was dazu passt.
        let wort = self.suche.read(cx).value().trim().to_string();
        if !wort.is_empty() {
            self.postfach.suche(&wort);
            if wort.chars().count() > 1 && self.postfach.sucht() {
                self.fernsuche = Fernsuche::Laeuft(false, 0);
                self.holen(Auftrag::Suche(wort, 0));
            }
        }
        self.mehr(cx);
        self.geaendert(cx);
    }

    /// Holt das nächste Stück des offenen Ordners, wenn noch etwas fehlt.
    fn mehr(&mut self, cx: &mut Context<Self>) {
        let o = self.postfach.offener();
        let wie = self.postfach.wie();
        if wie != Reihe::default() {
            if self.stand == Stand::Da && !self.sicht.laeuft && !self.sicht.alles && !self.sicht.fehler {
                self.sicht.laeuft = true;
                self.holen(Auftrag::Sortiert(wie, o, self.postfach.sicht_geladen()));
                cx.notify();
            }
            return;
        }
        if self.stand != Stand::Da {
            return;
        }
        let Some(ab) = self.geladen.entry(o).or_default().weiter(&self.postfach, o) else { return };
        self.holen(Auftrag::Mails(o, ab));
        cx.notify();
    }

    /// Ein Stück der Liste in anderer Reihenfolge oder mit Filter.
    pub fn sortiert_da(&mut self, wie: Reihe, ordner: usize, erg: Result<(Vec<Mail>, bool), Fehler>, cx: &mut Context<Self>) {
        // Die Antwort auf etwas, das inzwischen niemand mehr sehen will.
        if wie != self.postfach.wie() || ordner != self.postfach.offener() {
            return;
        }
        self.sicht.laeuft = false;
        match erg {
            Ok((neue, ende)) => {
                // Kam nichts Neues, käme beim nächsten Mal dasselbe.
                self.sicht.alles = !self.postfach.sortiert_da(wie, ordner, neue, ende) || ende;
            }
            Err(f) => {
                self.sicht.fehler = true;
                self.melden(f.text(), false, cx);
            }
        }
        self.geaendert(cx);
    }

    /// Schaut nach, was sich auf dem Server getan hat.
    pub fn nachsehen(&mut self, cx: &mut Context<Self>) {
        let o = self.postfach.offener();
        let g = self.geladen.entry(o).or_default();
        if self.stand == Stand::Da && (g.fehler || self.sicht.fehler) {
            (g.fehler, self.sicht.fehler) = (false, false);
            self.mehr(cx);
        } else if self.stand == Stand::Da && (g.bis > 0 || g.alles || self.postfach.wie() != Reihe::default()) {
            for ab in g.nachsehen() {
                self.holen(Auftrag::Mails(o, ab));
            }
        }
        self.holen(Auftrag::Ordner);
    }

    pub fn mails_da(&mut self, ordner: usize, ab: usize, erg: Result<(Vec<Mail>, bool), Fehler>, cx: &mut Context<Self>) {
        let g = self.geladen.entry(ordner).or_default();
        match erg {
            Ok((neue, ende)) => {
                self.sicht.fehler = false;
                crate::mess::notiz("mails", neue.len());
                if !g.da(&mut self.postfach, ordner, ab, neue, ende) {
                    return if ordner == self.postfach.offener() { self.mehr(cx) } else { cx.notify() };
                }
                self.alte_holen();
                self.geaendert(cx);
            }
            Err(f) => {
                g.gescheitert(ab);
                self.melden(f.text(), false, cx);
            }
        }
    }

    /// Fragt den Server, sobald jemand kurz mit Tippen aufhört.
    fn fern_suchen(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        let text = text.trim().to_string();
        self._suche_warten = Task::ready(());
        self.fernsuche = Fernsuche::Keine;
        // Ein einzelner Buchstabe passt auf fast alle.
        if self.stand != Stand::Da || text.chars().count() < 2 || !self.postfach.sucht() {
            return;
        }
        self.fernsuche = Fernsuche::Laeuft(false, 0);
        self._suche_warten = cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(350)).await;
            let _ = this.update_in(cx, |this, _, _| this.holen(Auftrag::Suche(text, 0)));
        });
    }

    pub fn gefunden(
        &mut self,
        text: &str,
        erg: Result<Vec<Mail>, Fehler>,
        fertig: bool,
        dazu: (bool, usize),
        cx: &mut Context<Self>,
    ) {
        // Eine Antwort auf etwas, das inzwischen anders im Feld steht.
        let Fernsuche::Laeuft(mehr, fehlen) = self.fernsuche else { return };
        let (mehr, fehlen) = (mehr || dazu.0, fehlen + dazu.1);
        if self.suche.read(cx).value().trim() != text {
            return;
        }
        crate::mess::notiz("gefunden", erg.as_ref().map_or(0, Vec::len));
        match erg {
            Ok(mails) => {
                self.postfach.gefunden(text, mails);
                self.fernsuche = if fertig { Fernsuche::Fertig(mehr, fehlen) } else { Fernsuche::Laeuft(mehr, fehlen) };
            }
            Err(f) => {
                self.fernsuche = Fernsuche::Gescheitert;
                self.melden(f.text(), false, cx);
            }
        }
        self.geaendert(cx);
    }

    /// Steht die Liste kurz still, kommen die Texte der Mails, die gerade zu sehen sind.
    fn sichtbare_voraus(&mut self, cx: &mut Context<Self>) {
        let jetzt = (self.liste.offset().y.as_f32(), self.postfach.zeilen().len());
        if !self.nur_mails || (self.voraus.0, self.voraus.1) == jetzt {
            return;
        }
        let warten = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(150)).await;
            let _ = this.update(cx, |this, _| {
                let von = -this.liste.offset().y.as_f32();
                let bis = von + this.liste.base_handle().bounds().size.height.as_f32() + 3. * ZEILE;
                let hoch = this.zeile_hoch();
                let mut y = 0.;
                for z in this.postfach.zeilen() {
                    let oben = y;
                    y += if matches!(z, Zeile::Mail(_)) { hoch } else { GRUPPE };
                    if y > von
                        && oben < bis
                        && let Some(m) = z.mail().and_then(|i| this.postfach.mail(i))
                        && matches!(m.inhalt, Inhalt::Fehlt)
                    {
                        this.holen(Auftrag::Vorrat(m.id.clone()));
                    }
                }
            });
        });
        self.voraus = (jetzt.0, jetzt.1, Some(warten));
    }

    /// Schon geholt, bevor jemand darauf klickt. Klickte inzwischen jemand, steht sie sofort da.
    pub fn voraus_da(&mut self, id: &str, b: Brief, cx: &mut Context<Self>) {
        if self.postfach.mail_mit(id).is_some_and(|m| matches!(m.inhalt, Inhalt::Fehlt)) {
            if self.postfach.ist_offen(id) {
                return self.mail_da(id, Ok(b), cx);
            }
            self.postfach.fuellen(id, |m| anzeige::fuellen(m, b));
        }
    }

    pub fn mail_da(&mut self, id: &str, erg: Result<Brief, Fehler>, cx: &mut Context<Self>) {
        crate::mess::notiz("mail", usize::from(erg.is_ok()));
        if let Some((_, seit)) = self.wartet_auf.take_if(|(g, _)| g == id) {
            protokoll::anzahl("Mails", "Text da, Millisekunden", seit.elapsed().as_millis() as usize);
        }
        // Kam sie inzwischen über die zweite Leitung, ist das dieselbe noch einmal.
        let schon = self.postfach.mail_mit(id).is_some_and(|m| matches!(m.inhalt, Inhalt::Html(_) | Inhalt::Text(_)));
        if !schon {
            self.postfach.fuellen(id, |m| match erg {
                Ok(b) => anzeige::fuellen(m, b),
                Err(f) => m.inhalt = Inhalt::Fehler(f.text()),
            });
            if self.postfach.ist_offen(id) {
                self.lauf += 1;
            }
        }
        self.alte_holen();
        if self.entwurf_holt.as_ref().is_some_and(|e| e.mail == id && !e.da) {
            match self.postfach.offene().filter(|m| m.id == id && !matches!(m.inhalt, Inhalt::Fehlt | Inhalt::Fehler(_))) {
                Some(m) => {
                    let anhaenge = m.anhaenge.clone();
                    let dateien = anhaenge.iter().map(|a| (a.id.clone(), None)).collect();
                    self.entwurf_holt = Some(EntwurfHolt { mail: id.into(), da: true, dateien });
                    for a in anhaenge {
                        self.anhang_holen(a, None, false, cx);
                    }
                }
                None => {
                    self.entwurf_holt = None;
                    self.melden(t!("Der Entwurf ließ sich nicht holen. Vielleicht ist er schon verschickt."), false, cx);
                }
            }
        }
        cx.notify();
    }

    /// Nach neuem Verbinden fehlt der Mail unter der Antwort ihr Text. Oder er musste im Speicher anderen weichen.
    fn alte_holen(&mut self) {
        let Some(s) = &self.schreiben else { return };
        let m = s.auf.and_then(|i| self.postfach.mail(i)).or_else(|| self.postfach.mail_mit(s.auf_id.as_deref()?));
        let m = m.filter(|m| matches!(m.inhalt, Inhalt::Fehlt));
        if let Some(id) = m.map(|m| m.id.clone()) {
            self.holen(Auftrag::Mail(id));
        }
    }

    fn inhalt_holen(&mut self) {
        self.geoeffnet = Some(Instant::now());
        if let Some(m) = self.postfach.offene().filter(|m| matches!(m.inhalt, Inhalt::Fehlt | Inhalt::Fehler(_))) {
            let id = m.id.clone();
            self.postfach.fuellen(&id, |m| m.inhalt = Inhalt::Fehlt);
            self.wartet_auf = Some((id.clone(), Instant::now()));
            self.holen(Auftrag::Mail(id));
        }
        // Wer eine liest, liest meist die nächste. Die ist dann schon da.
        for m in self.postfach.nachbarn() {
            self.holen(Auftrag::Vorrat(m.id.clone()));
        }
    }

    /// In der Suche steht in der dritten Zeile der Ordner, die bleibt auch kompakt.
    fn ist_kompakt(&self) -> bool {
        self.kompakt && !self.postfach.sucht()
    }

    fn zeile_hoch(&self) -> f32 {
        if self.ist_kompakt() { ZEILE_KOMPAKT } else { ZEILE }
    }

    /// Nach jeder Änderung am Postfach: Die Liste kennt die Höhen im Voraus.
    pub fn geaendert(&mut self, cx: &mut Context<Self>) {
        for s in self.postfach.schritte() {
            self.holen(Auftrag::Schritt(s));
        }
        let zeile = self.zeile_hoch();
        let hoch = |z: &Zeile| size(px(0.), px(if matches!(z, Zeile::Mail(_)) { zeile } else { GRUPPE }));
        let neu: Vec<_> = self.postfach.zeilen().iter().map(hoch).collect();
        let mails: Vec<_> = self.postfach.zeilen().iter().map(|z| if let Zeile::Mail(i) = z { Some(*i) } else { None }).collect();
        // Wer weiter unten liest, soll dort bleiben, wenn oben eine Mail dazukommt. Ganz oben rückt die neue ins Bild.
        let ort = self.liste.offset();
        let hoehen = |l: &[Size<Pixels>]| l.iter().map(|h| h.height.as_f32()).collect::<Vec<_>>();
        if self.gezeigt.0 == self.postfach.blick()
            && let Some(oben) = nachruecken((&self.gezeigt.1, &hoehen(&self.hoehen)), (&mails, &hoehen(&neu)), -ort.y.as_f32())
        {
            self.liste.set_offset(point(ort.x, gpui_kit::px(-oben)));
        }
        self.gezeigt = (self.postfach.blick(), mails);
        self.hoehen = Rc::new(neu);
        // Eine leere Liste zeichnet niemand, also fragt auch niemand nach dem nächsten Stück.
        if self.postfach.zeilen().is_empty() && self.draht.is_some() && self.haupt.is_none() && !self.postfach.sucht() {
            self.mehr(cx);
        }
        cx.notify();
    }

    /// Der Server hat eine Änderung angenommen oder nicht.
    pub fn schritt_da(&mut self, s: &Schritt, erg: Result<Option<String>, Fehler>, cx: &mut Context<Self>) {
        crate::mess::notiz("schritt", usize::from(erg.is_ok()));
        let neu = erg.as_ref().ok().and_then(Clone::clone);
        let abgelehnt = matches!(erg, Err(Fehler::Abgelehnt(..) | Fehler::Fehlt(_)));
        if let Err(f) = &erg {
            self.melden(tf!("Das ging nicht, es ist wieder wie vorher. {}", f.text()), false, cx);
        }
        if let Some(o) = self.postfach.bestaetigt(s, erg.map_err(|_| ())) {
            if self.geladen.contains_key(&o) {
                self.holen(Auftrag::Mails(o, 0));
            }
            self.holen(Auftrag::Ordner);
        }
        // Vielleicht gibt es die Mail dort nicht mehr. Das Stück um sie herum zeigt es.
        if let Some(m) = self.postfach.mail_mit(&s.id).filter(|m| abgelehnt && self.geladen.contains_key(&m.ordner)) {
            let ab = self.postfach.bis_hier(m.ordner, mailzeit(m)).saturating_sub(SEITE / 2);
            self.holen(Auftrag::Mails(m.ordner, ab));
        }
        // Nach dem Verschieben heißen auch die Anhänge anders, also kommen sie beim Öffnen neu.
        if let Some(id) = neu {
            self.postfach.fuellen(&id, |m| {
                if !m.anhaenge.is_empty() {
                    m.inhalt = Inhalt::Fehlt;
                }
            });
            self.inhalt_holen();
        }
        self.geaendert(cx);
    }

    // Anhänge

    fn anhang(&self, i: usize) -> Option<&Anhang> {
        self.postfach.offene()?.anhaenge.get(i)
    }

    fn anhang_oeffnen(&mut self, i: usize, cx: &mut Context<Self>) {
        if let Some(a) = self.anhang(i).cloned() {
            self.anhang_zeigen(a, cx);
        }
    }

    pub fn anhang_zeigen(&mut self, a: Anhang, cx: &mut Context<Self>) {
        if self.draht.is_none() {
            return self.melden(t!("In der Demo gibt es keine echten Dateien."), false, cx);
        }
        if ausfuehrbar(&a.name) {
            return self.melden(
                t!("Diese Art Datei kann deinem PC schaden. Speichere sie, wenn du dem Absender vertraust."),
                false,
                cx,
            );
        }
        match self.offene_anhaenge.get(&a.id).filter(|p| p.exists()) {
            Some(p) => self.zeigen(p.clone(), cx),
            None => self.anhang_holen(a, None, true, cx),
        }
    }

    fn anhang_holen(&mut self, a: Anhang, ziel: Option<PathBuf>, oeffnen: bool, cx: &mut Context<Self>) {
        self.laden.insert(a.id.clone());
        self.holen(Auftrag::Anhang(Box::new(Holen { id: a.id, name: a.name, ziel, oeffnen })));
        cx.notify();
    }

    /// Fragt erst, wohin. Bei mehreren nur nach dem Ordner.
    fn anhaenge_speichern(&mut self, welche: Vec<Anhang>, cx: &mut Context<Self>) {
        if self.draht.is_none() {
            return self.melden(t!("In der Demo gibt es keine echten Dateien."), false, cx);
        }
        let ordner = std::env::var_os("USERPROFILE").map_or(PathBuf::from("."), |p| PathBuf::from(p).join(t!("Downloads")));
        if let [a] = &welche[..] {
            let (a, frage) = (a.clone(), draussen::speicherort(&ordner, &sauberer_name(&a.name), cx));
            cx.spawn(async move |this, cx| {
                if let Some(p) = frage.await {
                    let _ = this.update(cx, |this, cx| this.anhang_holen(a, Some(p), false, cx));
                }
            })
            .detach();
            return;
        }
        let frage = draussen::waehlen(PathPromptOptions { files: false, directories: true, multiple: false, prompt: None }, cx);
        cx.spawn(async move |this, cx| {
            let Some(ordner) = frage.await else { return };
            let Some(ordner) = ordner.into_iter().next() else { return };
            let _ = this.update(cx, |this, cx| {
                let mut schon = HashSet::new();
                for a in welche {
                    // Nichts überschreiben, auch wenn zwei Anhänge gleich heißen.
                    let name = sauberer_name(&a.name);
                    let (stamm, ende) =
                        name.rsplit_once('.').map_or((name.as_str(), String::new()), |(s, e)| (s, format!(".{e}")));
                    let frei = (1..1000)
                        .map(|n| ordner.join(if n == 1 { name.clone() } else { format!("{stamm} ({n}){ende}") }))
                        // Windows unterscheidet Groß und Klein nicht.
                        .find(|p| !p.exists() && !schon.contains(&p.to_string_lossy().to_lowercase()));
                    if let Some(p) = frei {
                        schon.insert(p.to_string_lossy().to_lowercase());
                        this.anhang_holen(a, Some(p), false, cx);
                    }
                }
            });
        })
        .detach();
    }

    pub fn anhang_da(&mut self, h: Holen, erg: Result<PathBuf, String>, cx: &mut Context<Self>) {
        crate::mess::notiz("anhang", usize::from(erg.is_ok()));
        self.laden.remove(&h.id);
        if h.ziel.is_none() && !h.oeffnen {
            let stelle = self.entwurf_holt.as_mut().and_then(|e| e.dateien.iter_mut().find(|(id, _)| *id == h.id));
            match (stelle, erg) {
                // Inzwischen ist eine andere Mail offen, dann braucht ihn niemand mehr.
                (None, _) => {}
                (Some(stelle), Ok(p)) => stelle.1 = Some(p),
                (Some(_), Err(f)) => {
                    self.entwurf_holt = None;
                    self.melden(tf!("Der Entwurf bleibt, wie er ist. „{}“ kam nicht an. {f}", h.name; f), false, cx);
                }
            }
            return cx.notify();
        }
        match erg {
            Ok(p) if h.ziel.is_some() => self.melden(tf!("Gespeichert: {}", p.display()), false, cx),
            Ok(p) => {
                self.offene_anhaenge.insert(h.id, p.clone());
                self.zeigen(p, cx);
            }
            Err(f) => self.melden(tf!("„{}“ kam nicht an. {f}", h.name; f), false, cx),
        }
    }

    fn zeigen(&mut self, p: PathBuf, cx: &mut Context<Self>) {
        self.melden(tf!("„{}“ wird geöffnet.", dateiname(&p)), false, cx);
        // Windows sucht das Programm manchmal eine Weile, das Fenster soll nicht so lange stehen.
        let auf = cx.background_executor().spawn(async move { datei::oeffnen(&p).err().map(|e| e.to_string()) });
        cx.spawn(async move |this, cx| {
            if let Some(f) = auf.await {
                let _ = this.update(cx, |this, cx| this.melden(f, false, cx));
            }
        })
        .detach();
    }

    /// Ob von hier gerade eine Antwort auf diesen Termin unterwegs ist.
    pub fn antwortet_auf(&self, termin: &str) -> bool {
        self.antwortet.as_ref().is_some_and(|(_, t, _)| t == termin)
    }

    fn zusagen(&mut self, zusage: Zusage, cx: &mut Context<Self>) {
        let Some(m) = self.postfach.offene().filter(|_| self.antwortet.is_none()) else { return };
        let Some(e) = m.einladung.as_ref().filter(|e| !e.selbst && !e.abgesagt) else { return };
        self.antwortet = Some((m.id.clone(), e.termin.clone(), zusage));
        if self.draht.is_none() {
            return self.einladung_beantwortet(zusage, Ok(()), cx);
        }
        // Kam eine ganze Serie, zeigt die Kennung auf die Serie. Dann gilt die Antwort für alle.
        let (id, text) = (e.termin.clone(), String::new());
        self.holen(Auftrag::Termin(Frage::Tun(termin::Tun::Antworten {
            id,
            umfang: Umfang::Dieser,
            zusage,
            text,
            vorschlag: None,
        })));
        cx.notify();
    }

    pub fn einladung_beantwortet(&mut self, zusage: Zusage, erg: Result<(), Fehler>, cx: &mut Context<Self>) {
        let Some((mail, ..)) = self.antwortet.take() else { return };
        match erg {
            Ok(()) => {
                let demo = self.draht.is_none();
                let stelle = self.postfach.offene().map(|m| m.id.clone()).filter(|_| demo);
                self.postfach.fuellen(&stelle.unwrap_or(mail), |m| {
                    if let Some(e) = &mut m.einladung {
                        e.meine = zusage;
                    }
                });
                let demo = if demo { t!(" Die Demo verschickt nichts wirklich.") } else { "" };
                self.melden(tf!("Antwort gesendet: {}.{demo}", zusage_text(zusage); demo), false, cx);
            }
            Err(f) => self.melden(tf!("Die Antwort ging nicht hinaus. {}", f.text()), false, cx),
        }
    }

    /// Eine eigene Seite, weil die offene Mail dunkel sein kann und nicht sagt, von wem sie ist.
    fn drucken(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.druck.is_some() {
            return self.druck_ab(cx);
        }
        let Some(m) = self.postfach.offene().filter(|_| self.schreiben.is_none() && self.adressbuch.is_none()) else { return };
        let m_betreff = m.betreff.clone();
        let inhalt = match &m.inhalt {
            Inhalt::Fehlt | Inhalt::Fehler(_) => return self.melden(t!("Die Mail ist noch nicht da."), false, cx),
            Inhalt::Text(t) => html::aus_text(t),
            Inhalt::Html(h) if self.ist_junk() => html::vereinfachen(h),
            Inhalt::Html(h) => h.clone(),
        };
        let leute = |l: &[Wer]| l.iter().map(Wer::text).collect::<Vec<_>>().join("; ");
        let von = if m.adresse.is_empty() { m.von.clone() } else { format!("{} <{}>", m.von, m.adresse) };
        let anhaenge = m.anhaenge.iter().map(|a| a.name.as_str()).collect::<Vec<_>>().join("; ");
        let zeilen = [
            (t!("Von"), von),
            (t!("Gesendet"), format!("{}, {}", m.tag, m.uhr)),
            (t!("An"), leute(&m.an)),
            (t!("Cc"), leute(&m.cc)),
            (t!("Anhänge"), anhaenge),
        ];
        let seite = Seite {
            html: html::druckseite(&m.betreff, &zeilen, &inhalt, self.bilder),
            grund: Farbe::hex(0xFFFFFF),
            eigenes_dunkel: false,
            bilder: self.bilder,
            breite: None,
        };
        self.druck_auf(m_betreff, seite, false, window, cx);
    }

    /// Termine aus dem Kalender in derselben Vorschau.
    pub fn kalender_drucken(&mut self, titel: &str, html: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.druck_weg(cx);
        let seite = Seite {
            html: html::druckseite(titel, &[], html, false),
            grund: Farbe::hex(0xFFFFFF),
            eigenes_dunkel: false,
            bilder: false,
            breite: None,
        };
        self.druck_auf(titel.into(), seite, true, window, cx);
    }

    fn druck_auf(&mut self, betreff: String, seite: Seite, kalender: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(hwnd) = system::fenster(window) else { return };
        let (sender, mut empfang) = mpsc::unbounded();
        let hoeren = cx.spawn_in(window, async move |this, cx| {
            // Die Liste kommt von Windows und darf das Fenster nicht aufhalten.
            let (drucker, standard) = cx.background_spawn(async { druck::drucker() }).await;
            let _ = this.update(cx, |this, cx| {
                if let Some(d) = &mut this.druck {
                    (d.drucker, d.standard) = (drucker, standard);
                    cx.notify();
                }
            });
            while let Some(meldung) = empfang.next().await {
                let _ = this.update_in(cx, |this, window, cx| this.druck_gemeldet(meldung, window, cx));
            }
        });
        self.menue_zu(window, cx);
        let welche = eingabe(t!("Seiten"), "", t!("Alle, oder 1-3, 5"), window, cx);
        cx.observe(&welche, |_, _, cx| cx.notify()).detach();
        self.druck = Some(Druck {
            kalender,
            browser: Browser::neu(hwnd, seite, sender.clone()),
            melden: sender,
            _hoeren: hoeren,
            betreff,
            drucker: vec![],
            standard: None,
            wahl: self.drucker.clone(),
            kopien: 1,
            welche,
            quer: false,
            macht: None,
            druckt: false,
            gesagt: None,
            bereit: false,
            hinweis: None,
            heft: None,
            seite: 0,
            bild: None,
            holt: None,
            rollen: ScrollHandle::new(),
        });
        self.fokus.focus(window, cx);
        cx.notify();
    }

    fn druck_gemeldet(&mut self, meldung: Meldung, window: &mut Window, cx: &mut Context<Self>) {
        let Some(d) = &mut self.druck else { return };
        match meldung {
            Meldung::Fertig => {
                d.bereit = true;
                self.druck_pdf(cx);
            }
            Meldung::Pdf(pdf) => {
                // Inzwischen steht das Blatt andersherum.
                if d.macht.take() != Some(d.quer) {
                    return self.druck_pdf(cx);
                }
                let lesen = cx.background_spawn(async move { Heft::neu(&pdf) });
                d.holt = Some(cx.spawn(async move |this, cx| {
                    let heft = lesen.await;
                    let _ = this.update(cx, |this, cx| {
                        let Some(d) = &mut this.druck else { return };
                        d.holt = None;
                        match heft {
                            Ok(h) => d.heft = Some(Arc::new(h)),
                            Err(_) => d.hinweis = Some(t!(OHNE_VORSCHAU)),
                        }
                        cx.notify();
                    });
                }));
            }
            Meldung::Gedruckt(gut) => {
                d.druckt = false;
                let an = d.gewaehlter().map_or(t!("den Drucker").to_string(), String::from);
                if !gut {
                    d.gesagt = Some((tf!("{an} nimmt gerade nichts an. Ist er eingeschaltet und verbunden?"; an).into(), true));
                } else if d.kalender {
                    // Im Kalender stünde der Satz nirgends, darum bleibt die Vorschau offen.
                    d.gesagt = Some((tf!("An {an} geschickt."; an).into(), false));
                } else {
                    self.druck_zu(window, cx);
                    self.melden(tf!("An {an} geschickt."; an), false, cx);
                }
            }
            Meldung::Fehler(_) | Meldung::Weg => {
                // Fehlt der Drucker, sagt Edge das und beendet sich manchmal danach. Der genaue Satz ist der bessere.
                let genau = d.gesagt.take().filter(|(_, schief)| *schief).map(|(t, _)| t);
                self.druck_weg(cx);
                self.melden(genau.unwrap_or(t!("Drucken geht auf diesem PC gerade nicht.").into()), false, cx);
            }
            _ => return,
        }
        cx.notify();
    }

    /// Edge macht immer nur ein PDF auf einmal. Was dabei anders wurde, kommt danach.
    fn druck_pdf(&mut self, cx: &mut Context<Self>) {
        let Some(d) = self.druck.as_mut().filter(|d| d.bereit && d.macht.is_none()) else { return };
        if d.browser.als_pdf(d.quer, d.melden.clone()).is_ok() {
            d.macht = Some(d.quer);
        } else {
            d.hinweis = Some(t!(OHNE_VORSCHAU));
        }
        cx.notify();
    }

    fn druck_drehen(&mut self, quer: bool, cx: &mut Context<Self>) {
        let Some(d) = self.druck.as_mut().filter(|d| d.quer != quer) else { return };
        (d.quer, d.heft, d.holt, d.hinweis, d.gesagt, d.seite) = (quer, None, None, None, None, 0);
        d.rollen.set_offset(Default::default());
        if let Some((.., bild)) = d.bild.take() {
            cx.drop_image(bild, None);
        }
        self.druck_pdf(cx);
        cx.notify();
    }

    fn druck_kopien(&mut self, um: i32, cx: &mut Context<Self>) {
        if let Some(d) = &mut self.druck {
            d.kopien = (d.kopien + um).clamp(1, KOPIEN);
            cx.notify();
        }
    }

    fn drucker_nehmen(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some(d) = &mut self.druck else { return };
        if let Some(n) = d.drucker.get(i) {
            // Bis zum Beenden der App bleibt es dabei, auch für die nächste Mail.
            self.drucker = Some(n.clone());
            (d.wahl, d.gesagt) = (Some(n.clone()), None);
            cx.notify();
        }
    }

    /// Druckt mit dem, was neben der Vorschau steht.
    fn druck_los(&mut self, cx: &mut Context<Self>) {
        let Some(d) = self.druck.as_mut().filter(|d| d.bereit && d.macht.is_none() && !d.druckt) else { return };
        if d.gewaehlter().is_none() {
            return self.druck_ab(cx);
        }
        let Some(seiten) = d.seiten(cx) else { return };
        let wie = Wie { drucker: d.gewaehlter().map(String::from), kopien: d.kopien, seiten, quer: d.quer };
        (d.druckt, d.gesagt) = (true, None);
        // Beim Üben kommt nie Papier heraus.
        let ging = if draussen::gesperrt() {
            d.melden.unbounded_send(Meldung::Gedruckt(true)).is_ok()
        } else {
            d.browser.gleich_drucken(&wie, d.melden.clone()).is_ok()
        };
        if !ging {
            d.druckt = false;
            d.gesagt = Some((t!("Drucken geht auf diesem PC gerade nicht.").into(), true));
        }
        cx.notify();
    }

    /// Das Druckfenster von Windows. Dort steht alles, was der Drucker sonst noch kann.
    fn druck_ab(&mut self, cx: &mut Context<Self>) {
        let Some(d) = self.druck.as_ref().filter(|d| d.bereit && !d.druckt) else { return };
        if !draussen::gesperrt() && d.browser.drucken().is_err() {
            self.melden(t!("Drucken geht auf diesem PC gerade nicht."), false, cx);
        }
    }

    /// Das Bild der Seite bliebe sonst im Speicher der Grafikkarte.
    fn druck_weg(&mut self, cx: &mut Context<Self>) {
        if let Some((.., bild)) = self.druck.take().and_then(|d| d.bild) {
            cx.drop_image(bild, None);
        }
    }

    fn druck_zu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let zurueck = self.druck.as_ref().is_some_and(|d| d.kalender);
        self.druck_weg(cx);
        if zurueck {
            cx.emit(ZumKalender);
        }
        self.fokus_hier(None, cx).focus(window, cx);
        cx.notify();
    }

    fn druck_seite(&mut self, seite: u32, cx: &mut Context<Self>) {
        let Some((d, h)) = self.druck.as_mut().and_then(|d| Some((d.heft.as_ref()?.seiten, d))).map(|(n, d)| (d, n)) else {
            return;
        };
        let seite = seite.min(h - 1);
        if d.seite != seite {
            d.seite = seite;
            d.rollen.set_offset(Default::default());
            cx.notify();
        }
    }

    fn druck_taste(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(d) = &self.druck else { return };
        let (jetzt, k) = (d.seite, &e.keystroke);
        if k.modifiers.control || k.modifiers.alt || k.modifiers.platform || feld::aktives(window, cx).is_some() {
            return;
        }
        let rolle = |um: f32| {
            let o = d.rollen.offset();
            d.rollen.set_offset(point(o.x, (o.y + px(um)).clamp(-d.rollen.max_offset().y, px(0.))));
        };
        match k.key.as_str() {
            "pagedown" | "right" => self.druck_seite(jetzt + 1, cx),
            "pageup" | "left" => self.druck_seite(jetzt.saturating_sub(1), cx),
            "home" => self.druck_seite(0, cx),
            "end" => self.druck_seite(u32::MAX, cx),
            "down" => rolle(-60.),
            "up" => rolle(60.),
            // Auf einem Knopf gilt Eingabe dem Knopf.
            "enter" if self.fokus.is_focused(window) && !e.is_held => self.druck_los(cx),
            _ => return,
        }
        window.refresh();
        cx.stop_propagation();
    }

    /// Malt die Seite, die zu sehen sein soll, in der Größe, in der sie zu sehen ist.
    fn druck_malen(&mut self, breite: u32, window: &mut Window, cx: &mut Context<Self>) {
        let Some(d) = self.druck.as_mut().filter(|d| d.holt.is_none()) else { return };
        let (Some(heft), seite) = (d.heft.clone(), d.seite) else { return };
        if d.hinweis.is_some() || d.bild.as_ref().is_some_and(|b| (b.0, b.1) == (seite, breite)) {
            return;
        }
        let malen = cx.background_spawn(async move { heft.bild(seite, breite) });
        d.holt = Some(cx.spawn_in(window, async move |this, cx| {
            let bild = malen.await;
            let _ = this.update_in(cx, |this, window, cx| {
                let Some(d) = &mut this.druck else { return };
                d.holt = None;
                match bild {
                    Ok(b) => {
                        if let Some((.., alt)) = d.bild.replace((seite, breite, b)) {
                            cx.drop_image(alt, Some(window));
                        }
                    }
                    Err(_) => d.hinweis = Some(t!("Diese Seite lässt sich nicht zeigen. Drucken kannst du trotzdem.")),
                }
                cx.notify();
            });
        }));
    }

    fn druck_flaeche(&self, d: &Druck, eng: bool, s: Stil, window: &Window, cx: &mut Context<Self>) -> Div {
        let neben = if eng { 0. } else { DRUCK_BREIT + ABSTAND_L };
        let platz = masse(window.viewport_size().width) - 96. - 2. * ABSTAND_XL - 16. - neben;
        // So groß wie auf Papier, wenn es passt.
        let breit = platz.clamp(200., if d.quer { 1123. } else { 794. });
        let punkte = ((breit * massstab() * window.scale_factor()).round() as u32).min(2400);
        if d.holt.is_none() && d.heft.is_some() {
            cx.defer_in(window, move |this, window, cx| this.druck_malen(punkte, window, cx));
        }
        let seiten = d.heft.as_ref().map_or(0, |h| h.seiten);
        let bild = d.bild.as_ref().filter(|b| b.0 == d.seite && d.hinweis.is_none());
        let papier = match bild {
            Some((.., b)) => {
                // Jeder Punkt des Bilds liegt auf genau einem des Bildschirms. Sonst fehlen den Buchstaben ganze Reihen.
                let (g, f, b) = (b.size(0), window.scale_factor(), b.clone());
                let mal = f * d.bild.as_ref().map_or(1., |b| b.1 as f32 / (breit * massstab() * f));
                let lang = |n: DevicePixels| gpui_kit::px(n.0 as f32 / mal);
                let malen = move |o: Bounds<Pixels>, (): (), window: &mut Window, _: &mut App| {
                    let rund = |p: Pixels| gpui_kit::px((p.as_f32() * f).round() / f);
                    let ort = Bounds::new(point(rund(o.origin.x), rund(o.origin.y)), o.size);
                    let _ = window.paint_image(ort, ort, Corners::default(), b.clone(), 0, false);
                };
                div()
                    .id("druck-papier")
                    .role(Role::Image)
                    .aria_label(tf!("Seite {} von {seiten}", d.seite + 1; seiten))
                    .flex_none()
                    .border_1()
                    .border_color(s.hauch(0.32))
                    .child(canvas(|_, _, _| (), malen).w(lang(g.width)).h(lang(g.height)))
            }
            None => satz("druck-warten", d.hinweis.unwrap_or(t!("Die Vorschau kommt gleich.")), SCHRIFT_BODY, s.soft)
                .pt(px(ABSTAND_XL)),
        };
        let blaettern = |id, z, name, taste, um: i32| {
            band_knopf(id, z, name, taste, false, cx).on_click(cx.listener(move |this, _, _, cx| {
                let jetzt = this.druck.as_ref().map_or(0, |d| d.seite);
                this.druck_seite(jetzt.saturating_add_signed(um), cx)
            }))
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap(px(ABSTAND_M))
            .px(px(ABSTAND_XL))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(ABSTAND_S))
                    .child(if eng {
                        div().flex_1()
                    } else {
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(ueberschrift("druck-titel", d.betreff.clone(), SCHRIFT_SECTION, 1).truncate())
                    })
                    .when(seiten > 1, |x| {
                        x.child(blaettern("druck-vor", zeichen::LINKS, t!("Vorige Seite"), t!("Bild auf"), -1))
                            .child(
                                satz("druck-seite", tf!("{} von {seiten}", d.seite + 1; seiten), SCHRIFT_SECONDARY, s.ink)
                                    .flex_none(),
                            )
                            .child(blaettern("druck-nach", zeichen::RECHTS, t!("Nächste Seite"), t!("Bild ab"), 1))
                    })
                    .child(
                        knopf("druck-zu", t!("Schließen"), Art::Ruhig, cx)
                            .on_click(cx.listener(|this, _, window, cx| this.druck_zu(window, cx))),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .when(eng, |x| x.flex_col())
                    .gap(px(if eng { ABSTAND_M } else { ABSTAND_L }))
                    .child(self.druck_wahl(d, eng, s, window, cx))
                    .child(
                        div()
                            .id("druck-seiten")
                            .flex_1()
                            .min_w_0()
                            .min_h_0()
                            .overflow_y_scroll()
                            .track_scroll(&d.rollen)
                            .flex()
                            .flex_col()
                            .items_center()
                            .pb(px(ABSTAND_L))
                            .child(papier),
                    ),
            )
    }

    /// Was in Outlook links neben der Vorschau steht: Drucker, Kopien, Seiten und wie herum.
    fn druck_wahl(&self, d: &Druck, eng: bool, s: Stil, window: &Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let gewaehlt = d.gewaehlter().map(String::from);
        let name = gewaehlt.clone().unwrap_or_else(|| t!("Kein Drucker eingerichtet").into());
        let punkte: Vec<(String, bool)> = d.drucker.iter().map(|n| (n.clone(), gewaehlt.as_ref() == Some(n))).collect();
        let kein_drucker = punkte.is_empty();
        let titel = |t: &'static str| div().schrift(SCHRIFT_SMALL).text_color(s.soft).child(t);
        let block = || div().flex().flex_col().flex_none().gap(px(ABSTAND_XS));
        let drehen = |id, text, quer: bool, cx: &mut Context<Self>| {
            knopf(id, text, if d.quer == quer { Art::Gewaehlt } else { Art::Ruhig }, cx)
                .on_click(cx.listener(move |this, _, _, cx| this.druck_drehen(quer, cx)))
        };
        let kopien = |id, z: &'static str, text: &'static str, um: i32, geht: bool, cx: &mut Context<Self>| {
            knopf(id, z, Art::Ruhig, cx)
                .accessibility_label(text)
                .when(!geht, |b| b.opacity(0.5))
                .on_click(cx.listener(move |this, _, _, cx| this.druck_kopien(um, cx)))
        };
        let falsch = d.seiten(cx).is_none();
        let geht = d.bereit && d.macht.is_none() && !d.druckt && !falsch;
        div()
            .id("druck-wahl")
            .role(Role::Group)
            .aria_label(t!("Drucken"))
            .flex()
            .flex_none()
            .gap(px(ABSTAND_L))
            .map(|x| if eng { x.flex_wrap().items_end() } else { x.flex_col().w(px(DRUCK_BREIT)).h_full().overflow_y_scroll() })
            .p(px(4.))
            .child(
                knopf("druck-ab", if d.druckt { t!("Wird gedruckt.") } else { t!("Drucken") }, Art::Voll, cx)
                    .when(!geht, |b| b.opacity(0.5))
                    .on_click(cx.listener(|this, _, _, cx| this.druck_los(cx))),
            )
            .children(d.gesagt.clone().map(|(t, schief)| {
                satz("druck-gesagt", t, SCHRIFT_SECONDARY, if schief { s.alert } else { s.ink }).role(Role::Status)
            }))
            .child(
                block().when(eng, |x| x.w(px(220.))).child(titel(t!("Drucker"))).child(
                    Button::new("druck-drucker")
                        .accessibility_label(format!("{}: {name}", t!("Drucker")))
                        .flex()
                        .items_center()
                        .justify_start()
                        .gap(px(ABSTAND_S))
                        .h(px(36.))
                        .px(px(ABSTAND_M))
                        .rounded(px(ECKE_FIELD))
                        .bg(s.surface)
                        .schrift(SCHRIFT_SECONDARY)
                        .text_color(s.ink)
                        .when(s.kontrast, |b| b.border_1().border_color(s.ink))
                        .drueber(s, move |b| b.bg(s.hauch(0.16)))
                        .focus_visible(move |b| ring(b, s.ground, s.accent))
                        .child(div().flex_1().min_w_0().truncate().child(name))
                        .when(!kein_drucker, |b| {
                            b.child(kleinzeichen(zeichen::AUF, 11.)).on_click(cx.listener(
                                move |this, e: &ClickEvent, window, cx| {
                                    let zeile = |(i, (n, an)): (usize, &(String, bool))| {
                                        Punkt::neu(if *an { zeichen::HAKEN } else { "" }, n.clone(), "", Tun::Drucker(i))
                                    };
                                    this.menue_auf(e.position(), punkte.iter().enumerate().map(zeile).collect(), window, cx);
                                },
                            ))
                        }),
                ),
            )
            .child(
                block().child(titel(t!("Kopien"))).child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(ABSTAND_S))
                        .child(kopien("druck-weniger", "−", t!("Eine Kopie weniger"), -1, d.kopien > 1, cx))
                        .child(satz("druck-kopien", d.kopien.to_string(), SCHRIFT_HEADLINE, s.ink).w(px(28.)).text_center())
                        .child(kopien("druck-mehr", "+", t!("Eine Kopie mehr"), 1, d.kopien < KOPIEN, cx)),
                ),
            )
            .child(block().when(eng, |x| x.w(px(180.))).child(feld(t!("Seiten"), &d.welche, window, cx)).when(falsch, |x| {
                let text = match d.heft.as_ref().map(|h| h.seiten) {
                    Some(1) => t!("Es gibt nur eine Seite.").to_string(),
                    Some(seiten) => tf!("Zum Beispiel 1-3, 5. Es gibt {seiten} Seiten."; seiten),
                    None => t!("Zum Beispiel 1-3, 5.").to_string(),
                };
                x.child(satz("druck-falsch", text, SCHRIFT_SMALL, s.alert).role(Role::Status))
            }))
            .child(block().child(titel(t!("Ausrichtung"))).child(
                div().flex().gap(px(ABSTAND_S)).child(drehen("druck-hoch", t!("Hochformat"), false, cx)).child(drehen(
                    "druck-quer",
                    t!("Querformat"),
                    true,
                    cx,
                )),
            ))
            .child(
                knopf("druck-windows", t!("Mehr Einstellungen …"), Art::Schlicht, cx)
                    .when(!d.bereit, |b| b.opacity(0.5))
                    .on_click(cx.listener(|this, _, _, cx| this.druck_ab(cx))),
            )
    }

    fn anhang_menue(&mut self, i: usize, ort: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let mehrere = self.postfach.offene().is_some_and(|m| m.anhaenge.len() > 1);
        let mut p = vec![
            Punkt::neu(zeichen::OEFFNEN, t!("Öffnen"), "", Tun::AnhangOeffnen(i)),
            Punkt::neu(zeichen::SPEICHERN, t!("Speichern unter …"), "", Tun::AnhangSpeichern(i)),
        ];
        if mehrere {
            p.push(Punkt::neu(zeichen::SPEICHERN, t!("Alle speichern …"), "", Tun::AlleSpeichern));
        }
        self.menue_auf(ort, p, window, cx);
    }

    /// Die offene Mail in ihrem eigenen Fenster.
    fn eigenes_fenster(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(m) = self.postfach.offene().cloned() else { return };
        let (junk, eigene, hier) = (self.ist_junk(), self.eigene_adressen(), cx.entity());
        window.defer(cx, move |window, cx| mailfenster::oeffnen(m, junk, eigene, &hier, window, cx));
    }

    /// Aus dem eigenen Fenster einer Mail: Hier geht sie auf, und dann geschieht, was man dort wollte.
    pub fn aus_fenster(&mut self, id: &str, tun: Tun, window: &mut Window, cx: &mut Context<Self>) {
        if self.postfach.offene().is_none_or(|m| m.id != id) || self.schreiben.is_some() {
            if self.postfach.zeile_mit(id).is_none()
                && let Some(ordner) = self.postfach.mail_mit(id).map(|m| m.ordner).filter(|o| self.postfach.ordner(*o).is_some())
            {
                self.ordner_oeffnen(ordner, window, cx);
            }
            let Some(z) = self.postfach.zeile_mit(id) else {
                return self.melden(
                    t!("Diese Mail liegt nicht mehr dort, wo sie war. Such sie, dann kannst du antworten."),
                    false,
                    cx,
                );
            };
            self.oeffnen(z, window, cx);
        }
        self.tun(tun, window, cx);
    }

    pub fn mail_mit(&self, id: &str) -> Option<&Mail> {
        self.postfach.mail_mit(id)
    }

    pub fn sagt(&self) -> Option<SharedString> {
        self.meldung.as_ref().map(|(t, _)| t.clone())
    }

    fn melden(&mut self, text: impl Into<SharedString>, zurueck: bool, cx: &mut Context<Self>) {
        self.meldung = Some((text.into(), zurueck));
        cx.notify();
    }

    /// Öffnet die Mail an dieser Stelle, Gruppen zählen nicht mit.
    pub fn oeffnen_nummer(&mut self, n: usize, window: &mut Window, cx: &mut Context<Self>) {
        let erste = self.postfach.weiter(None, 0);
        if let Some(z) = self.postfach.weiter(erste, n as isize) {
            self.oeffnen(z, window, cx);
        }
    }

    fn oeffnen(&mut self, zeile: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.soll_auf = None;
        self.schreiben_beenden(window, cx);
        self.postfach.oeffnen(zeile);
        self.inhalt_holen();
        self.meldung = None;
        self.neue_mail(cx);
    }

    /// Ein Klick in die Liste: Strg nimmt eine Mail dazu oder weg, Umschalt alles bis hier, wie in Outlook.
    fn anklicken(&mut self, zeile: usize, m: Modifiers, window: &mut Window, cx: &mut Context<Self>) {
        if !m.control && !m.shift {
            return self.oeffnen(zeile, window, cx);
        }
        self.auswahl(window, cx, |p| if m.shift { p.bis(zeile, m.control) } else { p.dazu(zeile) });
    }

    fn auswahl(&mut self, window: &mut Window, cx: &mut Context<Self>, wie: impl FnOnce(&mut Postfach)) {
        self.schreiben_beenden(window, cx);
        wie(&mut self.postfach);
        self.inhalt_holen();
        self.meldung = None;
        self.neue_mail(cx);
    }

    /// Zeigt unter dem Namen, bis wann jemand frei ist. Noch ein Klick klappt es wieder zu.
    fn person_zeigen(&mut self, wer: Wer, cx: &mut Context<Self>) {
        cx.notify();
        if self.person.as_ref().is_some_and(|p| p.wer == wer) {
            self.person = None;
            return;
        }
        let nichts = |grund: &str| Some(Auskunft { info: String::new(), zeiten: Err(grund.into()) });
        let auskunft = if !wer.adresse.contains('@') {
            nichts(t!("Zu diesem Namen gibt es keine Mailadresse."))
        } else if self.draht.is_some() {
            self.holen(Auftrag::Person(wer.adresse.clone()));
            None
        } else {
            Some(Auskunft { info: String::new(), zeiten: Ok(demo::zeiten(&wer.adresse, demo::HEUTE)) })
        };
        self.person = Some(Angeklickt { wer, auskunft, kopiert: false });
    }

    fn kopieren(&mut self, adresse: &str, cx: &mut Context<Self>) {
        if !adresse.contains('@') {
            return self.melden(t!("Zu diesem Namen gibt es keine Mailadresse."), false, cx);
        }
        draussen::kopieren(adresse.to_string(), cx);
        if let Some(p) = self.person.as_mut().filter(|p| p.wer.adresse == adresse) {
            p.kopiert = true;
        }
        self.melden(t!("Mailadresse kopiert."), false, cx);
    }

    fn adressbuch_oeffnen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.adressbuch.take().is_some() {
            self.person = None;
            self.fokus.focus(window, cx);
            return cx.notify();
        }
        self.schreiben_beenden(window, cx);
        self.person = None;
        let suche = eingabe(t!("Adressbuch durchsuchen"), "", t!("Name, Abteilung oder Mailadresse"), window, cx);
        let abo = cx.subscribe_in(&suche, window, |this, suche, e, window, cx| {
            if let InputEvent::Change = e {
                let text = suche.read(cx).value().trim().to_string();
                this.leute_suchen(text, window, cx);
            }
        });
        suche.focus_handle(cx).focus(window, cx);
        self.adressbuch = Some(Adressbuch {
            suche,
            text: String::new(),
            treffer: None,
            form: None,
            fokus: false,
            _abo: abo,
            _warten: Task::ready(()),
        });
        cx.notify();
    }

    fn leute_suchen(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        let echt = self.draht.is_some();
        let Some(b) = &mut self.adressbuch else { return };
        if b.text == text {
            return;
        }
        self.person = None;
        b.text = text.clone();
        b.treffer = None;
        b._warten = Task::ready(());
        cx.notify();
        // Ein einzelner Buchstabe passt auf fast alle.
        if text.chars().count() < 2 {
            return;
        }
        if !echt {
            let p = |(name, adresse): (&str, &str)| Person {
                name: name.into(),
                adresse: adresse.into(),
                abteilung: String::new(),
                telefon: String::new(),
            };
            b.treffer = Some(Ok(demo::leute(&text).into_iter().map(p).collect()));
            return;
        }
        // Erst fragen, wenn jemand kurz mit Tippen aufhört.
        b._warten = cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(250)).await;
            let _ = this.update_in(cx, |this, _, _| this.holen(Auftrag::Leute(text)));
        });
    }

    /// Die eigenen Kontakte, auf die alles Getippte passt. Ohne Text alle.
    fn eigene_passen(&self, text: &str) -> Vec<&Kontakt> {
        let worte: Vec<String> = text.to_lowercase().split_whitespace().map(Into::into).collect();
        let passt = |k: &&Kontakt| {
            let alles = format!("{} {} {}", k.name, k.adresse, k.firma).to_lowercase();
            worte.iter().all(|w| alles.contains(w))
        };
        self.kontakte.iter().flatten().filter(passt).collect()
    }

    pub fn kontakte_da(
        &mut self,
        getan: crate::echt::Getan<KontaktTat>,
        liste: Result<Vec<Kontakt>, Fehler>,
        cx: &mut Context<Self>,
    ) {
        if let Ok(l) = liste {
            self.kontakte = Some(l.into_iter().map(|k| Kontakt { name: zeigbar(&k.name), ..k }).collect());
        }
        match getan {
            Some((_, Ok(()))) => {
                self.person = None;
                self.adressbuch.iter_mut().for_each(|b| b.fokus = b.form.take().is_some());
            }
            Some((_, Err(f))) => match self.adressbuch.as_ref().and_then(|b| b.form.as_ref()) {
                Some((k, _)) => k.clone().update(cx, |k, cx| k.ging_nicht(&f, cx)),
                None => self.melden(f.text(), false, cx),
            },
            None => {}
        }
        cx.notify();
    }

    fn kontakt_oeffnen(&mut self, alt: Option<Kontakt>, window: &mut Window, cx: &mut Context<Self>) {
        let form = cx.new(|cx| KontaktForm::neu(alt, window, cx));
        let abo = cx.subscribe_in(&form, window, |this, _, t, window, cx| match t {
            KontaktTun::Tat(t) => this.holen(Auftrag::Kontakte(Some(t.clone()))),
            KontaktTun::Zu => {
                this.kontakt_zu(window, cx);
            }
        });
        if let Some(b) = &mut self.adressbuch {
            b.form = Some((form, abo));
        }
        cx.notify();
    }

    /// Schließt das Formular. Sagt, ob eins offen war.
    fn kontakt_zu(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(b) = self.adressbuch.as_mut().filter(|b| b.form.is_some()) else { return false };
        let form = b.form.take();
        b.suche.focus_handle(cx).focus(window, cx);
        self.kontakt_merken(form, cx);
        cx.notify();
        true
    }

    fn adressbuch_weg(&mut self, cx: &mut Context<Self>) {
        let form = self.adressbuch.take().and_then(|b| b.form);
        self.kontakt_merken(form, cx);
    }

    /// Ein halb ausgefüllter Kontakt lässt sich nach einem falschen Klick zurückholen.
    fn kontakt_merken(&mut self, form: Option<(Entity<KontaktForm>, Subscription)>, cx: &mut Context<Self>) {
        let Some(form) = form.filter(|(k, _)| k.read(cx).angefangen(cx)) else { return };
        self.kontakt_weg = Some(form);
        self._kontakt_weg = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(120)).await;
            let _ = this.update(cx, |this, cx| {
                this.kontakt_weg = None;
                cx.notify();
            });
        });
        cx.notify();
    }

    fn kontakt_zurueck(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = self.kontakt_weg.take() else { return };
        self.adressbuch_oeffnen(window, cx);
        form.0.update(cx, |k, cx| k.fokus(window, cx));
        if let Some(b) = &mut self.adressbuch {
            b.form = Some(form);
        }
        cx.notify();
    }

    /// Ob beim Schließen ein halber Kontakt verloren ginge.
    pub fn kontakt_offen(&self, cx: &App) -> bool {
        self.adressbuch.as_ref().and_then(|b| b.form.as_ref()).is_some_and(|(k, _)| k.read(cx).angefangen(cx))
    }

    pub fn kontakt_vor_dem_schliessen(&mut self, cx: &mut Context<Self>) {
        self.melden(t!("Der Kontakt ist noch nicht gespeichert. Schließt du DeskPulse noch einmal, ist er weg."), false, cx);
    }

    pub fn leute_da(&mut self, text: &str, erg: Result<Vec<Person>, Fehler>, cx: &mut Context<Self>) {
        crate::mess::notiz("leute", erg.as_ref().map_or(0, Vec::len));
        // Die eigenen Kontakte stehen vorn. Sie gehen auch, wenn das Adressbuch der Firma nicht antwortet.
        let mut vorn: Vec<Person> = self
            .eigene_passen(text)
            .into_iter()
            .filter(|k| !k.adresse.is_empty())
            .map(|k| Person {
                name: k.name.clone(),
                adresse: k.adresse.clone(),
                abteilung: k.firma.clone(),
                telefon: k.telefon.clone(),
            })
            .collect();
        let doppelt = |p: &Person| vorn.iter().any(|v| v.adresse.eq_ignore_ascii_case(&p.adresse));
        let andere: Vec<Person> = erg.iter().flatten().filter(|p| !doppelt(p)).cloned().collect();
        vorn.extend(andere);
        let vorschlag = if erg.is_err() && vorn.is_empty() { None } else { Some(vorn) };
        for (_, f) in &self.fenster {
            f.update(cx, |f, cx| f.vorschlag_da(text, vorschlag.as_deref(), cx));
        }
        self.vorschlag_da(text, vorschlag.as_deref(), cx);
        if let Some(b) = self.adressbuch.as_mut().filter(|b| b.text == text) {
            let sauber = |p: Person| Person { name: zeigbar(&p.name), ..p };
            b.treffer = Some(erg.map(|l| l.into_iter().map(sauber).collect()).map_err(|f| f.text()));
            cx.notify();
        }
    }

    /// Wer zu dem passt, was jemand gerade in ein Adressfeld tippt.
    fn vorschlag_da(&mut self, text: &str, leute: Option<&[Person]>, cx: &mut Context<Self>) {
        let v = self.schreiben.as_mut().and_then(|s| s.vorschlag.as_mut()).filter(|v| v.text == text);
        let (Some(v), Some(l)) = (v, leute) else { return };
        v.zu = text.into();
        // Wen jemand schon mit den Pfeilen gewählt hat, der bleibt gewählt.
        let gewaehlt = v.leute.get(v.wahl).filter(|_| v.wahl > 0).map(|p| p.adresse.clone());
        v.leute = l.iter().take(VORSCHLAEGE).map(|p| Person { name: zeigbar(&p.name), ..p.clone() }).collect();
        v.wahl = gewaehlt.and_then(|a| v.leute.iter().position(|p| p.adresse == a)).unwrap_or(0);
        cx.notify();
    }

    pub fn person_da(&mut self, adresse: &str, a: Auskunft, cx: &mut Context<Self>) {
        crate::mess::notiz(if a.zeiten.is_ok() { "person" } else { "person-unbekannt" }, a.zeiten.as_ref().map_or(0, Vec::len));
        if let Some(p) = self.person.as_mut().filter(|p| p.wer.adresse == adresse) {
            p.auskunft = Some(a);
            cx.notify();
        }
    }

    fn jetzt(&self) -> frei::Punkt {
        if self.draht.is_none() {
            return (demo::HEUTE, demo::JETZT);
        }
        let z = zeit::jetzt(zeit::windows_zone);
        (z.tag, z.minute)
    }

    pub fn abwesend_da(&mut self, erg: Result<Abwesend, Fehler>, geaendert: bool, cx: &mut Context<Self>) {
        match erg {
            Ok(a) => self.abwesend = a,
            Err(f) if geaendert => {
                let was = if ungewiss(&f) {
                    t!("Vielleicht ist die automatische Antwort trotzdem geändert.")
                } else {
                    t!("Die automatische Antwort ist noch wie vorher.")
                };
                self.melden(format!("{was} {}", f.text()), false, cx);
            }
            Err(_) => {}
        }
        cx.notify();
    }

    fn ist_junk(&self) -> bool {
        let o = self.postfach.offene().and_then(|m| self.postfach.ordner(m.ordner));
        o.is_some_and(|o| o.art == Ablage::Junk)
    }

    pub fn eigene_adressen(&self) -> Vec<String> {
        self.postfach.konten.iter().map(|k| k.adresse.clone()).collect()
    }

    /// Im Lesebereich steht jetzt eine andere Mail.
    fn neue_mail(&mut self, cx: &mut Context<Self>) {
        // Aus dem Junk kommt nur Text: keine Gestaltung, keine Bilder, keine Links.
        self.ansicht = if self.ist_junk() { Ansicht::Einfach } else { Ansicht::Original };
        self.bilder = false;
        if std::mem::take(&mut self.web_weg) > 1 {
            self.web_fehler = None;
        }
        self.person = None;
        self.link = None;
        self.adressbuch_weg(cx);
        self.druck_weg(cx);
        self.alle_empfaenger = false;
        self.entwurf_holt = None;
        self.lauf += 1;
        if let Some(z) = self.postfach.stelle() {
            self.liste.scroll_to_item(z, ScrollStrategy::Nearest);
        }
        self.geaendert(cx);
    }

    fn ordner_oeffnen(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        protokoll::notiz("Mails", "Ordner öffnen");
        self.soll_auf = None;
        if window.viewport_size().width < px(1080.) {
            // Dort steht der Baum anstelle der Liste. Nach der Wahl kommt sie wieder.
            self.ordner_an = true;
        }
        self.schreiben_beenden(window, cx);
        if self.postfach.sucht() {
            self.suche.update(cx, |s, cx| s.set_value("", window, cx));
            self.postfach.suche("");
            self.fernsuche = Fernsuche::Keine;
            self._suche_warten = Task::ready(());
        }
        self.postfach.ordner_oeffnen(i);
        self.offen_als = if self.baum_wahl == Ast::Favorit(i) { self.baum_wahl } else { Ast::Ordner(i) };
        self.meldung = None;
        // Was schon da ist, kann inzwischen alt sein. Leere Ordner fragen ganz neu, auch nach einem Fehler.
        let g = self.geladen.entry(i).or_default();
        g.alles &= g.bis > 0;
        g.fehler = false;
        let da = g.bis > 0;
        self.sicht = Geladen::default();
        if da {
            self.holen(Auftrag::Mails(i, 0));
        }
        if !da || self.postfach.wie() != Reihe::default() {
            self.mehr(cx);
        }
        self.neue_mail(cx);
        self.liste.scroll_to_item(0, ScrollStrategy::Top);
    }

    /// Die Startseite und die Hinweise meinen immer das eigene Postfach, auch wenn gerade ein geteiltes offen ist.
    pub fn eigener_posteingang(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(i) = self.postfach.finden(0, Ablage::Eingang) {
            self.ordner_oeffnen(i, window, cx);
            self.fokus.focus(window, cx);
        }
    }

    /// Die wievielte Mail der Liste gleich aufgehen soll.
    fn soll_auf(&self) -> Option<usize> {
        if self.schreiben.is_some() {
            return None;
        }
        let (id, p) = (self.soll_auf.as_ref()?, &self.postfach);
        let mails = p.zeilen().iter().filter_map(|z| if let Zeile::Mail(i) = z { p.mail(*i) } else { None });
        mails.into_iter().position(|m| m.id == *id)
    }

    fn gesucht_wird(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        self.postfach.suche(&text);
        // Sie nähme den Treffern den Platz.
        self.druck_weg(cx);
        // Im schmalen Fenster stünde die offene Mail vor den Treffern. Und Entf soll nie eine Mail
        // löschen, die gar nicht in der Liste steht.
        let schmal = window.viewport_size().width < px(860.);
        if !text.trim().is_empty() && self.postfach.offene().is_some() && (schmal || self.postfach.stelle().is_none()) {
            self.postfach.schliessen();
            self.neue_mail(cx);
        }
        self.fern_suchen(text, window, cx);
        self.geaendert(cx);
        self.liste.scroll_to_item(self.postfach.stelle().unwrap_or(0), ScrollStrategy::Center);
    }

    /// Setzt, was im Suchfeld steht, wie von Hand getippt.
    fn suche_setzen(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        self.suche.update(cx, |s, cx| {
            s.set_value(text.clone(), window, cx);
            s.focus(window, cx);
            s.set_cursor_position(Position::new(0, text.encode_utf16().count() as u32), window, cx);
        });
        self.gesucht_wird(text, window, cx);
    }

    fn suche_eingrenzen(&mut self, art: Such, window: &mut Window, cx: &mut Context<Self>) {
        let (text, f) = (self.suche.read(cx).value().to_string(), self.postfach.frage().clone());
        let heute = self.postfach.heute();
        const ZEIT: [&str; 5] = suche::ZEIT;
        // Auf Englisch steht der Tag so da, dass er ohne Leerzeichen auskommt.
        let tag = |d: Datum| if deskpulse_kern::sprache::englisch() { d.iso() } else { d.to_string() };
        let schalter = |an: bool, was: &'static str| setzen(&text, &[was, t!(was)], if an { "" } else { t!(was) });
        let neu = match art {
            Such::Von => setzen(&text, &[], t!("von:")),
            Such::Betreff => setzen(&text, &[], t!("betreff:")),
            Such::Anhang => schalter(f.anhang, suche::ANHANG),
            Such::Hier => schalter(f.hier, suche::HIER),
            Such::Tage(n) if f.ab == Some(heute + -n) && f.bis.is_none() => setzen(&text, &ZEIT, ""),
            Such::Tage(n) => setzen(&text, &ZEIT, &format!("{}{}", t!("ab:"), tag(heute + -n))),
            Such::Zeitraum => {
                setzen(&text, &ZEIT, &format!("{}{} {}{}", t!("ab:"), tag(heute.monatsanfang()), t!("bis:"), tag(heute)))
            }
        };
        self.suche_setzen(neu, window, cx);
    }

    fn suche_wahl(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (f, heute) = (self.postfach.frage(), self.postfach.heute());
        let an = |an: bool| if an { zeichen::HAKEN } else { zeichen::LEER };
        let tage = |n: i32| an(f.ab == Some(heute + -n) && f.bis.is_none());
        let p = vec![
            Punkt::neu(an(!f.von.is_empty()), t!("Von …"), t!("von:"), Tun::Suchen(Such::Von)),
            Punkt::neu(an(!f.betreff.is_empty()), t!("Im Betreff …"), t!("betreff:"), Tun::Suchen(Such::Betreff)),
            Punkt::neu(an(f.anhang), t!("Mit Anhang"), "", Tun::Suchen(Such::Anhang)),
            Punkt::neu(an(f.hier), t!("Nur in diesem Ordner"), "", Tun::Suchen(Such::Hier)),
            Punkt::neu(tage(7), t!("Letzte 7 Tage"), "", Tun::Suchen(Such::Tage(7))),
            Punkt::neu(tage(30), t!("Letzte 30 Tage"), "", Tun::Suchen(Such::Tage(30))),
            Punkt::neu(tage(365), t!("Letztes Jahr"), "", Tun::Suchen(Such::Tage(365))),
            Punkt::neu(an(f.bis.is_some()), t!("Von Tag bis Tag …"), t!("ab: bis:"), Tun::Suchen(Such::Zeitraum)),
        ];
        let ort = window.mouse_position();
        self.menue_auf(point(ort.x, ort.y.max(px(84.))), p, window, cx);
    }

    fn suche_leeren(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.suche.update(cx, |s, cx| s.set_value("", window, cx));
        self.postfach.suche("");
        self.fernsuche = Fernsuche::Keine;
        self._suche_warten = Task::ready(());
        self.geaendert(cx);
    }

    pub fn suchen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.suche.update(cx, |s, cx| s.focus(window, cx));
    }

    /// Esc: erst das Menü, dann das Schreiben, dann die offene Mail.
    pub fn schliessen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.menue_zu(window, cx) {
            return;
        }
        if self.neuer_ordner.is_some() {
            return self.ordner_abbrechen(window, cx);
        }
        if self.druck.as_ref().is_some_and(|d| d.kalender) {
            return self.druck_zu(window, cx);
        }
        // Im Suchfeld leert Esc zuerst die Suche.
        if self.suche.focus_handle(cx).is_focused(window) && !self.suche.read(cx).value().is_empty() {
            return self.suche_leeren(window, cx);
        }
        if self.schreiben.is_none() && self.kontakt_zu(window, cx) {
            return;
        }
        // Vorschläge, eine Rückfrage oder eine Person gehen vor der Mail zu.
        if self.schreiben.as_mut().is_some_and(|s| s.vorschlag.take().is_some_and(|v| !v.leute.is_empty())) {
            return cx.notify();
        }
        if self.link.take().is_some() || (self.schreiben.is_none() && self.person.take().is_some()) {
            return self.tasten_zurueck(window, cx);
        }
        if self.schreiben.is_none() && self.druck.is_some() {
            return self.druck_zu(window, cx);
        }
        if self.schreiben.is_some() {
            self.schreiben_beenden(window, cx);
        } else if self.adressbuch.is_some() {
            return self.adressbuch_oeffnen(window, cx);
        } else if self.postfach.offene().is_some() || self.postfach.mehrere().is_some() {
            self.postfach.schliessen();
            self.neue_mail(cx);
        }
        self.fokus_hier(None, cx).focus(window, cx);
    }

    /// Ein Kürzel von Outlook. Beim Schreiben ändert keins davon die Mail dahinter.
    pub fn kuerzel(&mut self, tun: Tun, window: &mut Window, cx: &mut Context<Self>) {
        let im_text = self.schreiben.as_ref().map(|s| s.text.focus_handle(cx).is_focused(window));
        match (tun, im_text) {
            (Tun::Gelesen(false), Some(true)) => self.tun(Tun::Gestalten(gestalt::Stil::Unterstrichen), window, cx),
            (Tun::Gelesen(_) | Tun::VerschiebenWohin, Some(_)) => {}
            (Tun::Gelesen(_) | Tun::VerschiebenWohin, _) if self.adressbuch.is_some() || feld::aktives(window, cx).is_some() => {}
            _ => self.tun(tun, window, cx),
        }
    }

    pub fn tun(&mut self, tun: Tun, window: &mut Window, cx: &mut Context<Self>) {
        // Gehört zur Vorschau und braucht keine Verbindung.
        if let Tun::Drucker(i) = tun {
            return self.drucker_nehmen(i, cx);
        }
        // Gestalten und Kopieren gehen auch ohne Verbindung.
        let nur_hier = matches!(
            tun,
            Tun::Gestalten(_) | Tun::Liste(_) | Tun::GestaltWahl | Tun::TextKopieren | Tun::TextMarkieren | Tun::SchreibFenster
        );
        if self.draht.is_some() && self.stand != Stand::Da && !nur_hier {
            return self.melden(t!("Das geht erst, wenn die Verbindung steht."), false, cx);
        }
        let aendert = matches!(
            tun,
            Tun::Loeschen
                | Tun::Archiv
                | Tun::Ablegen(_)
                | Tun::Verschieben(_)
                | Tun::Hinueber(_)
                | Tun::VerschiebenWohin
                | Tun::Gelesen(_)
                | Tun::Fahne
                | Tun::FahneSetzen(_)
                | Tun::FahneWahl
                | Tun::Endgueltig
                | Tun::Junk(_)
                | Tun::RegelWohin
                | Tun::Regel(_)
                | Tun::OrdnerNeu(_)
                | Tun::OrdnerUmbenennen(_)
                | Tun::OrdnerLoeschen(_)
                | Tun::OrdnerWeg(_)
                | Tun::KategorieWahl
                | Tun::Kategorie(..)
                | Tun::KategorienWeg
                | Tun::AlsAnhang
                | Tun::Zusagen(_)
                | Tun::AlleGelesen(_)
                | Tun::OrdnerLeeren(_)
                | Tun::OrdnerLeer(_)
        );
        if aendert && self.ohne.is_some() {
            return self.melden(t!(NUR_LESEN), false, cx);
        }
        // Alles andere gilt der Mail dahinter, die soll man dabei sehen.
        if self.druck.is_some() && tun != Tun::Drucken {
            self.druck_zu(window, cx);
        }
        let gewaehlt = self.postfach.ausgewaehlt();
        protokoll::anzahl(t!("Mails"), tun.name(), gewaehlt.len());
        match tun {
            Tun::Neu => {
                let e = self.postfach.leerer_entwurf();
                self.schreiben_beginnen(t!("Neue E-Mail"), e, window, cx);
            }
            Tun::Antwort(art) => {
                if self.schreiben.is_some() {
                    return;
                }
                if self.postfach.mehrere().is_some() {
                    return self.melden(t!("Dafür bitte nur eine Mail auswählen."), false, cx);
                }
                // Vorher weiß die App nicht, an wen die Antwort geht.
                let fehlt = |m: &Mail| matches!(m.inhalt, Inhalt::Fehlt | Inhalt::Fehler(_));
                if self.draht.is_some() && art != Antwort::Weiter && self.postfach.offene().is_some_and(fehlt) {
                    self.inhalt_holen();
                    self.antwort_wartet = self.postfach.offene().map(|m| (m.id.clone(), art));
                    return self.melden(t!("Die Antwort geht auf, sobald die Mail geladen ist."), false, cx);
                }
                if let Some(e) = self.postfach.antwort(art) {
                    let titel = if art == Antwort::Weiter { t!("Weiterleiten") } else { t!("Antworten") };
                    self.schreiben_beginnen(titel, e, window, cx);
                }
            }
            Tun::Senden => self.senden(window, cx),
            Tun::Gestalten(stil) => self.gestalten(stil, window, cx),
            Tun::SchreibFenster => match self.haupt {
                Some(_) => self.abgeben(Ende::Zurueck, window, cx),
                None => self.heraus(window, cx),
            },
            Tun::Liste(art) => self.liste_setzen(art, window, cx),
            Tun::GestaltWahl => {
                let stile = self.schreiben.as_ref().map_or_else(Default::default, |s| s.gestalter.stile);
                let je = |(z, name, taste, stil): (&'static str, &'static str, &'static str, gestalt::Stil)| {
                    Punkt::neu(z, name, if stile[stil as usize] { t!("An") } else { taste }, Tun::Gestalten(stil))
                };
                let mut p: Vec<_> = GESTALTEN.into_iter().map(|(z, n, k, s)| (z, t!(n), t!(k), s)).map(je).collect();
                p.push(Punkt::neu(zeichen::LISTE, t!("Liste"), "", Tun::Liste(gestalt::Liste::Punkte)));
                p.push(Punkt::neu(zeichen::NUMMERN, t!("Nummerierte Liste"), "", Tun::Liste(gestalt::Liste::Nummern)));
                p.push(Punkt::neu(zeichen::FARBE, t!("Farbe und Größe …"), "", Tun::FarbWahl));
                p.push(Punkt::neu(zeichen::SPRECHEN, t!("Textbausteine …"), "", Tun::BausteinWahl));
                if !self.signaturen.liste.is_empty() {
                    p.push(Punkt::neu(zeichen::SIGNATUR, t!("Signatur …"), "", Tun::SignaturWahl));
                }
                self.menue_auf(window.mouse_position(), p, window, cx);
            }
            Tun::EigenesFenster => self.eigenes_fenster(window, cx),
            Tun::SendeWahl => {
                let Some(s) = &self.schreiben else { return };
                let haken = |an: bool| if an { zeichen::HAKEN } else { zeichen::LEER };
                let mut p = vec![Punkt::neu(haken(s.quittung), t!("Lesebestätigung anfordern"), "", Tun::Quittung)];
                let zeiten = frei::sendezeiten(self.jetzt());
                p.extend(
                    zeiten.into_iter().map(|(name, z)| {
                        Punkt::neu(zeichen::UHR, format!("{name}, {}", zeitpunkt(z)), "", Tun::Spaeter(Some(z)))
                    }),
                );
                if s.spaeter.is_some() {
                    p.push(Punkt::neu(zeichen::SENDEN, t!("Doch gleich senden"), "", Tun::Spaeter(None)));
                }
                self.menue_auf(window.mouse_position() + point(px(0.), px(36.)), p, window, cx);
            }
            Tun::Quittung => {
                if let Some(s) = &mut self.schreiben {
                    s.quittung = !s.quittung;
                }
                cx.notify();
            }
            Tun::Spaeter(wann) => {
                let felder = wann.map(|(t, m)| {
                    [eingabe(t!("Senden am"), &t.to_string(), "", window, cx), eingabe(t!("Senden um"), &uhr(m), "", window, cx)]
                });
                if let Some(s) = &mut self.schreiben {
                    s.spaeter = felder;
                }
                cx.notify();
            }
            Tun::Junk(ja) => {
                let n = self.postfach.als_junk(&gewaehlt, ja);
                self.geaendert(cx);
                let text = match (ja, n) {
                    (_, 0) => return self.melden(t!("Dafür gibt es hier keinen Junk-Ordner."), false, cx),
                    (true, _) => t!("Liegt im Junk-Ordner. Weitere Mails von dort kommen auch dorthin."),
                    (false, _) => t!("Liegt wieder im Posteingang. Der Absender ist nicht mehr gesperrt."),
                };
                self.melden(text, true, cx);
            }
            Tun::BausteinWahl => {
                let namen = self.bausteine.iter().enumerate();
                let mut p: Vec<_> =
                    namen.map(|(i, (n, _))| Punkt::neu(zeichen::SPRECHEN, n.clone(), "", Tun::Baustein(i))).collect();
                let auswahl = self.schreiben.as_ref().is_some_and(|s| !s.text.read(cx).selected_range().is_empty());
                let text = if auswahl { t!("Auswahl als Baustein merken") } else { t!("Diesen Text als Baustein merken") };
                p.push(Punkt::neu(zeichen::NEU, text, "", Tun::BausteinMerken));
                if !self.bausteine.is_empty() {
                    p.push(Punkt::neu(zeichen::LOESCHEN, t!("Baustein löschen …"), "", Tun::BausteinWegWahl));
                }
                self.menue_auf(window.mouse_position() + point(px(0.), px(36.)), p, window, cx);
            }
            Tun::BausteinWegWahl => {
                let namen = self.bausteine.iter().enumerate();
                let p = namen.map(|(i, (n, _))| Punkt::neu(zeichen::LOESCHEN, n.clone(), "", Tun::BausteinWeg(i))).collect();
                self.menue_auf(window.mouse_position(), p, window, cx);
            }
            Tun::Baustein(i) => {
                let (Some(s), Some((_, text))) = (&self.schreiben, self.bausteine.get(i).cloned()) else { return };
                s.text.clone().update(cx, |f, cx| {
                    f.focus(window, cx);
                    f.replace(text, window, cx);
                });
            }
            Tun::BausteinMerken => {
                let Some(s) = &self.schreiben else { return };
                let f = s.text.read(cx);
                let (ganz, wahl) = (f.value(), f.selected_range());
                let text = match ganz.get(wahl).filter(|t| !t.is_empty()) {
                    Some(t) => t.to_string(),
                    None => self.ohne_signatur(s, cx),
                };
                if self.bausteine.len() >= BAUSTEINE {
                    return self.melden(t!("Mehr Bausteine passen nicht ins Menü. Lösch erst einen."), false, cx);
                }
                let mut neu = self.bausteine.clone();
                match baustein_dazu(&mut neu, &text) {
                    Some(name) => {
                        cx.emit(Bausteine(neu));
                        self.melden(tf!("Gemerkt als „{name}“."; name), false, cx);
                    }
                    None => self.melden(t!("Schreib erst etwas, das du dir merken willst."), false, cx),
                }
            }
            Tun::BausteinWeg(i) => {
                let mut neu = self.bausteine.clone();
                if i < neu.len() {
                    let (name, _) = neu.remove(i);
                    cx.emit(Bausteine(neu));
                    self.melden(tf!("„{name}“ ist gelöscht."; name), false, cx);
                }
            }
            Tun::FarbWahl => {
                let stile = self.schreiben.as_ref().map_or_else(Default::default, |s| s.gestalter.stile);
                let je = |(name, stil): (&'static str, gestalt::Stil)| {
                    let z = if stile[stil as usize] { zeichen::HAKEN } else { zeichen::LEER };
                    Punkt::neu(z, name, "", Tun::Gestalten(stil))
                };
                let p = deskpulse_kern::sprache::liste(&FARBEN.map(|(n, s)| (s, n)))
                    .into_iter()
                    .map(|(s, n)| (n, s))
                    .map(je)
                    .collect();
                // Unter dem Knopf, sonst verdeckt dessen Hinweis den ersten Punkt.
                self.menue_auf(window.mouse_position() + point(px(0.), px(36.)), p, window, cx);
            }
            Tun::VonWahl => {
                let jetzt = self.schreiben.as_ref().map_or(0, |s| s.konto);
                let konten = self.postfach.konten.iter().enumerate();
                let p = konten.map(|(i, k)| {
                    Punkt::neu(zeichen::EINGANG, k.adresse.clone(), if i == jetzt { t!("Jetzt") } else { "" }, Tun::Von(i))
                });
                let (p, ort) = (p.collect(), window.mouse_position());
                self.menue_auf(point(ort.x, ort.y.max(px(84.))), p, window, cx);
            }
            Tun::Von(i) => {
                self.absender_wechseln(i, window, cx);
            }
            Tun::SignaturWahl => {
                let Some(s) = &self.schreiben else { return };
                let jetzt = self.signatur_ort(s, cx).map(|(_, nr)| nr);
                let z = |an: bool| if an { zeichen::HAKEN } else { zeichen::LEER };
                let je = |s: &deskpulse_kern::signatur::Signatur| {
                    Punkt::neu(z(jetzt == Some(s.nr)), s.name.clone(), "", Tun::Signatur(Some(s.nr)))
                };
                let mut p: Vec<_> = self.signaturen.liste.iter().map(je).collect();
                p.push(Punkt::neu(z(jetzt.is_none()), t!("Keine"), "", Tun::Signatur(None)));
                self.menue_auf(window.mouse_position() + point(px(0.), px(20.)), p, window, cx);
            }
            Tun::Signatur(nr) => self.signatur_setzen(nr, window, cx),
            Tun::SuchWahl => self.suche_wahl(window, cx),
            Tun::Suchen(art) => self.suche_eingrenzen(art, window, cx),
            Tun::SortierWahl => {
                let jetzt = self.postfach.sortierung();
                let punkt = |s: Sortierung| {
                    Punkt::neu(if s == jetzt { zeichen::HAKEN } else { zeichen::LEER }, s.name(), "", Tun::Sortieren(s))
                };
                let (mut p, ort) = (Sortierung::ALLE.map(punkt).to_vec(), window.mouse_position());
                // Nach Absender oder Betreff stünden die Mails einer Unterhaltung an der falschen Stelle.
                if jetzt == Sortierung::Neueste {
                    let an = self.postfach.unterhaltungen();
                    p.push(Punkt::neu(
                        if an { zeichen::HAKEN } else { zeichen::LEER },
                        t!("Unterhaltungen zusammen"),
                        "",
                        Tun::Unterhaltungen,
                    ));
                }
                // Unter dem Knopf, sonst verdeckt dessen Hinweis den ersten Punkt.
                self.menue_auf(point(ort.x, ort.y.max(px(84.)) + px(36.)), p, window, cx);
            }
            Tun::Sortieren(nach) => {
                if nach != self.postfach.sortierung() {
                    self.postfach.sortieren(nach);
                    cx.emit(Sortiert(nach));
                    self.sicht = Geladen::default();
                    self.mehr(cx);
                    self.geaendert(cx);
                    self.liste.scroll_to_item(0, ScrollStrategy::Top);
                }
            }
            Tun::Unterhaltungen => cx.emit(Unterhaltungen(!self.postfach.unterhaltungen())),
            Tun::Adressbuch => self.adressbuch_oeffnen(window, cx),
            Tun::AlsAnhang => self.als_anhang(cx),
            Tun::Drucken => self.drucken(window, cx),
            Tun::Drucker(_) => {}
            // Die Zwischenablage gehört dem Menschen am PC, nicht dem virtuellen Nutzer.
            Tun::TextKopieren if draussen::gesperrt() => {}
            Tun::TextKopieren => window.dispatch_action(Box::new(Copy), cx),
            Tun::TextMarkieren => window.dispatch_action(Box::new(SelectAll), cx),
            Tun::Zusagen(z) => self.zusagen(z, cx),
            Tun::AlleGelesen(i) => self.holen(Auftrag::OrdnerAendern(i, OrdnerTat::AlleGelesen)),
            Tun::OrdnerLeeren(i) => {
                let Some(o) = self.postfach.ordner(i) else { return };
                let text = tf!("Alles in „{}“ endgültig löschen{}", o.name, fuer_alle(self.postfach.geteilt(i)));
                let ort = window.mouse_position();
                let p = vec![Punkt::neu(zeichen::LOESCHEN, text, t!("Eingabe"), Tun::OrdnerLeer(i))];
                self.menue_auf(point(ort.x, ort.y.max(px(84.))), p, window, cx);
            }
            Tun::OrdnerLeer(i) => {
                self.holen(Auftrag::OrdnerAendern(i, OrdnerTat::Leeren));
                self.melden(t!("Wird geleert."), false, cx);
            }
            Tun::OrdnerNeu(unter) => self.ordner_anfangen(unter, false, window, cx),
            Tun::OrdnerUmbenennen(a) => self.ordner_anfangen(a, true, window, cx),
            Tun::OrdnerLoeschen(i) => self.ordner_loeschen_fragen(i, window, cx),
            Tun::OrdnerWeg(i) => {
                let konto = self.postfach.ordner(i).map_or(0, |o| o.konto);
                let ziel = self.postfach.finden(konto, Ablage::Geloescht).filter(|_| !self.postfach.in_geloescht(i));
                self.holen(Auftrag::OrdnerAendern(i, OrdnerTat::Loeschen(ziel)));
                self.melden(t!("Wird gelöscht."), false, cx);
            }
            Tun::KategorieWahl => {
                let ort = window.mouse_position();
                self.kategorie_menue(point(ort.x, ort.y.max(px(84.))), window, cx);
            }
            Tun::Kategorie(k, an) => {
                self.postfach.kategorisieren(&gewaehlt, k, an);
                self.geaendert(cx);
            }
            Tun::KategorienWeg => {
                let alle: Vec<String> = self.gewaehlte().flat_map(|m| m.kategorien.clone()).collect();
                for k in alle {
                    self.postfach.kategorisieren(&gewaehlt, Kategorie::neu(&k), false);
                }
                self.geaendert(cx);
            }
            Tun::Loeschen if !gewaehlt.is_empty() && gewaehlt.iter().all(|&i| self.postfach.ist_geloescht(i)) => {
                let text = match gewaehlt.len() {
                    1 => t!("Endgültig löschen").to_string(),
                    n => tf!("{n} Mails endgültig löschen"; n),
                };
                let text = text + &fuer_alle(self.postfach.geteilte_mails(&gewaehlt));
                let p = vec![Punkt::neu(zeichen::LOESCHEN, text, t!("Eingabe"), Tun::Endgueltig)];
                let ort = window.mouse_position();
                self.menue_auf(point(ort.x, ort.y.max(px(84.))), p, window, cx);
            }
            Tun::Endgueltig => {
                let n = self.postfach.vernichten(&gewaehlt);
                if n > 0 {
                    self.inhalt_holen();
                    self.neue_mail(cx);
                    let text =
                        if n == 1 { t!("Endgültig gelöscht.").into() } else { tf!("{n} Mails endgültig gelöscht."; n) };
                    self.melden(text, false, cx);
                }
            }
            Tun::Loeschen | Tun::Archiv => {
                let art = if tun == Tun::Archiv { Ablage::Archiv } else { Ablage::Geloescht };
                if !self.nachfragen || gewaehlt.is_empty() {
                    return self.ablegen(art, cx);
                }
                let (z, text) = match (art, gewaehlt.len()) {
                    (Ablage::Archiv, 1) => (zeichen::ARCHIV, t!("Archivieren").to_string()),
                    (Ablage::Archiv, n) => (zeichen::ARCHIV, tf!("{n} Mails archivieren"; n)),
                    (_, 1) => (zeichen::LOESCHEN, t!("Löschen").to_string()),
                    (_, n) => (zeichen::LOESCHEN, tf!("{n} Mails löschen"; n)),
                };
                let text = text + &fuer_alle(self.postfach.geteilte_mails(&gewaehlt));
                let p = vec![Punkt::neu(z, text, t!("Eingabe"), Tun::Ablegen(art))];
                let ort = window.mouse_position();
                self.menue_auf(point(ort.x, ort.y.max(px(84.))), p, window, cx);
            }
            Tun::Ablegen(art) => self.ablegen(art, cx),
            Tun::Verschieben(ziel) => self.verschieben(&gewaehlt, ziel, cx),
            Tun::Hinueber(ziel) => {
                let mails = std::mem::take(&mut self.gezogen);
                self.verschieben(&mails, ziel, cx);
            }
            Tun::VerschiebenWohin => self.ziele_zeigen(Tun::Verschieben, window, cx),
            Tun::RegelWohin => self.ziele_zeigen(Tun::Regel, window, cx),
            Tun::Regel(ziel) => {
                let Some(von) = self.regel_fuer().map(|m| m.adresse.clone()).filter(|a| a.contains('@')) else {
                    return self.melden(
                        t!("Von der Mail fehlt noch die Adresse. Öffne sie und versuch es noch einmal."),
                        false,
                        cx,
                    );
                };
                self.holen(Auftrag::Regeln(Some(RegelTat::Neu(von, ziel))));
                self.verschieben(&gewaehlt, ziel, cx);
            }
            Tun::AuswahlAufheben => {
                self.postfach.schliessen();
                self.neue_mail(cx);
                self.fokus.focus(window, cx);
            }
            Tun::Gelesen(ja) => {
                self.postfach.gelesen_merken(ja);
                self.geaendert(cx);
            }
            Tun::Fahne => {
                // Hat schon jede eine, gehen alle weg. Sonst bekommt jede eine.
                let alle = gewaehlt.iter().filter_map(|&i| self.postfach.mail(i)).all(|m| m.fahne != Fahne::Keine);
                self.fahne_setzen(&gewaehlt, if alle { Fahne::Keine } else { Fahne::Offen(Some(self.heute())) }, cx);
            }
            Tun::FahneSetzen(f) => self.fahne_setzen(&gewaehlt, f, cx),
            Tun::FahneWahl => {
                let ort = window.mouse_position();
                self.fahne_menue(point(ort.x, ort.y.max(px(84.))), window, cx);
            }
            Tun::AnhangOeffnen(i) => self.anhang_oeffnen(i, cx),
            Tun::AnhangSpeichern(i) => {
                if let Some(a) = self.anhang(i).cloned() {
                    self.anhaenge_speichern(vec![a], cx);
                }
            }
            Tun::AlleSpeichern => {
                let alle = self.postfach.offene().map_or(vec![], |m| m.anhaenge.clone());
                self.anhaenge_speichern(alle, cx);
            }
            Tun::Zurueckholen => {
                // Steht unten „Rückgängig“ für etwas in der Liste, gilt es dafür.
                let liste = self.meldung.as_ref().is_some_and(|(_, z)| *z);
                if !liste && !self.bedenkzeit.is_empty() && !(self.zuletzt_verworfen && !self.verworfen.is_empty()) {
                    self.senden_zurueck(window, cx);
                } else if !liste && !self.verworfen.is_empty() {
                    self.verworfen_zurueck(window, cx);
                } else if self.postfach.zurueckholen() {
                    // Der Knopf „Rückgängig“ ist gleich weg, der Fokus soll nicht mit ihm gehen.
                    self.fokus.focus(window, cx);
                    self.geaendert(cx);
                    self.melden(t!("Zurückgeholt."), false, cx);
                }
            }
            Tun::Posteingang => {
                let konto = self.postfach.ordner(self.postfach.offener()).map_or(0, |o| o.konto);
                if let Some(i) = self.postfach.finden(konto, Ablage::Eingang) {
                    self.ordner_oeffnen(i, window, cx);
                    self.fokus.focus(window, cx);
                }
            }
        }
    }

    fn heute(&self) -> deskpulse_kern::datum::Datum {
        self.jetzt().0
    }

    fn fahne_setzen(&mut self, mails: &[usize], f: Fahne, cx: &mut Context<Self>) {
        self.postfach.kennzeichnen(mails, f);
        self.geaendert(cx);
    }

    fn fahne_menue(&mut self, ort: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let fahnen: Vec<Fahne> = self.gewaehlte().map(|m| m.fahne).collect();
        if fahnen.is_empty() {
            return;
        }
        let heute = self.heute();
        let freitag = heute.montag() + 4;
        let bis = |text: &'static str, tag| Punkt::neu(zeichen::FAHNE_VOLL, text, "", Tun::FahneSetzen(Fahne::Offen(tag)));
        let mut p = vec![bis(t!("Heute"), Some(heute)), bis(t!("Morgen"), Some(heute + 1))];
        if freitag > heute + 1 {
            p.push(bis(t!("Diese Woche"), Some(freitag)));
        }
        p.push(bis(t!("Nächste Woche"), Some(freitag + 7)));
        p.push(bis(t!("Kein Datum"), None));
        if fahnen.iter().any(|f| matches!(f, Fahne::Offen(_))) {
            p.push(Punkt::neu(zeichen::HAKEN, t!("Als erledigt markieren"), "", Tun::FahneSetzen(Fahne::Erledigt)));
        }
        if fahnen.iter().any(|f| *f != Fahne::Keine) {
            p.push(Punkt::neu(zeichen::FAHNE, t!("Fahne entfernen"), "", Tun::FahneSetzen(Fahne::Keine)));
        }
        self.menue_auf(ort, p, window, cx);
    }

    fn kategoriefarbe(&self, name: &str, s: Stil) -> Hsla {
        let nummer = self.kategorien.iter().find(|(n, _)| n.to_lowercase() == name.to_lowercase()).map(|(_, f)| *f);
        s.kategorie(name, nummer)
    }

    /// Alle aus Outlook, dahinter, was nur an Mails steht. Ein Haken heißt: Jede gewählte Mail hat sie.
    fn kategorie_menue(&mut self, ort: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let s = Stil::von(cx);
        if self.gewaehlte().next().is_none() {
            return;
        }
        let mut namen: Vec<String> = self.kategorien.iter().map(|(n, _)| n.clone()).collect();
        for k in self.postfach.benutzte_kategorien() {
            if !Kategorie::neu(&k).in_liste(&namen) {
                namen.push(k);
            }
        }
        if namen.is_empty() {
            return self.melden(
                t!("Es gibt noch keine Kategorien. In den Einstellungen unter „Mails“ legst du welche an."),
                false,
                cx,
            );
        }
        let punkt = |name: &String| {
            let k = Kategorie::neu(name);
            let alle = self.gewaehlte().all(|m| k.in_liste(&m.kategorien));
            Punkt {
                farbe: Some(self.kategoriefarbe(name, s)),
                ..Punkt::neu(if alle { zeichen::HAKEN } else { zeichen::LEER }, name.clone(), "", Tun::Kategorie(k, !alle))
            }
        };
        let mut p: Vec<_> = namen.iter().map(punkt).collect();
        if self.gewaehlte().any(|m| !m.kategorien.is_empty()) {
            p.push(Punkt::neu(zeichen::WEG, t!("Alle entfernen"), "", Tun::KategorienWeg));
        }
        self.menue_auf(ort, p, window, cx);
    }

    /// Bis wann eine Mail nachverfolgt wird, als Satz. Dahinter, ob es überfällig ist.
    fn nachverfolgen(&self, f: Fahne) -> Option<(String, bool)> {
        let heute = self.heute();
        match f {
            Fahne::Keine => None,
            Fahne::Erledigt => Some((t!("Erledigt").into(), false)),
            Fahne::Offen(None) => Some((t!("Nachverfolgen").into(), false)),
            Fahne::Offen(Some(t)) if t < heute => Some((tf!("Überfällig seit {t}"; t), true)),
            Fahne::Offen(Some(t)) if t == heute => Some((t!("Nachverfolgen bis heute").into(), false)),
            Fahne::Offen(Some(t)) if t == heute + 1 => Some((t!("Nachverfolgen bis morgen").into(), false)),
            Fahne::Offen(Some(t)) => Some((tf!("Nachverfolgen bis {}, {t}", wochentag(t.wochentag()); t), false)),
        }
    }

    fn gewaehlte(&self) -> impl Iterator<Item = &Mail> {
        self.postfach.ausgewaehlt().into_iter().filter_map(|i| self.postfach.mail(i))
    }

    /// Zwischen zwei Postfächern fragt die App nach: Danach fehlt die Mail im einen für alle, oder im anderen
    /// sehen sie plötzlich alle.
    fn fallen_lassen(&mut self, mails: &[usize], ziel: usize, window: &mut Window, cx: &mut Context<Self>) {
        let konto = |o: usize| self.postfach.ordner(o).map(|o| o.konto);
        let fremd = |i: &usize| self.postfach.mail(*i).is_some_and(|m| konto(m.ordner) != konto(ziel));
        if !mails.iter().any(fremd) || (self.draht.is_some() && self.stand != Stand::Da) {
            return self.verschieben(mails, ziel, cx);
        }
        let text = match (self.postfach.geteilte_mails(mails), self.postfach.geteilt(ziel)) {
            (Some(von), _) => tf!("Für alle aus „{von}“ herausnehmen"; von),
            (None, Some(nach)) => tf!("Nach „{nach}“ verschieben, alle dort sehen es"; nach),
            (None, None) => t!("In das andere Postfach verschieben").into(),
        };
        self.gezogen = mails.to_vec();
        let ort = window.mouse_position();
        let p = vec![Punkt::neu(zeichen::VERSCHIEBEN, text, t!("Eingabe"), Tun::Hinueber(ziel))];
        self.menue_auf(point(ort.x, ort.y.max(px(84.))), p, window, cx);
    }

    fn verschieben(&mut self, mails: &[usize], ziel: usize, cx: &mut Context<Self>) {
        if self.ohne.is_some() {
            return self.melden(t!(NUR_LESEN), false, cx);
        }
        // Beim Ziehen kommt das nicht aus `tun`. Solange die App verbindet, stimmen die Nummern der Ordner nicht sicher.
        if self.draht.is_some() && self.stand != Stand::Da {
            return self.melden(t!("Das geht erst, wenn die Verbindung steht."), false, cx);
        }
        let geteilt = self.postfach.geteilte_mails(mails).map(String::from);
        let n = self.postfach.verschieben(mails, ziel);
        if n > 0 {
            self.verschoben(n, ziel, geteilt, cx);
        }
    }

    fn ablegen(&mut self, art: Ablage, cx: &mut Context<Self>) {
        let mails = self.postfach.ausgewaehlt();
        if mails.is_empty() {
            return;
        }
        // Gefundene Mails können in einem anderen Postfach liegen als der offene Ordner.
        let ohne = mails.iter().filter_map(|&i| self.postfach.ordner(self.postfach.mail(i)?.ordner)).map(|o| o.konto);
        let ohne = ohne.filter(|&k| self.postfach.finden(k, art).is_none()).min();
        if let Some(k) = ohne {
            let name = if art == Ablage::Archiv { t!("Archiv") } else { t!("Gelöschte Elemente") };
            let wo = self.postfach.konten.get(k).filter(|_| k > 0);
            let wo = wo.map_or(t!("In deinem Postfach").into(), |k| tf!("In „{}“", k.name));
            return self.melden(tf!("{wo} gibt es keinen Ordner „{name}“, den du benutzen darfst."; wo, name), false, cx);
        }
        let geteilt = self.postfach.geteilte_mails(&mails).map(String::from);
        let n = self.postfach.ablegen(&mails, art);
        if n > 0 {
            let ziel = mails.iter().filter_map(|&m| self.postfach.mail(m)).map(|m| m.ordner);
            let ziel = ziel.into_iter().find(|&o| self.postfach.ordner(o).is_some_and(|o| o.art == art)).unwrap_or(0);
            self.verschoben(n, ziel, geteilt, cx);
        }
    }

    /// `geteilt` nennt das Postfach, in dem sie jetzt auch für andere nicht mehr da liegen, wo sie waren.
    fn verschoben(&mut self, n: usize, ziel: usize, geteilt: Option<String>, cx: &mut Context<Self>) {
        let name = self.postfach.ordner(ziel).map_or(String::new(), |o| o.name.clone());
        self.neue_mail(cx);
        // Die nächste Mail ist aufgegangen, ihr Text fehlt vielleicht noch.
        self.inhalt_holen();
        let text = if n == 1 {
            tf!("Verschoben nach „{name}“"; name)
        } else {
            tf!("{n} Mails nach „{name}“ verschoben"; n, name)
        };
        let text = text + &geteilt.map_or(".".into(), |g| tf!(", für alle in „{g}“."; g));
        self.melden(text, self.postfach.geht_zurueck(), cx);
    }

    /// Eine Mail, aus der sich eine Regel machen lässt. Regeln gibt es nur im eigenen Postfach.
    /// Die Adresse steht in der Liste noch nicht, sie kommt erst mit der ganzen Mail.
    fn regel_fuer(&self) -> Option<&Mail> {
        self.draht.as_ref()?;
        let mut alle = self.gewaehlte();
        let erste = alle.next()?;
        let eigen = |m: &Mail| self.postfach.ordner(m.ordner).is_some_and(|o| o.konto == 0 && o.art != Ablage::Entwuerfe);
        (eigen(erste) && alle.all(|m| eigen(m) && (&m.von, &m.adresse) == (&erste.von, &erste.adresse))).then_some(erste)
    }

    pub fn regel_da(&mut self, von: &str, ziel: usize, fehler: Option<String>, cx: &mut Context<Self>) {
        let text = match fehler {
            Some(f) => tf!("Die Regel ging nicht. {f}"; f),
            None => {
                let name = self.postfach.ordner(ziel).map_or("", |o| o.name.as_str());
                tf!("Neue Mails von {von} kommen ab jetzt nach „{name}“. Ändern kannst du das in den Einstellungen."; von, name)
            }
        };
        // „Rückgängig“ holte nur die Mail zurück, die Regel bliebe.
        self.melden(text, false, cx);
    }

    fn ziele_zeigen(&mut self, tun: fn(usize) -> Tun, window: &mut Window, cx: &mut Context<Self>) {
        let quellen: Vec<usize> = self.gewaehlte().map(|m| m.ordner).collect();
        let Some(&erster) = quellen.first() else { return };
        let konto_von = |o: usize| self.postfach.ordner(o).map_or(0, |o| o.konto);
        let konto = konto_von(erster);
        if quellen.iter().any(|&o| konto_von(o) != konto) {
            return self.melden(t!("Die Mails liegen in verschiedenen Postfächern. Verschieb sie bitte getrennt."), false, cx);
        }
        // Liegen alle im selben Ordner, steht der nicht zur Wahl.
        let hier = quellen.iter().all(|&o| o == erster).then_some(erster);
        let punkte = self
            .postfach
            .alle_ordner()
            .iter()
            .enumerate()
            .filter(|(i, o)| o.konto == konto && Some(*i) != hier && !matches!(o.art, Ablage::Entwuerfe | Ablage::Gesendet))
            .map(|(i, o)| Punkt { tiefe: o.tiefe, ..Punkt::neu(ordnerzeichen(o.art), o.name.clone(), "", tun(i)) })
            .collect();
        let ort = window.mouse_position();
        self.menue_auf(point(ort.x, ort.y.max(px(84.))), punkte, window, cx);
    }

    fn mail_menue(&mut self, ort: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let mehrere = self.postfach.mehrere().is_some();
        if self.gewaehlte().next().is_none() {
            return;
        }
        let gelesen = self.gewaehlte().all(|m| m.gelesen);
        let mut punkte = vec![
            Punkt::neu(zeichen::ANTWORT, t!("Antworten"), t!("Strg+R"), Tun::Antwort(Antwort::Absender)),
            Punkt::neu(zeichen::ALLE, t!("Allen antworten"), t!("Strg+Umschalt+R"), Tun::Antwort(Antwort::Alle)),
            Punkt::neu(zeichen::WEITER, t!("Weiterleiten"), t!("Strg+F"), Tun::Antwort(Antwort::Weiter)),
            Punkt::neu(zeichen::DRUCKEN, t!("Drucken …"), t!("Strg+P"), Tun::Drucken),
            Punkt::neu(zeichen::OEFFNEN, t!("In eigenem Fenster"), t!("Doppelklick"), Tun::EigenesFenster),
            Punkt::neu(zeichen::ANHANG, t!("Als Anhang weiterleiten"), "", Tun::AlsAnhang),
            if gelesen {
                Punkt::neu(zeichen::UNGELESEN, t!("Als ungelesen markieren"), t!("Strg+U"), Tun::Gelesen(false))
            } else {
                Punkt::neu(zeichen::GELESEN, t!("Als gelesen markieren"), t!("Strg+Q"), Tun::Gelesen(true))
            },
            Punkt::neu(zeichen::FAHNE, t!("Nachverfolgen …"), t!("Einfg"), Tun::FahneWahl),
            Punkt::neu(zeichen::KATEGORIE, t!("Kategorisieren …"), "", Tun::KategorieWahl),
            Punkt::neu(zeichen::VERSCHIEBEN, t!("Verschieben …"), t!("Strg+Umschalt+V"), Tun::VerschiebenWohin),
            Punkt::neu(zeichen::ARCHIV, t!("Archivieren"), t!("Rücktaste"), Tun::Archiv),
            if self.ist_junk() {
                Punkt::neu(zeichen::JUNK, t!("Kein Junk"), "", Tun::Junk(false))
            } else {
                Punkt::neu(zeichen::JUNK, t!("Junk, Absender sperren"), "", Tun::Junk(true))
            },
            Punkt::neu(zeichen::LOESCHEN, t!("Löschen"), t!("Entf"), Tun::Loeschen),
        ];
        // Antworten, Weiterleiten und Drucken gehen nur mit einer, angehängt auch mehrere.
        if mehrere {
            punkte.drain(..5);
        }
        if self.regel_fuer().is_some()
            && let Some(i) = punkte.iter().position(|p| p.tun == Tun::VerschiebenWohin)
        {
            punkte.insert(i + 1, Punkt::neu(zeichen::VERSCHIEBEN, t!("Immer verschieben …"), "", Tun::RegelWohin));
        }
        self.menue_auf(ort, punkte, window, cx);
    }

    /// Rechtsklick in den Text der offenen Mail. Im WebView2 steht dasselbe in `web.rs`.
    fn text_menue(&mut self, ort: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let mut punkte = vec![
            Punkt::neu(zeichen::LEER, t!("Alles markieren"), t!("Strg+A"), Tun::TextMarkieren),
            Punkt::neu(zeichen::ANTWORT, t!("Antworten"), t!("Strg+R"), Tun::Antwort(Antwort::Absender)),
            Punkt::neu(zeichen::ALLE, t!("Allen antworten"), t!("Strg+Umschalt+R"), Tun::Antwort(Antwort::Alle)),
            Punkt::neu(zeichen::WEITER, t!("Weiterleiten"), t!("Strg+F"), Tun::Antwort(Antwort::Weiter)),
            Punkt::neu(zeichen::DRUCKEN, t!("Drucken …"), t!("Strg+P"), Tun::Drucken),
        ];
        // Beim Schreiben ist es die alte Mail unter der Antwort.
        if self.schreiben.is_some() {
            punkte.truncate(1);
        }
        if !TextSelection::selected_text(window, cx).trim().is_empty() {
            punkte.insert(0, Punkt::neu(zeichen::KOPIEREN, t!("Kopieren"), t!("Strg+C"), Tun::TextKopieren));
        }
        self.menue_auf(ort, punkte, window, cx);
    }

    // Schreiben

    /// Eine Fehlermeldung als neue Mail. Wohin sie geht, trägt man selbst ein.
    pub fn bericht_schreiben(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        let e = Entwurf { konto: 0, betreff: t!("DeskPulse: Fehler").into(), text, ..self.postfach.leerer_entwurf() };
        self.schreiben_beginnen(t!("Fehler melden"), e, window, cx);
    }

    /// Aus einem Termin. An sich selbst schreibt man dabei nicht.
    pub fn an_leute_schreiben(&mut self, leute: &[Wer], titel: &str, window: &mut Window, cx: &mut Context<Self>) {
        // Woran man gerade schreibt, kommt danach wieder dran.
        self.zurueck.extend(self.schreiben.take());
        let eigene = self.eigene_adressen();
        let fremde = leute.iter().filter(|w| !eigene.iter().any(|e| e.eq_ignore_ascii_case(&w.adresse)));
        let an = fremde.map(|w| w.adresse.as_str()).collect::<Vec<_>>().join("; ");
        let e = Entwurf { an, betreff: titel.into(), ..self.postfach.leerer_entwurf() };
        self.schreiben_beginnen(t!("Neue E-Mail"), e, window, cx);
    }

    fn schreiben_beginnen(&mut self, titel: &'static str, mut e: Entwurf, window: &mut Window, cx: &mut Context<Self>) {
        self.schreiben_beenden(window, cx);
        // Rückte dabei eine wartende nach, wartet sie weiter.
        self.zurueck.extend(self.schreiben.take());
        (self.entwurf_holt, self.soll_auf, self.antwort_wartet) = (None, None, None);
        if window.viewport_size().width < px(1080.) {
            self.ordner_an = true;
        }
        self.zu_trotzdem = None;
        self.meldung = None;
        self.adressbuch_weg(cx);
        self.druck_weg(cx);
        self.link = None;
        let mut zutat = feld::Zutat { marken: e.gestalt.clone(), links: e.links.clone(), signatur: None };
        let mut unterschrift = None;
        let mut logos = vec![];
        if titel == t!("Entwurf") {
            // Ein Entwurf hat seine Signatur schon.
            zutat.signatur = self.signaturen.wo(&e.text);
            if let Some((ort, nr)) = &zutat.signatur {
                let drin = |p: &PathBuf| e.text[ort.clone()].contains(&gestalt::platzhalter(&dateiname(p)));
                let breite = |p: &PathBuf| e.breiten.iter().find(|(n, _)| *n == dateiname(p)).map(|(_, b)| *b);
                logos.extend(e.dateien.iter().filter(|p| drin(p)).map(|p| Logo { nr: *nr, breite: breite(p), pfad: p.clone() }));
                e.dateien.retain(|p| !logos.iter().any(|l| l.pfad == *p));
            }
        } else if let Some(s) = self.signaturen.von_allein(self.absender(e.konto), e.auf.is_some()) {
            let s = s.fertig();
            let (ort, davor, danach) = deskpulse_kern::signatur::platz(&e.text);
            let (text, neu) = mit_signatur(&s, davor, danach);
            zutat.anhaengen(&neu, ort.start);
            e.text.replace_range(ort, &text);
            unterschrift = Some(s);
        }
        let mut s = self.bauen(titel, e, &zutat, logos, window, cx);
        if let Some(neu) = unterschrift {
            self.logos_dazu(&mut s, &neu, cx);
        }
        s.anfang = Self::entwurf(&s, cx);
        s.fokus(window, cx);
        self.schreiben = Some(s);
        self.gleich_heraus = self.eigenes_schreiben && self.haupt.is_none();
        cx.notify();
    }

    /// Die Felder zum Schreiben, gefüllt mit diesem Entwurf. Sie gehören zu diesem Fenster.
    fn bauen(
        &mut self,
        titel: &'static str,
        mut e: Entwurf,
        zutat: &feld::Zutat,
        logos: Vec<Logo>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Schreiben {
        let an = [
            eingabe(t!("An"), &e.an, t!("Name oder Mailadresse"), window, cx),
            eingabe(t!("Cc"), &e.cc, "", window, cx),
            eingabe(t!("Bcc"), &e.bcc, "", window, cx),
        ];
        let abos = (0..an.len())
            .map(|i| {
                cx.subscribe_in(&an[i], window, move |this, feld, ereignis, window, cx| match ereignis {
                    InputEvent::Change => {
                        // „Weber, Ja“ findet auch, wer als „Jana Weber“ dasteht.
                        let text = getippt(&feld.read(cx).value()).replace(',', " ");
                        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
                        this.vorschlagen(i, text, window, cx);
                    }
                    InputEvent::PressEnter { .. } => {
                        // Wer schneller tippt, als das Adressbuch antwortet, meint nicht mehr den, der noch dasteht.
                        let v = this.schreiben.as_ref().and_then(|s| s.vorschlag.as_ref());
                        if let Some(wahl) = v.filter(|v| v.feld == i && v.zu == v.text).map(|v| v.wahl) {
                            this.vorschlag_nehmen(wahl, window, cx);
                        }
                    }
                    _ => {}
                })
            })
            .collect();
        let betreff = eingabe(t!("Betreff"), &e.betreff, t!("Worum geht es?"), window, cx);
        let text = cx.new(|cx| {
            // Ohne die Pause wäre alles Getippte ein einziger Schritt, und Strg+Z nähme den ganzen Text weg.
            let pause = Duration::from_millis(800);
            let mut t = TextareaState::new(window, cx).undo_group_interval(pause).default_value(e.text.clone());
            t.set_accessibility(InputAccessibility::new(Some(Role::MultilineTextInput)).with_label(Some(t!("Text").into())));
            feld::mit_menue(&mut t, cx);
            feld::zutat_setzen(&mut t, zutat, cx);
            t
        });
        let mut abos: Vec<Subscription> = abos;
        abos.push(cx.subscribe_in(&text, window, |this, feld, e: &InputEditsEvent, window, cx| {
            this.getippt(feld, e, window, cx);
        }));
        abos.push(cx.observe(&text, |this, feld, cx| this.stile_zeigen(&feld, cx)));
        feld::namen_dazu(self.postfach.leute(), cx);
        feld::pruefen(&betreff, cx);
        feld::pruefen(&text, cx);
        // Ist die Zeit schon vorbei, geht sie beim nächsten Senden gleich hinaus.
        e.spaeter = e.spaeter.filter(|z| *z > self.jetzt());
        let spaeter = e.spaeter.map(|(t, m)| {
            [eingabe(t!("Senden am"), &t.to_string(), "", window, cx), eingabe(t!("Senden um"), &uhr(m), "", window, cx)]
        });
        Schreiben {
            titel,
            konto: e.konto,
            von_weg: None,
            auf: e.auf,
            auf_id: None,
            art: e.art,
            alt: e.alt.clone(),
            an,
            bcc_an: !e.bcc.is_empty(),
            dateien: e.dateien.clone(),
            logos,
            breiten: e.breiten.clone(),
            quellen: HashMap::new(),
            packt: 0,
            wichtig: e.wichtig,
            quittung: e.quittung,
            spaeter,
            vorschlag: None,
            _abos: abos,
            _warten: Task::ready(()),
            betreff,
            text,
            gestalter: Default::default(),
            anfang: Entwurf::default(),
            fehler: None,
            gescheitert: false,
            gefragt: None,
            alte_auf: None,
            alte_text: Default::default(),
            geprueft_fuer: None,
        }
    }

    // Im eigenen Fenster schreiben

    /// Nimmt die offene Mail aus diesem Fenster, mit allem, was dazugehört.
    fn umzug(&mut self, cx: &App) -> Option<Umzug> {
        let s = self.schreiben.take()?;
        let e = Self::entwurf(&s, cx);
        let geaendert = e != s.anfang || s.fehler.is_some();
        // Auf dem Server zählt die Kennung. Die Nummern gelten nur in diesem Fenster.
        let auf_id = s.auf_id.or_else(|| s.auf.and_then(|i| self.postfach.mail(i)).map(|m| m.id.clone()));
        Some(Umzug {
            titel: s.titel,
            zutat: feld::zutat(s.text.read(cx)),
            entwurf: Entwurf { auf: e.auf.filter(|_| self.draht.is_none()), dateien: s.dateien, ..e },
            zeit: s.spaeter.as_ref().map(|z| z.each_ref().map(|f| f.read(cx).value().to_string())),
            logos: s.logos,
            quellen: s.quellen,
            von_weg: s.von_weg,
            auf_id,
            // Die Rückfrage stellt sich beim nächsten Senden von selbst wieder.
            fehler: s.fehler.filter(|_| s.gefragt.is_none()),
            gescheitert: s.gescheitert,
            geaendert,
        })
    }

    fn einbauen(&mut self, u: Umzug, window: &mut Window, cx: &mut Context<Self>) -> Schreiben {
        let mut s = self.bauen(u.titel, u.entwurf, &u.zutat, u.logos, window, cx);
        (s.quellen, s.von_weg, s.auf_id, s.fehler, s.gescheitert) = (u.quellen, u.von_weg, u.auf_id, u.fehler, u.gescheitert);
        // Auch eine halb getippte Zeit kommt mit. Sonst ginge die Mail gleich hinaus.
        s.spaeter = u
            .zeit
            .map(|[tag, um]| [eingabe(t!("Senden am"), &tag, "", window, cx), eingabe(t!("Senden um"), &um, "", window, cx)]);
        s.anfang = if u.geaendert { Entwurf::default() } else { Self::entwurf(&s, cx) };
        s
    }

    /// Die offene Mail bekommt ein eigenes Fenster. Hier geht es weiter mit dem, was davor war.
    fn heraus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.gleich_heraus = false;
        let Some(s) = self.schreiben.as_mut().filter(|_| !nutzer::laeuft()) else { return };
        if s.packt > 0 {
            s.fehler = Some(t!("Das eingefügte Bild ist gleich so weit. Dann noch einmal.").into());
            return cx.notify();
        }
        let Some(u) = self.umzug(cx) else { return };
        let mut klein = self.postfach.nur_mit(u.auf_id.as_deref());
        klein.lesen = Lesen::Selbst;
        self.schreiben = self.zurueck.pop();
        self.fokus_hier(None, cx).focus(window, cx);
        self.meldung = None;
        let hier = cx.entity();
        window.defer(cx, move |window, cx| schreibfenster::oeffnen(klein, u, &hier, window, cx));
        cx.notify();
    }

    /// Macht aus dieser Seite die eines eigenen Fensters: nur Schreiben, alles andere bleibt bei `haupt`.
    pub fn einziehen(
        &mut self,
        u: Umzug,
        haupt: &Entity<Self>,
        hauptfenster: AnyWindowHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.haupt = Some((haupt.downgrade(), hauptfenster));
        self.draht = haupt.read(cx).draht.clone();
        self.stand = if self.draht.is_some() { Stand::Da } else { Stand::Demo };
        let h = haupt.read(cx);
        (self.signaturen, self.bausteine, self.anhang_pruefen) = (h.signaturen.clone(), h.bausteine.clone(), h.anhang_pruefen);
        let s = self.einbauen(u, window, cx);
        s.fokus(window, cx);
        self.schreiben = Some(s);
        let (ich, dieses) = (cx.entity(), window.window_handle());
        haupt.update(cx, |h, _| h.fenster.push((dieses, ich)));
        self.alte_nachziehen(cx);
        cx.notify();
    }

    /// Die Mail unter der Antwort war beim Umzug vielleicht noch unterwegs.
    pub fn alte_nachziehen(&mut self, cx: &mut Context<Self>) {
        let Some((h, _)) = &self.haupt else { return };
        let Some(id) = self.schreiben.as_ref().and_then(|s| s.auf_id.clone()) else { return };
        if self.postfach.mail_mit(&id).is_none_or(|m| !matches!(m.inhalt, Inhalt::Fehlt)) {
            return;
        }
        let da = h.upgrade().and_then(|h| h.read(cx).postfach.mail_mit(&id).map(|m| m.inhalt.clone()));
        if let Some(inhalt) = da.filter(|i| !matches!(i, Inhalt::Fehlt)) {
            self.postfach.fuellen(&id, |m| m.inhalt = inhalt);
            cx.notify();
        }
    }

    /// Aus dem eigenen Fenster zurück an die Seite, die sendet und sichert. Das Fenster geht dabei zu.
    fn abgeben(&mut self, ende: Ende, window: &mut Window, cx: &mut Context<Self>) {
        let Some((haupt, fenster)) = self.haupt.clone() else { return };
        if let Some(s) = self.schreiben.as_mut().filter(|s| s.packt > 0) {
            s.fehler = Some(t!("Das eingefügte Bild ist gleich so weit. Dann noch einmal.").into());
            return cx.notify();
        }
        let Some(u) = self.umzug(cx) else { return };
        let ich = cx.entity();
        window.defer(cx, move |window, cx| {
            let _ = fenster.update(cx, |_, window, cx| haupt.update(cx, |h, cx| h.uebernehmen(u, ende, &ich, window, cx)));
            window.remove_window();
        });
        cx.notify();
    }

    fn uebernehmen(&mut self, u: Umzug, ende: Ende, von: &Entity<Self>, window: &mut Window, cx: &mut Context<Self>) {
        self.fenster.retain(|(_, f)| f != von);
        let geaendert = u.geaendert;
        let mut s = self.einbauen(u, window, cx);
        match ende {
            Ende::Senden if self.draht.is_some() => return self.mit_bedenkzeit(s, cx),
            Ende::Senden => match self.postfach.senden(Self::entwurf(&s, cx), uhr(demo::JETZT)) {
                Ok(()) => {
                    self.geaendert(cx);
                    return self.melden(t!(NUR_PROBE), false, cx);
                }
                Err(f) => s.fehler = Some(f),
            },
            Ende::Sichern => {
                if geaendert && self.draht.is_some() {
                    self.losschicken(s, false, cx);
                } else if geaendert && self.postfach.entwurf_sichern(Self::entwurf(&s, cx), uhr(demo::JETZT)).is_ok() {
                    self.melden(t!("Unter „Entwürfe“ gesichert."), false, cx);
                }
                return self.geaendert(cx);
            }
            Ende::Verwerfen => return self.wegwerfen(s, cx),
            Ende::Zurueck => {}
        }
        self.hereinholen(s, window, cx);
        self.herzeigen = !draussen::gesperrt();
        window.dispatch_action(Box::new(Bereich(1)), cx);
    }

    /// Ihr eigenes Fenster ging nicht auf.
    pub fn doch_hier(&mut self, u: Umzug, window: &mut Window, cx: &mut Context<Self>) {
        let s = self.einbauen(u, window, cx);
        self.hereinholen(s, window, cx);
        self.melden(t!("Das eigene Fenster ging nicht auf."), false, cx);
    }

    /// Diese Mail ist jetzt offen. Was es bisher war, kommt danach dran.
    fn hereinholen(&mut self, s: Schreiben, window: &mut Window, cx: &mut Context<Self>) {
        self.zurueck.extend(self.schreiben.take());
        self.adressbuch_weg(cx);
        self.druck_weg(cx);
        s.text.focus_handle(cx).focus(window, cx);
        self.schreiben = Some(s);
        cx.notify();
    }

    /// Beim Schließen der App: Was in eigenen Fenstern steht, geht denselben Weg wie das hier Angefangene.
    fn einsammeln(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let alle = std::mem::take(&mut self.fenster);
        let da = !alle.is_empty();
        for (fenster, f) in alle {
            if let Some(u) = f.update(cx, |f, cx| f.umzug(cx)) {
                let s = self.einbauen(u, window, cx);
                self.zurueck.extend(self.schreiben.replace(s));
            }
            cx.defer(move |cx| drop(fenster.update(cx, |_, window, _| window.remove_window())));
        }
        da
    }

    /// Geänderte Einstellungen gelten auch dort, wo gerade in einem eigenen Fenster geschrieben wird.
    pub fn fenster_nachziehen(&self, cx: &mut Context<Self>) {
        for (_, f) in &self.fenster {
            f.update(cx, |f, cx| {
                (f.signaturen, f.bausteine) = (self.signaturen.clone(), self.bausteine.clone());
                f.anhang_pruefen = self.anhang_pruefen;
                cx.notify();
            });
        }
    }

    /// Wie das eigene Fenster heißt. Nichts, wenn die Mail schon unterwegs ins Hauptfenster ist.
    pub fn fenstertitel(&self, cx: &App) -> Option<SharedString> {
        let s = self.schreiben.as_ref()?;
        let betreff = s.betreff.read(cx).value();
        Some(if betreff.trim().is_empty() { s.titel.into() } else { betreff })
    }

    /// Von jetzt an liegt Angefangenes auch in dieser Datei.
    pub fn sichern_in(&mut self, datei: PathBuf) {
        let (s, da) = Sicherung::oeffnen(datei);
        (self.sicherung, self.wiedergefunden) = (Some(s), da);
    }

    /// Hält fest, woran gerade jemand schreibt. Ist nichts mehr offen, verschwindet die Datei.
    pub fn angefangenes_sichern(&mut self, cx: &mut Context<Self>) {
        if self.sicherung.is_none() {
            return;
        }
        let offen = self.schreiben.iter().filter(|s| Self::entwurf(s, cx) != s.anfang || s.fehler.is_some());
        let offen = offen.chain(&self.zurueck).chain(self.bedenkzeit.iter().map(|(_, s, _)| s));
        let offen = offen.chain(self.unterwegs.iter().map(|(_, s)| s)).map(|s| self.festhalten(s, cx));
        let woanders = self.fenster.iter().filter_map(|(_, f)| {
            let f = f.read(cx);
            let s = f.schreiben.as_ref().filter(|s| Self::entwurf(s, cx) != s.anfang || s.fehler.is_some())?;
            Some(f.festhalten(s, cx))
        });
        let offen = offen.chain(woanders);
        let alle: Vec<_> = self.wiedergefunden.iter().cloned().chain(offen).collect();
        if let Some(tun) = self.sicherung.as_mut().and_then(|s| s.merken(alle)) {
            cx.background_spawn(async move { tun() }).detach();
        }
    }

    fn festhalten(&self, s: &Schreiben, cx: &App) -> Angefangen {
        let e = Self::entwurf(s, cx);
        let konto = self.postfach.konten.get(s.konto).map(|k| k.adresse.clone());
        let auf = s.auf.and_then(|i| self.postfach.mail(i)).map(|m| m.id.clone());
        Angefangen {
            von: s.von_weg.clone().or(konto),
            auf: auf.or_else(|| s.auf_id.clone()),
            entwurf: Entwurf { konto: 0, auf: None, ..e },
        }
    }

    /// Öffnet, was beim letzten Mal liegen blieb, eine nach der anderen.
    fn wieder_oeffnen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for a in std::mem::take(&mut self.wiedergefunden).into_iter().rev() {
            // Was offen ist, kommt danach dran. Sonst ginge es gleich als Entwurf zum Server.
            self.zurueck.extend(self.schreiben.take());
            let da = self.postfach.konten.iter().position(|k| Some(&k.adresse) == a.von.as_ref());
            let e = Entwurf { konto: da.unwrap_or(0), ..a.entwurf };
            self.schreiben_beginnen(t!("Entwurf"), e, window, cx);
            if let Some(s) = &mut self.schreiben {
                s.von_weg = a.von.filter(|_| da.is_none());
                s.auf_id = a.auf;
                let text = t!(
                    "DeskPulse ging zu, bevor diese Mail fertig war. Hattest du sie schon abgeschickt, sieh erst unter „Gesendete Elemente“ nach."
                );
                s.fehler = Some(text.into());
            }
            self.alte_holen();
            self.herzeigen = true;
            // Warum sie wieder da ist, soll man hier sehen.
            self.gleich_heraus = false;
        }
    }

    /// Sucht im Adressbuch nach dem, was gerade im Feld getippt wird.
    fn vorschlagen(&mut self, feld: usize, text: String, window: &mut Window, cx: &mut Context<Self>) {
        let echt = self.draht.is_some();
        let Some(s) = &mut self.schreiben else { return };
        cx.notify();
        s._warten = Task::ready(());
        // Ein einzelner Buchstabe passt auf fast alle, und eine fertige Adresse braucht keinen Vorschlag.
        if text.chars().count() < 2 || text.contains('@') {
            s.vorschlag = None;
            return;
        }
        if !echt {
            let leute = demo::leute(&text).into_iter().take(VORSCHLAEGE).map(|(name, adresse)| Person {
                name: name.into(),
                adresse: adresse.into(),
                abteilung: String::new(),
                telefon: String::new(),
            });
            s.vorschlag = Some(Vorschlag { feld, zu: text.clone(), text, leute: leute.collect(), wahl: 0 });
            return;
        }
        // Bis die Antwort kommt, bleiben die alten stehen, sonst flackert es bei jedem Buchstaben.
        let (leute, zu) = s.vorschlag.take().filter(|v| v.feld == feld).map_or_else(Default::default, |v| (v.leute, v.zu));
        s.vorschlag = Some(Vorschlag { feld, text: text.clone(), leute, zu, wahl: 0 });
        s._warten = cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(250)).await;
            let _ = this.update_in(cx, |this, _, _| this.holen(Auftrag::Leute(text)));
        });
    }

    /// Pfeil hoch oder runter im Adressfeld. Sagt, ob dort Vorschläge stehen.
    fn vorschlag_pfeil(&mut self, runter: bool, window: &Window, cx: &mut Context<Self>) -> bool {
        let Some(s) = &mut self.schreiben else { return false };
        let Some(v) = s.vorschlag.as_mut().filter(|v| !v.leute.is_empty()) else { return false };
        if !s.an[v.feld].focus_handle(cx).is_focused(window) {
            return false;
        }
        v.wahl = pfeil(v.wahl, runter, v.leute.len());
        cx.notify();
        true
    }

    fn vorschlag_nehmen(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(s) = &mut self.schreiben else { return };
        let Some(v) = s.vorschlag.take() else { return };
        if let Some(p) = v.leute.get(i) {
            let feld = s.an[v.feld].clone();
            feld.update(cx, |f, cx| {
                let neu = einsetzen(&f.value(), &p.adresse);
                f.set_value(neu, window, cx);
                f.focus(window, cx);
            });
        }
        cx.notify();
    }

    /// Hängt Dateien an die Mail, die gerade offen ist. Ist keine offen, beginnt eine neue.
    fn dateien_fallen(&mut self, neue: &[PathBuf], window: &mut Window, cx: &mut Context<Self>) {
        if self.schreiben.is_none() {
            self.tun(Tun::Neu, window, cx);
        }
        self.dateien_dazu(neue, cx);
    }

    fn dateien_dazu(&mut self, neue: &[PathBuf], cx: &mut Context<Self>) {
        let Some(s) = &mut self.schreiben else { return };
        let groesse = |d: &PathBuf| std::fs::metadata(d).map_or(0, |m| m.len() as usize);
        // Was gleich durch eine neue Fassung ersetzt wird, zählt nicht mit.
        let alt = |p: &&PathBuf| neue.contains(p) || s.quellen.get(*p).is_some_and(|q| neue.contains(q));
        let mut summe: usize = s.dateien.iter().filter(|p| !alt(p)).map(groesse).sum();
        s.fehler = None;
        for d in neue {
            let name = dateiname(d);
            let klage = match std::fs::metadata(d) {
                Err(_) => Some(tf!("„{name}“ lässt sich nicht lesen."; name)),
                Ok(m) if m.is_dir() => Some(tf!("„{name}“ ist ein Ordner. Pack ihn vorher in eine Zip-Datei."; name)),
                Ok(m) if summe + m.len() as usize > MAIL_GROESSE => {
                    Some(tf!("„{name}“ passt nicht mehr dazu. Mehr als 25 MB nimmt kaum ein Mailserver an."; name))
                }
                Ok(m) => {
                    summe += m.len() as usize;
                    None
                }
            };
            if klage.is_some() {
                s.fehler = klage;
                continue;
            }
            // Dieselbe Datei noch einmal ist eine neue Fassung davon.
            s.dateien.retain(|p| p != d && s.quellen.get(p) != Some(d));
            s.dateien.push(d.clone());
            let quelle = d.clone();
            let kopie = cx.background_spawn(async move { datei::mitnehmen(&quelle) });
            let quelle = d.clone();
            cx.spawn(async move |this, cx| {
                let kopie = kopie.await;
                let _ = this.update(cx, |this, cx| this.mitgenommen(quelle, kopie.ok(), cx));
            })
            .detach();
        }
        cx.notify();
    }

    /// Die Datei ist festgehalten. Ging das nicht, liest sie das Senden noch einmal und sagt es dann.
    fn mitgenommen(&mut self, quelle: PathBuf, kopie: Option<PathBuf>, cx: &mut Context<Self>) {
        let offen = self.schreiben.iter_mut().chain(self.bedenkzeit.iter_mut().map(|(_, s, _)| s)).chain(&mut self.zurueck);
        let stelle = offen.chain(&mut self.verworfen).find(|s| s.dateien.contains(&quelle));
        match (stelle, kopie) {
            (Some(s), Some(k)) => {
                s.dateien.iter_mut().filter(|p| **p == quelle).for_each(|p| *p = k.clone());
                s.quellen.insert(k, quelle);
            }
            (Some(s), None) => {
                s.fehler = Some(tf!("„{}“ lässt sich nicht lesen. Ist sie woanders noch offen?", dateiname(&quelle)))
            }
            (None, Some(k)) => datei::kopie_weg(&k),
            (None, None) => {}
        }
        cx.notify();
    }

    /// Kopierte Dateien hängt Einfügen an. Ein Bild kommt in den Text, wenn man gerade dort schreibt.
    fn einfuegen(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let bild = match datei::kopiert(cx) {
            Some(datei::Kopiert::Bild(b)) => b,
            Some(datei::Kopiert::Dateien(d)) => {
                self.dateien_dazu(&d, cx);
                return true;
            }
            None => return false,
        };
        // Eine große Aufnahme zu packen dauert, so lange soll das Tippen nicht stehen.
        let Some(s) = &mut self.schreiben else { return true };
        let im_text = s.text.focus_handle(cx).is_focused(window);
        let nummer = (s.packt..).find(|n| {
            let name = html::bildname(*n, "");
            let text = s.text.read(cx).value();
            !text.contains(&format!("[{name}")) && !s.dateien.iter().any(|d| dateiname(d).starts_with(&name))
        });
        let name = html::bildname(nummer.unwrap_or(0), "png");
        let fertig = cx.background_spawn(async move { datei::bild_ablegen(&bild, &name) });
        s.packt += 1;
        let wer = s.text.entity_id();
        cx.spawn_in(window, async move |this, cx| {
            let fertig = fertig.await;
            let _ = this.update_in(cx, |this, window, cx| {
                let alle = this.schreiben.iter_mut().chain(&mut this.zurueck).chain(&mut this.verworfen);
                let mail = alle.chain(this.bedenkzeit.iter_mut().map(|(_, s, _)| s)).find(|s| s.text.entity_id() == wer);
                match (fertig, mail) {
                    (Ok(p), Some(s)) => {
                        s.packt -= 1;
                        s.fehler = None;
                        s.quellen.insert(p.clone(), p.clone());
                        if im_text {
                            let platz = gestalt::platzhalter(&dateiname(&p));
                            s.text.clone().update(cx, |f, cx| f.replace(platz, window, cx));
                        }
                        s.dateien.push(p);
                        cx.notify();
                    }
                    (Ok(p), None) => {
                        datei::kopie_weg(&p);
                        this.melden(t!("Das eingefügte Bild fehlt im Entwurf, es war noch nicht fertig."), false, cx);
                    }
                    (Err(_), s) => {
                        if let Some(s) = s {
                            s.packt -= 1;
                        }
                        this.melden(t!("Dieses Bild lässt sich nicht einfügen."), false, cx);
                    }
                }
            });
        })
        .detach();
        true
    }

    fn dateien_waehlen(&mut self, cx: &mut Context<Self>) {
        let frage = draussen::waehlen(PathPromptOptions { files: true, directories: false, multiple: true, prompt: None }, cx);
        cx.spawn(async move |this, cx| {
            if let Some(neue) = frage.await {
                let _ = this.update(cx, |this, cx| this.dateien_dazu(&neue, cx));
            }
        })
        .detach();
    }

    /// Die Bedenkzeit ist um.
    fn abgehen(&mut self, n: usize, cx: &mut Context<Self>) {
        let Some(i) = self.bedenkzeit.iter().position(|(m, ..)| *m == n) else { return };
        let (_, mut s, warten) = self.bedenkzeit.remove(i);
        // Das läuft vielleicht gerade darin.
        warten.detach();
        let Some(v) = &s.von_weg else { return self.losschicken(s, true, cx) };
        s.fehler = Some(tf!("Nicht gesendet. „{v}“ ist gerade nicht erreichbar. Prüf, von wem die Mail kommen soll."; v));
        s.gescheitert = true;
        self.melden(t!("Nicht gesendet."), false, cx);
        if self.schreiben.is_none() {
            self.adressbuch_weg(cx);
            self.druck_weg(cx);
            self.schreiben = Some(s);
        } else {
            self.zurueck.push(s);
        }
    }

    /// Holt die zuletzt abgeschickte Mail wieder ins Schreiben. Was dort gerade offen ist, kommt danach dran.
    fn senden_zurueck(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((_, s, _)) = self.bedenkzeit.pop() else { return };
        protokoll::notiz("Mails", "Senden zurückgeholt");
        self.zu_trotzdem = None;
        self.hereinholen(s, window, cx);
        self.melden(t!("Zurückgeholt, nichts ging hinaus."), false, cx);
    }

    /// Gibt eine Mail an den Faden, der mit dem Server spricht. Bis der antwortet, bleibt sie im Speicher.
    fn losschicken(&mut self, s: Schreiben, senden: bool, cx: &mut Context<Self>) {
        let e = Self::entwurf(&s, cx);
        // Zum Sichern darf eine Adresse auch halb fertig sein, die bleibt dann weg.
        let liste = |t: &str| empfaenger(t).unwrap_or_else(|_| fertige_empfaenger(t));
        let mail = Ausgang {
            an: liste(&e.an),
            cc: liste(&e.cc),
            bcc: liste(&e.bcc),
            betreff: e.betreff,
            text: e.text,
            gestalt: e.gestalt,
            links: e.links,
            breiten: e.breiten,
            wichtig: e.wichtig,
            quittung: s.quittung,
            spaeter: self.spaeter(&s, cx).ok().flatten().map(|(t, m)| zeit::Zeit::neu(t, m)),
            dateien: vec![],
            auf: None,
            alt: e.alt,
            postfach: if e.konto > 0 { self.postfach.konten.get(e.konto).map(|k| k.adresse.clone()) } else { None },
            absender: s.von_weg.clone().filter(|_| !senden),
        };
        let auf = e.auf.and_then(|i| self.postfach.mail(i)).map(|m| m.id.clone()).or_else(|| s.auf_id.clone()).zip(e.art);
        self.nummer += 1;
        self.holen(Auftrag::Hinaus(Box::new(Post { nummer: self.nummer, senden, mail, auf, dateien: e.dateien })));
        self.unterwegs.push((self.nummer, s));
        self.melden(if senden { t!("Wird gesendet.") } else { t!("Der Entwurf wird gesichert.") }, false, cx);
    }

    pub fn hinaus_da(&mut self, nummer: usize, senden: bool, erg: Result<(), String>, cx: &mut Context<Self>) {
        crate::mess::notiz(if senden { "gesendet" } else { "entwurf" }, usize::from(erg.is_ok()));
        let Some(i) = self.unterwegs.iter().position(|(n, _)| *n == nummer) else { return };
        let (_, mut s) = self.unterwegs.remove(i);
        match erg {
            Ok(()) => {
                if s.gescheitert && !senden {
                    let betreff = s.betreff.read(cx).value().trim().to_string();
                    self.liegt = Some(if betreff.is_empty() { t!("Ohne Betreff").into() } else { betreff });
                    self.meldung = None;
                    cx.notify();
                } else if let Some(z) = self.spaeter(&s, cx).ok().flatten().filter(|_| senden) {
                    let text = tf!("Geht am {} hinaus. Bis dahin liegt sie unter „Entwürfe“.", zeitpunkt(z));
                    self.melden(text, false, cx);
                } else {
                    let text = match (senden, s.spaeter.is_some()) {
                        (true, _) => t!("Gesendet."),
                        (_, true) => t!("Unter „Entwürfe“ gesichert. Zur geplanten Zeit geht sie erst nach „Senden“ hinaus."),
                        _ => t!("Unter „Entwürfe“ gesichert."),
                    };
                    self.melden(text, false, cx);
                }
                s.quellen.keys().for_each(|d| datei::kopie_weg(d));
                self.nachsehen(cx);
            }
            Err(f) => {
                let wartete = self.zumachen.take().is_some();
                let schloss = wartete && !senden;
                self.herzeigen |= wartete;
                self.zu_trotzdem = schloss.then(Instant::now).or(self.zu_trotzdem);
                s.gescheitert |= senden;
                let ungewiss = senden && f == deskpulse_konto::domino::vielleicht_gesendet();
                let was = if ungewiss {
                    t!("Vielleicht gesendet.")
                } else if senden {
                    t!("Nicht gesendet.")
                } else {
                    t!("Der Entwurf ließ sich nicht sichern.")
                };
                let dann =
                    if schloss { t!(" Schließt du DeskPulse trotzdem, geht er beim nächsten Start wieder auf.") } else { "" };
                s.fehler = Some(if ungewiss { f } else { format!("{was} {f}{dann}") });
                self.melden(was, false, cx);
                if self.schreiben.is_none() {
                    self.adressbuch_weg(cx);
                    self.druck_weg(cx);
                    self.schreiben = Some(s);
                } else {
                    self.zurueck.push(s);
                }
            }
        }
    }

    /// Ob das Fenster zugehen darf. Angefangenes wird vorher gesichert, beim zweiten Mal geht es trotzdem zu.
    pub fn darf_zu(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.draht.is_none() {
            return true;
        }
        if self.einsammeln(window, cx) {
            // Das muss erst noch zum Server.
            (self.zumachen, self.zu_trotzdem) = (None, None);
        }
        if let Some(seit) = self.zumachen {
            // Ein Doppelklick aufs Kreuz bricht nichts ab. Antwortet der Server gar nicht, muss es trotzdem gehen.
            self.melden(t!("Wird noch gesichert. Danach schließt DeskPulse von selbst."), false, cx);
            return seit.elapsed() > Duration::from_secs(20);
        }
        if let Some(seit) = self.zu_trotzdem.filter(|z| z.elapsed() < Duration::from_secs(30))
            && self.bedenkzeit.is_empty()
            && self.unterwegs.is_empty()
        {
            return seit.elapsed() > DOPPELKLICK;
        }
        let hier_bleiben = self.bedenkzeit.iter().any(|(_, s, _)| s.von_weg.is_some());
        for n in self.bedenkzeit.iter().map(|(n, ..)| *n).collect::<Vec<_>>() {
            self.abgehen(n, cx);
        }
        // Was so nicht hinausgehen darf, soll man vor dem Schließen sehen.
        if hier_bleiben {
            self.herzeigen = true;
            return false;
        }
        // Dahinter können noch andere angefangene warten.
        while self.schreiben.is_some() {
            self.schreiben_beenden(window, cx);
        }
        // Auch Gelöschtes, Verschobenes und Termine müssen erst ankommen.
        self.zumachen = self.aendert_noch().then(Instant::now);
        if self.zumachen.is_some() && self.unterwegs.is_empty() {
            self.melden(t!("Wird noch gesichert. Danach schließt DeskPulse von selbst."), false, cx);
        }
        self.zumachen.is_none()
    }

    /// Woanders ist noch etwas angefangen. Dann schließt sich das Fenster nicht mehr von selbst.
    pub fn nicht_zu(&mut self) {
        self.zumachen = None;
    }

    fn aendert_noch(&self) -> bool {
        self.draht.as_ref().is_some_and(Draht::offen)
    }

    /// Eine Änderung ist beantwortet. Ob die App jetzt zugehen kann, weil sie nur darauf gewartet hat.
    /// `wo` ist der Satz für einen Fehler, der nicht schon bei den Mails steht.
    pub fn zu_weiter(&mut self, gut: bool, wo: Option<&'static str>, cx: &mut Context<Self>) -> bool {
        if self.zumachen.is_none() {
            return false;
        }
        if !gut {
            // Das soll jemand sehen, bevor das Fenster weg ist.
            (self.zumachen, self.herzeigen) = (None, true);
            if let Some(wo) = wo {
                self.melden(wo, false, cx);
            }
            return false;
        }
        // Inzwischen schreibt vielleicht wieder jemand.
        !self.aendert_noch() && self.zumachen.take().is_some() && !self.etwas_offen()
    }

    /// Betreff einer Mail, die nicht hinausging und um die sich noch niemand gekümmert hat.
    pub fn nicht_gesendet(&self, cx: &App) -> Option<String> {
        let woanders = self.fenster.iter().filter_map(|(_, f)| f.read(cx).schreiben.as_ref());
        let offen = self.schreiben.iter().chain(&self.zurueck).chain(woanders).find(|s| s.gescheitert);
        offen.map(|s| s.betreff.read(cx).value().trim().to_string()).or_else(|| self.liegt.clone())
    }

    /// Wann sie hinausgehen soll, wenn nicht gleich.
    fn spaeter(&self, s: &Schreiben, cx: &App) -> Result<Option<frei::Punkt>, String> {
        let Some([tag, um]) = &s.spaeter else { return Ok(None) };
        let jetzt = self.jetzt();
        let tag = Datum::lesen(&tag.read(cx).value(), jetzt.0)
            .ok_or(t!("Der Tag zum Senden passt nicht. Schreib ihn so: 28.12.2026."))?;
        let um = uhr_lesen(&um.read(cx).value()).ok_or(t!("Die Uhrzeit zum Senden passt nicht. Schreib sie so: 8:00."))?;
        if (tag, um) <= jetzt {
            return Err(t!("Die Zeit zum Senden ist schon vorbei.").into());
        }
        Ok(Some((tag, um)))
    }

    fn stile_zeigen(&mut self, feld: &Entity<TextareaState>, cx: &mut Context<Self>) {
        let Some(s) = self.schreiben.as_mut().filter(|s| s.text == *feld) else { return };
        if s.gestalter.nachsehen(feld, cx) {
            cx.notify();
        }
    }

    fn gestalten(&mut self, stil: gestalt::Stil, window: &mut Window, cx: &mut Context<Self>) {
        let Some(s) = &mut self.schreiben else { return };
        s.gestalter.gestalten(&s.text.clone(), stil, window, cx);
        cx.notify();
    }

    fn gestalt_schritt(&mut self, zurueck: bool, cx: &mut Context<Self>) -> bool {
        let Some(s) = &mut self.schreiben else { return false };
        // Vielleicht steht danach eine andere Signatur da.
        s.geprueft_fuer = None;
        cx.notify();
        s.gestalter.schritt(&s.text.clone(), zurueck, cx)
    }

    /// Aus welchem Postfach diese Mail kommt.
    fn absender(&self, konto: usize) -> &str {
        self.postfach.konten.get(konto).map_or("", |k| &k.adresse)
    }

    /// Wo die Signatur steht, und welche. Auch, wenn das Feld es nach dem Zurücknehmen nicht mehr weiß.
    fn signatur_ort(&self, s: &Schreiben, cx: &App) -> Option<(std::ops::Range<usize>, u32)> {
        let f = s.text.read(cx);
        feld::zutat(f).signatur.or_else(|| self.signaturen.wo(&f.value()))
    }

    /// Setzt eine andere Signatur an die Stelle der jetzigen, oder keine.
    fn signatur_setzen(&mut self, nr: Option<u32>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mut s) = self.schreiben.take() else { return };
        let neu = nr.and_then(|n| self.signaturen.eine(n)).map(deskpulse_kern::signatur::Signatur::fertig);
        let (ort, davor, danach) = match self.signatur_ort(&s, cx) {
            Some((ort, _)) => (ort, "", ""),
            None => deskpulse_kern::signatur::platz(&s.text.read(cx).value()),
        };
        if let Some(neu) = &neu {
            self.logos_dazu(&mut s, neu, cx);
        }
        let da = neu.is_some() || davor.is_empty();
        if da {
            let (text, zutat) = neu.map_or_else(Default::default, |n| mit_signatur(&n, davor, danach));
            s.gestalter.ersetzen(&s.text.clone(), ort, &text, &zutat, window, cx);
        }
        s.geprueft_fuer = None;
        self.schreiben = Some(s);
        self.nachfrage_pruefen(cx);
        cx.notify();
    }

    /// Legt die Bilder der Signatur bereit. Zum Senden müssen sie Dateien sein, wie alle anderen auch.
    fn logos_dazu(&mut self, s: &mut Schreiben, neu: &deskpulse_kern::signatur::Signatur, cx: &mut Context<Self>) {
        for b in &neu.bilder {
            let da = |l: &Logo| {
                (l.nr, l.breite) == (neu.nr, b.breite)
                    && dateiname(&l.pfad) == b.name
                    && std::fs::read(&l.pfad).is_ok_and(|d| d == *b.daten)
            };
            if s.logos.iter().any(da) {
                continue;
            }
            match datei::ablegen(&b.name, &b.daten) {
                Ok(pfad) => {
                    s.quellen.insert(pfad.clone(), pfad.clone());
                    // Vorn, denn inzwischen kann in den Einstellungen ein anderes Logo stehen.
                    s.logos.insert(0, Logo { nr: neu.nr, pfad, breite: b.breite });
                }
                Err(_) => self.melden(t!("Das Logo aus deiner Signatur fehlt, es ließ sich nicht ablegen."), false, cx),
            }
        }
    }

    /// Wer den Absender wechselt, bekommt auch dessen Signatur. Außer, er hat sie selbst gewählt oder geändert.
    fn absender_wechseln(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(s) = self.schreiben.as_ref().filter(|_| i < self.postfach.konten.len()) else { return };
        let antwort = s.auf.is_some() || s.art.is_some();
        let von_allein = |konto| self.signaturen.von_allein(self.absender(konto), antwort).map(|s| s.nr);
        let (alt, neu) = (von_allein(s.konto), von_allein(i));
        let da = self.signatur_ort(s, cx);
        let text = s.text.read(cx).value();
        let unberuehrt = da.as_ref().is_none_or(|(ort, nr)| self.signaturen.eine(*nr).is_some_and(|x| x.ist(&text[ort.clone()])));
        let wechselt = alt != neu && da.map(|(_, nr)| nr) == alt && unberuehrt;
        if let Some(s) = &mut self.schreiben {
            (s.konto, s.von_weg) = (i, None);
        }
        if wechselt {
            self.signatur_setzen(neu, window, cx);
        }
        self.nachfrage_pruefen(cx);
        cx.notify();
    }

    fn liste_setzen(&mut self, art: gestalt::Liste, window: &mut Window, cx: &mut Context<Self>) {
        let Some(s) = &self.schreiben else { return };
        s.text.clone().update(cx, |f, cx| {
            f.focus(window, cx);
            let ort = f.selected_range();
            let vorher = f.value().len();
            let taten = gestalt::liste(&f.value(), &ort, art);
            let Some(erste) = taten.last().map(|(o, _)| o.start) else { return };
            f.begin_undo_group();
            for (o, neu) in taten {
                f.set_selected_range(o, cx);
                f.replace(neu, window, cx);
            }
            f.end_undo_group();
            let ende = (ort.end + f.value().len()).saturating_sub(vorher).max(erste);
            f.set_selected_range(if ort.is_empty() { ende } else { erste }..ende, cx);
        });
    }

    fn getippt(&mut self, feld: &Entity<TextareaState>, e: &InputEditsEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(s) = self.schreiben.as_mut().filter(|s| s.text == *feld) else { return };
        // Ragt das Feld im kleinen Fenster unten hinaus, wäre die Zeile nicht zu sehen, in der man tippt.
        let (r, zu_tief) = (&self.schreib_rollen, self.text_platz.get().bottom() - self.schreib_rollen.bounds().bottom());
        if zu_tief > px(0.) {
            r.set_offset(point(r.offset().x, r.offset().y - zu_tief - px(ABSTAND_S)));
        }
        s.gestalter.getippt(feld, e, window, cx);
    }

    fn entwurf(s: &Schreiben, cx: &App) -> Entwurf {
        let text = s.text.read(cx).value().to_string();
        let zutat = feld::zutat(s.text.read(cx));
        // Zuerst die Logos: Hängt noch eine Datei an, die genauso heißt, bekommt die den Platz nicht.
        let mut logos: Vec<&Logo> =
            s.logos.iter().filter(|l| text.contains(&gestalt::platzhalter(&dateiname(&l.pfad)))).collect();
        let nr = zutat.signatur.as_ref().map(|(_, nr)| *nr);
        // Von mehreren mit demselben Namen gilt das der Signatur, die dasteht.
        logos.sort_by_key(|l| nr != Some(l.nr));
        let mut namen = HashSet::new();
        logos.retain(|l| namen.insert(dateiname(&l.pfad)));
        let breiten = logos.iter().filter_map(|l| Some((dateiname(&l.pfad), l.breite?)));
        let andere = s.breiten.iter().filter(|(n, _)| !namen.contains(n) && text.contains(&gestalt::platzhalter(n)));
        Entwurf {
            konto: s.konto,
            auf: s.auf,
            art: s.art,
            alt: s.alt.clone(),
            an: s.an[0].read(cx).value().to_string(),
            cc: s.an[1].read(cx).value().to_string(),
            bcc: s.an[2].read(cx).value().to_string(),
            breiten: breiten.chain(andere.cloned()).collect(),
            dateien: logos.iter().map(|l| l.pfad.clone()).chain(s.dateien.iter().cloned()).collect(),
            wichtig: s.wichtig,
            quittung: s.quittung,
            spaeter: s.spaeter.as_ref().and_then(|[tag, um]| {
                let heute = zeit::heute(zeit::windows_zone);
                Some((Datum::lesen(&tag.read(cx).value(), heute)?, uhr_lesen(&um.read(cx).value())?))
            }),
            betreff: s.betreff.read(cx).value().to_string(),
            text,
            gestalt: zutat.marken,
            links: zutat.links,
        }
    }

    /// Schließt das Schreiben. Angefangenes landet unter „Entwürfe", nichts geht verloren.
    pub fn schreiben_beenden(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.haupt.is_some() {
            return self.abgeben(Ende::Sichern, window, cx);
        }
        let Some(s) = self.schreiben.take() else { return };
        let e = Self::entwurf(&s, cx);
        if self.draht.is_some() {
            if e != s.anfang || s.fehler.is_some() {
                self.losschicken(s, false, cx);
            }
            self.schreiben = self.zurueck.pop();
            return self.geaendert(cx);
        }
        if e != s.anfang && self.postfach.entwurf_sichern(e, uhr(demo::JETZT)).is_ok() {
            self.melden(t!("Unter „Entwürfe“ gesichert."), false, cx);
        }
        self.geaendert(cx);
    }

    pub fn etwas_offen(&self) -> bool {
        let warten = !self.zurueck.is_empty() || !self.bedenkzeit.is_empty() || !self.unterwegs.is_empty();
        let warten = warten || !self.fenster.is_empty();
        self.draht.is_some() && (self.schreiben.is_some() || warten || self.aendert_noch())
    }

    /// Der Knopf, der die Tastatur hatte, ist gleich weg. Ohne das liefen Entf und Pfeile danach ins Leere.
    fn tasten_zurueck(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.fokus_hier(window.focused(cx).as_ref(), cx).focus(window, cx);
        cx.notify();
    }

    /// Wohin die Tastatur gehört, wenn jemand hierher zurückkommt. Beim Schreiben nie in die Liste: Dort
    /// archiviert die Rücktaste.
    pub fn fokus_hier(&self, zuletzt: Option<&FocusHandle>, cx: &App) -> FocusHandle {
        let Some(s) = &self.schreiben else { return self.fokus.clone() };
        let felder = s.an.iter().chain([&s.betreff]).map(|f| f.focus_handle(cx));
        let text = s.text.focus_handle(cx);
        felder.into_iter().find(|f| Some(f) == zuletzt).unwrap_or(text)
    }

    /// Der Text, an dem gerade jemand schreibt.
    pub fn textfeld(&self) -> Option<feld::Feld> {
        self.schreiben.as_ref().map(|s| feld::Feld::Text(s.text.downgrade()))
    }

    /// Sagt der Rechtschreibprüfung, an wen die Mail gerade geht.
    fn umfeld_nachziehen(&mut self, cx: &mut Context<Self>) {
        let Some(s) = &mut self.schreiben else { return };
        let an = s.an[0].read(cx).value();
        if s.geprueft_fuer.as_ref() == Some(&an) {
            return;
        }
        s.geprueft_fuer = Some(an.clone());
        // „tom@firma.example“ sagt wenig, im Postfach steht aber vielleicht schon „Tom Berger“.
        let haupt = self.haupt.as_ref().and_then(|(h, _)| h.upgrade());
        let postfach = haupt.as_ref().map_or(&self.postfach, |h| &h.read(cx).postfach);
        let name = |a: &str| if a.contains('<') { None } else { postfach.name_von(a) }.unwrap_or(a).to_string();
        let an = an.split([';', ',']).map(str::trim).filter(|a| !a.is_empty()).map(name).collect();
        let heute = if self.draht.is_some() { zeit::heute(zeit::windows_zone) } else { demo::HEUTE };
        let ort = feld::zutat(s.text.read(cx)).signatur.map(|(ort, _)| ort);
        let signatur = ort.and_then(|o| s.text.read(cx).value().get(o).map(str::to_string)).unwrap_or_default();
        let u = Umfeld { an, namen: HashSet::new(), signatur, heute };
        feld::umfeld(&feld::Feld::Text(s.text.downgrade()), u, cx);
    }

    fn verwerfen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.haupt.is_some() {
            return self.abgeben(Ende::Verwerfen, window, cx);
        }
        let Some(s) = self.schreiben.take() else { return };
        self.schreiben = self.zurueck.pop();
        self.fokus_hier(None, cx).focus(window, cx);
        self.wegwerfen(s, cx);
    }

    fn wegwerfen(&mut self, s: Schreiben, cx: &mut Context<Self>) {
        // „Verwerfen“ liegt gleich neben „Senden“. Geschriebenes soll ein falscher Klick nicht kosten.
        let schade = Self::entwurf(&s, cx) != s.anfang;
        if !schade {
            return self.melden(t!("Verworfen."), false, cx);
        }
        self.meldung = None;
        self.verworfen.push(s);
        self.zuletzt_verworfen = true;
        // Andere Meldungen sollen sie nicht verdrängen, ewig dastehen soll sie auch nicht.
        self._verworfen_weg = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(120)).await;
            let _ = this.update(cx, |this, cx| {
                for s in this.verworfen.drain(..) {
                    s.quellen.keys().for_each(|d| datei::kopie_weg(d));
                }
                cx.notify();
            });
        });
        cx.notify();
    }

    fn verworfen_zurueck(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(s) = self.verworfen.pop() else { return };
        self.zu_trotzdem = None;
        self.hereinholen(s, window, cx);
        self.melden(t!("Zurückgeholt."), false, cx);
    }

    /// In einer Signatur steht oft etwas wie „Diese Mail und ihre Anhänge sind vertraulich“.
    fn ohne_signatur(&self, s: &Schreiben, cx: &App) -> String {
        let mut text = s.text.read(cx).value().to_string();
        if let Some((ort, _)) = self.signatur_ort(s, cx) {
            text.replace_range(ort, "");
        }
        text
    }

    /// Was vor dem Senden noch auffällt. Leer, wenn alles passt.
    fn nachfrage(&self, s: &Schreiben, e: &Entwurf, cx: &App) -> String {
        // Was weitergeleitet wird, bringt seine Anhänge selbst mit.
        let hat = !s.dateien.is_empty() || e.art == Some(Antwort::Weiter);
        let mut fragen: Vec<String> = vec![];
        if let Some(v) = &s.von_weg {
            fragen.push(tf!("„{v}“ ist gerade nicht erreichbar, die Mail ginge von deinem eigenen Postfach aus."; v));
        }
        if self.anhang_pruefen && !hat && nennt_anhang(&self.ohne_signatur(s, cx)) {
            fragen.push(t!("Du schreibst von einem Anhang, es hängt aber keiner dran.").into());
        }
        let stellen = feld::stellen(&feld::Feld::Text(s.text.downgrade()), cx);
        fragen.extend(stellen.iter().filter(|s| s.wichtig).filter_map(|s| s.grund.clone()));
        fragen.dedup();
        fragen.join(" ")
    }

    /// Ist behoben, wonach die App gefragt hat, geht die Frage weg.
    fn nachfrage_pruefen(&mut self, cx: &App) {
        let Some(s) = self.schreiben.as_ref() else { return };
        let Some((_, gefragt)) = &s.gefragt else { return };
        if self.nachfrage(s, &Self::entwurf(s, cx), cx) != *gefragt
            && let Some(s) = &mut self.schreiben
        {
            (s.gefragt, s.fehler) = (None, None);
        }
    }

    fn senden(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(s) = self.schreiben.as_mut().filter(|s| s.packt > 0) {
            s.fehler = Some(t!("Das eingefügte Bild ist gleich so weit. Dann noch einmal „Senden“.").into());
            return cx.notify();
        }
        let Some(s) = &self.schreiben else { return };
        let e = Self::entwurf(s, cx);
        let frage = self.nachfrage(s, &e, cx);
        // Ein Doppelklick ist noch keine Antwort auf die Frage, und auf eine neue Frage gilt die alte nicht.
        let bestaetigt = s.gefragt.as_ref().is_some_and(|(t, f)| *f == frage && t.elapsed() > Duration::from_millis(800));
        if !frage.is_empty() && !bestaetigt && e.pruefen().is_ok() {
            if let Some(s) = &mut self.schreiben {
                s.fehler = Some(tf!("{frage} Noch einmal „Senden“ schickt sie so ab."; frage));
                if s.gefragt.as_ref().is_none_or(|(_, f)| *f != frage) {
                    s.gefragt = Some((Instant::now(), frage));
                }
            }
            return cx.notify();
        }
        if self.draht.is_some() {
            if let Err(f) = e.pruefen().and_then(|()| self.spaeter(s, cx).map(|_| ())) {
                if let Some(s) = &mut self.schreiben {
                    s.fehler = Some(f);
                }
                return cx.notify();
            }
            let haupt = self.haupt.as_ref().and_then(|(h, _)| h.upgrade());
            if haupt.as_ref().map_or(&self.ohne, |h| &h.read(cx).ohne).is_some() {
                // Sonst hieße es erst „geht gleich hinaus“ und nach der Bedenkzeit doch nicht.
                if let Some(s) = &mut self.schreiben {
                    s.fehler = Some(t!("Gerade ist keine Verbindung da. Sobald sie wieder steht, noch einmal „Senden“.").into());
                }
                match haupt {
                    Some(h) => h.update(cx, |h, _| h.verbinden_leise()),
                    None => self.verbinden_leise(),
                }
                return cx.notify();
            }
            if self.haupt.is_some() {
                return self.abgeben(Ende::Senden, window, cx);
            }
            if let Some(s) = self.schreiben.take() {
                self.mit_bedenkzeit(s, cx);
            }
            self.schreiben = self.zurueck.pop();
            self.nachgerueckt = self.schreiben.is_some().then(Instant::now);
            self.fokus_hier(None, cx).focus(window, cx);
            return;
        }
        if self.haupt.is_some() {
            match e.pruefen() {
                Ok(()) => self.abgeben(Ende::Senden, window, cx),
                Err(f) => {
                    if let Some(s) = &mut self.schreiben {
                        s.fehler = Some(f);
                    }
                }
            }
            return cx.notify();
        }
        match self.postfach.senden(e, uhr(demo::JETZT)) {
            Ok(()) => {
                self.schreiben = None;
                self.fokus.focus(window, cx);
                self.geaendert(cx);
                self.melden(t!(NUR_PROBE), false, cx);
            }
            Err(fehler) => {
                if let Some(s) = &mut self.schreiben {
                    s.fehler = Some(fehler);
                }
                cx.notify();
            }
        }
    }

    /// Fertig geprüft. Ein paar Sekunden lässt sie sich noch zurückholen, dann geht sie hinaus.
    fn mit_bedenkzeit(&mut self, mut s: Schreiben, cx: &mut Context<Self>) {
        // Danach ist schon gefragt.
        (s.von_weg, s.gefragt, s.fehler, s.gescheitert) = (None, None, None, false);
        self.zu_trotzdem = None;
        self.nummer += 1;
        let n = self.nummer;
        let warten = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(BEDENKZEIT).await;
            let _ = this.update(cx, |this, cx| this.abgehen(n, cx));
        });
        self.bedenkzeit.push((n, s, warten));
        self.zuletzt_verworfen = false;
        self.meldung = None;
        cx.notify();
    }

    fn weiterschreiben(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let echt = self.draht.is_some();
        // Der alte Entwurf liegt noch da, bis die Mail draußen ist. Noch einmal geöffnet ginge sie zweimal hinaus.
        if let Some(id) = self.postfach.offene().filter(|_| echt).map(|m| m.id.clone()) {
            let der = |s: &Schreiben| s.alt.as_ref() == Some(&id);
            if self.bedenkzeit.iter().any(|(_, s, _)| der(s)) {
                return self.melden(t!("Diese Mail geht gleich hinaus. Unten kannst du sie zurückholen."), false, cx);
            }
            if self.unterwegs.iter().any(|(_, s)| der(s)) {
                return self.melden(t!("Diese Mail ist gerade unterwegs zum Server."), false, cx);
            }
            if let Some((f, _)) = self.fenster.iter().find(|(_, f)| f.read(cx).schreiben.as_ref().is_some_and(der)) {
                let f = *f;
                cx.defer(move |cx| {
                    let _ = f.update(cx, |_, window, _| {
                        if !draussen::gesperrt() {
                            window.activate_window();
                        }
                    });
                });
                return self.melden(t!("An dieser Mail schreibst du schon in einem eigenen Fenster."), false, cx);
            }
            if self.zurueck.iter().any(der) {
                return self.melden(t!("An dieser Mail schreibst du schon. Sie kommt, wenn die andere fertig ist."), false, cx);
            }
        }
        let mut dateien = vec![];
        if let Some(m) = self.postfach.offene().filter(|_| echt) {
            // Erst frisch vom Server: In Outlook hat inzwischen vielleicht jemand daran weitergeschrieben.
            // Auch die Anhänge müssen her, sonst fehlten sie danach.
            match self.entwurf_holt.take_if(|e| e.mail == m.id) {
                Some(e) if e.fertig() => dateien = e.dateien.into_iter().filter_map(|(_, p)| p).collect(),
                Some(e) => return self.entwurf_holt = Some(e),
                None => {
                    let mail = m.id.clone();
                    self.holen(Auftrag::Mail(mail.clone()));
                    self.entwurf_holt = Some(EntwurfHolt { mail, da: false, dateien: vec![] });
                    return self.melden(t!("Der Entwurf wird geholt."), false, cx);
                }
            }
        }
        // Im Textfeld gibt es keine Bilder, dort steht ihr Name. Beim Senden kommen sie wieder an ihre Stelle.
        let bilder: Vec<PathBuf> = match self.postfach.offene().map(|m| &m.inhalt) {
            Some(Inhalt::Html(h)) if echt => html::bilder_im_text(h)
                .into_iter()
                .enumerate()
                .filter_map(|(i, (art, daten))| {
                    let daten = base64::engine::general_purpose::STANDARD.decode(daten.trim()).ok()?;
                    datei::ablegen(&html::bildname(i, art), &daten).ok()
                })
                .collect(),
            _ => vec![],
        };
        // Sie soll von jemandem kommen, dessen Postfach hier fehlt. Das darf nicht still das eigene werden.
        let von = self.postfach.offene().filter(|_| echt).map(|m| m.adresse.clone()).filter(|a| !a.is_empty());
        let von_weg = von.filter(|a| !self.postfach.konten.iter().any(|k| k.adresse.eq_ignore_ascii_case(a)));
        if let Some(mut e) = self.postfach.entwurf_aufnehmen() {
            e.dateien.extend(dateien);
            e.dateien.extend(bilder);
            self.schreiben_beginnen(t!("Entwurf"), e, window, cx);
            if let Some(s) = &mut self.schreiben {
                s.von_weg = von_weg;
            }
            // Auch unverändert muss er wieder zurück in die Entwürfe. Auf dem Server liegt er noch.
            if let Some(s) = self.schreiben.as_mut().filter(|_| !echt) {
                s.anfang = Entwurf::default();
            }
            self.geaendert(cx);
        }
    }

    // Original

    /// Das WebView2 läge sonst über dem anderen Bereich.
    pub fn original_verstecken(&self) {
        if let Some(o) = &self.original {
            o.browser.zeigen(false);
        }
    }

    pub fn ansicht_waehlen(&mut self, a: Ansicht, cx: &mut Context<Self>) {
        self.ansicht = a;
        cx.notify();
    }

    /// Was das WebView2 gerade zeigen soll, wenn überhaupt.
    fn soll(&self, s: Stil) -> Option<Zeigt> {
        let html = self.postfach.offene().is_some_and(|m| matches!(m.inhalt, Inhalt::Html(_)));
        // Bei hohem Kontrast gelten die Farben von Windows, die kennt nur die einfache Ansicht.
        if !html
            || self.schreiben.is_some()
            || self.adressbuch.is_some()
            || self.druck.is_some()
            || self.ansicht == Ansicht::Einfach
            || self.web_fehler.is_some()
            || s.kontrast
        {
            return None;
        }
        let dunkel = s.ground.l < 0.5 && self.ansicht == Ansicht::Original;
        let f = |hell: u32, x: Hsla| if dunkel { in_farbe(x) } else { Farbe::hex(hell) };
        let blatt = Blatt {
            dunkel,
            grund: f(0xFFFFFF, s.ground),
            schrift: f(0x10162E, s.ink),
            link: f(0x2337A6, s.hero_line),
            bilder: self.bilder,
        };
        Some(Zeigt { lauf: self.lauf, blatt })
    }

    /// Bringt das WebView2 auf den Stand, den `soll` verlangt.
    fn original_laden(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(zeigt) = self.soll(Stil::von(cx)) else { return self.original_verstecken() };
        if self.original.as_ref().is_some_and(|o| o.zeigt == zeigt) {
            return;
        }
        let Some(Mail { inhalt: Inhalt::Html(quelle), .. }) = self.postfach.offene() else { return };
        crate::mess::original_beginnt();
        // Meldet sich das WebView2 gar nicht, fängt ein neues von vorn an. Hilft das nicht, kommt der Text.
        let warten = cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(WEB_TEXT_NACH).await;
            let _ = this.update(cx, |this, cx| {
                if let Some(o) = this.original.as_mut().filter(|o| o.laedt) {
                    crate::mess::notiz("text", 0);
                    o.solange_text = true;
                    cx.notify();
                }
            });
            cx.background_executor().timer(WEB_GEDULD - WEB_TEXT_NACH).await;
            let _ = this.update_in(cx, |this, window, cx| {
                if !this.original.as_ref().is_some_and(|o| o.laedt) {
                    return;
                }
                if std::mem::replace(&mut this.web_neustart, true) {
                    // Nur für diese Mail. Die nächste versucht es wieder.
                    (this.web_neustart, this.web_weg) = (false, 2);
                    return this.gemeldet(Meldung::Fehler(t!("WebView2 antwortet nicht.").into()), window, cx);
                }
                crate::mess::notiz("web_neustart", 0);
                this.original = None;
                cx.notify();
            });
        });
        let seite = Seite {
            html: html::seite(quelle, &zeigt.blatt),
            grund: zeigt.blatt.grund,
            eigenes_dunkel: zeigt.blatt.dunkel && html::eigenes_dunkel(quelle),
            bilder: zeigt.blatt.bilder,
            breite: html::breite(quelle),
        };
        if let Some(o) = &mut self.original {
            o.browser.zeigen(false);
            (o.zeigt, o.laedt, o.solange_text, o._warten) = (zeigt, true, false, warten);
            if o.browser.laden(seite).is_err() {
                self.gemeldet(Meldung::Fehler(t!("WebView2 antwortet nicht.").into()), window, cx);
            }
            return cx.notify();
        }
        let Some(hwnd) = system::fenster(window) else { return };
        let (sender, mut empfang) = mpsc::unbounded();
        let hoeren = cx.spawn_in(window, async move |this, cx| {
            while let Some(meldung) = empfang.next().await {
                let _ = this.update_in(cx, |this, window, cx| this.gemeldet(meldung, window, cx));
            }
        });
        self.original = Some(Original {
            browser: Browser::neu(hwnd, seite, sender),
            zeigt,
            laedt: true,
            solange_text: false,
            _hoeren: hoeren,
            _warten: warten,
        });
        cx.notify();
    }

    fn gemeldet(&mut self, meldung: Meldung, window: &mut Window, cx: &mut Context<Self>) {
        match meldung {
            Meldung::Fertig => {
                crate::mess::original_fertig();
                if let Some(seit) = self.geoeffnet.take() {
                    protokoll::anzahl("Mails", "Gestaltet zu sehen, Millisekunden", seit.elapsed().as_millis() as usize);
                }
                self.web_neustart = false;
                if let Some(o) = &mut self.original {
                    o.laedt = false;
                }
            }
            Meldung::Fehler(text) => {
                crate::mess::notiz("web_fehler", 0);
                self.original = None;
                // Bei der nächsten Mail noch einmal versuchen. Fehlt Edge ganz, geht das schnell wieder hierher.
                self.web_weg = 2;
                self.web_fehler = Some(text.into());
            }
            Meldung::Weg => {
                protokoll::notiz("Mails", "WebView2 abgestürzt");
                self.original = None;
                self.web_weg += 1;
                crate::mess::notiz("web_weg", self.web_weg.into());
                // Einmal von vorn. Liegt es an dieser Mail, bleibt der Text.
                if self.web_weg > 1 {
                    self.web_fehler = Some(t!("Die Mail lässt sich nicht gestaltet zeigen.").into());
                }
            }
            Meldung::Pdf(_) | Meldung::Gedruckt(_) => {}
            Meldung::Hinaus { vor: true } => window.focus_next(cx),
            Meldung::Hinaus { vor: false } => window.focus_prev(cx),
            Meldung::Bereich(i) => window.dispatch_action(Box::new(Bereich(i)), cx),
            Meldung::Taste(taste) => {
                self.fokus.focus(window, cx);
                // Gerade ist diese Seite noch in Arbeit.
                window.defer(cx, move |window, cx| {
                    if let Ok(k) = Keystroke::parse(taste) {
                        window.dispatch_keystroke(k, cx);
                    }
                });
            }
            Meldung::Zurueck => window.dispatch_action(Box::new(Zurueck), cx),
            Meldung::Link(ziel) => self.link_geklickt(ziel, window, cx),
        }
        cx.notify();
    }

    /// Erst zeigen, wohin er wirklich geht. Der Text in der Mail kann etwas anderes behaupten.
    pub fn link_geklickt(&mut self, ziel: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.ist_junk() {
            return self.melden(t!("Links aus dem Junk-Ordner bleiben zu. Ist die Mail echt, verschieb sie zuerst."), false, cx);
        }
        if let Some(m) = html::mailto(&ziel) {
            // Sonst wäre die angefangene Antwort weg vom Schirm.
            if self.schreiben.is_some() {
                return self.melden(t!("Schreib erst diese Mail fertig."), false, cx);
            }
            let e = Entwurf { an: m.an, cc: m.cc, betreff: m.betreff, text: m.text, ..self.postfach.leerer_entwurf() };
            return self.schreiben_beginnen(t!("Neue E-Mail"), e, window, cx);
        }
        if deskpulse_kern::text::host(&ziel).is_some() {
            self.link = Some(ziel);
        } else {
            self.melden(t!("Dieser Link führt nicht ins Netz und bleibt zu."), false, cx);
        }
        cx.notify();
    }

    // Tastatur

    fn taste(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let m = e.keystroke.modifiers;
        let key = e.keystroke.key.as_str();
        // Eine Mail kann von selbst wieder aufgehen. Wer dann tippt, meint nicht die Mail dahinter.
        if self.schreiben.is_some() && matches!(key, "delete" | "backspace" | "insert") {
            return cx.stop_propagation();
        }
        if m.shift && key == "f10" || key == "menu" {
            // Neben der gewählten Zeile, wie mit der Maus.
            let rand = self.liste.base_handle().bounds();
            let y =
                self.postfach.stelle().and_then(|z| self.liste.base_handle().bounds_for_item(z)).map_or(rand.top(), |b| b.top());
            self.mail_menue(point(rand.left() + px(40.), y.max(rand.top()) + px(40.)), window, cx);
            return cx.stop_propagation();
        }
        if m.control && key == "z" {
            self.tun(Tun::Zurueckholen, window, cx);
            return cx.stop_propagation();
        }
        if m.control && key == "a" {
            self.auswahl(window, cx, Postfach::alle_auswaehlen);
            return cx.stop_propagation();
        }
        if m.control || m.alt || m.platform {
            return;
        }
        let tun = match key {
            "delete" => Some(Tun::Loeschen),
            "backspace" => Some(Tun::Archiv),
            "insert" => Some(Tun::Fahne),
            _ => None,
        };
        if let Some(tun) = tun {
            self.tun(tun, window, cx);
            return cx.stop_propagation();
        }
        let jetzt = self.postfach.stelle();
        if let ("left" | "right", Some(i)) = (key, self.postfach.gewaehlt()) {
            self.faden_klappen(i, key == "right", cx);
            return cx.stop_propagation();
        }
        let schritt = match key {
            "home" => isize::MIN,
            "end" => isize::MAX,
            "down" => 1,
            "up" => -1,
            "pagedown" => 8,
            "pageup" => -8,
            "enter" | "space" => 0,
            _ => return,
        };
        // Ohne Auswahl geht es bei der ersten Mail los.
        let von = if schritt == isize::MAX { self.postfach.weiter(None, 0) } else { jetzt };
        if let Some(z) = self.postfach.weiter(von, schritt) {
            // Umschalt und Pfeil: die Auswahl wächst oder schrumpft.
            if Some(z) != jetzt || (self.postfach.mehrere().is_some() && !m.shift) {
                self.anklicken(z, Modifiers { shift: m.shift && schritt != 0, ..Default::default() }, window, cx);
            }
        }
        cx.stop_propagation();
    }

    fn faden_klappen(&mut self, i: usize, auf: bool, cx: &mut Context<Self>) {
        let vorher = self.postfach.gewaehlt();
        self.postfach.faden_klappen(i, auf);
        if self.postfach.gewaehlt() != vorher {
            self.neue_mail(cx);
        }
        self.geaendert(cx);
    }

    fn baum_taste(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        // Beim Tippen eines Namens gehören die Tasten dem Feld.
        if !self.baum_fokus.is_focused(window) {
            return;
        }
        if let ("f2" | "delete" | "f10" | "menu", Ast::Ordner(i) | Ast::Favorit(i)) = (e.keystroke.key.as_str(), self.baum_wahl) {
            match e.keystroke.key.as_str() {
                "f2" if self.ordner_eigen(i) => self.tun(Tun::OrdnerUmbenennen(self.baum_wahl), window, cx),
                "delete" if self.ordner_eigen(i) => self.tun(Tun::OrdnerLoeschen(i), window, cx),
                "menu" => self.ordner_menue(self.baum_wahl, self.neben_ordner(), window, cx),
                "f10" if e.keystroke.modifiers.shift => self.ordner_menue(self.baum_wahl, self.neben_ordner(), window, cx),
                _ => {}
            }
            return cx.stop_propagation();
        }
        let baum = self.postfach.baum();
        let Some(ende) = baum.len().checked_sub(1) else { return };
        let i = baum.iter().position(|a| *a == self.baum_wahl).unwrap_or(0);
        let zu = self.postfach.ist_zu(self.baum_wahl);
        let ziel = match e.keystroke.key.as_str() {
            "down" => (i + 1).min(ende),
            "up" => i.saturating_sub(1),
            "home" => 0,
            "end" => ende,
            "right" if zu == Some(true) => return self.klappen(self.baum_wahl, false, cx),
            "right" => (i + 1).min(ende),
            "left" if zu == Some(false) => return self.klappen(self.baum_wahl, true, cx),
            "left" => (0..i).rev().find(|&j| self.tiefe(baum[j]) < self.tiefe(baum[i])).unwrap_or(i),
            "enter" | "space" => {
                match self.baum_wahl {
                    Ast::Ordner(o) | Ast::Favorit(o) => self.ordner_oeffnen(o, window, cx),
                    a => self.klappen(a, zu == Some(false), cx),
                }
                return cx.stop_propagation();
            }
            _ => return,
        };
        self.baum_wahl = baum[ziel];
        self.baum_rollen.scroll_to_item(ziel);
        cx.stop_propagation();
        cx.notify();
    }

    fn als_anhang(&mut self, cx: &mut Context<Self>) {
        if self.draht.is_none() {
            return self.melden(t!("In der Demo gibt es keine ganzen Mails zum Anhängen."), false, cx);
        }
        let mails: Vec<_> = self.gewaehlte().map(|m| (m.id.clone(), m.betreff.clone())).collect();
        if mails.len() > ALS_ANHANG {
            return self.melden(tf!("Mehr als {ALS_ANHANG} Mails auf einmal gehen nicht."; ALS_ANHANG), false, cx);
        }
        if !mails.is_empty() {
            self.holen(Auftrag::AlsAnhang(mails));
            self.melden(t!("Wird geholt."), false, cx);
        }
    }

    pub fn als_anhang_da(&mut self, erg: Result<Vec<PathBuf>, String>, cx: &mut Context<Self>) {
        match erg {
            Ok(p) => {
                self.meldung = None;
                self.anzuhaengen = p;
                cx.notify();
            }
            Err(text) => self.melden(text, false, cx),
        }
    }

    /// Wer schon schreibt, bekommt sie dazu. Sonst beginnt eine neue Mail.
    fn anhaengen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let neue = std::mem::take(&mut self.anzuhaengen);
        if neue.is_empty() {
            return;
        }
        if self.schreiben.is_none() {
            let betreff = match &neue[..] {
                [eine] => tf!("WG: {}", eine.file_stem().unwrap_or_default().to_string_lossy()),
                _ => tf!("WG: {} Mails", neue.len()),
            };
            let e = Entwurf { betreff, ..self.postfach.leerer_entwurf() };
            self.schreiben_beginnen(t!("Weiterleiten"), e, window, cx);
        }
        self.dateien_dazu(&neue, cx);
    }

    /// Nur was jemand selbst angelegt hat, lässt sich umbenennen und löschen.
    fn ordner_eigen(&self, i: usize) -> bool {
        self.draht.is_some() && self.postfach.ordner(i).is_some_and(|o| o.art == Ablage::Eigen)
    }

    /// Was der virtuelle Nutzer hier gezielt tut. Nur, wofür gerade auch ein Knopf dasteht.
    pub fn griff(&mut self, n: usize, window: &mut Window, cx: &mut Context<Self>) {
        let eigen: Vec<usize> = (0..self.postfach.alle_ordner().len()).filter(|i| self.ordner_eigen(*i)).collect();
        let ordner = eigen.get(n / 8 % eigen.len().max(1)).copied();
        let (anhaenge, einladung) = self.postfach.offene().map_or((0, false), |m| (m.anhaenge.len(), m.einladung.is_some()));
        let spaeter = self.schreiben.as_ref().map(|s| s.spaeter.is_some());
        let tun = match (n % 8, ordner) {
            // Erst den Zeitpunkt, beim nächsten Mal geht sie los.
            (3 | 4, _) if spaeter == Some(false) => {
                let zeiten = frei::sendezeiten(self.jetzt());
                Tun::Spaeter(zeiten.get(n / 8 % zeiten.len().max(1)).map(|z| z.1))
            }
            (3..=5, _) if spaeter == Some(true) => Tun::Senden,
            (0, Some(i)) => Tun::OrdnerUmbenennen(Ast::Ordner(i)),
            (1, Some(i)) => Tun::OrdnerLoeschen(i),
            (2, Some(i)) => Tun::OrdnerLeeren(i),
            (3 | 4, _) if anhaenge > 0 => Tun::AnhangOeffnen(n / 8 % anhaenge),
            (5, _) if anhaenge > 0 => Tun::AnhangSpeichern(n / 8 % anhaenge),
            (_, _) if einladung => Tun::Zusagen([Zusage::Ja, Zusage::Vorbehalt, Zusage::Nein][n / 8 % 3]),
            (6, _) => [Tun::KategorieWahl, Tun::Endgueltig, Tun::AlleSpeichern][n / 8 % 3],
            _ if self.schreiben.is_some() => [Tun::Senden, Tun::SendeWahl][n / 8 % 2],
            _ => return,
        };
        self.tun(tun, window, cx);
    }

    /// Wo das Menü aufgeht, wenn es über die Tastatur kommt.
    fn neben_ordner(&self) -> Point<Pixels> {
        let rand = self.baum_rollen.bounds();
        let i = self.postfach.baum().iter().position(|a| *a == self.baum_wahl).unwrap_or(0);
        let y = self.baum_rollen.bounds_for_item(i).map_or(rand.top(), |b| b.bottom());
        point(rand.left() + px(40.), y.clamp(rand.top(), rand.bottom().max(rand.top())))
    }

    fn ordner_menue(&mut self, a: Ast, ort: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        // Die Demo hat keinen Server, der etwas an Ordnern ändern könnte.
        if self.draht.is_none() {
            return;
        }
        let mut p = vec![Punkt::neu(zeichen::NEU, t!("Neuer Ordner …"), "", Tun::OrdnerNeu(a))];
        if let Ast::Ordner(i) | Ast::Favorit(i) = a {
            if self.postfach.ungelesen(i) > 0 {
                p.push(Punkt::neu(zeichen::GELESEN, t!("Alle als gelesen markieren"), "", Tun::AlleGelesen(i)));
            }
            let art = self.postfach.ordner(i).map(|o| o.art);
            if matches!(art, Some(Ablage::Geloescht | Ablage::Junk)) {
                p.push(Punkt::neu(zeichen::LOESCHEN, t!("Ordner leeren …"), "", Tun::OrdnerLeeren(i)));
            }
        }
        if let Ast::Ordner(i) | Ast::Favorit(i) = a
            && self.ordner_eigen(i)
        {
            p.push(Punkt::neu(zeichen::STIFT, t!("Umbenennen"), "F2", Tun::OrdnerUmbenennen(a)));
            p.push(Punkt::neu(zeichen::LOESCHEN, t!("Löschen …"), t!("Entf"), Tun::OrdnerLoeschen(i)));
        }
        self.menue_auf(ort, p, window, cx);
    }

    /// Sagt vorher, was alles mitgeht.
    fn ordner_loeschen_fragen(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(o) = self.postfach.ordner(i).filter(|_| self.ordner_eigen(i)) else { return };
        let innen = self.postfach.unterordner(i);
        let mails: usize = (i..=i + innen).filter_map(|j| self.postfach.gesamt(j)).sum();
        let mut mit = vec![];
        if mails > 0 {
            mit.push(if mails == 1 { t!("1 Mail").into() } else { tf!("{} Mails", punkte(mails)) });
        }
        if innen > 0 {
            mit.push(if innen == 1 { t!("1 Unterordner").into() } else { tf!("{innen} Unterordnern"; innen) });
        }
        let mit = if mit.is_empty() { String::new() } else { tf!(" mit {}", mit.join(t!(" und "))) };
        let ganz = if self.postfach.in_geloescht(i) { t!("endgültig ") } else { "" };
        let p = vec![Punkt::neu(
            zeichen::LOESCHEN,
            tf!(
                "„{}“{mit} {ganz}löschen{}",
                o.name.chars().take(40).collect::<String>(),
                fuer_alle(self.postfach.geteilt(i)); mit, ganz),
            t!("Eingabe"),
            Tun::OrdnerWeg(i),
        )];
        let ort = window.mouse_position();
        self.menue_auf(point(ort.x, ort.y.max(px(84.))), p, window, cx);
    }

    fn ordner_anfangen(&mut self, unter: Ast, um: bool, window: &mut Window, cx: &mut Context<Self>) {
        let bisher = match unter {
            Ast::Ordner(i) | Ast::Favorit(i) if um => self.postfach.ordner(i).map_or(String::new(), |o| o.name.clone()),
            _ => String::new(),
        };
        let name = eingabe(if um { t!("Neuer Name") } else { t!("Name des neuen Ordners") }, &bisher, t!("Name"), window, cx);
        name.update(cx, |n, cx| n.select_all(window, cx));
        let abo = cx.subscribe_in(&name, window, |this, _, e: &InputEvent, _, cx| {
            if matches!(e, InputEvent::PressEnter { .. }) {
                this.ordner_anlegen(cx);
            }
        });
        name.focus_handle(cx).focus(window, cx);
        // Sonst wäre der neue Ordner danach nicht zu sehen.
        if !um {
            self.postfach.klappen(unter, false);
        }
        self.neuer_ordner = Some(NeuerOrdner { unter, um, name, fehler: None, laeuft: false, _abo: abo });
        cx.notify();
    }

    fn ordner_anlegen(&mut self, cx: &mut Context<Self>) {
        let Some(n) = self.neuer_ordner.as_mut().filter(|n| !n.laeuft) else { return };
        let name = n.name.read(cx).value().trim().to_string();
        if name.is_empty() || name.chars().count() > 200 {
            n.fehler = Some(if name.is_empty() { t!("Wie soll er heißen?") } else { t!("Das ist zu lang.") }.into());
            return cx.notify();
        }
        // Solange die App verbindet, stimmen die Nummern der Ordner nicht sicher.
        if self.stand != Stand::Da {
            n.fehler = Some(t!("Die Ordner werden gerade neu geladen. Versuch es gleich noch einmal.").into());
            return cx.notify();
        }
        if let (true, Ast::Ordner(i) | Ast::Favorit(i)) = (n.um, n.unter) {
            if self.postfach.ordner(i).is_some_and(|o| o.name == name) {
                self.neuer_ordner = None;
                self.fokus_zurueck = true;
            } else {
                (n.laeuft, n.fehler) = (true, None);
                self.holen(Auftrag::OrdnerAendern(i, OrdnerTat::Umbenennen(name)));
            }
            return cx.notify();
        }
        let (eltern, konto) = match n.unter {
            Ast::Ordner(i) | Ast::Favorit(i) => (Some(i), self.postfach.ordner(i).map_or(0, |o| o.konto)),
            Ast::Konto(k) => (None, k),
            Ast::Favoriten => (None, 0),
        };
        (n.laeuft, n.fehler) = (true, None);
        self.holen(Auftrag::NeuerOrdner { eltern, konto, name });
        cx.notify();
    }

    pub fn ordner_da(&mut self, name: &str, erg: Result<(), Fehler>, cx: &mut Context<Self>) {
        match erg {
            Ok(()) => {
                self.neuer_ordner = None;
                self.fokus_zurueck = true;
                self.melden(tf!("Ordner „{name}“ ist angelegt."; name), false, cx);
                // Die Ordner sind durchgezählt, darum kommt der ganze Baum neu.
                self.verbinden(cx);
            }
            Err(f) => {
                if let Some(n) = &mut self.neuer_ordner {
                    (n.laeuft, n.fehler) = (false, Some(f.text().into()));
                }
                cx.notify();
            }
        }
    }

    pub fn ordner_geaendert(&mut self, i: usize, tat: &OrdnerTat, erg: Result<(), Fehler>, cx: &mut Context<Self>) {
        match (erg, tat) {
            (Ok(()), OrdnerTat::AlleGelesen) => {
                self.postfach.alle_gelesen(i);
                self.geaendert(cx);
                self.melden(t!("Alles gelesen."), false, cx);
                self.nachsehen(cx);
            }
            (Ok(()), _) => {
                // Sonst findet sich der offene Ordner nach dem Verbinden nicht wieder.
                if let OrdnerTat::Umbenennen(name) = tat {
                    self.postfach.umbenannt(i, name);
                }
                self.melden(
                    match tat {
                        OrdnerTat::Umbenennen(name) => tf!("Der Ordner heißt jetzt „{name}“."; name),
                        OrdnerTat::Loeschen(Some(_)) => t!("Der Ordner liegt jetzt unter „Gelöschte Elemente“.").into(),
                        OrdnerTat::Loeschen(None) => t!("Ordner endgültig gelöscht.").into(),
                        OrdnerTat::Leeren | OrdnerTat::AlleGelesen => t!("Der Ordner ist leer.").into(),
                    },
                    false,
                    cx,
                );
                self.verbinden(cx);
            }
            (Err(f), OrdnerTat::Umbenennen(_)) if self.neuer_ordner.as_ref().is_some_and(|n| n.um) => {
                if let Some(n) = &mut self.neuer_ordner {
                    (n.laeuft, n.fehler) = (false, Some(f.text().into()));
                }
                cx.notify();
            }
            // Bei einem großen Ordner arbeitet der Server vielleicht noch daran.
            (Err(f), _) if ungewiss(&f) => {
                self.melden(tf!("Vielleicht ist es trotzdem passiert, sieh gleich nach. {}", f.text()), false, cx);
                self.nachsehen(cx);
            }
            (Err(f), _) => self.melden(tf!("Der Ordner ist noch wie vorher. {}", f.text()), false, cx),
        }
    }

    fn ordner_abbrechen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.neuer_ordner = None;
        self.baum_fokus.focus(window, cx);
        cx.notify();
    }

    /// Das Feld für den Namen eines neuen Ordners, im Baum unter seiner Zeile.
    fn ordner_feld(&self, n: &NeuerOrdner, s: Stil, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        div()
            .id("neuer-ordner")
            .flex()
            .flex_col()
            .flex_none()
            .gap(px(ABSTAND_XS))
            .py(px(ABSTAND_XS))
            .pl(px(18. + 14. * self.tiefe(n.unter) as f32))
            .child(eingabefeld(&n.name, window, cx).bg(s.ground))
            .children(n.fehler.clone().map(|f| satz("ordner-fehler", f, SCHRIFT_SMALL, s.alert)))
            .child(
                div()
                    .flex()
                    // Tief im Baum ist es für beide nebeneinander zu schmal.
                    .flex_wrap()
                    .gap(px(ABSTAND_XS))
                    .child(
                        {
                            let text = match (n.um, n.laeuft) {
                                (false, false) => t!("Anlegen"),
                                (false, true) => t!("Wird angelegt"),
                                (true, false) => t!("Umbenennen"),
                                (true, true) => t!("Wird umbenannt"),
                            };
                            knopf("ordner-anlegen", text, Art::Voll, cx)
                        }
                        .h(px(30.))
                        .px(px(14.))
                        .on_click(cx.listener(|this, _, _, cx| this.ordner_anlegen(cx))),
                    )
                    .child(
                        knopf("ordner-abbrechen", t!("Abbrechen"), Art::Ruhig, cx)
                            .h(px(30.))
                            .px(px(14.))
                            .on_click(cx.listener(|this, _, window, cx| this.ordner_abbrechen(window, cx))),
                    ),
            )
            .into_any_element()
    }

    /// Die Kante rechts an einer Spalte: ziehen macht sie breiter, ein Doppelklick setzt sie zurück.
    fn kante(&self, welche: usize, s: Stil, cx: &mut Context<Self>) -> Stateful<Div> {
        div()
            .id(("kante", welche))
            .absolute()
            .top_0()
            .bottom(px(ABSTAND_M))
            // Neben dem Baum liegt die Liste darüber, neben der Liste ihr Rollbalken.
            .right(px(if welche == 0 { 0. } else { -4. }))
            .w(px(6.))
            .rounded_full()
            .cursor_col_resize()
            .hover(move |d| d.bg(s.hauch(0.24)))
            .on_drag(Kante(welche), |k, _, _, cx| cx.new(|_| *k))
            .on_click(cx.listener(move |this, e: &ClickEvent, _, cx| {
                if e.click_count() == 2 {
                    this.spalten[welche] = None;
                    cx.emit(Spalten(this.spalten));
                    cx.notify();
                }
            }))
    }

    fn tiefe(&self, a: Ast) -> usize {
        match a {
            Ast::Favoriten | Ast::Konto(_) => 0,
            Ast::Favorit(_) => 1,
            Ast::Ordner(i) => 1 + self.postfach.ordner(i).map_or(0, |o| o.tiefe),
        }
    }

    fn klappen(&mut self, a: Ast, zu: bool, cx: &mut Context<Self>) {
        self.postfach.klappen(a, zu);
        cx.stop_propagation();
        cx.notify();
    }

    // Anzeige

    fn klick(tun: Tun, cx: &mut Context<Self>) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static + use<> {
        let ich = cx.entity().downgrade();
        move |_, window, cx| {
            let _ = ich.update(cx, |this, cx| this.tun(tun, window, cx));
        }
    }

    fn band(&self, lang: bool, eng: bool, s: Stil, window: &Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let offen = self.postfach.offene();
        let mehrere = self.postfach.mehrere().is_some();
        let tun = Self::klick;
        let da = (offen.is_some() || mehrere) && self.schreiben.is_none() && self.adressbuch.is_none() && self.druck.is_none();
        let suche = eingabefeld(&self.suche, window, cx).bg(s.ground);
        div()
            .id("band")
            .role(Role::Toolbar)
            .aria_label(t!("Mail"))
            .flex()
            .flex_none()
            .items_center()
            .gap(px(2.))
            .h(px(52.))
            .px(px(ABSTAND_M))
            .child(kopf_knopf("ordner-an", zeichen::ORDNER, t!("Ordner"), "", false, cx).on_click(cx.listener(
                |this, _, _, cx| {
                    this.ordner_an = !this.ordner_an;
                    cx.notify();
                },
            )))
            .child({
                kopf_knopf("neu", zeichen::NEU, t!("Neue E-Mail"), t!("Strg+N"), !eng, cx)
                    // Während man schreibt, ist „Senden" der wichtigste Knopf.
                    .when(self.schreiben.is_none(), |b| {
                        let (grund, schrift) = if s.kontrast { (s.solid, s.on_solid) } else { (s.hero_ink, s.hero) };
                        b.bg(grund).text_color(schrift).drueber(s, move |b| b.bg(grund.opacity(0.88)))
                    })
                    .on_click(tun(Tun::Neu, cx))
            })
            .when(da, |d| {
                d.child(trenner(s).bg(s.hero_line.opacity(0.5)))
                    .child(
                        kopf_knopf("weg", zeichen::LOESCHEN, t!("Löschen"), t!("Entf"), lang, cx)
                            .on_click(tun(Tun::Loeschen, cx)),
                    )
                    .child(
                        kopf_knopf("archiv", zeichen::ARCHIV, t!("Archivieren"), t!("Rücktaste"), lang, cx)
                            .on_click(tun(Tun::Archiv, cx)),
                    )
                    .child(
                        kopf_knopf("wohin", zeichen::VERSCHIEBEN, t!("Verschieben"), t!("Strg+Umschalt+V"), lang, cx)
                            .on_click(tun(Tun::VerschiebenWohin, cx)),
                    )
                    .child(trenner(s).bg(s.hero_line.opacity(0.5)))
                    .child(
                        kopf_knopf("fahne", zeichen::FAHNE, t!("Fahne"), t!("Einfg"), lang, cx).on_click(tun(Tun::FahneWahl, cx)),
                    )
                    .when(!mehrere, |d| {
                        d.child(
                            kopf_knopf("drucken", zeichen::DRUCKEN, t!("Drucken"), t!("Strg+P"), false, cx)
                                .on_click(tun(Tun::Drucken, cx)),
                        )
                    })
            })
            .child(
                kopf_knopf("adressbuch", zeichen::LEUTE, t!("Adressbuch"), t!("Strg+Umschalt+B"), !eng && (lang || !da), cx)
                    .when(self.adressbuch.is_some() && !s.kontrast, |b| b.bg(s.hero_ink.opacity(0.24)))
                    .on_click(tun(Tun::Adressbuch, cx)),
            )
            .child(div().flex_1())
            .child(
                kopf_knopf("suche-eingrenzen", zeichen::FILTER, t!("Suche eingrenzen"), "", false, cx)
                    .when(*self.postfach.frage() != suche::Frage::default() && !s.kontrast, |b| b.bg(s.hero_ink.opacity(0.24)))
                    .on_click(tun(Tun::SuchWahl, cx)),
            )
            .child(suche.w(px(if eng { 180. } else { 280. })))
    }

    /// Über dem Baum, damit es auch bei hundert Ordnern niemand übersieht.
    fn anmeldezeilen(&self, s: Stil, cx: &mut Context<Self>) -> Div {
        div().flex().flex_col().flex_none().children(self.zum_anmelden.iter().enumerate().map(|(i, adresse)| {
            let a = adresse.clone();
            div()
                .id(("zum-anmelden", i))
                .role(Role::Button)
                .aria_label(tf!("Bei {adresse} anmelden"; adresse))
                .flex()
                .flex_none()
                .items_center()
                .gap(px(6.))
                .mb(px(ABSTAND_S))
                .bg(s.surface)
                .when(s.kontrast, |d| d.border_1().border_color(s.ink))
                .p(px(ABSTAND_S))
                .rounded(px(9.))
                .drueber(s, |d| d.bg(s.hauch(0.10)))
                .child(kleinzeichen(zeichen::SCHLOSS, 15.).text_color(s.alert))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(div().schrift(Schrift { staerke: 600., ..SCHRIFT_SECONDARY }).truncate().child(adresse.clone()))
                        .child(div().schrift(SCHRIFT_SMALL).text_color(s.soft).child(t!("Hier klicken und anmelden"))),
                )
                .on_click(cx.listener(move |_, _, _, cx| cx.emit(Anmelden(a.clone()))))
        }))
    }

    fn ordnerbaum(&self, s: Stil, window: &Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let offener = self.postfach.offener();
        let im_baum = self.baum_fokus.is_focused(window);
        let baum = self.postfach.baum();
        let favoriten: Vec<usize> = baum.iter().filter_map(|a| if let Ast::Favorit(i) = a { Some(*i) } else { None }).collect();
        div()
            .id("ordner")
            .role(Role::Tree)
            .aria_label(t!("Ordner"))
            .track_focus(&self.baum_fokus)
            .on_key_down(cx.listener(Self::baum_taste))
            .h_full()
            .flex()
            .flex_col()
            .overflow_y_scroll()
            .track_scroll(&self.baum_rollen)
            .p(px(ABSTAND_S))
            .rounded(px(ECKE_ROW))
            .bg(s.surface)
            .when(s.kontrast, |d| d.border_1().border_color(s.ink))
            .focus_visible(move |d| ring(d, s.ground, s.accent))
            .children(baum.into_iter().enumerate().flat_map(|(n, a)| {
                let feld = self.neuer_ordner.as_ref().filter(|f| f.unter == a).map(|f| self.ordner_feld(f, s, window, cx));
                let zeile = (|| {
                    let (name, art, ordner) = match a {
                        Ast::Favoriten => (t!("Favoriten").to_string(), None, None),
                        Ast::Konto(k) => (self.postfach.konten[k].name.clone(), None, None),
                        Ast::Ordner(i) | Ast::Favorit(i) => {
                            let Some(o) = self.postfach.ordner(i) else { return div().id(("ast", n)).into_any_element() };
                            // Zwei Posteingänge unter Favoriten: Erst das Konto sagt, welcher es ist.
                            let name = match a {
                                Ast::Favorit(_) if o.konto > 0 => {
                                    format!("{} ({})", o.name, self.postfach.konten[o.konto].name.split('@').next().unwrap_or(""))
                                }
                                _ => o.name.clone(),
                            };
                            (name, Some(o.art), Some(i))
                        }
                    };
                    let kopf = ordner.is_none();
                    let zu = self.postfach.ist_zu(a);
                    // Steht der Ordner auch bei den Favoriten, ist nur die Zeile markiert, auf die man klickte.
                    let als = if matches!(self.offen_als, Ast::Favorit(i) if i == offener) {
                        self.offen_als
                    } else {
                        Ast::Ordner(offener)
                    };
                    let gewaehlt = a == als && !self.postfach.sucht();
                    let farbe = if gewaehlt && s.kontrast { s.on_solid } else { s.ink };
                    // Steht er schon oben bei den Favoriten, reicht die Zahl dort.
                    let oben = matches!(a, Ast::Ordner(i) if favoriten.contains(&i));
                    let zahl = ordner.filter(|_| !oben).map_or(0, |i| self.postfach.ungelesen(i));
                    let stark = kopf || zahl > 0 || gewaehlt;
                    let vorlesen = if zahl > 0 { tf!("{name}, {zahl} ungelesen"; name, zahl) } else { name.clone() };
                    div()
                        .id(("ast", n))
                        .role(Role::TreeItem)
                        .aria_label(vorlesen)
                        .aria_level(self.tiefe(a) + 1)
                        .aria_selected(gewaehlt)
                        .when_some(zu, |d, zu| d.aria_expanded(!zu))
                        .when(self.baum_wahl == a, |d| d.aria_active_descendant())
                        .flex()
                        .flex_none()
                        .items_center()
                        .gap(px(6.))
                        .h(px(if kopf { 34. } else { 30. }))
                        .when(kopf && n > 0, |d| d.mt(px(ABSTAND_M)))
                        .pl(px(4. + 14. * self.tiefe(a).saturating_sub(1) as f32))
                        .pr(px(ABSTAND_S))
                        .rounded(px(9.))
                        .schrift(if stark { Schrift { staerke: 600., ..SCHRIFT_SECONDARY } } else { SCHRIFT_SECONDARY })
                        .text_color(farbe)
                        .map(|d| match (gewaehlt, s.kontrast) {
                            (true, true) => d.bg(s.solid),
                            (true, false) => d.bg(s.hauch(0.24)),
                            _ => d.drueber(s, |d| d.bg(s.hauch(0.10))),
                        })
                        // Der Tastaturfokus wandert im Baum, ohne gleich den Ordner zu öffnen.
                        .when(self.baum_wahl == a && !gewaehlt && im_baum, |d| d.bg(s.hauch(0.08)))
                        .child(
                            div().id(("klappe", n)).size(px(18.)).flex_none().flex().items_center().justify_center().when_some(
                                zu,
                                |d, zu| {
                                    d.child(kleinzeichen(if zu { zeichen::ZU } else { zeichen::AUF }, 9.))
                                        .on_click(cx.listener(move |this, _, _, cx| this.klappen(a, !zu, cx)))
                                },
                            ),
                        )
                        .children(art.map(|a| {
                            let farbe = if gewaehlt && s.kontrast { farbe } else { s.ordnerfarbe(a) };
                            kleinzeichen(ordnerzeichen(a), 15.).text_color(farbe)
                        }))
                        .child(div().flex_1().min_w_0().truncate().child(name))
                        .when(zahl > 0, |d| {
                            d.child(
                                div()
                                    .flex_none()
                                    .px(px(7.))
                                    .rounded_full()
                                    .bg(s.solid)
                                    .schrift(Schrift { staerke: 600., ..SCHRIFT_SMALL })
                                    .text_color(s.on_solid)
                                    .child(punkte(zahl)),
                            )
                        })
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.baum_fokus.focus(window, cx);
                            this.baum_wahl = a;
                            match ordner {
                                Some(i) => this.ordner_oeffnen(i, window, cx),
                                None => this.klappen(a, zu == Some(false), cx),
                            }
                        }))
                        .when_some(ordner, |d, i| {
                            d.drag_over::<Zug>(move |d, _, _, _| d.bg(s.hauch(0.32))).on_drop(cx.listener(
                                move |this, z: &Zug, window, cx| {
                                    if z.lauf != this.verbindungen {
                                        return this.melden(
                                            t!("Die Ordner sind gerade neu geladen. Zieh noch einmal."),
                                            false,
                                            cx,
                                        );
                                    }
                                    this.fallen_lassen(&z.mails, i, window, cx)
                                },
                            ))
                        })
                        .when(self.draht.is_some() && a != Ast::Favoriten, |d| {
                            d.on_mouse_down(
                                MouseButton::Right,
                                cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                                    this.baum_wahl = a;
                                    this.ordner_menue(a, e.position, window, cx);
                                }),
                            )
                        })
                        .into_any_element()
                })();
                std::iter::once(zeile).chain(feld)
            }))
    }

    fn zeile(&self, z: usize, s: Stil, cx: &mut Context<Self>) -> AnyElement {
        match self.postfach.zeilen().get(z) {
            Some(Zeile::Mail(i)) => self.mailzeile(z, *i, s, cx),
            Some(Zeile::Gruppe(name)) => {
                let (name, zu) = (name.clone(), self.postfach.gruppe_zu(name));
                div()
                    .id(("gruppe", z))
                    .role(Role::Heading)
                    .aria_level(2)
                    .aria_label(name.clone())
                    .aria_expanded(!zu)
                    .h(px(GRUPPE))
                    .w_full()
                    .flex()
                    .items_center()
                    .gap(px(ABSTAND_S))
                    .px(px(ABSTAND_L))
                    .schrift(Schrift { staerke: 600., ..SCHRIFT_SMALL })
                    .text_color(s.soft)
                    .child(kleinzeichen(if zu { zeichen::ZU } else { zeichen::AUF }, 9.))
                    .child(name.clone())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.postfach.gruppe_klappen(&name);
                        // Die angeklickte Zeile bleibt stehen, nicht die Mail darunter.
                        this.gezeigt = Default::default();
                        this.geaendert(cx);
                    }))
                    .into_any_element()
            }
            None => div().into_any_element(),
        }
    }

    fn mailzeile(&self, z: usize, i: usize, s: Stil, cx: &mut Context<Self>) -> AnyElement {
        let Some(m) = self.postfach.mail(i) else { return div().into_any_element() };
        let gewaehlt = self.postfach.ist_gewaehlt(i);
        let umkehr = gewaehlt && s.kontrast;
        let (ink, soft) = if umkehr { (s.on_solid, s.on_solid) } else { (s.ink, s.soft) };
        let zeit = wann(self.postfach.heute(), m);
        let mut vorlesen = format!("{}{}, {}, {zeit}", if m.gelesen { "" } else { t!("Ungelesen, ") }, m.von, m.betreff);
        for (ja, wort) in [
            (m.wichtig, t!(", wichtig")),
            (m.anhang, t!(", mit Anhang")),
            (m.beantwortet, t!(", beantwortet")),
            (matches!(m.fahne, Fahne::Offen(_)), t!(", mit Fahne")),
            (m.fahne == Fahne::Erledigt, t!(", erledigt")),
        ] {
            if ja {
                vorlesen.push_str(wort);
            }
        }
        for k in &m.kategorien {
            vorlesen.push_str(&format!(", {k}"));
        }
        let faden = self.postfach.faden(i);
        let darunter = faden.is_some_and(|f| f.darunter);
        let ein = if darunter { 20. } else { 0. };
        if let Some(f) = faden.filter(|f| !f.darunter) {
            let neu = if f.ungelesen { t!(", darin Ungelesenes") } else { "" };
            vorlesen.push_str(&tf!(
                ", Unterhaltung mit {} Mails{neu}, {}",
                f.zahl,
                if f.auf { t!("aufgeklappt") } else { t!("zugeklappt") }; neu));
        }
        // In der Suche sagt der Ordner, wo die Mail liegt.
        let zweite = if self.postfach.sucht() {
            self.postfach.ordner(m.ordner).map_or(String::new(), |o| tf!("In „{}“", o.name))
        } else {
            m.vorschau.clone()
        };
        // Gezogen wird die ganze Auswahl, wenn diese Mail dazugehört.
        let zug = match self.postfach.mehrere().filter(|_| gewaehlt) {
            Some(n) => Zug { lauf: self.verbindungen, mails: self.postfach.ausgewaehlt(), betreff: tf!("{n} Mails"; n).into() },
            None => Zug { lauf: self.verbindungen, mails: vec![i], betreff: m.betreff.clone().into() },
        };
        let kompakt = self.ist_kompakt();
        let kopf = if m.gelesen { SCHRIFT_BODY } else { SCHRIFT_HEADLINE };
        div()
            .id(("mail", i))
            .role(Role::ListBoxOption)
            .aria_label(vorlesen)
            .aria_selected(gewaehlt)
            .when(gewaehlt, |d| d.aria_active_descendant())
            .h(px(self.zeile_hoch()))
            .w_full()
            .px(px(ABSTAND_S))
            .py(px(2.))
            .child(
                div()
                    .id("flaeche")
                    .group("mailzeile")
                    .relative()
                    .size_full()
                    .pl(px(62. + ein))
                    .pr(px(ABSTAND_M))
                    .py(px(7.))
                    .rounded(px(ECKE_ROW))
                    .overflow_hidden()
                    .map(|d| match (gewaehlt, s.kontrast) {
                        (true, true) => d.bg(s.solid),
                        (true, false) => d.bg(s.hauch(0.24)),
                        _ => d.drueber(s, |d| d.bg(s.hauch(0.12))),
                    })
                    .child(kreis(&m.von, 36., s).absolute().left(px(16. + ein)).top(px(if kompakt { 8. } else { 11. })))
                    .when(!m.gelesen, |d| {
                        let farbe = if umkehr { s.on_solid } else { s.accent };
                        d.child(
                            div()
                                .absolute()
                                .left(px(4. + ein))
                                .top(px(if kompakt { 22. } else { 25. }))
                                .size(px(8.))
                                .rounded_full()
                                .bg(farbe),
                        )
                    })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .schrift(kopf)
                            .text_color(ink)
                            .child(div().flex_1().min_w_0().truncate().child(m.von.clone()))
                            .children(faden.filter(|f| !f.darunter).map(|f| self.fadenknopf(i, f, umkehr, s, cx)))
                            .children(
                                m.kategorien
                                    .iter()
                                    .take(3)
                                    .map(|k| farbpunkt(if umkehr { s.on_solid } else { self.kategoriefarbe(k, s) })),
                            )
                            .when(m.wichtig, |d| {
                                let farbe = if umkehr { s.on_solid } else { s.alert };
                                d.child(kleinzeichen(zeichen::WICHTIG, 13.).text_color(farbe))
                            })
                            .when(m.anhang, |d| d.child(kleinzeichen(zeichen::ANHANG, 13.).text_color(soft)))
                            .when(m.beantwortet, |d| d.child(kleinzeichen(zeichen::ANTWORT, 13.).text_color(soft)))
                            .child(self.zeilenfahne(i, m.fahne, umkehr, s, cx)),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(px(ABSTAND_S))
                            .schrift(if m.gelesen { SCHRIFT_SECONDARY } else { Schrift { staerke: 600., ..SCHRIFT_SECONDARY } })
                            .text_color(ink)
                            .child(div().flex_1().min_w_0().truncate().child(m.betreff.clone()))
                            .child({
                                let neu = !m.gelesen && !umkehr;
                                div()
                                    .flex_none()
                                    .schrift(Schrift { staerke: if neu { 600. } else { 400. }, ..SCHRIFT_SMALL })
                                    .line_height(px(18.))
                                    .text_color(if neu { s.ordnerfarbe(Ablage::Eingang) } else { soft })
                                    .child(zeit)
                            }),
                    )
                    .when(!kompakt, |d| d.child(div().truncate().schrift(SCHRIFT_SECONDARY).text_color(soft).child(zweite))),
            )
            .on_click(cx.listener(move |this, e: &ClickEvent, window, cx| {
                this.fokus.focus(window, cx);
                this.anklicken(z, e.modifiers(), window, cx);
                // Ein Doppelklick auf einen Entwurf heißt in Outlook: weiterschreiben.
                if e.click_count() == 2 && !e.modifiers().modified() && this.postfach.ist_entwurf() {
                    this.weiterschreiben(window, cx);
                } else if e.click_count() == 2 && !e.modifiers().modified() {
                    this.eigenes_fenster(window, cx);
                }
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                    this.fokus.focus(window, cx);
                    if !this.postfach.ist_gewaehlt(i) {
                        this.oeffnen(z, window, cx);
                    }
                    this.mail_menue(e.position, window, cx);
                }),
            )
            .on_drag(zug, |z, _, _, cx| cx.new(|_| z.clone()))
            .into_any_element()
    }

    /// Wie viele Mails die Unterhaltung hat. Ein Klick klappt sie auf und zu.
    fn fadenknopf(&self, i: usize, f: Faden, umkehr: bool, s: Stil, cx: &mut Context<Self>) -> AnyElement {
        let farbe = match (umkehr, f.ungelesen) {
            (true, _) => s.on_solid,
            (_, true) => s.ordnerfarbe(Ablage::Eingang),
            _ => s.soft,
        };
        div()
            .id(("faden", i))
            .role(Role::Button)
            .aria_label(if f.auf { t!("Unterhaltung zuklappen") } else { t!("Unterhaltung aufklappen") })
            .aria_expanded(f.auf)
            .flex()
            .flex_none()
            .items_center()
            .gap(px(3.))
            .h(px(20.))
            .px(px(6.))
            .rounded(px(6.))
            .schrift(Schrift { staerke: if f.ungelesen { 600. } else { 400. }, ..SCHRIFT_SMALL })
            .text_color(farbe)
            .drueber(s, move |d| d.bg(s.hauch(0.24)))
            .child(kleinzeichen(if f.auf { zeichen::AUF } else { zeichen::ZU }, 9.))
            .child(f.zahl.to_string())
            // Die Zeile dahinter soll davon nicht aufgehen.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                this.fokus.focus(window, cx);
                this.faden_klappen(i, !f.auf, cx);
            }))
            .into_any_element()
    }

    /// Wie in Outlook: Die Fahne einer Mail setzt, erledigt und entfernt ein Klick, ohne sie zu öffnen.
    fn zeilenfahne(&self, i: usize, f: Fahne, umkehr: bool, s: Stil, cx: &mut Context<Self>) -> AnyElement {
        let (z, farbe, neu, hilfe) = match f {
            Fahne::Keine => (zeichen::FAHNE, s.soft, Fahne::Offen(Some(self.heute())), t!("Heute nachverfolgen")),
            Fahne::Offen(_) => (zeichen::FAHNE_VOLL, s.alert, Fahne::Erledigt, t!("Als erledigt markieren")),
            Fahne::Erledigt => (zeichen::HAKEN, s.good, Fahne::Keine, t!("Haken entfernen")),
        };
        div()
            .id(("zeilenfahne", i))
            .role(Role::Button)
            .aria_label(hilfe)
            .flex_none()
            .p(px(3.))
            .m(px(-3.))
            .rounded(px(6.))
            .when(f == Fahne::Keine, |d| d.opacity(0.).group_hover("mailzeile", |d| d.opacity(1.)))
            .drueber(s, move |d| d.bg(s.hauch(0.24)))
            .child(kleinzeichen(z, 13.).text_color(if umkehr { s.on_solid } else { farbe }))
            .tooltip(kurzhilfe(hilfe))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |this, _, _, cx| {
                this.fahne_setzen(&[i], neu, cx);
                cx.stop_propagation();
            }))
            .into_any_element()
    }

    fn spalte(&self, s: Stil, cx: &mut Context<Self>) -> Div {
        let leer = self.postfach.zeilen().is_empty();
        let sucht = self.postfach.sucht();
        let ordner = self.postfach.ordner(self.postfach.offener()).map_or(t!("Mails").into(), |o| o.name.clone());
        let filter = self.postfach.filter();
        let (tag, minute) = self.jetzt();
        let abwesend = self.abwesend.gilt(zeit::Zeit::neu(tag, minute));
        let reiter = |id: &'static str, name: &'static str, wert: Filter, cx: &mut Context<Self>| {
            let an = filter == wert;
            Button::new(id)
                .accessibility_label(name)
                .role(Role::Tab)
                .aria_selected(an)
                .h(px(28.))
                .px(px(10.))
                .flex()
                .items_center()
                .rounded_full()
                .schrift(Schrift { staerke: if an { 600. } else { 400. }, ..SCHRIFT_SECONDARY })
                .text_color(if an && s.kontrast {
                    s.on_solid
                } else if an {
                    s.ink
                } else {
                    s.soft
                })
                .when(an, |b| b.bg(if s.kontrast { s.solid } else { s.hauch(0.16) }))
                .drueber(s, move |b| b.bg(s.hauch(0.24)))
                .focus_visible(move |b| ring(b, s.ground, s.accent))
                .tasten_bleiben()
                .child(name)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.postfach.filtern(wert);
                    this.sicht = Geladen::default();
                    this.mehr(cx);
                    this.geaendert(cx);
                    this.liste.scroll_to_item(this.postfach.stelle().unwrap_or(0), ScrollStrategy::Center);
                }))
        };
        div()
            .flex()
            .flex_col()
            .h_full()
            .child(
                div()
                    .px(px(ABSTAND_L))
                    .pt(px(ABSTAND_S))
                    .pb(px(ABSTAND_S))
                    .flex()
                    .flex_col()
                    .gap(px(ABSTAND_S))
                    .child(
                        ueberschrift("mails", if sucht { t!("Treffer").into() } else { ordner }, SCHRIFT_SECTION, 1).truncate(),
                    )
                    .child(
                        div()
                            .id("filter")
                            .role(Role::TabList)
                            .aria_label(t!("Filter"))
                            .flex()
                            .gap(px(ABSTAND_XS))
                            .child(reiter("alle", t!("Alle#mails"), Filter::Alle, cx))
                            .child(reiter("nur-ungelesen", t!("Ungelesen"), Filter::Ungelesen, cx))
                            .child(reiter("nur-fahne", t!("Mit Fahne"), Filter::Fahne, cx))
                            .child(div().flex_1())
                            .child({
                                let name = if self.kompakt { t!("Mit Vorschau") } else { t!("Kompakt, mehr Mails auf einmal") };
                                band_knopf("dichte", zeichen::DICHTE, name, "", false, cx)
                                    .h(px(28.))
                                    .aria_toggled(if self.kompakt { Toggled::True } else { Toggled::False })
                                    .when(self.kompakt, |b| b.bg(s.hauch(0.24)))
                                    .on_click(cx.listener(|this, _, _, cx| cx.emit(Dichte(!this.kompakt))))
                            })
                            .child(
                                band_knopf("sortieren", zeichen::SORTIEREN, t!("Sortieren"), "", false, cx)
                                    .h(px(28.))
                                    .text_color(s.ink)
                                    .when(self.postfach.sortierung() != Sortierung::Neueste, |b| b.bg(s.hauch(0.24)))
                                    .on_click(cx.listener(|this, _, window, cx| this.tun(Tun::SortierWahl, window, cx))),
                            ),
                    )
                    .when(abwesend, |d| {
                        d.child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(ABSTAND_S))
                                .child(
                                    satz("abwesend", t!("Automatische Antwort ist eingestellt"), SCHRIFT_SECONDARY, s.ink)
                                        .flex_1()
                                        .min_w_0(),
                                )
                                .child(knopf("abwesend-aus", t!("Ausschalten"), Art::Ruhig, cx).h(px(30.)).px(px(12.)).on_click(
                                    cx.listener(|this, _, _, cx| {
                                        let a = this.abwesend.clone();
                                        cx.emit(AntwortSetzen(Abwesend { an: false, zeit: None, ..a }));
                                    }),
                                )),
                        )
                    }),
            )
            .child(if let (true, Stand::Getrennt(grund)) = (leer, &self.stand) {
                div()
                    .px(px(ABSTAND_L))
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap(px(ABSTAND_M))
                    .child(satz("getrennt", grund.clone(), SCHRIFT_BODY, s.alert))
                    .child(
                        knopf("nochmal", t!("Nochmal versuchen"), Art::Voll, cx)
                            .on_click(cx.listener(|this, _, _, cx| this.verbinden(cx))),
                    )
                    .into_any_element()
            } else if leer {
                let laedt = self.stand == Stand::Verbindet
                    || self.sicht.laeuft
                    || self.geladen.get(&self.postfach.offener()).is_some_and(|g| g.laeuft);
                let o = self.postfach.offener();
                let fehlt = self.sicht.fehler || self.geladen.get(&o).is_some_and(|g| g.fehler);
                let voll = filter == Filter::Alle && self.postfach.gesamt(o).is_some_and(|n| n > 0);
                let nicht_geladen = !sucht && !laedt && (fehlt || voll);
                let text = match (sucht, filter) {
                    (false, _) if self.stand == Stand::Verbindet => t!("Ich suche dein Postfach."),
                    (false, _) if laedt => t!("Mails werden geladen."),
                    (true, _) if matches!(self.fernsuche, Fernsuche::Laeuft(..)) => t!("Ich suche auf dem Server."),
                    (true, _) if self.draht.is_some() && matches!(self.fernsuche, Fernsuche::Gescheitert) => {
                        t!("Hier liegt nichts dazu. Die Suche auf dem Server ging nicht.")
                    }
                    (true, _) => t!("Nichts gefunden. Versuch ein anderes Wort."),
                    _ if nicht_geladen => t!("Dieser Ordner ließ sich nicht laden."),
                    (_, Filter::Ungelesen) => t!("Hier ist alles gelesen."),
                    (_, Filter::Fahne) => t!("Hier ist nichts mit Fahne markiert."),
                    _ => t!("Dieser Ordner ist leer."),
                };
                div()
                    .px(px(ABSTAND_L))
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap(px(ABSTAND_M))
                    .child(satz("nichts", text, SCHRIFT_BODY, s.soft))
                    .when(nicht_geladen && self.draht.is_some(), |d| {
                        d.child(knopf("ordner-nochmal", t!("Nochmal versuchen"), Art::Ruhig, cx).on_click(cx.listener(
                            |this, _, _, cx| {
                                let o = this.postfach.offener();
                                this.geladen.entry(o).or_default().fehler = true;
                                this.nachsehen(cx);
                                cx.notify();
                            },
                        )))
                    })
                    .into_any_element()
            } else {
                div()
                    .id("liste")
                    .role(Role::ListBox)
                    .aria_label(t!("Mails"))
                    .track_focus(&self.fokus)
                    .on_key_down(cx.listener(Self::taste))
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .mb(px(4.))
                    .rounded(px(ECKE_FIELD))
                    .focus_visible(move |d| ring(d, s.ground, s.accent))
                    .child(
                        v_virtual_list(cx.entity(), "mails", self.hoehen.clone(), move |this, bereich, _, cx| {
                            // Kurz vor dem Ende schon das nächste Stück holen.
                            if this.draht.is_some() && !this.postfach.sucht() && bereich.end + 20 > this.postfach.zeilen().len() {
                                this.mehr(cx);
                            }
                            bereich.map(|z| this.zeile(z, s, cx)).collect::<Vec<_>>()
                        })
                        .track_scroll(&self.liste),
                    )
                    .child(div().absolute().inset_0().child(Scrollbar::vertical(&self.liste)))
                    .into_any_element()
            })
    }

    fn name_knopf(
        &self,
        id: impl Into<ElementId>,
        wer: &Wer,
        text: String,
        schrift: Schrift,
        s: Stil,
        cx: &mut Context<Self>,
    ) -> Button {
        let offen = self.person.as_ref().is_some_and(|p| p.wer == *wer);
        let wer = wer.clone();
        let adresse = wer.adresse.clone();
        Button::new(id)
            .accessibility_label(tf!("{text}, frei oder beschäftigt?"; text))
            .aria_expanded(offen)
            .max_w_full()
            .flex_none()
            .schrift(schrift)
            .px(px(6.))
            .rounded(px(8.))
            .when(offen, |b| if s.kontrast { b.border_1().border_color(s.ink) } else { b.bg(s.hauch(0.24)) })
            .drueber(s, move |b| b.bg(s.hauch(0.16)))
            .focus_visible(move |b| ring(b, s.surface, s.accent))
            .child(div().truncate().child(text))
            .on_click(cx.listener(move |this, _, _, cx| this.person_zeigen(wer.clone(), cx)))
            // Für alle, die nur schnell die Adresse wollen.
            .on_mouse_down(MouseButton::Right, cx.listener(move |this, _, _, cx| this.kopieren(&adresse, cx)))
    }

    fn empfaenger(
        &self,
        id: &'static str,
        vorne: &'static str,
        leute: &[Wer],
        s: Stil,
        cx: &mut Context<Self>,
    ) -> Option<Stateful<Div>> {
        let viele = leute.len() > EMPFAENGER;
        let mehr = if self.alle_empfaenger { 0 } else { leute.len().saturating_sub(EMPFAENGER) };
        let knopf = if mehr > 0 { tf!("und {mehr} weitere"; mehr) } else { t!("Weniger zeigen").into() };
        (!leute.is_empty()).then(|| {
            div()
                .id(vorne)
                // Ein großer Verteiler ließe sonst keinen Platz für die Mail.
                .max_h(px(120.))
                .overflow_y_scroll()
                .flex()
                .flex_wrap()
                .items_center()
                .schrift(SCHRIFT_SECONDARY)
                .text_color(s.soft)
                .child(div().w(px(24.)).flex_none().child(vorne))
                .children(
                    leute[..leute.len() - mehr]
                        .iter()
                        .enumerate()
                        .map(|(i, w)| self.name_knopf((id, i), w, w.text().to_string(), SCHRIFT_SECONDARY, s, cx)),
                )
                .when(viele, |d| {
                    d.child(
                        Button::new((id, usize::MAX))
                            .accessibility_label(knopf.clone())
                            .px(px(6.))
                            .rounded(px(8.))
                            .text_color(s.ink)
                            .drueber(s, move |b| b.bg(s.hauch(0.16)))
                            .focus_visible(move |b| ring(b, s.surface, s.accent))
                            .child(knopf)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.alle_empfaenger = !this.alle_empfaenger;
                                cx.notify();
                            })),
                    )
                })
        })
    }

    /// Klappt im Kopf der Mail auf, nicht darüber: Über dem WebView2 kann nichts liegen.
    fn person_flaeche(&self, p: &Angeklickt, schmal: bool, s: Stil, cx: &mut Context<Self>) -> Stateful<Div> {
        let jetzt = self.jetzt();
        let farbe = |l: Lage| match l {
            Lage::Frei => s.good,
            Lage::Anderswo => s.soft,
            Lage::Vorbehalt => s.accent,
            Lage::Beschaeftigt => s.alert,
            Lage::Abwesend => s.ordnerfarbe(Ablage::Archiv),
        };
        let (satz_text, punkt, zeiten) = match &p.auskunft {
            None => (t!("Wird nachgesehen.").to_string(), None, None),
            Some(Auskunft { zeiten: Err(grund), .. }) => (grund.clone(), None, None),
            Some(Auskunft { zeiten: Ok(z), .. }) => (frei::satz(z, jetzt), Some(farbe(frei::stand(z, jetzt).0)), Some(z)),
        };
        let info = p.auskunft.as_ref().map_or("", |a| &a.info);
        let info = if info.is_empty() { p.wer.adresse.clone() } else { format!("{info}, {}", p.wer.adresse) };
        let adresse = p.wer.adresse.clone();
        let anteil = |m: u16| f32::from(m - TAG_AB) / f32::from(TAG_BIS - TAG_AB);
        div()
            .id("person")
            .role(Role::Group)
            .aria_label(format!("{}: {satz_text}", p.wer.text()))
            .flex()
            .when(schmal, |d| d.flex_col())
            .gap(px(ABSTAND_L))
            .p(px(ABSTAND_M))
            .rounded(px(ECKE_FIELD))
            .bg(s.ground)
            .when(s.kontrast, |d| d.border_1().border_color(s.ink))
            .child(
                div().flex().items_center().gap(px(ABSTAND_M)).min_w_0().child(kreis(p.wer.text(), 40., s)).child(
                    div()
                        .min_w_0()
                        .child(satz("person-name", p.wer.text().to_string(), SCHRIFT_HEADLINE, s.ink).truncate())
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(7.))
                                .children(punkt.map(|f| div().size(px(9.)).flex_none().rounded_full().bg(f)))
                                .child(satz("person-stand", satz_text, SCHRIFT_BODY, s.ink).min_w_0()),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(ABSTAND_XS))
                                .child(satz("person-info", info, SCHRIFT_SMALL, s.soft).min_w_0().truncate())
                                .when(adresse.contains('@'), |d| {
                                    d.child(
                                        Button::new("kopieren")
                                            .accessibility_label(t!("Mailadresse kopieren"))
                                            .schrift(Schrift { staerke: 600., ..SCHRIFT_SMALL })
                                            .flex()
                                            .flex_none()
                                            .items_center()
                                            .gap(px(5.))
                                            .px(px(8.))
                                            .py(px(3.))
                                            .rounded(px(8.))
                                            .text_color(s.ink)
                                            .drueber(s, move |b| b.bg(s.hauch(0.16)))
                                            .focus_visible(move |b| ring(b, s.ground, s.accent))
                                            .child(kleinzeichen(if p.kopiert { zeichen::HAKEN } else { zeichen::KOPIEREN }, 12.))
                                            .child(if p.kopiert { t!("Kopiert") } else { t!("Kopieren") })
                                            .on_click(cx.listener(move |this, _, _, cx| this.kopieren(&adresse, cx))),
                                    )
                                }),
                        ),
                ),
            )
            .children(zeiten.map(|z| {
                div()
                    .flex_1()
                    .min_w(px(200.))
                    .max_w(px(560.))
                    .flex()
                    .flex_col()
                    .justify_center()
                    .gap(px(ABSTAND_XS))
                    .child(satz("person-heute", t!("Heute"), SCHRIFT_SMALL, s.soft))
                    .child(
                        div()
                            .relative()
                            .h(px(14.))
                            .w_full()
                            .rounded(px(4.))
                            .overflow_hidden()
                            .bg(s.hauch(0.16))
                            .when(s.kontrast, |d| d.border_1().border_color(s.ink))
                            .children(frei::balken(z, jetzt.0, TAG_AB, TAG_BIS).into_iter().map(|(a, b, l)| {
                                div().absolute().top_0().h_full().left(relative(a)).w(relative(b - a)).bg(farbe(l))
                            }))
                            .when((TAG_AB..TAG_BIS).contains(&jetzt.1), |d| {
                                d.child(div().absolute().top_0().h_full().w(px(2.)).left(relative(anteil(jetzt.1))).bg(s.ink))
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .justify_between()
                            .schrift(SCHRIFT_SMALL)
                            .text_color(s.soft)
                            .children([7, 10, 13, 16, 19].map(|h| div().child(format!("{h}:00")))),
                    )
            }))
    }

    /// Alle Anhänge als Kacheln, mit demselben Zeichen wie im Explorer.
    /// Eine Zeile. Was nicht hineinpasst, zeigt der Knopf am Ende, damit der Text der Mail nicht nach unten rutscht.
    fn anhangzeile(&self, m: &Mail, platz: f32, s: Stil, cx: &mut Context<Self>) -> Div {
        const BREIT: f32 = 230.;
        let alle = m.anhaenge.len();
        let auf = self.anhaenge_auf.as_ref() == Some(&m.id);
        let passen = |platz: f32| (((platz + ABSTAND_S) / (BREIT + ABSTAND_S)) as usize).max(1);
        let zeigen = if alle <= passen(platz) || auf { alle } else { passen(platz - 110.) };
        let mehr = (alle > passen(platz)).then(|| {
            let text = if auf { t!("Weniger").to_string() } else { tf!("{} weitere", alle - zeigen) };
            let id = m.id.clone();
            knopf("anhaenge-mehr", text, Art::Ruhig, cx).h(px(32.)).px(px(12.)).aria_expanded(auf).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.anhaenge_auf = (!auf).then(|| id.clone());
                    cx.notify();
                },
            ))
        });
        let liste = m.anhaenge.iter().take(zeigen).enumerate();
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(ABSTAND_S))
            .children(liste.map(|(i, a)| {
                let laedt = self.laden.contains(&a.id);
                let unten = if laedt { t!("wird geladen").to_string() } else { a.groesse() };
                div()
                    .flex()
                    .items_center()
                    .max_w(px(BREIT))
                    .h(px(32.))
                    .rounded(px(ECKE_FIELD))
                    .bg(s.ground)
                    .when(s.kontrast, |d| d.border_1().border_color(s.ink))
                    .child(
                        Button::new(("anhang", i))
                            .accessibility_label(tf!("Anhang {}, {unten}, öffnen", a.name; unten))
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .justify_start()
                            .gap(px(ABSTAND_S))
                            .pl(px(10.))
                            .pr(px(4.))
                            .h_full()
                            .rounded(px(ECKE_FIELD))
                            .drueber(s, move |b| b.bg(s.hauch(0.16)))
                            .focus_visible(move |b| ring(b, s.surface, s.accent))
                            .child(match datei::bild(&a.name) {
                                Some(b) => b.into_any_element(),
                                None => kleinzeichen(zeichen::ANHANG, 16.).into_any_element(),
                            })
                            .child(div().min_w_0().truncate().schrift(SCHRIFT_SECONDARY).text_color(s.ink).child(a.name.clone()))
                            .child(div().flex_none().schrift(SCHRIFT_SMALL).text_color(s.soft).child(unten))
                            .tooltip(kurzhilfe(a.name.clone()))
                            .on_click(cx.listener(move |this, _, _, cx| this.anhang_oeffnen(i, cx)))
                            .on_mouse_down(
                                MouseButton::Right,
                                cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                                    this.anhang_menue(i, e.position, window, cx)
                                }),
                            ),
                    )
                    .child(
                        Button::new(("anhang-mehr", i))
                            .accessibility_label(tf!("Mehr zu {}", a.name))
                            .flex_none()
                            .size(px(28.))
                            .mr(px(4.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(8.))
                            .text_color(s.soft)
                            .drueber(s, move |b| b.bg(s.hauch(0.16)))
                            .focus_visible(move |b| ring(b, s.surface, s.accent))
                            .child(kleinzeichen(zeichen::AUF, 10.))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                let ort = window.mouse_position();
                                this.anhang_menue(i, ort, window, cx);
                            })),
                    )
            }))
            .children(mehr)
    }

    fn linkzeile(&self, ziel: &str, s: Stil, cx: &mut Context<Self>) -> Stateful<Div> {
        let host = deskpulse_kern::text::host(ziel).unwrap_or_default();
        let (auf, kopie) = (ziel.to_string(), ziel.to_string());
        let mail = self.postfach.offene().and_then(|m| if let Inhalt::Html(h) = &m.inhalt { Some(h.as_str()) } else { None });
        let warnung = schutz::link(ziel, mail);
        div()
            .id("link")
            .role(Role::Group)
            .aria_label(tf!("Der Link führt zu {host}"; host))
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(ABSTAND_S))
            .p(px(ABSTAND_M))
            .rounded(px(ECKE_FIELD))
            .bg(s.ground)
            .when(s.kontrast, |d| d.border_1().border_color(s.ink))
            .child(
                div()
                    .flex_1()
                    // Der Name wird nie abgeschnitten: Wem er gehört, steht am Ende.
                    .min_w(px(320.))
                    .child(satz("link-host", tf!("Der Link führt zu {host}"; host), SCHRIFT_HEADLINE, s.ink))
                    .child(satz("link-ziel", ziel.to_string(), SCHRIFT_SMALL, s.soft).truncate())
                    .children(warnung.map(|w| satz("link-warnung", tf!("Vorsicht: {w}"; w), SCHRIFT_BODY, s.alert))),
            )
            .child(knopf("link-zu", t!("Schließen"), Art::Ruhig, cx).on_click(cx.listener(|this, _, window, cx| {
                this.link = None;
                this.tasten_zurueck(window, cx);
            })))
            .child(knopf("link-kopieren", t!("Kopieren"), Art::Ruhig, cx).on_click(cx.listener(move |this, _, window, cx| {
                draussen::kopieren(kopie.clone(), cx);
                this.link = None;
                this.tasten_zurueck(window, cx);
                this.melden(t!("Link kopiert."), false, cx);
            })))
            .child(knopf("link-auf", t!("Öffnen"), Art::Ruhig, cx).on_click(cx.listener(move |this, _, window, cx| {
                draussen::im_browser(&auf, cx);
                this.link = None;
                this.tasten_zurueck(window, cx);
            })))
    }

    fn adressbuch_flaeche(&self, b: &Adressbuch, schmal: bool, s: Stil, window: &Window, cx: &mut Context<Self>) -> Div {
        let kurz = b.text.chars().count() < 2;
        if let Some((form, _)) = &b.form {
            return div()
                .size_full()
                .overflow_hidden()
                .px(px(ABSTAND_XL))
                .child(div().id("kontakt-rollen").size_full().overflow_y_scroll().pb(px(ABSTAND_L)).child(form.clone()));
        }
        // Die eigenen stehen vorn, ohne Text alle.
        let eigene = self.eigene_passen(&b.text);
        let hinweis = match &b.treffer {
            _ if kurz && !eigene.is_empty() => {
                Some(t!("Deine Kontakte. Tipp mindestens zwei Buchstaben, dann kommt die Firma dazu.").into())
            }
            _ if kurz => Some(t!("Tipp mindestens zwei Buchstaben.").to_string()),
            None => Some(t!("Wird gesucht.").into()),
            Some(Err(f)) => Some(f.clone()),
            Some(Ok(l)) if l.is_empty() && !eigene.is_empty() => None,
            Some(Ok(l)) if l.is_empty() => Some(t!("Niemand gefunden.").into()),
            Some(Ok(l)) if l.len() >= TREFFER => {
                Some(tf!("Mindestens {TREFFER} Treffer. Tipp mehr, dann werden es weniger."; TREFFER))
            }
            _ => None,
        };
        let leute = b.treffer.as_ref().and_then(|t| t.as_ref().ok()).map_or(&[][..], |l| l);
        let doppelt = |p: &Person| eigene.iter().any(|k| k.adresse.eq_ignore_ascii_case(&p.adresse));
        let als_person = |k: &Kontakt| Person {
            name: k.name.clone(),
            adresse: k.adresse.clone(),
            abteilung: k.firma.clone(),
            telefon: [&*k.telefon, &k.handy].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join(", "),
        };
        let vorn = eigene.iter().map(|k| (als_person(k), Some((*k).clone())));
        let zeilen: Vec<_> = vorn
            .chain(leute.iter().filter(|p| !doppelt(p)).map(|p| (p.clone(), None)))
            .enumerate()
            .map(|(i, (p, eigener))| {
                let wer = Wer { name: p.name.clone(), adresse: p.adresse.clone() };
                let offen = self.person.as_ref().filter(|o| o.wer == wer);
                let info =
                    [&p.abteilung, &p.telefon].into_iter().filter(|t| !t.is_empty()).cloned().collect::<Vec<_>>().join(", ");
                let karte = offen.map(|o| self.person_flaeche(o, schmal, s, cx));
                let auf = karte.is_some();
                div()
                    .flex_none()
                    .rounded(px(ECKE_ROW))
                    .when(auf, |d| d.bg(s.surface).p(px(ABSTAND_S)))
                    .when(auf && s.kontrast, |d| d.border_1().border_color(s.ink))
                    .child(
                        Button::new(("person-zeile", i))
                            .accessibility_label(
                                [wer.text(), info.as_str(), t!("frei oder beschäftigt?")]
                                    .into_iter()
                                    .filter(|t| !t.is_empty())
                                    .collect::<Vec<_>>()
                                    .join(", "),
                            )
                            .aria_expanded(auf)
                            .w_full()
                            .flex()
                            .items_center()
                            .justify_start()
                            .gap(px(ABSTAND_M))
                            .px(px(ABSTAND_M))
                            .py(px(8.))
                            .rounded(px(ECKE_FIELD))
                            .drueber(s, move |b| b.bg(s.hauch(0.12)))
                            .focus_visible(move |b| ring(b, s.ground, s.accent))
                            .child(kreis(wer.text(), 36., s))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .child(div().truncate().schrift(SCHRIFT_BODY).text_color(s.ink).child(wer.text().to_string()))
                                    .child(
                                        div()
                                            .truncate()
                                            .schrift(SCHRIFT_SECONDARY)
                                            .text_color(s.soft)
                                            .child(if info.is_empty() { p.adresse.clone() } else { info }),
                                    ),
                            )
                            .on_click(cx.listener(move |this, _, _, cx| this.person_zeigen(wer.clone(), cx))),
                    )
                    .children(karte)
                    .children(eigener.filter(|_| auf).map(|k| {
                        div().flex().p(px(ABSTAND_M)).child(
                            knopf("kontakt-bearbeiten", t!("Bearbeiten"), Art::Ruhig, cx).on_click(
                                cx.listener(move |this, _, window, cx| this.kontakt_oeffnen(Some(k.clone()), window, cx)),
                            ),
                        )
                    }))
            })
            .collect();
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap(px(ABSTAND_M))
            .px(px(ABSTAND_XL))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(ABSTAND_S))
                    .child(ueberschrift("adressbuch-titel", t!("Adressbuch"), SCHRIFT_SECTION, 1).flex_1())
                    .when(self.kontakte.is_some(), |d| {
                        d.child(
                            knopf("kontakt-neu", t!("Neuer Kontakt"), Art::Ruhig, cx)
                                .on_click(cx.listener(|this, _, window, cx| this.kontakt_oeffnen(None, window, cx))),
                        )
                    })
                    .child(
                        knopf("adressbuch-zu", t!("Schließen"), Art::Ruhig, cx)
                            .on_click(cx.listener(|this, _, window, cx| this.adressbuch_oeffnen(window, cx))),
                    ),
            )
            .child(eingabefeld(&b.suche, window, cx).flex_none().max_w(px(720.)))
            .children(hinweis.map(|h| satz("adressbuch-hinweis", h, SCHRIFT_SECONDARY, s.soft).flex_none()))
            .child(
                div()
                    .id("leute")
                    .flex_1()
                    .min_h_0()
                    .max_w(px(900.))
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .pb(px(ABSTAND_L))
                    .children(zeilen),
            )
    }

    fn lesen(&self, niedrig: bool, schmal: bool, platz: f32, s: Stil, cx: &mut Context<Self>) -> Div {
        if let Some(n) = self.postfach.mehrere() {
            return div()
                .size_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(ABSTAND_M))
                .child(satz("mehrere", tf!("{n} Mails ausgewählt"; n), SCHRIFT_SECTION, s.ink))
                .child(
                    band_knopf("aufheben", zeichen::WEG, t!("Auswahl aufheben"), t!("Esc"), true, cx)
                        .bg(s.hauch(0.16))
                        .on_click(Self::klick(Tun::AuswahlAufheben, cx)),
                );
        }
        let Some(m) = self.postfach.offene() else {
            return div().size_full().flex().items_center().justify_center().child(satz(
                "leer",
                t!("Wähl links eine Mail aus."),
                SCHRIFT_BODY,
                s.soft,
            ));
        };
        let ist_html = matches!(m.inhalt, Inhalt::Html(_));
        let entwurf = self.postfach.ist_entwurf();
        let dunkel = s.ground.l < 0.5;
        let wahl = |id: &'static str, text: &'static str, a: Ansicht, cx: &mut Context<Self>| {
            let an = self.ansicht == a;
            Button::new(id)
                .accessibility_label(text)
                .role(Role::RadioButton)
                .aria_toggled(if an { Toggled::True } else { Toggled::False })
                .h(px(28.))
                .px(px(ABSTAND_M))
                .flex()
                .items_center()
                .rounded_full()
                .schrift(Schrift { staerke: if an { 600. } else { 400. }, ..SCHRIFT_SECONDARY })
                .text_color(if an { s.ink } else { s.soft })
                .when(an, |b| b.bg(s.hauch(0.24)))
                .drueber(s, move |b| b.bg(s.hauch(0.24)))
                .focus_visible(move |b| ring(b, s.surface, s.accent))
                .child(text)
                .on_click(cx.listener(move |this, _, _, cx| this.ansicht_waehlen(a, cx)))
        };
        let gesperrt = match &m.inhalt {
            Inhalt::Html(h) => {
                !self.bilder && self.ansicht != Ansicht::Einfach && !s.kontrast && self.gemerkt.borrow_mut().netz(self.lauf, h)
            }
            _ => false,
        };
        let antwort = |id: &'static str, z, name, taste, art: Antwort, cx: &mut Context<Self>| {
            band_knopf(id, z, name, taste, platz >= 470. || (art == Antwort::Absender && !(niedrig && gesperrt)), cx)
                .bg(s.hauch(0.16))
                .drueber(s, move |b| b.bg(s.hauch(0.24)))
                .on_click(cx.listener(move |this, _, window, cx| this.tun(Tun::Antwort(art), window, cx)))
        };
        let knoepfe = if entwurf {
            vec![
                band_knopf("weiterschreiben", zeichen::STIFT, t!("Weiterschreiben"), "", true, cx)
                    .bg(s.hauch(0.16))
                    .on_click(cx.listener(|this, _, window, cx| this.weiterschreiben(window, cx))),
            ]
        } else {
            vec![
                antwort("antworten", zeichen::ANTWORT, t!("Antworten"), t!("Strg+R"), Antwort::Absender, cx),
                antwort("allen", zeichen::ALLE, t!("Allen antworten"), t!("Strg+Umschalt+R"), Antwort::Alle, cx),
                antwort("weiter", zeichen::WEITER, t!("Weiterleiten"), t!("Strg+F"), Antwort::Weiter, cx),
            ]
        };
        let bilder_knopf = |zeigen: bool, cx: &mut Context<Self>| {
            zeigen.then(|| {
                knopf("bilder", t!("Bilder laden"), Art::Ruhig, cx).h(px(30.)).px(px(14.)).on_click(cx.listener(
                    |this, _, window, cx| {
                        this.bilder = true;
                        this.tasten_zurueck(window, cx);
                    },
                ))
            })
        };
        let (eigene, junk) = (schutz::mit_kollege(self.eigene_adressen(), &m.adresse, m.innen), self.ist_junk());
        let aussen = schutz::von_aussen(&m.adresse, &eigene) == Some(true);
        // Beides kann zugleich stimmen, dann steht auch beides da.
        let warnung = [
            m.gefaelscht.then(|| {
                let wer = if m.adresse.is_empty() { &m.von } else { &m.adresse };
                tf!("Die Prüfung im Mailserver ist fehlgeschlagen. Vielleicht kommt die Mail gar nicht von {wer}."; wer)
            }),
            schutz::absender(&m.von, &m.adresse, &eigene),
        ];
        let von = if m.adresse.is_empty() { m.von.clone() } else { format!("{} <{}>", m.von, m.adresse) };
        let kopf = div()
            .flex()
            .flex_col()
            .flex_none()
            .gap(px(ABSTAND_S))
            .mx(px(ABSTAND_M))
            .mb(px(ABSTAND_S))
            .px(px(if niedrig { ABSTAND_M } else { ABSTAND_L }))
            .py(px(ABSTAND_M))
            .rounded(px(ECKE_ROW))
            .bg(s.surface)
            .when(s.kontrast, |d| d.border_1().border_color(s.ink))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(ABSTAND_S))
                    .when(schmal, |d| {
                        d.child(
                            band_knopf("zurueck", zeichen::LINKS, t!("Zurück zur Liste"), t!("Esc"), false, cx)
                                .on_click(cx.listener(|this, _, window, cx| this.schliessen(window, cx))),
                        )
                    })
                    .child(ueberschrift("betreff", m.betreff.clone(), SCHRIFT_SECTION, 1).flex_1().min_w_0()),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(ABSTAND_M))
                    .child(kreis(&m.von, 40., s))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            // Der Knopf hat einen Rand für die Fläche unter der Maus, der Text soll trotzdem bündig stehen.
                            .child(div().flex().ml(px(-6.)).text_color(s.ink).child(self.name_knopf(
                                "absender",
                                &Wer { name: m.von.clone(), adresse: m.adresse.clone() },
                                von,
                                SCHRIFT_HEADLINE,
                                s,
                                cx,
                            )))
                            .children(self.empfaenger("an", t!("An"), &m.an, s, cx))
                            .children(self.empfaenger("cc", t!("Cc"), &m.cc, s, cx)),
                    )
                    .child(
                        div()
                            .flex_none()
                            .flex()
                            .flex_col()
                            .items_end()
                            .child(satz("wann", format!("{}, {}", m.tag, m.uhr), SCHRIFT_SECONDARY, s.soft))
                            .when(m.wichtig, |d| {
                                let z = kleinzeichen(zeichen::WICHTIG, 12.).text_color(s.alert);
                                d.child(div().flex().items_center().gap(px(5.)).child(z).child(satz(
                                    "wichtig",
                                    t!("Wichtig"),
                                    SCHRIFT_SECONDARY,
                                    s.ink,
                                )))
                            })
                            .when(aussen, |d| d.child(satz("aussen", t!("Von außerhalb"), SCHRIFT_SMALL, s.soft)))
                            .children(self.nachverfolgen(m.fahne).map(|(text, spaet)| {
                                let z = if m.fahne == Fahne::Erledigt { zeichen::HAKEN } else { zeichen::FAHNE_VOLL };
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(5.))
                                    .child(kleinzeichen(z, 12.).text_color(if m.fahne == Fahne::Erledigt {
                                        s.good
                                    } else {
                                        s.alert
                                    }))
                                    .child(satz("nachverfolgen", text, SCHRIFT_SECONDARY, if spaet { s.alert } else { s.ink }))
                            })),
                    ),
            )
            .when(!m.kategorien.is_empty(), |d| {
                d.child(div().flex().flex_wrap().gap(px(ABSTAND_XS)).children(m.kategorien.iter().enumerate().map(|(i, k)| {
                    let farbe = self.kategoriefarbe(k, s);
                    div()
                        .id(("kategorie", i))
                        .role(Role::Label)
                        .aria_label(tf!("Kategorie {k}"; k))
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .px(px(10.))
                        .py(px(2.))
                        .rounded_full()
                        .schrift(SCHRIFT_SMALL)
                        .text_color(s.ink)
                        .bg(if s.kontrast { s.ground } else { farbe.opacity(0.18) })
                        .when(s.kontrast, |d| d.border_1().border_color(s.ink))
                        .child(farbpunkt(farbe))
                        .child(k.clone())
                })))
            })
            .children(warnung.into_iter().flatten().enumerate().map(|(i, w)| {
                div()
                    .flex()
                    .items_start()
                    .gap(px(ABSTAND_S))
                    .child(kleinzeichen(zeichen::WICHTIG, 14.).flex_none().mt(px(3.)).text_color(s.alert))
                    .child(satz(("absender-warnung", i), tf!("Vorsicht: {w}"; w), SCHRIFT_BODY, s.alert).flex_1().min_w_0())
            }))
            .children(m.einladung.as_ref().map(|e| self.einladungzeile(e, s, cx)))
            .children(self.person.as_ref().map(|p| self.person_flaeche(p, schmal, s, cx)))
            .when(!m.anhaenge.is_empty(), |d| d.child(self.anhangzeile(m, platz - 2. * (ABSTAND_M + ABSTAND_L), s, cx)))
            .children(self.link.as_ref().map(|l| self.linkzeile(l, s, cx)))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(ABSTAND_XS))
                    .children(knoepfe)
                    .children(bilder_knopf(gesperrt && niedrig, cx).map(|b| b.tooltip(kurzhilfe(t!(BILDER_AUS)))))
                    .child(div().flex_1())
                    .when(junk, |d| {
                        d.child(satz("junk", t!("Junk: nur Text, Links und Bilder bleiben zu."), SCHRIFT_SECONDARY, s.soft))
                    })
                    .when(ist_html && !s.kontrast && !junk, |d| {
                        d.child(
                            div()
                                .id("ansicht")
                                .role(Role::RadioGroup)
                                .aria_label(t!("Ansicht"))
                                .flex()
                                .gap(px(2.))
                                .child(wahl("original", t!("Original"), Ansicht::Original, cx))
                                .when(dunkel, |d| d.child(wahl("hell", t!("Auf Weiß"), Ansicht::Hell, cx)))
                                .child(wahl("einfach", t!("Nur Text"), Ansicht::Einfach, cx)),
                        )
                    }),
            )
            .when(gesperrt && !niedrig, |d| {
                d.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(ABSTAND_M))
                        .child(satz("gesperrt", t!(BILDER_AUS), SCHRIFT_SMALL, s.soft).flex_1().min_w_0())
                        .children(bilder_knopf(true, cx)),
                )
            });
        let original = self.original.as_ref().filter(|_| self.soll(s).is_some());
        let solange_text = original.is_some_and(|o| o.laedt && o.solange_text);
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(kopf)
            .when(ist_html, |d| {
                d.children(self.web_fehler.clone().map(|f| {
                    satz("web-fehler", tf!("{f} Darum nur der Text."; f), SCHRIFT_SMALL, s.soft).px(px(ABSTAND_XL)).flex_none()
                }))
            })
            .when(solange_text, |d| {
                d.child(
                    satz("web-dauert", t!("Die Gestaltung kommt gleich."), SCHRIFT_SMALL, s.soft).px(px(ABSTAND_XL)).flex_none(),
                )
            })
            .child(match original {
                Some(o) => {
                    let text = solange_text.then(|| self.textflaeche(m, s, cx));
                    self.original_flaeche(o, self.menue.is_none() && !self.verdeckt, text, s)
                }
                None if self.soll(s).is_some() => div().into_any_element(),
                None => self.textflaeche(m, s, cx),
            })
    }

    /// Die Mail ohne WebView2.
    fn textflaeche(&self, m: &Mail, s: Stil, cx: &mut Context<Self>) -> AnyElement {
        let quelle = match &m.inhalt {
            Inhalt::Text(t) => html::aus_text(t),
            Inhalt::Html(h) => self.gemerkt.borrow_mut().einfach(self.lauf, h),
            Inhalt::Fehlt => html::aus_text(t!("Mail wird geladen.")),
            Inhalt::Fehler(f) => html::aus_text(f),
        };
        div()
            .flex_1()
            .min_h_0()
            .w_full()
            .pl(px(34.))
            .pr(px(ABSTAND_XL))
            .pt(px(ABSTAND_S))
            .schrift(SCHRIFT_BODY)
            .text_color(s.ink)
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, e: &MouseDownEvent, window, cx| this.text_menue(e.position, window, cx)),
            )
            .child(div().size_full().max_w(px(720.)).child(Self::mailtext(("text", self.lauf), quelle, cx)))
            .into_any_element()
    }

    /// Text einer Mail mit Listen, Tabellen und Links, zum Lesen und Markieren.
    fn mailtext(id: impl Into<ElementId>, quelle: String, cx: &mut Context<Self>) -> TextView {
        let hier = cx.entity().downgrade();
        TextView::html(id, quelle)
            .style(TextViewStyle::from_theme(&Theme::global(cx)))
            .selectable(true)
            .scrollable(true)
            // Ohne das hier gäbe die Bibliothek jeden Link gleich an Windows weiter, auch `file:`.
            .on_link_click(move |ziel, klick, window, cx| {
                let rechts = matches!(klick, ClickEvent::Mouse(k) if k.up.button == MouseButton::Right);
                if !rechts {
                    let _ = hier.update(cx, |this, cx| this.link_geklickt(ziel.to_string(), window, cx));
                }
            })
            .image_source(|adresse| bild(adresse))
    }

    /// Die Mail, auf die gerade jemand antwortet. Exchange hängt sie beim Senden selbst darunter.
    fn alte_mail(&self, x: &Schreiben, niedrig: bool, s: Stil, window: &Window, cx: &mut Context<Self>) -> Option<Div> {
        if self.draht.is_none() || (x.auf.is_none() && x.auf_id.is_none()) {
            return None;
        }
        let kennung = x.auf_id.as_deref();
        let m = x.auf.and_then(|i| self.postfach.mail(i)).or_else(|| self.postfach.mail_mit(kennung?));
        let Some(m) = m else {
            let text = t!("Die ursprüngliche Mail hängt der Server beim Senden darunter.");
            return Some(div().flex_none().child(satz("darunter", text, SCHRIFT_SMALL, s.soft)));
        };
        let auf = x.alte_auf.unwrap_or(!niedrig);
        let quelle = match &m.inhalt {
            Inhalt::Text(t) => html::aus_text(t),
            Inhalt::Html(h) => x.alte_text.borrow_mut().einfach(0, h),
            Inhalt::Fehlt => html::aus_text(t!("Mail wird geladen.")),
            Inhalt::Fehler(f) => html::aus_text(f),
        };
        let name = tf!("Darunter kommt die Mail von {}, {}, {}", m.von, m.tag, m.uhr);
        let knopf = Button::new("alte-mail")
            .accessibility_label(name.clone())
            .aria_expanded(auf)
            .flex()
            .flex_none()
            .items_center()
            .justify_start()
            .gap(px(ABSTAND_S))
            .h(px(28.))
            .px(px(ABSTAND_S))
            .rounded(px(8.))
            .schrift(SCHRIFT_SECONDARY)
            .text_color(s.soft)
            .drueber(s, move |b| b.bg(s.hauch(0.16)))
            .focus_visible(move |b| ring(b, s.ground, s.accent))
            .child(kleinzeichen(if auf { zeichen::AUF } else { zeichen::ZU }, 9.))
            .child(div().min_w_0().truncate().child(name))
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some(s) = &mut this.schreiben {
                    s.alte_auf = Some(!auf);
                }
                cx.notify();
            }));
        let hoch = (masse(window.viewport_size().height) * 0.2).max(110.);
        Some(
            div()
                .flex()
                .flex_none()
                .flex_col()
                .gap(px(ABSTAND_XS))
                .children(self.link.as_ref().map(|l| self.linkzeile(l, s, cx)))
                .child(knopf)
                .when(auf, |d| {
                    d.child(
                        div()
                            .h(px(hoch))
                            .pl(px(ABSTAND_M))
                            .schrift(SCHRIFT_BODY)
                            .text_color(s.ink)
                            .on_mouse_down(
                                MouseButton::Right,
                                cx.listener(|this, e: &MouseDownEvent, window, cx| this.text_menue(e.position, window, cx)),
                            )
                            .child(Self::mailtext("alte-mail-text", quelle, cx)),
                    )
                }),
        )
    }

    /// Wann und wo der Termin ist, und was man dazu sagt.
    fn einladungzeile(&self, e: &Einladung, s: Stil, cx: &mut Context<Self>) -> Div {
        let laeuft = self.antwortet.as_ref().filter(|(_, t, _)| *t == e.termin).map(|(.., z)| *z);
        let stand = match (laeuft, e.abgesagt, e.selbst, e.meine) {
            (Some(_), ..) => t!("Antwort wird gesendet."),
            (_, true, ..) => t!("Dieser Termin ist abgesagt."),
            (_, _, true, _) => t!("Du hast eingeladen."),
            (.., Zusage::Offen) => t!("Kommst du?"),
            (.., Zusage::Ja) => t!("Du hast zugesagt."),
            (.., Zusage::Vorbehalt) => t!("Du kommst vielleicht."),
            (.., Zusage::Nein) => t!("Du hast abgesagt."),
        };
        let wahl = laeuft.unwrap_or(e.meine);
        let ort = if e.ort.is_empty() { stand.to_string() } else { format!("{}. {stand}", e.ort) };
        let absender = self.postfach.offene().map_or("", |m| m.adresse.as_str());
        let fremd = e.antwort_an(absender).map(|w| tf!("Deine Antwort geht an {}, nicht an den Absender.", w.adresse));
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(ABSTAND_S))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_w(px(220.))
                    .items_start()
                    .gap(px(ABSTAND_S))
                    .child(kleinzeichen(zeichen::UHR, 14.).flex_none().mt(px(3.)).text_color(s.soft))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(satz("termin-wann", e.wann.clone(), SCHRIFT_BODY, s.ink))
                            .child(satz("termin-stand", ort, SCHRIFT_SECONDARY, s.soft))
                            .children(fremd.map(|f| satz("termin-antwort", f, SCHRIFT_SECONDARY, s.alert))),
                    ),
            )
            .when(!e.abgesagt && !e.selbst, |d| {
                d.child(
                    div().flex().flex_wrap().gap(px(ABSTAND_XS)).children(
                        [
                            ("ja", t!("Zusagen"), Zusage::Ja),
                            ("vielleicht", t!("Mit Vorbehalt"), Zusage::Vorbehalt),
                            ("nein", t!("Absagen"), Zusage::Nein),
                        ]
                        .map(|(id, text, z)| {
                            let an = wahl == z;
                            knopf(id, text, if an { Art::Gewaehlt } else { Art::Ruhig }, cx)
                                .h(px(32.))
                                .px(px(14.))
                                .aria_toggled(if an { Toggled::True } else { Toggled::False })
                                .on_click(Self::klick(Tun::Zusagen(z), cx))
                        }),
                    ),
                )
            })
    }

    /// Das ganze eigene Fenster: die Mail, an der man schreibt, und was sich dazu melden ließ.
    fn nur_schreiben(&mut self, s: Stil, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let flaeche = self.schreiben.as_ref().map(|x| self.schreibflaeche(x, s, window, cx));
        let meldung = self.meldung.as_ref().map(|(t, _)| t.clone());
        div()
            .size_full()
            .flex()
            .flex_col()
            .track_focus(&self.fokus)
            .drag_over::<ExternalPaths>(move |d, _, _, _| d.bg(s.hauch(0.24)))
            .on_drop(cx.listener(|this, p: &ExternalPaths, _, cx| this.dateien_dazu(p.paths(), cx)))
            .child(div().flex_1().min_h_0().pt(px(ABSTAND_S)).children(flaeche))
            .children(meldung.map(|m| {
                div().flex_none().px(px(ABSTAND_XL)).pb(px(ABSTAND_S)).child(satz("meldung", m, SCHRIFT_SECONDARY, s.soft))
            }))
            .children(self.menue_zeichnen(cx))
    }

    fn schreibflaeche(&self, x: &Schreiben, s: Stil, window: &Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let niedrig = ist_niedrig(window);
        let zeile = |name: &'static str, e: &Entity<InputState>, cx: &App| {
            div()
                .flex()
                .items_center()
                .gap(px(ABSTAND_M))
                .child(div().w(px(56.)).flex_none().schrift(SCHRIFT_SECONDARY).text_color(s.soft).child(name))
                .child(eingabefeld(e, window, cx).flex_1())
        };
        let schalter = |an: bool| if an { Toggled::True } else { Toggled::False };
        let datei_dazu = |lang: bool, cx: &mut Context<Self>| {
            leisten_knopf("datei-dazu", zeichen::ANHANG, t!("Datei anhängen"), "", lang, false, cx)
                .on_click(cx.listener(|this, _, _, cx| this.dateien_waehlen(cx)))
        };
        let wichtig = |cx: &mut Context<Self>| {
            leisten_knopf("wichtig", zeichen::WICHTIG, t!("Wichtig"), "", false, x.wichtig, cx)
                .role(Role::Switch)
                .aria_toggled(schalter(x.wichtig))
                .on_click(cx.listener(|this, _, _, cx| {
                    if let Some(s) = &mut this.schreiben {
                        s.wichtig = !s.wichtig;
                    }
                    cx.notify();
                }))
        };
        let zum_menue = |id: &'static str, z: &'static str, name: &'static str, an: bool, tun: Tun, cx: &mut Context<Self>| {
            leisten_knopf(id, z, name, "", false, an, cx).on_click(Self::klick(tun, cx))
        };
        let senden_wie = |cx: &mut Context<Self>| {
            let an = x.quittung || x.spaeter.is_some();
            zum_menue("senden-wie", zeichen::UHR, t!("Später senden, Lesebestätigung"), an, Tun::SendeWahl, cx)
        };
        // Erst wie der Text aussieht, dann was dazukommt, dann wie die Mail hinausgeht.
        let schrift = |cx: &mut Context<Self>| {
            let mut alle: Vec<_> = GESTALTEN
                .into_iter()
                .zip(["fett", "kursiv", "unterstrichen"])
                .map(|((z, name, taste, stil), id)| {
                    let (name, taste) = (t!(name), t!(taste));
                    let an = x.gestalter.stile[stil as usize];
                    leisten_knopf(id, z, name, taste, false, an, cx)
                        .role(Role::Switch)
                        .aria_toggled(schalter(an))
                        .on_click(Self::klick(Tun::Gestalten(stil), cx))
                })
                .collect();
            let bunt = FARBEN.iter().any(|(_, f)| x.gestalter.stile[*f as usize]);
            alle.push(zum_menue("farbe", zeichen::FARBE, t!("Farbe und Größe"), bunt, Tun::FarbWahl, cx));
            for (id, z, name, art) in [
                ("liste-an", zeichen::LISTE, t!("Liste"), gestalt::Liste::Punkte),
                ("nummern-an", zeichen::NUMMERN, t!("Nummerierte Liste"), gestalt::Liste::Nummern),
            ] {
                alle.push(zum_menue(id, z, name, false, Tun::Liste(art), cx));
            }
            alle
        };
        let unterschrift = |cx: &mut Context<Self>| {
            (!self.signaturen.liste.is_empty()).then(|| {
                let da = self.signatur_ort(x, cx).and_then(|(_, nr)| self.signaturen.eine(nr));
                let name = da.map_or(t!("Keine").to_string(), |s| s.name.clone());
                leisten_knopf("signatur", zeichen::SIGNATUR, t!("Signatur wählen"), "", false, false, cx)
                    .gap(px(ABSTAND_XS))
                    .accessibility_label(tf!("Signatur: {name}"; name))
                    .child(div().max_w(px(140.)).truncate().child(name))
                    .child(kleinzeichen(zeichen::AUF, 9.).text_color(s.soft))
                    .on_click(Self::klick(Tun::SignaturWahl, cx))
            })
        };
        let textfeld = feld::Feld::Text(x.text.downgrade());
        let inhalt = x.text.read(cx).value();
        let groessen = feld::zutat(x.text.read(cx)).marken.iter().any(|m| gestalt::Stil::Gross.statt().contains(&m.stil));
        let stellen = feld::stellen(&textfeld, cx).len();
        let rechtschreibung = |cx: &mut Context<Self>| {
            let f = textfeld.clone();
            (stellen > 0).then(|| {
                leisten_knopf("rechtschreibung", zeichen::RECHTSCHREIBUNG, t!("Rechtschreibung"), "F7", false, false, cx)
                    .aria_keyshortcuts("F7")
                    .child(stellen.to_string())
                    .on_click(move |_, window, cx| {
                        feld::hinein(&f, window, cx);
                        window.dispatch_action(Box::new(crate::Rechtschreibung), cx);
                    })
            })
        };
        let aktiv = x.text.focus_handle(cx).is_focused(window);
        let von = self.postfach.konten.get(x.konto).map_or(String::new(), |k| k.adresse.clone());
        div()
            .id("schreibflaeche")
            .size_full()
            // Reicht es für den Text nicht mehr, lässt sich alles zusammen rollen.
            .overflow_y_scroll()
            .track_scroll(&self.schreib_rollen)
            .flex()
            .flex_col()
            .gap(px(if niedrig { ABSTAND_S } else { ABSTAND_M }))
            .px(px(ABSTAND_XL))
            .pt(px(ABSTAND_S))
            .pb(px(ABSTAND_M))
            .capture_action(cx.listener(|this, _: &Paste, window, cx| {
                if this.einfuegen(window, cx) {
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|this, _: &MoveDown, window, cx| {
                if this.vorschlag_pfeil(true, window, cx) {
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|this, _: &MoveUp, window, cx| {
                if this.vorschlag_pfeil(false, window, cx) {
                    cx.stop_propagation();
                }
            }))
            // Das Textfeld kennt Strg+Eingabe selbst, darum vor ihm nachsehen.
            .capture_key_down(cx.listener(|this, e: &KeyDownEvent, window, cx| {
                if e.keystroke.modifiers.control && e.keystroke.key == "enter" {
                    // Rückt nach dem Senden eine angefangene Mail nach, gilt ein zweiter Anschlag nicht ihr.
                    if !e.is_held && this.nachgerueckt.is_none_or(|t| t.elapsed() > DOPPELKLICK) {
                        this.senden(window, cx);
                    }
                    return cx.stop_propagation();
                }
                let m = e.keystroke.modifiers;
                let im_text = this.schreiben.as_ref().is_some_and(|s| s.text.focus_handle(cx).is_focused(window));
                if !im_text || !m.control || m.alt {
                    return;
                }
                // Mit Umschalt wie im deutschen Outlook.
                let stil = match (e.keystroke.key.as_str(), m.shift) {
                    ("b", false) | ("f", true) => gestalt::Stil::Fett,
                    ("i", false) | ("k", true) => gestalt::Stil::Kursiv,
                    ("u", _) => gestalt::Stil::Unterstrichen,
                    _ => return,
                };
                this.tun(Tun::Gestalten(stil), window, cx);
                cx.stop_propagation();
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(ABSTAND_S))
                    .child(ueberschrift("schreiben", x.titel, SCHRIFT_SECTION, 1).flex_1().min_w_0().truncate())
                    .child({
                        let (z, name) = match self.haupt {
                            Some(_) => (zeichen::ANDOCKEN, t!("Zurück ins Hauptfenster")),
                            None => (zeichen::OEFFNEN, t!("Im eigenen Fenster schreiben")),
                        };
                        leisten_knopf("schreibfenster", z, name, "", false, false, cx)
                            .on_click(Self::klick(Tun::SchreibFenster, cx))
                    })
                    .child(knopf("verwerfen", t!("Verwerfen"), Art::Schlicht, cx).px(px(14.)).on_click(cx.listener(
                        |this, e: &ClickEvent, window, cx| {
                            // Beim zweiten Klick steht dort vielleicht schon die nächste Mail.
                            if e.click_count() < 2 {
                                this.verwerfen(window, cx);
                            }
                        },
                    )))
                    .child(knopf("senden", t!("Senden"), Art::Voll, cx).aria_keyshortcuts(t!("Control+Enter")).on_click(
                        cx.listener(|this, e: &ClickEvent, window, cx| {
                            if e.click_count() < 2 {
                                this.senden(window, cx);
                            }
                        }),
                    )),
            )
            .when(!niedrig || self.postfach.konten.len() > 1, |d| {
                if self.postfach.konten.len() < 2 {
                    return d.child(satz("von", tf!("Von {von}"; von), SCHRIFT_SECONDARY, s.soft));
                }
                let wahl = knopf("von", von, Art::Schlicht, cx)
                    .px(px(ABSTAND_M))
                    .gap(px(ABSTAND_S))
                    .rounded(px(ECKE_FIELD))
                    .accessibility_label(t!("Absender wählen"))
                    .child(kleinzeichen(zeichen::AUF, 9.).text_color(s.soft));
                d.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(ABSTAND_M))
                        .child(div().w(px(56.)).flex_none().schrift(SCHRIFT_SECONDARY).text_color(s.soft).child(t!("Von")))
                        .child(wahl.on_click(cx.listener(|this, _, window, cx| this.tun(Tun::VonWahl, window, cx)))),
                )
            })
            .children([(0, t!("An")), (1, t!("Cc")), (2, t!("Bcc"))].into_iter().filter(|(i, _)| *i < 2 || x.bcc_an).map(
                |(i, name)| {
                    div()
                        .flex()
                        // Die Vorschläge hängen am Feld und sind genau so breit, auch wenn daneben noch ein Knopf steht.
                        .items_start()
                        .gap(px(ABSTAND_M))
                        .child(
                            div()
                                .w(px(56.))
                                .h(px(36.))
                                .flex()
                                .flex_none()
                                .items_center()
                                .schrift(SCHRIFT_SECONDARY)
                                .text_color(s.soft)
                                .child(name),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(ABSTAND_XS))
                                .child(eingabefeld(&x.an[i], window, cx))
                                .children(
                                    x.vorschlag
                                        .as_ref()
                                        .filter(|v| v.feld == i && !v.leute.is_empty())
                                        .map(|v| self.vorschlaege(v, s, cx)),
                                ),
                        )
                        .when(i == 0 && !x.bcc_an, |d| {
                            d.child(knopf("bcc", t!("Bcc"), Art::Schlicht, cx).px(px(12.)).rounded(px(ECKE_FIELD)).on_click(
                                cx.listener(|this, _, window, cx| {
                                    if let Some(s) = &mut this.schreiben {
                                        s.bcc_an = true;
                                        s.an[2].update(cx, |x, cx| x.focus(window, cx));
                                    }
                                    cx.notify();
                                }),
                            ))
                        })
                },
            ))
            .child(zeile(t!("Betreff"), &x.betreff, cx).when(niedrig, |d| {
                d.child(datei_dazu(false, cx))
                    .child(wichtig(cx))
                    .child(senden_wie(cx))
                    .child(zum_menue("gestalten", zeichen::SCHRIFT, t!("Text gestalten"), false, Tun::GestaltWahl, cx))
                    .children(rechtschreibung(cx))
            }))
            .children(x.spaeter.as_ref().map(|[tag, um]| {
                div()
                    .flex()
                    .items_center()
                    .gap(px(ABSTAND_S))
                    .child(satz("spaeter", t!("Geht hinaus am"), SCHRIFT_SECONDARY, s.soft))
                    .child(eingabefeld(tag, window, cx).w(px(130.)))
                    .child(satz("spaeter-um", "um", SCHRIFT_SECONDARY, s.soft))
                    .child(eingabefeld(um, window, cx).w(px(80.)))
                    .child(
                        knopf("spaeter-weg", t!("Doch gleich"), Art::Ruhig, cx)
                            .h(px(32.))
                            .px(px(12.))
                            .on_click(Self::klick(Tun::Spaeter(None), cx)),
                    )
            }))
            .children((!x.dateien.is_empty()).then(|| {
                div().flex().flex_wrap().items_center().gap(px(ABSTAND_S)).children(x.dateien.iter().enumerate().map(|(i, d)| {
                    let (name, die) = (dateiname(d), d.clone());
                    div()
                        .flex()
                        .items_center()
                        .gap(px(ABSTAND_S))
                        .max_w(px(280.))
                        .h(px(36.))
                        .pl(px(10.))
                        .pr(px(4.))
                        .rounded(px(ECKE_FIELD))
                        .bg(s.surface)
                        .when(s.kontrast, |d| d.border_1().border_color(s.ink))
                        .children(datei::bild(&name))
                        .child(satz(("datei", i), name.clone(), SCHRIFT_SECONDARY, s.ink).min_w_0().truncate())
                        .when(gestalt::ist_bild(&name) && !inhalt.contains(&gestalt::platzhalter(&name)), |d| {
                            let platz = gestalt::platzhalter(&name);
                            d.child(
                                knopf(("datei-text", i), t!("In den Text"), Art::Ruhig, cx)
                                    .h(px(26.))
                                    .px(px(8.))
                                    .flex_none()
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        let Some(s) = &this.schreiben else { return };
                                        s.text.clone().update(cx, |f, cx| {
                                            f.replace(platz.clone(), window, cx);
                                            f.focus(window, cx);
                                        });
                                        cx.notify();
                                    })),
                            )
                        })
                        .child(
                            Button::new(("datei-weg", i))
                                .tasten_bleiben()
                                .accessibility_label(tf!("{name} entfernen"; name))
                                .size(px(26.))
                                .flex()
                                .flex_none()
                                .items_center()
                                .justify_center()
                                .rounded(px(8.))
                                .drueber(s, move |b| b.bg(s.hauch(0.24)))
                                .focus_visible(move |b| ring(b, s.surface, s.accent))
                                .child(kleinzeichen(zeichen::WEG, 10.))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    // Ein zweiter schneller Klick trifft sonst die nächste.
                                    if let Some(s) = this.schreiben.as_mut().filter(|s| s.dateien.get(i) == Some(&die)) {
                                        s.dateien.remove(i);
                                        // Sein Platz im Text geht mit.
                                        let platz = gestalt::platzhalter(&dateiname(&die));
                                        s.text.clone().update(cx, |f, cx| {
                                            if let Some(i) = f.value().find(&platz) {
                                                f.set_selected_range(i..i + platz.len(), cx);
                                                f.replace("", window, cx);
                                            }
                                        });
                                    }
                                    cx.notify();
                                })),
                        )
                }))
            }))
            .children(
                gestalt::hat_tabelle(&inhalt)
                    .then(|| satz("tabelle", t!("Die Spalten gehen als Tabelle hinaus."), SCHRIFT_SMALL, s.soft)),
            )
            .children(groessen.then(|| {
                satz("groesse", t!("Wie groß die Schrift ist, siehst du erst in der fertigen Mail."), SCHRIFT_SMALL, s.soft)
            }))
            .children(x.fehler.clone().map(|f| satz("schreibfehler", f, SCHRIFT_SECONDARY, s.alert)))
            .child(
                div()
                    .flex_1()
                    .min_h(px(if niedrig { 130. } else { 220. }))
                    .flex()
                    .flex_col()
                    .rounded(px(ECKE_FIELD))
                    .bg(s.surface)
                    .when(s.kontrast, |d| d.border_1().border_color(s.ink))
                    .when(aktiv, |d| d.shadow(ringschatten(s.ground, s.accent)))
                    .relative()
                    .child({
                        let platz = self.text_platz.clone();
                        canvas(move |b, _, _| platz.set(b), |_, _, _, _| ()).absolute().size_full()
                    })
                    .when(!niedrig, |d| {
                        d.child(
                            div()
                                .flex()
                                .flex_none()
                                .flex_wrap()
                                .items_center()
                                .p(px(ABSTAND_XS))
                                .border_b_1()
                                .border_color(s.hairline)
                                .children(schrift(cx))
                                .child(trenner(s))
                                // Mit der Signatur daneben reicht der Platz nicht für das Wort.
                                .child(datei_dazu(self.signaturen.liste.is_empty(), cx))
                                .child(zum_menue(
                                    "bausteine",
                                    zeichen::SPRECHEN,
                                    t!("Textbausteine"),
                                    false,
                                    Tun::BausteinWahl,
                                    cx,
                                ))
                                .children(unterschrift(cx))
                                .child(trenner(s))
                                .child(wichtig(cx))
                                .child(senden_wie(cx))
                                .children(rechtschreibung(cx)),
                        )
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .p(px(ABSTAND_M))
                            .schrift(SCHRIFT_BODY)
                            .capture_action(cx.listener(|this, _: &Undo, _, cx| {
                                if this.gestalt_schritt(true, cx) {
                                    cx.stop_propagation();
                                }
                            }))
                            .capture_action(cx.listener(|this, _: &Redo, _, cx| {
                                if this.gestalt_schritt(false, cx) {
                                    cx.stop_propagation();
                                }
                            }))
                            .child(div().size_full().child(Textarea::new(&x.text))),
                    ),
            )
            .children(self.alte_mail(x, niedrig, s, window, cx))
    }

    fn vorschlaege(&self, v: &Vorschlag, s: Stil, cx: &mut Context<Self>) -> Stateful<Div> {
        div()
            .id("vorschlaege")
            .role(Role::ListBox)
            .aria_label(t!("Aus dem Adressbuch"))
            .p(px(4.))
            .flex()
            .flex_col()
            .rounded(px(ECKE_FIELD))
            .bg(s.surface)
            .when(s.kontrast, |d| d.border_1().border_color(s.ink))
            .children(v.leute.iter().enumerate().map(|(i, p)| {
                let info = [p.adresse.as_str(), p.abteilung.as_str()]
                    .into_iter()
                    .filter(|t| !t.is_empty())
                    .collect::<Vec<_>>()
                    .join(", ");
                let an = i == v.wahl;
                Button::new(("vorschlag", i))
                    .accessibility_label(format!("{}, {info}", p.name))
                    .role(Role::ListBoxOption)
                    .aria_selected(an)
                    .when(an, |b| b.bg(s.hauch(0.16)))
                    .when(an && s.kontrast, |b| b.border_1().border_color(s.ink))
                    .flex()
                    .items_center()
                    .justify_start()
                    .gap(px(ABSTAND_S))
                    .px(px(ABSTAND_S))
                    .py(px(5.))
                    .rounded(px(8.))
                    .drueber(s, move |b| b.bg(s.hauch(0.24)))
                    .focus_visible(move |b| ring(b, s.surface, s.accent))
                    .child(kreis(&p.name, 26., s))
                    .child(div().flex_none().schrift(SCHRIFT_SECONDARY).text_color(s.ink).child(p.name.clone()))
                    .child(div().flex_1().min_w_0().truncate().schrift(SCHRIFT_SECONDARY).text_color(s.soft).child(info))
                    .on_click(cx.listener(move |this, _, window, cx| this.vorschlag_nehmen(i, window, cx)))
            }))
    }

    fn statuszeile(&self, s: Stil, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let anzahl = self.postfach.anzahl() + self.postfach.verdeckt();
        let text = if self.postfach.sucht() {
            let wo = match self.fernsuche {
                Fernsuche::Fertig(false, 0) if self.postfach.frage().hier => t!("in diesem Ordner").to_string(),
                Fernsuche::Laeuft(..) => t!("suche weiter auf dem Server").to_string(),
                Fernsuche::Fertig(mehr, fehlen) => {
                    let wo = if mehr { t!("je Ordner nur die neuesten. Ein Wort mehr hilft") } else { t!("in allen Ordnern") };
                    match fehlen {
                        0 => wo.into(),
                        1 if mehr => tf!("{wo}. 1 Ordner ließ sich nicht durchsuchen"; wo),
                        n if mehr => tf!("{wo}. {n} Ordner ließen sich nicht durchsuchen"; wo, n),
                        1 => t!("1 Ordner ließ sich nicht durchsuchen").into(),
                        n => tf!("{n} Ordner ließen sich nicht durchsuchen"; n),
                    }
                }
                Fernsuche::Gescheitert if self.draht.is_some() => t!("nicht alles durchsucht").into(),
                _ if self.draht.is_some() => t!("nur in den geladenen Mails").into(),
                _ => t!("in allen Ordnern").into(),
            };
            tf!("{} gefunden, {wo}", punkte(anzahl); wo)
        } else if let Some(gesamt) = self.postfach.gesamt(self.postfach.offener()) {
            let ungelesen = self.postfach.ungelesen(self.postfach.offener());
            if self.postfach.filter() == Filter::Alle {
                tf!("Geladen: {} von {}, ungelesen: {}", punkte(anzahl), punkte(gesamt), punkte(ungelesen))
            } else {
                let mehr = if self.draht.is_none() || self.sicht.alles || self.sicht.fehler {
                    ""
                } else {
                    t!(", weiter unten kommen mehr")
                };
                tf!("Gezeigt: {}{mehr}", punkte(anzahl); mehr)
            }
        } else {
            tf!("Elemente: {}, ungelesen: {}", punkte(anzahl), punkte(self.postfach.ungelesen(self.postfach.offener())))
        };
        let rueck = |id: &'static str, text: &'static str| {
            Button::new(id)
                .accessibility_label(text)
                .px(px(8.))
                .py(px(2.))
                .rounded(px(8.))
                .schrift(Schrift { staerke: 600., ..SCHRIFT_SMALL })
                .text_color(s.accent)
                .drueber(s, move |b| b.bg(s.hauch(0.16)))
                .focus_visible(move |b| ring(b, s.ground, s.accent))
                .child(text)
        };
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(ABSTAND_L))
            .h(px(32.))
            .px(px(ABSTAND_L))
            .border_t_1()
            .border_color(s.hairline)
            .schrift(SCHRIFT_SMALL)
            .child({
                // Wird es eng, weicht zuerst die Zahl. Was daneben steht, ist gerade wichtiger.
                let mut d = satz("anzahl", text, SCHRIFT_SMALL, s.soft).min_w_0().truncate();
                d.style().flex_shrink = Some(1000.);
                d
            })
            .children((!self.bedenkzeit.is_empty()).then(|| {
                let text = match self.bedenkzeit.len() {
                    1 => t!("Deine Mail geht gleich hinaus.").to_string(),
                    n => tf!("{n} Mails gehen gleich hinaus."; n),
                };
                let knopf = rueck("senden-zurueck", t!("Zurückholen"));
                div()
                    .flex()
                    .min_w_0()
                    .items_center()
                    .gap(px(ABSTAND_S))
                    .child(satz("bedenkzeit", text, SCHRIFT_SMALL, s.ink).truncate())
                    .child(knopf.flex_none().on_click(cx.listener(|this, _, window, cx| this.senden_zurueck(window, cx))))
            }))
            .children(self.liegt.as_ref().map(|betreff| {
                let text = tf!("Nicht gesendet: „{betreff}“. Sie liegt unter „Entwürfe“."; betreff);
                div()
                    .flex()
                    .min_w_0()
                    .items_center()
                    .gap(px(ABSTAND_S))
                    .child(satz("liegt", text, SCHRIFT_SMALL, s.alert).truncate())
                    .child(rueck("liegt-oeffnen", t!("Entwürfe öffnen")).flex_none().on_click(cx.listener(
                        |this, _, window, cx| {
                            this.liegt = None;
                            if let Some(i) = this.postfach.finden(0, Ablage::Entwuerfe) {
                                this.ordner_oeffnen(i, window, cx);
                                this.fokus_hier(None, cx).focus(window, cx);
                            }
                            cx.notify();
                        },
                    )))
            }))
            .children((!self.verworfen.is_empty()).then(|| {
                let text = match self.verworfen.len() {
                    1 => t!("Verworfen.").to_string(),
                    n => tf!("{n} Mails verworfen."; n),
                };
                let knopf = rueck("verworfen-zurueck", t!("Rückgängig"));
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(ABSTAND_S))
                    .child(satz("verworfen", text, SCHRIFT_SMALL, s.ink))
                    .child(knopf.on_click(cx.listener(|this, _, window, cx| this.verworfen_zurueck(window, cx))))
            }))
            .children(self.kontakt_weg.as_ref().map(|_| {
                let knopf = rueck("kontakt-zurueck", t!("Rückgängig"));
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(ABSTAND_S))
                    .child(satz("kontakt-verworfen", t!("Kontakt verworfen."), SCHRIFT_SMALL, s.ink))
                    .child(knopf.on_click(cx.listener(|this, _, window, cx| this.kontakt_zurueck(window, cx))))
            }))
            .children(match &self.stand {
                // In einer leeren Liste steht es schon groß.
                Stand::Getrennt(grund) if !self.postfach.zeilen().is_empty() => {
                    let knopf = rueck("nochmal-unten", t!("Nochmal versuchen"));
                    let zeile = div().flex().min_w_0().items_center().gap(px(ABSTAND_S));
                    let grund = satz("getrennt-unten", grund.clone(), SCHRIFT_SMALL, s.alert).truncate();
                    Some(zeile.child(grund).child(knopf.flex_none().on_click(cx.listener(|this, _, _, cx| this.verbinden(cx)))))
                }
                _ => None,
            })
            .children(self.ohne.as_ref().map(|(text, grund)| {
                let knopf = rueck("wieder-da", t!("Nochmal versuchen"));
                let zeile = div().flex().min_w_0().items_center().gap(px(ABSTAND_S));
                let text = satz("ohne-netz", text.clone(), SCHRIFT_SMALL, s.ink).truncate();
                let nochmal = knopf.flex_none().on_click(cx.listener(|this, _, _, cx| {
                    this.verbinden_leise();
                    this.melden(t!("Ich sehe nach, ob der Server wieder da ist."), false, cx);
                }));
                zeile.child(text).children((!grund.is_empty()).then_some(nochmal))
            }))
            .children(self.meldung.clone().map(|(text, zurueck)| {
                let knopf = rueck("rueck", t!("Rückgängig"));
                div()
                    .flex()
                    .min_w_0()
                    .items_center()
                    .gap(px(ABSTAND_S))
                    .child(satz("meldung", text, SCHRIFT_SMALL, s.ink).truncate())
                    .when(zurueck, |d| {
                        d.child(knopf.on_click(cx.listener(|this, _, window, cx| this.tun(Tun::Zurueckholen, window, cx))))
                    })
            }))
    }

    fn original_flaeche(&self, o: &Original, sichtbar: bool, text: Option<AnyElement>, s: Stil) -> AnyElement {
        let browser = o.browser.clone();
        // Bis die Mail steht, bleibt der Platz leer statt weiß.
        let sichtbar = sichtbar && !o.laedt;
        div()
            .id("web")
            .role(Role::Group)
            .aria_label(t!("Mail im Original"))
            .track_focus(&self.web_fokus)
            .flex_1()
            .min_h_0()
            .w_full()
            .relative()
            .when(o.laedt && text.is_none(), |d| {
                d.child(satz("laedt", t!("Mail wird geladen."), SCHRIFT_BODY, s.soft).absolute().left(px(ABSTAND_XL)))
            })
            .children(text.map(|t| div().absolute().inset_0().flex().flex_col().child(t)))
            .child(
                canvas(
                    move |b, window, cx| {
                        let f = window.scale_factor();
                        let r = |x: Pixels| (x.as_f32() * f).round() as i32;
                        let platz = RECT { left: r(b.left()), top: r(b.top()), right: r(b.right()), bottom: r(b.bottom()) };
                        // Erst nach dem Zeichnen: SetBounds kann Nachrichten an unser Fenster schicken.
                        cx.defer(move |_| {
                            browser.platzieren(platz, f * massstab());
                            browser.zeigen(sichtbar);
                        });
                    },
                    |_, _, _, _| (),
                )
                .size_full(),
            )
            .into_any_element()
    }
}

/// Die Anfangsbuchstaben auf der Farbe des Absenders. Der Name steht immer daneben.
/// Jeder Ordner mit seinem Postfach und den Namen aller Ordner darüber.
fn wege(p: &Postfach) -> Vec<(usize, Vec<String>)> {
    let mut weg: Vec<String> = vec![];
    let ordner = p.alle_ordner().iter().enumerate();
    ordner
        .map(|(i, o)| {
            weg.truncate(o.tiefe + usize::from(o.tiefe > 0));
            if o.tiefe == 0 {
                weg = vec![p.konten.get(o.konto).map_or(String::new(), |k| k.adresse.clone())];
            }
            weg.push(o.name.clone());
            (i, weg.clone())
        })
        .collect()
}

/// „Mo 28.12., 8:00“
fn zeitpunkt((tag, m): frei::Punkt) -> String {
    format!("{} {}, {}", wochentag_kurz(tag.wochentag()), tag.kurz(), uhr(m))
}

fn kreis(name: &str, groesse: f32, s: Stil) -> Div {
    div()
        .size(px(groesse))
        .flex_none()
        .rounded_full()
        .bg(s.absender(name))
        .text_color(if s.kontrast { s.ink } else { white() })
        .when(s.kontrast, |d| d.border_1().border_color(s.ink))
        .flex()
        .items_center()
        .justify_center()
        .schrift(Schrift { groesse: groesse * 0.36, zeile: groesse, staerke: 600., breit: false })
        .child(deskpulse_kern::text::kuerzel(name))
}

fn ordnerzeichen(art: Ablage) -> &'static str {
    match art {
        Ablage::Eingang => zeichen::EINGANG,
        Ablage::Entwuerfe => zeichen::STIFT,
        Ablage::Gesendet => zeichen::SENDEN,
        Ablage::Archiv => zeichen::ARCHIV,
        Ablage::Junk => zeichen::JUNK,
        Ablage::Geloescht => zeichen::LOESCHEN,
        Ablage::Eigen => zeichen::ORDNER,
    }
}

pub fn punkte(n: usize) -> String {
    let z = n.to_string();
    z.char_indices().fold(String::new(), |mut o, (i, c)| {
        if i > 0 && (z.len() - i) % 3 == 0 {
            o.push(if deskpulse_kern::sprache::englisch() { ',' } else { '.' });
        }
        o.push(c);
        o
    })
}

/// Der Text einer Signatur mit Abstand darum, und was dazugehört.
fn mit_signatur(s: &deskpulse_kern::signatur::Signatur, davor: &str, danach: &str) -> (String, feld::Zutat) {
    let mut z = feld::Zutat { signatur: Some((davor.len()..davor.len() + s.text.len(), s.nr)), ..Default::default() };
    z.anhaengen(&feld::Zutat { marken: s.gestalt.clone(), links: s.links.clone(), signatur: None }, davor.len());
    (format!("{davor}{}{danach}", s.text), z)
}

/// Bilder aus dem Netz verraten dem Absender, dass die Mail gelesen wurde. Darum nur eingebettete.
pub fn bild(adresse: &str) -> ImageSource {
    let eingebettet = html::eingebettetes_bild(adresse).and_then(|(art, daten)| {
        let format = match art {
            "png" => ImageFormat::Png,
            "jpeg" | "jpg" => ImageFormat::Jpeg,
            "gif" => ImageFormat::Gif,
            "webp" => ImageFormat::Webp,
            _ => return None,
        };
        let daten = base64::engine::general_purpose::STANDARD.decode(daten.trim()).ok()?;
        Some(Image::from_bytes(format, daten))
    });
    let leer =
        || Image::from_bytes(ImageFormat::Svg, br#"<svg xmlns="http://www.w3.org/2000/svg" width="1" height="1"/>"#.to_vec());
    ImageSource::Image(Arc::new(eingebettet.unwrap_or_else(leer)))
}

impl Render for MailSeite {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let s = Stil::von(cx);
        if self.haupt.is_some() {
            self.umfeld_nachziehen(cx);
            self.nachfrage_pruefen(cx);
            return self.nur_schreiben(s, window, cx).into_any_element();
        }
        if self.gleich_heraus && self.schreiben.is_some() {
            cx.defer_in(window, |this, window, cx| this.heraus(window, cx));
        }
        if self.soll(s) != self.original.as_ref().map(|o| o.zeigt) {
            // Nicht mitten im Zeichnen: Das WebView2 schickt dabei selbst Nachrichten an unser Fenster.
            cx.defer_in(window, |this, window, cx| this.original_laden(window, cx));
        }
        if std::mem::take(&mut self.fokus_zurueck) {
            self.fokus_hier(None, cx).focus(window, cx);
        }
        if self.soll_auf().is_some() {
            cx.defer_in(window, |this, window, cx| {
                if let Some(n) = this.soll_auf() {
                    // Von selbst wieder aufgegangen. Was gerade gemeldet wurde, bleibt stehen.
                    let meldung = this.meldung.take();
                    this.oeffnen_nummer(n, window, cx);
                    this.meldung = meldung;
                }
            });
        }
        self.umfeld_nachziehen(cx);
        self.sichtbare_voraus(cx);
        self.nachfrage_pruefen(cx);
        if !self.wiedergefunden.is_empty() && self.stand == Stand::Da {
            cx.defer_in(window, |this, window, cx| this.wieder_oeffnen(window, cx));
        }
        if !self.anzuhaengen.is_empty() {
            cx.defer_in(window, |this, window, cx| this.anhaengen(window, cx));
        }
        // Wer inzwischen woanders ist, will die Antwort nicht mehr.
        if let Some((id, art)) = self.antwort_wartet.take() {
            match self.postfach.offene().filter(|m| m.id == id).map(|m| &m.inhalt) {
                Some(Inhalt::Fehlt) => self.antwort_wartet = Some((id, art)),
                Some(Inhalt::Html(_) | Inhalt::Text(_)) => {
                    cx.defer_in(window, move |this, window, cx| this.tun(Tun::Antwort(art), window, cx))
                }
                Some(_) => self.melden(t!("Die Mail ließ sich nicht laden. Ohne sie geht keine Antwort auf."), false, cx),
                None => self.meldung = None,
            }
        }
        if self.entwurf_holt.as_ref().is_some_and(EntwurfHolt::fertig) {
            cx.defer_in(window, |this, window, cx| {
                this.meldung = None;
                this.weiterschreiben(window, cx);
            });
        }
        let breite = window.viewport_size().width;
        let niedrig = ist_niedrig(window);
        // Drei Spalten, zwei oder eine, je nachdem was passt.
        let (dreispaltig, schmal) = (breite >= px(1080.), breite < px(860.));
        // Auf großen Bildschirmen bekommen auch Ordner und Liste etwas mehr Platz. Die Mail füllt den Rest
        // und beginnt direkt neben der Liste, wie in Outlook.
        let (ordner_breit, liste_breit) = match masse(breite) {
            b if b >= 1600. => (272., 420.),
            _ => (248., 340.),
        };
        // Von Hand verschobene Kanten gelten, solange für die Mail genug Platz bleibt.
        let ordner_breit = self.spalten[0].map_or(ordner_breit, |b| (b as f32).clamp(180., 420.));
        let platz = masse(breite) - 96. - 380. - if dreispaltig && self.ordner_an { ordner_breit } else { 0. };
        let liste_breit = self.spalten[1].map_or(liste_breit, |b| (b as f32).min(platz).max(280.));
        if let Some(b) = self.adressbuch.as_mut().filter(|b| b.fokus) {
            b.fokus = false;
            b.suche.focus_handle(cx).focus(window, cx);
        }
        let liest = self.postfach.offene().is_some() || self.schreiben.is_some() || self.adressbuch.is_some();
        // Sind keine drei Spalten da, steht der Baum anstelle der Liste. Zu Beginn ist er dort zu.
        // Die Druckvorschau bekommt den ganzen Platz.
        let druck = self.druck.as_ref().filter(|d| self.schreiben.is_none() || d.kalender);
        let baum = druck.is_none() && if dreispaltig { self.ordner_an } else { !self.ordner_an };
        let spalte = druck.is_none() && (dreispaltig || !baum || breite >= px(1000.)) && !(schmal && liest);
        let liste_da = spalte && !self.postfach.zeilen().is_empty();
        let lesebreite = masse(breite)
            - if schmal { 64. } else { 96. }
            - if baum { if dreispaltig { ordner_breit } else { 272. } } else { 0. }
            - if spalte { liste_breit } else { 0. };
        let band = self.band(breite >= px(1240.), breite < px(700.), s, window, cx);
        let inhalt = div()
            .flex_1()
            .min_h_0()
            .flex()
            .on_drag_move(cx.listener(move |this, e: &DragMoveEvent<Kante>, _, cx| {
                let Kante(welche) = *e.drag(cx);
                let links = if welche == 1 && baum { if dreispaltig { ordner_breit } else { 272. } } else { 0. };
                let ab = masse(e.event.position.x - e.bounds.left()) - links;
                this.spalten[welche] =
                    Some(ab.clamp(if welche == 0 { 180. } else { 280. }, if welche == 0 { 420. } else { 1200. }) as u32);
                cx.notify();
            }))
            .on_drop(cx.listener(|this, _: &Kante, _, cx| cx.emit(Spalten(this.spalten))))
            .drag_over::<ExternalPaths>(move |d, _, _, _| d.bg(s.hauch(0.24)))
            .on_drop(cx.listener(|this, p: &ExternalPaths, window, cx| this.dateien_fallen(p.paths(), window, cx)))
            .when(baum, |d| {
                d.child(
                    div()
                        .relative()
                        .w(px(if dreispaltig { ordner_breit } else { 272. }))
                        .h_full()
                        .flex_none()
                        .pl(px(ABSTAND_M))
                        .pb(px(ABSTAND_M))
                        .flex()
                        .flex_col()
                        .child(self.anmeldezeilen(s, cx))
                        .child(self.ordnerbaum(s, window, cx).w_full().min_h_0().flex_1())
                        .when(dreispaltig, |d| d.child(self.kante(0, s, cx))),
                )
            })
            .when(spalte, |d| {
                d.child(self.spalte(s, cx).map(|d| {
                    if schmal {
                        d.flex_1().min_w_0()
                    } else {
                        d.relative().w(px(liste_breit)).flex_none().child(self.kante(1, s, cx))
                    }
                }))
            })
            .when(!schmal || (liest && !baum), |d| {
                if let Some(x) = druck {
                    return d.child(div().flex_1().min_w_0().h_full().child(self.druck_flaeche(
                        x,
                        breite < px(700.),
                        s,
                        window,
                        cx,
                    )));
                }
                let flaeche = match (&self.schreiben, &self.adressbuch) {
                    (Some(x), _) => self.schreibflaeche(x, s, window, cx).into_any_element(),
                    (_, Some(b)) => self.adressbuch_flaeche(b, schmal, s, window, cx).into_any_element(),
                    _ => self.lesen(niedrig, schmal, lesebreite, s, cx).into_any_element(),
                };
                d.child(div().flex_1().min_w_0().h_full().child(flaeche))
            });
        div()
            .size_full()
            .flex()
            .flex_col()
            // Ist die Liste nicht zu sehen, gelten ihre Tasten trotzdem: Entf löscht dann die offene Mail.
            .when(!liste_da, |d| {
                d.track_focus(&self.fokus).on_key_down(cx.listener(|this, e: &KeyDownEvent, window, cx| {
                    if this.druck.as_ref().is_some_and(|d| this.schreiben.is_none() || d.kalender) {
                        this.druck_taste(e, window, cx);
                    } else if this.fokus.is_focused(window) {
                        this.taste(e, window, cx);
                    }
                }))
            })
            .child(kopf(band, s))
            .child(inhalt.pt(px(ABSTAND_M)))
            .child(self.statuszeile(s, cx))
            .children(self.menue_zeichnen(cx))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn liste_bleibt_stehen() {
        use super::nachruecken;
        let hoch = |n: usize| vec![10.; n];
        let alt = [None, Some(1), Some(2), Some(3)];
        let neu = [None, Some(9), Some(1), Some(2), Some(3)];
        let rueckt = |neu: &[Option<usize>], ab| nachruecken((&alt, &hoch(4)), (neu, &hoch(neu.len())), ab);
        // Oben kommt eine dazu: alles darunter bleibt, wo es war, auch mitten in einer Zeile.
        assert_eq!(rueckt(&neu, 15.), Some(25.));
        // Ganz oben soll die neue zu sehen sein, und ohne Änderung bleibt alles.
        assert_eq!((rueckt(&neu, 0.), rueckt(&alt, 15.)), (None, None));
        // Ist die oberste weg, hält die nächste. Ist alles weg, hält nichts.
        assert_eq!(rueckt(&[None, Some(2), Some(3)], 15.), Some(5.));
        assert_eq!(rueckt(&[Some(7)], 15.), None);
    }

    #[test]
    fn tausender() {
        for (n, t) in [(0, "0"), (999, "999"), (1000, "1.000"), (1234567, "1.234.567")] {
            assert_eq!(super::punkte(n), t);
        }
    }
}
