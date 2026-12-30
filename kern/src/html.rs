//! HTML-Mails sind Daten von Fremden. Hier werden sie eingesperrt.

use crate::farbe::{Farbe, Rolle, css};
use crate::gestalt::{Link, Marke, STILE, Stil, ordnen};
use crate::tf;
use std::borrow::Cow;

/// Wie eine Mail im Original aussehen soll.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Blatt {
    /// Farben umrechnen. Aus heißt: so, wie der Absender sie wollte, auf Weiß.
    pub dunkel: bool,
    pub grund: Farbe,
    pub schrift: Farbe,
    pub link: Farbe,
    /// Bilder aus dem Netz laden, nur wenn jemand es für diese Mail verlangt.
    pub bilder: bool,
}

/// Was die Seite darf. Geht als Kopfzeile mit und steht noch einmal in ihr selbst.
pub fn regeln(bilder: bool) -> String {
    let netz = if bilder { " https:; upgrade-insecure-requests" } else { "" };
    format!("default-src 'none'; style-src 'unsafe-inline'; form-action 'none'; base-uri 'none'; img-src data:{netz}")
}

/// Packt eine Mail in eine Seite, die nichts nachladen und nichts ausführen darf.
///
/// Das ist die zweite Sperre. Die erste setzt die Oberfläche: Skripte aus,
/// jede Anfrage ins Netz abgelehnt.
pub fn seite(mail: &str, b: &Blatt) -> String {
    // Bringt die Mail selbst Farben fürs Dunkle mit, gelten die.
    papier(&umbauen(mail, (b.dunkel && !eigenes_dunkel(mail)).then_some(b.grund)), b)
}

/// Die Seite um etwas, das schon `umbauen` hinter sich hat.
fn papier(innen: &str, b: &Blatt) -> String {
    let art = if b.dunkel { "dark" } else { "light" };
    let (grund, schrift, link) = (b.grund.text(), b.schrift.text(), b.link.text());
    format!(
        "<!DOCTYPE html><html><head><meta charset=\"utf-8\">\
         <meta http-equiv=\"Content-Security-Policy\" content=\"{}\">\
         <style>:root{{color-scheme:{art};background:{grund}}}\
         body{{margin:0;padding:8px 28px 24px;color:{schrift};background:{grund};overflow-wrap:break-word;\
         font:15px/1.35 'Segoe UI Variable Text','Segoe UI',sans-serif}}a{{color:{link}}}\
         table,div{{max-width:100%}}img{{max-width:100%;height:auto}}pre{{white-space:pre-wrap}}\
         ::-webkit-scrollbar{{width:12px;height:12px}}::-webkit-scrollbar-corner{{background:transparent}}\
         ::-webkit-scrollbar-thumb{{background:#8590b8aa;border-radius:6px;border:3px solid {grund}}}\
         </style></head><body>{innen}</body></html>",
        regeln(b.bilder)
    )
}

/// Dieser Teil der Seite gehört der Mail allein. Sie kann ihn nicht verlassen und nicht hinausmalen: Was sie an Tags
/// schließt oder umgestaltet, gilt nur darin, und die Hülle schneidet oben ab. Nach rechts darf sie ragen, dann druckt
/// der Browser alles kleiner.
fn eingesperrt(mail: &str) -> String {
    let mut innen = String::with_capacity(mail.len());
    let mut rest = mail;
    // `body` gibt es darin nicht, seine Schrift soll trotzdem gelten.
    while let Some(i) = rest.find('<') {
        let ab = &rest[i + 1..];
        let zu = usize::from(ab.starts_with('/'));
        let ist = |name: &str| ab.get(zu..zu + name.len()).is_some_and(|n| n.eq_ignore_ascii_case(name));
        let (name, neu) = match () {
            () if ist("template") => (8, "x-template"),
            () if ist("body") => (4, "div"),
            () => (0, ""),
        };
        innen.push_str(&rest[..i + 1 + zu]);
        innen.push_str(neu);
        rest = &ab[zu + name..];
    }
    innen.push_str(rest);
    format!(
        "<div style=\"all:initial!important;display:flow-root!important;position:relative!important;\
         overflow:visible clip!important;transform:translate(0)!important\"><div><template shadowrootmode=\"closed\">\
         <style>:host{{color:#10162E;font:15px/1.35 'Segoe UI Variable Text','Segoe UI',sans-serif;overflow-wrap:break-word}}\
         a{{color:#2337A6}}table,div{{max-width:100%}}img{{max-width:100%;height:auto}}pre{{white-space:pre-wrap}}</style>\
         {innen}</template></div></div>"
    )
}

/// Die Mail zum Drucken: dunkel auf Weiß, darüber, von wem sie ist und an wen sie ging.
pub fn druckseite(betreff: &str, zeilen: &[(&str, String)], mail: &str, bilder: bool) -> String {
    let sicher = |t: &str| t.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    let fest = |mehr: &str| {
        let alles = format!(
            "all:initial;display:block;visibility:visible;position:relative;z-index:2147483647;color:#10162E;\
             background:#FFFFFF;font-family:'Segoe UI',sans-serif;font-size:15px;line-height:1.35;{mehr}"
        );
        let alles = alles.trim_end_matches(';').replace(';', "!important;");
        format!("style=\"{alles}!important\"")
    };
    let zeile = |(n, t): &(&str, String)| format!("<div {}>{n}: {}</div>", fest(""), sicher(t));
    let zeilen: String = zeilen.iter().filter(|(_, t)| !t.is_empty()).map(zeile).collect();
    let kopf = format!(
        "<div {}><div {}>{}</div>{zeilen}</div>",
        fest("border-bottom:1px solid #8590b8;padding-bottom:12px;margin-bottom:16px"),
        fest("font-size:22px;font-weight:600;margin-bottom:8px"),
        sicher(betreff)
    );
    let hell =
        Blatt { dunkel: false, grund: Farbe::hex(0xFFFFFF), schrift: Farbe::hex(0x10162E), link: Farbe::hex(0x2337A6), bilder };
    papier(&format!("{kopf}{}", eingesperrt(&umbauen(mail, None))), &hell)
}

/// Setzt die Mail fürs Dunkle selbst Farben? Viele tauschen dort nur das Logo aus.
pub fn eigenes_dunkel(html: &str) -> bool {
    let klein = html.to_ascii_lowercase();
    // Mehr als ein paar Abfragen hat keine echte Mail, und jede soll nur kurz aufhalten.
    klein.match_indices("prefers-color-scheme").take(50).any(|(i, _)| {
        let davor = &klein[klein.floor_char_boundary(i.saturating_sub(200))..i];
        let Some((_, abfrage)) = davor.rsplit_once("@media") else { return false };
        let danach = anfang(&klein[i..], 20_000);
        let Some((bedingung, block)) = danach.split_once('{') else { return false };
        if abfrage.contains(['{', '}']) || !bedingung.contains("dark") {
            return false;
        }
        let mut tief = 1;
        let ende = block.find(|c| {
            tief += i32::from(c == '{') - i32::from(c == '}');
            tief == 0
        });
        let block = &block[..ende.unwrap_or(block.len())];
        ["color", "background", "background-color"].iter().any(|n| {
            block.match_indices(n).any(|(i, _)| {
                let allein = !block[..i].ends_with(|c: char| c == '-' || c.is_alphanumeric());
                allein && block[i + n.len()..].trim_start().starts_with(':')
            })
        })
    })
}

/// Bilder außerhalb von Tabellen, vom Anfang bis zum Ende der Marke. Sie werden von selbst schmaler.
fn freie_bilder(html: &str) -> Vec<(usize, usize)> {
    let mut tief = 0usize;
    let frei = marken(html).filter_map(|(von, name, ende)| {
        match name.as_str() {
            "table" => tief += 1,
            "/table" => tief = tief.saturating_sub(1),
            _ => {}
        }
        (name == "img" && tief == 0).then_some((von, ende))
    });
    frei.collect()
}

/// Die größte feste Breite in der Mail, in Pixeln. Rundmails sind oft auf 600 festgelegt.
pub fn breite(html: &str) -> Option<f32> {
    let klein = html.to_ascii_lowercase();
    let mut bilder = freie_bilder(&klein).into_iter().peekable();
    let zahlen = klein.match_indices("width").filter_map(|(i, _)| {
        while bilder.next_if(|b| b.1 <= i).is_some() {}
        if bilder.peek().is_some_and(|b| b.0 < i) {
            return None;
        }
        // `max-width` macht nichts breiter, und `border-width` ist etwas anderes.
        let davor = &klein[..i];
        if davor.ends_with(|c: char| c.is_alphanumeric()) || (davor.ends_with('-') && !davor.ends_with("min-")) {
            return None;
        }
        let r = klein[i + 5..].trim_start();
        let css = r.starts_with(':');
        let r = r.strip_prefix([':', '='])?.trim_start_matches([' ', '"', '\'']);
        let ende = r.find(|c: char| !c.is_ascii_digit() && c != '.').unwrap_or(r.len());
        let einheit = &r[ende..];
        if einheit.starts_with('%') || (css && !einheit.starts_with("px")) {
            return None;
        }
        r[..ende].parse::<f32>().ok()
    });
    // In Abfragen wie `@media (min-width: …)` steht nichts, was die Mail breit macht.
    zahlen.filter(|b| (320. ..=1200.).contains(b)).reduce(f32::max)
}

