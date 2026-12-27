//! Erfundene Daten. Nichts davon gibt es wirklich.

use crate::{
    datum::{Datum, Minute},
    frei::{Lage, Zeitraum},
    kalender::{Buch, Kalender, Raum, Termin},
    mail::{Anhang, Art, Einladung, Fahne, Inhalt, Konto, Mail, Ordner, Postfach, Zusage},
    tag::{self, Sache, Tag},
};
use crate::{t, tf};

fn sache(titel: &str, wo: &str, stand: &str, dringend: bool, seit: f32) -> Sache {
    Sache { titel: titel.into(), wo: wo.into(), stand: stand.into(), dringend, seit }
}

fn termin(titel: &str, von: f32, bis: f32) -> tag::Termin {
    tag::Termin { titel: titel.into(), von, bis }
}

pub fn arbeit() -> Tag {
    let t = HEUTE.teile().2;
    Tag {
        datum: tf!("{}, {t}. {}", crate::datum::wochentag(HEUTE.wochentag()), crate::datum::monat(12); t),
        jetzt: 13.0,
        sachen: vec![
            sache(t!("Drucker im Lager druckt nicht"), t!("Nordwind, seit 9:10 Uhr"), t!("Dringend"), true, 9.2),
            sache(t!("Neues Notebook für Jana"), t!("Nordwind, seit gestern"), t!("Neu"), false, 11.3),
        ],
        termine: vec![termin(t!("Wochenrunde"), 14.75, 16.25), termin(t!("Anruf mit Nordwind"), 17.5, 18.5)],
    }
}

const LEUTE: [(&str, &str); 6] = [
    ("Jana Weber", "jana@nordwind.example"),
    ("Tom Öztürk", "tom@nordwind.example"),
    ("Lager Süd", "lager@nordwind.example"),
    ("Mia Köhler", "mia@example.org"),
    ("Hausverwaltung Groß", "post@verwaltung.example"),
    ("Zoë 🌿 Gärtnerei", "zoe@garten.example"),
];

const THEMEN: [(&str, &str); 6] = [
    ("Neues Notebook", "Kann ich das Notebook morgen früh bei dir abholen?"),
    ("Küche im Büro", "Die Spülmaschine ist wieder heil. Bitte räumt eure Tassen ein."),
    ("Drucker im Lager", "Er zieht das Papier schief ein und bleibt dann stehen."),
    ("Rückfrage zum Angebot", "Passt der Preis auch bei zwölf Stück?"),
    ("Schlüssel für den Keller", "Der zweite Schlüssel liegt jetzt vorne am Empfang."),
    ("Termin am Freitag", "Können wir auf 10 Uhr schieben? Der Zug kommt später."),
];

/// In der Probe ist immer dieser Tag, der 23.12.2026.
pub const HEUTE: Datum = Datum(20_810);
/// Und immer ein Uhr.
pub const JETZT: Minute = 13 * 60;

fn konten() -> (Vec<Konto>, Vec<Ordner>) {
    use Art::*;
    let baum: [&[(&str, Art, usize)]; 2] = [
        &[
            (t!("Posteingang"), Eingang, 0),
            (t!("Kunden"), Eigen, 1),
            ("Nordwind", Eigen, 2),
            (t!("Gärtnerei Zoë"), Eigen, 2),
            (t!("Projekte"), Eigen, 1),
            (t!("Entwürfe"), Entwuerfe, 0),
            (t!("Gesendete Elemente"), Gesendet, 0),
            (t!("Archiv"), Archiv, 0),
            (t!("Junk-E-Mail"), Junk, 0),
            (t!("Gelöschte Elemente"), Geloescht, 0),
        ],
        &[
            (t!("Posteingang"), Eingang, 0),
            (t!("Rechnungen"), Eigen, 1),
            (t!("Entwürfe"), Entwuerfe, 0),
            (t!("Gesendete Elemente"), Gesendet, 0),
            (t!("Archiv"), Archiv, 0),
            (t!("Junk-E-Mail"), Junk, 0),
            (t!("Gelöschte Elemente"), Geloescht, 0),
        ],
    ];
    let konto = |name: &str, adresse: &str| Konto { name: name.into(), adresse: adresse.into(), zu: false };
    let ordner = baum.iter().enumerate().flat_map(|(konto, liste)| {
        liste.iter().map(move |&(name, art, tiefe)| Ordner { konto, name: name.into(), art, tiefe, zu: false })
    });
    (vec![konto(ICH, ICH), konto("support@firma.example", "support@firma.example")], ordner.collect())
}

const ICH: &str = "pascal@firma.example";

/// So viele Mails wie gewünscht, immer dieselben. Die zweite im Posteingang ist die aufwendige HTML-Mail.
pub fn postfach(anzahl: usize) -> Postfach {
    let (konten, ordner) = konten();
    let mails = (0..anzahl).map(|i| mail(i, &konten)).collect();
    let mut p = Postfach::neu(konten, ordner, mails, HEUTE);
    // Der eigene Posteingang und der vom Support.
    p.favoriten = vec![0, 10];
    p
}

