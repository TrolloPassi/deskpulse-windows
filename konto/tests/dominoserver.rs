//! Die Domino-Anbindung an dem Server aus `werkzeug/dominoserver.py`. Das ist KEIN echter Domino: Er stellt nach, was HCL
//! beschreibt und andere beobachtet haben. Geht hier alles, heißt das noch nicht, dass es an einem echten geht.
//!
//! ```text
//! python werkzeug/dominoserver.py --neu
//! cargo test -p deskpulse-konto --test dominoserver -- --ignored --test-threads=1
//! ```

use deskpulse_kern::mail::{Antwort, Art, Fahne, Inhalt, Tat};
use deskpulse_konto::{
    Ausgang, Erg, Fehler, Kopf, Meldung, Server,
    domino::{self, Domino},
    mehrere::Mehrere,
    netz::Geheim,
    ruhe, testserver,
    zeit::windows_zone,
};
use serde_json::{Value, json};
use std::{
    sync::mpsc::{Receiver, channel},
    time::{Duration, Instant},
};

const EIN: &str = "($Inbox)";
const KORB: &str = "($SoftDeletions)";

fn steuern(was: Value) -> Value {
    testserver::domino_steuern(&was).unwrap()
}

/// Wieder alles normal, auch wenn der Test davor mittendrin aufhörte.
fn normal() {
    let namen: Vec<String> = steuern(json!({}))["stoerung"].as_object().unwrap().keys().cloned().collect();
    let aus: serde_json::Map<_, _> = namen.into_iter().map(|n| (n, Value::Null)).collect();
    steuern(json!({"stoerung": aus, "vergessen": true}));
    steuern(json!({"stoerung": {"zustellen": 0.2}}));
}

/// Kein Passwort ging zweimal falsch hinaus, und jede Frage passt zu HCLs Beschreibung.
fn sauber() {
    let s = steuern(json!({}));
    assert_eq!((&s["doppelt"], &s["fehler"]), (&json!(0), &json!([])));
}

fn als(name: &str) -> Domino {
    testserver::als_domino(name, windows_zone, false).unwrap().0
}

fn liste(d: &mut Domino, ordner: &str) -> Vec<Kopf> {
    d.mails(ordner, 0, 5000).unwrap().mails
}

fn finden(d: &mut Domino, ordner: &str, betreff: &str) -> Option<Kopf> {
    liste(d, ordner).into_iter().find(|k| k.betreff == betreff)
}

/// Mit einer eigenen Verbindung, die noch nichts weiß.
fn warten(name: &str, ordner: &str, betreff: &str) -> Kopf {
    let ab = Instant::now();
    loop {
        if let Some(k) = finden(&mut als(name), ordner, betreff) {
            return k;
        }
        assert!(ab.elapsed() < Duration::from_secs(8), "{betreff} fehlt in {ordner} bei {name}");
        std::thread::sleep(Duration::from_millis(200));
    }
}

fn neu(was: &str) -> String {
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis();
    format!("{was} ü {t}")
}

fn mail(an: &str, betreff: &str) -> Ausgang {
    let an = vec![format!("{an}@firma.example")];
    Ausgang { an, betreff: betreff.into(), text: "Schöne Grüße".into(), ..Ausgang::default() }
}

fn eigener(d: &mut Domino, name: &str) -> String {
    d.ordner().unwrap().into_iter().find(|o| o.name == name).unwrap().id
}

/// Eine Wache in ihrem eigenen Faden, sie steht schon.
fn wache(d: &Domino) -> Receiver<Meldung> {
    let (hin, her) = channel();
    let w = d.wache().unwrap();
    std::thread::spawn(move || w(&mut |m| hin.send(m).is_ok()));
    assert_eq!(her.recv_timeout(Duration::from_secs(10)), Ok(Meldung::Steht));
    her
}

