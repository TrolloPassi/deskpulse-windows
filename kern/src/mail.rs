//! Postfächer mit Ordnern, die Suche darin und was man mit einer Mail tun kann.

use crate::{
    datum::{Datum, uhr_lesen},
    gestalt::{self, Link, Marke},
    html::{self, Gelesen},
    kategorie::Kategorie,
    suche::Frage,
};
use crate::{t, tf};
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    path::PathBuf,
};

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum Inhalt {
    Text(String),
    Html(String),
    /// Kommt erst vom Server, wenn man die Mail öffnet.
    Fehlt,
    Fehler(String),
}

/// Eine Datei an einer Mail.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Anhang {
    /// Wie der Server sie nennt, leer in der Demo.
    pub id: String,
    pub name: String,
    pub byte: u64,
}

impl Anhang {
    pub fn groesse(&self) -> String {
        match self.byte {
            0 => String::new(),
            1..=1023 => "1 KB".into(),
            1024..=1_048_575 => format!("{} KB", self.byte / 1024),
            b => crate::sprache::komma(format!("{:.1} MB", b as f64 / 1_048_576.)),
        }
    }
}

/// Die Fahne zur Nachverfolgung.
#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum Fahne {
    #[default]
    Keine,
    /// Mit dem Tag, bis zu dem es erledigt sein soll.
    Offen(Option<Datum>),
    Erledigt,
}

/// Was sich an einer Mail auf dem Server ändern lässt.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tat {
    Gelesen(bool),
    Fahne(Fahne),
    /// Dazu oder weg, die anderen Kategorien bleiben.
    Kategorie(Kategorie, bool),
    /// In diesen Ordner.
    Nach(usize),
    /// In diesen Ordner, und der Absender ist ab jetzt gesperrt oder eben nicht mehr.
    Junk(bool, usize),
    /// Ganz weg, auch aus den gelöschten.
    Weg,
}

/// Eine Änderung, die hier schon zu sehen ist und noch auf den Server muss.
#[derive(Clone, Debug, PartialEq)]
pub struct Schritt {
    pub id: String,
    pub tat: Tat,
    /// Macht sie rückgängig, wenn der Server nicht will.
    pub davor: Tat,
}

/// Welche Mails eines Ordners die Liste zeigt.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Filter {
    #[default]
    Alle,
    Ungelesen,
    Fahne,
}

impl Filter {
    pub fn passt(self, m: &Mail) -> bool {
        match self {
            Self::Alle => true,
            Self::Ungelesen => !m.gelesen,
            Self::Fahne => matches!(m.fahne, Fahne::Offen(_)),
        }
    }
}

/// Wonach die Liste geht. Bei gleichem Absender oder Betreff steht die neueste oben.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Sortierung {
    #[default]
    Neueste,
    Aelteste,
    Absender,
    Betreff,
}

impl Sortierung {
    pub const ALLE: [Self; 4] = [Self::Neueste, Self::Aelteste, Self::Absender, Self::Betreff];

    pub fn name(self) -> &'static str {
        match self {
            Self::Neueste => t!("Neueste zuerst"),
            Self::Aelteste => t!("Älteste zuerst"),
            Self::Absender => t!("Nach Absender"),
            Self::Betreff => t!("Nach Betreff"),
        }
    }

    pub fn vergleichen(self, a: &Mail, b: &Mail) -> std::cmp::Ordering {
        let text = |x: &str, y: &str| gefaltet(x).cmp(gefaltet(y));
        let neu = zeit(b).cmp(&zeit(a));
        match self {
            Self::Neueste => neu,
            Self::Aelteste => neu.reverse(),
            // Müller und Muller gehören nebeneinander, aber nicht durcheinander.
            Self::Absender => text(&a.von, &b.von).then_with(|| a.von.cmp(&b.von)).then(neu),
            Self::Betreff => text(&a.betreff, &b.betreff).then(neu),
        }
    }
}

/// So, wie der Server einreiht: „Änderung“ steht bei A, nicht hinter Z.
fn gefaltet(text: &str) -> impl Iterator<Item = char> + '_ {
    text.chars().flat_map(char::to_lowercase).flat_map(|c| {
        let (c, dazu) = match c {
            'ä' | 'á' | 'à' | 'â' => ('a', None),
            'ö' | 'ó' | 'ò' | 'ô' => ('o', None),
            'ü' | 'ú' | 'ù' | 'û' => ('u', None),
            'é' | 'è' | 'ê' | 'ë' => ('e', None),
            'ß' => ('s', Some('s')),
            c => (c, None),
        };
        [Some(c), dazu].into_iter().flatten()
    })
}

/// Welche Mails eines Ordners und in welcher Reihenfolge.
pub type Reihe = (Sortierung, Filter);

/// Jemand, an den eine Mail ging. Der Name darf fehlen, die Adresse auch.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Wer {
    pub name: String,
    pub adresse: String,
}

impl Wer {
    pub fn text(&self) -> &str {
        if self.name.is_empty() { &self.adresse } else { &self.name }
    }
}

impl From<String> for Wer {
    fn from(adresse: String) -> Self {
        Self { name: String::new(), adresse }
    }
}

fn adressen(leute: &[Wer]) -> Vec<String> {
    leute.iter().map(|w| w.adresse.clone()).collect()
}

/// Was jemand zu einer Einladung gesagt hat.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum Zusage {
    Offen,
    Ja,
    Vorbehalt,
    Nein,
}

/// Der Termin, um den es in einer Mail geht.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Einladung {
    /// Seine Kennung im eigenen Kalender.
    pub termin: String,
    pub wann: String,
    pub ort: String,
    pub meine: Zusage,
    pub abgesagt: bool,
    /// Man hat selbst dazu eingeladen.
    pub selbst: bool,
    /// Wer eingeladen hat. Dorthin schickt der Server die Antwort.
    pub leitet: Option<Wer>,
}

impl Einladung {
    /// Wer die Antwort bekommt, wenn das jemand anderes ist als der Absender der Mail.
    pub fn antwort_an(&self, absender: &str) -> Option<&Wer> {
        // Im eigenen Haus nennt Exchange manchmal nur seinen inneren Namen, ohne @. Der sagt nichts aus.
        let echt = |a: &str| a.contains('@');
        self.leitet.as_ref().filter(|w| {
            !self.selbst && !self.abgesagt && echt(&w.adresse) && echt(absender) && !w.adresse.eq_ignore_ascii_case(absender)
        })
    }
}

#[derive(Clone, Debug)]
pub struct Mail {
    /// Wie der Server sie nennt, leer in der Demo.
    pub id: String,
    pub von: String,
    pub adresse: String,
    /// Alle Empfänger, auch man selbst.
    pub an: Vec<Wer>,
    pub cc: Vec<Wer>,
    /// Steht nur in eigenen Entwürfen und Gesendetem.
    pub bcc: Vec<Wer>,
    pub betreff: String,
    pub vorschau: String,
    pub tag: Datum,
    pub uhr: String,
    pub inhalt: Inhalt,
    pub gelesen: bool,
    pub fahne: Fahne,
    pub beantwortet: bool,
    /// So hat sie jemand in Outlook eingeordnet.
    pub kategorien: Vec<String>,
    /// Der Absender hat sie so gekennzeichnet.
    pub wichtig: bool,
    /// Beim Lesen soll eine Bestätigung zurückgehen.
    pub quittung: bool,
    /// Tag und Uhrzeit, zu der ein Entwurf erst hinausgeht.
    pub spaeter: Option<crate::frei::Punkt>,
    pub einladung: Option<Einladung>,
    /// Der Mailserver hält den Absender für gefälscht.
    pub gefaelscht: bool,
    /// Sicher von jemandem aus der Firma, auch wenn die Domäne eine andere ist.
    pub innen: bool,
    /// Wohin Antworten sollen, wenn der Absender es anders möchte. Kontaktformulare und Ticketsysteme nutzen das.
    pub antwort_an: Vec<Wer>,
    /// Die Liste weiß nur, ob es Anhänge gibt. Welche, kommt mit der ganzen Mail.
    pub anhang: bool,
    pub anhaenge: Vec<Anhang>,
    pub ordner: usize,
    /// Gleich bei allen Mails, die zusammengehören. Leer, wenn der Server es nicht sagt.
    pub unterhaltung: String,
}

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum Art {
    Eingang,
    Entwuerfe,
    Gesendet,
    Archiv,
    Junk,
    Geloescht,
    Eigen,
}

#[derive(Clone, Debug)]
pub struct Ordner {
    pub konto: usize,
    pub name: String,
    pub art: Art,
    /// 0 liegt direkt im Postfach, 1 in dem Ordner davor und so weiter.
    pub tiefe: usize,
    pub zu: bool,
}

#[derive(Clone, Debug)]
pub struct Konto {
    pub name: String,
    pub adresse: String,
    pub zu: bool,
}

/// Eine Zeile der Liste.
#[derive(Clone, Debug, PartialEq)]
pub enum Zeile {
    Gruppe(String),
    Mail(usize),
}

impl Zeile {
    pub fn mail(&self) -> Option<usize> {
        match self {
            Zeile::Mail(i) => Some(*i),
            Zeile::Gruppe(_) => None,
        }
    }
}

/// Eine Zeile im Ordnerbaum.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ast {
    Favoriten,
    Favorit(usize),
    Konto(usize),
    Ordner(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum Antwort {
    Absender,
    Alle,
    Weiter,
}

#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Entwurf {
    pub konto: usize,
    /// Die Mail, auf die geantwortet wird.
    pub auf: Option<usize>,
    /// Wie sie zu `auf` steht. Auf dem Server hängt Exchange die alte Mail selbst darunter.
    pub art: Option<Antwort>,
    pub an: String,
    pub cc: String,
    pub bcc: String,
    pub betreff: String,
    pub text: String,
    /// Was darin fett, kursiv oder unterstrichen ist, geordnet.
    pub gestalt: Vec<Marke>,
    /// Wörter, die woandershin führen.
    pub links: Vec<Link>,
    /// Wie breit ein Bild im Text zu sehen ist, wenn nicht in voller Größe. Nach dem Namen der Datei.
    pub breiten: Vec<(String, u32)>,
    pub wichtig: bool,
    /// Eine Lesebestätigung anfordern.
    pub quittung: bool,
    /// Tag und Uhrzeit, zu der sie erst hinausgehen soll.
    pub spaeter: Option<crate::frei::Punkt>,
    /// Dateien, die mitgehen. Gelesen werden sie erst beim Senden.
    pub dateien: Vec<PathBuf>,
    /// Der Entwurf auf dem Server, aus dem das hier entstand.
    pub alt: Option<String>,
}

/// Wann eine geöffnete Mail als gelesen gilt.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Lesen {
    #[default]
    Sofort,
    /// Erst, wenn man die nächste öffnet oder den Ordner verlässt.
    Weiter,
    /// Nur, wer es selbst sagt.
    Selbst,
}

/// Was der Server zu einer Mail zuletzt gesagt hat und was danach noch hinausging, der Reihe nach.
/// Gezeigt wird das eine mit dem anderen darüber. So stimmt es auch, wenn er mittendrin etwas ablehnt.
struct Unterwegs {
    gelesen: bool,
    fahne: Fahne,
    kategorien: Vec<String>,
    ordner: usize,
    taten: Vec<Tat>,
}

impl Unterwegs {
    fn bestaetigen(&mut self, tat: Tat) {
        match tat {
            Tat::Gelesen(ja) => self.gelesen = ja,
            Tat::Fahne(f) => self.fahne = f,
            Tat::Kategorie(k, an) => k.anwenden(an, &mut self.kategorien),
            Tat::Nach(o) | Tat::Junk(_, o) => self.ordner = o,
            Tat::Weg => self.ordner = usize::MAX,
        }
    }

    /// So sieht die Mail aus, wenn alles klappt.
    fn am_ende(&self) -> (bool, Fahne, Vec<String>, usize) {
        let mut ende = Self { taten: vec![], kategorien: self.kategorien.clone(), ..*self };
        self.taten.iter().for_each(|t| ende.bestaetigen(*t));
        (ende.gelesen, ende.fahne, ende.kategorien, ende.ordner)
    }
}

/// Was eine Zeile über ihre Unterhaltung weiß.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Faden {
    /// So viele Mails davon stehen in diesem Ordner.
    pub zahl: usize,
    pub auf: bool,
    /// Eine ältere, die unter der neuesten aufgeklappt ist.
    pub darunter: bool,
    /// Zugeklappt liegt etwas Ungelesenes darin.
    pub ungelesen: bool,
}

/// Alle Mails, dazu der offene Ordner mit Suche, Filter und Auswahl.
pub struct Postfach {
    pub konten: Vec<Konto>,
    pub lesen: Lesen,
    /// Nach dem Löschen oder Verschieben die nächste Mail öffnen.
    pub weiter: bool,
    /// Selbst als ungelesen markiert. Das bleibt so, auch wenn man weitergeht.
    ungelesen_gewollt: Option<usize>,
    ordner: Vec<Ordner>,
    pub favoriten: Vec<usize>,
    favoriten_zu: bool,
    /// Zugeklappte Zeiträume in der Liste.
    gruppen_zu: Vec<String>,
    /// Mails einer Unterhaltung stehen zusammen.
    unterhaltungen: bool,
    aufgeklappt: HashSet<String>,
    /// Nach der Stelle der Mail, nur wo es mehr als eine ist.
    faeden: HashMap<usize, Faden>,
    /// Die neueste zuletzt. Die Stelle einer Mail ändert sich nie.
    mails: Vec<Mail>,
    /// Klein geschriebener Text je Mail, damit die Suche beim Tippen mitkommt.
    suchtext: Vec<String>,
    heute: Datum,
    offener: usize,
    sortierung: Sortierung,
    /// Was der Server im offenen Ordner in dieser Reihenfolge schon schickte, von vorn und ohne Lücke.
    sicht: HashSet<usize>,
    sicht_alles: bool,
    suche: String,
    /// Dasselbe, schon zerlegt.
    frage: Frage,
    /// Was der Server zur laufenden Suche fand. Er kennt den ganzen Text, hier steht nur der Anfang.
    treffer: HashSet<usize>,
    /// Mails, die nur aus einer Suche bekannt sind. Im Ordner fehlen davor noch andere,
    /// darum stehen sie dort erst, wenn die Liste so weit geladen ist.
    nur_gesucht: HashSet<usize>,
    filter: Filter,
    zeilen: Vec<Zeile>,
    ungelesen: Vec<usize>,
    gewaehlt: Option<usize>,
    stelle: Option<usize>,
    /// Sind mehrere Mails ausgewählt, stehen sie hier und keine ist offen. Sonst leer.
    mehrere: HashSet<usize>,
    /// Hier fängt ein Bereich mit Umschalt an.
    anker: Option<usize>,
    /// Die zuletzt angeklickte Mail einer Auswahl. Von hier geht es mit den Pfeiltasten weiter.
    zeiger: Option<usize>,
    /// Zuletzt verschoben: Mails und Ordner, aus denen sie kamen.
    /// Schritt für Schritt, der jüngste hinten.
    letzte: Vec<Vec<(usize, Tat)>>,
    /// Die Stellen in `mails`, die neueste Mail zuerst.
    reihe: Vec<usize>,
    /// Je Ordner alle und ungelesene Mails, wie der Server sie zählt. Leer in der Demo.
    vom_server: Vec<(usize, usize)>,
    echt: bool,
    /// Mails, bei denen der Server noch nicht alles bestätigt hat.
    unterwegs: HashMap<usize, Unterwegs>,
    /// Kennungen von vor einem Umzug. Antworten auf ältere Fragen nennen noch die.
    fruehere: HashMap<String, usize>,
    /// Was noch auf den Server muss, der Reihe nach.
    schritte: Vec<Schritt>,
    /// Mails, deren Text vom Server da ist, die zuletzt geholte hinten.
    voll: Vec<usize>,
    /// Immer `IM_SPEICHER`, nur die Tests haben weniger.
    im_speicher: usize,
}

