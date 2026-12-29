use super::{bestand::Takt, *};
use crate::{Kopf, netz::probe::Band, zeit::Zeit};
use std::cell::Cell;

const U: &str = "0123456789ABCDEF0123456789ABCDEF";

fn d(antworten: &[(u32, &str)]) -> (Domino, crate::netz::probe::Gefragt) {
    let (b, g) = Band::neu(antworten);
    let mut d = Domino::neu(b, Arc::new(Gemeinsam::neu(None)), |_| 60);
    d.ich = Ich { name: "Pascal Beispiel".into(), adresse: "pascal@firma.example".into() };
    d.haupt = true;
    (d, g)
}

fn reihe(n: usize, ungelesen: bool) -> Value {
    json!({"@unid": format!("{n:032X}"), "@unread": ungelesen, "$98": "CN=Jana Weber/O=Firma", "$73": format!("Mail {n}"),
        "$70": format!("2026-12-28T{:02}:{:02}:00Z", n / 60 % 24, n % 60), "$Importance": "0.0"})
}

fn viele(ns: impl Iterator<Item = usize>) -> String {
    Value::Array(ns.map(|n| reihe(n, true)).collect()).to_string()
}

fn namen(s: &Stueck) -> Vec<&str> {
    s.mails.iter().map(|m| m.betreff.as_str()).collect()
}

fn id(n: usize, ordner: &str) -> String {
    format!("{n:032X}.{ordner}")
}

const FAECHER: &str = r#"[{"FolderId":"AA","View":"($Inbox)","DocumentCount":9,"UnreadCount":2,"DisplayName":"Inbox"},
    {"FolderId":"EE","View":"($All)","DocumentCount":99,"DisplayName":"All Documents"},
    {"FolderId":"BB","View":"Kunden","DocumentCount":3,"UnreadCount":1,"DisplayName":"Kunden"},
    {"FolderId":"CC","View":"Kunden\\Nord","DocumentCount":1,"UnreadCount":0,"DisplayName":"Nord","ParentId":"BB"},
    {"FolderId":"DD","View":"Kunden\\Süd","DocumentCount":0,"DisplayName":"Kunden\\Süd"},
    {"FolderId":"FF","View":"($JunkMail)","DocumentCount":4,"UnreadCount":4,"DisplayName":"Junk"}]"#;