/// Holt DeskPulse nach vorn, sobald die letzte Frage alt genug ist, und wartet auf die Meldung.
fn nach_vorn(her: &Receiver<Meldung>) {
    std::thread::sleep(Duration::from_millis(5200));
    ruhe::nach_vorn();
    assert_eq!(her.recv_timeout(Duration::from_secs(5)), Ok(Meldung::Mails));
}

#[test]
#[ignore = "braucht werkzeug/dominoserver.py"]
fn mails() {
    normal();
    let (mut ich, wer) = testserver::als_domino("pascal", windows_zone, false).unwrap();
    assert_eq!((wer.name.as_str(), wer.adresse.as_str()), ("Pascal Beispiel", "pascal@firma.example"));
    let o = ich.ordner().unwrap();
    assert!(
        [Art::Eingang, Art::Entwuerfe, Art::Gesendet, Art::Junk, Art::Geloescht].iter().all(|a| o.iter().any(|o| o.art == *a))
    );

    // Senden mit Anhang, offener und heimlicher Kopie. Umlaute kommen heil an, obwohl der Server sie in JSON kaputtmacht.
    let betreff = neu("Angebot");
    let datei = ("Maße für dich.txt".to_string(), "3 €".as_bytes().to_vec());
    let a = Ausgang {
        cc: vec!["tom@firma.example".into()],
        bcc: vec!["mia@firma.example".into()],
        dateien: vec![datei.clone()],
        ..mail("jana", &betreff)
    };
    ich.senden(&a).unwrap();
    let mut jana = als("jana");
    let k = warten("jana", EIN, &betreff);
    assert_eq!((k.gelesen, k.von.as_str()), (false, "Pascal Beispiel"));
    let b = jana.mail(&k.id).unwrap();
    assert!(matches!(&b.inhalt, Inhalt::Html(t) if t.contains("Schöne Grüße")));
    assert_eq!((b.an.len(), b.cc.len(), b.bcc.len()), (1, 1, 0), "von der heimlichen Kopie steht nirgends etwas");
    assert_eq!((b.anhaenge[0].name.as_str(), jana.anhang(&b.anhaenge[0].id).unwrap()), (datei.0.as_str(), datei.1));
    assert!(jana.mail_datei(&k.id).unwrap().starts_with(b"From:"));
    warten("mia", EIN, &betreff);
    assert!(finden(&mut ich, "($Sent)", &betreff).is_some() && finden(&mut ich, "($Drafts)", &betreff).is_none());
    let k2 = finden(&mut jana, EIN, &betreff).unwrap();
    assert!(!k2.gelesen && k2.anhang && k2.vorschau.starts_with("Schöne"), "Laden allein macht nicht gelesen");

    // Antworten
    let re = format!("AW: {betreff}");
    jana.senden(&Ausgang { auf: Some((k.id.clone(), Antwort::Absender)), ..mail("pascal", &re) }).unwrap();
    let r = warten("pascal", EIN, &re);
    let roh = String::from_utf8(als("pascal").mail_datei(&r.id).unwrap()).unwrap();
    assert!(roh.contains("In-Reply-To: <") && roh.contains("References: <"));

    // Gelesen, Fahne, verschieben und zurück, jedes Mal von einer anderen Verbindung aus angesehen.
    let kunden = eigener(&mut ich, "Kunden");
    let da = finden(&mut ich, EIN, &re).or_else(|| {
        std::thread::sleep(Duration::from_secs(5));
        finden(&mut ich, EIN, &re)
    });
    let id = da.unwrap().id;
    ich.aendern(&id, Tat::Gelesen(true), "").unwrap();
    assert!(finden(&mut als("pascal"), EIN, &re).unwrap().gelesen);
    ich.aendern(&id, Tat::Fahne(Fahne::Offen(None)), "").unwrap();
    let mut andere = als("pascal");
    andere.mail(&id).unwrap();
    assert_eq!(finden(&mut andere, EIN, &re).unwrap().fahne, Fahne::Offen(None));
    ich.aendern(&id, Tat::Gelesen(false), "").unwrap();
    let id = ich.aendern(&id, Tat::Nach(0), &kunden).unwrap().unwrap();
    let mut andere = als("pascal");
    andere.ordner().unwrap();
    assert!(finden(&mut andere, EIN, &re).is_none());
    assert!(!finden(&mut andere, &kunden, &re).unwrap().gelesen, "auch in eigenen Ordnern steht, was ungelesen ist");
    assert!(ich.mail(&id).is_ok());
    let id = ich.aendern(&id, Tat::Nach(0), KORB).unwrap().unwrap();
    assert!(finden(&mut als("pascal"), KORB, &re).is_some());
    assert!(matches!(ich.aendern(&id, Tat::Weg, ""), Err(Fehler::Fehlt(_))));
    let id = ich.aendern(&id, Tat::Nach(0), &kunden).unwrap().unwrap();
    assert!(finden(&mut als("pascal"), &kunden, &re).is_some() && finden(&mut als("pascal"), EIN, &re).is_none());
    ich.aendern(&id, Tat::Nach(0), EIN).unwrap();
    assert!(finden(&mut als("pascal"), EIN, &re).is_some());

    // Entwurf anlegen, ersetzen, senden. Es bleibt immer nur einer.
    let entwurf = neu("Entwurf");
    let mit_bcc = Ausgang { bcc: vec!["mia@firma.example".into()], ..mail("tom", &entwurf) };
    ich.entwurf(&mit_bcc).unwrap();
    let e = finden(&mut ich, "($Drafts)", &entwurf).unwrap();
    assert_eq!(ich.mail(&e.id).unwrap().bcc[0].adresse, "mia@firma.example");
    ich.entwurf(&Ausgang { alt: Some(e.id), ..mit_bcc.clone() }).unwrap();
    let viele: Vec<_> = liste(&mut ich, "($Drafts)").into_iter().filter(|k| k.betreff == entwurf).collect();
    assert_eq!(viele.len(), 1);
    ich.senden(&Ausgang { alt: Some(viele[0].id.clone()), ..mail("tom", &entwurf) }).unwrap();
    warten("tom", EIN, &entwurf);
    assert!(finden(&mut ich, "($Drafts)", &entwurf).is_none());
    sauber();
}

