//! IMAP und SMTP, für Postfächer bei Anbietern wie iCloud, GMX oder WEB.DE und auf eigenen Servern.
//! IMAP kennt nur Mails. Termine, Räume und Kontakte gibt es darüber nicht.

mod brief;
mod leitung;
mod post;
mod schreiben;
mod sprache;

pub use leitung::{Schutz, Ziel};

use crate::{
    Ausgang, Brief, Eintrag, Ende, Erg, Fehler, Kopf, Meldung, Ordner, Person, Raum, Server, Spanne, Stueck, Treffer, Wache,
    Zweite,
    ausweis::{self, Bei},
    baum,
    ews::{Horcht, wachen},
    jmap::{BIS, ERLEDIGT, als_wort, aus_wort},
    netz::Geheim,
    tresor::Zugang,
    verzeichnis::Ich,
    zeit::{Zeit, Zone, heute, jetzt, lokal},
};
use deskpulse_kern::{
    datum::Datum,
    mail::{Antwort, Art, Fahne, Filter, Reihe, Sortierung, Tat, Wer},
    suche,
};
use deskpulse_kern::{t, tf};
use sprache::{Arg, Lauschen, Sprache, Wert, bereiche, einzeln, lesbar, verpackt};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    sync::Mutex,
    time::{Duration, Instant},
};

const MONATE: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
/// Danach fragt die App erst, ob die Leitung noch steht. Viele Anbieter schließen sie nach ein paar Minuten.
const STILL: Duration = Duration::from_secs(20);
/// So lange wartet IDLE am Stück. Länger lassen manche Router die Leitung nicht offen.
const RUNDE: Duration = Duration::from_secs(5 * 60);
/// So viele Mails nennt ein Befehl höchstens.
const VIELE: usize = 500;

/// Wo ein Postfach liegt und wohin die Mails gehen.
#[derive(Clone, Debug, PartialEq)]
pub struct Wege {
    pub hin: Ziel,
    /// Der erste, der antwortet, gilt.
    pub hinaus: Vec<Ziel>,
    /// Der Server will nur den Teil vor dem @ als Namen.
    pub kurz: bool,
    /// Angemeldet wird im Browser, das Geheimnis ist dann ein Ausweis und kein Passwort.
    pub mit: Option<Bei>,
}

/// Anbieter, deren Server nicht so heißen wie ihre Adressen, nach deren eigener Hilfe.
const BEKANNT: [(&[&str], &str, &str, u16); 12] = [
    (&["icloud.com", "me.com", "mac.com"], "imap.mail.me.com", "smtp.mail.me.com", 587),
    (&["gmx.de", "gmx.net", "gmx.at", "gmx.ch"], "imap.gmx.net", "mail.gmx.net", 465),
    (&["web.de"], "imap.web.de", "smtp.web.de", 587),
    (&["t-online.de", "magenta.de"], "secureimap.t-online.de", "securesmtp.t-online.de", 465),
    (&["posteo.de", "posteo.net"], "posteo.de", "posteo.de", 465),
    (&["gmail.com", "googlemail.com"], GMAIL, "smtp.gmail.com", 465),
    (
        &["outlook.com", "outlook.de", "hotmail.com", "hotmail.de", "live.com", "live.de", "msn.com"],
        MICROSOFT,
        "smtp.office365.com",
        587,
    ),
    (&["yahoo.com", "yahoo.de", "yahoo.co.uk", "ymail.com"], "imap.mail.yahoo.com", "smtp.mail.yahoo.com", 465),
    (&["freenet.de"], "mx.freenet.de", "mx.freenet.de", 465),
    (&["mailbox.org"], "imap.mailbox.org", "smtp.mailbox.org", 465),
    // Hier liegen vor allem eigene Domänen, gefunden über `anbieter_von_mx`.
    (&[], "imap.ionos.de", "smtp.ionos.de", 465),
    (&[], "imap.strato.de", "smtp.strato.de", 465),
];

const GMAIL: &str = "imap.gmail.com";
pub const MICROSOFT: &str = "outlook.office365.com";
/// Steht in der Adresse des Zugangs, dahinter der Anbieter.
const ANMELDUNG: &str = "anmeldung=";

/// Wo man sich bei diesem Server im Browser anmeldet, auch wenn die App das hier noch nicht kann.
pub fn im_browser(server: &str) -> Option<Bei> {
    match anbieter(server)?.hin.host.as_str() {
        GMAIL => Some(Bei::Google),
        MICROSOFT => Some(Bei::Microsoft),
        _ => None,
    }
}

/// Die Adresse eines Zugangs, der sich im Browser anmeldet.
pub fn adresse_mit(bei: Bei) -> String {
    let host = if bei == Bei::Google { GMAIL } else { MICROSOFT };
    format!("{}{host}?{ANMELDUNG}{}", crate::finden::IMAP, bei.wort())
}

/// Bei wem eine Domäne liegt, gesehen an dem Server, der ihre Mails annimmt.
pub fn anbieter_von_mx(mx: &str) -> Option<&'static str> {
    [
        (".google.com", GMAIL),
        (".googlemail.com", GMAIL),
        (".mail.icloud.com", "imap.mail.me.com"),
        (".kundenserver.de", "imap.ionos.de"),
        (".ionos.de", "imap.ionos.de"),
        (".rzone.de", "imap.strato.de"),
        (".mailbox.org", "imap.mailbox.org"),
        (".posteo.de", "posteo.de"),
    ]
    .into_iter()
    .find(|(ende, _)| mx.ends_with(ende))
    .map(|(_, host)| host)
}

fn schutz(port: u16) -> Schutz {
    if matches!(port, 143 | 587 | 25) { Schutz::Danach } else { Schutz::Gleich }
}

/// Der Server eines bekannten Anbieters, gefunden an der Mailadresse oder an seinem eigenen Namen.
pub fn anbieter(server: &str) -> Option<Wege> {
    let s = server.trim().to_lowercase();
    let s = s.split_once("://").map_or(s.as_str(), |(_, r)| r);
    let s = s.rsplit_once('@').map_or(s, |(_, d)| d).trim_end_matches('/');
    let s = s.split(['?', ':']).next().unwrap_or(s);
    let ohne = s.strip_prefix("www.").unwrap_or(s);
    let (_, ein, aus, port) = BEKANNT.iter().find(|(d, ein, aus, _)| d.contains(&ohne) || *ein == ohne || *aus == ohne)?;
    Some(Wege {
        hin: Ziel::neu(ein, 993, Schutz::Gleich),
        hinaus: vec![Ziel::neu(aus, *port, schutz(*port))],
        kurz: false,
        mit: None,
    })
}

/// Aus dem, was jemand eintippt: `imap.firma.example`, auch mit Port.
pub fn wege(server: &str) -> Erg<Wege> {
    if let Some(mut w) = anbieter(server) {
        let dazu = server.split_once('?').map_or("", |(_, d)| d);
        w.mit = dazu.split('&').find_map(|d| d.strip_prefix(ANMELDUNG)).and_then(Bei::aus_wort);
        return Ok(w);
    }
    let falsch = || Fehler::Netz(t!("Die Adresse stimmt nicht.").into());
    // Dahinter steht, was der Wegweiser sonst noch gefunden hat.
    let (server, dazu) = server.split_once('?').unwrap_or((server, ""));
    let s = server.trim().to_lowercase();
    let s = s.split_once("://").map_or(s.as_str(), |(_, r)| r);
    let s = s.split('/').next().unwrap_or("");
    let teilen = |s: &str, sonst: u16| -> Erg<(String, u16)> {
        let (host, port) = match s.split_once(':') {
            Some((h, p)) => (h, p.parse().map_err(|_| falsch())?),
            None => (s, sonst),
        };
        let gut = host.contains('.') && host.chars().all(|c| c.is_alphanumeric() || c == '-' || c == '.');
        if gut { Ok((host.into(), port)) } else { Err(falsch()) }
    };
    let (host, port) = teilen(s, 993)?;
    let kurz = dazu.split('&').any(|d| d == "kurz");
    if let Some(s) = dazu.split('&').find_map(|d| d.strip_prefix("smtp=")) {
        let (raus, rport) = teilen(s, 465)?;
        let hinaus = vec![Ziel::neu(&raus, rport, schutz(rport))];
        return Ok(Wege { hin: Ziel::neu(&host, port, schutz(port)), hinaus, kurz, mit: None });
    }
    // Der eine Name führt meist zum anderen. Sonst nimmt derselbe Server beides.
    let mut namen = vec![];
    if let Some((erstes, rest)) = host.split_once('.').filter(|(e, _)| e.contains("imap")) {
        namen.push(format!("{}.{rest}", erstes.replace("imap", "smtp")));
    }
    namen.push(host.clone());
    let hinaus = namen.iter().flat_map(|n| [465, 587].map(|p| Ziel::neu(n, p, schutz(p)))).collect();
    Ok(Wege { hin: Ziel::neu(&host, port, schutz(port)), hinaus, kurz, mit: None })
}

/// Klingt die Adresse nach IMAP und nicht nach einer Webseite?
pub fn meint_imap(server: &str) -> bool {
    let s = server.trim().to_lowercase();
    let s = s.split_once("://").map_or(s.as_str(), |(_, r)| r);
    anbieter(s).is_some() || s.split('.').next().is_some_and(|e| e.contains("imap")) || s.ends_with(":993") || s.ends_with(":143")
}

/// Ein Ordner, wie der Server ihn kennt.
#[derive(Clone, Debug)]
struct Fach {
    roh: String,
    trenner: String,
    art: Art,
    /// Nur ein Name über anderen Ordnern, Mails liegen dort keine.
    leer: bool,
}

/// Wann jede Mail eines Ordners ankam. IMAP kennt keine Reihenfolge nach Zeit, und fragen dauert bei großen Ordnern.
#[derive(Default)]
struct Zeiten {
    stand: u32,
    je: BTreeMap<u32, i64>,
}

struct Offen {
    name: String,
    stand: u32,
    /// Der Server merkt sich hier auch eigene Schlagwörter.
    eigene: bool,
}

pub struct Imap {
    wege: Wege,
    name: String,
    geheim: Geheim,
    zone: Zone,
    ich: Ich,
    s: Option<Sprache>,
    zuletzt: Instant,
    offen: Option<Offen>,
    faecher: Vec<Fach>,
    zeiten: HashMap<String, Zeiten>,
    /// Davor liegen bei manchen Servern alle Ordner, zum Beispiel `INBOX.`.
    vorn: String,
    kann: Vec<String>,
    server: String,
    /// Hier ist der Name eines Ordners auch seine Kennung. Wer noch die alte hat, kommt so ans Ziel.
    umbenannt: Vec<(String, String)>,
}

