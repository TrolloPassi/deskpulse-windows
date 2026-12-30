//! Was man in der App einstellt. Zugänge und Passwörter stehen hier nie, die liegen im Tresor von Windows.

use crate::{
    ablage,
    mail::{Lesen, Sortierung},
    signatur::Signaturen,
    sprache::Wahl as Sprache,
};
use serde_json::{Value, json};
#[cfg(test)]
use std::fs;
use std::{io, path::Path};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Aussehen {
    #[default]
    Windows,
    Hell,
    Dunkel,
}

impl Aussehen {
    const NAMEN: [(Self, &str); 3] = [(Self::Windows, "windows"), (Self::Hell, "hell"), (Self::Dunkel, "dunkel")];

    fn name(self) -> &'static str {
        Self::NAMEN.iter().find(|(a, _)| *a == self).map_or("windows", |(_, n)| n)
    }

    fn lesen(name: &str) -> Option<Self> {
        Self::NAMEN.iter().find(|(_, n)| *n == name).map(|(a, _)| *a)
    }
}

/// Wie groß alles sein kann, in Prozent.
pub const GROESSEN: [u32; 6] = [90, 100, 110, 125, 150, 175];

/// Eine Stufe größer oder kleiner als jetzt, für Strg und Plus oder Minus.
pub fn naechste_groesse(jetzt: u32, groesser: bool) -> u32 {
    let mut l = GROESSEN.into_iter();
    let ziel = if groesser { l.find(|g| *g > jetzt) } else { l.rfind(|g| *g < jetzt) };
    ziel.unwrap_or(if groesser { GROESSEN[5] } else { GROESSEN[0] })
}

/// So klein darf das Fenster für die App höchstens wirken.
const MINDESTENS: (f32, f32) = (480., 420.);

/// Wie groß es in diesem Fenster wirklich wird. Ist es zu klein für die Wahl, passt sich die Schrift an,
/// sonst wären Knöpfe abgeschnitten.
pub fn passende_groesse(wunsch: u32, breite: f32, hoehe: f32) -> u32 {
    let platz = (breite / MINDESTENS.0).min(hoehe / MINDESTENS.1) * 100.;
    wunsch.min((platz as u32).max(100))
}

/// Die Bereiche, mit denen die App beginnen kann. Die Einstellungen gehören nicht dazu.
pub const STARTBEREICHE: usize = 5;

/// Diese Bereiche sind ab Werk aus. Viele wollen nur Mails und Kalender.
pub const TICKETS: usize = 3;
pub const SYSTEME: usize = 4;

/// Mehr geteilte Postfächer öffnet die App nicht, sonst wartet man beim Verbinden zu lange.
pub const POSTFAECHER: usize = 20;

/// Eine eingetippte Mailadresse in Kleinbuchstaben. Nichts, wenn es keine sein kann.
pub fn mailadresse(text: &str) -> Option<String> {
    let t = text.trim().to_lowercase();
    let (vorn, hinten) = t.split_once('@')?;
    let gut = |s: &str| !s.is_empty() && !s.contains(|c: char| c.is_whitespace() || c.is_control() || "@<>,;\"".contains(c));
    (gut(vorn) && gut(hinten)).then_some(t.clone())
}

/// So viele eigene Wörter merkt sich die App, und so lang darf eins sein.
pub const WOERTER: usize = 2000;
const WORT: usize = 80;

/// So lange vorher kommt der Hinweis auf einen Termin, in Minuten.
pub const VORLAUF: u16 = 15;

/// Mehr passen in kein Menü.
pub const BAUSTEINE: usize = 30;