/// So viele Bytes Text und Bilder geöffneter Mails bleiben im Arbeitsspeicher.
const IM_SPEICHER: usize = 64 << 20;

impl Postfach {
    /// `mails` mit der neuesten zuerst.
    pub fn neu(konten: Vec<Konto>, ordner: Vec<Ordner>, mut mails: Vec<Mail>, heute: Datum) -> Self {
        mails.reverse();
        let suchtext = mails.iter().map(suchtext).collect();
        let mut p = Self {
            reihe: (0..mails.len()).rev().collect(),
            vom_server: vec![],
            echt: false,
            unterwegs: HashMap::new(),
            fruehere: HashMap::new(),
            schritte: vec![],
            voll: vec![],
            im_speicher: IM_SPEICHER,
            konten,
            lesen: Lesen::Sofort,
            weiter: true,
            ungelesen_gewollt: None,
            ordner,
            favoriten: vec![],
            favoriten_zu: false,
            gruppen_zu: vec![],
            unterhaltungen: false,
            aufgeklappt: HashSet::new(),
            faeden: HashMap::new(),
            mails,
            suchtext,
            heute,
            offener: 0,
            suche: String::new(),
            frage: Frage::default(),
            treffer: HashSet::new(),
            nur_gesucht: HashSet::new(),
            sortierung: Sortierung::Neueste,
            sicht: HashSet::new(),
            sicht_alles: false,
            filter: Filter::Alle,
            zeilen: vec![],
            ungelesen: vec![],
            gewaehlt: None,
            stelle: None,
            mehrere: HashSet::new(),
            anker: None,
            zeiger: None,
            letzte: vec![],
        };
        p.auffrischen();
        p
    }

    /// Dieselben Konten und Ordner, von den Mails nur diese eine. Mehr braucht ein Fenster zum Schreiben nicht.
    pub fn nur_mit(&self, id: Option<&str>) -> Self {
        // In der Demo haben Mails keine Kennung.
        let mail = id.filter(|id| !id.is_empty()).and_then(|id| self.mail_mit(id)).cloned();
        let mut p = Self::neu(self.konten.clone(), self.ordner.clone(), mail.into_iter().collect(), self.heute);
        p.echt = self.echt;
        p
    }

    /// Ein Postfach auf einem Server. Die Mails kommen nach und nach mit `einordnen`.
    pub fn vom_server(konten: Vec<Konto>, ordner: Vec<Ordner>, zahlen: Vec<(usize, usize)>, heute: Datum) -> Self {
        let mut p = Self::neu(konten, ordner, vec![], heute);
        p.echt = true;
        p.vom_server = zahlen;
        p.favoriten = p.finden(0, Art::Eingang).into_iter().collect();
        p.offener = p.favoriten.first().copied().unwrap_or(0);
        p.auffrischen();
        p
    }

    pub fn heute(&self) -> Datum {
        self.heute
    }

    pub fn zaehlen(&mut self, zahlen: Vec<(usize, usize)>, heute: Datum) {
        self.vom_server = zahlen;
        self.heute = heute;
        self.auffrischen();
    }

    /// Wie viele Mails auf dem Server in dem Ordner liegen.
    pub fn gesamt(&self, ordner: usize) -> Option<usize> {
        self.vom_server.get(ordner).map(|z| z.0)
    }

    /// Wie viele davon schon hier sind.
    pub fn geladen(&self, ordner: usize) -> usize {
        self.mails.iter().enumerate().filter(|(i, m)| m.ordner == ordner && !self.nur_gesucht.contains(i)).count()
    }

    /// Der Ordner heißt auf dem Server schon so.
    pub fn umbenannt(&mut self, ordner: usize, name: &str) {
        if let Some(o) = self.ordner.get_mut(ordner) {
            o.name = name.into();
        }
    }

    pub fn kennt(&self, ids: &[Mail]) -> bool {
        let da: HashSet<&str> = ids.iter().map(|m| m.id.as_str()).collect();
        self.mails.iter().any(|m| da.contains(m.id.as_str()))
    }

    /// Wie viele Mails im Ordner nicht älter sind als `bis`. So weit ist er lückenlos geladen, was jemand
    /// dahinter abgelegt hat, zählt nicht mit.
    pub fn bis_hier(&self, ordner: usize, bis: (Datum, u16)) -> usize {
        let da = |(i, m): &(usize, &Mail)| m.ordner == ordner && !self.nur_gesucht.contains(i) && zeit(m) >= bis;
        self.mails.iter().enumerate().filter(da).count()
    }

    /// Nimmt Mails vom Server auf, die neueste zuerst. Bekannte werden nur aufgefrischt.
    /// Was dazwischen fehlt, gibt es dort nicht mehr. `von_vorn`: Es sind die neuesten im Ordner.
    /// `alles`: Danach kommt im Ordner nichts mehr.
    pub fn einordnen(&mut self, ordner: usize, neue: Vec<Mail>, von_vorn: bool, alles: bool) {
        if von_vorn || !neue.is_empty() {
            let da: HashSet<&str> = neue.iter().map(|m| m.id.as_str()).collect();
            let ab = neue.first().map(zeit).filter(|_| !von_vorn);
            let bis = neue.last().map(zeit).filter(|_| !alles);
            for (i, m) in self.mails.iter_mut().enumerate() {
                let mut offen = self.unterwegs.get_mut(&i);
                // Es zählt, wo der Server sie zuletzt hatte, nicht wohin sie gerade erst soll.
                let wo = offen.as_ref().map_or(m.ordner, |u| u.ordner);
                if wo == ordner
                    && !da.contains(m.id.as_str())
                    && ab.is_none_or(|a| zeit(m) < a)
                    && bis.is_none_or(|b| zeit(m) > b)
                {
                    match &mut offen {
                        Some(u) => {
                            u.ordner = usize::MAX;
                            m.ordner = u.am_ende().3;
                        }
                        None => m.ordner = usize::MAX,
                    }
                }
            }
        }
        for (i, _) in self.aufnehmen(neue) {
            self.nur_gesucht.remove(&i);
        }
        self.einreihen();
    }

    /// Was der Server zu dieser Suche fand. Kommt es zu spät, sucht hier niemand mehr danach.
    pub fn gefunden(&mut self, text: &str, mails: Vec<Mail>) {
        if !self.sucht() || self.suche != gesucht(text) {
            return;
        }
        for (i, neu) in self.aufnehmen(mails) {
            self.treffer.insert(i);
            if neu {
                self.nur_gesucht.insert(i);
            }
        }
        self.einreihen();
    }

    /// Nimmt Mails auf oder frischt sie auf. Zurück kommt je Mail ihre Stelle und ob sie neu ist.
    fn aufnehmen(&mut self, neue: Vec<Mail>) -> Vec<(usize, bool)> {
        let bekannt: HashMap<String, usize> = self.mails.iter().enumerate().map(|(i, m)| (m.id.clone(), i)).collect();
        let mut stellen = Vec::with_capacity(neue.len());
        for m in neue {
            match bekannt.get(&m.id) {
                Some(&i) => {
                    let alt = &mut self.mails[i];
                    alt.beantwortet = m.beantwortet;
                    alt.unterhaltung.clone_from(&m.unterhaltung);
                    // Ein Entwurf kann inzwischen in Outlook anders heißen.
                    if alt.betreff != m.betreff || alt.vorschau != m.vorschau {
                        // Oder anders weitergehen. Den Text holt das nächste Öffnen neu, unter den Augen ändert er sich nicht.
                        if alt.vorschau != m.vorschau && self.gewaehlt != Some(i) {
                            alt.inhalt = Inhalt::Fehlt;
                        }
                        (alt.tag, alt.uhr) = (m.tag, m.uhr);
                        alt.betreff.clone_from(&m.betreff);
                        alt.vorschau.clone_from(&m.vorschau);
                        self.suchtext[i] = suchtext(alt);
                    }
                    (alt.gelesen, alt.fahne, alt.kategorien, alt.ordner) = match self.unterwegs.get_mut(&i) {
                        Some(u) => {
                            (u.gelesen, u.fahne, u.kategorien, u.ordner) = (m.gelesen, m.fahne, m.kategorien, m.ordner);
                            u.am_ende()
                        }
                        None => (m.gelesen, m.fahne, m.kategorien, m.ordner),
                    };
                    stellen.push((i, false));
                }
                None => {
                    stellen.push((self.mails.len(), true));
                    self.reihe.push(self.mails.len());
                    self.suchtext.push(suchtext(&m));
                    self.mails.push(m);
                }
            }
        }
        stellen
    }

    fn einreihen(&mut self) {
        let mails = &self.mails;
        self.reihe.sort_by(|&a, &b| self.sortierung.vergleichen(&mails[a], &mails[b]));
        // Eine offene Mail, die es nicht mehr gibt, geht zu.
        if self.offene().is_some_and(|m| m.ordner >= self.ordner.len()) {
            self.gewaehlt = None;
        }
        self.auffrischen();
    }

    pub fn sortierung(&self) -> Sortierung {
        self.sortierung
    }

    pub fn sortieren(&mut self, s: Sortierung) {
        self.sortierung = s;
        self.sicht_vergessen();
        self.mehrere.clear();
        self.einreihen();
    }

    pub fn wie(&self) -> Reihe {
        (self.sortierung, self.filter)
    }

    fn sicht_vergessen(&mut self) {
        self.sicht.clear();
        self.sicht_alles = false;
    }

    /// Das nächste Stück in einer anderen Reihenfolge als der üblichen oder mit Filter. Zurück kommt, ob etwas Neues dabei war.
    /// Fragt inzwischen niemand mehr danach, bleibt es weg.
    pub fn sortiert_da(&mut self, wie: Reihe, ordner: usize, mails: Vec<Mail>, alles: bool) -> bool {
        if wie != self.wie() || ordner != self.offener {
            return false;
        }
        let vorher = self.sicht.len();
        for (i, neu) in self.aufnehmen(mails) {
            self.sicht.insert(i);
            // In der Reihe nach Datum fehlt davor vielleicht noch etwas.
            if neu {
                self.nur_gesucht.insert(i);
            }
        }
        self.sicht_alles |= alles;
        self.einreihen();
        self.sicht.len() > vorher
    }

    /// Ab der wievielten Mail das nächste Stück beginnt.
    pub fn sicht_geladen(&self) -> usize {
        self.sicht.iter().filter(|&&i| self.mails[i].ordner == self.offener && self.filter.passt(&self.mails[i])).count()
    }

    /// Was erst beim Öffnen kommt. Findet die Mail über ihre Kennung.
    pub fn fuellen(&mut self, id: &str, fuer: impl FnOnce(&mut Mail)) {
        let Some(i) = self.suche_kennung(id) else { return };
        fuer(&mut self.mails[i]);
        self.voll.retain(|j| *j != i);
        self.voll.push(i);
        // Manche PCs schlafen nur und gehen wochenlang nie aus. Was lange keiner las, kommt beim Öffnen neu.
        let gross = |m: &Mail| match &m.inhalt {
            Inhalt::Text(t) | Inhalt::Html(t) => t.len(),
            Inhalt::Fehlt | Inhalt::Fehler(_) => 0,
        };
        let mut summe: usize = self.voll.iter().map(|j| gross(&self.mails[*j])).sum();
        while summe > self.im_speicher && self.voll.len() > 1 {
            let Some(n) = self.voll.iter().position(|j| *j != i && self.gewaehlt != Some(*j)) else { return };
            let alt = self.voll.remove(n);
            summe -= gross(&self.mails[alt]);
            self.mails[alt].inhalt = Inhalt::Fehlt;
        }
    }

    /// Auch unter einem Namen, den sie vor einem Umzug hatte.
    fn suche_kennung(&self, id: &str) -> Option<usize> {
        self.mails.iter().position(|m| m.id == id).or_else(|| self.fruehere.get(id).copied())
    }

    /// Was immer stimmen muss, egal was gerade unterwegs ist. Für die virtuellen Nutzer.
    pub fn stimmt(&self) -> Result<(), String> {
        let mut schon = HashSet::new();
        for i in self.zeilen.iter().filter_map(Zeile::mail) {
            if i >= self.mails.len() || !schon.insert(i) {
                return Err(format!("Mail {i} steht doppelt in der Liste oder fehlt"));
            }
        }
        if !self.mehrere.is_subset(&schon) {
            return Err("Ausgewählt ist etwas, das niemand sieht".into());
        }
        if self.stelle.is_some_and(|s| self.zeilen.get(s).and_then(Zeile::mail) != self.gewaehlt.or(self.zeiger)) {
            return Err("Markiert ist eine andere Zeile als die offene Mail".into());
        }
        Ok(())
    }

    pub fn ist_offen(&self, id: &str) -> bool {
        self.gewaehlt.is_some() && self.gewaehlt == self.suche_kennung(id)
    }

    fn auffrischen(&mut self) {
        self.ungelesen = vec![0; self.ordner.len()];
        for (n, z) in self.ungelesen.iter_mut().zip(&self.vom_server) {
            *n = z.1;
        }
        let selbst = self.vom_server.is_empty();
        for m in self.mails.iter().filter(|m| selbst && !m.gelesen) {
            if let Some(n) = self.ungelesen.get_mut(m.ordner) {
                *n += 1;
            }
        }
        let sucht = self.sucht();
        self.zeilen.clear();
        let mut gruppe = "";
        let mut name;
        let nach = self.sortierung;
        // Alles hinter der letzten Mail vom Server hätte Lücken davor.
        let hier = |i: &&usize| self.mails[**i].ordner == self.offener;
        let grenze = self.sicht.iter().filter(hier).max_by(|&&a, &&b| nach.vergleichen(&self.mails[a], &self.mails[b])).copied();
        let ohne_luecke = |i: usize| match nach {
            Sortierung::Neueste => !self.nur_gesucht.contains(&i) || self.sicht.contains(&i),
            _ if !self.echt || self.sicht_alles || self.sicht.contains(&i) => true,
            _ => grenze.is_some_and(|g| nach.vergleichen(&self.mails[i], &self.mails[g]).is_le()),
        };
        let mut dran = vec![];
        for &i in &self.reihe {
            let m = &self.mails[i];
            // Die Suche geht durch alle Ordner, sonst zählt nur der offene.
            let dabei = if !sucht {
                m.ordner == self.offener && ohne_luecke(i)
            } else {
                m.ordner < self.ordner.len()
                    && self.frage.rahmen(m, self.offener)
                    && (self.treffer.contains(&i) || self.frage.passt(m, &self.suchtext[i]))
            };
            let passt = self.filter.passt(m);
            // Die offene Mail bleibt stehen, auch wenn sie gerade gelesen wurde.
            if dabei && (passt || self.ist_gewaehlt(i)) {
                dran.push(i);
            }
        }
        // Treffer einer Suche stehen einzeln da, sonst läge der gesuchte vielleicht zugeklappt.
        let zusammen = self.unterhaltungen && nach == Sortierung::Neueste && !sucht;
        for (i, aeltere) in self.faeden_ordnen(dran, zusammen) {
            let m = &self.mails[i];
            {
                name = match nach {
                    Sortierung::Neueste | Sortierung::Aelteste => zeitraum(self.heute, m.tag),
                    Sortierung::Absender => &m.von,
                    Sortierung::Betreff => "",
                };
                if name != gruppe {
                    self.zeilen.push(Zeile::Gruppe(name.into()));
                    gruppe = name;
                }
                if !self.gruppen_zu.iter().any(|g| g == name) {
                    self.zeilen.push(Zeile::Mail(i));
                    self.zeilen.extend(aeltere.into_iter().map(Zeile::Mail));
                }
            }
        }
        // Was man nicht sieht, bleibt auch nicht ausgewählt. Sonst löscht man es aus Versehen mit.
        if !self.mehrere.is_empty() {
            let da: HashSet<usize> = self.zeilen.iter().filter_map(Zeile::mail).filter(|i| self.mehrere.contains(i)).collect();
            self.mehrere = da;
            if self.mehrere.len() < 2 {
                self.gewaehlt = self.mehrere.drain().next();
            }
        }
        let hier = self.gewaehlt.or(self.zeiger.filter(|z| self.mehrere.contains(z)));
        self.stelle = hier.and_then(|g| self.zeilen.iter().position(|z| *z == Zeile::Mail(g)));
    }

