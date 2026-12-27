//! Hilfe beim Schreiben: welche Wörter das Wörterbuch prüfen soll, und Fehler, die kein Wörterbuch findet.
//! Ein falscher Alarm stört mehr als ein übersehener Fehler, darum sind die Regeln vorsichtig.

use crate::datum::{Datum, MONATE, WOCHENTAGE, wochentag};
use crate::{t, tf};
use std::{collections::HashSet, ops::Range};

/// Längere Texte sind fast immer hineinkopiert. Geprüft wird nur der Anfang.
const GRENZE: usize = 60_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Sprache {
    Deutsch,
    Englisch,
}

/// Ein Wort fürs Wörterbuch.
#[derive(Clone, Debug, PartialEq)]
pub struct Wort {
    pub ort: Range<usize>,
    pub text: String,
    pub sprache: Sprache,
    /// Dahinter steht ein Punkt, es kann also eine Abkürzung sein.
    pub punkt: bool,
}

/// Was die Regeln über die Mail wissen müssen.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Umfeld {
    /// An wen es geht: Name oder Mailadresse, so wie es im Feld steht.
    pub an: Vec<String>,
    /// Vor- und Nachnamen, die im Postfach vorkommen, klein geschrieben.
    pub namen: HashSet<String>,
    pub signatur: String,
    pub heute: Datum,
}

/// Eine Stelle, an der etwas nicht stimmt.
#[derive(Clone, Debug, PartialEq)]
pub struct Fund {
    pub ort: Range<usize>,
    pub grund: String,
    pub besser: Vec<String>,
    /// Davor fragt die App beim Senden noch einmal nach.
    pub wichtig: bool,
}

const DEUTSCH: &[&str] = &[
    "der", "die", "das", "und", "ich", "ist", "nicht", "wir", "sie", "es", "ein", "eine", "einen", "mit", "für", "auf", "den",
    "dem", "zu", "von", "im", "auch", "habe", "haben", "wird", "werden", "kann", "bitte", "danke", "hallo", "noch", "sich",
    "bei", "aus", "oder", "aber", "wie", "wenn", "dass", "nach", "uns", "mir", "dir", "ihnen", "euch", "sind", "viele", "grüße",
    "heute", "morgen", "schon", "zum", "zur", "vom", "du", "ihr", "mal", "nur", "gerne", "geht", "liebe", "lieber", "guten",
];
const ENGLISCH: &[&str] = &[
    "the", "and", "is", "are", "you", "we", "to", "of", "for", "with", "this", "that", "have", "has", "be", "not", "it", "on",
    "please", "thanks", "thank", "hello", "hi", "dear", "your", "our", "can", "could", "would", "will", "at", "from", "if",
    "let", "me", "my", "know", "regards", "best", "i", "as", "but", "or", "there", "any", "been", "should", "tomorrow", "today",
];

/// Ein Stück Text aus Buchstaben. `davor` ist, was seit dem letzten Stück kam.
struct Stueck<'a> {
    ort: Range<usize>,
    text: &'a str,
    klein: String,
    davor: &'a str,
}

/// Die Zeilen, die jemand selbst geschrieben hat: ohne Zitate und ohne Signatur.
fn eigene_zeilen<'a>(text: &'a str, signatur: &str) -> Vec<(usize, &'a str)> {
    let mut ende = text.len().min(GRENZE);
    while !text.is_char_boundary(ende) {
        ende -= 1;
    }
    let signatur = signatur.trim();
    let weg = (!signatur.is_empty()).then(|| text.find(signatur).map(|a| a..a + signatur.len())).flatten();
    let mut aus = vec![];
    let mut ab = 0;
    for zeile in text[..ende].split_inclusive('\n') {
        let von = ab;
        ab += zeile.len();
        let z = zeile.trim_end();
        if z == "--" || z.starts_with("-----Urspr") || z.starts_with("-----Original") {
            break;
        }
        if z.trim_start().starts_with('>') || weg.as_ref().is_some_and(|w| w.start < ab && von < w.end) {
            continue;
        }
        aus.push((von, z));
    }
    aus
}

/// Steht hier etwas, das kein Wort ist, wie eine Adresse, ein Pfad oder eine Nummer?
fn kein_wort(s: &str) -> bool {
    let innen = s.trim_matches(|c: char| !c.is_alphanumeric());
    let punkt = innen.char_indices().any(|(i, c)| c == '.' && innen[i + 1..].starts_with(char::is_alphanumeric));
    punkt
        || s.contains(['@', '\\', '_', '#', '$', '{', '}', '=', '<', '>'])
        || s.contains("://")
        || s.contains(|c: char| c.is_numeric())
        || [":in", "*in", "/in", "(in"].iter().any(|e| innen.contains(e))
}