/// Will die Mail Bilder aus dem Netz holen?
pub fn bilder_im_netz(html: &str) -> bool {
    let klein = html.to_ascii_lowercase();
    klein.match_indices("//").any(|(i, _)| {
        let davor = klein[..i].trim_end_matches("https:").trim_end_matches("http:").trim_end_matches(['"', '\'', ' ']);
        let davor = davor.trim_end_matches("&quot;");
        davor.ends_with("url(") || ["src=", "srcset=", "background="].iter().any(|n| davor.ends_with(n))
    })
}

/// Höchstens so viele Byte vom Anfang. Wer von jeder Stelle bis zum Ende sucht, hängt bei großen Mails.
fn anfang(t: &str, byte: usize) -> &str {
    &t[..t.floor_char_boundary(byte)]
}

/// Die Kennungen der Bilder, die als Anhang in der Mail stecken.
pub fn cids(html: &str) -> Vec<String> {
    let mut aus: Vec<String> = cid_stellen(html).map(|(_, c)| entprozent(c)).collect();
    aus.sort_by(|a, b| b.len().cmp(&a.len()).then_with(|| a.cmp(b)));
    aus.dedup();
    aus
}

/// Wo ein `cid:` beginnt und was dahinter steht, so wie es dasteht.
fn cid_stellen(html: &str) -> impl Iterator<Item = (usize, &str)> {
    html.match_indices(':').filter_map(move |(i, _)| {
        let von = i.checked_sub(3).filter(|v| html.as_bytes()[*v..i].eq_ignore_ascii_case(b"cid"))?;
        let r = anfang(&html[i + 1..], 300);
        // Ohne Ende ist es keine Kennung.
        let sonst = if i + 1 + r.len() == html.len() { r.len() } else { 0 };
        let c = &r[..r.find(['"', '\'', ')', '>', '<', ' ', '&']).unwrap_or(sonst)];
        (!c.is_empty()).then_some((von, c))
    })
}

/// Setzt die Bilder aus den Anhängen in den Text. Dasselbe Bild kann tausendmal darin stehen, darum wächst er
/// höchstens um `platz` Byte. Zurück kommen auch die Kennungen, die wirklich überall eingesetzt sind.
pub fn bilder_einsetzen(html: &str, bilder: &[(String, String)], mut platz: usize) -> (String, Vec<String>) {
    let (mut aus, mut bis) = (String::with_capacity(html.len()), 0);
    let (mut da, mut fehlt) = (vec![], vec![]);
    for (von, roh) in cid_stellen(html) {
        // `cid:cid:a` sind zwei Stellen ineinander.
        if von < bis {
            continue;
        }
        let cid = entprozent(roh);
        let Some((_, daten)) = bilder.iter().find(|(c, _)| *c == cid) else { continue };
        if daten.len() > platz {
            fehlt.push(cid);
            continue;
        }
        platz -= daten.len();
        aus.push_str(&html[bis..von]);
        aus.push_str(daten);
        bis = von + 4 + roh.len();
        if !da.contains(&cid) {
            da.push(cid);
        }
    }
    aus.push_str(&html[bis..]);
    da.retain(|c| !fehlt.contains(c));
    (aus, da)
}

/// Die Bilder, die schon im Text stecken: Art und Base64. Beim Weiterschreiben werden daraus Anhänge.
pub fn bilder_im_text(html: &str) -> Vec<(&str, &str)> {
    let mut aus: Vec<(&str, &str)> = vec![];
    let mut ab = 0;
    while let Some(i) = html[ab..].find("data:image/").map(|i| ab + i) {
        let ende = html[i..].find(['"', '\'', ')', '>', '<', ' ']).map_or(html.len(), |e| i + e);
        if let Some(b) = eingebettetes_bild(&html[i..ende]).filter(|b| !aus.contains(b)) {
            aus.push(b);
        }
        ab = ende;
    }
    aus
}

/// `%40` wird zu `@`.
pub fn entprozent(t: &str) -> String {
    let b = t.as_bytes();
    let (mut aus, mut i) = (Vec::with_capacity(b.len()), 0);
    while i < b.len() {
        let hex = (b[i] == b'%').then(|| t.get(i + 1..i + 3)).flatten().filter(|h| h.bytes().all(|c| c.is_ascii_hexdigit()));
        match hex.and_then(|h| u8::from_str_radix(h, 16).ok()) {
            Some(z) => {
                aus.push(z);
                i += 3;
            }
            None => {
                aus.push(b[i]);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&aus).into_owned()
}

/// Was ein `mailto:` vorgibt. Anhänge und Bcc nie: Die sähe man leicht nicht.
#[derive(Debug, Default, PartialEq)]
pub struct Mailto {
    pub an: String,
    pub cc: String,
    pub betreff: String,
    pub text: String,
}

pub fn mailto(ziel: &str) -> Option<Mailto> {
    let art = ziel.get(..7)?;
    if !art.eq_ignore_ascii_case("mailto:") {
        return None;
    }
    let (an, rest) = ziel[7..].split_once('?').unwrap_or((&ziel[7..], ""));
    let zeile = |t: &str| entprozent(t).chars().filter(|c| !c.is_control()).collect::<String>();
    let mut m = Mailto { an: zeile(an).replace(',', "; "), ..Mailto::default() };
    for (name, wert) in rest.split('&').filter_map(|t| t.split_once('=')) {
        match name.to_ascii_lowercase().as_str() {
            "cc" => m.cc = zeile(wert).replace(',', "; "),
            "subject" => m.betreff = zeile(wert),
            "body" => {
                let t = entprozent(wert).replace("\r\n", "\n");
                m.text = t.chars().filter(|c| !c.is_control() || *c == '\n').collect();
            }
            _ => {}
        }
    }
    Some(m)
}

/// Der Wert eines Attributs, so gelesen wie im Browser: `data-href` ist nicht `href`.
fn attribut<'a>(marke: &'a str, name: &str) -> Option<&'a str> {
    let leer = |c: char| c.is_ascii_whitespace() || c == '/';
    let mut r = &marke[marke.find(|c| leer(c) || c == '>')?..];
    loop {
        r = r.trim_start_matches(leer);
        if r.is_empty() || r.starts_with('>') {
            return None;
        }
        // Ein `=` ganz vorn gehört zum Namen.
        let ab = usize::from(r.starts_with('='));
        let n = r[ab..].find(|c| leer(c) || c == '=' || c == '>').map_or(r.len(), |n| ab + n);
        let gemeint = r[..n].eq_ignore_ascii_case(name);
        let nach = r[n..].trim_start();
        let Some(w) = nach.strip_prefix('=').map(str::trim_start) else {
            if gemeint {
                return None;
            }
            r = &r[n..];
            continue;
        };
        let (wert, rest) = match w.chars().next() {
            Some(q @ ('"' | '\'')) => w[1..].split_once(q).unwrap_or((&w[1..], "")),
            _ => w.split_at(w.find(|c: char| c.is_ascii_whitespace() || c == '>').unwrap_or(w.len())),
        };
        if gemeint {
            return Some(wert);
        }
        r = rest;
    }
}

/// Lässt weg, was in einer Mail nichts zu suchen hat, und rechnet die Farben um, wenn `dunkel`
/// den Grund nennt.
///
/// Muss Marken genauso lesen wie der Browser. Sieht er eine, die hier als Text gilt, ist die Sperre offen.
/// `tests/kaputt.rs` prüft das mit einem zweiten, eigenen Leser.
fn umbauen(html: &str, dunkel: Option<Farbe>) -> String {
    let mut aus = String::with_capacity(html.len() + 256);
    let mut rest = html;
    while let Some(i) = rest.find('<') {
        aus.push_str(&rest[..i]);
        rest = &rest[i..];
        // Darin stehen Sonderwege für das alte Outlook.
        if rest.starts_with("<!--") {
            rest = rest.find("-->").map_or("", |e| &rest[e + 3..]);
            continue;
        }
        let nach = rest[1..].strip_prefix('/').unwrap_or(&rest[1..]);
        if !nach.starts_with(|c: char| c.is_ascii_alphabetic()) {
            if rest[1..].starts_with(['/', '!', '?']) {
                // Für den Browser ein Kommentar bis zum nächsten `>`, auch wenn es in Anführungszeichen steht.
                rest = rest.find('>').map_or("", |e| &rest[e + 1..]);
            } else {
                // Bliebe das Zeichen stehen, könnte es mit dem Text hinter einer entfernten Marke eine neue bilden.
                aus.push_str("&lt;");
                rest = &rest[1..];
            }
            continue;
        }
        let name = nach[..nach.find(namensende).unwrap_or(nach.len())].to_ascii_lowercase();
        let marke = &rest[..markenende(rest)];
        rest = &rest[marke.len()..];
        match name.as_str() {
            // Verweise im Kopf könnten schon vor jedem Bild eine Verbindung aufbauen.
            "link" | "meta" | "base" => {}
            // Für Rahmen und Filme baut WebView2 schon eine Verbindung auf, bevor es uns fragt.
            "iframe" | "frame" | "frameset" | "object" | "embed" | "applet" | "video" | "audio" | "source" | "track" => {}
            // Darin liest der Browser nach anderen Regeln, dort ließe sich etwas an uns vorbeischmuggeln.
            "svg" | "math" | "textarea" | "xmp" | "plaintext" | "noembed" | "noframes" | "noscript" | "template" => {}
            "script" | "style" | "title" if !marke.starts_with("</") => {
                let ende = finde_klein(rest, &format!("</{name}")).unwrap_or(rest.len());
                if name == "style" {
                    // In CSS hat `<` nichts verloren, außer als alter Kommentar um alles herum.
                    let regeln = rest[..ende].replace("<!--", "").replace('<', "\\3c ");
                    aus.push_str(marke);
                    match dunkel {
                        Some(g) => aus.push_str(&css(&regeln, g)),
                        None => aus.push_str(&regeln),
                    }
                    aus.push_str("</style>");
                }
                rest = &rest[ende..];
            }
            "script" | "style" | "title" => {}
            _ => match dunkel {
                Some(g) => marke_dunkel(marke, g, &mut aus),
                None => aus.push_str(marke),
            },
        }
    }
    aus.push_str(rest);
    aus
}