/// Zeigt den Zugriff vom Anbieter vor. Nimmt der Server ihn nicht, holt die App einmal einen frischen.
fn vorzeigen(bei: Bei, host: &str, name: &str, geheim: &Geheim, mut los: impl FnMut(&str) -> Erg<()>) -> Erg<()> {
    if !bei.darf_zu(host) {
        return Err(Fehler::Unsicher(host.into()));
    }
    let mut r = los(&ausweis::xoauth2(name, &ausweis::zugriff(bei, geheim, false)?));
    // Ist das Postfach zu, hilft auch ein frischer Zugriff nicht.
    if matches!(&r, Err(Fehler::Abgelehnt(_, s)) if !zu(s)) {
        r = los(&ausweis::xoauth2(name, &ausweis::zugriff(bei, geheim, true)?));
    }
    r.map_err(|f| match f {
        Fehler::Abgelehnt(_, s) if zu(&s) => Fehler::Netz(
            t!(
                "Microsoft kennt dich, öffnet das Postfach aber gerade nicht. Erlaube IMAP in den Einstellungen von Outlook.com. Ist es schon an, versuch es später noch einmal."
            )
            .into(),
        ),
        Fehler::Abgelehnt(k, s) => {
            *ABSAGE.lock().unwrap_or_else(|e| e.into_inner()) = format!("{host}: {k} {s}");
            Fehler::Anmeldung
        }
        f => f,
    })
}

/// Bei Microsoft stimmt dann die Anmeldung, nur das Postfach geht nicht auf. Entweder ist IMAP dort aus, oder es war
/// der falsche ihrer vielen Server. Dann klappt es oft mit einer neuen Leitung.
fn zu(wortlaut: &str) -> bool {
    wortlaut.to_ascii_lowercase().contains("authenticated but not connected")
}

/// So viele Leitungen probiert die App dann, mit so viel Pause davor.
const LEITUNGEN: u64 = 6;
const LUFT: Duration = Duration::from_millis(400);

/// Was der Server zuletzt zu einer Anmeldung aus dem Browser sagte.
static ABSAGE: Mutex<String> = Mutex::new(String::new());

/// Der Wortlaut dazu, einmal. Er hilft dem, der das Postfach einrichtet, oder seiner IT.
pub fn absage() -> Option<String> {
    let t = std::mem::take(&mut *ABSAGE.lock().unwrap_or_else(|e| e.into_inner()));
    (!t.is_empty()).then_some(t)
}

/// Wiederholt nur, solange das Postfach zu ist. Alles andere gilt gleich.
fn mehrmals<T>(mut versuch: impl FnMut() -> Erg<(Erg<T>, bool)>) -> Erg<T> {
    let mut n = 0;
    loop {
        let (r, war_zu) = versuch()?;
        n += 1;
        if !war_zu || n == LEITUNGEN {
            return r;
        }
        if !cfg!(test) {
            std::thread::sleep(LUFT * n as u32);
        }
    }
}

fn verbinden(w: &Ziel, name: &str, geheim: &Geheim, mit: Option<Bei>) -> Erg<Sprache> {
    if let Some(bei) = mit {
        return mehrmals(|| {
            let mut s = Sprache::neu(w)?;
            let mut war_zu = false;
            let r = vorzeigen(bei, &w.host, name, geheim, |b| {
                let r = s.vorzeigen(b);
                war_zu = matches!(&r, Err(Fehler::Abgelehnt(_, t)) if zu(t));
                r
            });
            Ok((r.map(|()| s), war_zu))
        });
    }
    let mut s = Sprache::neu(w)?;
    match s.anmelden(name, geheim) {
        // Apple will hier meist nur den Teil vor dem @, manchmal aber doch die ganze Adresse.
        Err(Fehler::Anmeldung) if w.host == "imap.mail.me.com" && name.contains('@') => {
            let kurz = name.split('@').next().unwrap_or(name);
            s = Sprache::neu(w)?;
            s.anmelden(kurz, geheim)?;
        }
        r => r?,
    }
    Ok(s)
}

/// Aus `Jana Weber <jana@firma.example>` der Name, den andere sehen, und der für die Anmeldung.
pub fn name_und_anmeldung(name: &str) -> (&str, &str) {
    let n = name.trim();
    n.strip_suffix('>').and_then(|n| n.rsplit_once('<')).map_or(("", n), |(a, b)| (a.trim(), b.trim()))
}

/// Meldet sich mit dem gespeicherten Zugang an.
pub fn anmelden(z: &Zugang, zone: Zone) -> Erg<(Imap, Ich)> {
    let (name, als) = name_und_anmeldung(&z.name);
    let w = wege(&z.adresse)?;
    // Google zeigt App-Passwörter in Vierergruppen, und so kopiert sie auch jeder.
    let geheim = if w.hin.host == GMAIL && w.mit.is_none() {
        Geheim::neu(z.geheim.zeichen().iter().copied().filter(|c| !matches!(c, 0x20 | 0xA0)).collect())
    } else {
        z.geheim.clone()
    };
    let (i, ich) = Imap::neu(w, als, &geheim, zone)?;
    Ok(i.mit_namen(ich, name))
}

/// Wie `anmelden`, prüft aber auch, ob Senden ginge. Für die Einstellungen, dort soll ein Fehler gleich auffallen.
pub fn pruefen(z: &Zugang, zone: Zone) -> Erg<Ich> {
    let (mut i, ich) = anmelden(z, zone)?;
    i.postamt()?;
    Ok(ich)
}

/// Wie der Anbieter heißt, wenn die App ihn kennt.
pub fn name_von(server: &str) -> Option<&'static str> {
    Some(match anbieter(server)?.hin.host.as_str() {
        GMAIL => "Google",
        MICROSOFT => "Microsoft",
        "imap.mail.me.com" => "iCloud",
        "imap.gmx.net" => "GMX",
        "imap.web.de" => "WEB.DE",
        "secureimap.t-online.de" => "Telekom",
        "posteo.de" => "Posteo",
        "imap.mail.yahoo.com" => "Yahoo",
        "mx.freenet.de" => "freenet",
        "imap.mailbox.org" => "mailbox.org",
        "imap.ionos.de" => "IONOS",
        "imap.strato.de" => "Strato",
        _ => return None,
    })
}

/// Hier legt man bei diesem Anbieter ein App-Passwort an.
pub fn passwortseite(server: &str) -> Option<&'static str> {
    match anbieter(server)?.hin.host.as_str() {
        GMAIL => Some("https://myaccount.google.com/apppasswords"),
        "imap.mail.me.com" => Some("https://account.apple.com"),
        _ => None,
    }
}

/// Woran es bei großen Anbietern meist liegt, wenn das Passwort nicht geht.
pub fn hinweis(server: &str) -> &'static str {
    if server.contains(ANMELDUNG) {
        return t!(
            "Nimm im Browser dasselbe Konto wie hier. Bei Outlook.com muss IMAP in den Einstellungen erlaubt sein. In einer Firma muss die IT IMAP und das Senden darüber erlauben."
        );
    }
    match anbieter(server).map(|w| w.hin.host).as_deref() {
        Some("imap.mail.me.com") => {
            t!("iCloud braucht hier ein App-Passwort. Du legst es auf account.apple.com an.")
        }
        Some("imap.gmx.net" | "imap.web.de") => {
            t!("GMX und WEB.DE lassen das erst zu, wenn du in den Einstellungen deines Postfachs im Browser IMAP erlaubst.")
        }
        Some(GMAIL) => {
            t!(
                "Google braucht hier ein App-Passwort. Du legst es auf myaccount.google.com/apppasswords an, vorher muss die Bestätigung in zwei Schritten an sein."
            )
        }
        Some(MICROSOFT) if Bei::Microsoft.geht() => {
            t!("Microsoft nimmt hier kein Passwort. Nimm „Anderes Postfach einrichten“, dort meldest du dich im Browser an.")
        }
        Some(MICROSOFT) => t!("Dein Postfach liegt bei Microsoft 365. Das kann DeskPulse noch nicht."),
        Some("imap.mail.yahoo.com") => {
            t!("Yahoo braucht hier ein App-Passwort. Du legst es in den Einstellungen deines Kontos unter Sicherheit an.")
        }
        _ => "",
    }
}

/// `28-Dec-2026 18:15:00 +0100`, der Tag auch mit Leerzeichen davor.
fn eingang(t: &str) -> Option<String> {
    let mut w = t.split_whitespace();
    let (tag, uhr, zone) = (w.next()?, w.next()?, w.next()?);
    let mut d = tag.split('-');
    let (t, m, j): (u32, _, i32) = (d.next()?.parse().ok()?, d.next()?, d.next()?.parse().ok()?);
    let m = MONATE.iter().position(|x| x.eq_ignore_ascii_case(m))? + 1;
    if zone.len() != 5 || !zone.is_ascii() {
        return None;
    }
    Some(format!("{j:04}-{m:02}-{t:02}T{uhr}{}:{}", &zone[..3], &zone[3..]))
}

/// So schreibt man einen Tag in eine IMAP-Suche.
fn tag(d: Datum) -> String {
    let (j, m, t) = d.teile();
    format!("{t}-{}-{j}", MONATE[m as usize - 1])
}

/// Minuten seit irgendwann, nur zum Vergleichen.
fn rang(iso: &str) -> i64 {
    lokal(iso, |_| 0).map_or(0, |z| Zeit::neu(Datum::neu(2000, 1, 1).unwrap_or(z.tag), 0).bis(z))
}

/// Welche Aufgabe ein Ordner hat. Zuerst zählt, was der Server sagt, dann der Name.
fn art_nach_fahne(fahnen: &[Wert]) -> Option<Art> {
    let hat = |w: &str| fahnen.iter().any(|f| f.ist(w));
    [
        ("\\Sent", Art::Gesendet),
        ("\\Drafts", Art::Entwuerfe),
        ("\\Trash", Art::Geloescht),
        ("\\Junk", Art::Junk),
        ("\\Archive", Art::Archiv),
        ("\\All", Art::Archiv),
    ]
    .into_iter()
    .find(|(w, _)| hat(w))
    .map(|(_, a)| a)
}

fn art_nach_name(name: &str) -> Option<Art> {
    Some(match name.to_lowercase().as_str() {
        "sent" | "sent messages" | "sent items" | "sent mail" | "gesendet" | "gesendete objekte" | "gesendete elemente" => {
            Art::Gesendet
        }
        "drafts" | "draft" | "entwürfe" | "entwurf" => Art::Entwuerfe,
        "trash"
        | "deleted"
        | "deleted messages"
        | "deleted items"
        | "papierkorb"
        | "gelöscht"
        | "gelöschte objekte"
        | "gelöschte elemente" => Art::Geloescht,
        "junk" | "spam" | "junk e-mail" | "junk-e-mail" | "spamverdacht" | "bulk mail" => Art::Junk,
        "archive" | "archiv" => Art::Archiv,
        _ => return None,
    })
}

fn schildname(art: Art, sonst: &str) -> String {
    match art {
        Art::Eingang => t!("Posteingang"),
        Art::Entwuerfe => t!("Entwürfe"),
        Art::Gesendet => t!("Gesendete Elemente"),
        Art::Archiv => t!("Archiv"),
        Art::Junk => t!("Junk-E-Mail"),
        Art::Geloescht => t!("Gelöschte Elemente"),
        _ => sonst,
    }
    .into()
}