/// Buchstaben, dazwischen auch ein Bindestrich oder ein Apostroph.
fn stuecke(zeile: &str, ab: usize) -> Vec<Stueck<'_>> {
    let mut aus: Vec<Stueck> = vec![];
    let mut zuletzt = 0;
    let mut i = 0;
    while let Some(c) = zeile[i..].chars().next() {
        if !c.is_alphabetic() {
            i += c.len_utf8();
            continue;
        }
        let von = i;
        let mut bis = i;
        while let Some(c) = zeile[bis..].chars().next() {
            let n = bis + c.len_utf8();
            let weiter = c.is_alphabetic()
                || ('\u{300}'..='\u{36f}').contains(&c)
                || ("-'’".contains(c) && zeile[n..].starts_with(char::is_alphabetic));
            if !weiter {
                break;
            }
            bis = n;
        }
        let text = &zeile[von..bis];
        aus.push(Stueck { ort: ab + von..ab + bis, text, klein: text.to_lowercase(), davor: &zeile[zuletzt..von] });
        (zuletzt, i) = (bis, bis);
    }
    aus
}

fn sprache_von(s: &[Stueck]) -> Option<Sprache> {
    let zaehle = |l: &[&str]| s.iter().filter(|x| l.contains(&x.klein.as_str())).count();
    let umlaut = s.iter().any(|x| x.klein.contains(['ä', 'ö', 'ü', 'ß']));
    let (d, e) = (zaehle(DEUTSCH) + usize::from(umlaut), zaehle(ENGLISCH));
    match d.cmp(&e) {
        std::cmp::Ordering::Greater => Some(Sprache::Deutsch),
        std::cmp::Ordering::Less => Some(Sprache::Englisch),
        std::cmp::Ordering::Equal => None,
    }
}

/// Die Wörter, die sich zu prüfen lohnt, jedes mit der Sprache seiner Zeile.
pub fn woerter(text: &str, signatur: &str) -> Vec<Wort> {
    let zeilen: Vec<_> = eigene_zeilen(text, signatur).into_iter().map(|(ab, z)| (ab, z, stuecke(z, ab))).collect();
    let mut sprache = zeilen.iter().find_map(|(_, _, s)| sprache_von(s)).unwrap_or(Sprache::Deutsch);
    let mut aus = vec![];
    for (ab, zeile, teile) in &zeilen {
        sprache = sprache_von(teile).unwrap_or(sprache);
        // Was ohne Leerzeichen zusammenhängt, muss nur einmal angesehen werden.
        let mut am_stueck = (0..0, false);
        for s in teile {
            let (von, bis) = (s.ort.start - ab, s.ort.end - ab);
            if bis > am_stueck.0.end {
                let links = zeile[..von]
                    .rfind(char::is_whitespace)
                    .map_or(0, |i| i + zeile[i..].chars().next().map_or(1, char::len_utf8));
                let rechts = zeile[bis..].find(char::is_whitespace).map_or(zeile.len(), |i| bis + i);
                am_stueck = (links..rechts, kein_wort(&zeile[links..rechts]));
            }
            // „Vor- und Nachteile“: Das halbe Wort steht in keinem Wörterbuch.
            let halb = zeile[bis..].starts_with('-') || zeile[..von].ends_with('-');
            // „GmbH“, „DeskPulse“ und „VPN“ sind Namen.
            let name = s.text.split('-').any(|t| t.chars().skip(1).any(char::is_uppercase) && !t.chars().all(char::is_uppercase))
                || s.text.chars().all(|c| !c.is_lowercase());
            if halb || name || s.text.chars().count() < 2 || am_stueck.1 {
                continue;
            }
            // Das Wörterbuch kennt nur den geraden Apostroph.
            let text = s.text.replace('’', "'");
            aus.push(Wort { ort: s.ort.clone(), text, sprache, punkt: zeile[bis..].starts_with('.') });
        }
    }
    aus
}

/// Vor- und Nachname in Kleinbuchstaben, aus „Jana Weber <jana@…>“ oder „jana.weber@…“.
pub fn namensteile(wer: &str) -> Vec<String> {
    let name = wer.split('<').next().unwrap_or("").trim().trim_matches('"');
    let name = if name.is_empty() { wer.trim_matches(['<', '>', ' ']) } else { name };
    let name = name.split('@').next().unwrap_or("");
    name.split(|c: char| !c.is_alphabetic()).filter(|t| !t.is_empty()).map(str::to_lowercase).collect()
}