#[test]
#[ignore = "braucht werkzeug/dominoserver.py"]
fn ordner() {
    normal();
    let mut ich = als("pascal");
    let name = neu("Ordner").replace("ü ", "");
    ich.ordner_anlegen(None, None, &name).unwrap();
    let id = eigener(&mut ich, &name);
    ich.ordner_anlegen(Some(&id), None, "Innen").unwrap();
    assert!(matches!(ich.ordner_anlegen(Some(&id), None, "innen"), Err(Fehler::Fehlt(_))));
    // Der Server macht den Namen kaputt. Dann bleibt kein Ordner mit falschem Namen zurück.
    let vorher = ich.ordner().unwrap().len();
    assert!(matches!(ich.ordner_anlegen(None, None, "Größe"), Err(Fehler::Fehlt(_))));
    assert_eq!(ich.ordner().unwrap().len(), vorher);
    ich.ordner_umbenennen(&id, &format!("{name}-neu")).unwrap();
    let kunden = eigener(&mut ich, "Kunden");
    ich.ordner_verschieben(&id, &kunden).unwrap();
    let o = ich.ordner().unwrap();
    let tiefe = |id: &str| o.iter().find(|o| o.id == id).unwrap().tiefe;
    assert_eq!(tiefe(&id), 1);
    // Beim Löschen kommt der Inhalt in den Papierkorb und geht nicht verloren.
    let betreff = neu("Mit weg");
    steuern(json!({"einwerfen": [{"an": "pascal", "betreff": betreff}]}));
    let k = finden(&mut als("pascal"), EIN, &betreff).unwrap();
    ich.aendern(&k.id, Tat::Nach(0), &id).unwrap();
    ich.ordner_loeschen(&id).unwrap();
    assert!(ich.ordner().unwrap().iter().all(|o| o.id != id && o.name != "Innen"));
    assert!(finden(&mut als("pascal"), KORB, &betreff).is_some());
    sauber();
}