fn namensende(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r' | '\x0C' | '/' | '>')
}

/// Alle Links mit ihrem Ziel und dem Text, den man sieht.
pub fn links(html: &str) -> Vec<(String, String)> {
    let mut aus = vec![];
    let mut rest = html;
    let mut kraft = 8_000_000;
    while let Some(i) = finde_klein(rest, "<a") {
        rest = &rest[i..];
        let marke = &rest[..markenende(rest)];
        rest = &rest[marke.len()..];
        // Auch `<abbr` beginnt so.
        if !marke[2..].starts_with(|c: char| c.is_ascii_whitespace() || c == '/') {
            continue;
        }
        let Some(ziel) = attribut(marke, "href") else { continue };
        // Mit viel Füllung davor ließe sich der Text sonst verstecken. Nicht unbegrenzt, sonst hängen große Mails.
        let (text, bis) = linktext(anfang(rest, if kraft > 0 { 100_000 } else { 2000 }));
        kraft -= bis as isize;
        aus.push((als_text(ziel).trim().to_string(), als_text(&text).trim().to_string()));
    }
    aus
}

/// Was man von einem Link sieht, und wie weit er reicht. Zerteilte Wörter wie `www.<b>bank</b>.example` kommen am Stück.
fn linktext(html: &str) -> (String, usize) {
    let (mut text, mut t) = (String::new(), html);
    // In einer Tabelle darin darf ein zweiter Link stehen, ohne dass der erste endet.
    let mut zellen = 0;
    let bis = |t: &str, ende: &str| t.find(ende).map_or(t.len(), |e| e + ende.len());
    // Mehr als das liest niemand, und beurteilt wird nur der Anfang.
    while text.len() < 2000
        && let Some(i) = t.find('<')
    {
        text.push_str(&t[..i]);
        t = &t[i..];
        let name = t[1..].trim_start_matches('/');
        if !name.starts_with(|c: char| c.is_ascii_alphabetic()) {
            t = match () {
                () if t.starts_with("<!-->") => &t[5..],
                () if t.starts_with("<!--") => &t[bis(t, "-->")..],
                () if t.starts_with("<!") || t.starts_with("<?") || t.starts_with("</") => &t[bis(t, ">")..],
                () => {
                    text.push_str("&lt;");
                    &t[1..]
                }
            };
            continue;
        }
        let name = name[..name.find(namensende).unwrap_or(name.len())].to_ascii_lowercase();
        let (zu, marke) = (t.starts_with("</"), markenende(t));
        match name.as_str() {
            "a" if zellen == 0 => return (text, html.len() - t.len()),
            "td" | "th" | "caption" | "object" | "marquee" => zellen = if zu { zellen - 1 } else { zellen + 1 }.max(0),
            "style" | "script" | "title" if !zu => {
                t = &t[marke..];
                t = &t[finde_klein(t, &format!("</{name}")).unwrap_or(t.len())..];
                continue;
            }
            _ => {}
        }
        t = &t[marke..];
    }
    if text.len() < 2000 {
        text.push_str(t);
    }
    (text, html.len() - t.len())
}

fn finde_klein(t: &str, was: &str) -> Option<usize> {
    t.as_bytes().windows(was.len()).position(|w| w.eq_ignore_ascii_case(was.as_bytes()))
}

/// Wo die Marke am Anfang von `t` aufhört. Ein `>` in einem Wert mit Anführungszeichen zählt nicht.
/// Die Schritte sind die aus dem HTML-Standard, damit der Browser dasselbe Ende findet.
fn markenende(t: &str) -> usize {
    #[derive(Clone, Copy)]
    enum Ort {
        Marke,
        VorName,
        Name,
        NachName,
        VorWert,
        Wert,
        Zitat(char),
    }
    let mut ort = Ort::Marke;
    for (i, c) in t.char_indices().skip(1) {
        let leer = c != '/' && c != '>' && namensende(c);
        ort = match (ort, c) {
            (Ort::Zitat(q), _) if c == q => Ort::VorName,
            (Ort::Zitat(_), _) => ort,
            (_, '>') => return i + 1,
            (Ort::VorWert, '"' | '\'') => Ort::Zitat(c),
            (Ort::VorWert, _) if leer => ort,
            (Ort::VorWert, _) => Ort::Wert,
            (Ort::Wert, _) if leer => Ort::VorName,
            (Ort::Wert, _) => ort,
            // Der Schrägstrich von `</a` gehört noch zum Anfang.
            (Ort::Marke, '/') if i == 1 => ort,
            (Ort::Marke, _) if !leer && c != '/' => ort,
            (_, '/') => Ort::VorName,
            (Ort::Name | Ort::NachName, '=') => Ort::VorWert,
            (Ort::Name | Ort::NachName, _) if leer => Ort::NachName,
            (Ort::Marke | Ort::VorName, _) if leer => Ort::VorName,
            _ => Ort::Name,
        };
    }
    t.len()
}

fn marke_dunkel(marke: &str, grund: Farbe, aus: &mut String) {
    let b = marke.as_bytes();
    let (mut i, mut bis) = (1, 0);
    while i < b.len() {
        if b[i] != b'=' {
            i += 1;
            continue;
        }
        let links = marke[..i].trim_end();
        let name =
            &links[links.rfind(|c: char| c.is_ascii_whitespace() || c == '"' || c == '\'' || c == '/').map_or(0, |n| n + 1)..];
        let mut von = i + 1;
        while b.get(von).is_some_and(|c| c.is_ascii_whitespace()) {
            von += 1;
        }
        let ende = match b.get(von) {
            Some(q @ (b'"' | b'\'')) => {
                von += 1;
                b[von..].iter().position(|c| c == q).map_or(b.len(), |n| von + n)
            }
            _ => b[von.min(b.len())..].iter().position(|c| c.is_ascii_whitespace() || *c == b'>').map_or(b.len(), |n| von + n),
        };
        let von = von.min(ende);
        let wert = &marke[von..ende];
        let farbe = |r: Rolle| {
            let w = wert.trim();
            let f = Farbe::lesen(w).or_else(|| Farbe::lesen(&format!("#{w}")))?;
            Some(f.dunkel(r, grund).text())
        };
        let neu = match name.to_ascii_lowercase().as_str() {
            "style" => Some(css(wert, grund)),
            "bgcolor" => farbe(Rolle::Flaeche),
            "color" | "text" | "link" | "vlink" | "alink" => farbe(Rolle::Schrift),
            "bordercolor" => farbe(Rolle::Rand),
            _ => None,
        };
        if let Some(neu) = neu {
            aus.push_str(&marke[bis..von]);
            aus.push_str(&neu);
            bis = ende;
        }
        i = ende + 1;
    }
    aus.push_str(&marke[bis..]);
}

/// Nur Bilder, die in der Mail selbst stecken, dürfen gezeigt werden.
/// Liefert die Art und den Base64-Teil.
pub fn eingebettetes_bild(adresse: &str) -> Option<(&str, &str)> {
    let (kopf, daten) = adresse.strip_prefix("data:image/")?.split_once(',')?;
    Some((kopf.strip_suffix(";base64")?, daten))
}

/// Für die einfache Ansicht: löst Tabellen auf, die nur der Anordnung dienen.
///
/// Newsletter stecken in verschachtelten Tabellen. Echte Tabellen, erkennbar an
/// Kopfzellen, bleiben. Sicherheit hängt nicht hieran, nur das Aussehen.
pub fn vereinfachen(html: &str) -> String {
    // Erst alle Tabellen finden: Hat sie eigene Kopfzellen?
    let mut echte = vec![];
    let mut offen: Vec<usize> = vec![];
    for (_, name, _) in marken(html) {
        match name.as_str() {
            "table" => {
                offen.push(echte.len());
                echte.push(false);
            }
            "/table" => {
                offen.pop();
            }
            "th" => {
                if let Some(&t) = offen.last() {
                    echte[t] = true;
                }
            }
            _ => {}
        }
    }
    let (mut aus, mut bis, mut nummer) = (String::with_capacity(html.len()), 0, 0);
    let mut tiefe = Tiefe::default();
    let mut titel = false;
    // Wo zuletzt eine Zelle anfing.
    let mut zelle = 0;
    for (von, name, ende) in marken(html) {
        // Der Titel der Seite steht nie im Text.
        if titel || name == "title" {
            if von >= bis {
                if !titel {
                    aus.push_str(&html[bis..von]);
                }
                titel = name != "/title";
                bis = ende;
            }
            continue;
        }
        if name == "table" {
            offen.push(nummer);
            nummer += 1;
        }
        let nur_anordnung = offen.last().is_some_and(|&t| !echte[t]);
        if name == "/table" {
            offen.pop();
        }
        // Eine leere Zelle ließe die Anzeige aus, und alles danach rückte in die falsche Spalte.
        if von >= bis
            && ["/td", "/th"].contains(&name.as_str())
            && !nur_anordnung
            && html.get(zelle..von).is_some_and(|z| z.trim().is_empty())
        {
            aus.push_str(&html[bis..von]);
            aus.push_str("&nbsp;");
            bis = von;
        }
        if von >= bis && ["td", "th"].contains(&name.as_str()) {
            zelle = ende;
        }
        let ersatz = match name.trim_start_matches('/') {
            // Beides kennt die Anzeige nicht: Absätze liefen zusammen, die Summe fehlte.
            "center" => match (name.starts_with('/'), tiefe.bleibt(if name.starts_with('/') { "/div" } else { "div" })) {
                (true, true) => "</div>",
                (false, true) => "<div align=center>",
                _ => "",
            },
            "tfoot" if !nur_anordnung => match (tiefe.bleibt(&name), name.starts_with('/')) {
                (true, true) => "</tbody>",
                (true, false) => "<tbody>",
                _ => "",
            },
            "table" | "tr" | "tbody" | "thead" | "tfoot" if nur_anordnung => "",
            "td" if nur_anordnung => {
                match (name.starts_with('/'), tiefe.bleibt(if name.starts_with('/') { "/div" } else { "div" })) {
                    (true, true) => "</div>",
                    (false, true) => "<div>",
                    _ => "",
                }
            }
            // Ein `<` mitten in einer Marke ist keine neue.
            _ if von < bis || tiefe.bleibt(&name) => continue,
            _ => "",
        };
        if von < bis {
            continue;
        }
        aus.push_str(&html[bis..von]);
        aus.push_str(ersatz);
        bis = ende;
    }
    aus.push_str(&html[bis..]);
    aus
}