/// Was viele zusammenschreiben, aber getrennt gehört. Windows schlägt dafür oft etwas anderes zuerst vor.
pub fn getrennt(wort: &str) -> Option<String> {
    const WIE: &[(&str, &str)] = &[
        ("garnicht", "gar nicht"),
        ("garnichts", "gar nichts"),
        ("garkein", "gar kein"),
        ("garkeine", "gar keine"),
        ("garkeinen", "gar keinen"),
        ("desweiteren", "des Weiteren"),
        ("vorallem", "vor allem"),
        ("aufjedenfall", "auf jeden Fall"),
        ("aufkeinenfall", "auf keinen Fall"),
        ("ausversehen", "aus Versehen"),
        ("aufgrunddessen", "aufgrund dessen"),
        ("ersteinmal", "erst einmal"),
        ("trotzallem", "trotz allem"),
        ("zurzeitig", "derzeitig"),
        ("alot", "a lot"),
    ];
    let klein = wort.to_lowercase();
    let besser = WIE.iter().find(|(f, _)| *f == klein)?.1;
    Some(if wort.starts_with(char::is_uppercase) { gross(besser) } else { besser.into() })
}

fn gross(wort: &str) -> String {
    let mut z = wort.chars();
    z.next().map_or(String::new(), |c| c.to_uppercase().chain(z).collect())
}

/// Findet, was das Wörterbuch nicht findet. In der Reihenfolge des Textes, ohne Überschneidungen.
pub fn regeln(text: &str, u: &Umfeld) -> Vec<Fund> {
    let zeilen: Vec<_> = eigene_zeilen(text, &u.signatur).into_iter().map(|(ab, z)| (ab, z, stuecke(z, ab))).collect();
    let mut aus = vec![];
    let mut sprache = Sprache::Deutsch;
    // „Sehr geehrte“ heißt: In dieser Mail wird gesiezt.
    let gesiezt = zeilen.iter().any(|(_, _, s)| {
        s.first().is_some_and(|a| a.klein == "sehr") && s.get(1).is_some_and(|b| b.klein.starts_with("geehrte"))
            || s.windows(2).take(3).any(|p| p[0].klein == "tag" && ["frau", "herr"].contains(&p[1].klein.as_str()))
    });
    if let Some((_, _, s)) = zeilen.iter().find(|(_, _, s)| !s.is_empty()) {
        anrede(s, u, &mut aus);
    }
    for (ab, zeile, s) in &zeilen {
        sprache = sprache_von(s).unwrap_or(sprache);
        wochentage(zeile, *ab, s, u.heute, &mut aus);
        doppelt(text, s, &mut aus);
        platzhalter(zeile, *ab, &mut aus);
        if sprache == Sprache::Deutsch {
            verwechselt(s, gesiezt, &mut aus);
        }
    }
    aus.sort_by_key(|f| (f.ort.start, !f.wichtig));
    let mut ende = 0;
    aus.retain(|f| {
        let frei = f.ort.start >= ende;
        if frei {
            ende = f.ort.end;
        }
        frei
    });
    aus
}

/// Nur Leerzeichen dazwischen, kein Komma und kein Punkt.
fn direkt(s: &Stueck) -> bool {
    !s.davor.is_empty() && s.davor.chars().all(char::is_whitespace)
}

const ANREDEN: &[&str] = &["hallo", "hi", "hey", "moin", "liebe", "lieber", "servus", "dear", "hello", "morgen", "tag", "abend"];