/// Was an einem anderen Gerät oder in Notes geschieht, kommt von selbst an.
#[test]
#[ignore = "braucht werkzeug/dominoserver.py"]
fn neue_mails() {
    normal();
    let namen: Vec<String> = ["Lesen", "Schieben", "Loeschen"].iter().map(|n| neu(n)).collect();
    let werfen: Vec<_> = namen.iter().map(|n| json!({"an": "mia", "betreff": n})).collect();
    steuern(json!({"einwerfen": werfen}));
    let mut mia = als("mia");
    let anfang = mia.mails(EIN, 0, 5000).unwrap().mails.len();
    let her = wache(&mia);

    let frisch = neu("Frisch");
    steuern(json!({"einwerfen": [{"an": "mia", "betreff": frisch}], "woanders": [["mia", namen[0], "ungelesen", false]]}));
    nach_vorn(&her);
    let l = mia.mails(EIN, 0, 5000).unwrap().mails;
    assert_eq!((l[0].betreff.as_str(), l.len()), (frisch.as_str(), anfang + 1));
    assert!(l.iter().find(|k| k.betreff == namen[0]).unwrap().gelesen, "woanders gelesen");

    // Mehr als fünfzig auf einmal: Keine fehlt.
    let welle = neu("Welle");
    steuern(json!({"einwerfen": [{"an": "mia", "betreff": welle, "anzahl": 70}]}));
    nach_vorn(&her);
    assert_eq!(mia.mails(EIN, 0, 5000).unwrap().mails.iter().filter(|k| k.betreff == welle).count(), 70);

    // Woanders verschoben oder gelöscht: Das sagt erst die ganze Liste, und die kommt höchstens einmal in der Minute.
    // Auf die echte Minute wartet hier niemand, das Auffrischen selbst ist dasselbe wie nach zehn Minuten.
    steuern(json!({"woanders": [["mia", namen[1], "ordner", "($JunkMail)"], ["mia", namen[2], "weg", true]]}));
    std::thread::sleep(Duration::from_millis(5200));
    assert!(finden(&mut mia, EIN, &namen[1]).is_some(), "aus den neuesten fünfzig allein folgt das nicht");
    mia.alle_gelesen(EIN).unwrap();
    let l = liste(&mut mia, EIN);
    assert!(l.iter().all(|k| k.gelesen && k.betreff != namen[1] && k.betreff != namen[2]));
    sauber();
}

/// Eine Liste, die vor einer Aktion gefragt wurde und erst danach ankommt.
#[test]
#[ignore = "braucht werkzeug/dominoserver.py"]
fn alte_liste() {
    normal();
    let betreff = neu("Bleibt weg");
    steuern(json!({"einwerfen": [{"an": "tom", "betreff": betreff}]}));
    let mut tom = als("tom");
    let k = finden(&mut tom, EIN, &betreff).unwrap();
    let her = wache(&tom);
    std::thread::sleep(Duration::from_millis(5200));
    steuern(json!({"stoerung": {"liste_langsam": 1500}}));
    ruhe::nach_vorn();
    std::thread::sleep(Duration::from_millis(900));
    let los = Instant::now();
    tom.aendern(&k.id, Tat::Nach(0), KORB).unwrap();
    assert!(finden(&mut tom, EIN, &betreff).is_none());
    assert!(los.elapsed() < Duration::from_millis(600), "auf die Liste im Hintergrund wartet niemand: {:?}", los.elapsed());
    for _ in 0..8 {
        std::thread::sleep(Duration::from_millis(500));
        assert!(finden(&mut tom, EIN, &betreff).is_none(), "die alte Liste hat sie zurückgebracht");
    }
    drop(her);
    normal();
    sauber();
}