/// Kommentare und Angaben wie `<!DOCTYPE>` stehen nicht im Text, auch was Outlook für sich darin versteckt.
fn ohne_kommentare(html: &str) -> Cow<'_, str> {
    if !html.contains("<!") && !html.contains("<?") {
        return Cow::Borrowed(html);
    }
    let (mut aus, mut rest) = (String::with_capacity(html.len()), html);
    // Fehlt das Ende einmal, fehlt es auch allen weiteren.
    let mut offen = true;
    let mut zu = true;
    while let Some(i) = rest.as_bytes().windows(2).position(|w| w == b"<!" || w == b"<?") {
        aus.push_str(&rest[..i]);
        rest = &rest[i..];
        let ende = match rest.strip_prefix("<!--") {
            Some(r) if offen => {
                let e = r.find("-->").map(|e| e + 7);
                offen = e.is_some();
                e.unwrap_or(4)
            }
            Some(_) => 4,
            None if rest[2..].starts_with(|c: char| c.is_ascii_alphabetic() || c == '[') => {
                let e = zu.then(|| rest.find('>')).flatten();
                zu = e.is_some();
                e.map_or(2, |e| e + 1)
            }
            None => {
                aus.push_str("&lt;");
                rest = &rest[1..];
                continue;
            }
        };
        rest = &rest[ende..];
    }
    aus.push_str(rest);
    Cow::Owned(aus)
}

/// Ein Umbruch im Quelltext ist nur ein Leerzeichen, Word bricht mitten im Satz um. Nur `<pre>` meint es so.
fn glatt(html: &str) -> Cow<'_, str> {
    if !html.contains('<') || !html.contains(['\r', '\n']) {
        return Cow::Borrowed(html);
    }
    let (mut aus, mut bis, mut pre) = (String::with_capacity(html.len()), 0, 0usize);
    let mut dazu = |t: &str, pre: usize| match pre {
        0 => aus.extend(t.chars().map(|c| if matches!(c, '\r' | '\n') { ' ' } else { c })),
        _ => aus.push_str(t),
    };
    for (von, name, ende) in marken(html) {
        if von < bis {
            continue;
        }
        dazu(&html[bis..von], pre);
        dazu(&html[von..ende], 1);
        match name.as_str() {
            "pre" => pre += 1,
            "/pre" => pre = pre.saturating_sub(1),
            _ => {}
        }
        bis = ende;
    }
    dazu(&html[bis..], pre);
    Cow::Owned(aus)
}

/// Nur der Text, für Antworten. Skripte und Stile fallen weg.
pub fn als_text(html: &str) -> String {
    text_aus(&glatt(&ohne_kommentare(html)))
}

fn text_aus(html: &str) -> String {
    let html = &*ohne_kommentare(html);
    let (mut aus, mut bis, mut stumm) = (String::new(), 0, None::<String>);
    // Je offener Liste die nächste Nummer. Punkte haben keine.
    let mut listen: Vec<Option<i64>> = vec![];
    for (von, name, ende) in marken(html) {
        if let Some(n) = &stumm {
            // Im Skript zählt nur sein Ende.
            if name.strip_prefix('/') == Some(n) {
                (stumm, bis) = (None, ende);
            }
            continue;
        }
        // Ein `<` mitten in einer Marke oder allein im Text ist keine neue.
        if von < bis || name.is_empty() {
            continue;
        }
        aus.push_str(&html[bis..von]);
        match name.as_str() {
            "ol" => listen.push(Some(attribut(&html[von..ende], "start").and_then(|n| n.trim().parse().ok()).unwrap_or(1))),
            "ul" | "menu" | "dir" => listen.push(None),
            "/ol" | "/ul" | "/menu" | "/dir" => drop(listen.pop()),
            _ => {}
        }
        match name.trim_start_matches('/') {
            n @ ("script" | "style" | "title") if !name.starts_with('/') => stumm = Some(n.to_string()),
            "li" => {
                // Punkte stehen dicht untereinander, egal wie der Quelltext umbricht.
                if !name.starts_with('/') {
                    aus.truncate(aus.trim_end().len());
                    match listen.last_mut() {
                        Some(Some(n)) => {
                            aus.push_str(&format!("\n{n}. "));
                            *n = n.saturating_add(1);
                        }
                        _ => aus.push_str("\n• "),
                    }
                }
            }
            "td" | "th" => aus.push(' '),
            "br" | "hr" | "address" => aus.push('\n'),
            n if in_liste(BLOCK, n) && !["tbody", "thead", "tfoot"].contains(&n) => aus.push('\n'),
            _ => {}
        }
        bis = ende;
    }
    if stumm.is_none() {
        aus.push_str(&html[bis..]);
    }
    let aus = zeichen_lesen(&aus);
    // Leerraum im Quelltext zählt nicht, und höchstens eine leere Zeile bleibt.
    let (mut fertig, mut war_leer) = (String::new(), true);
    for zeile in aus.lines().map(|z| z.split_whitespace().collect::<Vec<_>>().join(" ")) {
        let leer = zeile.chars().all(|c| matches!(c, ' ' | FEST | LEER) || STELLEN.contains(&c) || fuer_link(c));
        let gewollt = zeile.contains(LEER);
        if leer {
            fertig.extend(zeile.chars().filter(|c| !matches!(*c, ' ' | FEST | LEER)));
        } else {
            fertig.push_str(&zeile);
        }
        if gewollt || !(leer && war_leer) {
            fertig.push('\n');
        }
        war_leer = leer && !gewollt;
    }
    fertig.trim_end().to_string()
}

/// Steht in `mit_marken` kurz für ein festes Leerzeichen: Einrückungen bleiben beim Weiterschreiben.
const FEST: char = '\u{E017}';
/// Eine leere Zeile, die jemand in der App so geschrieben hat. Die aus Outlook hat eine Klasse und zählt hier nicht.
const LEER: char = '\u{E018}';
/// So beginnt ein Absatz, der zu Exchange geht. Ohne Abstand klebten sie in Outlook aneinander.
pub const ABSATZ: &str = r#"<p style="margin:0 0 11pt 0">"#;
/// Trennt darin die Zellen einer echten Tabelle.
const ZELLE: char = '\u{E016}';
/// Anfang und Ende jedes Stils, in der Reihenfolge von `STILE`.
const STELLEN: [char; 2 * STILE.len()] = {
    let mut aus = ['\0'; 2 * STILE.len()];
    let mut i = 0;
    while i < aus.len() {
        aus[i] = char::from_u32(0xE020 + i as u32).unwrap();
        i += 1;
    }
    aus
};

/// Wie ein Bild im Schreibfeld heißt, das im Text steckt. `n` zählt ab null wie in `bilder_im_text`.
pub fn bildname(n: usize, art: &str) -> String {
    tf!("Bild {}.{art}", n + 1; art)
}

/// Eine Mail zum Weiterschreiben.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Gelesen {
    pub text: String,
    pub marken: Vec<Marke>,
    pub links: Vec<Link>,
    /// Wie breit ein Bild gezeigt wird, wo die Mail es sagt. Mit dem Namen, der im Text steht.
    pub breiten: Vec<(String, u32)>,
}

/// Wie `als_text`, dazu was fett, farbig oder größer ist. Von Bildern bleibt der Name, hinter Links steht das Ziel.
pub fn mit_marken(html: &str) -> (String, Vec<Marke>) {
    let g = gelesen(html, false, &bildname);
    (g.text, g.marken)
}

/// Dasselbe, aber Links bleiben hinter ihren Wörtern.
pub fn lesen(html: &str) -> Gelesen {
    gelesen(html, true, &bildname)
}

/// Hier endet ein Link. Vorn steht `LINKS` mit seiner Nummer.
const LINK_ZU: char = '\u{E014}';
const LINKS: std::ops::RangeInclusive<char> = '\u{F0000}'..='\u{FFFFD}';

fn fuer_link(c: char) -> bool {
    c == LINK_ZU || LINKS.contains(&c)
}