#[derive(Clone, Debug, PartialEq)]
pub struct Einstellungen {
    pub aussehen: Aussehen,
    pub sprache: Sprache,
    /// Keine Bewegung, auch wenn Windows sie erlaubt.
    pub ruhig: bool,
    /// Ohne Angabe beginnt die App mit echtem Postfach bei den Mails, sonst auf der Startseite.
    pub startbereich: Option<usize>,
    /// Ohne Angabe sind sie aus, außer jemand hatte sie schon eingerichtet.
    pub tickets: Option<bool>,
    pub systeme: Option<bool>,
    /// Ohne Schalter das echte Postfach öffnen statt der Demo.
    pub echt: bool,
    /// Der Bildschirm vom ersten Start ist durch. Nur wer noch keine Datei hat, sieht ihn.
    pub begruesst: bool,
    pub signaturen: Signaturen,
    /// Texte, die man in Mails immer wieder braucht: Name und Text.
    pub bausteine: Vec<(String, String)>,
    /// Ohne Angabe so groß wie die Textgröße in Windows.
    pub groesse: Option<u32>,
    /// Die Mailliste ohne Vorschau, dafür passen mehr hinein.
    pub kompakt: bool,
    /// Mails einer Unterhaltung stehen zusammen.
    pub unterhaltungen: bool,
    /// Mails der letzten Monate liegen verschlüsselt auf diesem PC. Ohne Angabe überall, außer auf einem Server:
    /// Dort arbeiten viele, und die Platte wäre bald voll.
    pub lokal: Option<bool>,
    pub sortierung: Sortierung,
    pub lesen: Lesen,
    /// Nach dem Löschen oder Verschieben die nächste Mail öffnen.
    pub weiter: bool,
    /// Vor dem Senden nachfragen, wenn von einem Anhang die Rede ist und keiner dranhängt.
    pub anhang_pruefen: bool,
    /// Vor dem Löschen und Archivieren nachfragen.
    pub nachfragen: bool,
    /// Neue Mails und Antworten in ihrem eigenen Fenster beginnen.
    pub eigenes_schreiben: bool,
    /// Falsche Wörter anstreichen, während man schreibt.
    pub rechtschreibung: bool,
    /// Wörter, die jemand der Prüfung beigebracht hat.
    pub woerter: Vec<String>,
    pub hinweis_mail: bool,
    pub hinweis_termin: bool,
    /// Betreff, Absender und Titel dürfen im Hinweis stehen.
    pub hinweis_inhalt: bool,
    /// Einmal am Tag bei GitHub nachsehen, ob es eine neue Fassung gibt.
    pub hinweis_fassung: bool,
    /// Diese Fassung hat Windows schon gemeldet.
    pub fassung_gemeldet: String,
    /// Für Fehlermeldungen mitschreiben, was die App tut. Bleibt auf dem PC.
    pub protokoll: bool,
    /// Geteilte Postfächer, die jemand selbst eingetragen hat. Die von Exchange kommen von allein dazu.
    pub postfaecher: Vec<String>,
    /// Kalender von Kollegen, die jemand dazugeholt hat.
    pub kalender: Vec<String>,
    /// Breite von Ordnerbaum und Mailliste in Punkten, wenn jemand sie verschoben hat.
    pub spalten: [Option<u32>; 2],
}

impl Default for Einstellungen {
    fn default() -> Self {
        Self {
            aussehen: Aussehen::Windows,
            sprache: Sprache::Windows,
            ruhig: false,
            startbereich: None,
            tickets: None,
            systeme: None,
            echt: false,
            begruesst: true,
            signaturen: Signaturen::default(),
            bausteine: vec![],
            groesse: None,
            kompakt: false,
            unterhaltungen: false,
            lokal: None,
            sortierung: Sortierung::Neueste,
            lesen: Lesen::Sofort,
            weiter: true,
            anhang_pruefen: true,
            nachfragen: true,
            eigenes_schreiben: false,
            rechtschreibung: true,
            woerter: vec![],
            hinweis_mail: true,
            hinweis_termin: true,
            hinweis_inhalt: false,
            hinweis_fassung: true,
            fassung_gemeldet: String::new(),
            protokoll: true,
            postfaecher: vec![],
            kalender: vec![],
            spalten: [None; 2],
        }
    }
}