/// `9.7.INBOX`: der Stand des Ordners, die Nummer darin, der Ordner.
fn zerlegen(id: &str) -> Erg<(u32, u32, &str)> {
    let mut t = id.splitn(3, '.');
    let mut teile = || Some((t.next()?.parse().ok()?, t.next()?.parse().ok()?, t.next()?));
    teile().ok_or_else(weg)
}

fn weg() -> Fehler {
    Fehler::Fehlt(t!("Diese Mail gibt es nicht mehr.").into())
}

fn ordner_weg() -> Fehler {
    Fehler::Fehlt(t!("Diesen Ordner gibt es nicht mehr.").into())
}

fn fahne(f: &[String]) -> Fahne {
    let hat = |w: &str| f.iter().any(|x| x.eq_ignore_ascii_case(w));
    let tag = |w: &String| {
        let t = w.to_lowercase();
        let t = t.strip_prefix(BIS).filter(|t| t.len() == 8 && t.is_ascii())?;
        Datum::neu(t[..4].parse().ok()?, t[4..6].parse().ok()?, t[6..].parse().ok()?)
    };
    if hat("\\Flagged") {
        Fahne::Offen(f.iter().find_map(tag))
    } else if hat(ERLEDIGT) {
        Fahne::Erledigt
    } else {
        Fahne::Keine
    }
}

fn fahnen(m: &Wert) -> Vec<String> {
    m.zu("FLAGS").liste().iter().map(Wert::text).collect()
}

impl Imap {
    /// Noch ohne Leitung.
    fn leer(wege: Wege, name: &str, geheim: &Geheim, zone: Zone) -> Self {
        let ich = Ich { name: name.into(), adresse: name.into() };
        Self {
            wege,
            name: name.trim().into(),
            geheim: geheim.clone(),
            zone,
            ich,
            s: None,
            zuletzt: Instant::now(),
            offen: None,
            faecher: vec![],
            zeiten: HashMap::new(),
            vorn: String::new(),
            kann: vec![],
            server: String::new(),
            umbenannt: vec![],
        }
    }

    pub fn neu(wege: Wege, name: &str, geheim: &Geheim, zone: Zone) -> Erg<(Self, Ich)> {
        let mut i = Self::leer(wege, name, geheim, zone);
        i.bereit()?;
        i.faecher_holen(false)?;
        i.wer_bin_ich();
        let ich = i.ich.clone();
        if !ich.adresse.contains('@') {
            return Err(Fehler::Fehlt(t!("Trag als Namen deine ganze Mailadresse ein.").into()));
        }
        Ok((i, ich))
    }

    /// Der Name für die Anmeldung.
    fn als(&self) -> &str {
        if self.wege.kurz { self.name.split('@').next().unwrap_or(&self.name) } else { &self.name }
    }

    /// Gmail führt eine Mail nur einmal und klebt Ordner als Etiketten daran.
    fn gmail(&self) -> bool {
        self.hat("X-GM-EXT-1")
    }

    /// Diesen Namen sehen andere. Ohne bleibt es bei dem, der sich in der letzten eigenen Mail fand.
    pub fn mit_namen(mut self, mut ich: Ich, name: &str) -> (Self, Ich) {
        if !name.is_empty() {
            ich.name = name.into();
        }
        self.ich = ich.clone();
        (self, ich)
    }

    /// Eine Leitung, die steht. War länger Ruhe, hat der Server sie vielleicht geschlossen.
    fn bereit(&mut self) -> Erg<&mut Sprache> {
        if self.zuletzt.elapsed() > STILL && self.s.as_mut().is_some_and(|s| s.tun("NOOP").is_err()) {
            self.s = None;
        }
        self.zuletzt = Instant::now();
        if self.s.is_none() {
            self.offen = None;
            let mut s = verbinden(&self.wege.hin, self.als(), &self.geheim, self.wege.mit)?;
            if s.hat("NAMESPACE")
                && let Ok(a) = s.tun("NAMESPACE")
            {
                let eigen = a.zeilen.iter().find(|z| z.first().is_some_and(|w| w.ist("NAMESPACE"))).and_then(|z| z.get(1));
                self.vorn = eigen.and_then(|e| e.liste().first()?.liste().first().map(Wert::text)).unwrap_or_default();
            }
            if s.hat("ID")
                && let Ok(a) = s.tun("ID NIL")
            {
                let l = a.zeilen.iter().find(|z| z.first().is_some_and(|w| w.ist("ID"))).and_then(|z| z.get(1));
                let l = l.map_or(&[][..], Wert::liste);
                let name = l.chunks_exact(2).find(|p| p[0].text().eq_ignore_ascii_case("name")).map(|p| p[1].text());
                self.server = sprache::satz(&name.unwrap_or_default());
            }
            self.kann = s.kann.clone();
            self.s = Some(s);
        }
        self.s.as_mut().ok_or_else(|| Fehler::Netz(t!("Die Verbindung brach ab.").into()))
    }

    /// Alles, was mit dem Server spricht, geht hier durch. Nach einem Abbruch fängt die nächste Frage mit einer neuen Leitung an.
    fn mit<T>(&mut self, f: impl FnOnce(&mut Self) -> Erg<T>) -> Erg<T> {
        self.bereit()?;
        let r = f(self);
        self.zuletzt = Instant::now();
        if matches!(r, Err(Fehler::Netz(_) | Fehler::Antwort(_) | Fehler::Unsicher(_))) {
            self.s = None;
            self.offen = None;
        }
        r
    }

    fn l(&mut self) -> Erg<&mut Sprache> {
        self.s.as_mut().ok_or_else(|| Fehler::Netz(t!("Die Verbindung brach ab.").into()))
    }

    fn hat(&self, was: &str) -> bool {
        self.kann.iter().any(|k| k.eq_ignore_ascii_case(was))
    }

    /// IMAP nennt nur die Anmeldung. Wie jemand heißt, steht in seiner letzten eigenen Mail.
    fn wer_bin_ich(&mut self) {
        let Some(o) = self.fach(Art::Gesendet) else { return };
        let adresse = self.ich.adresse.clone();
        let name = self.mit(|i| {
            i.waehlen(&o)?;
            let a = i.l()?.tun("UID SEARCH UNDELETED")?;
            let Some(uid) = nummern(&a).into_iter().max() else { return Ok(None) };
            let a = i.l()?.tun(&format!("UID FETCH {uid} (UID BODY.PEEK[HEADER.FIELDS (FROM)])"))?;
            let roh = brief::mail(&a, uid).flat_map(Wert::liste).map(Wert::daten).find(|d| !d.is_empty()).map(<[u8]>::to_vec);
            let roh = roh.unwrap_or_default();
            let von = brief::zerlegen(&roh).map(|m| brief::leute(m.root().headers().from())).unwrap_or_default();
            Ok(von.into_iter().find(|w| w.adresse.eq_ignore_ascii_case(&adresse) && !w.name.is_empty()).map(|w| w.name))
        });
        if let Ok(Some(n)) = name {
            self.ich.name = n;
        }
    }

    fn fach(&self, art: Art) -> Option<String> {
        self.faecher.iter().find(|f| f.art == art).map(|f| f.roh.clone())
    }

    /// Der Ordner für diese Aufgabe. Fehlt er, legt ihn die App an, wie andere Mailprogramme auch.
    fn fach_sicher(&mut self, art: Art) -> Erg<String> {
        if let Some(f) = self.fach(art) {
            return Ok(f);
        }
        let name = match art {
            Art::Gesendet => "Sent",
            Art::Entwuerfe => "Drafts",
            _ => return Err(Fehler::Fehlt(t!("Dem Postfach fehlt ein Ordner, den es dafür braucht.").into())),
        };
        let roh = format!("{}{name}", self.vorn);
        self.neuer(&roh)?;
        Ok(roh)
    }

    fn neuer(&mut self, roh: &str) -> Erg<()> {
        let l = self.l()?;
        l.befehl(&[Arg::Roh("CREATE "), Arg::Text(roh)])?;
        // Ohne Abo zeigen ihn manche anderen Programme nicht. Für diese App ist es egal.
        let _ = l.befehl(&[Arg::Roh("SUBSCRIBE "), Arg::Text(roh)]);
        self.faecher_holen(false).map(|_| ())
    }

    /// Alle Ordner. `zahlen` fragt auch, wie viele Mails darin liegen.
    fn faecher_holen(&mut self, zahlen: bool) -> Erg<HashMap<String, (usize, usize)>> {
        let alles = zahlen && self.hat("LIST-STATUS");
        let mut dazu = vec![];
        if self.hat("LIST-EXTENDED") || self.hat("LIST-STATUS") || self.hat("IMAP4rev2") {
            if self.hat("SPECIAL-USE") {
                dazu.push("SPECIAL-USE");
            }
            if alles {
                dazu.push("STATUS (MESSAGES UNSEEN)");
            }
        }
        let dazu = if dazu.is_empty() { String::new() } else { format!(" RETURN ({})", dazu.join(" ")) };
        let a = self.l()?.tun(&format!("LIST \"\" \"*\"{dazu}"))?;
        let (mut faecher, mut stand): (Vec<Fach>, HashMap<_, _>) = (vec![], HashMap::new());
        let zahl = |w: &Wert, n: &str| w.zu(n).zahl().unwrap_or(0) as usize;
        for z in &a.zeilen {
            if z.first().is_some_and(|w| w.ist("STATUS")) && z.len() > 2 {
                stand.insert(z[1].text(), (zahl(&z[2], "MESSAGES"), zahl(&z[2], "UNSEEN")));
            }
            if !z.first().is_some_and(|w| w.ist("LIST")) || z.len() < 4 {
                continue;
            }
            let (f, roh) = (z[1].liste(), z[3].text());
            let hat = |w: &str| f.iter().any(|f| f.ist(w));
            // Bei Gmail sind das nur Ansichten von Mails, die schon woanders liegen, und ein leerer Ordner darüber.
            let ansicht =
                hat("\\Flagged") || hat("\\Important") || hat("\\Noselect") && matches!(&*roh, "[Gmail]" | "[Google Mail]");
            if ansicht || hat("\\NonExistent") && !hat("\\HasChildren") || faecher.iter().any(|f| f.roh == roh) {
                continue;
            }
            let art = if roh.eq_ignore_ascii_case("INBOX") { Some(Art::Eingang) } else { art_nach_fahne(f) };
            faecher.push(Fach {
                art: art.unwrap_or(Art::Eigen),
                leer: hat("\\Noselect") || hat("\\NonExistent"),
                trenner: z[2].text(),
                roh,
            });
        }
        // Zwei Ordner mit derselben Aufgabe verwirren nur, der erste gilt.
        let mut vergeben: HashSet<usize> = HashSet::new();
        for f in &mut faecher {
            if f.art != Art::Eigen && !vergeben.insert(f.art as usize) {
                f.art = Art::Eigen;
            }
        }
        for i in 0..faecher.len() {
            let f = &faecher[i];
            let kurz = f.roh.strip_prefix(&self.vorn).unwrap_or(&f.roh);
            let oben = f.trenner.is_empty() || !kurz.contains(&f.trenner);
            if f.art == Art::Eigen
                && oben
                && !f.leer
                && let Some(art) = art_nach_name(&lesbar(kurz))
                && vergeben.insert(art as usize)
            {
                faecher[i].art = art;
            }
        }
        if zahlen {
            for f in faecher.iter().filter(|f| !f.leer) {
                if stand.contains_key(&f.roh) {
                    continue;
                }
                // Einer, der sich nicht zählen lässt, darf die anderen nicht aufhalten.
                let frage = [Arg::Roh("STATUS "), Arg::Text(&f.roh), Arg::Roh(" (MESSAGES UNSEEN)")];
                match self.l()?.befehl(&frage) {
                    Ok(a) => {
                        let z = a.zeilen.iter().find(|z| z.first().is_some_and(|w| w.ist("STATUS")) && z.len() > 2);
                        stand.extend(z.map(|z| (f.roh.clone(), (zahl(&z[2], "MESSAGES"), zahl(&z[2], "UNSEEN")))));
                    }
                    Err(Fehler::Fehlt(_) | Fehler::Abgelehnt(..)) => {}
                    Err(f) => return Err(f),
                }
            }
        }
        self.faecher = faecher;
        Ok(stand)
    }