/// „Hallo Jana“ in einer Mail an Tom.
fn anrede(s: &[Stueck], u: &Umfeld, aus: &mut Vec<Fund>) {
    let titel = |t: &str| ["frau", "herr", "herrn", "dr", "prof", "mr", "mrs", "ms"].contains(&t);
    let Some(n) = s.iter().take(3).rposition(|x| ANREDEN.contains(&x.klein.as_str()) || x.klein.starts_with("geehrte")) else {
        return;
    };
    let Some(wer) = s[n + 1..].iter().find(|x| !titel(&x.klein)) else { return };
    let dazwischen = &s[n + 1..s.iter().position(|x| x.ort == wer.ort).unwrap_or(n + 1)];
    if !wer.text.starts_with(char::is_uppercase)
        || !dazwischen.iter().chain([wer]).all(|x| x.davor.trim_matches(['.', ' ']).is_empty())
    {
        return;
    }
    let leute: Vec<Vec<String>> = u.an.iter().map(|a| namensteile(a)).filter(|t| !t.is_empty()).collect();
    // Aus „info@“ oder „weber@“ lässt sich nicht sagen, wie jemand heißt.
    if leute.is_empty() || leute.iter().any(|t| t.len() < 2) {
        return;
    }
    let teile: Vec<&String> = leute.iter().flatten().collect();
    let name = wer.klein.as_str();
    let kurz: String = name.chars().take(3).collect();
    let passt = teile.iter().any(|t| {
        // „Basti“ für Sebastian, „Alex“ für Alexandra, „j“ aus „j.weber@“.
        t.contains(name)
            || (t.chars().count() > 3 && t.starts_with(&kurz))
            || (t.chars().count() == 1 && name.starts_with(t.as_str()))
    });
    if teile.iter().any(|t| *t == name) {
        return;
    }
    let fund = |grund, besser: &str, wichtig| Fund { ort: wer.ort.clone(), grund, besser: vec![gross(besser)], wichtig };
    if let Some(t) = teile.iter().find(|t| t.chars().count() >= 4 && name.chars().count() >= 4 && fast(t, name)) {
        return aus.push(fund(tf!("In der Adresse steht „{}“.", gross(t)), t, true));
    }
    if passt || !u.namen.contains(name) {
        return;
    }
    let nachname = !dazwischen.is_empty();
    let besser = if nachname { leute[0].last() } else { leute[0].first() };
    if let [einer] = &leute[..]
        && let Some(b) = besser
    {
        let ganz = einer.iter().map(|t| gross(t)).collect::<Vec<_>>().join(" ");
        aus.push(fund(tf!("Die Mail geht an {ganz}, nicht an {}.", wer.text; ganz), b, true));
    }
}

/// Ein Buchstabe anders, zu viel, zu wenig, oder zwei vertauscht. Eine andere Endung („Martina“, „Martin“) zählt nicht.
fn fast(a: &str, b: &str) -> bool {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    if a.len().abs_diff(b.len()) > 1 || a.last() != b.last() || a.first() != b.first() {
        return false;
    }
    let vorn = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let (a, b) = (&a[vorn..], &b[vorn..]);
    match a.len().cmp(&b.len()) {
        std::cmp::Ordering::Less => a == &b[1..],
        std::cmp::Ordering::Greater => &a[1..] == b,
        std::cmp::Ordering::Equal => a.len() > 1 && (a[1..] == b[1..] || (a[0] == b[1] && a[1] == b[0] && a[2..] == b[2..])),
    }
}

const TAGE_KURZ: [&str; 7] = ["mo", "di", "mi", "do", "fr", "sa", "so"];
const TAGE_ENGLISCH: [&str; 7] = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];
const MONATE_ENGLISCH: [&str; 12] =
    ["january", "february", "march", "april", "may", "june", "july", "august", "september", "october", "november", "december"];

/// Liest „5.1.“, „5.1.2027“, „5. Januar 2027“ oder „January 5, 2027“ am Anfang.
fn datum_vorn(t: &str) -> Option<(u32, u32, Option<i32>)> {
    let zahl = |t: &str| -> Option<(u32, usize)> {
        let n = t.bytes().take_while(u8::is_ascii_digit).count();
        (1..=4).contains(&n).then(|| t[..n].parse().ok().map(|z| (z, n))).flatten()
    };
    let jahr = |t: &str| -> Option<i32> {
        let t = t.trim_start_matches([' ', ',']);
        let (z, n) = zahl(t)?;
        (n == 4 && (1990..2200).contains(&z)).then_some(z as i32)
    };
    let monat = |t: &str| -> Option<(u32, usize)> {
        let n: usize = t.chars().take_while(|c| c.is_alphabetic()).map(char::len_utf8).sum();
        let w = t[..n].to_lowercase();
        let i = MONATE.iter().position(|m| m.to_lowercase() == w).or_else(|| MONATE_ENGLISCH.iter().position(|m| *m == w))?;
        Some((i as u32 + 1, n))
    };
    if let Some((m, n)) = monat(t) {
        let rest = t[n..].strip_prefix(' ')?;
        let (tag, n) = zahl(rest).filter(|(_, n)| *n < 3)?;
        // „January 2027“ hat keinen Tag, „January 5:30“ keine Uhrzeit.
        return (!rest[n..].starts_with(':')).then(|| (tag, m, jahr(&rest[n..])));
    }
    let (tag, n) = zahl(t).filter(|(_, n)| *n < 3)?;
    let rest = &t[n..];
    let (punkt, rest) = rest.strip_prefix('.').map_or((false, rest), |r| (true, r));
    let rest = rest.trim_start_matches(' ');
    if let Some((m, n)) = monat(rest) {
        return Some((tag, m, jahr(&rest[n..])));
    }
    let (m, n) = zahl(rest).filter(|(_, n)| punkt && *n < 3)?;
    let rest = rest[n..].strip_prefix('.')?;
    let j = match zahl(rest) {
        Some((z, 2)) => Some(2000 + z as i32),
        Some((z, 4)) => Some(z as i32),
        Some(_) => return None,
        None => jahr(rest),
    };
    Some((tag, m, j))
}