impl Einstellungen {
    /// Jedes Feld für sich: Fehlt eins oder passt es nicht, gilt dafür der Standard, der Rest bleibt.
    pub fn lesen(text: &[u8]) -> Self {
        let v: Value = serde_json::from_slice(text).unwrap_or_default();
        let s = Self::default();
        let ja = |name: &str, sonst: bool| v[name].as_bool().unwrap_or(sonst);
        let adressen = |name: &str| {
            v[name]
                .as_array()
                .map_or(vec![], |l| l.iter().filter_map(|a| mailadresse(a.as_str()?)).take(POSTFAECHER).collect::<Vec<_>>())
        };
        Self {
            aussehen: v["aussehen"].as_str().and_then(Aussehen::lesen).unwrap_or_default(),
            sprache: v["sprache"].as_str().and_then(Sprache::lesen).unwrap_or_default(),
            ruhig: ja("ruhig", s.ruhig),
            startbereich: v["startbereich"].as_u64().map(|n| n as usize).filter(|n| *n < STARTBEREICHE),
            tickets: v["tickets"].as_bool(),
            systeme: v["systeme"].as_bool(),
            echt: ja("echt", s.echt),
            // Ältere Fassungen kannten das nicht. Wer von dort kommt, ist längst eingerichtet.
            begruesst: ja("begruesst", s.begruesst),
            signaturen: Signaturen::lesen(&v),
            bausteine: v["bausteine"].as_array().map_or(vec![], |l| {
                let je = |b: &Value| Some((b[0].as_str()?.to_string(), b[1].as_str()?.to_string()));
                l.iter().filter_map(je).filter(|(n, t)| !n.is_empty() && !t.is_empty()).take(BAUSTEINE).collect()
            }),
            groesse: v["groesse"].as_u64().map(|n| n as u32).filter(|n| GROESSEN.contains(n)),
            unterhaltungen: ja("unterhaltungen", s.unterhaltungen),
            lokal: v["lokal"].as_bool(),
            kompakt: ja("kompakt", s.kompakt),
            sortierung: match v["sortierung"].as_str() {
                Some("aelteste") => Sortierung::Aelteste,
                Some("absender") => Sortierung::Absender,
                Some("betreff") => Sortierung::Betreff,
                _ => Sortierung::Neueste,
            },
            lesen: match v["lesen"].as_str() {
                Some("weiter") => Lesen::Weiter,
                Some("selbst") => Lesen::Selbst,
                _ => Lesen::Sofort,
            },
            weiter: ja("weiter", s.weiter),
            anhang_pruefen: ja("anhang_pruefen", s.anhang_pruefen),
            nachfragen: ja("nachfragen", s.nachfragen),
            eigenes_schreiben: ja("eigenes_schreiben", s.eigenes_schreiben),
            rechtschreibung: ja("rechtschreibung", s.rechtschreibung),
            woerter: v["woerter"].as_array().map_or(vec![], |l| {
                let gut = |w: &&str| !w.is_empty() && w.chars().count() <= WORT;
                l.iter().filter_map(|w| w.as_str().filter(gut)).map(String::from).take(WOERTER).collect()
            }),
            hinweis_mail: ja("hinweis_mail", s.hinweis_mail),
            hinweis_termin: ja("hinweis_termin", s.hinweis_termin),
            hinweis_inhalt: ja("hinweis_inhalt", s.hinweis_inhalt),
            hinweis_fassung: ja("hinweis_fassung", s.hinweis_fassung),
            fassung_gemeldet: v["fassung_gemeldet"].as_str().unwrap_or_default().into(),
            protokoll: ja("protokoll", s.protokoll),
            postfaecher: adressen("postfaecher"),
            kalender: adressen("kalender"),
            spalten: [0, 1]
                .map(|i| v["spalten"][i].as_u64().and_then(|b| u32::try_from(b).ok()).filter(|b| (100..=2000).contains(b))),
        }
    }

    /// Ob dieser Bereich in der Leiste steht.
    pub fn zeigt(&self, bereich: usize) -> bool {
        match bereich {
            TICKETS => self.tickets == Some(true),
            SYSTEME => self.systeme == Some(true),
            _ => true,
        }
    }

    /// Womit die App beginnt: echtes Postfach oder Demo, und in welchem Bereich. Schalter gewinnen.
    pub fn beginn(&self, echt: bool, demo: bool, bereich: Option<usize>) -> (bool, usize) {
        let echt = !demo && (echt || self.echt);
        (echt, bereich.or(self.startbereich.filter(|b| self.zeigt(*b))).unwrap_or(usize::from(echt)))
    }

    /// Eine fehlende oder kaputte Datei ist kein Fehler, dann gilt der Standard.
    pub fn laden(datei: &Path) -> Self {
        let Some(text) = ablage::holen(datei) else {
            return Self { begruesst: false, ..Self::default() };
        };
        if serde_json::from_slice::<Value>(&text).is_err() {
            ablage::beiseite(datei);
        }
        Self::lesen(&text)
    }