    /// Zu jeder Mail, die in der Liste steht, die älteren, die aufgeklappt darunter kommen.
    fn faeden_ordnen(&mut self, dran: Vec<usize>, zusammen: bool) -> Vec<(usize, Vec<usize>)> {
        self.faeden.clear();
        if !zusammen {
            return dran.into_iter().map(|i| (i, vec![])).collect();
        }
        let mut aus: Vec<(usize, Vec<usize>)> = Vec::with_capacity(dran.len());
        let mut wo: HashMap<&str, usize> = HashMap::new();
        for i in dran {
            let u = self.mails[i].unterhaltung.as_str();
            match wo.get(u).filter(|_| !u.is_empty()) {
                Some(&z) => aus[z].1.push(i),
                None => {
                    wo.insert(u, aus.len());
                    aus.push((i, vec![]));
                }
            }
        }
        for (i, aeltere) in aus.iter_mut().filter(|(_, a)| !a.is_empty()) {
            let u = &self.mails[*i].unterhaltung;
            // Was ausgewählt ist, bleibt zu sehen, auch wenn gerade eine neuere dazukam.
            if aeltere.iter().any(|a| self.gewaehlt == Some(*a) || self.mehrere.contains(a)) {
                self.aufgeklappt.insert(u.clone());
            }
            let auf = self.aufgeklappt.contains(u);
            let zahl = aeltere.len() + 1;
            let ungelesen = !auf && aeltere.iter().any(|a| !self.mails[*a].gelesen);
            self.faeden.insert(*i, Faden { zahl, auf, darunter: false, ungelesen });
            if auf {
                self.faeden.extend(aeltere.iter().map(|a| (*a, Faden { zahl, auf, darunter: true, ungelesen: false })));
            } else {
                aeltere.clear();
            }
        }
        aus
    }

    pub fn unterhaltungen(&self) -> bool {
        self.unterhaltungen
    }

    pub fn unterhaltungen_zeigen(&mut self, an: bool) {
        if an != self.unterhaltungen {
            self.unterhaltungen = an;
            self.auffrischen();
        }
    }

    /// So viele Mails liegen gerade zugeklappt unter einer anderen.
    pub fn verdeckt(&self) -> usize {
        self.faeden.values().filter(|f| !f.auf).map(|f| f.zahl - 1).sum()
    }

    pub fn faden(&self, mail: usize) -> Option<Faden> {
        self.faeden.get(&mail).copied()
    }

    /// Klappt die Unterhaltung dieser Mail auf oder zu. Beim Zuklappen geht die Auswahl auf die neueste über,
    /// sonst bliebe etwas ausgewählt, das niemand sieht.
    pub fn faden_klappen(&mut self, mail: usize, auf: bool) {
        let Some(f) = self.faden(mail).filter(|f| f.auf != auf) else { return };
        let u = self.mails[mail].unterhaltung.clone();
        if auf {
            self.aufgeklappt.insert(u);
            return self.auffrischen();
        }
        let zeilen: Vec<usize> =
            self.zeilen.iter().filter_map(Zeile::mail).filter(|i| self.mails[*i].unterhaltung == u).collect();
        debug_assert_eq!(zeilen.len(), f.zahl);
        let gewaehlt = zeilen.iter().skip(1).any(|i| self.ist_gewaehlt(*i));
        self.aufgeklappt.remove(&u);
        if gewaehlt {
            self.mehrere.clear();
            self.gewaehlt = None;
            self.auffrischen();
            if let Some(z) = zeilen.first().and_then(|e| self.zeilen.iter().position(|z| z.mail() == Some(*e))) {
                return self.oeffnen(z);
            }
        }
        self.auffrischen();
    }

    /// Sucht nach allen Wörtern in allen Ordnern, egal in welcher Reihenfolge. Leer zeigt den offenen Ordner.
    pub fn suche(&mut self, text: &str) {
        let neu = gesucht(text);
        if neu != self.suche {
            self.treffer.clear();
            self.mehrere.clear();
        }
        self.frage = Frage::lesen(&neu, self.heute);
        self.suche = neu;
        self.auffrischen();
    }

    pub fn sucht(&self) -> bool {
        !self.frage.leer()
    }

    pub fn frage(&self) -> &Frage {
        &self.frage
    }

    pub fn filter(&self) -> Filter {
        self.filter
    }

    pub fn filtern(&mut self, filter: Filter) {
        self.filter = filter;
        self.sicht_vergessen();
        self.mehrere.clear();
        self.auffrischen();
    }

    pub fn gruppe_zu(&self, name: &str) -> bool {
        self.gruppen_zu.iter().any(|g| g == name)
    }

    pub fn gruppe_klappen(&mut self, name: &str) {
        match self.gruppen_zu.iter().position(|g| g == name) {
            Some(i) => drop(self.gruppen_zu.remove(i)),
            None => self.gruppen_zu.push(name.into()),
        }
        self.auffrischen();
    }

    pub fn zeilen(&self) -> &[Zeile] {
        &self.zeilen
    }

    pub fn anzahl(&self) -> usize {
        self.zeilen.iter().filter(|z| matches!(z, Zeile::Mail(_))).count()
    }

    pub fn mail(&self, i: usize) -> Option<&Mail> {
        self.mails.get(i)
    }

    /// In welcher Zeile der Liste sie gerade steht.
    pub fn zeile_mit(&self, id: &str) -> Option<usize> {
        let i = self.suche_kennung(id)?;
        self.zeilen.iter().position(|z| z.mail() == Some(i))
    }

    pub fn mail_mit(&self, id: &str) -> Option<&Mail> {
        self.suche_kennung(id).and_then(|i| self.mail(i))
    }

    /// Ordner, Suche und Reihenfolge, die gerade zu sehen sind.
    pub fn blick(&self) -> (usize, String, Reihe) {
        (self.offener, self.suche.clone(), self.wie())
    }

    // Ordner

    pub fn ordner(&self, i: usize) -> Option<&Ordner> {
        self.ordner.get(i)
    }

    /// Wer schon geschrieben hat, soweit es nach Vor- und Nachname aussieht.
    pub fn leute(&self) -> impl Iterator<Item = &str> {
        let mut schon = std::collections::HashSet::new();
        self.mails.iter().map(|m| m.von.as_str()).filter(move |v| {
            let teile: Vec<&str> = v.split_whitespace().collect();
            let name = |t: &&str| t.starts_with(char::is_uppercase) && t.chars().all(|c| c.is_alphabetic() || c == '-');
            (2..=3).contains(&teile.len()) && teile.iter().all(name) && schon.insert(*v)
        })
    }

    /// Wie jemand mit dieser Adresse in seinen Mails heißt, nach der neuesten.
    pub fn name_von(&self, adresse: &str) -> Option<&str> {
        let m = self.mails.iter().rev().find(|m| m.adresse.eq_ignore_ascii_case(adresse))?;
        (!m.von.is_empty()).then_some(m.von.as_str())
    }

    pub fn alle_ordner(&self) -> &[Ordner] {
        &self.ordner
    }

    pub fn offener(&self) -> usize {
        self.offener
    }

    pub fn ungelesen(&self, ordner: usize) -> usize {
        self.ungelesen.get(ordner).copied().unwrap_or(0)
    }

    /// Was im Baum zu sehen ist, Zugeklapptes fehlt.
    pub fn baum(&self) -> Vec<Ast> {
        let mut aus = vec![];
        if !self.favoriten.is_empty() {
            aus.push(Ast::Favoriten);
            if !self.favoriten_zu {
                aus.extend(self.favoriten.iter().map(|&i| Ast::Favorit(i)));
            }
        }
        for (k, konto) in self.konten.iter().enumerate() {
            aus.push(Ast::Konto(k));
            if konto.zu {
                continue;
            }
            let mut verdeckt_ab = usize::MAX;
            for (i, o) in self.ordner.iter().enumerate().filter(|(_, o)| o.konto == k) {
                if o.tiefe > verdeckt_ab {
                    continue;
                }
                verdeckt_ab = if o.zu { o.tiefe } else { usize::MAX };
                aus.push(Ast::Ordner(i));
            }
        }
        aus
    }

    pub fn hat_unterordner(&self, i: usize) -> bool {
        matches!((self.ordner.get(i), self.ordner.get(i + 1)), (Some(a), Some(b)) if a.konto == b.konto && b.tiefe > a.tiefe)
    }

    /// Wie viele Ordner darin liegen, auch tiefer.
    pub fn unterordner(&self, i: usize) -> usize {
        let Some(o) = self.ordner.get(i) else { return 0 };
        self.ordner[i + 1..].iter().take_while(|u| u.konto == o.konto && u.tiefe > o.tiefe).count()
    }

    /// Liegt der Ordner schon irgendwo unter den gelöschten?
    pub fn in_geloescht(&self, i: usize) -> bool {
        let Some(mut unten) = self.ordner.get(i) else { return false };
        for o in self.ordner[..i].iter().rev().filter(|o| o.konto == unten.konto) {
            if o.tiefe < unten.tiefe {
                if o.art == Art::Geloescht {
                    return true;
                }
                unten = o;
            }
        }
        false
    }

    pub fn ist_zu(&self, ast: Ast) -> Option<bool> {
        match ast {
            Ast::Favoriten => Some(self.favoriten_zu),
            Ast::Favorit(_) => None,
            Ast::Konto(k) => self.konten.get(k).map(|k| k.zu),
            Ast::Ordner(i) => self.hat_unterordner(i).then(|| self.ordner[i].zu),
        }
    }

    pub fn klappen(&mut self, ast: Ast, zu: bool) {
        match ast {
            Ast::Favoriten => self.favoriten_zu = zu,
            Ast::Favorit(_) => {}
            Ast::Konto(k) => {
                if let Some(k) = self.konten.get_mut(k) {
                    k.zu = zu;
                }
            }
            Ast::Ordner(i) => {
                if let Some(o) = self.ordner.get_mut(i) {
                    o.zu = zu;
                }
            }
        }
    }

    pub fn ordner_oeffnen(&mut self, i: usize) {
        if i < self.ordner.len() {
            self.verlassen();
            self.offener = i;
            self.sicht_vergessen();
            self.gewaehlt = None;
            self.mehrere.clear();
            self.auffrischen();
        }
    }

    /// Das Postfach, das sich andere mit einem teilen. Was dort weg ist, ist für alle weg.
    pub fn geteilt(&self, ordner: usize) -> Option<&str> {
        let konto = self.ordner.get(ordner)?.konto;
        self.konten.get(konto).filter(|_| konto > 0).map(|k| k.name.as_str())
    }

    /// Dasselbe für mehrere Mails. Eine reicht.
    pub fn geteilte_mails(&self, mails: &[usize]) -> Option<&str> {
        mails.iter().find_map(|&i| self.geteilt(self.mails.get(i)?.ordner))
    }

    pub fn finden(&self, konto: usize, art: Art) -> Option<usize> {
        self.ordner.iter().position(|o| o.konto == konto && o.art == art)
    }

    // Auswahl

    /// Öffnet die Mail in dieser Zeile und merkt sie als gelesen. Auf einer Gruppe passiert nichts.
    pub fn oeffnen(&mut self, zeile: usize) {
        if let Some(&Zeile::Mail(i)) = self.zeilen.get(zeile) {
            if self.gewaehlt != Some(i) {
                self.verlassen();
            }
            self.mehrere.clear();
            self.gewaehlt = Some(i);
            self.anker = Some(i);
            self.zeiger = Some(i);
            if self.lesen == Lesen::Sofort {
                self.vormerken(i, Tat::Gelesen(true));
            }
            self.auffrischen();
        }
    }

    /// Es geht weg von der offenen Mail.
    fn verlassen(&mut self) {
        let gewollt = self.ungelesen_gewollt.take();
        if let Some(i) = self.gewaehlt.filter(|i| self.lesen == Lesen::Weiter && gewollt != Some(*i)) {
            self.vormerken(i, Tat::Gelesen(true));
        }
    }

    /// Strg und Klick: nimmt eine Mail dazu oder wieder weg.
    pub fn dazu(&mut self, zeile: usize) {
        let Some(i) = self.zeilen.get(zeile).and_then(Zeile::mail) else { return };
        let mut neu: HashSet<usize> = self.ausgewaehlt().into_iter().collect();
        if !neu.remove(&i) {
            neu.insert(i);
        }
        self.anker = Some(i);
        self.zeiger = Some(i);
        self.auswaehlen(neu);
    }

    /// Umschalt und Klick: alles vom letzten Klick bis hier. Mit `dazu` bleibt, was schon ausgewählt war.
    pub fn bis(&mut self, zeile: usize, dazu: bool) {
        let Some(i) = self.zeilen.get(zeile).and_then(Zeile::mail) else { return };
        let von = self.anker.and_then(|a| self.zeilen.iter().position(|z| *z == Zeile::Mail(a)));
        let von = von.unwrap_or_else(|| {
            self.anker = Some(i);
            zeile
        });
        let mut neu: HashSet<usize> = self.zeilen[von.min(zeile)..=von.max(zeile)].iter().filter_map(Zeile::mail).collect();
        if dazu {
            neu.extend(self.ausgewaehlt());
        }
        self.zeiger = Some(i);
        self.auswaehlen(neu);
    }

    /// Alles, was in der Liste steht.
    pub fn alle_auswaehlen(&mut self) {
        let alle: HashSet<usize> = self.zeilen.iter().filter_map(Zeile::mail).collect();
        if self.zeiger.is_none_or(|z| !alle.contains(&z)) {
            self.zeiger = self.zeilen.iter().find_map(Zeile::mail);
            self.anker = self.zeiger;
        }
        self.auswaehlen(alle);
    }

    fn auswaehlen(&mut self, neu: HashSet<usize>) {
        self.gewaehlt = None;
        self.mehrere = neu;
        // Eine einzelne geht wie bei einem Klick auf.
        if self.mehrere.len() == 1 {
            let i = self.mehrere.drain().next();
            self.gewaehlt = i;
            self.zeiger = i;
            if let Some(i) = i.filter(|_| self.lesen == Lesen::Sofort) {
                return self.machen(i, Tat::Gelesen(true));
            }
        }
        self.auffrischen();
    }

    /// Alle ausgewählten Mails, wie sie in der Liste stehen. Auch die eine offene.
    pub fn ausgewaehlt(&self) -> Vec<usize> {
        if self.mehrere.is_empty() {
            return self.gewaehlt.into_iter().collect();
        }
        self.zeilen.iter().filter_map(Zeile::mail).filter(|i| self.mehrere.contains(i)).collect()
    }