    /// Wie ein Ordner heute heißt.
    fn heutiger(&self, roh: &str) -> String {
        let mut name = roh.to_string();
        for (alt, neu) in &self.umbenannt {
            // Trägt inzwischen ein neuer Ordner den alten Namen, ist der gemeint.
            if self.faecher.iter().any(|f| f.roh == name) {
                break;
            }
            let trenner = self.faecher.first().map_or("/", |f| &f.trenner);
            if let Some(rest) = name.strip_prefix(alt.as_str()).filter(|r| r.is_empty() || r.starts_with(trenner)) {
                name = format!("{neu}{rest}");
            }
        }
        name
    }

    /// Öffnet einen Ordner und sagt, welcher Stand gilt. Ändert sich der, sind alle alten Nummern ungültig.
    fn waehlen(&mut self, ordner: &str) -> Erg<u32> {
        let ordner = &*self.heutiger(ordner);
        if let Some(o) = self.offen.as_ref().filter(|o| o.name == ordner) {
            return Ok(o.stand);
        }
        self.offen = None;
        let a = self.l()?.befehl(&[Arg::Roh("SELECT "), Arg::Text(ordner)]).map_err(|f| match f {
            Fehler::Abgelehnt(..) | Fehler::Fehlt(_) => ordner_weg(),
            f => f,
        })?;
        let stand = a.codes.iter().find_map(|c| c.to_ascii_uppercase().strip_prefix("UIDVALIDITY ")?.trim().parse().ok());
        let eigene = a.codes.iter().any(|c| c.to_ascii_uppercase().starts_with("PERMANENTFLAGS") && c.contains("\\*"));
        let stand = stand.unwrap_or(0);
        self.offen = Some(Offen { name: ordner.into(), stand, eigene });
        Ok(stand)
    }

    /// Öffnet den Ordner einer Mail und prüft, ob ihre Nummer noch gilt.
    fn zu(&mut self, id: &str) -> Erg<u32> {
        let (stand, uid, ordner) = zerlegen(id)?;
        if self.waehlen(ordner)? == stand { Ok(uid) } else { Err(weg()) }
    }

    fn eigene(&self) -> bool {
        self.offen.as_ref().is_some_and(|o| o.eigene)
    }

    /// Die Nummern aller Mails im offenen Ordner, auf die das passt, die neuesten zuerst.
    fn gereiht(&mut self, ordner: &str, was: &[Arg]) -> Erg<Vec<u32>> {
        let mut frage = vec![Arg::Roh("UID SEARCH ")];
        let fremd = was.iter().any(|a| matches!(a, Arg::Text(t) if !t.is_ascii()));
        if fremd {
            frage.push(Arg::Roh("CHARSET UTF-8 "));
        }
        frage.push(Arg::Roh("UNDELETED"));
        frage.extend(was.iter().map(|a| match a {
            Arg::Roh(r) => Arg::Roh(r),
            Arg::Text(t) => Arg::Text(t),
            Arg::Daten(d) => Arg::Daten(d),
        }));
        let mut uids = nummern(&self.l()?.befehl(&frage)?);
        self.zeiten_holen(ordner, &uids)?;
        let z = self.zeiten.get(ordner).map(|z| &z.je);
        uids.sort_by_cached_key(|u| std::cmp::Reverse((z.and_then(|z| z.get(u)).copied().unwrap_or(0), *u)));
        Ok(uids)
    }

    fn zeiten_holen(&mut self, ordner: &str, uids: &[u32]) -> Erg<()> {
        let stand = self.offen.as_ref().map_or(0, |o| o.stand);
        let mut z = self.zeiten.remove(ordner).filter(|z| z.stand == stand).unwrap_or(Zeiten { stand, je: BTreeMap::new() });
        let fehlen: Vec<u32> = uids.iter().copied().filter(|u| !z.je.contains_key(u)).collect();
        for teil in fehlen.chunks(5000) {
            // Fehlen fast alle, ist ein Bereich kürzer als tausend Nummern. Was darin mitkommt, schadet nicht.
            let (von, bis) = (teil.iter().min(), teil.iter().max());
            let menge = match (von, bis) {
                (Some(a), Some(b)) if teil.len() > 200 => format!("{a}:{b}"),
                _ => bereiche(teil),
            };
            let a = self.l()?.tun(&format!("UID FETCH {menge} (UID INTERNALDATE)"))?;
            for m in brief::fetch(&a) {
                if let (Some(u), Some(e)) = (m.zu("UID").zahl(), eingang(&m.zu("INTERNALDATE").text())) {
                    z.je.insert(u, rang(&e));
                }
            }
        }
        self.zeiten.insert(ordner.into(), z);
        Ok(())
    }

    fn koepfe(&mut self, ordner: &str, uids: &[u32]) -> Erg<Vec<Kopf>> {
        if uids.is_empty() {
            return Ok(vec![]);
        }
        let stand = self.offen.as_ref().map_or(0, |o| o.stand);
        // Kopf und Anfang des Texts zusammen ergeben eine kleine Mail, die sich lesen lässt.
        let felder =
            "FROM SUBJECT DATE MESSAGE-ID REFERENCES IN-REPLY-TO IMPORTANCE X-PRIORITY CONTENT-TYPE CONTENT-TRANSFER-ENCODING";
        let frage = format!(
            "UID FETCH {} (UID FLAGS INTERNALDATE BODYSTRUCTURE BODY.PEEK[HEADER.FIELDS ({felder})] BODY.PEEK[TEXT]<0.6144>)",
            bereiche(uids)
        );
        let a = self.l()?.tun(&frage)?;
        let mut da: HashMap<u32, Kopf> = HashMap::new();
        for m in brief::fetch(&a) {
            let (Some(uid), Some(iso)) = (m.zu("UID").zahl(), eingang(&m.zu("INTERNALDATE").text())) else { continue };
            let Some(zeit) = lokal(&iso, self.zone) else { continue };
            let (mut roh, mut rest) = (vec![], &[][..]);
            for p in m.liste().chunks_exact(2) {
                let n = p[0].text().to_ascii_uppercase();
                if n.starts_with("BODY[HEADER") {
                    roh = p[1].daten().to_vec();
                } else if n.starts_with("BODY[TEXT") {
                    rest = p[1].daten();
                }
            }
            if !roh.ends_with(b"\r\n\r\n") {
                roh.extend_from_slice(b"\r\n");
            }
            roh.extend_from_slice(rest);
            let Ok(x) = brief::zerlegen(&roh) else { continue };
            let k = x.root().headers();
            let f = fahnen(m);
            let hat = |w: &str| f.iter().any(|x| x.eq_ignore_ascii_case(w));
            let von = brief::leute(k.from()).into_iter().next();
            // Die erste Mail einer Unterhaltung nennen alle späteren.
            let anfang = k.references().and_then(|l| l.iter().next()).or_else(|| k.in_reply_to().and_then(|l| l.iter().next()));
            let faden = anfang.or(k.message_id()).map_or_else(|| format!("{stand}.{uid}.{ordner}"), String::from);
            let hoch =
                brief::zeile(&x, "Importance").eq_ignore_ascii_case("high") || brief::zeile(&x, "X-Priority").starts_with('1');
            da.insert(
                uid,
                Kopf {
                    id: format!("{stand}.{uid}.{ordner}"),
                    von: von.map_or(String::new(), |w| if w.name.is_empty() { w.adresse } else { w.name }),
                    betreff: k.subject().unwrap_or("").into(),
                    vorschau: brief::vorschau(&x),
                    eingang: zeit,
                    gelesen: hat("\\Seen"),
                    fahne: fahne(&f),
                    beantwortet: hat("\\Answered") || hat("$Forwarded"),
                    kategorien: f.iter().filter_map(|w| aus_wort(&w.to_lowercase())).collect(),
                    anhang: brief::aufbau(m.zu("BODYSTRUCTURE"), "").anhang(),
                    wichtig: hoch,
                    unterhaltung: faden,
                },
            );
        }
        Ok(uids.iter().filter_map(|u| da.remove(u)).collect())
    }

    fn liste(&mut self, ordner: &str, wie: Reihe, ab: usize, anzahl: usize) -> Erg<Stueck> {
        if self.faecher.iter().any(|f| f.roh == ordner && f.leer) {
            return Ok(Stueck { mails: vec![], ende: true });
        }
        self.waehlen(ordner)?;
        // Erst danach nennt mancher Server, was seit dem Öffnen dazukam.
        self.l()?.tun("NOOP")?;
        let filter = match wie.1 {
            Filter::Alle => "",
            Filter::Ungelesen => " UNSEEN",
            Filter::Fahne => " FLAGGED",
        };
        let uids = match wie.0 {
            Sortierung::Neueste => self.gereiht(ordner, &[Arg::Roh(filter)])?,
            Sortierung::Aelteste => {
                let mut u = self.gereiht(ordner, &[Arg::Roh(filter)])?;
                u.reverse();
                u
            }
            Sortierung::Absender | Sortierung::Betreff => {
                if !self.hat("SORT") {
                    return Err(Fehler::Fehlt(t!("Dieser Server kann nicht nach Absender oder Betreff sortieren.").into()));
                }
                let nach = if wie.0 == Sortierung::Absender { "FROM" } else { "SUBJECT" };
                nummern(&self.l()?.tun(&format!("UID SORT ({nach} REVERSE ARRIVAL) UTF-8 UNDELETED{filter}"))?)
            }
        };
        let hier: Vec<u32> = uids.iter().skip(ab).take(anzahl).copied().collect();
        Ok(Stueck { mails: self.koepfe(ordner, &hier)?, ende: ab + anzahl >= uids.len() })
    }