#[test]
#[ignore = "braucht werkzeug/dominoserver.py"]
fn passwort() {
    normal();
    let falsch = Geheim::neu(neu("falsch").encode_utf16().collect());
    let hin = || testserver::domino_mit("jana@firma.example", &falsch, "directory", windows_zone, false).map(|_| ());
    // Viele Leitungen zugleich, und danach noch einmal.
    std::thread::scope(|s| {
        let alle: Vec<_> = (0..6).map(|_| s.spawn(hin)).collect();
        assert!(alle.into_iter().all(|f| f.join().unwrap() == Err(Fehler::Anmeldung)));
    });
    assert_eq!(hin(), Err(Fehler::Anmeldung));
    let s = steuern(json!({}));
    assert_eq!((&s["abgelehnt"], &s["doppelt"]), (&json!(1), &json!(0)));

    // Läuft nur der Ausweis ab, merkt das niemand.
    let mut mia = als("mia");
    steuern(json!({"ablaufen": true}));
    assert!(mia.ordner().is_ok());
    // Ändert jemand das Passwort, geht das alte noch ein einziges Mal hinaus, egal wie viele Leitungen es gibt.
    let alt = testserver::domino_steuern(&json!({"zeigen": true})).unwrap()["passwort"]["mia"].as_str().unwrap().to_string();
    let mut zweite = mia.zweite().unwrap()().unwrap();
    steuern(json!({"passwort": {"mia": "ganz-neu"}, "ablaufen": true}));
    let id = format!("{}.{EIN}", "A".repeat(32));
    assert_eq!(mia.mail(&id).map(|_| ()), Err(Fehler::Anmeldung));
    assert_eq!(zweite.mail(&id).map(|_| ()), Err(Fehler::Anmeldung));
    let s = steuern(json!({"passwort": {"mia": alt}}));
    assert_eq!((&s["abgelehnt"], &s["doppelt"]), (&json!(2), &json!(0)));
    sauber();
}

#[test]
#[ignore = "braucht werkzeug/dominoserver.py"]
fn stoerungen() {
    normal();
    let mit = |was: Value, soll: &dyn Fn(Erg<()>) -> bool| {
        steuern(json!({"stoerung": was}));
        let r = testserver::als_domino("pascal", windows_zone, false).map(|_| ());
        assert!(soll(r.clone()), "{was}: {r:?}");
        normal();
    };
    let enthaelt = |r: Erg<()>, t: &str| r.is_err_and(|f| f.text().contains(t));
    mit(json!({"api_aus": true}), &|r| enthaelt(r, "Der Domino-Admin muss sie einschalten"));
    mit(json!({"mail_gesperrt": true}), &|r| enthaelt(r, "nicht freigegeben"));
    mit(json!({"umleitung": true}), &|r| enthaelt(r, "mail2.firma.example"));
    mit(json!({"weg": true}), &|r| matches!(r, Err(Fehler::Netz(_))));
    mit(json!({"kaputt": true}), &|r| matches!(r, Err(Fehler::Antwort(_))));
    mit(json!({"ueberlastet": 1}), &|r| matches!(r, Err(Fehler::Netz(_))));
    mit(json!({"gebremst": 1}), &|r| matches!(r, Err(Fehler::Netz(_))));

    // Eine kaputte Liste löscht nichts.
    let mut ich = als("pascal");
    let vorher = liste(&mut ich, EIN).len();
    std::thread::sleep(Duration::from_millis(5200));
    steuern(json!({"stoerung": {"kaputt": true}}));
    assert!(ich.mails(EIN, 0, 500).is_err());
    normal();
    assert!(liste(&mut ich, EIN).len() >= vorher);

    // Der Posteingang nennt seine Spalten anders: Alles ist da, Name und Betreff kommen mit der Mail.
    steuern(json!({"stoerung": {"andere_spalten": true}}));
    let mut ich = als("pascal");
    let k = liste(&mut ich, EIN).remove(0);
    assert_eq!((k.von.as_str(), k.betreff.as_str()), ("", ""));
    ich.mail(&k.id).unwrap();
    let k = liste(&mut ich, EIN).remove(0);
    assert!(!k.von.is_empty() && !k.betreff.is_empty());
    normal();

    // Holen macht hier gelesen. Die App setzt es zurück.
    let betreff = neu("Zu");
    steuern(json!({"stoerung": {"lesen_markiert": true}, "einwerfen": [{"an": "pascal", "betreff": betreff}]}));
    let mut ich = als("pascal");
    let k = finden(&mut ich, EIN, &betreff).unwrap();
    ich.mail(&k.id).unwrap();
    assert!(!finden(&mut als("pascal"), EIN, &betreff).unwrap().gelesen);
    normal();

    // Die Verbindung bricht beim Senden ab, einmal davor und einmal danach. Hinaus geht sie nie zweimal.
    for (stoerung, soll) in [("weg_vor_senden", 0), ("weg_nach_senden", 1)] {
        let betreff = neu(stoerung);
        let mut ich = als("pascal");
        steuern(json!({"stoerung": {stoerung: true}}));
        assert_eq!(ich.senden(&mail("tom", &betreff)), Err(Fehler::Fehlt(domino::vielleicht_gesendet().into())));
        normal();
        std::thread::sleep(Duration::from_millis(500));
        assert_eq!(liste(&mut als("tom"), EIN).iter().filter(|k| k.betreff == betreff).count(), soll);
    }

    // Ein langsamer Server wird seltener gefragt.
    let mut ich = als("pascal");
    ich.mails(EIN, 0, 1).unwrap();
    std::thread::sleep(Duration::from_millis(5200));
    steuern(json!({"stoerung": {"liste_langsam": 2300}}));
    ich.mails(EIN, 0, 1).unwrap();
    std::thread::sleep(Duration::from_millis(5200));
    let los = Instant::now();
    ich.mails(EIN, 0, 1).unwrap();
    assert!(los.elapsed() < Duration::from_millis(500));
    normal();
    sauber();
}