#[test]
fn anmeldung() {
    let geheim = Geheim::neu("Grün \"1\"".encode_utf16().collect());
    let mit = |status, text: &str| {
        let (mut b, g) = Band::neu(&[(status, text)]);
        let r = ausweis::anmelden(&mut *b, "jana@firma.example", &geheim, "MAIL");
        (r, g.borrow()[0].clone())
    };
    let (r, gefragt) = mit(200, r#"{"bearer":"abc","expSeconds":1000}"#);
    assert_eq!(r, Ok(("abc".into(), Duration::from_secs(900))));
    assert!(gefragt.is_ascii() && gefragt.contains(r#"Gr\u00fcn \"1\""#) && gefragt.contains(r#""scope":"MAIL""#), "{gefragt}");
    // Länger als zwei Stunden traut die App keinem Ausweis.
    assert_eq!(mit(200, r#"{"bearer":"abc","expSeconds":99999}"#).0.unwrap().1, Duration::from_secs(6480));
    assert_eq!(mit(401, "{}").0, Err(Fehler::Anmeldung));
    assert_eq!(mit(403, "{}").0, Err(gesperrt()));
    assert_eq!(mit(404, "<html>").0, Err(api_aus()));
    assert_eq!(mit(200, "<html>").0, Err(api_aus()));
    assert!(matches!(mit(503, "").0, Err(Fehler::Netz(_))));
    assert!(matches!(mit(302, "").0, Err(Fehler::Unsicher(_))));
}

#[test]
fn listen_lesen() {
    let zone = |_| 60;
    let l = zeilen(&json!([reihe(5, true)]), EINGANG, zone).unwrap();
    assert_eq!((l[0].von.as_str(), l[0].betreff.as_str(), l[0].gelesen), ("Jana Weber", "Mail 5", false));
    assert_eq!(l[0].eingang.minute, 65, "in Ortszeit");
    let g = json!([{"@unid": U, "$82": ["CN=Tom/O=F", "mia@firma.example"], "$65": "Hin", "$62": "2026-12-28T10:00:00Z", "$106": "9.0"}]);
    let l = zeilen(&g, GESENDET, zone).unwrap();
    assert_eq!((l[0].von.as_str(), l[0].betreff.as_str()), ("Tom, mia@firma.example", "Hin"));
    // Im Papierkorb ist `$107` ein Datum und kein Name.
    let p = json!([{"@unid": U, "$107": "2026-12-28T12:00:00Z", "$74": "Weg", "$68": "2026-12-28T10:00:00Z"}]);
    let l = zeilen(&p, PAPIERKORB, zone).unwrap();
    assert_eq!((l[0].von.as_str(), l[0].betreff.as_str(), l[0].eingang.minute), ("", "Weg", 660));
    // Andere Spalten: Das Datum findet sich, geraten wird sonst nichts.
    let a = json!([{"@unid": U, "$1": "9.0", "$2": "Jana", "$3": "2026-12-28T10:00:00Z"}]);
    let l = zeilen(&a, EINGANG, zone).unwrap();
    assert_eq!((l[0].von.as_str(), l[0].eingang.minute), ("", 660));
    // Aus einer kaputten Liste wird nie ein leerer Ordner.
    for k in [json!({"message": "x"}), json!(["a", "b"]), json!([{"@unid": "../../x", "$70": "2026-12-28T10:00:00Z"}])] {
        assert!(zeilen(&k, EINGANG, zone).is_err(), "{k}");
    }
    assert_eq!(zeilen(&json!([]), EINGANG, zone), Ok(vec![]));
}

#[test]
fn ordner_als_baum() {
    let (mut d, g) = d(&[(200, FAECHER)]);
    let o = d.ordner().unwrap();
    let s: Vec<_> = o.iter().map(|o| (o.name.as_str(), o.tiefe, o.gesamt, o.ungelesen)).collect();
    let soll = [
        ("Posteingang", 0, 9, 2),
        ("Entwürfe", 0, 0, 0),
        ("Gesendete Elemente", 0, 0, 0),
        ("Junk-E-Mail", 0, 4, 4),
        ("Gelöschte Elemente", 0, 0, 0),
        ("Kunden", 0, 3, 1),
        ("Nord", 1, 1, 0),
        ("Süd", 1, 0, 0),
    ];
    assert_eq!(s, soll);
    d.ordner().unwrap();
    assert_eq!(*g.borrow(), ["GET /api/pim-v1/labels?includeUnreadCount=true "], "auf die Ordner wartet man nur einmal");
}

#[test]
fn eingang_in_stuecken() {
    let (mut d, g) = d(&[(200, &viele(0..300))]);
    let s = d.mails(EINGANG, 0, 100).unwrap();
    assert_eq!((s.mails.len(), s.mails[0].betreff.as_str(), s.ende), (100, "Mail 299", false));
    let s = d.mails(EINGANG, 100, 100).unwrap();
    assert_eq!(s.mails[0].betreff, "Mail 199");
    // Beim Auffrischen kommt alles mit, was die Oberfläche schon hat. Weiter hinten kann sich auch etwas getan haben.
    assert_eq!(d.mails(EINGANG, 0, 100).unwrap().mails.len(), 200);
    assert_eq!(g.borrow().len(), 1);
}

#[test]
fn neueste_ohne_zu_loeschen() {
    let (mut d, g) = d(&[(200, &viele(0..200)), (200, &viele((151..201).rev().filter(|n| *n != 180)))]);
    d.auffrischen(true).unwrap();
    let neu = d.stand().neu;
    d.auffrischen(false).unwrap();
    let s = d.mails(EINGANG, 0, 300).unwrap();
    assert_eq!(namen(&s)[..2], ["Mail 200", "Mail 199"]);
    assert!(namen(&s).contains(&"Mail 180"), "fehlt eine in den neuesten, ist sie noch lange nicht weg");
    assert_eq!((s.mails.len(), d.stand().neu), (201, neu + 1));
    assert!(g.borrow()[1].contains("column=$70&direction=des&count=50"), "{:?}", g.borrow());
}

#[test]
fn luecke_holt_alles() {
    let (mut d, g) = d(&[(200, &viele(0..100)), (200, &viele((130..180).rev())), (200, &viele(0..180))]);
    d.auffrischen(true).unwrap();
    d.auffrischen(false).unwrap();
    assert_eq!(d.mails(EINGANG, 0, 500).unwrap().mails.len(), 180, "80 neue auf einmal, keine fehlt");
    assert_eq!(g.borrow().len(), 3);
}

#[test]
fn woanders_geaendert() {
    let anders = Value::Array((0..100).filter(|n| *n != 98 && *n != 3).map(|n| reihe(n, n != 99)).collect()).to_string();
    let (mut d, _) = d(&[(200, &viele(0..100)), (200, &anders)]);
    d.auffrischen(true).unwrap();
    d.auffrischen(true).unwrap();
    let s = d.mails(EINGANG, 0, 200).unwrap();
    assert!(s.mails[0].gelesen && !s.mails[1].gelesen, "woanders gelesen");
    assert!(s.mails.len() == 98 && !namen(&s).contains(&"Mail 98") && !namen(&s).contains(&"Mail 3"), "woanders weg");
}

/// Während die Liste unterwegs ist, tut jemand etwas. Sie zeigt noch den Stand von davor.
struct Dazwischen {
    band: Box<Band>,
    tat: Box<dyn Fn()>,
    bei: usize,
    nr: Cell<usize>,
}

impl Leitung for Dazwischen {
    fn senden(&mut self, f: &Frage) -> Erg<crate::netz::Antwort> {
        let a = self.band.senden(f);
        if self.nr.replace(self.nr.get() + 1) == self.bei {
            (self.tat)();
        }
        a
    }
}

#[test]
fn alte_liste_macht_nichts_rueckgaengig() {
    let nachher = Value::Array((0..5).filter(|n| *n != 3).map(|n| reihe(n, n != 4)).collect()).to_string();
    let g = Arc::new(Gemeinsam::neu(None));
    let (band, gefragt) = Band::neu(&[(200, &viele(0..5)), (200, &viele((0..5).rev())), (200, &nachher)]);
    let g2 = g.clone();
    let tat = move || {
        let _l = Laeuft::neu(&g2);
        let mut s = auf(&g2.stand);
        s.gelesen(&format!("{:032X}", 4), EINGANG, true);
        s.verschoben(&format!("{:032X}", 3), EINGANG, PAPIERKORB);
    };
    let mut d = Domino::neu(Box::new(Dazwischen { band, tat: Box::new(tat), bei: 1, nr: Cell::new(0) }), g, |_| 0);
    d.auffrischen(true).unwrap();
    d.auffrischen(false).unwrap();
    let s = d.mails(EINGANG, 0, 10).unwrap();
    assert_eq!(namen(&s), ["Mail 4", "Mail 2", "Mail 1", "Mail 0"], "Mail 3 bleibt weg");
    assert!(s.mails[0].gelesen && !s.mails[1].gelesen);
    assert_eq!(gefragt.borrow().len(), 3, "die alte Liste zählt nicht, die App fragt noch einmal");
}

#[test]
fn abstaende() {
    let s = Duration::from_secs;
    let mut t = Takt::default();
    assert_eq!((t.kurz(), t.lang()), (s(30), s(600)));
    let mut kurz = vec![];
    for _ in 0..6 {
        t.antwort(true);
        kurz.push((t.kurz().as_secs(), t.lang().as_secs()));
    }
    assert_eq!(kurz, [(60, 1200), (120, 2400), (240, 3600), (300, 3600), (300, 3600), (300, 3600)]);
    (0..4).for_each(|_| t.antwort(false));
    assert!(t.langsam());
    t.antwort(true);
    (0..4).for_each(|_| t.antwort(false));
    assert!(t.langsam(), "fünf schnelle am Stück");
    t.antwort(false);
    assert_eq!(t, Takt::default());
    let (mut d, _) = d(&[(503, ""), (429, "")]);
    assert!(matches!(d.auffrischen(true), Err(Fehler::Netz(_))) && d.gebremst);
    assert!(d.auffrischen(true).is_err());
    assert_eq!(d.stand().takt.kurz(), s(120));
}

#[test]
fn mails_aendern() {
    let (mut d, g) = d(&[
        (200, FAECHER),
        (200, &viele(0..6)),
        (200, "{}"),
        (
            200,
            r#"{"movedIds":[{"statusCode":200,"unid":"00000000000000000000000000000004"},{"statusCode":404,"unid":"00000000000000000000000000000003"}]}"#,
        ),
        (200, "{}"),
        (200, "{}"),
        (200, "{}"),
    ]);
    d.ordner().unwrap();
    d.mails(EINGANG, 0, 10).unwrap();
    assert_eq!(d.aendern(&id(5, EINGANG), Tat::Gelesen(true), ""), Ok(None));
    let r = d.aendern_viele(&[id(4, EINGANG), id(3, EINGANG)], Tat::Nach(1), "BB");
    assert_eq!(r, [Ok(Some(id(4, "BB"))), Err(weg())], "eine fehlte, die andere liegt jetzt dort");
    assert_eq!(d.aendern(&id(2, EINGANG), Tat::Nach(1), PAPIERKORB), Ok(Some(id(2, PAPIERKORB))));
    // Aus dem Papierkorb geht es erst zurück und dann weiter.
    assert_eq!(d.aendern(&id(9, PAPIERKORB), Tat::Nach(1), "CC"), Ok(Some(id(9, "CC"))));
    assert!(matches!(d.aendern(&id(1, PAPIERKORB), Tat::Weg, ""), Err(Fehler::Fehlt(_))));
    assert!(d.aendern("x/../y.($Inbox)", Tat::Gelesen(true), "").is_err());
    let o = d.ordner().unwrap();
    let zahl = |n: &str| o.iter().find(|o| o.name == n).map(|o| (o.gesamt, o.ungelesen)).unwrap();
    assert_eq!((zahl("Posteingang"), zahl("Kunden")), ((4, 3), (4, 2)));
    let g = g.borrow();
    let tat = |i: usize| g[i].replace("0000000000000000000000000000000", "");
    assert_eq!(tat(2), r#"PATCH /api/pim-v1/messages {"unreadOff":["5"]}"#);
    assert_eq!(tat(3), r#"PATCH /api/pim-v1/messages/BB {"move":["4","3"]}"#);
    assert_eq!(tat(4), r#"PATCH /api/pim-v1/messages {"softDeleteOn":["2"]}"#);
    assert_eq!(tat(5), r#"PATCH /api/pim-v1/messages {"softDeleteOff":["9"]}"#);
    assert_eq!(tat(6), r#"PATCH /api/pim-v1/messages/CC {"move":["9"]}"#);
}

#[test]
fn eine_fehlt_die_anderen_gehen() {
    let (mut d, _) = d(&[(404, "{}"), (200, "{}"), (404, "{}")]);
    let r = d.aendern_viele(&[id(1, EINGANG), id(2, EINGANG)], Tat::Fahne(Fahne::Offen(None)), "");
    assert_eq!(r, [Ok(None), Err(weg())]);
}

fn mail(an: &str) -> Ausgang {
    Ausgang { an: vec![an.into()], betreff: "Grüße".into(), text: "Schön".into(), ..Ausgang::default() }
}

fn verschickt(g: &str) -> String {
    String::from_utf8(BASE64_STANDARD.decode(g.rsplit(' ').next().unwrap()).unwrap()).unwrap()
}

#[test]
fn senden_und_antworten() {
    let alt = BASE64_STANDARD.encode("From: jana@firma.example\r\nSubject: Alt\r\nMessage-ID: <7@a>\r\n\r\nFrage");
    let da = format!(r#"{{"@meta":{{"unid":"{U}"}}}}"#);
    let (mut d, g) = d(&[(200, &alt), (201, &da), (200, "{}"), (200, "{}")]);
    let a = Ausgang {
        bcc: vec!["mia@firma.example".into()],
        auf: Some((id(1, EINGANG), deskpulse_kern::mail::Antwort::Absender)),
        alt: Some(id(2, ENTWUERFE)),
        ..mail("jana@firma.example")
    };
    d.senden(&a).unwrap();
    let g = g.borrow();
    assert!(
        g[1].starts_with("POST /api/pim-v1/message {") && g[1].is_ascii() && g[1].contains(r#""bccto":["mia@firma.example"]"#)
    );
    assert!(g[2].starts_with(&format!("PUT /api/pim-v1/message/{U}/mime?send=true ")), "{}", g[2]);
    let m = verschickt(&g[2]);
    assert!(m.contains("In-Reply-To: <7@a>") && m.contains("Subject: =?") && !m.contains("mia@"), "{m}");
    assert!(g[3].contains("softDeleteOn"), "der alte Entwurf geht danach weg");
}

#[test]
fn nie_zweimal_senden() {
    let da = format!(r#"{{"unid":"{U}"}}"#);
    // Die Verbindung reißt ab: Vielleicht ist sie draußen. Kein zweiter Versuch, und der Entwurf bleibt liegen.
    let (mut a, g) = d(&[(201, &da)]);
    assert_eq!(a.senden(&mail("tom@firma.example")), Err(Fehler::Fehlt(vielleicht_gesendet().into())));
    assert_eq!(g.borrow().len(), 2);
    // Eine klare Absage: Dann räumt die App ihren Entwurf weg.
    let (mut a, g) = d(&[(201, &da), (400, r#"{"message":"nein"}"#), (200, "{}")]);
    assert!(matches!(a.senden(&mail("tom@firma.example")), Err(Fehler::Abgelehnt(..))));
    assert!(g.borrow()[2].contains("softDeleteOn"));
    // Was gar nicht gehen kann, fragt den Server nicht.
    let (mut a, g) = d(&[]);
    let spaeter = Some(Zeit::neu(Datum::neu(2999, 1, 1).unwrap(), 0));
    for m in [
        Ausgang { betreff: " ".into(), ..mail("tom@firma.example") },
        Ausgang { spaeter, ..mail("tom@firma.example") },
        Ausgang { postfach: Some("support@firma.example".into()), ..mail("tom@firma.example") },
    ] {
        assert!(matches!(a.senden(&m), Err(Fehler::Fehlt(_))));
    }
    assert!(g.borrow().is_empty());
}

#[test]
fn oeffnen_lernt_dazu() {
    let roh = "From: \"Jana Weber\" <jana@firma.example>\r\nSubject: Neu\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nHallo zusammen";
    let (mut d, _) = d(&[
        (200, &json!([{"@unid": format!("{:032X}", 1), "$9": "2026-12-28T10:00:00Z"}]).to_string()),
        (200, roh),
        (200, r#"{"FollowUpStatus":"2","quickFlagStatus":true}"#),
    ]);
    let kopf = |d: &mut Domino| -> Kopf { d.mails(EINGANG, 0, 10).unwrap().mails.remove(0) };
    assert_eq!(kopf(&mut d).betreff, "");
    let b = d.mail(&id(1, EINGANG)).unwrap();
    assert_eq!(b.adresse, "jana@firma.example");
    let k = kopf(&mut d);
    assert_eq!((k.von.as_str(), k.betreff.as_str(), k.vorschau.as_str()), ("Jana Weber", "Neu", "Hallo zusammen"));
    assert_eq!((k.fahne, k.anhang, d.stand().gelernt_neu), (Fahne::Offen(None), false, true));
}

/// Manche Server könnten eine Mail gelesen machen, nur weil sie jemand holt.
#[test]
fn laden_macht_nicht_gelesen() {
    let roh = "From: a@b.example\r\n\r\nx";
    let gelesen = Value::Array(vec![reihe(1, false), reihe(2, true)]).to_string();
    let (mut d, g) =
        d(&[(200, &viele(1..3)), (200, roh), (200, "{}"), (200, &gelesen), (200, "{}"), (200, roh), (200, "{}"), (200, "{}")]);
    d.mails(EINGANG, 0, 10).unwrap();
    d.mail(&id(1, EINGANG)).unwrap();
    d.mail(&id(2, EINGANG)).unwrap();
    let g = g.borrow();
    let zurueck: Vec<_> = g.iter().filter(|f| f.contains("unreadOn")).collect();
    assert_eq!(zurueck.len(), 2, "{g:?}");
    assert_eq!(g.len(), 8, "geprüft wird nur einmal");
    drop(g);
    assert!(!d.mails(EINGANG, 0, 10).unwrap().mails[0].gelesen);
}

#[test]
fn absagen() {
    let mit = |s, t: &str| d(&[(s, t)]).0.mails(EINGANG, 0, 1).unwrap_err();
    assert_eq!(mit(403, "{}"), gesperrt());
    assert_eq!(mit(404, "<html>"), api_aus());
    assert!(matches!(mit(200, "[{\"@unid\":\"12"), Fehler::Antwort(_)));
    assert!(matches!(mit(302, ""), Fehler::Unsicher(_)));
    assert!(matches!(mit(500, "{}"), Fehler::Netz(_)));
}

#[test]
fn ordner_mit_umlaut() {
    let neu = |n: &str| json!({"FolderId": "77", "View": n, "DisplayName": n}).to_string();
    let (mut a, g) = d(&[(200, FAECHER), (200, &neu("GrÃ¶ÃŸe")), (200, "{}")]);
    assert!(matches!(a.ordner_anlegen(Some("BB"), None, "Größe"), Err(Fehler::Fehlt(s)) if s.contains("Umlaute")));
    assert_eq!(g.borrow()[1], r#"POST /api/pim-v1/label {"DisplayName":"Gr\u00f6\u00dfe","ParentId":"BB"}"#);
    assert_eq!(g.borrow()[2], "DELETE /api/pim-v1/label/77?documentdeletion=NONE ");
    let (mut a, _) = d(&[(200, FAECHER), (200, &neu("Größe"))]);
    a.ordner_anlegen(None, None, "Größe").unwrap();
    let (mut a, _) = d(&[(200, FAECHER)]);
    assert!(a.ordner_anlegen(None, None, "kunden").is_err());
    assert!(
        a.ordner_umbenennen("AA", "X").is_err() && a.ordner_verschieben("BB", "CC").is_err(),
        "Eingang fest, nicht in sich selbst"
    );
}

#[test]
fn volltext_worte() {
    let was = |t: &str| suchen::suchtext(&deskpulse_kern::suche::Frage::lesen(t, Datum::neu(2026, 12, 29).unwrap()));
    assert_eq!(was("Größe mappe"), "größe* AND mappe*");
    assert_eq!(
        was("and von:jana betreff:\"neue Mappe\""),
        "\"and\" AND [From] CONTAINS jana* AND [Subject] CONTAINS \"neue mappe\""
    );
    // Nichts davon wird zu einem Befehl.
    assert_eq!(was("a\\)](b"), "\"a b\"");
    assert_eq!(was("ab:1.12. ??"), "");
}

#[test]
fn getipptes_steht_nie_in_der_abfrage() {
    let f = suchen::tippfrage("o'neil");
    assert!(!text(&f, "query").contains("neil"));
    assert_eq!((text(&f["variables"], "ab"), text(&f["variables"], "klein")), ("O'neil", "o'neil"));
}

#[test]
fn ohne_volltext_sucht_die_app_selbst() {
    let (mut d, g) = d(&[(500, r#"{"message":"not indexed"}"#), (200, &viele(1..=3))]);
    let t = d.suchen("mail 2", &[EINGANG.into()], 50).unwrap();
    assert_eq!((t.mails.len(), t.mails[0].1.betreff.as_str(), t.fehlen), (1, "Mail 2", 1));
    // Der Server hat keinen Index, also fragt ihn niemand gleich noch einmal.
    assert_eq!(d.suchen("jana", &[EINGANG.into()], 50).unwrap().mails.len(), 3);
    assert_eq!(g.borrow().iter().filter(|f| f.contains("/search")).count(), 1);
}

#[test]
fn volltext_trifft_auch_im_text() {
    let treffer = format!(r#"{{"count":1,"result":[{{"@meta":{{"unid":"{:032X}"}}}}]}}"#, 2);
    let (mut d, _) = d(&[(200, &treffer), (200, &viele(1..=3))]);
    let t = d.suchen("kaffee", &[EINGANG.into()], 50).unwrap();
    assert_eq!((t.mails.len(), t.mails[0].1.betreff.as_str(), t.fehlen, t.mehr), (1, "Mail 2", 0, false));
}

#[test]
fn leute_aus_mails_ohne_adressbuch() {
    let (mut d, g) = d(&[]);
    d.stand().leute.insert("mia@firma.example".into(), "Mia Sørensen".into());
    let namen = |l: Vec<Person>| l.into_iter().map(|p| p.name).collect::<Vec<_>>();
    assert_eq!(namen(d.personen("mia fir").unwrap()), ["Mia Sørensen"]);
    assert!(d.personen("tom").unwrap().is_empty() && d.personen(" ").unwrap().is_empty());
    assert!(g.borrow().is_empty());
    assert_eq!(d.hinweis(), Some("Firmen-Adressbuch: nicht freigegeben"));
}

#[test]
fn adressbuch_heisst_wie_eingestellt() {
    assert_eq!(suchen::buch_aus(""), "directory");
    assert_eq!(suchen::buch_aus("adressbuch=dominodirectory"), "dominodirectory");
    assert_eq!(suchen::buch_aus("adressbuch="), "");
}

#[test]
fn geteiltes_postfach_steht_in_jeder_frage() {
    let (mut d, g) = d(&[(200, "[]"), (403, "{}"), (403, "{}")]);
    d.g = Arc::new(Gemeinsam { postfach: Some("info+a@firma.example".into()), ..Gemeinsam::neu(None) });
    d.frage("/inbox?count=1").unwrap();
    assert_eq!(d.roh(U), Err(nicht_deins()));
    assert_eq!(d.tun("PATCH", "/messages", &json!({})), Err(nicht_deins()));
    assert!(g.borrow()[0].contains("/inbox?count=1&mailboxid=info%2Ba%40firma.example"), "{:?}", g.borrow());
    assert!(g.borrow()[1].contains("/mime?mailboxid=") && g.borrow()[2].contains("/messages?mailboxid="));
    assert!(matches!(d.senden(&Ausgang::default()), Err(Fehler::Fehlt(_))));
}

#[test]
fn eigene_saetze_ohne_vorsatz() {
    for satz in [vielleicht_gesendet(), schon_abgelehnt()] {
        assert_eq!(Fehler::Fehlt(satz.into()).text(), satz);
    }
    assert!(nicht_deins().text().starts_with("Geht hier nicht: "));
}