    pub fn sichern(&self, datei: &Path) -> io::Result<()> {
        let v = json!({
            "aussehen": self.aussehen.name(),
            "sprache": self.sprache.name(),
            "ruhig": self.ruhig,
            "startbereich": self.startbereich,
            "tickets": self.tickets,
            "systeme": self.systeme,
            "echt": self.echt,
            "begruesst": self.begruesst,
            "signaturen": self.signaturen.json(),
            "bausteine": self.bausteine,
            "groesse": self.groesse,
            "kompakt": self.kompakt,
            "unterhaltungen": self.unterhaltungen,
            "lokal": self.lokal,
            "sortierung": match self.sortierung {
                Sortierung::Neueste => "neueste",
                Sortierung::Aelteste => "aelteste",
                Sortierung::Absender => "absender",
                Sortierung::Betreff => "betreff",
            },
            "lesen": match self.lesen {
                Lesen::Sofort => "sofort",
                Lesen::Weiter => "weiter",
                Lesen::Selbst => "selbst",
            },
            "weiter": self.weiter,
            "anhang_pruefen": self.anhang_pruefen,
            "nachfragen": self.nachfragen,
            "eigenes_schreiben": self.eigenes_schreiben,
            "rechtschreibung": self.rechtschreibung,
            "woerter": self.woerter,
            "hinweis_mail": self.hinweis_mail,
            "hinweis_termin": self.hinweis_termin,
            "hinweis_inhalt": self.hinweis_inhalt,
            "hinweis_fassung": self.hinweis_fassung,
            "fassung_gemeldet": self.fassung_gemeldet,
            "protokoll": self.protokoll,
            "postfaecher": self.postfaecher,
            "kalender": self.kalender,
            "spalten": self.spalten,
        });
        ablage::tauschen(datei, &serde_json::to_vec_pretty(&v)?)
    }
}