    fn suche_in(&mut self, f: &suche::Frage, ordner: &str, je: usize) -> Erg<(Vec<Kopf>, bool)> {
        self.waehlen(ordner)?;
        self.l()?.tun("NOOP")?;
        let mut was = vec![];
        for (wo, worte) in [(" TEXT ", &f.worte), (" FROM ", &f.von), (" SUBJECT ", &f.betreff)] {
            for w in worte {
                was.push(Arg::Roh(wo));
                was.push(Arg::Text(w));
            }
        }
        // Ein Tag mehr auf jeder Seite wegen der Zeitzone. Genau nimmt es die Liste.
        let seit = f.ab.map(|d| format!(" SINCE {}", tag(d + -1)));
        let vor = f.bis.map(|d| format!(" BEFORE {}", tag(d + 2)));
        was.extend(seit.iter().chain(&vor).map(|t| Arg::Roh(t)));
        let mut uids = self.gereiht(ordner, &was)?;
        // Nach Anhängen fragen kann man IMAP nicht. Die App sieht bei einigen mehr selbst nach.
        let hoechstens = if f.anhang { je * 4 } else { je };
        let mehr = uids.len() > hoechstens;
        uids.truncate(hoechstens);
        let mut k = self.koepfe(ordner, &uids)?;
        if f.anhang {
            k.retain(|k| k.anhang);
        }
        Ok((k, mehr))
    }

    fn setzen(&mut self, menge: &str, dazu: bool, worte: &[&str]) -> Erg<()> {
        if worte.is_empty() {
            return Ok(());
        }
        let v = if dazu { '+' } else { '-' };
        self.l()?.tun(&format!("UID STORE {menge} {v}FLAGS.SILENT ({})", worte.join(" "))).map(|_| ())
    }

    /// Weg mit diesen Mails. Kann der Server nur alle Gelöschten auf einmal leeren, bleiben sie dort und die App zeigt sie nicht
    /// mehr. Sonst verschwände auch, was ein anderes Programm noch zurückholen möchte.
    fn endgueltig(&mut self, menge: &str) -> Erg<()> {
        self.setzen(menge, true, &["\\Deleted"])?;
        if self.hat("UIDPLUS") || self.hat("IMAP4rev2") {
            self.l()?.tun(&format!("UID EXPUNGE {menge}"))?;
        }
        Ok(())
    }

    /// Bei Gmail nimmt Löschen einer Mail nur ihren Ordner, sie bliebe unter „Alle Nachrichten“. Weg ist sie dort erst über
    /// den Papierkorb.
    fn wegwerfen(&mut self, uids: &[u32]) -> Erg<()> {
        let hier = self.offen.as_ref().and_then(|o| self.faecher.iter().find(|f| f.roh == o.name)).map(|f| f.art);
        if self.gmail()
            && !matches!(hier, Some(Art::Geloescht | Art::Junk))
            && let Some(papier) = self.fach(Art::Geloescht)
        {
            return self.umlegen(uids, &papier).map(|_| ());
        }
        self.endgueltig(&bereiche(uids))
    }

    /// Verschiebt und sagt je alter Nummer die neue, wenn der Server sie nennt.
    fn umlegen(&mut self, uids: &[u32], ziel: &str) -> Erg<HashMap<u32, String>> {
        let menge = bereiche(uids);
        let zieht = self.hat("MOVE") || self.hat("IMAP4rev2");
        let ziel = &*self.heutiger(ziel);
        let was = if zieht { "UID MOVE" } else { "UID COPY" };
        let a = self.l()?.befehl(&[Arg::Roh(&format!("{was} {menge} ")), Arg::Text(ziel)])?;
        if !zieht {
            self.endgueltig(&menge)?;
        }
        let mut neu = HashMap::new();
        for c in &a.codes {
            let t: Vec<_> = c.split(' ').collect();
            if let [k, stand, alt, dort] = t[..]
                && k.eq_ignore_ascii_case("COPYUID")
            {
                let (alt, dort) = (einzeln(alt, 100_000), einzeln(dort, 100_000));
                if alt.len() == dort.len() {
                    neu.extend(alt.into_iter().zip(dort).map(|(a, n)| (a, format!("{stand}.{n}.{ziel}"))));
                }
            }
        }
        Ok(neu)
    }

    /// Ändert Mails, die alle im offenen Ordner liegen.
    fn in_einem(&mut self, uids: &[u32], tat: Tat, ziel: &str) -> Erg<HashMap<u32, String>> {
        let menge = bereiche(uids);
        match tat {
            Tat::Gelesen(ja) => self.setzen(&menge, ja, &["\\Seen"])?,
            Tat::Weg => self.wegwerfen(uids)?,
            Tat::Fahne(f) => {
                let da = self.worte_von(&menge)?;
                let alt: Vec<&str> = da.iter().filter(|w| w.to_lowercase().starts_with(BIS)).map(String::as_str).collect();
                self.setzen(&menge, false, &alt)?;
                self.setzen(&menge, matches!(f, Fahne::Offen(_)), &["\\Flagged"])?;
                if self.eigene() {
                    self.setzen(&menge, f == Fahne::Erledigt, &[ERLEDIGT])?;
                    if let Fahne::Offen(Some(t)) = f {
                        let (j, m, t) = t.teile();
                        self.setzen(&menge, true, &[&format!("{BIS}{j:04}{m:02}{t:02}")])?;
                    }
                }
            }
            Tat::Kategorie(k, an) => {
                if !self.eigene() {
                    return Err(Fehler::Fehlt(t!("Dieser Server merkt sich keine Kategorien.").into()));
                }
                let wort = als_wort(k.name());
                if an && wort.len() > 255 {
                    return Err(Fehler::Fehlt(t!("Der Name dieser Kategorie ist zu lang.").into()));
                }
                let gleich = |w: &&String| aus_wort(&w.to_lowercase()).is_some_and(|n| k.ist(&deskpulse_kern::text::zeigbar(&n)));
                let da = self.worte_von(&menge)?;
                let alt: Vec<&str> = da.iter().filter(gleich).map(String::as_str).collect();
                self.setzen(&menge, false, &alt)?;
                if an {
                    self.setzen(&menge, true, &[&wort])?;
                }
            }
            Tat::Nach(_) | Tat::Junk(..) => {
                if let Tat::Junk(ja, _) = tat
                    && self.eigene()
                {
                    // Daraus lernt der Filter des Anbieters. Klappt es nicht, zählt trotzdem das Verschieben.
                    let _ = self.setzen(&menge, ja, &["$Junk"]);
                    let _ = self.setzen(&menge, !ja, &["$NotJunk"]);
                }
                return self.umlegen(uids, ziel);
            }
        }
        Ok(HashMap::new())
    }

    /// Alle Schlagwörter, die an einer dieser Mails hängen.
    fn worte_von(&mut self, menge: &str) -> Erg<Vec<String>> {
        let a = self.l()?.tun(&format!("UID FETCH {menge} (UID FLAGS)"))?;
        let mut w: Vec<String> = brief::fetch(&a).flat_map(fahnen).collect();
        w.sort();
        w.dedup();
        Ok(w)
    }

    /// Ein eigener Ordner. Die festen braucht das Postfach.
    fn eigener(&mut self, roh: &str) -> Erg<Fach> {
        self.faecher_holen(false)?;
        let roh = self.heutiger(roh);
        let f = self.faecher.iter().find(|f| f.roh == roh).cloned().ok_or_else(ordner_weg)?;
        if f.art == Art::Eigen { Ok(f) } else { Err(Fehler::Fehlt(t!("Diesen Ordner braucht das Postfach.").into())) }
    }

    fn unterordner(&self, f: &Fach) -> Vec<String> {
        if f.trenner.is_empty() {
            return vec![];
        }
        let davor = format!("{}{}", f.roh, f.trenner);
        let feste = |x: &&Fach| x.roh.starts_with(&davor) && x.art == Art::Eigen;
        let mut alle: Vec<String> = self.faecher.iter().filter(feste).map(|f| f.roh.clone()).collect();
        // Von unten nach oben.
        alle.sort_by_key(|r| std::cmp::Reverse(r.len()));
        alle
    }

    fn umbenennen(&mut self, alt: &str, neu: &str) -> Erg<()> {
        self.offen = None;
        self.zeiten.clear();
        self.l()?.befehl(&[Arg::Roh("RENAME "), Arg::Text(alt), Arg::Roh(" "), Arg::Text(neu)])?;
        self.umbenannt.push((alt.into(), neu.into()));
        let _ = self.l()?.befehl(&[Arg::Roh("SUBSCRIBE "), Arg::Text(neu)]);
        self.faecher_holen(false).map(|_| ())
    }

    fn leeren(&mut self, roh: &str) -> Erg<()> {
        if self.faecher.iter().any(|f| f.roh == roh && f.leer) {
            return Ok(());
        }
        self.waehlen(roh)?;
        self.l()?.tun("NOOP")?;
        let uids = nummern(&self.l()?.tun("UID SEARCH ALL")?);
        for teil in uids.chunks(VIELE) {
            self.wegwerfen(teil)?;
        }
        Ok(())
    }

    fn loeschen(&mut self, roh: &str) -> Erg<()> {
        // Den offenen Ordner löscht mancher Server nicht.
        self.waehlen("INBOX")?;
        self.zeiten.remove(roh);
        let _ = self.l()?.befehl(&[Arg::Roh("UNSUBSCRIBE "), Arg::Text(roh)]);
        self.l()?.befehl(&[Arg::Roh("DELETE "), Arg::Text(roh)]).map(|_| ())
    }

    /// Der Server zum Senden, angemeldet. Der Weg, der ging, kommt beim nächsten Mal zuerst dran.
    fn postamt(&mut self) -> Erg<post::Post> {
        let mut grund = None;
        for i in 0..self.wege.hinaus.len() {
            match post::Post::neu(&self.wege.hinaus[i]) {
                Ok(mut p) => {
                    match self.wege.mit {
                        Some(bei) => {
                            let host = &self.wege.hinaus[i].host;
                            vorzeigen(bei, host, self.als(), &self.geheim, |b| p.vorzeigen(b))?;
                        }
                        None => p.anmelden(self.als(), &self.geheim)?,
                    }
                    self.wege.hinaus.swap(0, i);
                    return Ok(p);
                }
                Err(f) => grund = grund.or(Some(f)),
            }
        }
        let f = grund.unwrap_or_else(|| Fehler::Netz(t!("Diesen Server gibt es nicht.").into()));
        Err(match f {
            Fehler::Netz(g) => Fehler::Fehlt(tf!("Der Server zum Senden antwortet nicht. {g}"; g)),
            f => f,
        })
    }

    fn ablegen(&mut self, art: Art, fahnen: &str, mail: &[u8]) -> Erg<()> {
        self.mit(|i| {
            let ordner = i.fach_sicher(art)?;
            i.l()?
                .befehl(&[Arg::Roh("APPEND "), Arg::Text(&ordner), Arg::Roh(&format!(" ({fahnen}) ")), Arg::Daten(mail)])
                .map(|_| ())
        })
    }