/// „Montag, den 5.1.“, wenn der 5. Januar ein Dienstag ist.
fn wochentage(zeile: &str, ab: usize, s: &[Stueck], heute: Datum, aus: &mut Vec<Fund>) {
    for x in s {
        let lang = WOCHENTAGE.iter().position(|t| *t == x.text).or((x.text == "Sonnabend").then_some(5));
        let bis = x.ort.end - ab;
        let kurz = || TAGE_KURZ.iter().position(|t| gross(t) == x.text);
        let englisch = || TAGE_ENGLISCH.iter().position(|t| *t == x.text);
        let (tag, namen): (usize, &dyn Fn(usize) -> String) = if let Some(t) = lang {
            (t, &|i| WOCHENTAGE[i].into())
        } else if let Some(t) = kurz() {
            (t, &|i| gross(TAGE_KURZ[i]))
        } else if let Some(t) = englisch() {
            (t, &|i| TAGE_ENGLISCH[i].into())
        } else {
            continue;
        };
        let mut rest = zeile[bis..].trim_start_matches(['.', ',', ' ']);
        for w in ["den ", "dem ", "der ", "the "] {
            rest = rest.strip_prefix(w).unwrap_or(rest);
        }
        let Some((t, m, j)) = datum_vorn(rest) else { continue };
        // Ohne Jahr ist der nächste gemeint, höchstens ein paar Wochen zurück.
        let jahre = j.map_or(vec![heute.teile().0 - 1, heute.teile().0, heute.teile().0 + 1], |j| vec![j]);
        let tage: Vec<Datum> = jahre.into_iter().filter_map(|j| Datum::neu(j, m, t)).collect();
        let gemeint = tage.iter().find(|d| j.is_some() || **d >= heute + -60);
        let Some(d) = gemeint else {
            if tage.is_empty() && (1..=12).contains(&m) && t != 29 {
                let grund = tf!("Den {t}.{m}. gibt es nicht."; t, m);
                aus.push(Fund { ort: x.ort.clone(), grund, besser: vec![], wichtig: true });
            }
            continue;
        };
        if d.wochentag() != tag {
            let grund = tf!("Der {d} ist ein {}.", wochentag(d.wochentag()); d);
            aus.push(Fund { ort: x.ort.clone(), grund, besser: vec![namen(d.wochentag())], wichtig: true });
        }
    }
}

/// „und und“. Was im Deutschen doppelt stimmen kann, bleibt draußen: „die, die die Liste haben“, „sehr sehr gut“.
fn doppelt(text: &str, s: &[Stueck], aus: &mut Vec<Fund>) {
    const DARF: &[&str] = &[
        "die", "der", "das", "den", "dem", "sie", "ihr", "sehr", "ganz", "viel", "lange", "bla", "ha", "that", "had", "nein",
        "ja", "bye", "so", "very", "her", "wieder", "immer", "nach", "zu", "aus", "an", "auf", "ab", "mit", "vor", "ein",
    ];
    for p in s.windows(2) {
        let gleich = p[0].klein == p[1].klein && (p[0].text == p[1].text || !p[1].text.starts_with(char::is_uppercase));
        let name = p[0].text.starts_with(char::is_uppercase) && p[1].text.starts_with(char::is_uppercase);
        if gleich && !name && direkt(&p[1]) && p[0].klein.chars().count() > 1 && !DARF.contains(&p[0].klein.as_str()) {
            let ort = p[0].ort.start..p[1].ort.end;
            let besser = vec![text[p[0].ort.clone()].to_string()];
            aus.push(Fund { ort, grund: tf!("„{}“ steht doppelt da.", p[0].text), besser, wichtig: false });
        }
    }
}

/// „[Name]“ aus einer Vorlage, die jemand ausfüllen wollte.
fn platzhalter(zeile: &str, ab: usize, aus: &mut Vec<Fund>) {
    const WAS: &[&str] = &[
        "name", "vorname", "nachname", "datum", "firma", "anrede", "uhrzeit", "betrag", "ort", "adresse", "nummer", "titel",
        "date",
    ];
    for (von, _) in zeile.match_indices(['[', '<']) {
        let zu = if zeile[von..].starts_with('[') { ']' } else { '>' };
        let Some(n) = zeile[von + 1..].find(zu) else { continue };
        if WAS.contains(&zeile[von + 1..von + 1 + n].trim().to_lowercase().as_str()) {
            let ort = ab + von..ab + von + n + 2;
            aus.push(Fund { ort, grund: t!("Das muss noch ausgefüllt werden.").into(), besser: vec![], wichtig: true });
        }
    }
}