#[test]
#[ignore = "braucht werkzeug/dominoserver.py"]
fn suche() {
    normal();
    let alle = |d: &mut Domino| d.ordner().unwrap().into_iter().map(|o| o.id).collect::<Vec<_>>();
    let namen = |t: &deskpulse_konto::Treffer| t.mails.iter().map(|(_, k)| k.betreff.clone()).collect::<Vec<_>>();
    // Ohne Volltextindex, wie beobachtet: Absender und Betreff gehen, der Text nicht, und das sagt die App.
    let mut d = als("pascal");
    let o = alle(&mut d);
    let t = d.suchen("rahmenvertrag", &o, 50).unwrap();
    assert_eq!((namen(&t), t.fehlen), (vec!["Rahmenvertrag 2027".to_string()], o.len()));
    assert!(d.suchen("nordlichter", &o, 50).unwrap().mails.is_empty());
    // Mit Index auch mitten im Text und in eigenen Ordnern.
    steuern(json!({"stoerung": {"volltext": true}}));
    let mut d = als("pascal");
    let t = d.suchen("nordlicht", &o, 50).unwrap();
    assert_eq!((namen(&t), t.fehlen, t.mehr), (vec!["Termin in Kiel".to_string()], 0, false));
    assert_eq!(d.suchen("von:mia betreff:mappe", &o, 50).unwrap().mails.len(), 1);
    assert_eq!(namen(&d.suchen("\"Größe der\"", &o, 50).unwrap()), ["Größe der Übergabe-Mappe"]);
    sauber();
}