/// Eine eingetippte Adresse, wie sie im Tresor steht: mit `https://`, ohne Schrägstrich am Ende.
/// `port` kommt dazu, wenn keiner dasteht.
pub fn adresse_ordnen(text: &str, port: Option<u16>) -> String {
    let text = text.trim().trim_end_matches('/');
    let (vorn, rest) = text.split_once("://").unwrap_or(("https", text));
    let (host, pfad) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    let port = port.filter(|_| !host.is_empty() && !host.contains(':')).map_or(String::new(), |p| format!(":{p}"));
    format!("{}://{}{port}{pfad}", vorn.to_lowercase(), host.to_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::signatur::{Signatur, Vorgabe};

    #[test]
    fn groesse_und_fenster() {
        assert_eq!([naechste_groesse(100, true), naechste_groesse(100, false)], [110, 90]);
        assert_eq!([naechste_groesse(175, true), naechste_groesse(90, false), naechste_groesse(130, true)], [175, 90, 150]);
        assert_eq!(passende_groesse(150, 1366., 768.), 150);
        // Im kleinsten Fenster bleibt es bei 100, und kleiner als gewünscht wird es nie größer.
        assert_eq!([passende_groesse(150, 480., 420.), passende_groesse(90, 480., 420.)], [100, 90]);
        assert_eq!(passende_groesse(175, 720., 900.), 150);
        assert_eq!(Einstellungen::lesen(br#"{"groesse": 5000}"#).groesse, None);
    }

    fn andere() -> Einstellungen {
        Einstellungen {
            aussehen: Aussehen::Dunkel,
            sprache: Sprache::Englisch,
            ruhig: true,
            startbereich: Some(2),
            tickets: Some(true),
            systeme: Some(false),
            echt: true,
            begruesst: true,
            signaturen: Signaturen {
                liste: vec![Signatur {
                    nr: 3,
                    name: "Firma".into(),
                    text: "Viele Grüße\n„Pascal“ 🌿".into(),
                    ..Default::default()
                }],
                vorgaben: vec![Vorgabe { postfach: "support@firma.example".into(), neu: Some(3), antwort: None }],
            },
            bausteine: vec![("Dank".into(), "Danke,\nPascal".into())],
            groesse: Some(125),
            kompakt: true,
            unterhaltungen: true,
            lokal: Some(false),
            sortierung: Sortierung::Absender,
            lesen: Lesen::Weiter,
            weiter: false,
            anhang_pruefen: false,
            nachfragen: false,
            eigenes_schreiben: true,
            rechtschreibung: false,
            woerter: vec!["Kundenportalix".into()],
            hinweis_mail: false,
            hinweis_termin: false,
            hinweis_inhalt: true,
            hinweis_fassung: false,
            fassung_gemeldet: "1.1.0".into(),
            protokoll: false,
            postfaecher: vec!["support@firma.example".into()],
            kalender: vec!["jana@firma.example".into()],
            spalten: [Some(300), None],
        }
    }

    #[test]
    fn hin_und_zurueck() {
        let ordner = std::env::temp_dir().join(format!("deskpulse-einstellungen-{}", std::process::id()));
        let datei = ordner.join("einstellungen.json");
        let neu = Einstellungen { begruesst: false, ..Default::default() };
        assert_eq!(Einstellungen::laden(&datei), neu, "ohne Datei ist es der erste Start");
        neu.sichern(&datei).unwrap();
        assert_eq!(Einstellungen::laden(&datei), neu);
        andere().sichern(&datei).unwrap();
        assert_eq!(Einstellungen::laden(&datei), andere());
        Einstellungen::default().sichern(&datei).unwrap();
        assert_eq!(Einstellungen::laden(&datei), Einstellungen::default());
        fs::remove_dir_all(ordner).unwrap();
    }

    #[test]
    fn kaputt_alt_und_neu() {
        for kaputt in ["", "{", "[]", "null", "7", "\u{0}", r#"{"aussehen":7,"ruhig":"ja","startbereich":-1,"signatur":[]}"#] {
            assert_eq!(Einstellungen::lesen(kaputt.as_bytes()), Einstellungen::default(), "{kaputt}");
        }
        assert_eq!(Einstellungen::lesen(&[0xFF, 0xFE]), Einstellungen::default());
        // Wie bei Outlook: Wer nichts eingestellt hat, kann auch ohne Verbindung lesen.
        assert!(Einstellungen::lesen(b"{}").lokal.is_none() && Einstellungen::lesen(br#"{"lokal":false}"#).lokal == Some(false));
        // Eine alte Datei kennt neue Felder nicht, eine neue hat welche, die es hier nicht gibt.
        let e = Einstellungen::lesen(br#"{"aussehen":"dunkel","startbereich":9,"spaeter":{"a":1},"hinweis_mail":false}"#);
        assert_eq!(e, Einstellungen { aussehen: Aussehen::Dunkel, hinweis_mail: false, ..Default::default() });
        assert_eq!(
            Einstellungen::lesen(br#"{"aussehen":"lila","ruhig":true}"#),
            Einstellungen { ruhig: true, ..Default::default() }
        );
    }

    #[test]
    fn schalter_gewinnen() {
        let e = Einstellungen { echt: true, startbereich: Some(2), ..Default::default() };
        assert_eq!(e.beginn(false, false, None), (true, 2));
        assert_eq!(e.beginn(false, true, None), (false, 2));
        assert_eq!(e.beginn(false, true, Some(4)), (false, 4));
        let e = Einstellungen::default();
        assert_eq!(e.beginn(false, false, None), (false, 0), "ohne alles bleibt es die Demo");
        assert_eq!(e.beginn(true, false, None), (true, 1));
        assert_eq!(e.beginn(true, false, Some(0)), (true, 0));
        assert_eq!(e.beginn(true, true, None), (false, 0));
    }

    #[test]
    fn nur_mails_und_kalender() {
        let mut e = Einstellungen { echt: true, startbereich: Some(TICKETS), ..Default::default() };
        assert_eq!([0, 1, 2, 3, 4, 5].map(|b| e.zeigt(b)), [true, true, true, false, false, true]);
        assert_eq!(e.beginn(false, false, None), (true, 1), "ein ausgeschalteter Bereich geht nicht auf");
        assert_eq!(e.beginn(false, false, Some(SYSTEME)), (true, SYSTEME), "der Schalter gewinnt");
        e.tickets = Some(true);
        assert_eq!(e.beginn(false, false, None), (true, TICKETS));
        assert!(!e.zeigt(SYSTEME));
    }

    #[test]
    fn geteilte_postfaecher() {
        assert_eq!(mailadresse(" Support@Firma.example ").as_deref(), Some("support@firma.example"));
        for t in ["", "support", "@firma.example", "a@", "a b@c", "a@b;c@d", "<a@b>"] {
            assert_eq!(mailadresse(t), None, "{t}");
        }
        assert_eq!(Einstellungen::lesen(br#"{"postfaecher":["a@b.example",7,"kaputt"]}"#).postfaecher, ["a@b.example"]);
    }

    #[test]
    fn adressen() {
        for (ein, port, aus) in [
            (" tickets.firma.example/ ", None, "https://tickets.firma.example"),
            ("HTTPS://Tickets.Firma.example/Zammad/", None, "https://tickets.firma.example/Zammad"),
            ("proxmox.firma.example", Some(8006), "https://proxmox.firma.example:8006"),
            ("https://proxmox.firma.example:443/", Some(8006), "https://proxmox.firma.example:443"),
            ("proxmox.firma.example/pve", Some(8006), "https://proxmox.firma.example:8006/pve"),
            ("http://127.0.0.1", Some(8006), "http://127.0.0.1:8006"),
            ("", Some(8006), "https://"),
        ] {
            assert_eq!(adresse_ordnen(ein, port), aus, "{ein}");
        }
    }
}