/// Wörter, die es gibt, die hier aber nicht passen.
fn verwechselt(s: &[Stueck], gesiezt: bool, aus: &mut Vec<Fund>) {
    const WER: &[&str] = &["ich", "du", "er", "sie", "es", "wir", "ihr", "man"];
    const DENKT: &[&str] = &[
        "glaube",
        "glauben",
        "glaubt",
        "denke",
        "denken",
        "denkt",
        "hoffe",
        "hoffen",
        "hofft",
        "weiß",
        "wissen",
        "finde",
        "meine",
        "sagte",
        "gesagt",
        "schade",
        "wichtig",
        "sicher",
        "klar",
        "gemerkt",
        "gesehen",
        "gehört",
        "geschrieben",
        "bedeutet",
        "heißt",
        "damit",
        "sodass",
        "ohne",
        "bitte",
        "freut",
        "freue",
    ];
    const ZEIT: &[&str] = &[
        "gestern",
        "heute",
        "vorgestern",
        "montag",
        "dienstag",
        "mittwoch",
        "donnerstag",
        "freitag",
        "samstag",
        "sonntag",
        "einem",
        "einer",
        "dem",
        "letzter",
        "letztem",
        "letzten",
        "langem",
        "längerem",
        "jahren",
        "monaten",
        "wochen",
        "tagen",
        "stunden",
        "kurzem",
        "januar",
        "februar",
        "märz",
        "april",
        "mai",
        "juni",
        "juli",
        "august",
        "september",
        "oktober",
        "november",
        "dezember",
        "anfang",
        "ende",
        "mitte",
        "wann",
    ];
    const MEHR: &[&str] = &[
        "mehr",
        "weniger",
        "besser",
        "größer",
        "kleiner",
        "schneller",
        "langsamer",
        "später",
        "früher",
        "höher",
        "teurer",
        "billiger",
    ];
    const HOEFLICH: &[&str] = &[
        "können", "könnten", "würden", "wollen", "möchten", "haben", "hätten", "sind", "senden", "schicken", "geben", "melden",
        "rufen", "teilen", "prüfen",
    ];
    const DANACH: &[&str] = &["mir", "uns", "bitte", "sich", "mich"];
    let wort = |i: usize| s.get(i).map_or("", |x| x.klein.as_str());
    let mut neu = |i: usize, richtig: &str, grund: &str| {
        let gross_an = s[i].text.starts_with(char::is_uppercase);
        let besser = vec![if gross_an { gross(richtig) } else { richtig.into() }];
        aus.push(Fund { ort: s[i].ort.clone(), grund: grund.into(), besser, wichtig: false });
    };
    for i in 0..s.len() {
        let (vor, dies, nach) = (if i > 0 { wort(i - 1) } else { "" }, wort(i), wort(i + 1));
        let nach_direkt = s.get(i + 1).is_some_and(direkt);
        let komma = s[i].davor.trim() == ",";
        let beginn = i == 0 || s[i].davor.contains(['.', '!', '?', ':']);
        match dies {
            "das"
                if (komma || direkt(&s[i]))
                    && nach_direkt
                    && DENKT.contains(&vor)
                    && WER.contains(&nach)
                    && (komma || nach != "es") =>
            {
                // „Ich finde das ihr Büro …“ gibt es kaum, „Ich glaube, das ist“ dagegen oft. Darum nur vor einer Person.
                neu(i, "dass", t!("Hier leitet es einen Nebensatz ein."));
            }
            "dass"
                if (beginn || komma)
                    && nach_direkt
                    && ["ist", "war", "wird", "wäre", "hat", "geht", "klingt", "passt"].contains(&nach) =>
            {
                neu(i, "das", t!("Hier ist „das“ gemeint: „das ist“."));
            }
            "seit" if nach_direkt && vor == "ihr" && direkt(&s[i]) => {
                let davor = if i > 1 { wort(i - 2) } else { "" };
                let satz = i == 1 || s[i - 1].davor.contains(['.', '!', '?']);
                if (satz || ["wenn", "ob", "dass", "weil", "da", "falls", "wo", "wann"].contains(&davor)) && !ZEIT.contains(&nach)
                {
                    neu(i, "seid", t!("„Ihr seid“ schreibt man mit d."));
                }
            }
            "seid" if nach_direkt && vor != "ihr" && ZEIT.contains(&nach) => {
                neu(i, "seit", t!("Bei der Zeit schreibt man es mit t."))
            }
            "wie"
                if nach_direkt
                    && direkt(&s[i])
                    && MEHR.contains(&vor)
                    && [
                        "ich", "du", "er", "sie", "es", "wir", "ihr", "geplant", "erwartet", "gedacht", "gestern", "bisher",
                        "vorher",
                    ]
                    .contains(&nach) =>
            {
                neu(i, "als", t!("Nach „mehr“, „besser“ und so weiter steht „als“."));
            }
            "sie"
                if gesiezt
                    && s[i].text == "sie"
                    && direkt(&s[i])
                    && nach_direkt
                    && HOEFLICH.contains(&vor)
                    && DANACH.contains(&nach) =>
            {
                neu(i, "Sie", t!("In der Anrede groß."));
            }
            "ihnen"
                if gesiezt
                    && s[i].text == "ihnen"
                    && direkt(&s[i])
                    && ["danke", "schicke", "sende", "wünsche", "teile", "biete", "wir", "ich"].contains(&vor) =>
            {
                neu(i, "Ihnen", t!("In der Anrede groß."));
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn umfeld() -> Umfeld {
        Umfeld {
            an: vec!["Tom Berger <tom.berger@firma.example>".into()],
            namen: ["jana", "weber", "tom", "berger"].map(String::from).into(),
            signatur: String::new(),
            heute: Datum::neu(2026, 12, 25).unwrap(),
        }
    }

    fn funde(t: &str) -> Vec<(String, String)> {
        regeln(t, &umfeld()).into_iter().map(|f| (t[f.ort].into(), f.besser.first().cloned().unwrap_or_default())).collect()
    }

    fn fund(t: &str, falsch: &str, richtig: &str) {
        assert_eq!(funde(t), [(falsch.into(), richtig.into())], "{t}");
    }

    #[test]
    fn nur_echte_woerter() {
        let w = |t: &str| woerter(t, "Viele Grüße\nPascal").into_iter().map(|w| w.text).collect::<Vec<_>>();
        assert_eq!(w("Schau auf https://firma.example/plan oder C:\\Daten\\liste.xlsx"), ["Schau", "auf", "oder"]);
        assert_eq!(w("an jana@firma.example, Raum B12, 3x"), ["an", "Raum"]);
        assert_eq!(w("Die GmbH und DeskPulse im VPN, z.B. heute"), ["Die", "und", "im", "heute"]);
        assert_eq!(w("Vor- und Nachteile der E-Mail-Adresse"), ["und", "Nachteile", "der", "E-Mail-Adresse"]);
        assert_eq!(w("geht’s Kolleg:innen und/oder"), ["geht's", "und", "oder"]);
        assert_eq!(w("Text\n> zitiert falsh\n\nViele Grüße\nPascal"), ["Text"]);
        assert_eq!(w("Text\n--\nMax Mustermann"), ["Text"]);
        assert!(woerter("ggf. morgen", "")[0].punkt);
        assert!(w("").is_empty() && w("🌿👩‍💻 مرحبا").len() < 2);
    }

    #[test]
    fn jede_zeile_hat_ihre_sprache() {
        let s = |t: &str| woerter(t, "").into_iter().map(|w| w.sprache).collect::<Vec<_>>();
        assert!(s("Könnt ihr das Meeting verschieben?").iter().all(|x| *x == Sprache::Deutsch));
        assert!(s("Could you please send me the invoice").iter().all(|x| *x == Sprache::Englisch));
        let z = s("Hallo zusammen, wir haben das.\nThanks for the update.");
        assert_eq!((z[0], z[z.len() - 1]), (Sprache::Deutsch, Sprache::Englisch));
        // Ohne Anhaltspunkt gilt die Zeile davor.
        assert_eq!(s("Thanks for this\nInvoice").last(), Some(&Sprache::Englisch));
        assert_eq!(s("Rechnung"), [Sprache::Deutsch]);
    }

    #[test]
    fn falscher_wochentag() {
        // Der 5.1.2027 ist ein Dienstag.
        for t in [
            "Montag, 5.1.2027",
            "Montag, den 5.1.",
            "am Montag 5. Januar",
            "bis Montag, dem 5. Januar 2027 um 9",
            "Montag 05.01.27",
        ] {
            fund(t, "Montag", "Dienstag");
        }
        fund("Mo. 5.1. um 9 Uhr", "Mo", "Di");
        fund("Monday, January 5, 2027", "Monday", "Tuesday");
        fund("Montag, 31.2.", "Montag", "");
        for t in [
            "Dienstag, 5.1.2027",
            "Di 5.1.",
            "Montag um 5",
            "Montag bis 5.1.",
            "Montag, 5.1",
            "Freitag, 25.12.",
            "Montag 5.1.3",
            "Tuesday 5 January",
        ] {
            assert_eq!(funde(t), [], "{t}");
        }
        // Was gerade erst war, meint nicht das nächste Jahr.
        assert_eq!(funde("Dienstag, 1.12."), []);
    }

    #[test]
    fn falsche_anrede() {
        fund("Hallo Jana,\n\nanbei", "Jana", "Tom");
        fund("Guten Morgen Jana,", "Jana", "Tom");
        fund("Sehr geehrte Frau Weber,", "Weber", "Berger");
        fund("Hallo Herr Begrer,", "Begrer", "Berger");
        for t in [
            "Hallo Tom,",
            "Hallo Herr Berger,",
            "Hallo zusammen,",
            "Hallo Team,",
            "Hallo Tommy,",
            "Hallo",
            "Hallo, Jana hat",
            "Moin",
            "Liebe Kollegen,",
        ] {
            assert_eq!(funde(t), [], "{t}");
        }
        let an = |an: &[&str], t: &str| regeln(t, &Umfeld { an: an.iter().map(|a| a.to_string()).collect(), ..umfeld() }).len();
        assert_eq!(an(&["Sebastian Kurz <s@x.example>"], "Hallo Basti,"), 0);
        assert_eq!(an(&["j.schmidt@firma.example"], "Hallo Jana,"), 0);
        assert_eq!(an(&["info@firma.example"], "Hallo Jana,"), 0);
        assert_eq!(an(&[], "Hallo Jana,"), 0);
        assert_eq!(an(&["Mathias Klein <m@x.example>"], "Hallo Matthias,"), 1);
        assert_eq!(an(&["Martina Klein <m@x.example>"], "Hallo Martin,"), 0);
        // Bei mehreren ist nicht klar, wer gemeint ist.
        assert_eq!(an(&["Tom Berger", "Ute Lang"], "Hallo Jana,"), 0);
    }

    #[test]
    fn verwechslungen() {
        fund("Ich glaube, das wir fertig sind.", "das", "dass");
        fund("Ich hoffe das du kommst.", "das", "dass");
        fund("Dass ist gut.", "Dass", "Das");
        fund("Ich weiß, dass ist spät.", "dass", "das");
        fund("Wenn ihr seit wach", "seit", "seid");
        fund("Ihr seit super", "seit", "seid");
        fund("Ich warte seid gestern.", "seid", "seit");
        fund("Es dauert länger und ist besser wie gedacht.", "wie", "als");
        fund("Wir haben haben das.", "haben haben", "haben");
        fund("Sehr geehrter Herr Berger,\nkönnen sie mir helfen?", "sie", "Sie");
        fund("Hallo Tom,\nam [Datum] geht es los", "[Datum]", "");
        for t in [
            "Ich glaube, das ist gut.",
            "Das Haus, das ich kaufe, ist alt.",
            "Ich denke, dass er kommt.",
            "Wie geht es ihr seit gestern?",
            "Seid ihr da?",
            "Ihr seid seit gestern da.",
            "Es ist so gut wie gedacht.",
            "Die, die die Liste haben",
            "Das ist sehr sehr gut.",
            "Hallo Tom,\nkönnen sie mir helfen? Gemeint sind Anna und Ute.",
            "Er weiß das. Es war gut.",
            "I know that that is it.",
            "Ich finde das es",
        ] {
            assert_eq!(funde(t), [], "{t}");
        }
    }

    /// Was jemand auch tippt: Nichts stürzt ab, und jede Stelle liegt auf ganzen Buchstaben.
    #[test]
    fn haelt_alles_aus() {
        let teile = [
            "Montag",
            "5.1.",
            "31.2.",
            " ",
            ",",
            "\n",
            "’",
            "-",
            "é",
            "🌿",
            "[Name]",
            "<",
            "[",
            "Hallo",
            "Jana",
            "das",
            "ihr",
            "seit",
            "ß",
            "\u{301}",
            ".",
            "9999999999",
            "January",
            "\u{2028}",
            "@",
        ];
        let mut z = crate::zufall::Zufall::neu(7);
        for _ in 0..20_000 {
            let t: String = (0..12).map(|_| teile[z.bis(teile.len())]).collect();
            for ort in regeln(&t, &umfeld()).into_iter().map(|f| f.ort).chain(woerter(&t, "Jana").into_iter().map(|w| w.ort)) {
                assert!(t.get(ort.clone()).is_some_and(|s| !s.is_empty()), "{t:?} {ort:?}");
            }
        }
        let lang = "Montag, 5.1. Hallo ".repeat(20_000);
        let t = std::time::Instant::now();
        regeln(&lang, &umfeld());
        woerter(&lang, "");
        assert!(t.elapsed().as_millis() < 2000, "{:?}", t.elapsed());
    }
}