#[test]
#[ignore = "braucht werkzeug/dominoserver.py"]
fn adressbuch() {
    normal();
    let namen = |l: Vec<deskpulse_konto::Person>| l.into_iter().map(|p| p.name).collect::<Vec<_>>();
    let mut d = als("pascal");
    assert_eq!(namen(d.personen("öz").unwrap()), ["Tom Öztürk"]);
    assert_eq!((d.personen("jana@firma.example").unwrap()[0].abteilung.as_str(), d.hinweis()), ("Werft", None));

    // Heißt der Zugang anders, laufen die Mails trotzdem, und niemand fragt ein zweites Mal.
    steuern(json!({"stoerung": {"adressbuch": "dominodirectory"}, "vergessen": true}));
    let mut d = als("pascal");
    assert_eq!(d.hinweis(), Some("Firmen-Adressbuch: nicht freigegeben"));
    let k = finden(&mut d, EIN, "Schlüssel fürs Lager").unwrap();
    d.mail(&k.id).unwrap();
    assert_eq!(namen(d.personen("tom").unwrap()), ["Tom Öztürk"], "aus den Mails");
    let anmeldungen = || {
        let g = steuern(json!({}))["gefragt"].as_array().unwrap().clone();
        g.iter().filter(|f| f[2] == "/api/v1/auth").count()
    };
    let vorher = anmeldungen();
    d.personen("mia").unwrap();
    assert_eq!(anmeldungen(), vorher);

    // Sehr viele Leute: Die App fragt beim Tippen.
    steuern(json!({"stoerung": {"adressbuch": "directory", "viele_leute": 6000}}));
    // Das Nein von eben gilt für Pascal weiter, Tom hat noch keins.
    let mut tom = als("tom");
    assert_eq!(namen(tom.personen("muster0123").unwrap()).len(), 10);
    assert_eq!(namen(tom.personen("jana web").unwrap()), ["Jana Weber"]);
    sauber();
}

#[test]
#[ignore = "braucht werkzeug/dominoserver.py"]
fn geteiltes_postfach() {
    normal();
    let support = "support@firma.example";
    let mut m = Mehrere::domino(als("pascal"));
    let eigene: Vec<String> = m.ordner().unwrap().into_iter().map(|o| o.id).collect();
    let o = m.ordner_von(support).unwrap();
    let ein = o.iter().find(|o| o.art == Art::Eingang).unwrap().id.clone();
    assert!(ein.starts_with("@support") && !eigene.contains(&ein));
    let betreff = neu("Lager");
    m.senden(&mail("support", &betreff)).unwrap();
    std::thread::sleep(Duration::from_millis(400));
    let such = |m: &mut Mehrere| m.mails(&ein, 0, 500).unwrap().mails.into_iter().find(|k| k.betreff == betreff);
    // Die Liste von eben ist noch frisch, eine neue Verbindung auf demselben Weg holt sie nach fünf Sekunden neu.
    let k = such(&mut m).unwrap();
    assert!(!m.mail(&k.id).unwrap().adresse.is_empty() && m.mail_datei(&k.id).is_ok());
    m.aendern(&k.id, Tat::Gelesen(true), "").unwrap();
    assert!(such(&mut m).unwrap().gelesen);
    // Die zweite Leitung findet das Postfach allein.
    let mut z = m.zweite().unwrap()().unwrap();
    assert!(z.mail(&k.id).is_ok());
    // Zwischen Postfächern und im Namen anderer geht noch nichts, und es sagt es auch.
    assert!(matches!(m.aendern(&k.id, Tat::Nach(0), &eigene[0]), Err(Fehler::Fehlt(t)) if t.contains("Domino")));
    let als_support = Ausgang { postfach: Some(support.into()), ..mail("tom", "x") };
    assert!(matches!(m.senden(&als_support), Err(Fehler::Fehlt(t)) if t.contains("geteilten")));
    let korb = o.iter().find(|o| o.art == Art::Geloescht).unwrap().id.clone();
    m.aendern(&k.id, Tat::Nach(0), &korb).unwrap();
    assert!(such(&mut m).is_none());
    // Nicht freigegeben, und das eigene Postfach merkt davon nichts.
    assert!(matches!(m.ordner_von("tom@firma.example"), Err(Fehler::Fehlt(t)) if t.contains("nicht für dich freigegeben")));
    assert!(m.anmeldung_fehlt("tom@firma.example").is_none() && m.ordner().is_ok());
    sauber();
}
