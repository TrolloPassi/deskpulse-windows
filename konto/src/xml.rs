//! Ein kleiner XML-Baum. Namen stehen ohne Vorsatz da, `t:Subject` heißt `Subject`.

use crate::{Erg, Fehler};
use deskpulse_kern::t;
use quick_xml::{Reader, events::Event};

#[derive(Debug, Default)]
pub struct Knoten {
    pub name: String,
    pub text: String,
    attribute: Vec<(String, String)>,
    pub kinder: Vec<Knoten>,
}

/// Tiefer verschachtelt antwortet kein Server, der es gut meint.
const TIEF: usize = 100;
/// So viele Teile hat keine echte Antwort. Aus 64 MB lauter `<a/>` würden sonst mehrere GB.
const TEILE: usize = 1_000_000;

fn kaputt(_: impl std::fmt::Debug) -> Fehler {
    Fehler::Antwort(t!("kein lesbares XML").into())
}

impl Knoten {
    pub fn lesen(text: &str) -> Erg<Self> {
        let mut r = Reader::from_str(text);
        let mut stapel = vec![Self::default()];
        let neu = |e: &quick_xml::events::BytesStart| -> Erg<Self> {
            let mut k = Self { name: String::from_utf8_lossy(e.local_name().as_ref()).into_owned(), ..Self::default() };
            for a in e.attributes() {
                let a = a.map_err(kaputt)?;
                let wert = String::from_utf8_lossy(&a.value).into_owned();
                let wert = quick_xml::escape::unescape(&wert).map(|w| w.into_owned()).unwrap_or(wert);
                k.attribute.push((String::from_utf8_lossy(a.key.local_name().as_ref()).into_owned(), wert));
            }
            Ok(k)
        };
        let mut teile = 0;
        loop {
            let e = r.read_event().map_err(kaputt)?;
            // Nur Elemente zählen. Eine große Tabelle in einer Mail besteht hier aus Millionen Zeichen wie `&lt;`.
            teile += usize::from(matches!(e, Event::Start(_) | Event::Empty(_)));
            if teile > TEILE {
                return Err(kaputt(()));
            }
            let oben = stapel.last_mut().ok_or_else(|| kaputt(()))?;
            match e {
                Event::Start(e) => {
                    let k = neu(&e)?;
                    if stapel.len() > TIEF {
                        return Err(kaputt(()));
                    }
                    stapel.push(k);
                }
                Event::Empty(e) => oben.kinder.push(neu(&e)?),
                Event::End(_) => {
                    let k = stapel.pop().ok_or_else(|| kaputt(()))?;
                    stapel.last_mut().ok_or_else(|| kaputt(()))?.kinder.push(k);
                }
                Event::Text(t) => oben.text.push_str(&t.decode().map_err(kaputt)?),
                Event::CData(t) => oben.text.push_str(&t.decode().map_err(kaputt)?),
                Event::GeneralRef(g) => match g.resolve_char_ref() {
                    Ok(Some(c)) if !c.is_control() || matches!(c, '\t' | '\n' | '\r') => oben.text.push(c),
                    // Zeichen, die es in XML nicht geben darf, schickt Exchange trotzdem. Sie fallen weg.
                    Ok(Some(_)) | Err(_) => {}
                    Ok(None) => oben.text.push_str(match &*g.decode().map_err(kaputt)? {
                        "amp" => "&",
                        "lt" => "<",
                        "gt" => ">",
                        "quot" => "\"",
                        "apos" => "'",
                        _ => "",
                    }),
                },
                // Eigene Kürzel im Dokument sind der Weg für bekannte Angriffe, kein Server braucht sie hier.
                Event::DocType(_) => return Err(kaputt(())),
                Event::Eof => break,
                _ => {}
            }
        }
        match (stapel.len(), stapel.pop()) {
            (1, Some(k)) if !k.kinder.is_empty() => Ok(k),
            _ => Err(kaputt(())),
        }
    }

    pub fn kind(&self, name: &str) -> Option<&Self> {
        self.kinder.iter().find(|k| k.name == name)
    }

    /// Den Weg hinunter, `["From", "Mailbox", "Name"]`.
    pub fn weg(&self, weg: &[&str]) -> Option<&Self> {
        weg.iter().try_fold(self, |k, n| k.kind(n))
    }

    /// Der Text am Ende des Weges, leer wenn es ihn nicht gibt.
    pub fn wert(&self, weg: &[&str]) -> &str {
        self.weg(weg).map_or("", |k| &k.text)
    }

    pub fn wahr(&self, name: &str) -> bool {
        matches!(self.wert(&[name]).trim(), "true" | "1")
    }

    pub fn attribut(&self, name: &str) -> &str {
        self.attribute.iter().find(|(n, _)| n == name).map_or("", |(_, w)| w)
    }

    /// Alle Knoten mit diesem Namen, egal wie tief, aber nicht ineinander.
    pub fn alle<'a>(&'a self, name: &str) -> Vec<&'a Self> {
        let mut aus = Vec::new();
        for k in &self.kinder {
            if k.name == name { aus.push(k) } else { aus.extend(k.alle(name)) }
        }
        aus
    }
}

/// Text, der in eine Anfrage kommt. Steuerzeichen, etwa aus Word, verbietet XML ganz.
pub fn sicher(text: &str) -> String {
    let gut = |c: &char| !matches!(c, '\0'..='\x08' | '\x0B' | '\x0C' | '\x0E'..='\x1F' | '\u{FFFE}' | '\u{FFFF}');
    let text: String = text.chars().filter(gut).collect();
    quick_xml::escape::escape(&text).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lesen() {
        let k = Knoten::lesen(r#"<?xml version="1.0"?><a:X xmlns:a="u"><a:S Id="1&amp;2">Angebot &lt;Januar&gt; &#x1F33F; &amp; &#x1;mehr</a:S><T/><U><S>tief</S></U></a:X>"#).unwrap();
        assert_eq!(k.wert(&["X", "S"]), "Angebot <Januar> 🌿 & mehr");
        assert_eq!(k.weg(&["X", "S"]).unwrap().attribut("Id"), "1&2");
        assert_eq!(k.alle("S").len(), 2);
        assert_eq!(k.wert(&["X", "fehlt"]), "");
        assert_eq!(sicher("a\u{b}b\u{ffff} <\n"), "ab &lt;\n");
    }

    #[test]
    fn kaputtes() {
        let tief = "<a>".repeat(5000) + &"</a>".repeat(5000);
        let breit = format!("<a>{}</a>", "<b/>".repeat(TEILE * 3));
        for s in ["", "hallo", "<a>", "<a></b>", "</a>", "<!DOCTYPE a [<!ENTITY x \"y\">]><a>&x;</a>", &tief, &breit] {
            assert!(Knoten::lesen(s).is_err(), "{}", &s[..s.len().min(40)]);
        }
    }

    #[test]
    fn anfragen_bleiben_ganz() {
        assert_eq!(sicher("a\"><b>&"), "a&quot;&gt;&lt;b&gt;&amp;");
    }
}