fn mail(i: usize, konten: &[Konto]) -> Mail {
    // Heute zwölf, gestern achtzehn, davor neun am Tag.
    let tag = HEUTE
        + -(match i {
            0..12 => 0,
            12..30 => 1,
            _ => 2 + (i as i32 - 30) / 9,
        });
    let platz = match i {
        0..12 => i,
        12..30 => i - 12,
        _ => (i - 30) % 9,
    };
    let uhr = format!("{}:{:02}", 18 - platz.min(12) - if i < 12 { 6 } else { 0 }, 59 - (i * 17 + 5) % 60);
    if i == 1 {
        return Mail {
            id: String::new(),
            von: t!("Nordwind Neuigkeiten").into(),
            adresse: "neues@nordwind.example".into(),
            an: vec![ICH.to_string().into()],
            cc: vec![],
            bcc: vec![],
            betreff: t!("Dein Rückblick im Dezember").into(),
            vorschau: t!("Zahlen, neue Geräte und die Öffnungszeiten über die Feiertage.").into(),
            tag,
            uhr,
            inhalt: Inhalt::Html(html_mail().into()),
            gelesen: false,
            fahne: Fahne::Keine,
            beantwortet: false,
            kategorien: vec![],
            wichtig: false,
            unterhaltung: String::new(),
            einladung: None,
            gefaelscht: false,
            innen: false,
            quittung: false,
            spaeter: None,
            antwort_an: vec![],
            anhang: false,
            anhaenge: vec![],
            ordner: 0,
        };
    }
    if i == 6 {
        return Mail {
            id: String::new(),
            von: "Jana Weber".into(),
            adresse: "jana.weber@firma.example".into(),
            an: vec![ICH.to_string().into()],
            cc: vec![],
            bcc: vec![],
            betreff: t!("Planung fürs neue Jahr").into(),
            vorschau: t!("Eine Stunde, danach gibt es Kuchen.").into(),
            tag,
            uhr,
            inhalt: Inhalt::Text(t!("Hallo zusammen,\n\neine Stunde für den Plan, danach gibt es Kuchen.\n\nJana").into()),
            gelesen: true,
            fahne: Fahne::Keine,
            beantwortet: false,
            kategorien: vec![],
            wichtig: false,
            unterhaltung: String::new(),
            einladung: Some(Einladung {
                termin: "demo".into(),
                wann: tf!("{}, 10:00 bis 11:00", (HEUTE + 14).lang()),
                ort: "Elbe".into(),
                meine: Zusage::Offen,
                abgesagt: false,
                selbst: false,
                leitet: Some("jana.weber@firma.example".to_string().into()),
            }),
            gefaelscht: false,
            innen: false,
            quittung: false,
            spaeter: None,
            antwort_an: vec![],
            anhang: false,
            anhaenge: vec![],
            ordner: 0,
        };
    }
    let (von, adresse) = LEUTE[i % LEUTE.len()];
    let von = t!(von);
    let (betreff, satz) = THEMEN[(i / LEUTE.len() + i) % THEMEN.len()];
    let (betreff, satz) = (t!(betreff), t!(satz));
    // Die ersten Mails liegen im Posteingang, danach verteilt es sich.
    let ordner = if i < 8 { 0 } else { [0, 2, 0, 10, 0, 4, 7, 0, 3, 11, 0, 8, 0, 10, 9][i % 15] };
    let ich = &konten[usize::from(ordner >= 10)].adresse;
    let mut an = vec![ich.clone()];
    if i.is_multiple_of(3) {
        an.push(LEUTE[(i + 1) % LEUTE.len()].1.into());
    }
    Mail {
        id: String::new(),
        von: von.into(),
        adresse: adresse.into(),
        an: an.into_iter().map(Into::into).collect(),
        cc: vec![],
        bcc: vec![],
        betreff: if i < 12 { betreff.into() } else { format!("{betreff} ({i})") },
        vorschau: satz.into(),
        tag,
        uhr,
        inhalt: Inhalt::Text(tf!(
            "Hallo Pascal,\n\n{satz}\n\nFalls du Fragen hast, melde dich einfach. Ich bin heute bis 16 Uhr da, \
             danach erreichst du mich am besten morgen früh.\n\nViele Grüße\n{von}"; satz, von)),
        gelesen: !i.is_multiple_of(5),
        fahne: if i == 3 { Fahne::Offen(None) } else { Fahne::Keine },
        beantwortet: i % 7 == 4,
        kategorien: if i % 9 == 2 { vec![t!("Wichtiger Kunde").into()] } else { vec![] },
        wichtig: i == 7,
        unterhaltung: String::new(),
        einladung: None,
        gefaelscht: false,
        innen: false,
        quittung: false,
        spaeter: None,
        antwort_an: vec![],
        anhang: i % 6 == 3,
        anhaenge: if i % 6 == 3 {
            let a = |name: &str, byte| Anhang { id: String::new(), name: name.into(), byte };
            vec![a(t!("Angebot Januar.pdf"), 130_000), a(t!("Stückliste.xlsx"), 24_000), a(t!("Werkbank.jpg"), 1_900_000)]
        } else {
            vec![]
        },
        ordner,
    }
}