    pub fn ist_gewaehlt(&self, mail: usize) -> bool {
        self.gewaehlt == Some(mail) || self.mehrere.contains(&mail)
    }

    /// Wie viele ausgewählt sind, wenn es mehr als eine ist.
    pub fn mehrere(&self) -> Option<usize> {
        (!self.mehrere.is_empty()).then_some(self.mehrere.len())
    }

    pub fn schliessen(&mut self) {
        self.gewaehlt = None;
        self.mehrere.clear();
        self.auffrischen();
    }

    pub fn offene(&self) -> Option<&Mail> {
        self.mails.get(self.gewaehlt?)
    }

    pub fn gewaehlt(&self) -> Option<usize> {
        self.gewaehlt
    }

    /// Was jemand nach der offenen Mail wohl als Nächstes liest und noch keinen Text hat: die zwei darunter, dann die darüber.
    pub fn nachbarn(&self) -> Vec<&Mail> {
        let Some(hier) = self.stelle.filter(|h| *h < self.zeilen.len()) else { return vec![] };
        let mail = |z: &Zeile| if let Zeile::Mail(i) = z { self.mails.get(*i) } else { None };
        let (davor, ab) = (&self.zeilen[..hier], &self.zeilen[hier + 1..]);
        let unten = ab.iter().filter_map(mail).take(2);
        unten.chain(davor.iter().rev().filter_map(mail).take(1)).filter(|m| matches!(m.inhalt, Inhalt::Fehlt)).collect()
    }

    /// Die Zeile der offenen Mail. Sind mehrere ausgewählt, die zuletzt angeklickte.
    pub fn stelle(&self) -> Option<usize> {
        self.stelle
    }

    /// Die nächste Mail ab der Zeile, mit `schritt` Mails Abstand. Bleibt am Rand stehen.
    pub fn weiter(&self, von: Option<usize>, schritt: isize) -> Option<usize> {
        let mails: Vec<usize> = (0..self.zeilen.len()).filter(|&i| matches!(self.zeilen[i], Zeile::Mail(_))).collect();
        let letzte = mails.len().checked_sub(1)?;
        let jetzt = von.and_then(|v| mails.binary_search(&v).ok());
        Some(mails[jetzt.map_or(0, |j| j.saturating_add_signed(schritt).min(letzte))])
    }

    // Was man mit einer Mail tun kann

    /// Ob das Postfach auf einem Server liegt. Sonst ist es die Demo.
    pub fn echt(&self) -> bool {
        self.echt
    }

    /// Was seit dem letzten Mal auf den Server muss.
    pub fn schritte(&mut self) -> Vec<Schritt> {
        std::mem::take(&mut self.schritte)
    }

    /// Ändert eine Mail hier und merkt es für den Server vor.
    fn machen(&mut self, i: usize, tat: Tat) {
        self.vormerken(i, tat);
        self.auffrischen();
    }

    /// Wie `machen`, nur ohne die Liste neu zu bauen. Bei vielen Mails reicht das einmal am Ende.
    fn vormerken(&mut self, i: usize, tat: Tat) {
        let vorher = self.mails.get(i).map(|m| (m.gelesen, m.fahne, m.kategorien.clone(), m.ordner));
        let davor = self.setzen(i, tat);
        if let Tat::Nach(o) | Tat::Junk(_, o) = tat {
            // Liegt sie dort mitten im Geladenen, fehlt davor nichts und sie gehört in die Liste.
            let da = |(j, m): &(usize, &Mail)| m.ordner == o && *j != i && !self.nur_gesucht.contains(j);
            let bis = self.mails.iter().enumerate().filter(da).map(|(_, m)| zeit(m)).min();
            if bis.is_some_and(|b| zeit(&self.mails[i]) >= b) {
                self.nur_gesucht.remove(&i);
            }
        }
        if let (Some(davor), Some((gelesen, fahne, kategorien, ordner)), true) = (davor.filter(|d| *d != tat), vorher, self.echt)
        {
            self.unterwegs.entry(i).or_insert(Unterwegs { gelesen, fahne, kategorien, ordner, taten: vec![] }).taten.push(tat);
            self.schritte.push(Schritt { id: self.mails[i].id.clone(), tat, davor });
        }
    }

    /// Ändert nur hier, samt den Zahlen am Ordner. Zurück kommt, was es wieder aufhebt.
    fn setzen(&mut self, i: usize, tat: Tat) -> Option<Tat> {
        let m = self.mails.get_mut(i)?;
        let (ordner, gelesen) = (m.ordner, m.gelesen);
        let davor = match tat {
            Tat::Gelesen(ja) => Tat::Gelesen(std::mem::replace(&mut m.gelesen, ja)),
            Tat::Fahne(f) => Tat::Fahne(std::mem::replace(&mut m.fahne, f)),
            Tat::Kategorie(k, an) => {
                let davor = k.in_liste(&m.kategorien);
                k.anwenden(an, &mut m.kategorien);
                Tat::Kategorie(k, davor)
            }
            Tat::Nach(o) | Tat::Junk(_, o) => Tat::Nach(std::mem::replace(&mut m.ordner, o)),
            Tat::Weg => Tat::Nach(std::mem::replace(&mut m.ordner, usize::MAX)),
        };
        let (neu, jetzt) = (m.ordner, m.gelesen);
        if let Some(z) = self.vom_server.get_mut(ordner) {
            *z = (z.0.saturating_sub(1), z.1.saturating_sub(usize::from(!gelesen)));
        }
        if let Some(z) = self.vom_server.get_mut(neu) {
            *z = (z.0 + 1, z.1 + usize::from(!jetzt));
        }
        Some(davor)
    }

    /// Der Server hat geantwortet. Bei Erfolg kann die Mail danach anders heißen, sonst kommt alles zurück.
    /// Sagt, in welchem Ordner die Mail jetzt unter einem unbekannten Namen liegt und neu geladen werden muss.
    pub fn bestaetigt(&mut self, s: &Schritt, erg: Result<Option<String>, ()>) -> Option<usize> {
        let i = self.suche_kennung(&s.id)?;
        let u = self.unterwegs.get_mut(&i)?;
        let konto = |o: usize| self.ordner.get(o).map(|o| o.konto);
        let fort = match (s.tat, &erg) {
            (Tat::Nach(o), Ok(None)) if konto(o) != konto(u.ordner) => Some(o),
            _ => None,
        };
        // Der Server arbeitet der Reihe nach, es ist immer die älteste davon.
        if let Some(n) = u.taten.iter().position(|t| *t == s.tat) {
            u.taten.remove(n);
        }
        if erg.is_ok() {
            u.bestaetigen(s.tat);
        } else {
            self.letzte.iter_mut().for_each(|l| l.retain(|(m, _)| *m != i));
            self.letzte.retain(|l| !l.is_empty());
        }
        let (gelesen, fahne, kategorien, ordner) = u.am_ende();
        if u.taten.is_empty() {
            self.unterwegs.remove(&i);
        }
        self.setzen(i, Tat::Gelesen(gelesen));
        self.setzen(i, Tat::Fahne(fahne));
        self.mails[i].kategorien = kategorien;
        self.setzen(i, if ordner == usize::MAX || fort.is_some() { Tat::Weg } else { Tat::Nach(ordner) });
        if let Ok(Some(neu)) = erg {
            self.fruehere.insert(std::mem::replace(&mut self.mails[i].id, neu), i);
        }
        self.auffrischen();
        fort
    }

    /// Gilt für alles, was ausgewählt ist.
    pub fn gelesen_merken(&mut self, gelesen: bool) {
        for i in self.ausgewaehlt() {
            self.vormerken(i, Tat::Gelesen(gelesen));
        }
        self.ungelesen_gewollt = self.gewaehlt.filter(|_| !gelesen);
        self.auffrischen();
    }

    /// Der Server hat in dem Ordner schon alles auf gelesen gestellt.
    pub fn alle_gelesen(&mut self, ordner: usize) {
        for m in self.mails.iter_mut().filter(|m| m.ordner == ordner) {
            m.gelesen = true;
        }
        if let Some(z) = self.vom_server.get_mut(ordner) {
            z.1 = 0;
        }
        self.auffrischen();
    }

    pub fn kennzeichnen(&mut self, mails: &[usize], fahne: Fahne) {
        for &i in mails {
            self.vormerken(i, Tat::Fahne(fahne));
        }
        self.auffrischen();
    }

    /// Gibt Mails diese Kategorie oder nimmt sie ihnen.
    pub fn kategorisieren(&mut self, mails: &[usize], k: Kategorie, an: bool) {
        for &i in mails {
            self.vormerken(i, Tat::Kategorie(k, an));
        }
        self.auffrischen();
    }

    /// Alle Kategorien, die eine geladene Mail trägt, nach Namen.
    pub fn benutzte_kategorien(&self) -> Vec<String> {
        let alle: BTreeSet<&String> = self.mails.iter().flat_map(|m| &m.kategorien).collect();
        alle.into_iter().cloned().collect()
    }

    /// Verschiebt Mails und sagt, wie viele es waren. Waren sie offen oder ausgewählt, geht die nächste auf.
    pub fn verschieben(&mut self, mails: &[usize], ziel: usize) -> usize {
        self.umlegen(mails.iter().map(|&i| (i, ziel)).collect(), Tat::Nach)
    }

    /// Meldet Mails als Junk und sperrt ihre Absender, oder holt sie zurück in den Posteingang und gibt sie frei.
    pub fn als_junk(&mut self, mails: &[usize], junk: bool) -> usize {
        let ziel = |&i: &usize| {
            let konto = self.ordner.get(self.mails.get(i)?.ordner)?.konto;
            Some((i, self.finden(konto, if junk { Art::Junk } else { Art::Eingang })?))
        };
        let wohin = mails.iter().filter_map(ziel).collect();
        self.umlegen(wohin, |o| Tat::Junk(junk, o))
    }

    /// Löscht Mails, die schon bei den gelöschten liegen, für immer. Andere bleiben, wo sie sind.
    pub fn vernichten(&mut self, mails: &[usize]) -> usize {
        let weg: Vec<_> = mails.iter().filter(|i| self.ist_geloescht(**i)).map(|&i| (i, Tat::Weg)).collect();
        if !weg.is_empty() {
            self.letzte.clear();
            self.wegnehmen(&weg);
        }
        weg.len()
    }

    pub fn ist_geloescht(&self, mail: usize) -> bool {
        self.mails.get(mail).and_then(|m| self.ordner.get(m.ordner)).is_some_and(|o| o.art == Art::Geloescht)
    }

    fn umlegen(&mut self, mut wohin: Vec<(usize, usize)>, tat: impl Fn(usize) -> Tat) -> usize {
        wohin.retain(|&(i, ziel)| {
            ziel < self.ordner.len() && self.mails.get(i).is_some_and(|m| m.ordner != ziel && m.ordner < self.ordner.len())
        });
        if !wohin.is_empty() {
            // In einem anderen Postfach heißt die Mail anders, und Exchange sagt nicht wie. Von dort holt sie niemand zurück.
            let konto = |o: usize| self.ordner[o].konto;
            let hier = wohin.iter().map(|&(i, ziel)| (i, self.mails[i].ordner, ziel));
            // Beim Zurückholen soll auch der Absender wieder frei sein. Das legt Exchange immer in den Posteingang.
            let davor = |von: usize, ziel| match tat(ziel) {
                Tat::Junk(true, _) if self.ordner[von].art == Art::Eingang => Tat::Junk(false, von),
                _ => Tat::Nach(von),
            };
            let schritt: Vec<_> =
                hier.filter(|&(_, von, ziel)| konto(von) == konto(ziel)).map(|(i, von, ziel)| (i, davor(von, ziel))).collect();
            if schritt.is_empty() {
                // „Rückgängig“ träfe sonst etwas Älteres, als man gerade meint.
                self.letzte.clear();
            } else {
                self.letzte.push(schritt);
                let zu_viel = self.letzte.len().saturating_sub(SCHRITTE_ZURUECK);
                self.letzte.drain(..zu_viel);
            }
            let taten: Vec<_> = wohin.iter().map(|&(i, ziel)| (i, tat(ziel))).collect();
            self.wegnehmen(&taten);
        }
        wohin.len()
    }

    fn wegnehmen(&mut self, taten: &[(usize, Tat)]) {
        let betroffen = taten.iter().any(|&(i, _)| self.ist_gewaehlt(i));
        // Weiter geht es dort, wo die oberste ausgewählte stand.
        let stelle = self.zeilen.iter().position(|z| z.mail().is_some_and(|i| self.ist_gewaehlt(i)));
        for &(i, tat) in taten {
            self.vormerken(i, tat);
        }
        self.auffrischen();
        // In der Suche stehen sie noch da, im Ordner sind sie weg.
        if betroffen && self.stelle.is_none() && self.mehrere.is_empty() {
            self.gewaehlt = None;
            if let Some(s) = stelle.filter(|_| self.weiter) {
                let naechste = (s..self.zeilen.len()).chain((0..s.min(self.zeilen.len())).rev());
                let ziel = naechste.into_iter().find(|&i| matches!(self.zeilen[i], Zeile::Mail(_)));
                if let Some(i) = ziel {
                    self.oeffnen(i);
                }
            }
        }
    }

    /// Verschiebt jede Mail in den Ordner dieser Art in ihrem Postfach, zum Beispiel zu den gelöschten.
    pub fn ablegen(&mut self, mails: &[usize], art: Art) -> usize {
        let ziel = |&i: &usize| {
            let konto = self.ordner.get(self.mails.get(i)?.ordner)?.konto;
            Some((i, self.finden(konto, art)?))
        };
        let wohin = mails.iter().filter_map(ziel).collect();
        self.umlegen(wohin, Tat::Nach)
    }

    pub fn geht_zurueck(&self) -> bool {
        !self.letzte.is_empty()
    }

    /// Holt zurück, was zuletzt verschoben wurde. Auch mehrere auf einmal.
    pub fn zurueckholen(&mut self) -> bool {
        let letzte = self.letzte.pop().unwrap_or_default();
        for &(mail, tat) in &letzte {
            self.vormerken(mail, tat);
        }
        self.auffrischen();
        !letzte.is_empty()
    }

    // Schreiben

    pub fn leerer_entwurf(&self) -> Entwurf {
        Entwurf { konto: self.ordner.get(self.offener).map_or(0, |o| o.konto), ..Default::default() }
    }

