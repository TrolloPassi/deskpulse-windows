//! Macht Namen und Betreffe von fremden Servern zeigbar.

/// Nimmt Zeichen heraus, die nur als leerer Kasten erschienen oder die Zeile durcheinanderbrächten.
/// Emojis bleiben ganz, auch zusammengesetzte.
pub fn zeigbar(text: &str) -> String {
    let mut aus = String::with_capacity(text.len());
    for c in text.chars() {
        let c = match c {
            // Eigene Zeichen einzelner Hersteller, etwa das Apfel-Logo von Apple. Windows hat dafür kein Bild.
            '\u{E000}'..='\u{F8FF}' | '\u{F0000}'.. => continue,
            // Unsichtbares und Schreibrichtungen. U+200D hält Emojis zusammen.
            '\u{200B}' | '\u{200C}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{206F}' => continue,
            '\u{AD}' | '\u{34F}' | '\u{FEFF}' | '\u{FFF9}'..='\u{FFFC}' => continue,
            c if c.is_control() || c.is_whitespace() || c == '\u{2028}' || c == '\u{2029}' => ' ',
            c => c,
        };
        if c != ' ' || !aus.is_empty() && !aus.ends_with(' ') {
            aus.push(c);
        }
    }
    aus.truncate(aus.trim_end().len());
    aus
}

/// Die Anfangsbuchstaben einer Person. Die Firma hinter dem Namen zählt nicht mit.
pub fn kuerzel(name: &str) -> String {
    let person = [" / ", " | ", " - ", " – ", " (", " ["].iter().filter_map(|t| name.find(t)).min().map_or(name, |n| &name[..n]);
    let buchstaben = |t: &str| {
        let mut worte = t.split_whitespace().filter_map(|w| w.chars().find(|c| c.is_alphanumeric()));
        let erster = worte.next();
        erster.into_iter().chain(worte.next_back()).flat_map(char::to_uppercase).collect::<String>()
    };
    let k = buchstaben(person);
    if k.is_empty() { buchstaben(name) } else { k }
}

/// Zu welchem Server eine Webadresse führt. Nichts, wenn es keine ist.
pub fn host(url: &str) -> Option<String> {
    let (art, rest) = url.split_once("://")?;
    if !art.eq_ignore_ascii_case("http") && !art.eq_ignore_ascii_case("https") {
        return None;
    }
    let platz = rest.split(['/', '?', '#', '\\']).next()?;
    // Vor dem @ steht nur ein Name, damit wird gern ein anderer Server vorgetäuscht.
    let host = platz.rsplit('@').next()?.split(':').next()?.to_lowercase();
    (!host.is_empty()).then_some(host)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wohin_ein_link_fuehrt() {
        for (u, h) in [
            ("https://www.firma.example/a?b=https://x.example", Some("www.firma.example")),
            ("HTTP://bank.example@boese.example:80/x", Some("boese.example")),
            ("file:///C:/x", None),
            ("javascript:alert(1)", None),
            ("https://", None),
        ] {
            assert_eq!(host(u).as_deref(), h, "{u}");
        }
    }

    #[test]
    fn ohne_kaesten() {
        assert_eq!(zeigbar("Jana Weber \u{F8FF}"), "Jana Weber");
        assert_eq!(zeigbar("\u{202E}Zoë\r\n\t 🌿\u{200B} Gärtnerei \u{FEFF}"), "Zoë 🌿 Gärtnerei");
        assert_eq!(zeigbar("👩\u{200D}💻 ❤\u{FE0F} 中文 Ж"), "👩\u{200D}💻 ❤\u{FE0F} 中文 Ж");
        assert_eq!(zeigbar("\u{F8FF} "), "");
    }

    #[test]
    fn kuerzel_aus_namen() {
        for (name, k) in [
            ("Jana Weber", "JW"),
            ("Jana Weber / Nordwind GmbH", "JW"),
            ("Jana Weber (Nordwind)", "JW"),
            ("Weber, Jana", "WJ"),
            ("Zoë 🌿 Gärtnerei", "ZG"),
            ("„Lager“ Süd", "LS"),
            (" / Nordwind", "N"),
            ("Pascal", "P"),
            ("", ""),
            ("öl von über", "ÖÜ"),
        ] {
            assert_eq!(kuerzel(name), k, "{name}");
        }
    }
}