/// Punkte wie `150`, `150px` oder `112.5pt`. Prozente sagen hier nichts.
fn punktbreite(marke: &str) -> Option<u32> {
    let css = attribut(marke, "style").into_iter().flat_map(|s| s.split(';')).filter_map(|a| a.split_once(':'));
    let mut werte = css.filter(|(n, _)| n.trim().eq_ignore_ascii_case("width")).map(|(_, w)| w).chain(attribut(marke, "width"));
    werte.find_map(|w| {
        let w = w.trim().to_ascii_lowercase();
        let (zahl, mal) = w.strip_suffix("pt").map_or((w.strip_suffix("px").unwrap_or(&w), 1.), |z| (z, 4. / 3.));
        zahl.trim().parse::<f32>().ok().map(|z| (z * mal).round()).filter(|b| (1. ..=2000.).contains(b)).map(|b| b as u32)
    })
}

/// Jeder Absatz wird zu einer Zeile. Signaturen aus Outlook haben keinen Abstand dazwischen.
pub(crate) fn absatz_als_zeile(html: &str) -> String {
    let (mut aus, mut bis) = (String::with_capacity(html.len()), 0);
    for (von, name, ende) in marken(html) {
        let neu = match name.as_str() {
            "p" | "div" => "",
            "/p" | "/div" => "<br>",
            _ => continue,
        };
        if von >= bis {
            aus.push_str(&html[bis..von]);
            aus.push_str(neu);
            bis = ende;
        }
    }
    aus + &html[bis..]
}