    /// Nur für den Testserver.
    pub(crate) fn fuellen(&mut self, ordner: &str, anzahl: usize) -> Erg<()> {
        self.bereit()?;
        let alle: Vec<_> = (0..anzahl)
            .map(|n| {
                let mail = format!(
                    "From: Jana Weber <jana@firma.example>\r\nTo: tom@firma.example\r\nSubject: Nummer {n}\r\nMessage-ID: <{n}@viele.example>\r\n\r\nInhalt {n}\r\n"
                );
                let (tag, h, m) = (1 + n / 1440, n / 60 % 24, n % 60);
                (format!(" \"{tag:02}-Dec-2026 {h:02}:{m:02}:00 +0000\" "), mail)
            })
            .collect();
        // Einzeln wären es ihm zu viele Befehle.
        for teil in alle.chunks(500) {
            let mut was = vec![Arg::Roh("APPEND "), Arg::Text(ordner)];
            was.extend(teil.iter().flat_map(|(wann, mail)| [Arg::Roh(wann), Arg::Daten(mail.as_bytes())]));
            self.l()?.befehl(&was)?;
        }
        Ok(())
    }

    fn hinaus(&mut self, a: &Ausgang, senden: bool) -> Erg<()> {
        if senden && a.spaeter.is_some_and(|z| z > jetzt(self.zone)) {
            return Err(Fehler::Fehlt(t!("Dieser Server kann Mails nicht später senden.").into()));
        }
        // Alles, was fehlschlagen kann, kommt vor dem Senden.
        let auf = match &a.auf {
            Some((id, _)) => Some(self.mit(|i| {
                let uid = i.zu(id)?;
                let b = i.l()?.tun(&format!("UID FETCH {uid} (UID INTERNALDATE)"))?;
                let wann = brief::mail(&b, uid).find_map(|m| eingang(&m.zu("INTERNALDATE").text())).unwrap_or_default();
                Ok((brief::roh(i.l()?, uid)?, wann))
            })?),
            None => None,
        };
        let auf = auf.as_ref().map(|(roh, wann)| schreiben::Auf { roh, eingang: wann.clone() });
        let von = match &a.absender {
            Some(w) => Wer { name: String::new(), adresse: w.clone() },
            None => Wer { name: self.ich.name.clone(), adresse: self.ich.adresse.clone() },
        };
        let kopie = schreiben::mime(a, &von, auf.as_ref(), true, self.zone)?;
        if senden {
            let mut an: Vec<String> = vec![];
            for wer in a.an.iter().chain(&a.cc).chain(&a.bcc) {
                if !an.iter().any(|w| w.eq_ignore_ascii_case(wer.trim())) {
                    an.push(wer.trim().into());
                }
            }
            self.postamt()?.senden(&von.adresse, &an, &ohne_bcc(&kopie))?;
        }
        // Gmail legt Gesendetes selbst ab, sonst läge es dort zweimal.
        let abgelegt = if senden && self.gmail() {
            Ok(())
        } else if senden {
            // Brach die Leitung beim Senden ab, klappt es mit einer neuen.
            self.ablegen(Art::Gesendet, "\\Seen", &kopie).or_else(|f| match f {
                Fehler::Netz(_) => self.ablegen(Art::Gesendet, "\\Seen", &kopie),
                f => Err(f),
            })
        } else {
            self.ablegen(Art::Entwuerfe, "\\Seen \\Draft", &kopie)
        };
        // Ab hier ist sie hinaus oder gesichert. Klappt der Rest nicht, fehlt nur eine Markierung.
        if senden && let Some((id, art)) = &a.auf {
            let wort = if *art == Antwort::Weiter { "$Forwarded" } else { "\\Answered" };
            let _ = self.mit(|i| {
                let uid = i.zu(id)?;
                if wort.starts_with('$') && !i.eigene() { Ok(()) } else { i.setzen(&uid.to_string(), true, &[wort]) }
            });
        }
        if let Some(alt) = a.alt.as_ref().filter(|_| senden || abgelegt.is_ok()) {
            let _ = self.mit(|i| {
                let uid = i.zu(alt)?;
                i.wegwerfen(&[uid])
            });
        }
        match abgelegt {
            // Das muss jemand wissen, sonst schickt er sie noch einmal.
            Err(f) if senden => {
                Err(Fehler::Fehlt(tf!("Die Mail ist verschickt. Nur die Kopie unter „Gesendete Elemente“ fehlt. {}", f.text())))
            }
            r => r,
        }
    }
}

/// Die Zeile mit den heimlichen Empfängern bleibt hier.
fn ohne_bcc(mail: &[u8]) -> Vec<u8> {
    let ende = mail.windows(4).position(|w| w == b"\r\n\r\n").unwrap_or(mail.len());
    let kopf = String::from_utf8_lossy(&mail[..ende]).into_owned();
    let (mut aus, mut weg) = (vec![], false);
    for z in kopf.split("\r\n") {
        if !z.starts_with([' ', '\t']) {
            weg = z.to_ascii_lowercase().starts_with("bcc:");
        }
        if !weg {
            aus.push(z);
        }
    }
    [aus.join("\r\n").as_bytes(), &mail[ende..]].concat()
}

/// Die Nummern aus SEARCH oder SORT.
fn nummern(a: &sprache::Antwort) -> Vec<u32> {
    let passt = |z: &&Vec<Wert>| z.first().is_some_and(|w| w.ist("SEARCH") || w.ist("SORT"));
    a.zeilen.iter().filter(passt).flat_map(|z| z[1..].iter().filter_map(Wert::zahl)).collect()
}

struct Horcher(Sprache);

impl Horcht for Horcher {
    fn horchen(&mut self, melden: &mut dyn FnMut(Meldung) -> bool) -> Erg<()> {
        let (mut erstes, mut weiter) = (true, true);
        while weiter {
            let r = self.0.lauschen(RUNDE, &mut || {
                if std::mem::replace(&mut erstes, false) {
                    weiter = melden(Meldung::Steht);
                }
                weiter
            })?;
            match r {
                Lauschen::Still => {}
                Lauschen::Neues => weiter = melden(Meldung::Mails),
                Lauschen::Schluss => return Ok(()),
            }
        }
        Ok(())
    }
}

impl Server for Imap {
    fn version(&self) -> String {
        let name = if self.server.is_empty() { String::new() } else { format!("{} ", self.server) };
        let wie = if self.wege.hin.schutz == Schutz::Keiner { t!("ohne Verschlüsselung") } else { "TLS" };
        format!("{name}IMAP, {wie}")
    }

    fn nur_mails(&self) -> bool {
        true
    }

    fn rechner(&self) -> String {
        self.wege.hin.host.clone()
    }

    fn ordner(&mut self) -> Erg<Vec<Ordner>> {
        self.mit(|i| {
            let stand = i.faecher_holen(true)?;
            let flach = i.faecher.iter().map(|f| {
                let kurz = f.roh.strip_prefix(&i.vorn).filter(|k| !k.is_empty()).unwrap_or(&f.roh);
                let (eltern, name) = match kurz.rsplit_once(f.trenner.as_str()).filter(|_| !f.trenner.is_empty()) {
                    Some((e, n)) => (Some(format!("{}{e}", &f.roh[..f.roh.len() - kurz.len()])), n),
                    None => (None, kurz),
                };
                let (gesamt, ungelesen) = stand.get(&f.roh).copied().unwrap_or_default();
                let name = schildname(f.art, &lesbar(name));
                // Die festen stehen immer oben, auch wenn sie der Server unter einem anderen führt.
                let eltern = eltern.filter(|_| f.art == Art::Eigen);
                (Ordner { id: f.roh.clone(), name, art: f.art, tiefe: 0, gesamt, ungelesen }, eltern)
            });
            Ok(baum(flach.collect()))
        })
    }

    fn ordner_anlegen(&mut self, eltern: Option<&str>, _: Option<&str>, name: &str) -> Erg<()> {
        self.mit(|i| {
            i.faecher_holen(false)?;
            let trenner = i.faecher.first().map_or("/".into(), |f| f.trenner.clone());
            let eltern = eltern.map(|e| i.heutiger(e));
            let eltern = eltern.as_deref();
            let name = einzelner(name, &trenner)?;
            let roh = match eltern {
                Some(e) if trenner.is_empty() || !i.faecher.iter().any(|f| f.roh == e) => return Err(ordner_weg()),
                Some(e) => format!("{e}{trenner}{name}"),
                None => format!("{}{name}", i.vorn),
            };
            if i.faecher.iter().any(|f| f.roh == roh) {
                return Err(Fehler::Fehlt(t!("Diesen Namen gibt es dort schon.").into()));
            }
            i.neuer(&roh)
        })
    }

    fn ordner_umbenennen(&mut self, id: &str, name: &str) -> Erg<()> {
        self.mit(|i| {
            let f = i.eigener(id)?;
            let id = &*f.roh;
            let name = einzelner(name, &f.trenner)?;
            let davor = id.rfind(f.trenner.as_str()).filter(|_| !f.trenner.is_empty()).map_or("", |n| &id[..n + f.trenner.len()]);
            i.umbenennen(id, &format!("{davor}{name}"))
        })
    }

    fn ordner_verschieben(&mut self, id: &str, ziel: &str) -> Erg<()> {
        self.mit(|i| {
            let f = i.eigener(id)?;
            let (id, ziel) = (&*f.roh, &*i.heutiger(ziel));
            let ins_eigene = ziel == id || ziel.starts_with(&format!("{id}{}", f.trenner));
            if f.trenner.is_empty() || ins_eigene {
                return Err(Fehler::Fehlt(t!("Dorthin lässt sich der Ordner nicht legen.").into()));
            }
            let name = id.rsplit(f.trenner.as_str()).next().unwrap_or(id);
            i.umbenennen(id, &format!("{ziel}{}{name}", f.trenner))
        })
    }

    fn ordner_loeschen(&mut self, id: &str) -> Erg<()> {
        self.mit(|i| {
            let f = i.eigener(id)?;
            for o in i.unterordner(&f) {
                i.loeschen(&o)?;
            }
            i.loeschen(&f.roh)?;
            i.faecher_holen(false).map(|_| ())
        })
    }

    fn ordner_leeren(&mut self, id: &str) -> Erg<()> {
        self.mit(|i| {
            i.faecher_holen(false)?;
            let id = &*i.heutiger(id);
            let f = i.faecher.iter().find(|f| f.roh == id).cloned().ok_or_else(ordner_weg)?;
            i.leeren(id)?;
            for o in i.unterordner(&f) {
                i.loeschen(&o)?;
            }
            i.faecher_holen(false).map(|_| ())
        })
    }

    fn alle_gelesen(&mut self, id: &str) -> Erg<()> {
        self.mit(|i| {
            i.waehlen(id)?;
            i.l()?.tun("NOOP")?;
            let uids = nummern(&i.l()?.tun("UID SEARCH UNSEEN")?);
            uids.chunks(VIELE).try_for_each(|teil| i.setzen(&bereiche(teil), true, &["\\Seen"]))
        })
    }

    fn mails(&mut self, ordner: &str, ab: usize, anzahl: usize) -> Erg<Stueck> {
        self.mails_sortiert(ordner, Reihe::default(), ab, anzahl)
    }