pub fn buch() -> Buch {
    let k = |name: &str| Kalender::eigener(name);
    let r = |name: &str, info: &str| Raum {
        name: name.into(),
        info: info.into(),
        adresse: format!("{}@firma.example", name.to_lowercase()),
        an: false,
    };
    let t = |tag: i32, von: Minute, bis: Minute, kalender: usize, titel: &str, ort: &str| Termin {
        id: 0,
        titel: titel.into(),
        ort: ort.into(),
        kalender,
        tag: HEUTE + tag,
        von,
        bis,
        ganztags: von == bis,
        erinnerung: (von != bis).then_some(15),
        ..Default::default()
    };
    Buch::neu(
        vec![k(t!("Pascal")), k(t!("Team")), k(t!("Feiertage"))],
        vec![
            r("Elbe", t!("8 Plätze, Bildschirm")),
            r("Alster", t!("6 Plätze, Bildschirm")),
            r("Weser", t!("12 Plätze, Kamera")),
            r(t!("Telefonbox"), t!("1 Platz")),
        ],
        vec![
            t(-2, 540, 600, 1, t!("Wochenstart"), "Weser"),
            t(-2, 780, 840, 0, t!("Angebot Nordwind"), ""),
            t(-1, 570, 660, 0, t!("Server umziehen"), ""),
            t(-1, 600, 690, 1, t!("Bewerbungsgespräch"), "Alster"),
            t(-1, 840, 900, 1, t!("Technikrunde"), "Elbe"),
            t(0, 540, 570, 1, t!("Kurz abstimmen"), "Elbe"),
            t(0, 630, 720, 1, t!("Planung Januar"), "Weser"),
            t(0, 660, 690, 0, t!("Rückruf Mia Köhler"), t!("Telefonbox")),
            t(0, 885, 975, 1, t!("Wochenrunde"), "Elbe"),
            t(0, 1050, 1110, 0, t!("Anruf mit Nordwind"), ""),
            t(1, 0, 0, 2, t!("Heiligabend"), ""),
            t(1, 540, 600, 0, t!("Letzte Sicherung prüfen"), ""),
            t(2, 0, 0, 2, t!("1. Weihnachtstag"), ""),
            t(3, 0, 0, 2, t!("2. Weihnachtstag"), ""),
            t(5, 600, 660, 1, t!("Jahresabschluss"), "Weser"),
            t(6, 780, 870, 0, t!("Notebook für Jana einrichten"), t!("Lager")),
            t(9, 0, 0, 2, t!("Neujahr"), ""),
        ],
    )
}

/// Mit Absicht schwierig: verschachtelte Tabellen, Farben, Skript, Formular und ein Zählbild aus dem Netz.
pub const HTML_MAIL: &str = include_str!("mail.html");

fn html_mail() -> &'static str {
    if crate::sprache::englisch() { include_str!("mail.en.html") } else { HTML_MAIL }
}

/// Das Adressbuch der Demo. Jedes Wort muss vorkommen.
pub fn leute(text: &str) -> Vec<(&'static str, &'static str)> {
    let text = text.to_lowercase();
    let passt = |(n, a): &(&str, &str)| text.split_whitespace().all(|w| n.to_lowercase().contains(w) || a.contains(w));
    LEUTE.into_iter().map(|(n, a)| (t!(n), a)).filter(passt).collect()
}

/// Erfundene Zeiten, je Adresse andere: beschäftigt, im Urlaub oder frei.
pub fn zeiten(adresse: &str, heute: Datum) -> Vec<Zeitraum> {
    let z = |tag, a, b, lage| Zeitraum { von: (heute + tag, a), bis: (heute + tag, b), lage };
    match adresse.bytes().next().unwrap_or(0) % 3 {
        // Ganztägig belegt, damit auch abends etwas zu sehen ist.
        0 => vec![Zeitraum { von: (heute + -1, 0), bis: (heute + 6, 0), lage: Lage::Abwesend }],
        1 => vec![z(0, 540, 600, Lage::Beschaeftigt), z(0, 750, 960, Lage::Beschaeftigt), z(1, 600, 660, Lage::Beschaeftigt)],
        _ => vec![z(0, 480, 570, Lage::Beschaeftigt), z(0, 900, 960, Lage::Vorbehalt), z(1, 540, 600, Lage::Beschaeftigt)],
    }
}
