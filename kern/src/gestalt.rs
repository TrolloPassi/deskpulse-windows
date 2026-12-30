//! Fett, farbig, größer, Punkte und Bilder beim Schreiben einer Mail.
//!
//! Der Text bleibt reiner Text. Daneben steht, welche Stellen wie aussehen, in Bytes wie im Textfeld.

use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
pub enum Stil {
    Fett,
    Kursiv,
    Unterstrichen,
    Rot,
    Gruen,
    Blau,
    Gross,
    Klein,
}

use Stil::{Blau, Fett, Gross, Gruen, Klein, Kursiv, Rot, Unterstrichen};

/// Jeder hat ein Bit in einem Byte, mehr als acht passen nicht.
pub const STILE: [Stil; 8] = [Fett, Kursiv, Unterstrichen, Rot, Gruen, Blau, Gross, Klein];
/// Welche davon gelten, in dieser Reihenfolge.
pub type Stile = [bool; STILE.len()];

impl Stil {
    /// Wie er in der Mail beginnt und endet.
    fn marke(self) -> (&'static str, &'static str) {
        match self {
            Fett => ("<b>", "</b>"),
            Kursiv => ("<i>", "</i>"),
            Unterstrichen => ("<u>", "</u>"),
            Rot => (r#"<span style="color:#c00000">"#, "</span>"),
            Gruen => (r#"<span style="color:#2e7d32">"#, "</span>"),
            Blau => (r#"<span style="color:#1f5fbf">"#, "</span>"),
            Gross => (r#"<span style="font-size:16pt">"#, "</span>"),
            Klein => (r#"<span style="font-size:8pt">"#, "</span>"),
        }
    }

    /// Was mit ihm zusammen keinen Sinn ergibt: Ein Wort hat nur eine Farbe und eine Größe.
    pub fn statt(self) -> &'static [Stil] {
        match self {
            Fett | Kursiv | Unterstrichen => &[],
            Rot | Gruen | Blau => &[Rot, Gruen, Blau],
            Gross | Klein => &[Gross, Klein],
        }
    }

    /// Was eine Angabe wie `color:red; font-size:16pt` davon meint. Andere Farben zählen zur nächsten.
    pub fn aus_css(css: &str) -> Vec<Stil> {
        css.split(';').filter_map(|a| a.split_once(':')).filter_map(|(was, wert)| aus_angabe(was, wert)).collect()
    }
}

fn aus_angabe(was: &str, wert: &str) -> Option<Stil> {
    let wert = wert.trim().to_ascii_lowercase();
    match was.trim().to_ascii_lowercase().as_str() {
        "color" => {
            let hex = match wert.as_str() {
                "red" => "ff0000",
                "green" => "008000",
                "blue" => "0000ff",
                w => w.strip_prefix('#').filter(|h| h.len() == 6)?,
            };
            let n = u32::from_str_radix(hex, 16).ok()?;
            let [_, r, g, b] = n.to_be_bytes().map(u32::from);
            // Erst wenn eine Farbe klar überwiegt, sonst ist es eher Schwarz oder Grau.
            let klar = |a: u32, x: u32, y: u32| a > 60 && 10 * a > 14 * x.max(y);
            [(Rot, klar(r, g, b)), (Gruen, klar(g, r, b)), (Blau, klar(b, r, g))].into_iter().find(|(_, k)| *k).map(|(s, _)| s)
        }
        "font-size" => {
            let zahl = |ende: &str| wert.strip_suffix(ende).and_then(|z| z.trim().parse::<f32>().ok());
            let punkte = zahl("pt").or_else(|| zahl("px").map(|p| p * 0.75))?;
            if punkte >= 14. { Some(Gross) } else { (punkte < 9.).then_some(Klein) }
        }
        _ => None,
    }
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Marke {
    pub ort: Range<usize>,
    pub stil: Stil,
}

/// Ein Wort, das woandershin führt. Was im Text selbst eine Adresse ist, braucht das nicht.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Link {
    pub ort: Range<usize>,
    pub ziel: String,
}

/// Macht aus dem, was jemand als Ziel eintippt, eine Adresse. Nichts, wenn es keine ist, die in eine Mail gehört.
pub fn ziel(eingabe: &str) -> Option<String> {
    let e = eingabe.trim();
    if e.is_empty() || e.chars().any(|c| c.is_whitespace() || c.is_control() || "<>\"".contains(c)) {
        return None;
    }
    let klein = e.to_ascii_lowercase();
    if let Some(kopf) = ["https://", "http://", "mailto:", "tel:"].iter().find(|k| klein.starts_with(**k)) {
        return (e.len() > kopf.len()).then(|| e.to_string());
    }
    // `javascript:` und `file:` nicht, `firma.example:8080` schon.
    let art = e.split(['/', '?', '#']).next().unwrap_or("").split_once(':');
    if art.is_some_and(|(_, port)| port.is_empty() || !port.bytes().all(|b| b.is_ascii_digit()))
        || e.starts_with(['/', '\\', '.'])
    {
        return None;
    }
    if e.contains('@') && !e.contains('/') {
        return Some(format!("mailto:{e}"));
    }
    e.split('/').next().is_some_and(|h| h.contains('.')).then(|| format!("https://{e}"))
}

/// Wird aus diesem Text beim Senden von selbst genau dieser Link?
pub(crate) fn von_selbst(text: &str, ziel: &str) -> bool {
    adressen(text) == [0..text.len()] && von_selbst_ziel(text).trim_end_matches('/') == ziel.trim_end_matches('/')
}

fn von_selbst_ziel(adresse: &str) -> String {
    let kurz = adresse.get(..4).is_some_and(|w| w.eq_ignore_ascii_case("www."));
    if kurz { format!("https://{adresse}") } else { adresse.into() }
}

/// Was vor einem Punkt einer Liste steht.
const PUNKT: &str = "• ";

/// Nach Stil und Ort sortiert. Was sich berührt, wird eins.
pub fn ordnen(mut marken: Vec<Marke>) -> Vec<Marke> {
    marken.retain(|m| m.ort.start < m.ort.end);
    marken.sort_by_key(|m| (m.stil, m.ort.start));
    let mut aus: Vec<Marke> = vec![];
    for m in marken {
        match aus.last_mut().filter(|l| l.stil == m.stil && l.ort.end >= m.ort.start) {
            Some(l) => l.ort.end = l.ort.end.max(m.ort.end),
            None => aus.push(m),
        }
    }
    aus
}

/// Sieht die ganze Stelle so aus? Ist nichts ausgewählt, zählt das Zeichen davor. `marken` sind geordnet.
pub fn traegt(marken: &[Marke], ort: &Range<usize>, stil: Stil) -> bool {
    let da = |m: &Marke| match ort.is_empty() {
        true => m.ort.start < ort.start && ort.start <= m.ort.end,
        false => m.ort.start <= ort.start && ort.end <= m.ort.end,
    };
    marken.iter().any(|m| m.stil == stil && da(m))
}

/// Gibt der Stelle diesen Stil oder nimmt ihn ihr.
pub fn setzen(marken: &[Marke], ort: Range<usize>, stil: Stil, an: bool) -> Vec<Marke> {
    let mut aus = vec![];
    for m in marken {
        if m.stil != stil && !(an && stil.statt().contains(&m.stil)) {
            aus.push(m.clone());
            continue;
        }
        aus.push(Marke { ort: m.ort.start..m.ort.end.min(ort.start), stil: m.stil });
        aus.push(Marke { ort: m.ort.start.max(ort.end)..m.ort.end, stil: m.stil });
    }
    if an {
        aus.push(Marke { ort, stil });
    }
    ordnen(aus)
}

/// Womit die Zeilen einer Liste beginnen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Liste {
    Punkte,
    Nummern,
}

/// Die Nummer, mit der diese Zeile beginnt, und wie lang sie mit Punkt und Leerzeichen ist.
fn nummer(zeile: &str) -> Option<(u32, usize)> {
    let ziffern = zeile.bytes().take_while(u8::is_ascii_digit).count();
    // Mit vier Ziffern ist es eher eine Jahreszahl, und mit einer Null vorn keine Nummer.
    if !(1..=3).contains(&ziffern) || zeile.starts_with('0') || !zeile[ziffern..].starts_with(". ") {
        return None;
    }
    Some((zeile[..ziffern].parse().ok()?, ziffern + 2))
}

/// Was davon zu welcher Liste gehört.
fn vorn(zeile: &str) -> Option<(Liste, usize)> {
    if zeile.starts_with(PUNKT) {
        return Some((Liste::Punkte, PUNKT.len()));
    }
    nummer(zeile).map(|(_, l)| (Liste::Nummern, l))
}

/// Was nach der Eingabetaste in einer Liste passiert.
#[derive(Debug, PartialEq)]
pub enum Weiter {
    /// Hier beginnt der nächste Punkt.
    Punkt(usize, String),
    /// Der Punkt war leer, die Liste ist zu Ende. Das hier kommt weg.
    Ende(Range<usize>),
}

/// `umbruch` ist die Stelle des neuen Zeilenumbruchs.
pub fn nach_umbruch(text: &str, umbruch: usize) -> Option<Weiter> {
    let davor = text.get(..umbruch)?;
    let anfang = davor.rfind('\n').map_or(0, |i| i + 1);
    let zeile = &davor[anfang..];
    let (_, lang) = vorn(zeile)?;
    if zeile[lang..].trim().is_empty() {
        return Some(Weiter::Ende(anfang..umbruch + 1));
    }
    let neu = nummer(zeile).map_or(PUNKT.into(), |(n, _)| format!("{}. ", n + 1));
    Some(Weiter::Punkt(umbruch + 1, neu))
}

/// Zählt weiter, was unter der Zeile bei `ab` lückenlos an ihr hing, bevor `dazu` Zeilen kamen oder gingen.
/// Die letzte Änderung steht vorn. Eine selbst gewählte andere Nummer bleibt.
pub fn weiterzaehlen(text: &str, ab: usize, dazu: i32) -> Vec<(Range<usize>, String)> {
    let Some(davor) = text.get(..ab) else { return vec![] };
    let mut stelle = davor.rfind('\n').map_or(0, |i| i + 1);
    let mut zeilen = text[stelle..].split('\n');
    let Some(erste) = zeilen.next() else { return vec![] };
    let Some((n, _)) = nummer(erste) else { return vec![] };
    stelle += erste.len() + 1;
    let mut aus = vec![];
    for (neu, z) in (n as i32 + 1..).zip(zeilen) {
        let Some((da, lang)) = nummer(z).filter(|(da, _)| *da as i32 == neu - dazu) else { break };
        aus.push((stelle..stelle + lang - 2, neu.to_string()));
        debug_assert_ne!(da as i32, neu);
        stelle += z.len() + 1;
    }
    aus.reverse();
    aus
}

/// Macht aus den gewählten Zeilen so eine Liste, oder nimmt sie wieder weg, wenn alle schon dazugehören.
/// Die letzte Änderung steht vorn, damit die Stellen davor noch stimmen.
pub fn liste(text: &str, wahl: &Range<usize>, art: Liste) -> Vec<(Range<usize>, String)> {
    let Some(davor) = text.get(..wahl.start) else { return vec![] };
    let anfang = davor.rfind('\n').map_or(0, |i| i + 1);
    let mut zeilen = vec![];
    let mut ab = anfang;
    for z in text[anfang..].split('\n') {
        // Endet die Auswahl ganz vorn in einer Zeile, gehört die nicht dazu.
        if ab > anfang && ab >= wahl.end {
            break;
        }
        zeilen.push((ab, z));
        ab += z.len() + 1;
    }
    if zeilen.len() > 1 {
        zeilen.retain(|(_, z)| !z.trim().is_empty());
    }
    let ist = |z: &str| vorn(z).filter(|(a, _)| *a == art);
    let alle = !zeilen.is_empty() && zeilen.iter().all(|(_, z)| ist(z).is_some());
    // Geht es direkt darüber schon los, zählt die neue Zeile dort weiter.
    let darueber = text[..anfang].strip_suffix('\n').map(|t| t.rsplit('\n').next().unwrap_or(t));
    let erste = darueber.and_then(nummer).map_or(1, |(n, _)| n + 1);
    let je = |(nr, (ab, z)): (u32, (usize, &str))| {
        let alt = vorn(z).map_or(0, |(_, l)| l);
        let neu = match (alle, art) {
            (true, _) => String::new(),
            (_, Liste::Punkte) => PUNKT.into(),
            (_, Liste::Nummern) => format!("{nr}. "),
        };
        (z[..alt] != neu).then_some((ab..ab + alt, neu))
    };
    let mut aus: Vec<_> = (erste..).zip(zeilen).filter_map(je).collect();
    aus.reverse();
    aus
}

/// Internetadressen in einer Zeile. Satzzeichen dahinter gehören nicht dazu.
fn adressen(zeile: &str) -> Vec<Range<usize>> {
    let mut aus = vec![];
    let mut ab = 0;
    for wort in zeile.split_inclusive(char::is_whitespace) {
        let von = ab;
        ab += wort.len();
        let klein = wort.to_ascii_lowercase();
        let start = ["https://", "http://"].iter().filter_map(|s| klein.find(s).map(|i| (i, i + s.len()))).min();
        let Some((i, kopf)) = start.or_else(|| klein.starts_with("www.").then_some((0, 4))) else { continue };
        let ende = wort[i..].find(|c: char| c.is_whitespace() || c.is_control() || "<>\"„“”«»".contains(c));
        let mut a = &wort[i..ende.map_or(wort.len(), |e| i + e)];
        loop {
            let kurz = a.trim_end_matches(['.', ',', ';', ':', '!', '?', '\'', '*']);
            let kurz = if kurz.contains('(') { kurz } else { kurz.trim_end_matches(')') };
            if kurz.len() == a.len() {
                break;
            }
            a = kurz;
        }
        if i + a.len() > kopf {
            aus.push(von + i..von + i + a.len());
        }
    }
    aus
}

fn sicher(c: char, aus: &mut String) {
    match c {
        '&' => aus.push_str("&amp;"),
        '<' => aus.push_str("&lt;"),
        '>' => aus.push_str("&gt;"),
        '"' => aus.push_str("&quot;"),
        c => aus.push(c),
    }
}

/// `ab` ist die Stelle der Zeile im ganzen Text, dort zählen die `eigenen` Links.
fn zeile_html(zeile: &str, stile: &[u8], eigene: &[Link], ab: usize) -> String {
    let bis = ab + zeile.len();
    let mut links: Vec<(Range<usize>, String)> = eigene
        .iter()
        .map(|l| (l.ort.start.max(ab)..l.ort.end.min(bis), &l.ziel))
        .filter(|(o, _)| o.start < o.end && zeile.is_char_boundary(o.start - ab) && zeile.is_char_boundary(o.end - ab))
        .filter_map(|(o, z)| Some((o.start - ab..o.end - ab, ziel(z)?)))
        .collect();
    links.sort_by_key(|(o, _)| o.start);
    links.dedup_by(|b, a| b.0.start < a.0.end);
    let frei: Vec<_> =
        adressen(zeile).into_iter().filter(|a| !links.iter().any(|(o, _)| o.start < a.end && a.start < o.end)).collect();
    links.extend(frei.into_iter().map(|a| (a.clone(), von_selbst_ziel(&zeile[a]))));
    links.sort_by_key(|(o, _)| o.start);
    let (mut aus, mut offen, mut link) = (String::with_capacity(zeile.len()), 0u8, None);
    let ist = |stile: u8, s: Stil| stile & 1 << s as u8 != 0;
    let zu = |aus: &mut String, stile: u8| {
        STILE.iter().rev().filter(|s| ist(stile, **s)).for_each(|s| *aus += s.marke().1);
    };
    let auf = |aus: &mut String, stile: u8| {
        STILE.iter().filter(|s| ist(stile, **s)).for_each(|s| *aus += s.marke().0);
    };
    let mut naechster = 0;
    for (i, c) in zeile.char_indices() {
        // Steuerzeichen darf XML nicht enthalten, aus einer Zwischenablage kommen sie aber vor.
        if c.is_control() && c != '\t' {
            continue;
        }
        while links.get(naechster).is_some_and(|(l, _)| l.end <= i) {
            naechster += 1;
        }
        let hier = links.get(naechster).filter(|(l, _)| l.start <= i).map(|_| naechster);
        if hier != link || stile[i] != offen {
            zu(&mut aus, offen);
            offen = stile[i];
            if hier != link {
                if link.is_some() {
                    aus.push_str("</a>");
                }
                if let Some(n) = hier {
                    aus.push_str(r#"<a href=""#);
                    links[n].1.chars().for_each(|c| sicher(c, &mut aus));
                    aus.push_str(r#"">"#);
                }
                link = hier;
            }
            auf(&mut aus, offen);
        }
        // Sonst zeigt der Empfänger von mehreren Leerzeichen nur eins, auch bei Eingerücktem.
        let eng = i == 0 || zeile[..i].ends_with([' ', '\t']);
        match c {
            '\t' => aus.push_str("&nbsp;&nbsp;&nbsp; "),
            ' ' if eng && !aus.ends_with("&nbsp; ") || c == ' ' && zeile[..i].trim().is_empty() => aus.push_str("&nbsp;"),
            c => sicher(c, &mut aus),
        }
    }
    zu(&mut aus, offen);
    if link.is_some() {
        aus.push_str("</a>");
    }
    aus
}

/// So steht ein Bild im Schreibfeld, das selbst keine zeigen kann.
pub fn platzhalter(name: &str) -> String {
    format!("[{name}]")
}

/// Ob diese Datei als Bild im Text gehen kann.
pub fn ist_bild(name: &str) -> bool {
    let endung = name.rsplit_once('.').map_or("", |(_, e)| e);
    ["png", "jpg", "jpeg", "gif"].iter().any(|e| endung.eq_ignore_ascii_case(e))
}

/// Setzt ein Bild dorthin, wo sein Name in eckigen Klammern steht. Nichts, wenn er nirgends steht.
/// `breite` ist die des Bilds, soweit bekannt: Outlook zeigt sonst auch riesige in voller Größe. `soll` gilt immer.
pub fn bild_hinein(html: &str, name: &str, quelle: &str, breite: Option<u32>, soll: Option<u32>) -> Option<String> {
    const BREITE: u32 = 900;
    let mut platz = String::new();
    platzhalter(name).chars().for_each(|c| sicher(c, &mut platz));
    if !ist_bild(name) || !html.contains(&platz) {
        return None;
    }
    let mut alt = String::new();
    name.chars().for_each(|c| sicher(c, &mut alt));
    let eng = soll.or(breite.filter(|b| *b > BREITE)).map_or(String::new(), |b| format!(r#" width="{}""#, b.min(BREITE)));
    Some(html.replace(&platz, &format!(r#"<img src="{quelle}" alt="{alt}"{eng}>"#)))
}

/// Wie breit ein PNG ist. Bilder vom Bildschirm sind immer welche.
pub fn png_breite(daten: &[u8]) -> Option<u32> {
    daten.strip_prefix(b"\x89PNG\r\n\x1a\n")?.get(8..12)?.try_into().ok().map(u32::from_be_bytes)
}

/// So beginnt eine Tabelle. Beim Weiterschreiben erkennt `html::mit_marken` sie am Rand.
const TABELLE: &str = r#"<table border="1" cellspacing="0" cellpadding="4" style="border-collapse:collapse">"#;

/// Zellen aus Excel: mindestens zwei Zeilen untereinander mit gleich vielen Tabulatoren. Zurück kommen
/// die Nummern der Zeilen.
fn tabellen(text: &str) -> Vec<Range<usize>> {
    let je = |z: &str| z.matches('\t').count();
    let mut aus: Vec<(usize, Range<usize>)> = vec![];
    for (i, z) in text.split('\n').enumerate().filter(|(_, z)| z.contains('\t')) {
        match aus.last_mut().filter(|(n, r)| r.end == i && *n == je(z)) {
            Some((_, r)) => r.end = i + 1,
            None => aus.push((je(z), i..i + 1)),
        }
    }
    // Eingerückter Code und Aufzählungen aus Word haben auch Tabulatoren, aber vorn keine richtige Zelle.
    let zeilen: Vec<&str> = text.split('\n').collect();
    let punkt = |z: &str| {
        let vorn = z.split('\t').next().unwrap_or("").trim();
        // „1.“ und „a)“, aber nicht „Mo.“
        let zaehlt = |n: &str| n.chars().count() == 1 || n.len() < 4 && n.chars().all(|c| c.is_ascii_digit());
        let nummer = z.matches('\t').count() == 1 && vorn.strip_suffix(['.', ')']).is_some_and(zaehlt);
        nummer || vorn == "o" || !vorn.chars().any(char::is_alphanumeric)
    };
    aus.into_iter().map(|(_, r)| r).filter(|r| r.len() > 1 && !zeilen[r.clone()].iter().all(|z| punkt(z))).collect()
}

/// Excel setzt Zellen mit Umbruch in Anführungszeichen. Die gehören nicht in den Text, und der Umbruch
/// zerrisse die Tabelle. Nichts, wenn es nichts zu tun gibt.
pub fn zellen_glaetten(text: &str) -> Option<String> {
    if !text.contains('\t') || !text.contains('"') {
        return None;
    }
    let (mut aus, mut rest, mut anders) = (String::with_capacity(text.len()), text, false);
    loop {
        // Hier beginnt immer eine Zelle.
        let zelle = rest.strip_prefix('"').and_then(|r| {
            let (mut wert, mut z) = (String::new(), r.char_indices().peekable());
            while let Some((i, c)) = z.next() {
                match c {
                    '"' if z.peek().is_some_and(|(_, n)| *n == '"') => {
                        z.next();
                        wert.push('"');
                    }
                    '"' => {
                        let nach = &r[i + 1..];
                        return (nach.is_empty() || nach.starts_with(['\t', '\n', '\r'])).then_some((wert, nach));
                    }
                    '\r' => {}
                    '\n' | '\t' => wert.push(' '),
                    c => wert.push(c),
                }
            }
            None
        });
        if let Some((wert, nach)) = zelle {
            aus.push_str(&wert);
            (rest, anders) = (nach, true);
        }
        let Some(i) = rest.find(['\t', '\n']) else { break };
        aus.push_str(&rest[..=i]);
        rest = &rest[i + 1..];
    }
    aus.push_str(rest);
    // In Code gehören die Anführungszeichen dazu.
    let zeile = !aus.trim_end().contains('\n') && !aus.starts_with('\t');
    (anders && (zeile || hat_tabelle(&aus))).then_some(aus)
}

pub fn hat_tabelle(text: &str) -> bool {
    text.contains('\t') && !tabellen(text).is_empty()
}

/// Die Mail als HTML. Nichts aus dem Text gilt darin als Marke, eine leere Zeile trennt Absätze.
pub fn als_html(text: &str, marken: &[Marke]) -> String {
    als_html_mit(text, marken, &[])
}

/// Wie `als_html`, mit Links hinter Wörtern.
pub fn als_html_mit(text: &str, marken: &[Marke], links: &[Link]) -> String {
    // Leere Zellen am Ende einer Tabelle zählen mit.
    let text = text.trim_end_matches(|c: char| c.is_whitespace() && c != '\t');
    let mut stile = vec![0u8; text.len()];
    for m in marken {
        if let Some(t) = stile.get_mut(m.ort.start..m.ort.end.min(text.len())) {
            t.iter_mut().for_each(|b| *b |= 1 << m.stil as u8);
        }
    }
    let mut ab = 0;
    let tabellen = tabellen(text);
    let (mut aus, mut zeilen, mut t) = (String::new(), vec![], 0);
    let absaetze = |zeilen: &mut Vec<String>, aus: &mut String| {
        if !zeilen.is_empty() {
            // Ein leerer Absatz hätte sonst keine Höhe.
            let hoch = |a: &str| if a.is_empty() || a.starts_with('\n') { "&nbsp;" } else { "" };
            let absatz = |a: &str| format!("<p>{}{}</p>", hoch(a), a.replace('\n', "<br>"));
            aus.extend(zeilen.join("\n").split("\n\n").map(absatz));
            zeilen.clear();
        }
    };
    for (i, z) in text.split('\n').enumerate() {
        let von = ab;
        ab += z.len() + 1;
        let Some(r) = tabellen.get(t).filter(|r| r.contains(&i)) else {
            // Den Abstand hinter einer Tabelle bringt sie selbst mit.
            if !(z.trim().is_empty() && zeilen.is_empty() && t > 0 && tabellen[t - 1].end == i) {
                zeilen.push(zeile_html(z, &stile[von..von + z.len()], links, von));
            }
            continue;
        };
        if r.start == i {
            zeilen.pop_if(|z| z.trim().is_empty());
            absaetze(&mut zeilen, &mut aus);
            aus.push_str(TABELLE);
        }
        aus.push_str("<tr>");
        let mut zelle = von;
        for c in z.split('\t') {
            let innen = zeile_html(c, &stile[zelle..zelle + c.len()], links, zelle);
            aus.push_str(&format!("<td>{}</td>", if innen.trim().is_empty() { "&nbsp;" } else { &innen }));
            zelle += c.len() + 1;
        }
        aus.push_str("</tr>");
        if r.end == i + 1 {
            aus.push_str("</table>");
            // Sonst klebt der nächste Absatz daran.
            aus.push_str("<br>");
            t += 1;
        }
    }
    absaetze(&mut zeilen, &mut aus);
    if aus.is_empty() { "<p></p>".into() } else { aus }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::html;

    fn m(ort: Range<usize>, stil: Stil) -> Marke {
        Marke { ort, stil }
    }

    #[test]
    fn entwurf_bleibt_gleich() {
        for t in [
            "Schau auf www.a.example",
            "Hallo\n\n\n\nGruß",
            "Hallo\n\n\nGruß",
            "Hallo\n\nGruß",
            "\n\nGruß",
            "a\nb",
            "http://a.example/x",
        ] {
            let (einmal, m) = html::mit_marken(&als_html(t, &[]));
            assert_eq!(einmal, t);
            assert_eq!(html::mit_marken(&als_html(&einmal, &m)).0, t);
            // So liegt er bei Exchange.
            assert_eq!(html::mit_marken(&als_html(t, &[]).replace("<p>", html::ABSATZ)).0, t);
        }
    }

    #[test]
    fn keine_tabelle() {
        for t in ["•\tErstens\n•\tZweitens", "1.\tErstens\n2.\tZweitens", "if x:\n\ta()\n\tb()"] {
            assert!(!hat_tabelle(t) && !als_html(t, &[]).contains("<table"), "{t}");
        }
        assert_eq!(zellen_glaetten("[\n\t\"a\",\n\t\"b\"\n]"), None);
        assert!(hat_tabelle("1\tMaus\n2\tTastatur") && hat_tabelle("\tJan\nIT\t3"));
        assert!(hat_tabelle("Mo.\t08-16\nDi.\t10-18") && hat_tabelle("1.\tMaus\t3\n2.\tTastatur\t4"));
    }

    #[test]
    fn zellen_mit_umbruch_aus_excel() {
        let g = |t| zellen_glaetten(t);
        assert_eq!(g("Name\t\"Zeile1\nZeile2\"\nB\t2").as_deref(), Some("Name\tZeile1 Zeile2\nB\t2"));
        assert_eq!(g("\"sagt \"\"ja\"\"\"\tb").as_deref(), Some("sagt \"ja\"\tb"));
        assert_eq!((g("a \"b\" c\td"), g("\"offen\tb"), g("ohne")), (None, None, None));
    }

    #[test]
    fn an_und_aus() {
        use Stil::*;
        let a = setzen(&[], 0..5, Fett, true);
        let a = setzen(&a, 5..8, Fett, true);
        assert_eq!(a, [m(0..8, Fett)]);
        let a = setzen(&a, 2..4, Fett, false);
        assert_eq!(a, [m(0..2, Fett), m(4..8, Fett)]);
        assert!(traegt(&a, &(4..8), Fett) && !traegt(&a, &(1..5), Fett) && !traegt(&a, &(4..8), Kursiv));
        // Ohne Auswahl zählt das Zeichen davor.
        assert!(traegt(&a, &(8..8), Fett) && !traegt(&a, &(4..4), Fett) && !traegt(&a, &(0..0), Fett));
        assert_eq!(setzen(&a, 0..9, Kursiv, true).len(), 3);
    }

    #[test]
    fn als_html_und_zurueck() {
        use Stil::*;
        let t = "Hallo Jana,\n\nbitte bis Freitag & <nicht> später.\n• eins\n• zwei";
        let bis = t.find("Freitag").unwrap();
        let marken = ordnen(vec![m(0..5, Fett), m(bis..bis + 7, Fett), m(bis..bis + 7, Unterstrichen), m(6..10, Kursiv)]);
        let h = als_html(t, &marken);
        assert!(h.starts_with("<p><b>Hallo</b> <i>Jana</i>,</p><p>bitte bis <b><u>Freitag</u></b> &amp; &lt;nicht&gt;"), "{h}");
        assert_eq!(html::mit_marken(&h), (t.to_string(), marken));
        assert_eq!(html::als_text(&h), t);
        // Ohne Gestaltung wie bisher, auch mit Umbrüchen von Windows und Steuerzeichen.
        assert_eq!(als_html("a\r\nb\u{1}\n\n\nc  \n", &[]), "<p>a<br>b</p><p>&nbsp;<br>c</p>");
        // Stellen außerhalb schaden nicht.
        assert_eq!(als_html("ab", &[m(1..99, Fett), m(50..60, Fett)]), "<p>a<b>b</b></p>");
        // Über Zeilen hinweg bleibt jede Marke in ihrer Zeile.
        assert_eq!(als_html("a\nb\n\nc", &[m(0..6, Fett)]), "<p><b>a</b><br><b>b</b></p><p><b>c</b></p>");
        assert_eq!(als_html("ü€", &[m(0..2, Fett)]), "<p><b>ü</b>€</p>");
    }

    #[test]
    fn leerzeichen_bleiben() {
        let t = "Code:\n\n    if x:\n        a  b   c\nEnde";
        let h = als_html(t, &[]);
        assert!(h.contains("&nbsp;&nbsp;&nbsp;&nbsp;if x:") && !h.contains("  "), "{h}");
        assert_eq!(html::mit_marken(&h).0, t);
        assert_eq!(als_html("a\n\n\n\nb", &[]), "<p>a</p><p>&nbsp;</p><p>b</p>");
    }

    #[test]
    fn zellen_aus_excel() {
        let t = "Hallo,\n\nName\tStück\t\r\nMaus & Co\t3\t\r\n\t\tx\r\n\nGruß";
        let h = als_html(t, &[m(8..12, Stil::Fett)]);
        assert!(h.starts_with("<p>Hallo,</p><table border="), "{h}");
        assert!(h.contains("<tr><td><b>Name</b></td><td>Stück</td><td>&nbsp;</td></tr><tr><td>Maus &amp; Co</td><td>3</td><td>&nbsp;</td></tr><tr><td>&nbsp;</td><td>&nbsp;</td><td>x</td></tr></table>"), "{h}");
        assert!(h.ends_with("<p>Gruß</p>"));
        // Beim Weiterschreiben ist es wieder derselbe Text.
        let (zurueck, marken) = html::mit_marken(&h);
        assert_eq!((zurueck.as_str(), marken), (t.replace('\r', "").as_str(), vec![m(8..12, Stil::Fett)]));
        assert_eq!(als_html(&zurueck, &[m(8..12, Stil::Fett)]), h);
        // Leere Zellen ganz am Ende zählen.
        assert_eq!(als_html("a\tb\nc\t", &[]).matches("<td>").count(), 4);
        // Ein einzelner Tabulator macht noch keine Tabelle, ungleiche Zeilen auch nicht.
        assert!(
            !hat_tabelle("a\tb") && !hat_tabelle("a\tb\nc\td\te") && !hat_tabelle("a\tb\n\nc\td") && hat_tabelle("a\tb\nc\td")
        );
        // So schreibt Outlook seine Tabellen.
        let o = "<p>Hi</p><table class=x border=1>\n <tr>\n  <td>\n <p>a b</p></td>\n  <td><p>c</p></td></tr>\n <tr><td><p>d</p></td><td></td></tr></table><p>Ende</p>";
        assert_eq!(html::mit_marken(o).0, "Hi\n\na b\tc\nd\t\n\nEnde");
    }

    #[test]
    fn links_gehen_nur_dahin_wo_es_steht() {
        let h = |t: &str| als_html(t, &[]);
        assert_eq!(
            h("Siehe https://a.example/x?a=1&b=2."),
            r#"<p>Siehe <a href="https://a.example/x?a=1&amp;b=2">https://a.example/x?a=1&amp;b=2</a>.</p>"#
        );
        assert_eq!(h("(www.a.example)"), "<p>(www.a.example)</p>");
        assert_eq!(h("www.a.example, ja"), r#"<p><a href="https://www.a.example">www.a.example</a>, ja</p>"#);
        assert_eq!(
            h("https://a.example/\"onclick=x"),
            r#"<p><a href="https://a.example/">https://a.example/</a>&quot;onclick=x</p>"#
        );
        for t in ["https://", "www.", "javascript:alert(1)", "file://a/b"] {
            assert!(!h(t).contains("<a"), "{t}");
        }
        assert_eq!(
            als_html("https://a.example", &[m(8..9, Stil::Fett)]),
            r#"<p><a href="https://a.example">https://<b>a</b>.example</a></p>"#
        );
    }

    #[test]
    fn links_hinter_woertern() {
        let l = |ort: Range<usize>, ziel: &str| Link { ort, ziel: ziel.into() };
        let t = "Grüße\nfirma.example, Büro\nhttps://a.example";
        let (von, buero) = (t.find("firma").unwrap(), t.find("Büro").unwrap());
        let links = vec![l(von..von + 13, "https://firma.example/?a=1&b=2"), l(buero..buero + 5, "tel:+4930000")];
        let marken = [m(von..von + 5, Stil::Fett)];
        let h = als_html_mit(t, &marken, &links);
        assert!(
            h.contains(
                r#"<a href="https://firma.example/?a=1&amp;b=2"><b>firma</b>.example</a>, <a href="tel:+4930000">Büro</a>"#
            ),
            "{h}"
        );
        assert!(h.contains(r#"<a href="https://a.example">https://a.example</a>"#), "{h}");
        // Ein Entwurf kommt genau so zurück. Was von selbst ein Link ist, steht nicht noch einmal da.
        let g = html::lesen(&h);
        assert_eq!((g.text.as_str(), g.marken.as_slice(), g.links.as_slice()), (t, marken.as_slice(), links.as_slice()));
        // Ein eigenes Ziel gewinnt gegen die Adresse, die dasteht. Gefährliches bleibt Text.
        assert!(als_html_mit("https://a.example", &[], &[l(0..17, "https://b.example")]).contains(r#"href="https://b.example""#));
        assert!(!als_html_mit("Klick", &[], &[l(0..5, "javascript:alert(1)")]).contains("<a"));
        // Stellen daneben, mitten im Zeichen oder übereinander schaden nicht.
        for ort in [0..99, 50..60, 1..3, 3..3] {
            als_html_mit("aüb\nc", &[], &[l(ort, "https://a.example"), l(0..2, "https://b.example")]);
        }
        assert_eq!(als_html_mit("a\nb", &[], &[l(0..3, "https://x.example")]).matches("<a ").count(), 2);
    }

    #[test]
    fn ziele() {
        for (ein, aus) in [
            (" firma.example/a ", Some("https://firma.example/a")),
            ("firma.example:8080", Some("https://firma.example:8080")),
            ("jana@firma.example", Some("mailto:jana@firma.example")),
            ("HTTPS://firma.example", Some("HTTPS://firma.example")),
            ("tel:+4930", Some("tel:+4930")),
            ("javascript:alert(1)", None),
            ("file://a/b.exe", None),
            ("\\\\server\\x.exe", None),
            ("C:\\x.exe", None),
            ("data:text/html,x", None),
            ("https://", None),
            ("firma", None),
            ("a b.example", None),
            ("", None),
        ] {
            assert_eq!(ziel(ein).as_deref(), aus, "{ein}");
        }
    }

    #[test]
    fn fremde_entwuerfe() {
        use Stil::*;
        let h = "<style>b{x:y}</style><p><STRONG class=x>Fett </STRONG>und <em>schr&auml;g</em></p><p><b>&nbsp;</b></p><p><b>&nbsp;</b></p><p>Ende</b></u>";
        let (t, marken) = html::mit_marken(h);
        assert_eq!(t, "Fett und schräg\n\nEnde");
        assert_eq!(marken[0], m(0..5, Fett));
        assert_eq!(marken.last(), Some(&m(9..16, Kursiv)));
        // Nie geschlossen gilt bis zum Schluss.
        assert_eq!(html::mit_marken("<b>ab"), ("ab".into(), vec![m(0..2, Fett)]));
        assert_eq!(html::mit_marken("<a title='<b>'>x</a>").0, html::als_text("<a title='<b>'>x</a>"));
    }

    #[test]
    fn listen() {
        let tun = |t: &str, w: Range<usize>| {
            let mut t = t.to_string();
            liste(&t.clone(), &w, Liste::Punkte).into_iter().for_each(|(o, n)| t.replace_range(o, &n));
            t
        };
        assert_eq!(tun("a\nb\n\nc\nd", 0..6), "• a\n• b\n\n• c\nd");
        assert_eq!(tun("• a\n• b", 0..9), "a\nb");
        assert_eq!(tun("• a\nb", 0..7), "• a\n• b");
        assert_eq!(tun("", 0..0), "• ");
        assert_eq!(tun("a\n", 2..2), "a\n• ");
        assert_eq!(tun("a\nb", 0..2), "• a\nb");
        assert_eq!(nach_umbruch("• a\n", 5), Some(Weiter::Punkt(6, "• ".into())));
        assert_eq!(nach_umbruch("x\n• \n", 6), Some(Weiter::Ende(2..7)));
        assert_eq!(nach_umbruch("x\n", 1), None);
        assert_eq!(nach_umbruch("\n• a", 0), None);
    }

    #[test]
    fn nummern() {
        let tun = |t: &str, w: Range<usize>, art: Liste| {
            let mut neu = t.to_string();
            liste(t, &w, art).into_iter().for_each(|(o, n)| neu.replace_range(o, &n));
            neu
        };
        assert_eq!(tun("a\nb\n\nc\nd", 0..6, Liste::Nummern), "1. a\n2. b\n\n3. c\nd");
        assert_eq!(tun("1. a\n2. b", 0..9, Liste::Nummern), "a\nb");
        // Von der einen Art zur anderen, und lückenhafte Nummern werden dabei richtig.
        assert_eq!(tun("• a\n• b", 0..9, Liste::Nummern), "1. a\n2. b");
        assert_eq!(tun("1. a\n2. b", 0..9, Liste::Punkte), "• a\n• b");
        assert_eq!(tun("1. a\nb\n7. c", 0..11, Liste::Nummern), "1. a\n2. b\n3. c");
        // Eine Zeile unter einer Liste gehört als Nächste dazu.
        assert_eq!(tun("4. a\nb", 5..5, Liste::Nummern), "4. a\n5. b");
        assert_eq!(tun("", 0..0, Liste::Nummern), "1. ");
        assert_eq!(nach_umbruch("9. a\n", 4), Some(Weiter::Punkt(5, "10. ".into())));
        assert_eq!(nach_umbruch("1. a\n2. \n", 8), Some(Weiter::Ende(5..9)));
        for t in ["2026. x\n", "01. x\n", "3.5 kg\n", "1.x\n", ". x\n"] {
            assert_eq!(nach_umbruch(t, t.len() - 1), None, "{t}");
        }
    }

    #[test]
    fn nummern_zaehlen_weiter() {
        let tun = |t: &str, ab, dazu| {
            let mut neu = t.to_string();
            weiterzaehlen(t, ab, dazu).into_iter().for_each(|(o, n)| neu.replace_range(o, &n));
            neu
        };
        // In der Mitte kam die 2 dazu, alles darunter rückt eins weiter. Auch über die 10 hinweg.
        assert_eq!(tun("1. a\n2. \n2. b\n3. c\n\n4. d", 8, 1), "1. a\n2. \n3. b\n4. c\n\n4. d");
        assert_eq!(tun("8. a\n8. b\n9. c\n10. d", 0, 1), "8. a\n9. b\n10. c\n11. d");
        // Die 2 ging weg.
        assert_eq!(tun("1. a\n3. c\n4. d", 3, -1), "1. a\n2. c\n3. d");
        // Was vorher nicht fortlaufend war, hat jemand so gewollt. Datumsangaben zum Beispiel.
        assert_eq!(tun("3. Januar\n9. März", 4, 1), "3. Januar\n9. März");
        assert_eq!(tun("Text\n2. b", 2, 1), "Text\n2. b");
    }

    #[test]
    fn farbe_und_groesse() {
        let rot = setzen(&[], 0..8, Rot, true);
        // Eine zweite Farbe löst die erste ab, die Größe bleibt.
        let marken = setzen(&setzen(&rot, 0..8, Gross, true), 4..8, Blau, true);
        assert_eq!(marken, vec![m(0..4, Rot), m(4..8, Blau), m(0..8, Gross)]);
        let h = als_html("Achtung!", &marken);
        assert!(h.starts_with(r#"<p><span style="color:#c00000"><span style="font-size:16pt">Acht</span></span>"#), "{h}");
        assert_eq!(html::mit_marken(&h), ("Achtung!".into(), marken));
        for s in STILE {
            assert_eq!(html::mit_marken(&als_html("ab", &[m(0..1, s)])).1, vec![m(0..1, s)]);
        }
        // Aus Outlook: Schwarz und die übliche Größe sind nichts Besonderes.
        let o = "<span style='font-size:11.0pt;color:black'>a <span style='COLOR: red'>b</span> c</span><font color=\"#0000ff\">d</font>";
        assert_eq!(html::mit_marken(o), ("a b cd".into(), vec![m(2..3, Rot), m(5..6, Blau)]));
        assert_eq!(Stil::aus_css("background-color:red;color:#444444;font-size:12px"), []);
    }

    #[test]
    fn bilder_im_text() {
        let h = als_html("Siehe [Bild 1.png] & [Plan.pdf]", &[]);
        let mit = bild_hinein(&h, "Bild 1.png", "cid:a@b", Some(2560), None).unwrap();
        assert_eq!(mit, r#"<p>Siehe <img src="cid:a@b" alt="Bild 1.png" width="900"> &amp; [Plan.pdf]</p>"#);
        assert_eq!(bild_hinein(&h, "Plan.pdf", "x", None, None), None);
        assert!(bild_hinein(&h, "Bild 1.png", "x", Some(2560), Some(120)).unwrap().contains(r#" width="120""#));
        assert_eq!(bild_hinein(&h, "Bild 2.png", "x", None, None), None);
        // Beim Weiterschreiben steht der Name wieder da, gezählt wie in `bilder_im_text`.
        let fertig = bild_hinein(&h, "Bild 1.png", "data:image/png;base64,QUJD", None, None).unwrap();
        assert_eq!(html::mit_marken(&fertig).0, "Siehe [Bild 1.png] & [Plan.pdf]");
        assert_eq!(png_breite(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\x0a\0"), Some(2560));
        assert_eq!(png_breite(b"GIF89a"), None);
    }
}