    fn mails_sortiert(&mut self, ordner: &str, wie: Reihe, ab: usize, anzahl: usize) -> Erg<Stueck> {
        self.mit(|i| i.liste(ordner, wie, ab, anzahl))
    }

    fn suchen(&mut self, text: &str, ordner: &[String], je: usize) -> Erg<Treffer> {
        let f = suche::Frage::lesen(text, heute(self.zone));
        let mut aus = Treffer::default();
        if f.leer() {
            return Ok(aus);
        }
        let mut letzter = None;
        for o in ordner {
            if self.faecher.iter().any(|f| f.roh == *o && f.leer) {
                continue;
            }
            match self.mit(|i| i.suche_in(&f, o, je)) {
                Ok((k, mehr)) => {
                    aus.mehr |= mehr;
                    aus.mails.extend(k.into_iter().map(|k| (o.clone(), k)));
                }
                Err(f @ (Fehler::Netz(_) | Fehler::Anmeldung | Fehler::Unsicher(_))) => return Err(f),
                Err(f) => {
                    aus.fehlen += 1;
                    letzter = Some(f);
                }
            }
        }
        if self.gmail()
            && let Some(alle) = self.fach(Art::Archiv)
        {
            // Dort liegt jede Mail noch einmal.
            let schluessel = |k: &Kopf| (k.unterhaltung.clone(), k.betreff.clone(), k.eingang);
            let da: Vec<_> = aus.mails.iter().filter(|(o, _)| *o != alle).map(|(_, k)| schluessel(k)).collect();
            aus.mails.retain(|(o, k)| *o != alle || !da.contains(&schluessel(k)));
        }
        match letzter {
            Some(f) if aus.fehlen == ordner.len() => Err(f),
            _ => Ok(aus),
        }
    }

    fn mail(&mut self, id: &str) -> Erg<Brief> {
        self.mit(|i| {
            let uid = i.zu(id)?;
            let (roh, gross) = brief::sparsam(i.l()?, uid)?;
            brief::lesen(&roh, &gross, id)
        })
    }

    fn mehrere(&mut self, ids: &[String]) -> Vec<Erg<Brief>> {
        // Nach Ordnern sortiert: Jeder Wechsel kostet so viel wie ein ganzes Paket.
        let mut je_ordner: BTreeMap<_, Vec<usize>> = BTreeMap::new();
        for (n, id) in ids.iter().enumerate() {
            je_ordner.entry(zerlegen(id).map(|(stand, _, o)| (stand, o)).ok()).or_default().push(n);
        }
        let mut aus: Vec<Erg<Brief>> = ids.iter().map(|_| Err(weg())).collect();
        for stellen in je_ordner.into_values() {
            let da = self.mit(|i| {
                let uids = stellen.iter().map(|n| i.zu(&ids[*n])).collect::<Erg<Vec<_>>>()?;
                let da = brief::viele(i.l()?, &uids)?;
                if !da.iter().any(|r| matches!(r, Err(Fehler::Fehlt(_)))) {
                    return Ok(da);
                }
                // Was nach dem Öffnen des Ordners ankam, kennt diese Leitung erst nach einer Nachfrage.
                i.l()?.tun("NOOP")?;
                brief::viele(i.l()?, &uids)
            });
            match da {
                Ok(da) => {
                    for (n, r) in stellen.into_iter().zip(da) {
                        aus[n] = r.and_then(|(roh, g)| brief::lesen(&roh, &g, &ids[n]));
                    }
                }
                Err(f) => stellen.into_iter().for_each(|n| aus[n] = Err(f.clone())),
            }
        }
        aus
    }

    fn wachhalten(&mut self) {
        // Ist sie schon zu, entsteht hier gleich eine neue. Geht das nicht, merkt es die nächste Frage.
        let _ = self.bereit();
    }

    fn zweite(&self) -> Option<Zweite> {
        let (wege, name, geheim, zone) = (self.wege.clone(), self.name.clone(), self.geheim.clone(), self.zone);
        let (ich, faecher) = (self.ich.clone(), self.faecher.clone());
        Some(Box::new(move || {
            let mut i = Self::leer(wege, &name, &geheim, zone);
            (i.ich, i.faecher) = (ich, faecher);
            i.bereit()?;
            Ok(Box::new(i))
        }))
    }

    fn mail_datei(&mut self, id: &str) -> Erg<Vec<u8>> {
        self.mit(|i| {
            let uid = i.zu(id)?;
            brief::roh(i.l()?, uid)
        })
    }

    fn anhang(&mut self, id: &str) -> Erg<Vec<u8>> {
        let (nr, mail) = id.split_once('/').ok_or_else(weg)?;
        let nr = nr.parse().map_err(|_| weg())?;
        brief::anhang(&self.mail_datei(mail)?, nr)
    }

    fn aendern(&mut self, id: &str, tat: Tat, ziel: &str) -> Erg<Option<String>> {
        self.aendern_viele(&[id.into()], tat, ziel).pop().unwrap_or(Ok(None))
    }

    fn aendern_viele(&mut self, ids: &[String], tat: Tat, ziel: &str) -> Vec<Erg<Option<String>>> {
        let mut aus: Vec<Erg<Option<String>>> = vec![Ok(None); ids.len()];
        let mut je: Vec<((u32, &str), Vec<(usize, u32)>)> = vec![];
        for (n, id) in ids.iter().enumerate() {
            match zerlegen(id) {
                Ok((stand, uid, o)) => match je.iter_mut().find(|(k, _)| *k == (stand, o)) {
                    Some((_, l)) => l.push((n, uid)),
                    None => je.push(((stand, o), vec![(n, uid)])),
                },
                Err(f) => aus[n] = Err(f),
            }
        }
        for ((stand, ordner), alle) in je {
            for teil in alle.chunks(VIELE) {
                let uids: Vec<u32> = teil.iter().map(|(_, u)| *u).collect();
                let r = self.mit(|i| {
                    if i.waehlen(ordner)? != stand {
                        return Err(weg());
                    }
                    let da: HashSet<u32> =
                        nummern(&i.l()?.tun(&format!("UID SEARCH UNDELETED UID {}", bereiche(&uids)))?).into_iter().collect();
                    let gibt: Vec<u32> = uids.iter().copied().filter(|u| da.contains(u)).collect();
                    let neu = if gibt.is_empty() { HashMap::new() } else { i.in_einem(&gibt, tat, ziel)? };
                    Ok((da, neu))
                });
                for (n, uid) in teil {
                    aus[*n] = match &r {
                        // Schon weg ist auch weg.
                        Ok((da, _)) if !da.contains(uid) && tat != Tat::Weg => Err(weg()),
                        Ok((_, neu)) => Ok(neu.get(uid).cloned()),
                        Err(f) => Err(f.clone()),
                    };
                }
            }
        }
        aus
    }

    fn senden(&mut self, mail: &Ausgang) -> Erg<()> {
        self.hinaus(mail, true)
    }

    fn entwurf(&mut self, mail: &Ausgang) -> Erg<()> {
        self.hinaus(mail, false)
    }

    fn termine(&mut self, _: Datum, _: Datum) -> Erg<Vec<Eintrag>> {
        Err(Fehler::Fehlt(t!("Dieses Postfach hat hier noch keinen Kalender.").into()))
    }

    fn raeume(&mut self) -> Erg<Vec<Raum>> {
        Ok(vec![])
    }

    fn personen(&mut self, _: &str) -> Erg<Vec<Person>> {
        Ok(vec![])
    }

    fn belegt(&mut self, _: &Raum, _: Datum, _: Datum) -> Erg<Vec<(Spanne, String)>> {
        Err(Fehler::Fehlt(t!("Dieses Postfach kennt keine Räume.").into()))
    }

    fn wache(&self) -> Option<Wache> {
        if !self.hat("IDLE") {
            return None;
        }
        let (ziel, name, geheim, mit) = (self.wege.hin.clone(), self.als().to_string(), self.geheim.clone(), self.wege.mit);
        let warten = |s| std::thread::sleep(crate::ruhe::vor_neuem_versuch(s));
        Some(Box::new(move |melden| -> Ende {
            let hin = || {
                let mut s = verbinden(&ziel, &name, &geheim, mit)?;
                s.tun("SELECT INBOX")?;
                Ok(Horcher(s))
            };
            wachen(true, hin, warten, melden)
        }))
    }
}