/// Gibt jedem Bild eine andere Quelle, wenn `neu` eine nennt.
pub(crate) fn bildquellen(html: &str, mut neu: impl FnMut(&str) -> Option<String>) -> String {
    let (mut aus, mut bis) = (String::with_capacity(html.len()), 0);
    for (von, name, ende) in marken(html) {
        if name != "img" || von < bis {
            continue;
        }
        let marke = &html[von..ende];
        let Some(q) = attribut(marke, "src").and_then(|q| neu(&zeichen_lesen(q))) else { continue };
        aus.push_str(&html[bis..von]);
        let breit = punktbreite(marke).map_or(String::new(), |b| format!(r#" width="{b}""#));
        aus.push_str(&format!(r#"<img src="{q}"{breit}>"#));
        bis = ende;
    }
    aus + &html[bis..]
}

pub(crate) fn gelesen(html: &str, eigene_links: bool, bildname: &dyn Fn(usize, &str) -> String) -> Gelesen {
    let html = glatt(&ohne_kommentare(html)).replace(STELLEN, "").replace([ZELLE, FEST, LEER], "").replace(fuer_link, "");
    let (mut ziele, mut breiten): (Vec<String>, Vec<(String, u32)>) = (vec![], vec![]);
    let html = ["&nbsp;", "&#160;", "&#xA0;", "&#xa0;", "\u{a0}"].iter().fold(html, |h, n| h.replace(n, "\u{E017}"));
    let html =
        html.replace(ABSATZ, "<p>").replace("<p>\u{E017}</p>", "<p>\u{E018}</p>").replace("<p>\u{E017}<br>", "<p>\u{E018}<br>");
    // Tabellen nur zur Anordnung haben keinen Rand. In einer echten steht, ob schon eine Zelle in der Zeile ist.
    let mut tabelle: Option<bool> = None;
    // Tabellen in einer Zelle ordnen nur an.
    let mut innen = 0;
    let (mut mit, mut bis, mut zuletzt) = (String::with_capacity(html.len()), 0, 0);
    let bilder = bilder_im_text(&html);
    // Was jedes offene `span` und `font` mitbrachte.
    let mut spannen: Vec<Vec<usize>> = vec![];
    // Wohin der offene Link führt und wo sein Text beginnt.
    let mut link: Option<(String, usize)> = None;
    for (von, name, ende) in marken(&html) {
        // Ein `<` mitten in einer Marke oder allein im Text ist keine neue.
        if von < zuletzt || name.is_empty() {
            continue;
        }
        zuletzt = ende;
        if name == "a" || name == "/a" {
            mit.push_str(&html[bis..von]);
            bis = ende;
            // Links trägt der Text selbst. Steht das Ziel nicht schon da, kommt es dahinter.
            if let Some((_, _)) = link.take_if(|_| eigene_links) {
                mit.push(LINK_ZU);
            }
            if let Some((ziel, ab)) = link.take() {
                let da = text_aus(&mit[ab..]);
                let kurz = |t: &str| {
                    let t = t.trim().to_lowercase();
                    let ohne = ["mailto:", "https://", "http://"].iter().find_map(|v| t.strip_prefix(v));
                    ohne.unwrap_or(&t).trim_end_matches('/').to_string()
                };
                if !da.trim().is_empty() && !kurz(&da).contains(&kurz(&zeichen_lesen(&ziel))) {
                    mit.push_str(&format!(" ({ziel})"));
                }
            }
            let ziel = attribut(&html[von..ende], "href").map(str::trim).filter(|_| name == "a");
            let netz = |z: &&str| ["http://", "https://", "mailto:"].iter().any(|n| z.to_ascii_lowercase().starts_with(n));
            if eigene_links {
                let ziel = ziel
                    .and_then(|z| crate::gestalt::ziel(&zeichen_lesen(z)).filter(|n| n.eq_ignore_ascii_case(&zeichen_lesen(z))));
                let nummer = char::from_u32(*LINKS.start() as u32 + ziele.len() as u32).filter(|c| LINKS.contains(c));
                if let Some((z, c)) = ziel.zip(nummer) {
                    mit.push(c);
                    link = Some((String::new(), 0));
                    ziele.push(z);
                }
                continue;
            }
            link = ziel.filter(netz).map(|z| (z.replace('<', "&lt;"), mit.len()));
            continue;
        }
        let zusatz = match name.as_str() {
            "span" | "font" => {
                let marke = &html[von..ende];
                let mut stile = Stil::aus_css(attribut(marke, "style").unwrap_or(""));
                if let Some(f) = attribut(marke, "color").filter(|_| name == "font") {
                    stile.extend(Stil::aus_css(&format!("color:{f}")));
                }
                let stellen: Vec<usize> = STILE.iter().enumerate().filter(|(_, s)| stile.contains(s)).map(|(i, _)| i).collect();
                let auf = stellen.iter().map(|i| STELLEN[2 * i]).collect();
                spannen.push(stellen);
                Some(auf)
            }
            "/span" | "/font" => Some(spannen.pop().unwrap_or_default().iter().map(|i| STELLEN[2 * i + 1]).collect()),
            "img" => attribut(&html[von..ende], "src")
                .and_then(|q| bilder_im_text(q).first().copied())
                .and_then(|b| bilder.iter().position(|a| *a == b))
                .map(|i| {
                    let name = bildname(i, bilder[i].0);
                    if let Some(b) = punktbreite(&html[von..ende]).filter(|_| !breiten.iter().any(|(n, _)| *n == name)) {
                        breiten.push((name.clone(), b));
                    }
                    crate::gestalt::platzhalter(&name)
                }),
            _ => None,
        };
        if let Some(neu) = zusatz {
            let davor = &html[bis..von];
            mit.push_str(&if tabelle.is_some() { davor.replace(['\r', '\n'], " ") } else { davor.into() });
            mit.push_str(&neu);
            bis = ende;
            continue;
        }
        let n = match name.trim_start_matches('/') {
            "b" | "strong" => 0,
            "i" | "em" => 2,
            "u" => 4,
            _ => {
                let marke = html[von..ende].to_ascii_lowercase();
                let echt = name == "table" && ["border=1", "border=\"1\"", "border='1'"].iter().any(|r| marke.contains(r));
                let neu: &str = match (name.as_str(), tabelle) {
                    ("table", Some(_)) => {
                        innen += 1;
                        " "
                    }
                    ("/table", Some(_)) if innen > 0 => {
                        innen -= 1;
                        " "
                    }
                    ("tr" | "/tr" | "td" | "/td" | "th" | "/th", Some(_)) if innen > 0 => " ",
                    ("table", None) if echt => "\n\n",
                    ("/table", Some(_)) => "\n\n",
                    ("tr", Some(_)) => "\n",
                    ("td" | "th", Some(true)) => "\u{E016}",
                    ("td" | "th" | "/td" | "/th" | "/tr" | "tbody" | "/tbody" | "thead" | "/thead", Some(_)) => "",
                    (
                        "p" | "/p" | "div" | "/div" | "br" | "ul" | "/ul" | "ol" | "/ol" | "li" | "/li" | "h1" | "/h1" | "h2"
                        | "/h2" | "h3" | "/h3",
                        Some(_),
                    ) => " ",
                    _ => continue,
                };
                let davor = &html[bis..von];
                // In einer Tabelle ist ein Umbruch im Quelltext kein neuer.
                mit.push_str(&if tabelle.is_some() { davor.replace(['\r', '\n'], " ") } else { davor.into() });
                mit.push_str(neu);
                tabelle = match name.as_str() {
                    _ if innen > 0 || neu == " " => tabelle,
                    "table" => Some(false),
                    "/table" => None,
                    "tr" => Some(false),
                    "td" | "th" => Some(true),
                    _ => tabelle,
                };
                bis = ende;
                continue;
            }
        };
        let davor = &html[bis..von];
        mit.push_str(&if tabelle.is_some() { davor.replace(['\r', '\n'], " ") } else { davor.into() });
        mit.push(STELLEN[n + usize::from(name.starts_with('/'))]);
        bis = ende;
    }
    mit.push_str(&html[bis..]);
    let (mut text, mut gefunden, mut offen) = (String::new(), vec![], [const { vec![] }; STILE.len()]);
    let roh = text_aus(&mit).replace(" \u{E016}", "\u{E016}").replace("\u{E016} ", "\u{E016}");
    // Leere Zellen halten nur ihr festes Leerzeichen fest.
    let roh = roh.replace("\u{E017}\u{E016}", "\u{E016}").replace("\u{E016}\u{E017}", "\u{E016}");
    let roh = roh.replace(ZELLE, "\t").replace(FEST, " ");
    let (mut links, mut link): (Vec<Link>, Option<(usize, usize)>) = (vec![], None);
    for c in roh.chars() {
        if fuer_link(c) {
            if let Some((n, ab)) = link.take() {
                links.push(Link { ort: ab..text.len(), ziel: ziele[n].clone() });
            }
            if c != LINK_ZU {
                link = Some(((c as u32 - *LINKS.start() as u32) as usize, text.len()));
            }
            continue;
        }
        match STELLEN.iter().position(|s| *s == c) {
            None => text.push(c),
            Some(n) if n % 2 == 0 => offen[n / 2].push(text.len()),
            Some(n) => {
                if let Some(ab) = offen[n / 2].pop() {
                    gefunden.push(Marke { ort: ab..text.len(), stil: STILE[n / 2] });
                }
            }
        }
    }
    text.truncate(text.trim_end().len());
    for (i, ab) in offen.into_iter().enumerate().flat_map(|(i, o)| o.into_iter().map(move |ab| (i, ab))) {
        gefunden.push(Marke { ort: ab..text.len(), stil: STILE[i] });
    }
    gefunden.iter_mut().for_each(|m| m.ort.end = m.ort.end.min(text.len()));
    links.extend(link.map(|(n, ab)| Link { ort: ab..text.len(), ziel: ziele[n].clone() }));
    for l in &mut links {
        l.ort.end = l.ort.end.min(text.len());
        l.ort.start = l.ort.start.min(l.ort.end);
        let da = &text[l.ort.clone()];
        l.ort = l.ort.start + (da.len() - da.trim_start().len())
            ..l.ort.start + da.trim_end().len().max(da.len() - da.trim_start().len());
    }
    links.retain(|l| !l.ort.is_empty() && !crate::gestalt::von_selbst(&text[l.ort.clone()], &l.ziel));
    Gelesen { text, marken: ordnen(gefunden), links, breiten }
}

/// `&uuml;` und `&#252;` werden zu ü. In einem Durchgang, damit aus `&amp;lt;` nicht `<` wird.
fn zeichen_lesen(t: &str) -> String {
    let (mut aus, mut rest) = (String::with_capacity(t.len()), t);
    while let Some(i) = rest.find('&') {
        aus.push_str(&rest[..i]);
        rest = &rest[i + 1..];
        // Bei Nummern darf das Semikolon fehlen, und vorne dürfen beliebig viele Nullen stehen.
        if let Some(n) = rest.strip_prefix('#') {
            let (n, basis) = n.strip_prefix(['x', 'X']).map_or((n, 10), |h| (h, 16));
            let lang = n.bytes().take_while(|b| char::from(*b).is_digit(basis)).count();
            let wert = u32::from_str_radix(&n[..lang], basis).ok().filter(|n| *n > 0).and_then(char::from_u32);
            if let Some(c) = wert {
                aus.push(c);
                rest = n[lang..].strip_prefix(';').unwrap_or(&n[lang..]);
            } else {
                aus.push('&');
            }
            continue;
        }
        let ende = rest.bytes().take(12).position(|b| b == b';');
        match ende.and_then(|e| zeichen(&rest[..e]).map(|c| (c, e))) {
            Some((c, e)) => {
                aus.push(c);
                rest = &rest[e + 1..];
            }
            None => aus.push('&'),
        }
    }
    aus.push_str(rest);
    aus
}

fn zeichen(name: &str) -> Option<char> {
    if let Some(n) = name.strip_prefix('#') {
        let n = n.strip_prefix(['x', 'X']).map_or(n.parse().ok(), |h| u32::from_str_radix(h, 16).ok());
        return n.filter(|n| *n > 0).and_then(char::from_u32);
    }
    Some(match name {
        "nbsp" => ' ',
        // Damit lassen sich Adressen verkleiden: `https&colon;//bank&period;example`.
        "colon" => ':',
        "sol" => '/',
        "bsol" => '\\',
        "period" => '.',
        "commat" => '@',
        "percnt" => '%',
        "num" => '#',
        "quest" => '?',
        "hyphen" | "dash" => '‐',
        "lowbar" => '_',
        "Tab" => '\t',
        "NewLine" => '\n',
        "shy" => '\u{AD}',
        "zwnj" => '\u{200C}',
        "zwj" => '\u{200D}',
        "ZeroWidthSpace" => '\u{200B}',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "amp" => '&',
        "auml" => 'ä',
        "ouml" => 'ö',
        "uuml" => 'ü',
        "Auml" => 'Ä',
        "Ouml" => 'Ö',
        "Uuml" => 'Ü',
        "szlig" => 'ß',
        "euro" => '€',
        "ndash" => '–',
        "mdash" => '—',
        "hellip" => '…',
        "bull" => '•',
        "middot" => '·',
        "bdquo" => '„',
        "ldquo" => '“',
        "rdquo" => '”',
        "lsquo" => '‘',
        "rsquo" => '’',
        "eacute" => 'é',
        "egrave" => 'è',
        "ecirc" => 'ê',
        "agrave" => 'à',
        "aacute" => 'á',
        "acirc" => 'â',
        "ccedil" => 'ç',
        "ocirc" => 'ô',
        "oacute" => 'ó',
        "iacute" => 'í',
        "uacute" => 'ú',
        "ntilde" => 'ñ',
        "aring" => 'å',
        "oslash" => 'ø',
        "laquo" => '«',
        "raquo" => '»',
        "lsaquo" => '‹',
        "rsaquo" => '›',
        "sbquo" => '‚',
        "sect" => '§',
        "deg" => '°',
        "copy" => '©',
        "reg" => '®',
        "trade" => '™',
        "times" => '×',
        "divide" => '÷',
        "plusmn" => '±',
        "frac12" => '½',
        "frac14" => '¼',
        "sup2" => '²',
        "sup3" => '³',
        "micro" => 'µ',
        "para" => '¶',
        "pound" => '£',
        "yen" => '¥',
        "cent" => '¢',
        "iexcl" => '¡',
        "iquest" => '¿',
        "rarr" => '→',
        "larr" => '←',
        "ensp" | "emsp" | "thinsp" => ' ',
        _ => return None,
    })
}

/// Tiefer verschachtelt ist keine echte Mail. Die einfache Ansicht stürzte daran ab.
const TIEF: usize = 80;

/// Was gerade offen ist, um zu tiefe Marken wegzulassen.
#[derive(Default)]
struct Tiefe {
    offen: Vec<String>,
    /// Weggelassene Anfänge, deren Ende auch weg muss.
    weg: Vec<String>,
}

const BLOCK: &str = " div address article aside blockquote center details dir dl fieldset figure footer header main menu nav ol pre \
                     section summary ul li dd dt p h1 h2 h3 h4 h5 h6 td th tr tbody thead tfoot caption table ";
const ZELLEN: &str = " td th caption ";
const UEBERSCHRIFT: &str = " h1 h2 h3 h4 h5 h6 ";

fn in_liste(liste: &str, name: &str) -> bool {
    !name.is_empty() && liste.split(' ').any(|n| n == name)
}

impl Tiefe {
    /// Ein Ende, so wie es der Browser liest: Manche gelten nicht, und Fettes läuft über das Ende
    /// eines Blocks hinaus weiter. Im Zweifel bleibt etwas als offen gezählt.
    fn schliessen(&mut self, n: &str) {
        const GRENZE: &str =
            " td th caption table marquee object applet template button foreignobject desc annotation mi mo mn ms mtext ";
        const WEITER: &str = " a b big code em font i nobr s small strike strong tt u ";
        let kopf = in_liste(UEBERSCHRIFT, n);
        let Some(i) = self.offen.iter().rposition(|o| o == n || kopf && in_liste(UEBERSCHRIFT, o)) else { return };
        if in_liste(WEITER, n) {
            self.offen.remove(i);
            return;
        }
        let haelt = |o: &String| match n {
            "td" | "th" | "caption" | "tr" | "tbody" | "thead" | "tfoot" | "table" => o == "table",
            "li" => o == "ul" || o == "ol" || in_liste(GRENZE, o),
            _ if in_liste(BLOCK, n) => in_liste(GRENZE, o),
            // `</span>` gilt nicht, wenn darin noch ein Block offen ist.
            _ => in_liste(BLOCK, o) || in_liste(GRENZE, o),
        };
        if self.offen[i + 1..].iter().any(haelt) {
            return;
        }
        let mut zelle = false;
        for o in self.offen.split_off(i) {
            zelle |= in_liste(ZELLEN, &o);
            if !zelle && in_liste(WEITER, &o) {
                self.offen.push(o);
            }
        }
    }

    /// Darf die Marke bleiben?
    fn bleibt(&mut self, name: &str) -> bool {
        const LEER: &str = " br img hr input meta link col wbr area base embed source track param ";
        let ist = |liste: &str| in_liste(liste, name);
        // Die schließt der Browser von selbst, wenn die nächste kommt.
        const FOLGE: &str = " p li td th tr dt dd option ";
        if name.is_empty() || ist(LEER) {
            return true;
        }
        if let Some(n) = name.strip_prefix('/') {
            if self.weg.last().is_some_and(|w| w == n) {
                self.weg.pop();
                return false;
            }
            self.schliessen(n);
            return true;
        }
        // Ein neuer Block beendet den Absatz davor.
        if name != "table" && in_liste(BLOCK, name) {
            self.schliessen("p");
        }
        if ist(FOLGE) && self.offen.last().is_some_and(|o| o == name) {
            return true;
        }
        let platz = self.offen.len() < TIEF;
        if platz { &mut self.offen } else { &mut self.weg }.push(name.into());
        platz
    }
}

/// Alle Marken als (Anfang, Name klein geschrieben, Ende).
fn marken(html: &str) -> impl Iterator<Item = (usize, String, usize)> {
    // Das nächste `>` gilt für alle `<` davor. Kommt keins mehr, ist auch keine Marke mehr da.
    let (mut zu, mut bis, mut heil) = (0, 0, true);
    html.match_indices('<').map_while(move |(von, _)| {
        let rest = &html[von + 1..];
        if zu <= von {
            zu = von + 1 + rest.find('>')?;
        }
        // Der Schrägstrich in `<br/>` gehört nicht zum Namen.
        let ab = usize::from(rest.starts_with('/'));
        let laenge = rest[ab..].find(|c: char| !c.is_ascii_alphanumeric()).map_or(rest.len(), |i| ab + i);
        // Ein `>` in Anführungszeichen beendet nichts. Schließen die sich nie, gilt doch das nächste.
        if heil && von >= bis && rest[ab..].starts_with(|c: char| c.is_ascii_alphabetic()) {
            let ende = von + markenende(&html[von..]);
            heil = html[..ende].ends_with('>');
            if heil {
                bis = ende;
                return Some((von, rest[..laenge].to_ascii_lowercase(), ende));
            }
        }
        Some((von, rest[..laenge].to_ascii_lowercase(), zu + 1))
    })
}

/// Reinen Text so verpacken, dass nichts darin als HTML gilt. Einrückungen und Spalten bleiben stehen.
pub fn aus_text(text: &str) -> String {
    let mut fest = String::with_capacity(text.len());
    let mut z = text.chars().peekable();
    while let Some(c) = z.next() {
        match c {
            '\t' => fest.push_str("\u{a0}\u{a0}\u{a0}\u{a0}"),
            ' ' if fest.is_empty() || fest.ends_with('\n') || matches!(z.peek(), Some(' ' | '\t')) => fest.push('\u{a0}'),
            '\r' => {}
            c => fest.push(c),
        }
    }
    let text = fest;
    let sicher = text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    sicher.split("\n\n").map(|absatz| format!("<p>{}</p>", absatz.replace('\n', "<br>"))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_wie_im_browser() {
        for (h, soll) in [
            ("<p>Wir liefern die Ware bis\r\nspätestens Freitag.</p>", "Wir liefern die Ware bis spätestens Freitag."),
            ("<pre>a\nb</pre>", "a\nb"),
            ("nur\nText", "nur\nText"),
            ("<h4>Termin</h4>Morgen<hr>Ende", "Termin\nMorgen\nEnde"),
            ("Gem. &sect; 5, 20 &deg;C, &copy; &laquo;x&raquo;", "Gem. § 5, 20 °C, © «x»"),
            ("vor<img alt=\"Umsatz > Plan\" src=\"data:x\">nach", "vornach"),
            ("a <b title=\"offen>fett</b> c", "a fett c"),
        ] {
            assert_eq!(als_text(h), soll, "{h}");
        }
        assert_eq!(mit_marken("<p>Zeile eins\nund weiter</p>").0, "Zeile eins und weiter");
        assert!(!vereinfachen("<head><title>KW 52 <b></title></head><body>Hallo").contains("KW 52"));
        assert!(vereinfachen("<title>x</title><p>Hallo</p>").contains("<p>Hallo</p>"));
    }

    #[test]
    fn links_beim_weiterschreiben() {
        for (h, soll) in [
            ("<a href=\"https://x.example/a?b=1&amp;c=2\">hier</a>.", "hier (https://x.example/a?b=1&c=2)."),
            ("<a href=\"https://x.example/\">https://x.example</a>", "https://x.example"),
            ("<a href=\"mailto:tom@x.example\">tom@x.example</a>", "tom@x.example"),
            ("<a name=\"oben\">Text</a>", "Text"),
        ] {
            assert_eq!(mit_marken(h).0, soll, "{h}");
        }
    }

    #[test]
    fn links_lassen_sich_nicht_tarnen() {
        let ziel = |h: &str| links(h).pop().unwrap();
        let gut = ("https://boese.test".to_string(), "www.bank.example".to_string());
        assert_eq!(ziel("<a data-href=\"x\" href=\"https://boese.test\">www.bank.example</a>"), gut);
        assert_eq!(ziel("<a title='href=x' href=https://boese.test>www.bank.example</a>"), gut);
        assert_eq!(ziel("<a href=\"https://boese.test\">www.<!-- > -->bank.example</a>"), gut);
    }

    #[test]
    fn bilder_vervielfachen_sich_nicht() {
        let bilder =
            [("a".to_string(), format!("data:image/png;base64,{}", "A".repeat(1000))), ("logo@x".into(), "data:B".into())];
        let (t, da) = bilder_einsetzen("<img src=\"CID:logo%40x\"><img src='cid:a'>", &bilder, 5000);
        assert!(t.starts_with("<img src=\"data:B\">") && t.contains("AAAA'>"), "{t}");
        assert_eq!(da, ["logo@x", "a"]);
        let (t, da) = bilder_einsetzen(&"<img src=\"cid:a\">".repeat(5000), &bilder, 5000);
        assert!(t.len() < 100_000 && da.is_empty(), "{}", t.len());
        assert_eq!(
            bilder_im_text("<img src=\"data:image/png;base64,QUJD\"> <img src=\"data:image/png;base64,QUJD\">"),
            [("png", "QUJD")]
        );
    }

    #[test]
    fn mailto_links() {
        let m = mailto("MAILTO:max%40firma.example?subject=unsubscribe%20123&bcc=x@y.z&attach=c:/a&body=a%0D%0Ab").unwrap();
        assert_eq!((m.an.as_str(), m.betreff.as_str(), m.text.as_str()), ("max@firma.example", "unsubscribe 123", "a\nb"));
        assert_eq!((mailto("https://x"), mailto("ä")), (None, None));
    }

    fn blatt(dunkel: bool) -> Blatt {
        let f = Farbe::hex;
        let (grund, schrift) = if dunkel { (0x0C1124, 0xFFFFFF) } else { (0xFFFFFF, 0x10162E) };
        Blatt { dunkel, grund: f(grund), schrift: f(schrift), link: f(0x2337A6), bilder: false }
    }

    #[test]
    fn die_sperre_steht_vor_der_mail() {
        let mail = "<META http-equiv='refresh' content='0;url=https://boese.invalid'><link rel=dns-prefetch href=//boese.invalid><base href=x>\
                    <script>boese()</script ><iframe srcdoc='boese'></iframe><Video src=//boese.invalid><iframe/src=//boese.invalid><p>gut</p><!--[if mso]><p>boese</p><![endif]-->";
        for dunkel in [false, true] {
            let s = seite(mail, &blatt(dunkel));
            assert!(s.find("default-src 'none'").unwrap() < s.find("gut").unwrap());
            assert!(!s.contains("boese"), "{s}");
        }
        assert!(!regeln(false).contains("https:") && regeln(true).contains("img-src data: https:"));
    }

    #[test]
    fn verschachteln_geht_nie_zu_tief() {
        // Was der Browser offen lässt, muss hier mitzählen: Je Wiederholung bliebe sonst etwas offen.
        for h in [
            "<span><div></span>",
            "<b><div></b>",
            "<li><ul></li>",
            "<p><div></p>",
            "<td><table></td>",
            "<h1><h2></h1>",
            "<table><div></table>",
            "<div><object></div>",
            "<x><div></x>",
        ] {
            let v = vereinfachen(&h.repeat(5000));
            let auf = marken(&v).filter(|(_, n, _)| ["div", "ul", "table", "h1", "h2", "object"].contains(&n.as_str())).count();
            assert!(auf <= 5100, "{h}: {auf}");
        }
        // Fettes ohne Ende läuft in jedem Absatz weiter.
        let v = vereinfachen(&"<p><b></p>".repeat(5000));
        assert!(v.matches("<b>").count() <= TIEF);
        // Gewöhnliches bleibt ganz.
        for h in ["<div><p><b>a</b></p><ul><li>x</li><li>y</li></ul></div>", "<p>a<p>b<div><span>c</span></div>", "a<br/>b"] {
            let h = h.repeat(300);
            assert_eq!(vereinfachen(&h), h);
        }
    }

    #[test]
    fn text_bleibt_ganz() {
        assert_eq!(als_text("Straße 1<br/>12345 Ort"), "Straße 1\n12345 Ort");
        let k = "<!DOCTYPE html><?xml version=1?><p>Hallo</p><!--[if mso]><p>Nur Outlook</p><![endif]--><![if !mso]><p>Ende</p>";
        assert_eq!((als_text(k), mit_marken(k).0), ("Hallo\n\nEnde".into(), "Hallo\n\nEnde".into()));
        assert_eq!(als_text("a <!-- b"), "a b");
        let kopf = "<html><head><title>x</title><style>p{}</style><body>Hallo Jana</body></html>";
        assert_eq!((als_text(kopf), mit_marken(kopf).0), ("Hallo Jana".into(), "Hallo Jana".into()));
        let t = "<table border=1><tr><td>Lieferung bis\r\nspätestens <b>Freitag</b></td><td>3</td></tr><tr><td>C</td><td>D</td></tr></table>";
        assert_eq!(mit_marken(t).0, "Lieferung bis spätestens Freitag\t3\nC\tD");
        let t = "<table border=1><tr><td>A<table><tr><td>x</td></tr></table></td><td>B</td></tr><tr><td>C</td><td>D</td></tr></table>";
        assert_eq!(mit_marken(t).0, "A x\tB\nC\tD");
    }

    #[test]
    fn hell_bleibt_wie_es_war() {
        let m = "<style>a{color:#000}</style><td bgcolor=white style=\"color:black\">1 < 2 & <b title='a>b'>x</b>";
        // Nur das einzelne `<` wird umschrieben, im Bild sieht es gleich aus.
        assert_eq!(umbauen(m, None), m.replace("1 < 2", "1 &lt; 2"));
        assert!(!eigenes_dunkel(m) && eigenes_dunkel("@media (Prefers-Color-Scheme: dark){a{color:red}}"));
        for (h, eigen) in [
            ("@media screen and (prefers-color-scheme:dark){.a{display:none}.b{background :#000}}", true),
            ("@media (prefers-color-scheme: dark){.logo{display:none;border-color:red}} p{color:red}", false),
            ("@media (prefers-color-scheme: light){a{color:red}}", false),
            ("<p>prefers-color-scheme: dark {color:red}", false),
            ("@media (prefers-color-scheme: dark", false),
        ] {
            assert_eq!(eigenes_dunkel(h), eigen, "{h}");
        }
    }

    #[test]
    fn dunkel_rechnet_ueberall_um() {
        let u = |t: &str| umbauen(t, Some(Farbe::hex(0x0C1124)));
        assert_eq!(u("<font size=2 color=000000>"), "<font size=2 color=#ffffff>");
        assert_eq!(
            u("<p style='color:#000' class=\"color:#000\">#000 black</p>"),
            "<p style='color:#ffffff' class=\"color:#000\">#000 black</p>"
        );
        assert_eq!(u("<STYLE><!-- p{color:black} --></STYLE>x"), "<STYLE> p{color:#ffffff} --></style>x");
        assert_eq!(u("<body text=\"#000000\" bgcolor=\"#2337a6\">"), "<body text=\"#ffffff\" bgcolor=\"#2337a6\">");
        assert_eq!(u("<img alt=\"a=b > c\" src='x?color=red'>"), "<img alt=\"a=b > c\" src='x?color=red'>");
        assert!(!u("<td bgcolor=#FFFFFF>").contains("FFF"));
    }

    #[test]
    fn umbauen_haelt_alles_aus() {
        for h in [
            "<",
            "<a",
            "<a style=",
            "<a style='",
            "<a =",
            "a < b > c",
            "<ä>",
            "</",
            "<!--",
            "<style>",
            "<style>ä",
            "<script>",
            "",
            "<p style=\"ä:ö\">ü",
        ] {
            umbauen(h, Some(Farbe::hex(0)));
            umbauen(h, None);
        }
        assert_eq!(umbauen("a < b ä", Some(Farbe::hex(0))), "a &lt; b ä");
    }

    #[test]
    fn breiten() {
        assert_eq!(breite("<table width=\"100%\"><table width=600><td style='width: 640px;max-width:900px'>"), Some(640.));
        assert_eq!(breite("<img width=940><table><td><img width=600></table><img style='width:900px'>"), Some(600.));
        for h in [
            "<img width=64>",
            "<p><img width=940 height=512>",
            "border-width:600px",
            "width:50%",
            "width:600em",
            "width",
            "<p>width = x",
            "ä width=ä",
        ] {
            assert_eq!(breite(h), None, "{h}");
        }
    }

    #[test]
    fn bilder_finden() {
        let ja = [
            "<img src=\"https://x/y\">",
            "<img SRC='//x'>",
            "<td background=http://x>",
            "a{b:url( 'https://x')}",
            "style=\"b:url(&quot;https://x\"",
        ];
        for h in ja {
            assert!(bilder_im_netz(h), "{h}");
        }
        for h in ["<a href=\"https://x\">", "<img src=\"data:image/png;base64,//8A\">", "// x", "<img src=cid:a>"] {
            assert!(!bilder_im_netz(h), "{h}");
        }
        assert_eq!(cids("<img src=\"cid:a1\"><img src='cid:a10@x'><img src=\"cid:a1\">cid:"), ["a10@x", "a1"]);
    }

    #[test]
    fn nur_tabellen_zur_anordnung_verschwinden() {
        let html = "<TABLE width=9><tr><td>a<table><tr><th>K</th></tr><tr><td>ä</td></tr></table></td></tr></TABLE>";
        assert_eq!(vereinfachen(html), "<div>a<table><tr><th>K</th></tr><tr><td>ä</td></tr></table></div>");
        let html = "<center>a<table><tr><td></td><td>b</td></tr></table></center>";
        assert_eq!(vereinfachen(html), "<div align=center>a<div></div><div>b</div></div>");
        let html = "<table><tr><th></th><th>B</th></tr><tfoot><tr><td> </td><td>5</td></tr></tfoot></table>";
        assert_eq!(
            vereinfachen(html),
            "<table><tr><th>&nbsp;</th><th>B</th></tr><tbody><tr><td> &nbsp;</td><td>5</td></tr></tbody></table>"
        );
    }

    #[test]
    fn kaputtes_html_stuerzt_nicht_ab() {
        for h in ["<", "<table", "</table></td>", "<table><tr><td>", "a < b > c", "<ä>", "</", ""] {
            vereinfachen(h);
            als_text(h);
        }
        assert_eq!(vereinfachen("a < b"), "a < b");
    }

    #[test]
    fn html_als_text() {
        let html = "<style>p{}</style><p>Hallo&nbsp;<b>Jana</b>,</p><script>if (a < b) {}</script><div>1 &lt; 2 &amp;amp;</div>";
        assert_eq!(als_text(html), "Hallo Jana,\n\n1 < 2 &amp;");
        assert_eq!(als_text("Dazu:<ul>\n<li>eins</li>\n<li>zwei</li>\n</ul>Ende"), "Dazu:\n• eins\n• zwei\nEnde");
        // Nummern bleiben welche, auch wenn die Liste woanders beginnt oder Punkte darin stecken.
        assert_eq!(als_text("<ol start=3><li>a<ul><li>b</ul><li>c</ol><ol><li>d</ol>"), "3. a\n• b\n4. c\n1. d");
        assert_eq!(als_text("Gr&uuml;&#223;e &#x1F33F; R&D &amp;lt; &ü; &#0x; &nichts;"), "Grüße 🌿 R&D &lt; &ü; &#0x; &nichts;");
    }

    #[test]
    fn text_bleibt_text() {
        assert_eq!(aus_text("a <b> & c\nd\n\ne"), "<p>a &lt;b&gt; &amp; c<br>d</p><p>e</p>");
        assert_eq!(aus_text("Name   Stand\n  x\ty"), "<p>Name\u{a0}\u{a0} Stand<br>\u{a0} x\u{a0}\u{a0}\u{a0}\u{a0}y</p>");
    }

    #[test]
    fn nur_eingebettete_bilder() {
        assert_eq!(eingebettetes_bild("data:image/png;base64,AAAA"), Some(("png", "AAAA")));
        for falsch in
            ["https://zaehler.invalid/p.png", "file:///c:/x.png", "data:text/html;base64,AA", "data:image/png,AA", "//x/y", ""]
        {
            assert_eq!(eingebettetes_bild(falsch), None, "{falsch}");
        }
    }

    #[test]
    fn verschachtelte_bilder() {
        let b = [("cid:a".to_string(), "X".to_string()), ("a".into(), "Y".into())];
        assert_eq!(bilder_einsetzen("<img src=\"cid:cid:a\">", &b, 99).0, "<img src=\"X\">");
    }

    #[test]
    fn drucken() {
        let s =
            druckseite("Plan <b>", &[("Von", "Jana <jana@firma.example>".into()), ("Cc", String::new())], "<p>Hallo</p>", false);
        assert!(
            s.contains("Plan &lt;b&gt;")
                && s.contains(">Von: Jana &lt;jana@firma.example&gt;</div>")
                && s.contains("<p>Hallo</p>")
        );
        assert!(!s.contains("Cc:") && s.contains("color-scheme:light"));
    }

    #[test]
    fn mail_verlaesst_ihren_teil_beim_drucken_nicht() {
        let mail = "<BODY style='font:9px x'>ä</template><TEMPLATE></tEmplate ></div></body><p>Ende";
        let s = druckseite("B", &[], mail, false);
        assert_eq!(s.matches("<template").count(), 1);
        assert_eq!(s.to_ascii_lowercase().matches("</template").count(), 1);
        assert!(s.find("<p>Ende") < s.find("</template>") && s.contains("<div style='font:9px x'>ä"));
        assert_eq!(s.to_ascii_lowercase().matches("<body").count(), 1);
        assert!(!druckseite("B", &[], "<script>x</script><iframe src=x>", false).contains("x>"));
    }
}