    pub fn antwort(&self, art: Antwort) -> Option<Entwurf> {
        let auf = self.gewaehlt;
        let m = self.offene()?;
        let konto = self.ordner.get(m.ordner)?.konto;
        let ich = &self.konten.get(konto)?.adresse;
        let (mut an, mut cc) = (vec![], vec![]);
        if art != Antwort::Weiter {
            // Auf eine selbst geschriebene Mail antwortet man deren Empfängern.
            // Im geteilten Postfach liegt unter „Gesendet“ auch, was jemand mit der eigenen Adresse schrieb.
            let gesendet = self.ordner.get(m.ordner).is_some_and(|o| o.art == Art::Gesendet);
            let meine = |k: &Konto| k.adresse.eq_ignore_ascii_case(&m.adresse);
            let selbst = m.adresse.eq_ignore_ascii_case(ich) || (gesendet && self.konten.iter().any(meine));
            let wunsch: Vec<String> = adressen(&m.antwort_an).into_iter().filter(|a| a.contains('@')).collect();
            an = match selbst {
                true => adressen(&m.an),
                false if wunsch.is_empty() => vec![m.adresse.clone()],
                false => wunsch,
            };
            if art == Antwort::Alle {
                an.extend(adressen(&m.an).into_iter().filter(|a| !a.eq_ignore_ascii_case(ich)));
                cc = adressen(&m.cc);
                cc.retain(|a| !a.eq_ignore_ascii_case(ich));
            }
            let mut schon = std::collections::HashSet::new();
            // Exchange nennt manchmal nur den Namen, ohne Adresse geht dorthin nichts.
            an.retain(|a| !a.is_empty() && schon.insert(a.to_lowercase()));
            cc.retain(|a| !a.is_empty() && schon.insert(a.to_lowercase()));
        }
        let vorsatz = if art == Antwort::Weiter { t!("WG: ") } else { t!("AW: ") };
        let betreff = echter_betreff(m);
        let schon = betreff.get(..vorsatz.len()).is_some_and(|b| b.eq_ignore_ascii_case(vorsatz));
        let betreff = if schon { betreff.into() } else { format!("{vorsatz}{betreff}") };
        if self.echt {
            // Exchange hängt die alte Mail selbst darunter, so wie sie gestaltet war.
            return Some(Entwurf {
                konto,
                auf,
                art: Some(art),
                an: an.join("; "),
                cc: cc.join("; "),
                betreff,
                ..Entwurf::default()
            });
        }
        let text = match &m.inhalt {
            Inhalt::Text(t) => t.clone(),
            Inhalt::Html(h) => html::als_text(h),
            Inhalt::Fehlt | Inhalt::Fehler(_) => return None,
        };
        Some(Entwurf {
            konto,
            auf: auf.filter(|_| art != Antwort::Weiter),
            art: Some(art),
            an: an.join("; "),
            cc: cc.join("; "),
            betreff,
            text: tf!(
                "\n\n\n________________________________\nVon: {} <{}>\nGesendet: {}, {}\nAn: {}\nBetreff: {}\n\n{text}",
                m.von,
                m.adresse,
                m.tag.lang(),
                m.uhr,
                adressen(&m.an).join("; "),
                m.betreff; text
            ),
            ..Entwurf::default()
        })
    }

    /// Legt die Mail unter „Gesendet" ab. In der Probe geht nichts ins Netz.
    pub fn senden(&mut self, e: Entwurf, uhr: String) -> Result<(), String> {
        e.pruefen()?;
        let an = [&e.an, &e.cc]
            .iter()
            .filter(|t| !t.trim().is_empty())
            .map(|t| empfaenger(t))
            .collect::<Result<Vec<_>, _>>()?
            .concat();
        let auf = e.auf.filter(|_| e.art != Some(Antwort::Weiter));
        self.ablegen_neu(e, an, uhr, Art::Gesendet)?;
        if let Some(m) = auf.and_then(|i| self.mails.get_mut(i)) {
            m.beantwortet = true;
        }
        Ok(())
    }

    pub fn entwurf_sichern(&mut self, e: Entwurf, uhr: String) -> Result<(), String> {
        let an = e.an.split([';', ',']).map(|a| a.trim().to_string()).filter(|a| !a.is_empty()).collect();
        self.ablegen_neu(e, an, uhr, Art::Entwuerfe)
    }

    fn ablegen_neu(&mut self, e: Entwurf, an: Vec<String>, uhr: String, art: Art) -> Result<(), String> {
        let ordner = self.finden(e.konto, art).ok_or(t!("In diesem Postfach fehlt der Ordner dafür."))?;
        let wer =
            |t: &str| t.split([';', ',']).map(str::trim).filter(|a| !a.is_empty()).map(|a| Wer::from(a.to_string())).collect();
        let m = Mail {
            id: String::new(),
            von: t!("Pascal").into(),
            adresse: self.konten[e.konto].adresse.clone(),
            an: an.into_iter().map(Wer::from).collect(),
            cc: wer(&e.cc),
            bcc: wer(&e.bcc),
            betreff: if e.betreff.trim().is_empty() { t!("(Ohne Betreff)").into() } else { e.betreff.trim().into() },
            vorschau: e.text.lines().map(str::trim).find(|z| !z.is_empty()).unwrap_or("").into(),
            tag: self.heute,
            uhr,
            inhalt: match e.gestalt.is_empty() && e.links.is_empty() {
                true => Inhalt::Text(e.text),
                false => Inhalt::Html(gestalt::als_html_mit(&e.text, &e.gestalt, &e.links)),
            },
            gelesen: true,
            fahne: Fahne::Keine,
            beantwortet: false,
            kategorien: vec![],
            wichtig: e.wichtig,
            quittung: e.quittung,
            spaeter: e.spaeter,
            einladung: None,
            gefaelscht: false,
            innen: false,
            antwort_an: vec![],
            anhang: !e.dateien.is_empty(),
            anhaenge: e.dateien.iter().map(|d| Anhang { id: String::new(), name: dateiname(d), byte: 0 }).collect(),
            ordner,
            unterhaltung: String::new(),
        };
        self.suchtext.push(suchtext(&m));
        self.reihe.insert(0, self.mails.len());
        self.mails.push(m);
        self.auffrischen();
        Ok(())
    }

    pub fn ist_entwurf(&self) -> bool {
        self.offene().and_then(|m| self.ordner.get(m.ordner)).is_some_and(|o| o.art == Art::Entwuerfe)
    }

    /// Nimmt den offenen Entwurf zum Weiterschreiben heraus.
    pub fn entwurf_aufnehmen(&mut self) -> Option<Entwurf> {
        if !self.ist_entwurf() {
            return None;
        }
        if self.echt {
            // Der alte bleibt liegen, bis der neue auf dem Server ist.
            let m = self.offene()?;
            let g = match &m.inhalt {
                Inhalt::Text(t) => Gelesen { text: t.clone(), ..Gelesen::default() },
                Inhalt::Html(h) => html::lesen(h),
                Inhalt::Fehlt | Inhalt::Fehler(_) => return None,
            };
            // In Outlook liegt auch ein Entwurf für ein geteiltes Postfach meist bei den eigenen.
            let von = self.konten.iter().position(|k| k.adresse.eq_ignore_ascii_case(&m.adresse));
            return Some(Entwurf {
                gestalt: g.marken,
                links: g.links,
                breiten: g.breiten,
                konto: von.unwrap_or(self.ordner[m.ordner].konto),
                an: adressen(&m.an).join("; "),
                cc: adressen(&m.cc).join("; "),
                bcc: adressen(&m.bcc).join("; "),
                wichtig: m.wichtig,
                quittung: m.quittung,
                spaeter: m.spaeter,
                betreff: echter_betreff(m).into(),
                text: g.text,
                alt: Some(m.id.clone()),
                ..Entwurf::default()
            });
        }
        let i = self.gewaehlt.take()?;
        self.letzte.clear();
        let m = self.mails[i].clone();
        let betreff = echter_betreff(&m).to_string();
        // Kein Ordner heißt weg. Entfernen würde die Stellen aller späteren Mails verschieben.
        self.mails[i].ordner = usize::MAX;
        self.auffrischen();
        let g = match m.inhalt {
            Inhalt::Text(text) => Gelesen { text, ..Gelesen::default() },
            Inhalt::Html(h) => html::lesen(&h),
            Inhalt::Fehlt | Inhalt::Fehler(_) => Default::default(),
        };
        Some(Entwurf {
            konto: self.ordner[m.ordner].konto,
            an: adressen(&m.an).join("; "),
            cc: adressen(&m.cc).join("; "),
            bcc: adressen(&m.bcc).join("; "),
            wichtig: m.wichtig,
            quittung: m.quittung,
            spaeter: m.spaeter,
            betreff,
            text: g.text,
            gestalt: g.marken,
            links: g.links,
            breiten: g.breiten,
            ..Entwurf::default()
        })
    }
}

/// Was die Liste statt eines leeren Betreffs zeigt, soll niemand verschicken.
fn echter_betreff(m: &Mail) -> &str {
    if ["(Ohne Betreff)", "(No subject)"].contains(&m.betreff.as_str()) { "" } else { &m.betreff }
}

/// Merkt sich einen Text als Baustein. Er heißt wie seine erste Zeile. Gibt es den Namen schon, gilt der neue Text.
pub fn baustein_dazu(liste: &mut Vec<(String, String)>, text: &str) -> Option<String> {
    let text = text.trim();
    let zeile = text.lines().next()?.trim();
    let name = if zeile.chars().count() > 40 {
        let kurz: String = zeile.chars().take(39).collect();
        kurz.trim_end().to_string() + "…"
    } else {
        zeile.to_string()
    };
    liste.retain(|(n, _)| *n != name);
    liste.push((name.clone(), text.to_string()));
    liste.sort_by_key(|(n, _)| n.to_lowercase());
    Some(name)
}

/// Zum Sichern: was in einem Adressfeld schon fertig ist. Halbe Adressen nimmt der Server nicht.
pub fn fertige_empfaenger(text: &str) -> Vec<String> {
    zerlegen(text).into_iter().filter(|a| empfaenger(a).is_ok()).collect()
}

pub fn zeit(m: &Mail) -> (Datum, u16) {
    (m.tag, uhr_lesen(&m.uhr).unwrap_or(0))
}

fn gesucht(text: &str) -> String {
    text.trim().to_lowercase()
}

fn suchtext(m: &Mail) -> String {
    let leute: Vec<_> = m.an.iter().chain(&m.cc).map(Wer::text).collect();
    format!("{}\n{}\n{}\n{}", m.von, leute.join(" "), m.betreff, m.vorschau).to_lowercase()
}

pub fn dateiname(d: &std::path::Path) -> String {
    d.file_name().map_or(t!("Datei").into(), |n| n.to_string_lossy().into_owned())
}

impl Entwurf {
    /// Ob sie so hinaus kann.
    pub fn pruefen(&self) -> Result<(), String> {
        let alle = [&self.an, &self.cc, &self.bcc];
        if alle.iter().all(|t| t.trim().is_empty()) {
            empfaenger("")?;
        }
        alle.iter().filter(|t| !t.trim().is_empty()).try_for_each(|t| empfaenger(t).map(|_| ()))?;
        // Sonst setzt Exchange den Absender von selbst wieder ein.
        if matches!(self.art, Some(Antwort::Absender | Antwort::Alle)) && self.an.trim().is_empty() {
            return Err(t!("Trag unter „An“ noch jemanden ein.").into());
        }
        if self.betreff.trim().is_empty() {
            return Err(t!("Gib der Mail noch einen Betreff.").into());
        }
        Ok(())
    }
}

/// Ist im Text von einem Anhang die Rede? Was unter einer Antwort steht, zählt nicht mit.
pub fn nennt_anhang(text: &str) -> bool {
    let eigenes = text.split("\n________________________________").next().unwrap_or("").to_lowercase();
    let worte: Vec<&str> = eigenes.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    // „Anlage“ allein ist oft eine Maschine, darum nur zusammen mit dem Wort davor.
    let anlage = worte.windows(2).any(|w| matches!(w, ["als" | "beiliegende" | "beiliegender" | "beiliegenden", "anlage"]));
    let klar = ["anbei", "anhang", "anhänge", "anhängen", "angehängt", "angehängte", "angehängten", "attached", "attachment"];
    anlage || worte.iter().any(|w| klar.contains(w) || w.starts_with("beigefügt"))
}

/// Setzt jemanden aus dem Adressbuch an die Stelle dessen, was gerade getippt wird.
pub fn einsetzen(feld: &str, adresse: &str) -> String {
    let vorn = feld[..getippt_ab(feld)].trim().trim_end_matches([';', ',']).trim_end();
    if vorn.is_empty() { format!("{adresse}; ") } else { format!("{vorn}; {adresse}; ") }
}

/// Was hinter dem letzten Trenner steht, danach sucht das Adressbuch.
pub fn getippt(feld: &str) -> &str {
    feld[getippt_ab(feld)..].trim()
}

/// Ein Komma trennt nur hinter einer Adresse. In „Weber, Jana“ gehört es zum Namen.
fn getippt_ab(feld: &str) -> usize {
    let mut ab = 0;
    for (i, c) in feld.char_indices() {
        if c == ';' || (c == ',' && feld[ab..i].contains('@')) {
            ab = i + 1;
        }
    }
    ab
}

/// Pfeil hoch oder runter in einer Liste. Am Ende geht es wieder von vorn los.
pub fn pfeil(wahl: usize, runter: bool, anzahl: usize) -> usize {
    let n = anzahl.max(1);
    if runter { (wahl + 1) % n } else { (wahl.min(n) + n - 1) % n }
}

/// So oft geht „Rückgängig“ nacheinander.
const SCHRITTE_ZURUECK: usize = 30;

/// Teilt „Müller, Hans <hans@x.de>; tom@x.de“ in Adressen. Ein Komma im Namen trennt nicht, und mit Namen
/// gilt nur, was in den spitzen Klammern steht.
fn zerlegen(text: &str) -> Vec<String> {
    let (mut aus, mut stueck, mut zitat, mut klammer) = (vec![], String::new(), false, false);
    let mut fertig = |s: &mut String| {
        let t = std::mem::take(s);
        let t = t.trim();
        // Steht davor schon eine andere Adresse, fehlt ein Trenner. Dann bleibt alles stehen und fällt beim Senden auf.
        let andere = |n: &str, a: &str| !n.starts_with(['"', '\'']) && n.split_whitespace().any(|w| w != a && ist_adresse(w));
        let teile = t.strip_suffix('>').and_then(|t| t.rsplit_once('<')).map(|(n, a)| (n.trim(), a.trim()));
        let adresse = teile.filter(|(n, a)| !andere(n, a)).map_or(t, |(_, a)| a);
        if !t.is_empty() {
            aus.push(adresse.to_string());
        }
    };
    for (i, c) in text.char_indices() {
        match c {
            '"' => zitat = !zitat && text[i + 1..].contains('"'),
            '<' => klammer = true,
            '>' => klammer = false,
            _ => {}
        }
        // „Müller,“ ist noch keine Adresse. Folgt vor dem nächsten Trenner eine in Klammern, ist es ihr Name.
        let im_namen = || {
            let danach = text[i + 1..].split([',', ';', '\n']).next().unwrap_or("");
            !stueck.contains('@') && danach.contains('<')
        };
        let trennt = !zitat && !klammer && (matches!(c, ';' | '\n') || (c == ',' && !im_namen()));
        if trennt { fertig(&mut stueck) } else { stueck.push(c) }
    }
    fertig(&mut stueck);
    aus
}

/// Prüft nur grob, ob es nach einer Adresse aussieht. Genau weiß es erst der Mailserver.
fn ist_adresse(a: &str) -> bool {
    a.split_once('@').is_some_and(|(vorn, hinten)| {
        !vorn.is_empty() && hinten.contains('.') && !hinten.contains('@') && !hinten.starts_with('.') && !hinten.ends_with('.')
    }) && !a.contains(|c: char| c.is_whitespace() || "\"<>".contains(c))
}

pub fn empfaenger(text: &str) -> Result<Vec<String>, String> {
    let an = zerlegen(text);
    if an.is_empty() {
        return Err(t!("An wen geht die Mail? Trag eine Adresse ein.").into());
    }
    match an.iter().find(|a| !ist_adresse(a)) {
        Some(a) => Err(tf!("„{a}“ ist keine Mailadresse."; a)),
        None => Ok(an),
    }
}

fn zeitraum(heute: Datum, tag: Datum) -> &'static str {
    let (h, t) = (heute.teile(), tag.teile());
    match heute.0 - tag.0 {
        ..=0 => t!("Heute"),
        1 => t!("Gestern"),
        _ if tag >= heute.montag() => t!("Diese Woche"),
        _ if tag >= heute.montag() + -7 => t!("Letzte Woche"),
        _ if (h.0, h.1) == (t.0, t.1) => t!("Diesen Monat"),
        _ if tag >= heute.monatsanfang().plus_monate(-1) => t!("Letzten Monat"),
        _ => t!("Älter"),
    }
}