/// Ein Name für genau einen Ordner. Mit dem Trennzeichen darin würden es zwei.
fn einzelner(name: &str, trenner: &str) -> Erg<String> {
    let name = name.trim();
    let gut = !name.is_empty() && !name.chars().any(char::is_control) && !name.contains(['*', '%']);
    if gut && (trenner.is_empty() || !name.contains(trenner)) {
        return Ok(verpackt(name));
    }
    Err(Fehler::Fehlt(tf!("Der Name darf keines dieser Zeichen haben: * % {trenner}"; trenner)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::zeit::berlin;
    use std::{cell::RefCell, rc::Rc};

    fn imap(kann: &str, text: &str) -> (Imap, Rc<RefCell<Vec<u8>>>) {
        let (s, g) = sprache::tests::band(text);
        let i = Imap {
            wege: wege("imap.firma.example").unwrap(),
            name: "jana@firma.example".into(),
            geheim: Geheim::neu(vec![]),
            zone: berlin,
            ich: Ich { name: "Jana".into(), adresse: "jana@firma.example".into() },
            s: Some(s),
            zuletzt: Instant::now(),
            offen: None,
            faecher: vec![],
            zeiten: HashMap::new(),
            vorn: String::new(),
            kann: kann.split(' ').map(String::from).collect(),
            server: String::new(),
            umbenannt: vec![],
        };
        (i, g)
    }

    fn gefragt(g: &Rc<RefCell<Vec<u8>>>) -> String {
        String::from_utf8(g.borrow().clone()).unwrap()
    }

    #[test]
    fn wohin() {
        let w = wege("jana@gmx.de").unwrap();
        assert_eq!((w.hin.host.as_str(), w.hin.port), ("imap.gmx.net", 993));
        assert_eq!(w.hinaus, [Ziel::neu("mail.gmx.net", 465, Schutz::Gleich)]);
        assert_eq!(wege("iCloud.com").unwrap().hinaus, [Ziel::neu("smtp.mail.me.com", 587, Schutz::Danach)]);
        assert_eq!(wege("https://web.de/").unwrap(), wege("imap.web.de").unwrap());
        let w = wege("imap.firma.example").unwrap();
        assert_eq!(w.hinaus[0], Ziel::neu("smtp.firma.example", 465, Schutz::Gleich));
        assert_eq!(w.hinaus.len(), 4);
        for (bei, von) in [(Bei::Google, "gmail.com"), (Bei::Microsoft, "hotmail.de")] {
            let w = wege(&adresse_mit(bei)).unwrap();
            assert_eq!((w.mit, im_browser(von)), (Some(bei), Some(bei)));
            assert!(bei.darf_zu(&w.hin.host) && w.hinaus.iter().all(|z| bei.darf_zu(&z.host)));
        }
        assert_eq!((wege("imap://imap.gmail.com").unwrap().mit, im_browser("web.de")), (None, None));
        // Microsoft öffnet das Postfach nicht auf jeder Leitung.
        assert!(zu("User is authenticated but not connected.") && !zu("AUTHENTICATE failed."));
        let nach = |gut: u64, war_zu: bool| {
            let mut n = 0;
            let r = mehrmals(|| {
                n += 1;
                Ok((if n == gut { Ok(()) } else { Err(Fehler::Anmeldung) }, war_zu && n != gut))
            });
            (r.is_ok(), n)
        };
        assert_eq!((nach(3, true), nach(99, true), nach(3, false)), ((true, 3), (false, LEITUNGEN), (false, 1)));
        // Ein Ausweis geht nie zu einem fremden Server, auch nicht, wenn jemand die Adresse fälscht.
        assert_eq!(wege("imap://mail.boese.example?anmeldung=google").unwrap().mit, None);
        let w = wege("imap://mail.firma.example:993?smtp=raus.hoster.example:587&kurz").unwrap();
        assert_eq!((w.hinaus, w.kurz), (vec![Ziel::neu("raus.hoster.example", 587, Schutz::Danach)], true));
        assert!(wege("imap://mail.firma.example?smtp=x").is_err());
        assert_eq!(wege("mail.firma.example:143").unwrap().hin.schutz, Schutz::Danach);
        assert!(wege("firma").is_err() && wege("a.example\r\nX").is_err() && wege("a.example:x").is_err());
        assert!(meint_imap("imap.firma.example") && meint_imap("gmx.net") && meint_imap("mail.firma.example:993"));
        assert_eq!(name_und_anmeldung("Jana Weber <jana@firma.example>"), ("Jana Weber", "jana@firma.example"));
        assert_eq!(name_und_anmeldung(" jana@firma.example"), ("", "jana@firma.example"));
        assert!(!meint_imap("mail.firma.example") && !meint_imap("https://post.firma.example/jmap"));
    }

    #[test]
    fn ohne_schutz_nur_auf_diesem_pc() {
        let z = Ziel::neu("mail.firma.example", 143, Schutz::Keiner);
        assert!(matches!(Sprache::neu(&z), Err(Fehler::Unsicher(_))));
    }

    #[test]
    fn ordner() {
        let (mut i, _) = imap(
            "IMAP4rev1",
            "* LIST (\\HasNoChildren) \".\" INBOX\r\n* LIST (\\HasChildren) \".\" \"INBOX.Kunden\"\r\n* LIST () \".\" INBOX.Kunden.Nord\r\n\
             * LIST () \".\" INBOX.Gesendet\r\n* LIST (\\Sent) \".\" INBOX.Raus\r\n* LIST () \".\" INBOX.Entw&APw-rfe\r\n* LIST (\\Noselect) \".\" INBOX.Alt\r\na1 OK\r\n\
             * STATUS INBOX (MESSAGES 3 UNSEEN 2)\r\na2 OK\r\na3 NO kaputt\r\na4 OK\r\na5 OK\r\na6 OK\r\na7 OK\r\n",
        );
        i.vorn = "INBOX.".into();
        let o = i.ordner().unwrap();
        let s: Vec<_> = o.iter().map(|o| (o.name.as_str(), o.art, o.tiefe)).collect();
        assert_eq!(
            s,
            [
                ("Posteingang", Art::Eingang, 0),
                ("Entwürfe", Art::Entwuerfe, 0),
                ("Gesendete Elemente", Art::Gesendet, 0),
                ("Alt", Art::Eigen, 0),
                ("Gesendet", Art::Eigen, 0),
                ("Kunden", Art::Eigen, 0),
                ("Nord", Art::Eigen, 1)
            ]
        );
        assert_eq!((o[0].gesamt, o[0].ungelesen), (3, 2));
    }

    #[test]
    fn neueste_zuerst_nach_ankunft() {
        let kopf = "Subject: =?utf-8?Q?Schl=C3=BCssel?=\r\nFrom: Tom <tom@firma.example>\r\nReferences: <0@a> <1@a>\r\nContent-Type: text/plain; charset=utf-8\r\n\r\n";
        let m = |uid: u32, t: &str| {
            format!(
                "* 1 FETCH (UID {uid} FLAGS (\\Flagged dp-bis-20261230 dp-kat-_52echnung) INTERNALDATE \"{t}\" BODYSTRUCTURE (\"text\" \"plain\" NIL NIL NIL \"7bit\" 5 1) BODY[HEADER.FIELDS (FROM)] {{{}}}\r\n{kopf} BODY[TEXT]<0> \"Hallo  du\")\r\n",
                kopf.len()
            )
        };
        // Die 9 kam zuerst an und wurde später in den Ordner gelegt.
        let (alt, neu) = (" 1-Dec-2026 09:00:00 +0000", "27-Dec-2026 23:30:00 +0000");
        let (mut i, g) = imap(
            "IMAP4rev1",
            &format!(
                "* OK [UIDVALIDITY 5] ok\r\na1 OK\r\na2 OK\r\n* SEARCH 8 9\r\na3 OK\r\n* 1 FETCH (UID 8 INTERNALDATE \"{neu}\")\r\n* 2 FETCH (UID 9 INTERNALDATE \"{alt}\")\r\na4 OK\r\n{}{}a5 OK\r\n",
                m(9, alt),
                m(8, neu)
            ),
        );
        let l = i.mails("INBOX", 0, 50).unwrap();
        assert!(l.ende);
        assert_eq!(l.mails.iter().map(|k| k.id.as_str()).collect::<Vec<_>>(), ["5.8.INBOX", "5.9.INBOX"], "{}", gefragt(&g));
        let k = &l.mails[0];
        assert_eq!((k.von.as_str(), k.betreff.as_str(), k.vorschau.as_str()), ("Tom", "Schlüssel", "Hallo du"));
        assert_eq!(k.eingang, Zeit::neu(Datum::neu(2026, 12, 28).unwrap(), 30));
        assert_eq!((k.fahne, k.unterhaltung.as_str()), (Fahne::Offen(Datum::neu(2026, 12, 30)), "0@a"));
        assert_eq!(k.kategorien, ["Rechnung"]);
    }

    #[test]
    fn verschieben_nennt_die_neue_kennung() {
        let (mut i, g) = imap(
            "MOVE UIDPLUS",
            "* OK [UIDVALIDITY 5] ok\r\na1 OK\r\n* SEARCH 7 8\r\na2 OK\r\n* OK [COPYUID 6 7:8 21:22] ok\r\na3 OK\r\n",
        );
        let r = i.aendern_viele(&["5.8.INBOX".into(), "5.7.INBOX".into(), "5.9.INBOX".into()], Tat::Nach(0), "A.B");
        assert_eq!(r[0], Ok(Some("6.22.A.B".into())));
        assert_eq!(r[1], Ok(Some("6.21.A.B".into())));
        assert!(matches!(r[2], Err(Fehler::Fehlt(_))));
        assert!(gefragt(&g).contains("UID MOVE 7:8 \"A.B\""));
        // Hat der Ordner einen neuen Stand, meint die alte Nummer eine andere Mail.
        let (mut i, g) = imap("UIDPLUS", "* OK [UIDVALIDITY 6] ok\r\na1 OK\r\n");
        assert!(i.aendern("5.8.INBOX", Tat::Weg, "").is_err());
        assert!(!gefragt(&g).contains("STORE"));
    }

    #[test]
    fn loeschen_trifft_nur_diese_mail() {
        let (mut i, g) = imap("IMAP4rev1", "* OK [UIDVALIDITY 5] ok\r\na1 OK\r\n* SEARCH 8\r\na2 OK\r\na3 OK\r\n");
        assert_eq!(i.aendern("5.8.INBOX", Tat::Weg, ""), Ok(None));
        assert!(gefragt(&g).contains("UID STORE 8 +FLAGS.SILENT (\\Deleted)") && !gefragt(&g).contains("EXPUNGE"));
    }

    #[test]
    fn gmail() {
        let (mut i, g) = imap(
            "X-GM-EXT-1 MOVE UIDPLUS SPECIAL-USE LIST-STATUS",
            "* LIST () \"/\" INBOX\r\n* LIST (\\HasChildren \\Noselect) \"/\" \"[Gmail]\"\r\n* LIST (\\All) \"/\" \"[Gmail]/Alle Nachrichten\"\r\n\
             * LIST (\\Trash) \"/\" \"[Gmail]/Papierkorb\"\r\n* LIST (\\Flagged) \"/\" \"[Gmail]/Markiert\"\r\n* LIST () \"/\" Privat\r\na1 OK\r\n\
             a2 OK\r\na3 OK\r\na4 OK\r\na5 OK\r\n\
             * OK [UIDVALIDITY 5] ok\r\na6 OK\r\n* SEARCH 8\r\na7 OK\r\na8 OK\r\n\
             * OK [UIDVALIDITY 5] ok\r\na9 OK\r\n* SEARCH 8\r\na10 OK\r\na11 OK\r\na12 OK\r\n",
        );
        let o = i.ordner().unwrap();
        let s: Vec<_> = o.iter().map(|o| (o.name.as_str(), o.art, o.tiefe)).collect();
        assert_eq!(
            s,
            [
                ("Posteingang", Art::Eingang, 0),
                ("Archiv", Art::Archiv, 0),
                ("Gelöschte Elemente", Art::Geloescht, 0),
                ("Privat", Art::Eigen, 0)
            ]
        );
        // Endgültig weg heißt im Posteingang: in den Papierkorb. Erst dort verschwindet sie.
        i.aendern("5.8.INBOX", Tat::Weg, "").unwrap();
        assert!(gefragt(&g).contains("UID MOVE 8 \"[Gmail]/Papierkorb\"") && !gefragt(&g).contains("EXPUNGE"));
        i.aendern("5.8.[Gmail]/Papierkorb", Tat::Weg, "").unwrap();
        assert!(gefragt(&g).contains("UID EXPUNGE 8"));
    }

    #[test]
    fn heimliche_empfaenger_bleiben_hier() {
        let m = ohne_bcc(b"To: a\r\nBcc: <b@c.example>,\r\n <d@e.example>\r\nSubject: x\r\n\r\nBcc: im Text\r\n");
        assert_eq!(m, b"To: a\r\nSubject: x\r\n\r\nBcc: im Text\r\n");
    }

    #[test]
    fn meldet_sich() {
        let (s, g) = sprache::tests::band("+ los\r\n* OK noch da\r\n* 4 EXISTS\r\na1 OK\r\n+ los\r\n* 5 EXISTS\r\na2 OK\r\n");
        let mut da = vec![];
        Horcher(s)
            .horchen(&mut |m| {
                da.push(m);
                da.len() < 3
            })
            .unwrap();
        assert_eq!(da, [Meldung::Steht, Meldung::Mails, Meldung::Mails]);
        assert_eq!(gefragt(&g), "a1 IDLE\r\nDONE\r\na2 IDLE\r\nDONE\r\n");
    }
}