/// Heute steht die Uhrzeit da, in dieser Woche der Tag dazu, sonst das Datum.
pub fn wann(heute: Datum, m: &Mail) -> String {
    if m.tag >= heute {
        m.uhr.clone()
    } else if m.tag >= heute.montag() + -7 {
        format!("{} {}", crate::datum::wochentag_kurz(m.tag.wochentag()), m.uhr)
    } else {
        m.tag.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demo;

    fn zeile_von(p: &Postfach, n: usize) -> usize {
        (0..p.zeilen().len()).filter(|&i| matches!(p.zeilen()[i], Zeile::Mail(_))).nth(n).unwrap()
    }

    #[test]
    fn halb_fertige_empfaenger() {
        assert_eq!(fertige_empfaenger("Müller, Hans <h@x.example>; tom; a@b.example"), ["h@x.example", "a@b.example"]);
        assert!(empfaenger("chef@x.example Anna <a@x.example>").is_err());
        assert_eq!(empfaenger("a@x.example <a@x.example>").unwrap(), ["a@x.example"]);
        assert!(fertige_empfaenger("").is_empty() && fertige_empfaenger("tom@").is_empty());
    }

    #[test]
    fn nur_eine_mail_zum_schreiben() {
        let mut p = demo::postfach(50);
        assert!(p.nur_mit(Some("")).mails.is_empty());
        let id = "sieben".to_string();
        p.mails[7].id = id.clone();
        let klein = p.nur_mit(Some(&id));
        assert_eq!((klein.mails.len(), klein.mail_mit(&id).map(|m| &m.betreff)), (1, Some(&p.mails[7].betreff)));
        // Der Absender bleibt derselbe, sonst ginge die Mail aus einem anderen Postfach.
        let adressen = |p: &Postfach| p.konten.iter().map(|k| k.adresse.clone()).collect::<Vec<_>>();
        assert_eq!((adressen(&klein), klein.echt), (adressen(&p), p.echt));
        assert!(p.nur_mit(Some("gibt es nicht")).mails.is_empty() && p.nur_mit(None).mails.is_empty());
    }

    #[test]
    fn nachbarn_der_offenen_mail() {
        let mut p = demo::postfach(200);
        assert!(p.nachbarn().is_empty());
        p.mails.iter_mut().for_each(|m| m.inhalt = Inhalt::Fehlt);
        let id = |p: &Postfach, n: usize| p.mails[p.zeilen[zeile_von(p, n)].mail().unwrap()].id.clone();
        for (hier, soll) in [(0, vec![1, 2]), (5, vec![6, 7, 4]), (p.anzahl() - 1, vec![p.anzahl() - 2])] {
            p.stelle = Some(zeile_von(&p, hier));
            let soll: Vec<_> = soll.into_iter().map(|n| id(&p, n)).collect();
            assert_eq!(p.nachbarn().iter().map(|m| m.id.clone()).collect::<Vec<_>>(), soll, "{hier}");
        }
        p.mails.iter_mut().for_each(|m| m.inhalt = Inhalt::Text(String::new()));
        assert!(p.nachbarn().is_empty(), "was da ist, holt niemand noch einmal");
    }

    #[test]
    fn suche_geht_durch_alle_ordner() {
        let mut p = demo::postfach(200);
        let im_eingang = p.anzahl();
        p.suche("GRÜSSE büro");
        assert_eq!(p.anzahl(), 0);
        p.suche("küche BÜRO");
        assert!(p.anzahl() > 0 && p.anzahl() < 200);
        assert!(p.zeilen().iter().any(|z| matches!(z, Zeile::Mail(i) if p.mail(*i).unwrap().ordner != p.offener())));
        p.suche("  ");
        assert_eq!(p.anzahl(), im_eingang);
    }

    #[test]
    fn suche_eingrenzen() {
        let mut p = demo::postfach(200);
        let alle =
            |p: &Postfach| p.zeilen().iter().filter_map(Zeile::mail).map(|i| p.mail(i).unwrap().clone()).collect::<Vec<_>>();
        p.suche("mit:anhang");
        assert!(p.sucht() && !alle(&p).is_empty() && alle(&p).iter().all(|m| m.anhang || !m.anhaenge.is_empty()));
        let (viele, offener) = (alle(&p).len(), p.offener());
        p.suche("mit:anhang in:ordner");
        assert!(alle(&p).iter().all(|m| m.ordner == offener) && alle(&p).len() < viele);
        let heute = p.heute;
        p.suche(&format!("ab:{heute}"));
        assert!(!alle(&p).is_empty() && alle(&p).iter().all(|m| m.tag >= heute));
        // Halb getippt zeigt es weiter den Ordner.
        p.suche("von:");
        assert!(!p.sucht() && alle(&p).iter().all(|m| m.ordner == offener));
        let wer = alle(&p)[0].von.to_lowercase();
        p.suche(&format!("von:\"{wer}\""));
        assert!(!alle(&p).is_empty() && alle(&p).iter().all(|m| m.von.to_lowercase() == wer));
    }

    #[test]
    fn suche_auf_dem_server() {
        let heute = Datum::neu(2026, 12, 23).unwrap();
        let o = |name: &str, art| Ordner { konto: 0, name: name.into(), art, tiefe: 0, zu: false };
        let konto = Konto { name: "Arbeit".into(), adresse: "ich@firma.example".into(), zu: false };
        let mut p = Postfach::vom_server(
            vec![konto],
            vec![o("Posteingang", Art::Eingang), o("Kunden", Art::Eigen)],
            vec![(9, 0), (9, 0)],
            heute,
        );
        let vorlage = demo::postfach(1).mails[0].clone();
        let m = |id: &str, vor: i32, ordner| Mail {
            id: id.into(),
            betreff: id.into(),
            tag: heute + -vor,
            gelesen: true,
            ordner,
            ..vorlage.clone()
        };
        let ids = |p: &Postfach| -> Vec<String> {
            let f = |z: &Zeile| if let Zeile::Mail(i) = z { Some(p.mails[*i].id.clone()) } else { None };
            p.zeilen().iter().filter_map(f).collect()
        };
        p.einordnen(0, vec![m("neu", 0, 0), m("mittel", 3, 0)], true, false);
        p.suche("Rechnung");
        p.gefunden("anderes", vec![m("falsch", 1, 0)]);
        assert!(ids(&p).is_empty(), "die Antwort auf eine alte Suche zählt nicht");
        p.gefunden("Rechnung ", vec![m("mittel", 3, 0), m("alt", 90, 0), m("kunde", 40, 1)]);
        assert_eq!(ids(&p), ["mittel", "kunde", "alt"], "auch wenn das Wort nur im Text der Mail steht");

        // Im Ordner fehlen vor der alten Mail noch andere. Dort steht sie erst, wenn die Liste so weit ist.
        p.suche("");
        assert_eq!((ids(&p), p.geladen(0)), (vec!["neu".into(), "mittel".into()], 2));
        p.einordnen(0, vec![m("dazwischen", 50, 0), m("alt", 90, 0)], false, true);
        assert_eq!((ids(&p).len(), p.geladen(0)), (4, 4));

        // Zwischen Geladenes verschoben, ist sie gleich zu sehen.
        let kunde = p.mails.iter().position(|m| m.id == "kunde").unwrap();
        assert_eq!(p.verschieben(&[kunde], 0), 1);
        assert_eq!(ids(&p), ["neu", "mittel", "kunde", "dazwischen", "alt"]);
        // Ein neues Wort vergisst die alten Treffer.
        p.suche("neu");
        assert_eq!(ids(&p), ["neu"]);
    }

    #[test]
    fn auswahl_bleibt_beim_suchen_die_gleiche_mail() {
        let mut p = demo::postfach(200);
        let z = zeile_von(&p, 7);
        p.oeffnen(z);
        let betreff = p.offene().unwrap().betreff.clone();
        p.suche("gibt es nicht");
        assert_eq!((p.anzahl(), p.stelle()), (0, None));
        assert_eq!(p.offene().unwrap().betreff, betreff);
        p.suche("");
        assert_eq!(p.stelle(), Some(z));
    }

    #[test]
    fn gruppen_stehen_in_der_richtigen_reihenfolge() {
        let p = demo::postfach(2000);
        let g: Vec<_> =
            p.zeilen().iter().filter_map(|z| if let Zeile::Gruppe(n) = z { Some(n.as_str()) } else { None }).collect();
        assert_eq!(g, ["Heute", "Gestern", "Diese Woche", "Letzte Woche", "Diesen Monat", "Letzten Monat", "Älter"]);
        // Von der Gruppe aus geht es zur ersten Mail, am Rand bleibt es stehen.
        assert_eq!(p.weiter(None, 1), Some(1));
        assert_eq!(p.weiter(Some(1), -5), Some(1));
        assert_eq!(p.weiter(Some(1), 1_000_000), Some(p.zeilen().len() - 1));
    }

    #[test]
    fn unterhaltungen_stehen_zusammen() {
        let mut p = demo::postfach(40);
        p.filtern(Filter::Alle);
        let da: Vec<usize> = p.zeilen().iter().filter_map(Zeile::mail).collect();
        let alle = p.anzahl();
        for i in [da[0], da[2], da[5]] {
            p.mails[i].unterhaltung = "A".into();
            p.mails[i].gelesen = i != da[5];
        }
        p.unterhaltungen_zeigen(true);
        assert_eq!(p.anzahl(), alle - 2, "zugeklappt steht nur die neueste da");
        assert_eq!(p.faden(da[0]), Some(Faden { zahl: 3, auf: false, darunter: false, ungelesen: true }));
        assert_eq!((p.faden(da[1]), p.verdeckt()), (None, 2));
        p.faden_klappen(da[0], true);
        let jetzt: Vec<usize> = p.zeilen().iter().filter_map(Zeile::mail).collect();
        assert_eq!(jetzt[..4], [da[0], da[2], da[5], da[1]]);
        assert!(p.faden(da[5]).unwrap().darunter && p.anzahl() == alle && p.verdeckt() == 0);
        // Beim Zuklappen geht die Auswahl nicht verloren und bleibt nicht im Verborgenen.
        let zeile = p.zeilen().iter().position(|z| z.mail() == Some(da[5])).unwrap();
        p.oeffnen(zeile);
        p.faden_klappen(da[5], false);
        assert_eq!((p.gewaehlt(), p.anzahl()), (Some(da[0]), alle - 2));
        p.stimmt().unwrap();
        // Eine Suche zeigt jede einzeln, eine andere Reihenfolge auch.
        p.sortieren(Sortierung::Absender);
        assert!(p.faden(da[0]).is_none() && p.anzahl() == alle);
    }

    #[test]
    fn gruppen_klappen_zu() {
        let mut p = demo::postfach(200);
        let alle = p.zeilen().len();
        p.gruppe_klappen("Heute");
        assert!(p.zeilen().len() < alle && p.zeilen()[0] == Zeile::Gruppe("Heute".into()));
        assert!(matches!(p.zeilen()[1], Zeile::Gruppe(_)) && p.gruppe_zu("Heute"));
        p.gruppe_klappen("Heute");
        assert_eq!(p.zeilen().len(), alle);
    }

    #[test]
    fn andere_reihenfolge_ohne_luecken() {
        let mail = |id: &str, von: &str, tag: u32| Mail {
            id: id.into(),
            von: von.into(),
            tag: Datum::neu(2026, 12, tag).unwrap(),
            uhr: "9:00".into(),
            ordner: 0,
            ..demo::postfach(20).mails[0].clone()
        };
        let heute = Datum::neu(2026, 12, 24).unwrap();
        let konten = vec![Konto { name: String::new(), adresse: "a@b.c".into(), zu: false }];
        let ordner = demo::postfach(20).ordner[..2].to_vec();
        let mut p = Postfach::vom_server(konten, ordner, vec![(5, 0), (0, 0)], heute);
        p.ordner_oeffnen(0);
        let da =
            |p: &Postfach| p.zeilen().iter().filter_map(Zeile::mail).map(|i| p.mails[i].id.clone()).collect::<Vec<_>>().join(" ");
        // Die zwei neuesten sind da, dann will jemand nach Absender sortieren.
        let folge = |a: &str, b: &str| Sortierung::Absender.vergleichen(&mail("a", a, 1), &mail("b", b, 2)).is_lt();
        assert!(folge("Özdemir", "Peter") && folge("Änderung", "bernd") && folge("Weiß", "Weisz") && folge("Muller", "Müller"));
        p.einordnen(0, vec![mail("z", "Zoe", 24), mail("b", "bernd", 23)], true, false);
        p.sortieren(Sortierung::Absender);
        assert_eq!(da(&p), "", "noch weiß niemand, was davor kommt");
        assert!(p.sortiert_da(
            (Sortierung::Absender, Filter::Alle),
            0,
            vec![mail("a", "Anna", 1), mail("b", "bernd", 23)],
            false
        ));
        assert_eq!((da(&p), p.sicht_geladen()), ("a b".into(), 2), "vor Zoe kann noch jemand fehlen");
        assert!(!p.sortiert_da((Sortierung::Absender, Filter::Alle), 0, vec![mail("b", "bernd", 23)], false), "nichts Neues");
        assert!(!p.sortiert_da((Sortierung::Betreff, Filter::Alle), 0, vec![mail("x", "X", 2)], true), "fragt niemand mehr");
        assert!(p.sortiert_da(
            (Sortierung::Absender, Filter::Alle),
            0,
            vec![mail("c", "Clara", 2), mail("c2", "Clara", 3)],
            true
        ));
        assert_eq!(da(&p), "a b c2 c z");
        assert!(p.zeilen().contains(&Zeile::Gruppe("Clara".into())));
        // Zurück beim Datum fehlt wieder, was dort eine Lücke hätte.
        p.sortieren(Sortierung::Neueste);
        assert_eq!((da(&p), p.geladen(0)), ("z b".into(), 2));
        // Ungelesene sucht der Server im ganzen Ordner.
        p.filtern(Filter::Ungelesen);
        let neu = (Sortierung::Neueste, Filter::Ungelesen);
        let alt = Mail { gelesen: false, ..mail("alt", "Uwe", 1) };
        assert!(p.sortiert_da(neu, 0, vec![alt], true));
        assert!(da(&p).ends_with("alt"), "{}", da(&p));
        p.filtern(Filter::Alle);
        assert_eq!(da(&p), "z b");
        p.stimmt().unwrap();
    }

    #[test]
    fn anhang_vergessen() {
        for t in ["Anbei die Liste.", "im ANHANG findest du", "die beigefügte Datei", "Als Anlage der Plan", "see attached"] {
            assert!(nennt_anhang(t), "{t}");
        }
        let zitat = "Danke!\n\n\n________________________________\nVon: Jana\n\nAnbei die Liste.";
        for t in ["", "Die Anlage in Halle 3 steht.", "Das ist anhänglich.", zitat] {
            assert!(!nennt_anhang(t), "{t}");
        }
    }

    #[test]
    fn wann_gelesen() {
        let mut p = demo::postfach(200);
        let mail = |p: &Postfach, z: usize| p.zeilen[z].mail().unwrap();
        let zeilen: Vec<usize> = (0..p.zeilen.len()).filter(|&z| p.zeilen[z].mail().is_some()).collect();
        let [a, b] = [zeilen[0], zeilen[1]];
        for z in [a, b] {
            let i = mail(&p, z);
            p.mails[i].gelesen = false;
        }
        let (ia, ib) = (mail(&p, a), mail(&p, b));
        p.lesen = Lesen::Weiter;
        p.oeffnen(a);
        assert!(!p.mails[ia].gelesen);
        // Noch einmal dieselbe ändert nichts, die nächste schon.
        p.oeffnen(a);
        assert!(!p.mails[ia].gelesen);
        p.oeffnen(b);
        assert!(p.mails[ia].gelesen && !p.mails[ib].gelesen);
        // Wer sie selbst auf ungelesen setzt, will das behalten.
        p.gelesen_merken(false);
        p.oeffnen(a);
        assert!(!p.mails[ib].gelesen);
        p.lesen = Lesen::Selbst;
        p.oeffnen(b);
        p.ordner_oeffnen(0);
        assert!(!p.mails[ib].gelesen);
    }

    #[test]
    fn nach_dem_loeschen_nichts_oeffnen() {
        let mut p = demo::postfach(200);
        p.weiter = false;
        let z = p.zeilen.iter().position(|z| z.mail().is_some()).unwrap();
        p.oeffnen(z);
        p.ablegen(&p.ausgewaehlt(), Art::Geloescht);
        assert!(p.offene().is_none());
    }

    #[test]
    fn gelesen_und_filter() {
        let mut p = demo::postfach(200);
        let vorher = p.ungelesen(0);
        p.filtern(Filter::Ungelesen);
        assert_eq!(p.anzahl(), vorher);
        p.oeffnen(1);
        // Die gerade gelesene bleibt stehen, bis man weitergeht.
        assert_eq!((p.ungelesen(0), p.anzahl()), (vorher - 1, vorher));
        p.oeffnen(2);
        assert_eq!(p.anzahl(), vorher - 1);
        p.gelesen_merken(false);
        assert_eq!(p.ungelesen(0), vorher - 1);
    }

    #[test]
    fn loeschen_oeffnet_die_naechste_und_laesst_sich_zurueckholen() {
        let mut p = demo::postfach(200);
        p.oeffnen(1);
        let (weg, naechste) = (p.gewaehlt().unwrap(), if let Zeile::Mail(i) = p.zeilen()[2] { i } else { panic!() });
        assert_eq!(p.ablegen(&[weg], Art::Geloescht), 1);
        assert_eq!(p.gewaehlt(), Some(naechste));
        assert_eq!(p.ordner(p.mail(weg).unwrap().ordner).unwrap().art, Art::Geloescht);
        // Noch einmal löschen ändert nichts.
        assert!(p.ablegen(&[weg], Art::Geloescht) == 0);
        assert!(p.zurueckholen() && !p.zurueckholen());
        assert_eq!(p.mail(weg).unwrap().ordner, 0);
    }

    #[test]
    fn rueckgaengig_geht_mehrmals() {
        let mut p = demo::postfach(200);
        p.oeffnen(1);
        let a = p.gewaehlt().unwrap();
        p.ablegen(&[a], Art::Geloescht);
        let b = p.gewaehlt().unwrap();
        p.ablegen(&[b], Art::Archiv);
        assert!(p.zurueckholen());
        assert_eq!((p.mail(b).unwrap().ordner, p.mail(a).unwrap().ordner == 0), (0, false));
        assert!(p.zurueckholen() && !p.zurueckholen());
        assert_eq!(p.mail(a).unwrap().ordner, 0);
    }

    #[test]
    fn empfaenger_mit_namen() {
        for (t, soll) in [
            ("Müller, Hans <hans@x.de>; tom@x.de", vec!["hans@x.de", "tom@x.de"]),
            ("a@x.de, b@x.de\nc@x.de", vec!["a@x.de", "b@x.de", "c@x.de"]),
            ("a@x.de, Tom <tom@x.de>", vec!["a@x.de", "tom@x.de"]),
            ("\"Büro; Nord\" <nord@x.de>, <sued@x.de>", vec!["nord@x.de", "sued@x.de"]),
        ] {
            assert_eq!(empfaenger(t).unwrap(), soll, "{t}");
        }
        for t in ["Hans, tom@x.de", "Hans <hans>", "Tom <tom@x.de", "", "\"a@x.de"] {
            assert!(empfaenger(t).is_err(), "{t}");
        }
    }

    #[test]
    fn zurueckholen_ueberholt_das_loeschen() {
        let mut p = demo::postfach(200);
        p.echt = true;
        p.oeffnen(1);
        p.bis(zeile_von(&p, 2), false);
        let weg = p.ausgewaehlt();
        p.schritte();
        assert_eq!(p.ablegen(&weg, Art::Geloescht), 3);
        let loeschen: Vec<_> = p.schritte().into_iter().filter(|s| matches!(s.tat, Tat::Nach(_))).collect();
        assert!(p.zurueckholen());
        let zurueck = p.schritte();
        assert_eq!((loeschen.len(), zurueck.len()), (3, 3));
        // Die Antwort auf das Löschen kommt erst jetzt. Die Mails bleiben trotzdem da.
        for s in loeschen.iter().chain(&zurueck) {
            p.bestaetigt(s, Ok(None));
            assert!(weg.iter().all(|&i| p.mail(i).unwrap().ordner == 0));
        }
    }

    #[test]
    fn mehrere_auf_einmal() {
        let mut p = demo::postfach(200);
        let nr = |p: &Postfach, n: usize| p.zeilen()[zeile_von(p, n)].mail().unwrap();
        let m: Vec<usize> = (0..8).map(|n| nr(&p, n)).collect();
        p.oeffnen(zeile_von(&p, 1));
        // Strg nimmt dazu und wieder weg. Keine ist dann offen, eine einzelne geht wieder auf.
        p.dazu(zeile_von(&p, 3));
        assert_eq!((p.ausgewaehlt(), p.mehrere(), p.gewaehlt()), (vec![m[1], m[3]], Some(2), None));
        p.dazu(zeile_von(&p, 1));
        assert_eq!((p.gewaehlt(), p.mehrere()), (Some(m[3]), None));
        // Umschalt geht immer vom selben Anfang aus, nach unten und nach oben.
        p.oeffnen(zeile_von(&p, 3));
        p.bis(zeile_von(&p, 5), false);
        assert_eq!(p.ausgewaehlt(), m[3..=5]);
        p.bis(zeile_von(&p, 2), false);
        assert_eq!(p.ausgewaehlt(), m[2..=3]);
        assert_eq!(p.stelle(), Some(zeile_von(&p, 2)), "von hier geht es mit den Pfeilen weiter");
        // Mit Strg dazu bleibt das Alte.
        p.dazu(zeile_von(&p, 5));
        p.bis(zeile_von(&p, 6), true);
        assert_eq!(p.ausgewaehlt(), [m[2], m[3], m[5], m[6]]);
        // Auswählen allein macht keine Mail gelesen, der Knopf dann alle.
        p.gelesen_merken(false);
        assert!(p.ausgewaehlt().iter().all(|&i| !p.mail(i).unwrap().gelesen));
        // Alle weg, die nächste geht auf, und zurück kommen auch alle.
        assert_eq!(p.ablegen(&p.ausgewaehlt(), Art::Geloescht), 4);
        assert_eq!((p.gewaehlt(), p.mehrere()), (Some(m[4]), None));
        assert!(p.zurueckholen() && !p.zurueckholen());
        assert_eq!((0..8).map(|n| nr(&p, n)).collect::<Vec<_>>(), m);
        // Eine fremde Mail zu verschieben lässt die Auswahl in Ruhe.
        p.oeffnen(zeile_von(&p, 0));
        p.dazu(zeile_von(&p, 1));
        assert_eq!(p.ablegen(&[m[7]], Art::Archiv), 1);
        assert_eq!(p.ausgewaehlt(), m[..2]);
        // Was man nicht mehr sieht, ist nicht mehr ausgewählt.
        p.alle_auswaehlen();
        assert_eq!(p.mehrere(), Some(p.anzahl()));
        p.filtern(Filter::Ungelesen);
        assert!(p.ausgewaehlt().is_empty());
        p.filtern(Filter::Alle);
        p.alle_auswaehlen();
        p.ordner_oeffnen(1);
        assert!(p.ausgewaehlt().is_empty());
    }

    #[test]
    fn bausteine() {
        let mut l = vec![];
        assert_eq!(baustein_dazu(&mut l, "  \n "), None);
        baustein_dazu(&mut l, "Termin bestätigt\n\nBis dann.");
        baustein_dazu(&mut l, "Danke, ist angekommen.\n");
        assert_eq!(baustein_dazu(&mut l, "Termin bestätigt\nneu").unwrap(), "Termin bestätigt");
        assert_eq!(
            l,
            [("Danke, ist angekommen.", "Danke, ist angekommen."), ("Termin bestätigt", "Termin bestätigt\nneu")]
                .map(|(a, b)| (a.into(), b.into()))
        );
        assert_eq!(baustein_dazu(&mut l, &"ä".repeat(60)).unwrap().chars().count(), 40);
    }

    #[test]
    fn junk_und_zurueck() {
        let mut p = Postfach { echt: true, ..demo::postfach(50) };
        let (ein, junk) = (p.finden(0, Art::Eingang).unwrap(), p.finden(0, Art::Junk).unwrap());
        let i = p.mails.iter().position(|m| m.ordner == ein).unwrap();
        assert_eq!(p.als_junk(&[i], true), 1);
        assert_eq!(p.mails[i].ordner, junk);
        assert!(p.zurueckholen());
        let taten: Vec<_> = p.schritte().into_iter().map(|s| s.tat).collect();
        assert_eq!(taten, [Tat::Junk(true, junk), Tat::Junk(false, ein)], "der Absender ist auch wieder frei");
        assert_eq!(p.mails[i].ordner, ein);
    }

    #[test]
    fn letzte_mail_im_ordner_loeschen() {
        let mut p = demo::postfach(1);
        p.oeffnen(1);
        p.ablegen(&[0], Art::Archiv);
        assert!(p.offene().is_none() && p.zeilen().is_empty());
    }

    #[test]
    fn baum_klappt_auf_und_zu() {
        let mut p = demo::postfach(10);
        let alle = p.baum().len();
        assert_eq!(alle, 1 + p.favoriten.len() + p.konten.len() + p.alle_ordner().len());
        let eltern = (0..p.alle_ordner().len()).find(|&i| p.hat_unterordner(i)).unwrap();
        p.klappen(Ast::Ordner(eltern), true);
        assert!(p.baum().len() < alle && p.baum().contains(&Ast::Ordner(eltern)));
        p.klappen(Ast::Konto(0), true);
        assert!(!p.baum().contains(&Ast::Ordner(0)));
        assert_eq!(p.ist_zu(Ast::Konto(0)), Some(true));
    }

    #[test]
    fn antworten_und_weiterleiten() {
        let mut p = demo::postfach(200);
        p.oeffnen(1);
        let ich = p.konten[0].adresse.clone();
        let m = p.offene().unwrap().clone();
        let a = p.antwort(Antwort::Absender).unwrap();
        assert_eq!((a.an.as_str(), a.betreff.clone()), (m.adresse.as_str(), format!("AW: {}", m.betreff)));
        assert!(a.text.contains(&m.vorschau));
        let alle = p.antwort(Antwort::Alle).unwrap();
        assert!(alle.an.contains(&m.adresse) && !alle.an.contains(&ich) && alle.cc.is_empty());
        let w = p.antwort(Antwort::Weiter).unwrap();
        assert!(w.an.is_empty() && w.betreff.starts_with("WG: "));

        let auf = p.gewaehlt().unwrap();
        p.senden(a, "13:00".into()).unwrap();
        assert!(p.mail(auf).unwrap().beantwortet);
        p.ordner_oeffnen(p.finden(0, Art::Gesendet).unwrap());
        p.oeffnen(1);
        // Kein zweites „AW:", und die Antwort geht an den Empfänger, nicht an mich.
        let b = p.antwort(Antwort::Absender).unwrap();
        assert_eq!((b.betreff.matches("AW:").count(), b.an), (1, m.adresse));
    }

    #[test]
    fn html_wird_beim_antworten_zu_text() {
        let mut p = demo::postfach(200);
        let html = (0..p.zeilen().len())
            .find(|&z| matches!(p.zeilen()[z], Zeile::Mail(i) if matches!(p.mail(i).unwrap().inhalt, Inhalt::Html(_))))
            .unwrap();
        p.oeffnen(html);
        let text = p.antwort(Antwort::Absender).unwrap().text;
        assert!(text.contains("Hallo Pascal") && !text.contains("SKRIPT") && !text.contains("<td"));
    }

    #[test]
    fn entwurf_sichern_und_weiterschreiben() {
        let mut p = demo::postfach(20);
        let e = Entwurf { an: "jana@".into(), text: "Halb fertig".into(), ..Entwurf::default() };
        p.entwurf_sichern(e.clone(), "13:00".into()).unwrap();
        p.ordner_oeffnen(p.finden(0, Art::Entwuerfe).unwrap());
        let vorher = p.anzahl();
        p.oeffnen(1);
        assert_eq!(p.entwurf_aufnehmen(), Some(e));
        assert_eq!(p.anzahl(), vorher - 1);
        assert_eq!(p.entwurf_aufnehmen(), None);
    }

    #[test]
    fn adressen() {
        assert_eq!(empfaenger("a@b.de; c@d.org,").unwrap(), ["a@b.de", "c@d.org"]);
        for falsch in ["", " ; ", "jana", "a@b", "@b.de", "a b@c.de", "a@b.de; x", "a@.de", "a@b@c.de"] {
            assert!(empfaenger(falsch).is_err(), "{falsch}");
        }
    }

    #[test]
    fn falsche_stellen_tun_nichts() {
        let mut p = Postfach::neu(vec![], vec![], vec![], demo::HEUTE);
        p.oeffnen(3);
        p.gelesen_merken(false);
        p.kennzeichnen(&[0], Fahne::Erledigt);
        p.ordner_oeffnen(9);
        assert!(p.verschieben(&[0], 0) == 0 && p.ablegen(&[5], Art::Archiv) == 0 && !p.zurueckholen());
        assert!(p.offene().is_none() && p.weiter(None, 1).is_none() && p.antwort(Antwort::Alle).is_none());
        assert!(p.entwurf_sichern(p.leerer_entwurf(), String::new()).is_err());
    }

    #[test]
    fn weiter_hinten_aufraeumen() {
        let vorlage = demo::postfach(1).mails[0].clone();
        let mut p = Postfach::vom_server(
            vec![Konto { name: "Pascal".into(), adresse: "pascal@firma.example".into(), zu: false }],
            vec![Ordner { konto: 0, name: "Eingang".into(), art: Art::Eingang, tiefe: 0, zu: false }],
            vec![(9, 0)],
            demo::HEUTE,
        );
        let m = |id: &str, vor: i32| Mail { id: id.into(), tag: demo::HEUTE + -vor, ordner: 0, ..vorlage.clone() };
        let ids = |p: &Postfach| p.mails.iter().filter(|m| m.ordner == 0).map(|m| m.id.clone()).collect::<String>();
        p.einordnen(0, vec![m("a", 1), m("b", 2), m("c", 3), m("d", 4), m("e", 5), m("f", 6)], true, true);
        // Was der Server zwischen zwei Mails nicht mehr hat, geht. Davor und dahinter bleibt alles.
        p.einordnen(0, vec![m("b", 2), m("d", 4)], false, false);
        assert_eq!(ids(&p), "abdef");
        p.einordnen(0, vec![], false, true);
        assert_eq!(ids(&p), "abdef");
        p.einordnen(0, vec![m("d", 4), m("e", 5)], false, true);
        assert_eq!(ids(&p), "abde");
    }

    #[test]
    fn mails_vom_server() {
        let o = |name: &str, art| Ordner { konto: 0, name: name.into(), art, tiefe: 0, zu: false };
        let m = |id: &str, tag: i32, uhr: &str| Mail {
            id: id.into(),
            betreff: id.into(),
            tag: demo::HEUTE + -tag,
            uhr: uhr.into(),
            gelesen: false,
            inhalt: Inhalt::Fehlt,
            ordner: 1,
            ..demo::postfach(1).mails[0].clone()
        };
        let konto = Konto { name: "ich".into(), adresse: "ich@firma.example".into(), zu: false };
        let ordner = vec![o("Alt", Art::Eigen), o("Eingang", Art::Eingang)];
        let mut p = Postfach::vom_server(vec![konto], ordner, vec![(0, 0), (500, 7)], demo::HEUTE);
        assert_eq!((p.offener(), p.ungelesen(1), p.gesamt(1)), (1, 7, Some(500)));
        let da = |p: &Postfach| -> Vec<String> {
            p.zeilen().iter().filter_map(|z| if let Zeile::Mail(i) = z { Some(p.mails[*i].id.clone()) } else { None }).collect()
        };
        p.einordnen(1, vec![m("c", 0, "9:05"), m("b", 1, "18:00")], true, false);
        p.einordnen(1, vec![m("a", 2, "10:00")], false, true);
        assert_eq!(da(&p), ["c", "b", "a"]);
        p.oeffnen(3);
        let s = p.schritte();
        assert_eq!(s, [Schritt { id: "b".into(), tat: Tat::Gelesen(true), davor: Tat::Gelesen(false) }]);
        assert_eq!((p.ungelesen(1), p.schritte().len()), (6, 0));
        // Der Server will nicht: Es steht wieder da wie vorher.
        p.bestaetigt(&s[0], Err(()));
        assert!(!p.offene().unwrap().gelesen && p.ungelesen(1) == 7);
        // Eine neue kam dazu, die offene ist weg, „a" liegt hinter dem Stück und bleibt.
        p.einordnen(1, vec![m("d", 0, "10:00"), Mail { gelesen: true, ..m("c", 0, "9:05") }, m("x", 1, "17:00")], true, false);
        assert_eq!(da(&p), ["d", "c", "x", "a"]);
        assert_eq!(p.geladen(1), 4);
        assert!(p.offene().is_none() && p.mails[0].gelesen);
        p.fuellen("a", |m| m.inhalt = Inhalt::Text("da".into()));
        p.einordnen(1, vec![m("a", 2, "10:00")], true, true);
        assert_eq!(da(&p), ["a"]);
        assert_eq!(p.mails[2].inhalt, Inhalt::Text("da".into()), "der Text bleibt");
        // Zu viel im Speicher: Die offene und die gerade geholte bleiben, die anderen kommen beim Öffnen neu.
        p.im_speicher = 5;
        for id in ["b", "c", "x", "a"] {
            p.gewaehlt = Some(p.suche_kennung("b").unwrap());
            p.fuellen(id, |m| m.inhalt = Inhalt::Text("vier".into()));
        }
        let voll = |id: &str| p.mails.iter().any(|m| m.id == id && m.inhalt != Inhalt::Fehlt);
        assert_eq!(["b", "c", "x", "a"].map(voll), [true, false, false, true]);
        p.gewaehlt = None;
        // Am Handy weitergeschrieben: Der alte Text darf nicht stehen bleiben.
        p.einordnen(1, vec![Mail { vorschau: "neu".into(), ..m("a", 1, "11:00") }], true, true);
        assert_eq!((&p.mails[2].inhalt, p.mails[2].uhr.as_str()), (&Inhalt::Fehlt, "11:00"));
        p.einordnen(1, vec![], true, true);
        assert!(da(&p).is_empty());
    }

    #[test]
    fn antwort_geht_an_die_richtigen() {
        let konto = |a: &str| Konto { name: a.into(), adresse: a.into(), zu: false };
        let o = |konto, art| Ordner { konto, name: String::new(), art, tiefe: 0, zu: false };
        let ordner = vec![o(0, Art::Eingang), o(0, Art::Gesendet), o(1, Art::Eingang), o(1, Art::Gesendet)];
        let wer = |a: &[&str]| a.iter().map(|a| Wer::from(a.to_string())).collect::<Vec<_>>();
        let an = |ordner_nr: usize, von: &str, empfaenger: &[&str], wunsch: &[&str], art| {
            let konten = vec![konto("ich@firma.example"), konto("support@firma.example")];
            let mut p = Postfach::vom_server(konten, ordner.clone(), vec![(1, 0); 4], demo::HEUTE);
            let m = demo::postfach(1).mails[0].clone();
            let (an, antwort_an) = (wer(empfaenger), wer(wunsch));
            p.einordnen(
                ordner_nr,
                vec![Mail { id: "m".into(), ordner: ordner_nr, adresse: von.into(), an, cc: vec![], antwort_an, ..m }],
                true,
                true,
            );
            p.ordner_oeffnen(ordner_nr);
            p.oeffnen(1);
            let e = p.antwort(art).unwrap();
            (e.konto, e.an)
        };
        let (a, alle) = (Antwort::Absender, Antwort::Alle);
        let gut = |k: usize, t: &str| (k, t.to_string());
        assert_eq!(an(0, "k@x.test", &["ich@firma.example"], &[], a), gut(0, "k@x.test"));
        // Ein Formular schreibt im Namen der Webseite, antworten will man dem Kunden.
        assert_eq!(an(0, "web@x.test", &["ich@firma.example"], &["kunde@y.test"], a), gut(0, "kunde@y.test"));
        assert_eq!(an(0, "k@x.test", &["ich@firma.example"], &["/o=Firma/cn=k"], a), gut(0, "k@x.test"));
        assert_eq!(an(0, "k@x.test", &["Ich@Firma.example", "b@x.test"], &[], alle), gut(0, "k@x.test; b@x.test"));
        // Selbst geschrieben, auch wenn der Server die Adresse anders schreibt: weiter an den Kunden.
        assert_eq!(an(1, "Ich@Firma.example", &["k@x.test"], &[], a), gut(0, "k@x.test"));
        // Aus dem geteilten geht es von dort hinaus, nie vom eigenen.
        assert_eq!(an(2, "k@x.test", &["support@firma.example"], &[], a), gut(1, "k@x.test"));
        assert_eq!(an(3, "ich@firma.example", &["k@x.test"], &[], a), gut(1, "k@x.test"));
        // Eine Kollegin schrieb ans geteilte Postfach: Sie bekommt die Antwort, auch wenn man es selbst war.
        assert_eq!(an(2, "ich@firma.example", &["support@firma.example"], &[], a), gut(1, "ich@firma.example"));
    }

    /// Dieselbe Mail ging an einen selbst und an ein geteiltes Postfach. Löschen trifft nur die eine.
    #[test]
    fn loeschen_bleibt_im_postfach() {
        let konto = |n: &str| Konto { name: n.into(), adresse: format!("{n}@firma.example"), zu: false };
        let o = |konto, art| Ordner { konto, name: String::new(), art, tiefe: 0, zu: false };
        let ordner = vec![o(0, Art::Eingang), o(0, Art::Geloescht), o(1, Art::Eingang), o(1, Art::Geloescht), o(2, Art::Eingang)];
        let m = |id: &str, ordner| Mail { id: id.into(), ordner, ..demo::postfach(1).mails[0].clone() };
        for (weg, ziel) in [("ich", 1), ("support", 3)] {
            let mut p = Postfach::vom_server(
                vec![konto("ich"), konto("support"), konto("nur-eingang")],
                ordner.clone(),
                vec![(1, 0); 5],
                demo::HEUTE,
            );
            for (id, o) in [("ich", 0), ("support", 2), ("dritte", 4)] {
                p.einordnen(o, vec![m(id, o)], true, true);
            }
            let i = p.suche_kennung(weg).unwrap();
            assert_eq!(p.geteilte_mails(&[i]), Some("support").filter(|_| weg == "support"));
            assert_eq!(p.ablegen(&[i], Art::Geloescht), 1);
            // Genau ein Auftrag, für genau diese Mail, in den Papierkorb ihres eigenen Postfachs.
            assert_eq!(p.schritte().iter().map(|s| (s.id.as_str(), s.tat)).collect::<Vec<_>>(), [(weg, Tat::Nach(ziel))]);
            for (id, o) in [("ich", 0), ("support", 2), ("dritte", 4)].into_iter().filter(|(id, _)| *id != weg) {
                assert_eq!(p.mails[p.suche_kennung(id).unwrap()].ordner, o, "{id} bleibt");
            }
            assert!(p.geht_zurueck());
            // Hinüber ins andere Postfach: Der Server nennt den neuen Namen nicht, die Mail kommt dort neu.
            let d = p.suche_kennung("dritte").unwrap();
            assert!(p.verschieben(&[d], 0) == 1 && !p.geht_zurueck());
            let s = p.schritte();
            assert_eq!(p.bestaetigt(&s[0], Ok(None)), Some(0));
            assert_eq!(p.mails[d].ordner, usize::MAX);
            p.einordnen(0, vec![m("dritte-neu", 0)], true, false);
            p.einordnen(4, vec![m("dritte", 4)], true, true);
            // Ohne eigenen Papierkorb passiert nichts, sie rutscht nicht in einen fremden.
            let d = p.suche_kennung("dritte").unwrap();
            assert!(p.ablegen(&[d], Art::Geloescht) == 0 && p.schritte().is_empty());
        }
    }

    #[test]
    fn verschieben_auf_dem_server() {
        let o = |name: &str, art| Ordner { konto: 0, name: name.into(), art, tiefe: 0, zu: false };
        let m = |id: &str| Mail { id: id.into(), gelesen: false, ordner: 0, ..demo::postfach(1).mails[0].clone() };
        let konto = Konto { name: "ich".into(), adresse: "ich@firma.example".into(), zu: false };
        let ordner = vec![o("Eingang", Art::Eingang), o("Gelöscht", Art::Geloescht)];
        let mut p = Postfach::vom_server(vec![konto], ordner, vec![(2, 2), (0, 0)], demo::HEUTE);
        p.einordnen(0, vec![m("a"), m("b")], true, true);
        p.oeffnen(1);
        let weg = p.gewaehlt().unwrap();
        assert_eq!(p.ablegen(&[weg], Art::Geloescht), 1);
        let s = p.schritte();
        // Gelesen, verschoben, und die nächste geht auf.
        assert_eq!(s.iter().map(|s| s.tat).collect::<Vec<_>>(), [Tat::Gelesen(true), Tat::Nach(1), Tat::Gelesen(true)]);
        assert_eq!((p.gesamt(0), p.gesamt(1), p.ungelesen(0)), (Some(1), Some(1), 0));
        // Eine alte Liste kommt dazwischen, dann erst die Bestätigung mit der neuen Kennung.
        p.einordnen(0, vec![m("a"), m("b")], true, true);
        p.bestaetigt(&s[1], Ok(Some("a2".into())));
        assert_eq!((p.mails[weg].id.as_str(), p.mails[weg].ordner), ("a2", 1));
        assert!(p.zurueckholen());
        assert_eq!(p.schritte(), [Schritt { id: "a2".into(), tat: Tat::Nach(0), davor: Tat::Nach(1) }]);
        assert!(p.vernichten(&[weg]) == 0, "nur was schon gelöscht ist");
        p.ablegen(&[weg], Art::Geloescht);
        assert_eq!(p.vernichten(&[weg]), 1);
        assert_eq!(p.schritte().last().map(|s| s.tat), Some(Tat::Weg));
        // Antworten: Die alte Mail hängt der Server an.
        let a = p.antwort(Antwort::Alle).unwrap();
        assert_eq!((a.text.as_str(), a.art, a.auf), ("", Some(Antwort::Alle), p.gewaehlt()));
        // Eine Fahne lässt sich setzen, zeigen und abhaken.
        let da = p.gewaehlt().unwrap();
        p.kennzeichnen(&[da], Fahne::Offen(Some(demo::HEUTE)));
        p.filtern(Filter::Fahne);
        assert_eq!(p.anzahl(), 1);
        p.schliessen();
        p.kennzeichnen(&[da], Fahne::Erledigt);
        assert_eq!(p.anzahl(), 0);
    }

    #[test]
    fn vorschlaege_beim_tippen() {
        assert_eq!((getippt("a@b.de; jan"), getippt("jan"), getippt("a@b.de; ")), ("jan", "jan", ""));
        assert_eq!(einsetzen("ja", "jana@b.de"), "jana@b.de; ");
        assert_eq!((getippt("Weber, Ja"), getippt("a@b.de, Weber, Ja")), ("Weber, Ja", "Weber, Ja"));
        assert_eq!(einsetzen("Weber, Ja", "jana@b.de"), "jana@b.de; ");
        assert_eq!(einsetzen("a@b.de, Weber, Ja", "jana@b.de"), "a@b.de; jana@b.de; ");
        assert_eq!(einsetzen("a@b.de;x@y.de, ja", "jana@b.de"), "a@b.de;x@y.de; jana@b.de; ");
        let e = |an: &str, cc: &str, b: &str| Entwurf { an: an.into(), cc: cc.into(), betreff: b.into(), ..Entwurf::default() };
        assert!(e("", "a@b.de", "x").pruefen().is_ok() && e("a@b.de", "", " ").pruefen().is_err());
        assert!(e("a@b.de", "jana", "x").pruefen().is_err() && e("", "", "x").pruefen().is_err());
    }

    #[test]
    fn pfeile_in_der_liste() {
        assert_eq!((pfeil(0, true, 3), pfeil(2, true, 3), pfeil(0, false, 3), pfeil(2, false, 3)), (1, 0, 2, 1));
        // Die Liste kann inzwischen kürzer oder leer sein.
        assert_eq!((pfeil(5, false, 3), pfeil(0, true, 0), pfeil(4, false, 0)), (2, 0, 0));
    }

    #[test]
    fn ganzer_ordner_gelesen() {
        let mut p = demo::postfach(20);
        let i = p.finden(0, Art::Eingang).unwrap();
        assert!(p.ungelesen(i) > 0);
        p.alle_gelesen(i);
        assert_eq!(p.ungelesen(i), 0);
    }

    #[test]
    fn entwurf_behaelt_alles() {
        let mut p = demo::postfach(20);
        let e = Entwurf {
            an: "a@firma.example".into(),
            cc: "b@firma.example".into(),
            bcc: "c@firma.example".into(),
            betreff: "Plan".into(),
            text: "Hallo".into(),
            wichtig: true,
            ..p.leerer_entwurf()
        };
        p.entwurf_sichern(e.clone(), "9:00".into()).unwrap();
        let i = p.finden(0, Art::Entwuerfe).unwrap();
        p.ordner_oeffnen(i);
        p.oeffnen(1);
        assert_eq!(p.entwurf_aufnehmen(), Some(e));
    }

    #[test]
    fn antwort_geht_an_jemand_anderen() {
        let e = |leitet: &str, selbst| Einladung {
            termin: "t".into(),
            wann: String::new(),
            ort: String::new(),
            meine: Zusage::Offen,
            abgesagt: false,
            selbst,
            leitet: Some(leitet.to_string().into()),
        };
        let an = |e: Einladung| e.antwort_an("jana@firma.example").map(|w| w.adresse.clone());
        assert_eq!(an(e("x@boese.test", false)).as_deref(), Some("x@boese.test"));
        for gut in [e("Jana@Firma.example", false), e("x@boese.test", true), e("/o=Firma/cn=jana", false), e("", false)] {
            assert_eq!(an(gut), None);
        }
    }
}
