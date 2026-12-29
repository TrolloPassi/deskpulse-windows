//! Der ganze Alltag gegen einen echten Mailserver auf diesem PC, mit erfundenen Leuten:
//! `python werkzeug/testserver.py`, dann `cargo test -p deskpulse-konto --test testserver -- --ignored --nocapture`.
//! Es ist Stalwart, nicht Exchange. Was hier geht, muss dort trotzdem einmal jemand ansehen.

use deskpulse_kern::{
    datum::Datum,
    frei::Lage,
    gestalt::{Link, Marke, Stil},
    kategorie::Kategorie,
    mail::{Antwort, Art, Fahne, Filter, Inhalt, Sortierung, Tat, Wer},
    serie::{Ende, Serie, Takt},
    signatur::aus_outlook,
};
use deskpulse_konto::{
    Abwesend, AufgabeTat, Ausgang, Aussen, Erg, Fehler, Kontakt, KontaktTat, Kopf, Meldung, Ordner, Server,
    mehrere::{Fach, Grund, Mehrere},
    termin::{Gast, Planung, Rolle, Tun, Umfang, Zusage},
    testserver,
    zeit::{Zeit, heute, windows_zone},
};
use std::{thread::sleep, time::Duration};

type S = Box<dyn Server>;

#[derive(Clone, Copy, PartialEq)]
enum Weg {
    Exchange,
    Jmap,
    Imap,
}

/// Meldet sich als eine der erfundenen Personen an.
fn als(name: &str, art: Weg) -> S {
    match art {
        Weg::Exchange => Box::new(testserver::als(name, windows_zone).unwrap().0),
        Weg::Jmap => Box::new(testserver::als_jmap(name, windows_zone).unwrap().0),
        Weg::Imap => Box::new(testserver::als_imap(name, windows_zone).unwrap().0),
    }
}

fn an(name: &str) -> String {
    testserver::adresse(name)
}

#[derive(Default)]
struct Bericht {
    gut: usize,
    schlecht: Vec<String>,
    offen: Vec<String>,
}

impl Bericht {
    fn schritt<T>(&mut self, name: &str, r: Result<T, String>) -> Option<T> {
        match r {
            Ok(t) => {
                println!("  ok      {name}");
                self.gut += 1;
                Some(t)
            }
            // Antworten kennt Stalwart 1.3.2 über EWS nicht, Exchange schon.
            Err(f) if f.contains("Only messages can be created") => {
                println!("  --      {name}: kann dieser Server nicht");
                self.offen.push(name.into());
                None
            }
            Err(f) => {
                println!("  FEHLER  {name}: {f}");
                self.schlecht.push(name.into());
                None
            }
        }
    }
}

/// So schreibt man einen Tag in die Suche.
fn kurz(d: Datum) -> String {
    let (j, m, t) = d.teile();
    format!("{t}.{m}.{j}")
}

fn t<T>(r: Erg<T>) -> Result<T, String> {
    r.map_err(|f| f.text())
}

fn soll(gut: bool, sonst: impl std::fmt::Debug) -> Result<(), String> {
    if gut { Ok(()) } else { Err(format!("{sonst:?}")) }
}

/// Zustellen dauert einen Moment.
fn warten<T>(mut f: impl FnMut() -> Result<T, String>) -> Result<T, String> {
    let mut r = f();
    for _ in 0..40 {
        if r.is_ok() {
            break;
        }
        sleep(Duration::from_millis(250));
        r = f();
    }
    r
}

fn ordner(s: &mut S, art: Art) -> Result<Ordner, String> {
    t(s.ordner())?.into_iter().find(|o| o.art == art).ok_or(format!("{art:?} fehlt"))
}

fn benannt(s: &mut S, name: &str) -> Result<Ordner, String> {
    t(s.ordner())?.into_iter().find(|o| o.name == name).ok_or(format!("{name} fehlt"))
}

fn finden(s: &mut S, ordner: &str, betreff: &str) -> Result<Kopf, String> {
    let l = t(s.mails(ordner, 0, 100))?.mails;
    let da: Vec<_> = l.iter().map(|k| k.betreff.clone()).collect();
    l.into_iter().find(|k| k.betreff.contains(betreff)).ok_or(format!("„{betreff}“ fehlt, da ist {da:?}"))
}

fn finden_in(s: &mut S, wem: &str, titel: &str, tag: Datum) -> Result<String, String> {
    let l = t(s.termine_von(wem, tag, tag + 1))?;
    l.into_iter().find(|e| e.titel == titel).map(|e| e.id).ok_or(format!("{titel} fehlt"))
}

fn mail(an: String, betreff: &str) -> Ausgang {
    Ausgang {
        an: vec![an],
        cc: vec![],
        bcc: vec![],
        betreff: betreff.into(),
        text: "Hallo,\n\nGrüße & <Küsse> aus Köln\n\nName\tStück\nMaus\t3".into(),
        gestalt: vec![Marke { ort: 0..5, stil: Stil::Fett }],
        links: vec![],
        breiten: vec![],
        wichtig: false,
        quittung: false,
        spaeter: None,
        dateien: vec![],
        auf: None,
        alt: None,
        postfach: None,
        absender: None,
    }
}

#[test]
#[ignore = "braucht den Testserver, siehe oben"]
fn alltag() {
    alltag_mit(Weg::Exchange);
}

#[test]
#[ignore = "braucht den Testserver, siehe oben"]
fn alltag_jmap() {
    alltag_mit(Weg::Jmap);
}

/// Über IMAP gibt es nur Mails, der Kalender fehlt also.
#[test]
#[ignore = "braucht den Testserver, siehe oben"]
fn alltag_imap() {
    alltag_mit(Weg::Imap);
}

fn alltag_mit(art: Weg) {
    let als = |n| als(n, art);
    let (mut ich, mut jana) = (als("pascal"), als("jana"));
    let mut b = Bericht::default();
    // Jeder Lauf hat eigene Namen, dann stört kein früherer.
    let m = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis().to_string();

    // Hört die ganze Zeit zu, wie in der App.
    let (hin, neues) = std::sync::mpsc::channel();
    let wache = ich.wache().unwrap();
    std::thread::spawn(move || wache(&mut |m| hin.send(m).is_ok()));
    b.schritt(
        "Sofort-Meldungen stehen",
        neues.recv_timeout(Duration::from_secs(20)).map_err(|e| e.to_string()).and_then(|m| soll(m == Meldung::Steht, m)),
    );

    println!("\nMail");
    b.schritt("Ordner", t(ich.ordner()).and_then(|o| soll(o.len() >= 4, &o)));
    println!("  {}", ich.version());
    let ein = ordner(&mut ich, Art::Eingang).unwrap().id;
    let jein = ordner(&mut jana, Art::Eingang).unwrap().id;
    let anhang = (format!("Übersicht {m}.txt"), b"Inhalt \xc3\xbc".to_vec());
    let erste = Ausgang { dateien: vec![anhang.clone()], cc: vec![an("tom")], ..mail(an("pascal"), &format!("Erste {m}")) };
    b.schritt("Senden mit Anhang und Kopie", t(jana.senden(&erste)));
    b.schritt("Neue Mail meldet sich", {
        let r = neues.recv_timeout(Duration::from_secs(20)).map_err(|e| e.to_string());
        r.and_then(|m| soll(m == Meldung::Mails, m))
    });
    let k = b.schritt("Mail kommt an", warten(|| finden(&mut ich, &ein, &format!("Erste {m}"))));
    b.schritt("Gesendetes liegt in Gesendet", {
        let o = ordner(&mut jana, Art::Gesendet);
        o.and_then(|o| warten(|| finden(&mut jana, &o.id, &format!("Erste {m}"))))
    });
    if let Some(k) = k {
        b.schritt("Kopf", soll(!k.gelesen && k.anhang && !k.wichtig && k.von.contains("Jana"), &k));
        if let Some(x) = b.schritt("Öffnen", t(ich.mail(&k.id))) {
            let text = match &x.inhalt {
                Inhalt::Html(t) | Inhalt::Text(t) => t.clone(),
                i => format!("{i:?}"),
            };
            b.schritt("Umlaute und Zeichen", soll(text.contains("Grüße"), &text));
            b.schritt("Fett kommt an", soll(text.contains("<b>Hallo</b>"), &text));
            b.schritt("Tabelle kommt an", soll(text.contains("<td>Maus</td>"), &text));
            let (text, gestalt) = deskpulse_kern::html::mit_marken(&text);
            b.schritt(
                "Fett bleibt beim Weiterschreiben",
                soll(text == mail(an("x"), "").text && gestalt == mail(an("x"), "").gestalt, &text),
            );
            b.schritt("Empfänger und Kopie", soll(x.an.len() == 1 && x.cc.len() == 1 && x.adresse == an("jana"), (&x.an, &x.cc)));
            b.schritt(
                "Anhang",
                match x.anhaenge.first() {
                    Some(a) => t(ich.anhang(&a.id)).and_then(|d| soll(d == anhang.1 && a.name == anhang.0, (&a.name, d.len()))),
                    None => Err("fehlt".into()),
                },
            );
        }
        b.schritt("Öffnen lässt sie ungelesen", finden(&mut ich, &ein, &k.betreff).and_then(|k| soll(!k.gelesen, "gelesen")));
        b.schritt("Als .eml", t(ich.mail_datei(&k.id)).and_then(|d| soll(d.len() > 200, d.len())));
        let pruefen: [(&str, Tat, fn(&Kopf) -> bool); 8] = [
            ("Gelesen", Tat::Gelesen(true), |k| k.gelesen),
            ("Ungelesen", Tat::Gelesen(false), |k| !k.gelesen),
            ("Zur Nachverfolgung", Tat::Fahne(Fahne::Offen(Some(heute(windows_zone)))), |k| matches!(k.fahne, Fahne::Offen(_))),
            ("Erledigt", Tat::Fahne(Fahne::Erledigt), |k| k.fahne == Fahne::Erledigt),
            ("Fahne weg", Tat::Fahne(Fahne::Keine), |k| k.fahne == Fahne::Keine),
            ("Kategorie", Tat::Kategorie(Kategorie::neu("Rechnung"), true), |k| k.kategorien == ["Rechnung"]),
            ("Zweite Kategorie", Tat::Kategorie(Kategorie::neu("Bis Freitag"), true), |k| k.kategorien.len() == 2),
            ("Kategorie weg", Tat::Kategorie(Kategorie::neu("Rechnung"), false), |k| k.kategorien == ["Bis Freitag"]),
        ];
        for (name, tat, gut) in pruefen {
            let r = t(ich.aendern(&k.id, tat, "")).and_then(|_| finden(&mut ich, &ein, &k.betreff));
            b.schritt(name, r.and_then(|k| soll(gut(&k), &k)));
        }
        b.schritt("Letzte Kategorie weg", {
            let r = t(ich.aendern(&k.id, Tat::Kategorie(Kategorie::neu("Bis Freitag"), false), ""));
            r.and_then(|_| finden(&mut ich, &ein, &k.betreff)).and_then(|k| soll(k.kategorien.is_empty(), k.kategorien))
        });
        b.schritt(
            "Suchen",
            warten(|| {
                let r = t(ich.suchen(&format!("Erste {m}"), &[ein.clone()], 20))?;
                soll(r.mails.len() == 1, r.mails.len())
            }),
        );
        for (name, wie) in
            [("Antworten", Antwort::Absender), ("Allen antworten", Antwort::Alle), ("Weiterleiten", Antwort::Weiter)]
        {
            let betreff = format!("{name} {m}");
            let a = Ausgang { auf: Some((k.id.clone(), wie)), ..mail(an("jana"), &betreff) };
            let r = t(ich.senden(&a)).and_then(|_| warten(|| finden(&mut jana, &jein, &betreff)));
            b.schritt(
                name,
                r.and_then(|k| t(jana.mail(&k.id))).and_then(|x| soll(format!("{:?}", x.inhalt).contains("Hallo"), x.inhalt)),
            );
        }
        let betreff = format!("Antwort mit Datei {m}");
        let a =
            Ausgang { auf: Some((k.id.clone(), Antwort::Absender)), dateien: vec![anhang.clone()], ..mail(an("jana"), &betreff) };
        let r = t(ich.senden(&a)).and_then(|_| warten(|| finden(&mut jana, &jein, &betreff)));
        b.schritt("Antwort mit Datei", r.and_then(|k| soll(k.anhang, "ohne Anhang")));
        // Setzt der Server selbst beim Antworten.
        if b.offen.is_empty() {
            b.schritt("Als beantwortet markiert", finden(&mut ich, &ein, &k.betreff).and_then(|k| soll(k.beantwortet, "nicht")));
        }

        println!("\nOrdner");
        let (a, c, n) = (format!("Kunden {m}"), format!("Unter {m}"), format!("Neu {m}"));
        b.schritt("Anlegen", t(ich.ordner_anlegen(None, None, &a)).and_then(|_| benannt(&mut ich, &a)));
        if let Ok(o) = benannt(&mut ich, &a) {
            b.schritt("Doppelter Name wird abgelehnt", soll(ich.ordner_anlegen(None, None, &a).is_err(), "ging"));
            b.schritt(
                "Unterordner",
                t(ich.ordner_anlegen(Some(&o.id), None, &c))
                    .and_then(|_| benannt(&mut ich, &c))
                    .and_then(|u| soll(u.tiefe == o.tiefe + 1, u)),
            );
            b.schritt("Umbenennen", t(ich.ordner_umbenennen(&o.id, &n)).and_then(|_| benannt(&mut ich, &n)));
            let weg = b.schritt(
                "Mail verschieben",
                t(ich.aendern(&k.id, Tat::Nach(0), &o.id)).and_then(|_| finden(&mut ich, &o.id, &k.betreff)),
            );
            b.schritt("Nicht mehr im Eingang", soll(finden(&mut ich, &ein, &k.betreff).is_err(), "noch da"));
            if let Some(w) = weg {
                b.schritt("Zurück", t(ich.aendern(&w.id, Tat::Nach(0), &ein)).and_then(|_| finden(&mut ich, &ein, &k.betreff)));
            }
            let papier = ordner(&mut ich, Art::Geloescht).unwrap().id;
            b.schritt(
                "Ordner in die Gelöschten",
                t(ich.ordner_verschieben(&o.id, &papier)).and_then(|_| benannt(&mut ich, &n)).and_then(|u| soll(u.tiefe > 0, u)),
            );
            b.schritt(
                "Ordner ganz weg",
                benannt(&mut ich, &n)
                    .and_then(|u| t(ich.ordner_loeschen(&u.id)))
                    .and_then(|_| soll(benannt(&mut ich, &n).is_err() && benannt(&mut ich, &c).is_err(), "noch da")),
            );
            b.schritt(
                "Posteingang bleibt",
                soll(ich.ordner_loeschen(&ein).is_err() && ordner(&mut ich, Art::Eingang).is_ok(), "gelöscht"),
            );
            b.schritt(
                "Mail löschen",
                finden(&mut ich, &ein, &k.betreff)
                    .and_then(|w| t(ich.aendern(&w.id, Tat::Nach(0), &papier)))
                    .and_then(|_| finden(&mut ich, &papier, &k.betreff)),
            );
            b.schritt(
                "Mail endgültig weg",
                finden(&mut ich, &papier, &k.betreff)
                    .and_then(|w| t(ich.aendern(&w.id, Tat::Weg, "")))
                    .and_then(|_| soll(finden(&mut ich, &papier, &k.betreff).is_err(), "noch da")),
            );
        }
    }
    b.schritt("Kategorienliste", t(ich.kategorien()));
    let entwuerfe = ordner(&mut ich, Art::Entwuerfe).unwrap().id;
    let e = mail(an("jana"), &format!("Entwurf {m}"));
    let alt = b.schritt("Entwurf", t(ich.entwurf(&e)).and_then(|_| finden(&mut ich, &entwuerfe, &e.betreff)));
    if let Some(alt) = alt {
        let r = t(ich.senden(&Ausgang { alt: Some(alt.id), ..e.clone() }));
        b.schritt(
            "Entwurf senden räumt ihn weg",
            r.and_then(|_| soll(finden(&mut ich, &entwuerfe, &e.betreff).is_err(), "noch da")),
        );
    }

    let w = Ausgang { wichtig: true, bcc: vec![an("tom")], ..mail(an("jana"), &format!("Wichtig {m}")) };
    b.schritt(
        "Wichtiger Entwurf mit Bcc",
        t(ich.entwurf(&w))
            .and_then(|_| finden(&mut ich, &entwuerfe, &w.betreff))
            .and_then(|k| Ok((k.wichtig, t(ich.mail(&k.id))?.bcc)))
            .and_then(|(w, bcc)| soll(w && bcc.len() == 1, (w, bcc))),
    );
    let r = t(jana.senden(&Ausgang { an: vec![an("pascal")], bcc: vec![], ..w.clone() }));
    b.schritt("Wichtige Mail", r.and_then(|_| warten(|| finden(&mut ich, &ein, &w.betreff))).and_then(|k| soll(k.wichtig, k)));
    b.schritt(
        "Alle als gelesen",
        t(ich.alle_gelesen(&ein)).and_then(|_| ordner(&mut ich, Art::Eingang)).and_then(|o| soll(o.ungelesen == 0, o)),
    );
    let papier = ordner(&mut ich, Art::Geloescht).unwrap().id;
    let r = finden(&mut ich, &ein, &w.betreff).and_then(|k| t(ich.aendern(&k.id, Tat::Nach(0), &papier)));
    b.schritt(
        "Papierkorb leeren",
        r.and_then(|_| t(ich.ordner_leeren(&papier)))
            .and_then(|_| ordner(&mut ich, Art::Geloescht))
            .and_then(|o| soll(o.gesamt == 0, o)),
    );

    if art == Weg::Imap {
        println!("\n{} gut, {} nicht: {:?}, hier nicht prüfbar: {:?}", b.gut, b.schlecht.len(), b.schlecht, b.offen);
        assert!(b.schlecht.is_empty());
        return;
    }

    println!("\nKalender");
    let tag = heute(windows_zone) + 3;
    let gast = |n: &str, r| Gast::neu(Wer { name: n.into(), adresse: an(n) }, r);
    let plan = Planung {
        titel: format!("Besuch {m}"),
        ort: "Halle 2".into(),
        text: "Bitte Unterlagen mitbringen".into(),
        von: Zeit::neu(tag, 600),
        bis: Zeit::neu(tag, 660),
        ganztags: false,
        gaeste: vec![],
        zeigen: Lage::Beschaeftigt,
        erinnerung: Some(15),
        privat: false,
        serie: None,
        kalender: 0,
        wo: String::new(),
    };
    let termin = |s: &mut S, titel: &str| {
        let l = t(s.termine(tag, tag + 1))?;
        let da: Vec<_> = l.iter().map(|e| e.titel.clone()).collect();
        l.into_iter().find(|e| e.titel == titel).ok_or(format!("{titel} fehlt, da ist {da:?}"))
    };
    let e = b
        .schritt("Anlegen", t(ich.termin_tun(&Tun::Anlegen(Box::new(plan.clone())))).and_then(|_| termin(&mut ich, &plan.titel)));
    b.schritt(
        "Uhrzeit stimmt",
        e.ok_or("fehlt".into()).and_then(|e| soll((e.von, e.bis) == (plan.von, plan.bis), (e.von, e.bis))),
    );
    if let Some(d) = b.schritt("Öffnen", termin(&mut ich, &plan.titel).and_then(|e| Ok((e.id.clone(), t(ich.termin(&e.id))?)))) {
        let neu =
            Planung { titel: format!("Verlegt {m}"), von: Zeit::neu(tag, 720), bis: Zeit::neu(tag, 780), ..d.1.plan.clone() };
        let w = Tun::Aendern { id: d.0, umfang: Umfang::Dieser, vorher: Box::new(d.1.plan), neu: Box::new(neu.clone()) };
        b.schritt(
            "Ändern",
            t(ich.termin_tun(&w)).and_then(|_| termin(&mut ich, &neu.titel)).and_then(|e| soll(e.von == neu.von, e.von)),
        );
        let r = termin(&mut ich, &neu.titel)
            .and_then(|e| t(ich.termin_tun(&Tun::Loeschen { id: e.id, umfang: Umfang::Dieser, absagen: false })));
        b.schritt("Löschen", r.and_then(|_| soll(termin(&mut ich, &neu.titel).is_err(), "noch da")));
    }
    let ganz = Planung {
        titel: format!("Messe {m}"),
        von: Zeit::neu(tag, 0),
        bis: Zeit::neu(tag + 1, 0),
        ganztags: true,
        ..plan.clone()
    };
    b.schritt(
        "Ganzer Tag",
        t(ich.termin_tun(&Tun::Anlegen(Box::new(ganz.clone()))))
            .and_then(|_| termin(&mut ich, &ganz.titel))
            .and_then(|e| soll(e.ganztags && (e.von, e.bis) == (ganz.von, ganz.bis), e)),
    );
    let runde = Planung {
        titel: format!("Runde {m}"),
        gaeste: vec![gast("jana", Rolle::Muss)],
        von: Zeit::neu(tag, 840),
        bis: Zeit::neu(tag, 870),
        ..plan.clone()
    };
    b.schritt("Einladen", t(ich.termin_tun(&Tun::Anlegen(Box::new(runde.clone())))));
    let bei_ihr = b.schritt("Einladung im Kalender", warten(|| termin(&mut jana, &runde.titel)));
    if let Some(e) = bei_ihr {
        b.schritt("Wartet auf Antwort", soll(e.offen, &e));
        let brief =
            b.schritt("Einladung als Mail", warten(|| finden(&mut jana, &jein, &runde.titel)).and_then(|k| t(jana.mail(&k.id))));
        let id = b.schritt(
            "Mail kennt den Termin",
            match brief.and_then(|x| x.einladung) {
                Some(x) => soll(x.meine == Zusage::Offen && x.ort == "Halle 2", &x).map(|()| x.termin),
                None => Err("nein".into()),
            },
        );
        let ja = Tun::Antworten {
            id: id.unwrap_or(e.id),
            umfang: Umfang::Dieser,
            zusage: Zusage::Ja,
            text: String::new(),
            vorschlag: None,
        };
        b.schritt("Zusagen", t(jana.termin_tun(&ja)));
        b.schritt(
            "Zusage kommt an",
            warten(|| {
                let e = termin(&mut ich, &runde.titel)?;
                let d = t(ich.termin(&e.id))?;
                soll(d.plan.gaeste.iter().any(|g| g.zusage == Zusage::Ja), d.plan.gaeste)
            }),
        );
        let r = termin(&mut ich, &runde.titel)
            .and_then(|e| t(ich.termin_tun(&Tun::Loeschen { id: e.id, umfang: Umfang::Dieser, absagen: true })));
        b.schritt("Absagen", r);
        b.schritt(
            "Absage in der Mail",
            warten(|| {
                let l = t(jana.mails(&jein, 0, 20))?.mails;
                for k in l.iter().filter(|k| k.betreff.contains(&runde.titel)) {
                    if t(jana.mail(&k.id))?.einladung.is_some_and(|e| e.abgesagt) {
                        return Ok(());
                    }
                }
                Err(format!("keine Absage unter {:?}", l.iter().map(|k| &k.betreff).take(5).collect::<Vec<_>>()))
            }),
        );
    }

    println!("\nLeute, Räume, Abwesenheit");
    b.schritt("Adressbuch", t(ich.personen("jana")).and_then(|p| soll(p.iter().any(|p| p.adresse == an("jana")), p)));
    let raeume = b.schritt("Räume", t(ich.raeume()).and_then(|r| if r.is_empty() { Err("keine".into()) } else { Ok(r) }));
    b.schritt(
        "Belegung",
        match raeume.as_ref().and_then(|r| r.first()) {
            Some(r) => t(ich.belegt(r, tag, tag + 1)),
            None => Err("kein Raum".into()),
        },
    );
    b.schritt("Wer ist frei", t(jana.zeiten(&an("pascal"), tag, tag + 1)));
    let weg = Abwesend {
        an: true,
        zeit: Some((Zeit::neu(tag, 480), Zeit::neu(tag + 2, 1020))),
        innen: "Bin weg".into(),
        aussen: "Bin weg".into(),
        wer: Aussen::Alle,
    };
    b.schritt(
        "Abwesenheit an",
        t(ich.abwesend_setzen(&weg))
            .and_then(|_| t(ich.abwesend()))
            .and_then(|a| soll(a.an && a.zeit == weg.zeit && a.innen.contains("Bin weg"), a)),
    );
    b.schritt(
        "Abwesenheit aus",
        t(ich.abwesend_setzen(&Abwesend { an: false, zeit: None, ..weg }))
            .and_then(|_| t(ich.abwesend()))
            .and_then(|a| soll(!a.an, a)),
    );
    println!("\nGeteiltes Postfach");
    let dort = b.schritt("Ordner im geteilten", t(ich.ordner_von(&an("support")))).unwrap_or_default();
    let dort = |art| dort.iter().find(|o| o.art == art).map(|o| o.id.clone());
    let beide = dort(Art::Eingang).zip(dort(Art::Geloescht)).ok_or("fehlt".to_string());
    if let Some((se, sp)) = b.schritt("Eingang und Papierkorb", beide) {
        b.schritt("Eigene Ordner, nicht meine", soll(se != ein && sp != papier, (&se, &sp)));
        // Dieselbe Mail an mich, ans geteilte Postfach und an Jana.
        let senden = |s: &mut S, was: &str| {
            let b = format!("{was} {m}");
            let post = Ausgang { an: vec![an("pascal"), an("support"), an("jana")], ..mail(an("pascal"), &b) };
            t(s.senden(&post)).map(|_| b)
        };
        for (was, meins) in [("Bei mir weg", true), ("Im geteilten weg", false)] {
            let Some(betreff) = b.schritt(was, senden(&mut jana, was)) else { continue };
            for (wo, name) in [(&ein, "bei mir"), (&se, "im geteilten")] {
                b.schritt(&format!("  kommt {name} an"), warten(|| finden(&mut ich, wo, &betreff)));
            }
            b.schritt("  kommt bei Jana an", warten(|| finden(&mut jana, &jein, &betreff)));
            let (von, nach, andere, falsch) = if meins { (&ein, &papier, &se, &sp) } else { (&se, &sp, &ein, &papier) };
            b.schritt("  löschen", finden(&mut ich, von, &betreff).and_then(|k| t(ich.aendern(&k.id, Tat::Nach(0), nach))));
            b.schritt("  liegt im richtigen Papierkorb", finden(&mut ich, nach, &betreff));
            b.schritt("  im anderen Papierkorb nichts", soll(finden(&mut ich, falsch, &betreff).is_err(), "liegt auch dort"));
            b.schritt("  im anderen Postfach noch da", finden(&mut ich, andere, &betreff));
            b.schritt("  bei Jana noch da", finden(&mut jana, &jein, &betreff));
            b.schritt("  endgültig löschen", finden(&mut ich, nach, &betreff).and_then(|k| t(ich.aendern(&k.id, Tat::Weg, ""))));
            b.schritt("  danach im anderen immer noch da", finden(&mut ich, andere, &betreff));
            b.schritt("  danach bei Jana immer noch da", finden(&mut jana, &jein, &betreff));
        }
    }

    println!("\n{} gut, {} nicht: {:?}, hier nicht prüfbar: {:?}", b.gut, b.schlecht.len(), b.schlecht, b.offen);
    assert!(b.schlecht.is_empty());
}

/// Was nur Exchange kann. Läuft in der Test-VM, siehe `TEST-EXCHANGE.md`.
#[test]
#[ignore = "braucht den Exchange in der Test-VM"]
fn nur_exchange() {
    der_rest(Weg::Exchange);
}

/// Der Weg aus den Einstellungen: Server, Name und Passwort.
#[test]
#[ignore = "braucht den Testserver, siehe oben"]
fn anmelden_wie_in_der_app() {
    use deskpulse_konto::{Fehler, jmap};
    let z = testserver::zugang_wie_eingegeben("pascal", false).unwrap();
    let (mut s, ich) = jmap::anmelden(&z, windows_zone).unwrap();
    assert_eq!((ich.name.as_str(), ich.adresse), ("Pascal Beispiel", an("pascal")));
    assert!(s.ordner().unwrap().iter().any(|o| o.art == Art::Eingang));
    assert!(s.wache().is_some(), "Neues soll sich gleich melden");
    let z = testserver::zugang_wie_eingegeben("pascal", true).unwrap();
    assert_eq!(jmap::anmelden(&z, windows_zone).err(), Some(Fehler::Anmeldung));
}

/// Ohne Exchange stehen Regeln, gesperrte Absender und Abwesenheit in einem einzigen Skript. Eins darf das andere nicht stören.
#[test]
#[ignore = "braucht den Testserver, siehe oben"]
fn alles_in_einem_skript() {
    let (mut ich, mut jana, mut tom) = (als("pascal", Weg::Jmap), als("jana", Weg::Jmap), als("tom", Weg::Jmap));
    let mut b = Bericht::default();
    let m = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis().to_string();
    let m = &m[5..];
    let ein = ordner(&mut tom, Art::Eingang).unwrap().id;
    let junk = ordner(&mut tom, Art::Junk).unwrap().id;
    let jein = ordner(&mut jana, Art::Eingang).unwrap().id;
    let pein = ordner(&mut ich, Art::Eingang).unwrap().id;
    let name = format!("Von Jana {m}");
    b.schritt("Ordner", t(tom.ordner_anlegen(None, None, &name)));
    let dort = benannt(&mut tom, &name).unwrap().id;
    b.schritt("Regel", t(tom.regel_neu(&an("jana"), &dort)));
    let weg = Abwesend {
        an: true,
        zeit: Some((Zeit::neu(heute(windows_zone) + -1, 0), Zeit::neu(heute(windows_zone) + 2, 0))),
        innen: format!("<p>Bin weg, koste es \"${{subject}}\" was es wolle {m}</p>"),
        aussen: String::new(),
        wer: Aussen::Niemand,
    };
    b.schritt("Abwesenheit", t(tom.abwesend_setzen(&weg)));
    b.schritt("Abwesenheit steht so da", t(tom.abwesend()).and_then(|a| soll(a == weg, a)));
    // Erst eine Mail von Pascal, dann sperren.
    let post = mail(an("tom"), &format!("Vorher {m}"));
    let k = t(ich.senden(&post)).and_then(|()| warten(|| finden(&mut tom, &ein, &post.betreff)));
    b.schritt("Pascal bekommt die Antwort", warten(|| finden(&mut ich, &pein, &format!("Automatische Antwort: Vorher {m}"))));
    b.schritt("Pascal als Junk melden", k.and_then(|k| t(tom.aendern(&k.id, Tat::Junk(true, 0), &junk))));
    let post = mail(an("tom"), &format!("Gesperrt {m}"));
    b.schritt("Er landet im Junk", t(ich.senden(&post)).and_then(|()| warten(|| finden(&mut tom, &junk, &post.betreff))));
    let post = mail(an("tom"), &format!("Regel {m}"));
    b.schritt("Jana im Ordner", t(jana.senden(&post)).and_then(|()| warten(|| finden(&mut tom, &dort, &post.betreff))));
    let r = warten(|| finden(&mut jana, &jein, &format!("Automatische Antwort: Regel {m}"))).and_then(|k| t(jana.mail(&k.id)));
    b.schritt(
        "Und bekommt den Text unverändert",
        r.and_then(|x| {
            let h = format!("{:?}", x.inhalt);
            soll(h.contains("${subject}") && h.contains(m), h)
        }),
    );
    b.schritt("Abwesenheit aus", t(tom.abwesend_setzen(&Abwesend { an: false, ..weg })));
    let regeln = t(tom.regeln()).map(|r| r.liste.into_iter().filter(|r| r.nach.as_ref() == Some(&dort)).collect::<Vec<_>>());
    let id = b.schritt("Die Regel ist noch da", regeln.and_then(|l| l.into_iter().next().map(|r| r.id).ok_or("fehlt".into())));
    let k = finden(&mut tom, &junk, &format!("Gesperrt {m}"));
    b.schritt("Doch kein Junk", k.and_then(|k| t(tom.aendern(&k.id, Tat::Junk(false, 0), &ein))));
    let post = mail(an("tom"), &format!("Wieder {m}"));
    b.schritt("Kommt wieder an", t(ich.senden(&post)).and_then(|()| warten(|| finden(&mut tom, &ein, &post.betreff))));
    b.schritt("Regel weg", id.ok_or("fehlt".to_string()).and_then(|id| t(tom.regel_weg(&id))));
    b.schritt("Ordner weg", t(tom.ordner_loeschen(&dort)));

    println!("\nDerselbe Raum zweimal");
    let ab = heute(windows_zone).montag() + 16;
    let raum = |titel: &str| Planung {
        titel: format!("{titel} {m}"),
        ort: "Elbe".into(),
        text: String::new(),
        von: Zeit::neu(ab, 900),
        bis: Zeit::neu(ab, 930),
        ganztags: false,
        gaeste: vec![Gast::neu(Wer { name: "Elbe".into(), adresse: an("elbe") }, Rolle::Raum)],
        zeigen: Lage::Beschaeftigt,
        erinnerung: None,
        privat: false,
        serie: None,
        kalender: 0,
        wo: String::new(),
    };
    let antwort = |s: &mut S, titel: String, soll_: Zusage| {
        warten(|| {
            let e = t(s.termine(ab, ab + 1))?.into_iter().find(|e| e.titel == titel).ok_or("fehlt")?;
            let g = t(s.termin(&e.id))?.plan.gaeste;
            soll(g.iter().any(|g| g.rolle == Rolle::Raum && g.zusage == soll_), g).map(|()| e.id)
        })
    };
    let mut buchen = |s: &mut S, titel: &str, zusage| {
        let p = raum(titel);
        let r = t(s.termin_tun(&Tun::Anlegen(Box::new(p.clone())))).and_then(|()| antwort(s, p.titel, zusage));
        b.schritt(&format!("{titel}: {zusage:?}"), r)
    };
    let ids = (buchen(&mut ich, "Erster", Zusage::Ja), buchen(&mut jana, "Zweite", Zusage::Nein));
    let r = t(jana.raeume()).and_then(|l| l.into_iter().find(|r| r.adresse == an("elbe")).ok_or("Raum fehlt".into()));
    let frei = r.and_then(|r| t(jana.belegt(&r, ab, ab + 1)));
    b.schritt("Belegt steht genau einmal da", frei.and_then(|l| soll(l.len() == 1, l)));
    for (s, id) in [(&mut ich, ids.0), (&mut jana, ids.1)] {
        let id = id.unwrap_or_default();
        b.schritt("Absagen", t(s.termin_tun(&Tun::Loeschen { id, umfang: Umfang::Dieser, absagen: true })));
    }

    println!("\n{} gut, {} nicht: {:?}", b.gut, b.schlecht.len(), b.schlecht);
    assert!(b.schlecht.is_empty());
}

/// Dasselbe ohne Exchange.
#[test]
#[ignore = "braucht den Testserver, siehe oben"]
fn ohne_exchange() {
    der_rest(Weg::Jmap);
}

fn der_rest(art: Weg) {
    let als = |n| als(n, art);
    let raum = if art != Weg::Exchange { "elbe" } else { "raum1" };
    let (mut ich, mut jana, mut tom) = (als("pascal"), als("jana"), als("tom"));
    let mut b = Bericht::default();
    let m = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis().to_string();
    let m = &m[5..];
    let ein = ordner(&mut ich, Art::Eingang).unwrap().id;
    let jein = ordner(&mut jana, Art::Eingang).unwrap().id;
    let tein = ordner(&mut tom, Art::Eingang).unwrap().id;
    let tag = heute(windows_zone);

    println!("\nAntworten");
    let brief = |s: &mut S, wo: &str, betreff: &str| -> Result<(Kopf, deskpulse_konto::Brief), String> {
        let k = warten(|| finden(s, wo, betreff))?;
        let x = t(s.mail(&k.id))?;
        Ok((k, x))
    };
    let erste = Ausgang { an: vec![an("pascal"), an("tom")], ..mail(an("pascal"), &format!("Frage {m}")) };
    if let Some((k, _)) = b.schritt("Frage kommt an", t(jana.senden(&erste)).and_then(|()| brief(&mut ich, &ein, &erste.betreff)))
    {
        // Tom ist nicht mehr im Feld, dann bekommt er auch nichts.
        let betreff = format!("Ohne Tom {m}");
        let a = Ausgang { auf: Some((k.id.clone(), Antwort::Alle)), ..mail(an("jana"), &betreff) };
        let r = t(ich.senden(&a)).and_then(|()| brief(&mut jana, &jein, &betreff));
        b.schritt(
            "Allen antworten ohne den Dritten",
            r.and_then(|(_, x)| {
                let text = format!("{:?}", x.inhalt);
                soll(x.an.len() == 1 && x.cc.is_empty() && text.contains("<b>Hallo</b>") && text.matches("Maus").count() == 2, &x)
            }),
        );
        sleep(Duration::from_secs(4));
        b.schritt("Der Dritte bekommt nichts", soll(finden(&mut tom, &tein, &betreff).is_err(), "doch"));
        let (von, zu) = (format!("Umgelenkt {m}"), an("pascal"));
        let a = Ausgang { auf: Some((k.id.clone(), Antwort::Absender)), ..mail(zu, &von) };
        if let Some((_, x)) =
            b.schritt("Antwort nur an mich selbst", t(ich.senden(&a)).and_then(|()| brief(&mut ich, &ein, &von)))
        {
            // Exchange schreibt vor zehn Uhr eine Null davor.
            let uhr = [1, 2].map(|n| format!(" {:0n$}:", k.eingang.minute / 60));
            let alles = format!("{:?}", x.inhalt);
            b.schritt(
                "Über der alten Mail steht die Zeit von hier",
                soll(uhr.iter().any(|u| alles.contains(u)) && alles.contains("Gesendet"), alles),
            );
        }
        sleep(Duration::from_secs(4));
        b.schritt("Der Absender bekommt nichts", soll(finden(&mut jana, &jein, &von).is_err(), "doch"));
        b.schritt("Unterhaltung", {
            let r = brief(&mut ich, &ein, &von);
            r.and_then(|(n, _)| soll(!n.unterhaltung.is_empty(), (&n.unterhaltung, &k.unterhaltung)))
        });
    }
    let datei = Ausgang { dateien: vec![("Plan.txt".into(), b"Plan".to_vec())], ..mail(an("pascal"), &format!("Datei {m}")) };
    if let Some((k, _)) = b.schritt("Mail mit Datei", t(jana.senden(&datei)).and_then(|()| brief(&mut ich, &ein, &datei.betreff)))
    {
        let betreff = format!("Weiter {m}");
        let a = Ausgang { auf: Some((k.id, Antwort::Weiter)), ..mail(an("tom"), &betreff) };
        b.schritt(
            "Weiterleiten nimmt die Datei mit",
            t(ich.senden(&a)).and_then(|()| brief(&mut tom, &tein, &betreff)).and_then(|(_, x)| soll(x.anhaenge.len() == 1, &x)),
        );
    }

    println!("\nSpäter und Lesebestätigung");
    let jetzt = deskpulse_konto::zeit::jetzt(windows_zone);
    let gleich = if jetzt.minute < 1437 { Zeit::neu(jetzt.tag, jetzt.minute + 2) } else { Zeit::neu(jetzt.tag + 1, 2) };
    let s = Ausgang { spaeter: Some(gleich), ..mail(an("jana"), &format!("Später {m}")) };
    b.schritt("Später senden", t(ich.senden(&s)));
    sleep(Duration::from_secs(10));
    b.schritt("Ist noch nicht da", soll(finden(&mut jana, &jein, &s.betreff).is_err(), "schon da"));
    let q = Ausgang { quittung: true, ..mail(an("jana"), &format!("Quittung {m}")) };
    b.schritt("Mit Lesebestätigung", t(ich.senden(&q)).and_then(|()| brief(&mut jana, &jein, &q.betreff)).map(|_| ()));

    println!("\nKategorien, Regeln, Junk");
    let kat = format!("DP {m}");
    b.schritt(
        "Kategorie anlegen",
        t(ich.kategorie_neu(&kat, 4)).and_then(|()| t(ich.kategorien())).and_then(|l| soll(l.contains(&(kat.clone(), 4)), l)),
    );
    let ziel = format!("Regel {m}");
    if let Some(o) =
        b.schritt("Ordner für die Regel", t(ich.ordner_anlegen(None, None, &ziel)).and_then(|()| benannt(&mut ich, &ziel)))
    {
        b.schritt("Regel anlegen", t(ich.regel_neu(&an("tom"), &o.id)));
        let r = t(ich.regeln()).and_then(|r| {
            let gibt = r.liste.iter().find(|r| r.nach.as_deref() == Some(&o.id)).map(|r| r.id.clone());
            gibt.ok_or(format!("{r:?}"))
        });
        let id = b.schritt("Regel steht da", r);
        let post = mail(an("pascal"), &format!("Sortiert {m}"));
        b.schritt("Regel wirkt", t(tom.senden(&post)).and_then(|()| warten(|| finden(&mut ich, &o.id, &post.betreff))));
        if let Some(id) = id {
            b.schritt(
                "Regel löschen",
                t(ich.regel_weg(&id)).and_then(|()| t(ich.regeln())).and_then(|r| soll(r.liste.iter().all(|r| r.id != id), r)),
            );
        }
        b.schritt("Ordner wieder weg", t(ich.ordner_loeschen(&o.id)));
    }
    let junk = ordner(&mut ich, Art::Junk).map(|o| o.id);
    if let Some(junk) = b.schritt("Junk-Ordner", junk) {
        let post = mail(an("pascal"), &format!("Werbung {m}"));
        let r = t(tom.senden(&post)).and_then(|()| warten(|| finden(&mut ich, &ein, &post.betreff)));
        let r = r
            .and_then(|k| t(ich.aendern(&k.id, Tat::Junk(true, 0), &junk)))
            .and_then(|_| warten(|| finden(&mut ich, &junk, &post.betreff)));
        if let Some(k) = b.schritt("Als Junk melden", r) {
            let r = t(ich.aendern(&k.id, Tat::Junk(false, 0), &ein));
            b.schritt("Kein Junk", r.and_then(|_| warten(|| finden(&mut ich, &ein, &post.betreff))));
        }
    }

    println!("\nAufgaben und Kontakte");
    let titel = format!("Aufgabe {m}");
    let r = t(ich.aufgabe_tun(&AufgabeTat::Neu(titel.clone(), Some(tag + 1)))).and_then(|()| t(ich.aufgaben()));
    let r = r.and_then(|l| l.iter().find(|a| a.titel == titel).cloned().ok_or(format!("{l:?}")));
    if let Some(a) = b.schritt("Aufgabe anlegen", r) {
        b.schritt("Aufgabe am richtigen Tag", soll(a.faellig == Some(tag + 1), &a));
        for (name, fertig) in [("Aufgabe abhaken", true), ("Haken zurück", false)] {
            let r = t(ich.aufgabe_tun(&AufgabeTat::Erledigt(a.id.clone(), fertig))).and_then(|()| t(ich.aufgaben()));
            b.schritt(name, r.and_then(|l| soll(l.iter().any(|x| x.titel == titel) != fertig, l)));
        }
        let _ = ich.aufgabe_tun(&AufgabeTat::Erledigt(a.id, true));
    }
    let k = Kontakt {
        id: String::new(),
        name: format!("Test Öhler {m}"),
        adresse: format!("oehler{m}@kunde.internal"),
        firma: "Kunde & Co".into(),
        telefon: "0201 1".into(),
        handy: "0170 2".into(),
    };
    let holen = |s: &mut S, n: &str| t(s.kontakte()).map(|l| l.into_iter().find(|k| k.name == n));
    let r = t(ich.kontakt_tun(&KontaktTat::Neu(k.clone())))
        .and_then(|()| holen(&mut ich, &k.name))
        .and_then(|k| k.ok_or("fehlt".into()));
    if let Some(alt) = b.schritt("Kontakt anlegen", r) {
        b.schritt("Kontakt vollständig", soll(Kontakt { id: String::new(), ..alt.clone() } == k, &alt));
        let neu = Kontakt { handy: String::new(), ..alt.clone() };
        let r = t(ich.kontakt_tun(&KontaktTat::Aendern { alt: alt.clone(), neu })).and_then(|()| holen(&mut ich, &k.name));
        b.schritt(
            "Handy leeren",
            r.and_then(|k| soll(k.as_ref().is_some_and(|k| k.handy.is_empty() && k.telefon == "0201 1"), k)),
        );
        let r = t(ich.kontakt_tun(&KontaktTat::Weg(alt.id))).and_then(|()| holen(&mut ich, &k.name));
        b.schritt("Kontakt löschen", r.and_then(|k| soll(k.is_none(), k)));
    }

    println!("\nSuche");
    let alle = [ein.clone()];
    for (name, frage, gut) in [
        ("Mit Anhang", format!("betreff:\"Datei {m}\" mit:anhang"), 1),
        ("Von jemandem", format!("von:Jana {m}"), 2),
        ("Heute", format!("betreff:\"Frage {m}\" ab:{0} bis:{0}", kurz(tag)), 1),
        // Einen Tag mehr fragt die App selbst ab, den siebt die Liste. Kurz nach Mitternacht ist dort noch gestern.
        ("Vor heute nichts", format!("Frage {m} bis:{}", kurz(tag + -3)), 0),
    ] {
        b.schritt(
            name,
            warten(|| {
                let n = t(ich.suchen(&frage, &alle, 20))?.mails.len();
                soll(n == gut, (&frage, n))
            }),
        );
    }

    println!("\nKalender");
    let gast = |n: &str, r| Gast::neu(Wer { name: n.into(), adresse: an(n) }, r);
    let ab = tag + 10;
    let plan = Planung {
        titel: format!("Raumtreffen {m}"),
        ort: String::new(),
        text: "Hallo".into(),
        von: Zeit::neu(ab, 600),
        bis: Zeit::neu(ab, 660),
        ganztags: false,
        gaeste: vec![gast("jana", Rolle::Muss), gast(raum, Rolle::Raum)],
        zeigen: Lage::Beschaeftigt,
        erinnerung: Some(1440),
        privat: false,
        serie: None,
        kalender: 0,
        wo: String::new(),
    };
    let da = |s: &mut S, titel: &str| -> Result<Vec<deskpulse_konto::Eintrag>, String> {
        let l: Vec<_> = t(s.termine(ab, ab + 40))?.into_iter().filter(|e| e.titel.contains(titel)).collect();
        if l.is_empty() { Err(format!("{titel} fehlt")) } else { Ok(l) }
    };
    b.schritt("Mit Raum einladen", t(ich.termin_tun(&Tun::Anlegen(Box::new(plan.clone())))));
    b.schritt(
        "Raum sagt zu",
        warten(|| {
            let e = da(&mut ich, &plan.titel)?.remove(0);
            let d = t(ich.termin(&e.id))?;
            soll(d.plan.gaeste.iter().any(|g| g.rolle == Rolle::Raum && g.zusage == Zusage::Ja), d.plan.gaeste)
        }),
    );
    b.schritt("Erinnerung bleibt", da(&mut ich, &plan.titel).and_then(|e| soll(e[0].erinnerung == Some(1440), &e)));
    let bei_jana = b.schritt("Bei Jana", warten(|| da(&mut jana, &plan.titel)));
    if let Some(e) = bei_jana {
        let id = e[0].id.clone();
        b.schritt(
            "Weiterleiten an Tom",
            t(jana.termin_tun(&Tun::Weiterleiten { id: id.clone(), an: vec![an("tom")], text: "Komm mit".into() })),
        );
        if art != Weg::Exchange {
            // Dort trägt der Server Weitergeleitetes nicht selbst ein, das macht die App mit der Antwort.
            let brief = warten(|| finden(&mut tom, &tein, &plan.titel)).and_then(|k| t(tom.mail(&k.id)));
            let e = brief.and_then(|x| x.einladung.ok_or("ohne Termin".into()));
            if let Some(e) = b.schritt("Weitergeleitete Mail kennt den Termin", e) {
                b.schritt("  und lässt sich öffnen", t(tom.termin(&e.termin)).and_then(|d| soll(d.plan.titel == plan.titel, d)));
                let ja = Tun::Antworten {
                    id: e.termin,
                    umfang: Umfang::Dieser,
                    zusage: Zusage::Ja,
                    text: String::new(),
                    vorschlag: None,
                };
                b.schritt("Tom sagt zu", t(tom.termin_tun(&ja)));
                b.schritt(
                    "Pascal sieht Tom",
                    warten(|| {
                        let e = da(&mut ich, &plan.titel)?.remove(0);
                        let g = t(ich.termin(&e.id))?.plan.gaeste;
                        soll(g.iter().any(|g| g.wer.adresse == an("tom") && g.zusage == Zusage::Ja), g)
                    }),
                );
            }
        }
        b.schritt("Tom hat die Einladung", warten(|| da(&mut tom, &plan.titel)));
        let v = Some((Zeit::neu(ab, 720), Zeit::neu(ab, 780)));
        b.schritt("Andere Zeit vorschlagen", {
            t(jana.termin_tun(&Tun::Antworten {
                id,
                umfang: Umfang::Dieser,
                zusage: Zusage::Vorbehalt,
                text: "Später?".into(),
                vorschlag: v,
            }))
        });
        b.schritt(
            "Vorbehalt kommt an",
            warten(|| {
                let e = da(&mut ich, &plan.titel)?.remove(0);
                let d = t(ich.termin(&e.id))?;
                soll(d.plan.gaeste.iter().any(|g| g.zusage == Zusage::Vorbehalt), d.plan.gaeste)
            }),
        );
        let r = da(&mut ich, &plan.titel).and_then(|mut e| {
            let id = e.remove(0).id;
            let d = t(ich.termin(&id))?;
            let neu = Planung { von: Zeit::neu(ab, 840), bis: Zeit::neu(ab, 900), ..d.plan.clone() };
            t(ich.termin_tun(&Tun::Aendern { id, umfang: Umfang::Dieser, vorher: Box::new(d.plan), neu: Box::new(neu) }))
        });
        b.schritt("Verschieben", r);
        b.schritt(
            "Neue Zeit bei Jana",
            warten(|| da(&mut jana, &plan.titel).and_then(|e| soll(e[0].von == Zeit::neu(ab, 840), &e))),
        );
        b.schritt(
            "Neue Zeit im Raum",
            warten(|| {
                let r = t(ich.raeume())?.into_iter().find(|r| r.adresse == an(raum)).ok_or("kein Raum")?;
                let l = t(ich.belegt(&r, ab, ab + 1))?;
                soll(l.len() == 1, l)
            }),
        );
        let r = da(&mut ich, &plan.titel)
            .and_then(|mut e| t(ich.termin_tun(&Tun::Loeschen { id: e.remove(0).id, umfang: Umfang::Dieser, absagen: true })));
        b.schritt("Absagen", r);
        b.schritt("Danach überall weg", warten(|| soll(da(&mut ich, &plan.titel).is_err(), "noch da")));
    }
    let serie = Planung {
        titel: format!("Serie {m}"),
        gaeste: vec![],
        serie: Some(Serie { takt: Takt::Wochen(1, vec![ab.wochentag()]), ende: Ende::Nach(4) }),
        ..plan.clone()
    };
    b.schritt(
        "Serie anlegen",
        t(ich.termin_tun(&Tun::Anlegen(Box::new(serie.clone()))))
            .and_then(|()| da(&mut ich, &serie.titel))
            .and_then(|l| soll(l.len() == 4 && l.iter().all(|e| e.serie && e.von.minute == 600), l)),
    );
    let r = da(&mut ich, &serie.titel).and_then(|l| {
        let id = l[1].id.clone();
        let d = t(ich.termin(&id))?;
        soll(d.plan.serie == serie.serie, &d.plan.serie)?;
        let neu = Planung { von: Zeit::neu(ab + 7, 720), bis: Zeit::neu(ab + 7, 780), ..d.plan.clone() };
        t(ich.termin_tun(&Tun::Aendern { id, umfang: Umfang::Dieser, vorher: Box::new(d.plan), neu: Box::new(neu) }))?;
        let l = da(&mut ich, &serie.titel)?;
        soll(l.iter().map(|e| e.von.minute).collect::<Vec<_>>() == [600, 720, 600, 600], l)
    });
    b.schritt("Nur einen verschieben", r);
    let r = da(&mut ich, &serie.titel).and_then(|l| {
        let id = l[2].id.clone();
        let d = t(ich.termin(&id))?;
        let tag = ab + 15;
        let takt = Some(Serie { takt: Takt::Wochen(2, vec![tag.wochentag()]), ende: Ende::Nach(3) });
        let neu = Planung { von: Zeit::neu(tag, 600), bis: Zeit::neu(tag, 660), serie: takt.clone(), ..d.plan.clone() };
        t(ich.termin_tun(&Tun::Aendern { id, umfang: Umfang::Alle, vorher: Box::new(d.plan), neu: Box::new(neu) }))?;
        let l: Vec<_> = t(ich.termine(ab + -7, ab + 60))?.into_iter().filter(|e| e.titel == serie.titel).collect();
        let soll_ = [1, 15, 29].map(|n| Zeit::neu(ab + n, 600));
        soll(l.iter().map(|e| e.von).collect::<Vec<_>>() == soll_, &l)?;
        let d = t(ich.termin(&l[0].id))?;
        soll(d.plan.serie == takt, d.plan.serie)
    });
    b.schritt("Aus jede Woche wird alle zwei, an einem anderen Tag", r);
    let r = da(&mut ich, &serie.titel)
        .and_then(|l| t(ich.termin_tun(&Tun::Loeschen { id: l[0].id.clone(), umfang: Umfang::Alle, absagen: false })));
    b.schritt("Ganze Serie löschen", r.and_then(|()| soll(da(&mut ich, &serie.titel).is_err(), "noch da")));
    let dort = Planung { titel: format!("Dienst {m}"), gaeste: vec![], wo: an("support"), ..plan.clone() };
    let r = t(ich.termin_tun(&Tun::Anlegen(Box::new(dort.clone())))).and_then(|()| {
        soll(da(&mut ich, &dort.titel).is_err(), "steht im eigenen Kalender")?;
        let l = t(ich.termine_von(&an("support"), ab, ab + 1))?;
        let e = l.iter().find(|e| e.titel == dort.titel).ok_or(format!("fehlt, da ist {l:?}"))?;
        soll((e.von, e.bis) == (dort.von, dort.bis), e)?;
        let id = finden_in(&mut ich, &an("support"), &dort.titel, ab)?;
        t(ich.termin_tun(&Tun::Loeschen { id, umfang: Umfang::Dieser, absagen: false }))
    });
    b.schritt("Im geteilten Kalender anlegen und löschen", r);
    let fremd = Planung { wo: an("jana"), ..dort.clone() };
    b.schritt(
        "In fremden Kalendern nicht",
        match ich.termin_tun(&Tun::Anlegen(Box::new(fremd))) {
            Err(Fehler::Fehlt(t)) if t.contains("nichts eintragen") => Ok(()),
            r => Err(format!("{r:?}")),
        },
    );
    let geheim = Planung { titel: format!("Geheim {m}"), gaeste: vec![], privat: true, ..plan.clone() };
    b.schritt(
        "Privater Termin",
        t(ich.termin_tun(&Tun::Anlegen(Box::new(geheim.clone()))))
            .and_then(|()| da(&mut ich, &geheim.titel))
            .and_then(|l| t(ich.termin(&l[0].id)))
            .and_then(|d| soll(d.plan.privat, d.plan)),
    );
    b.schritt(
        "Andere sehen den Titel nicht",
        t(jana.termine_von(&an("pascal"), ab, ab + 1))
            .and_then(|l| soll(!l.is_empty() && l.iter().all(|e| !e.titel.contains("Geheim")), l)),
    );
    if let Ok(l) = da(&mut ich, &geheim.titel) {
        let _ = ich.termin_tun(&Tun::Loeschen { id: l[0].id.clone(), umfang: Umfang::Dieser, absagen: false });
    }

    println!("\nGeteiltes Postfach");
    let _ = ich.ordner_von(&an("support"));
    let g = Ausgang { postfach: Some(an("support")), ..mail(an("jana"), &format!("Vom Support {m}")) };
    b.schritt(
        "Senden als Support",
        t(ich.senden(&g))
            .and_then(|()| brief(&mut jana, &jein, &g.betreff))
            .and_then(|(_, x)| soll(x.adresse == an("support"), &x)),
    );
    println!("\nSpäter gesendet");
    let mut r = Err(String::new());
    for _ in 0..18 {
        r = finden(&mut jana, &jein, &s.betreff);
        if r.is_ok() {
            break;
        }
        sleep(Duration::from_secs(10));
    }
    b.schritt("Kommt zur gewählten Zeit", r);

    println!("\n{} gut, {} nicht: {:?}", b.gut, b.schlecht.len(), b.schlecht);
    assert!(b.schlecht.is_empty());
}

/// Ein winziges Bild, jedes mit eigenem Inhalt.
fn bild(n: u8) -> Vec<u8> {
    let mut b = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR\x00\x00\x00\x01\x00\x00\x00\x01\x08\x02\x00\x00\x00".to_vec();
    b.extend([n; 30]);
    b
}

fn als_quelle(daten: &[u8]) -> String {
    use base64::prelude::*;
    format!("data:image/png;base64,{}", BASE64_STANDARD.encode(daten))
}

/// Liefert eine Mail so ein, wie sie von draußen käme. Nur an den Exchange in der Test-VM.
fn von_draussen(von: &str, an: &str, roh: &str) -> Result<(), String> {
    use std::io::{BufRead, BufReader, Write};
    let f = |e: std::io::Error| e.to_string();
    if !an.ends_with("@firma.internal") {
        // Der Testserver hört nicht auf SMTP. Dort liegt sie gleich im Posteingang.
        let roh = format!("From: {von}\r\nTo: {an}\r\nMIME-Version: 1.0\r\n{}", roh.replace('\n', "\r\n"));
        return t(testserver::einwerfen(an.split('@').next().unwrap_or(""), &roh, windows_zone));
    }
    let mut hin = std::net::TcpStream::connect("ex1.firma.test:25").map_err(f)?;
    hin.set_read_timeout(Some(Duration::from_secs(60))).map_err(f)?;
    let mut her = BufReader::new(hin.try_clone().map_err(f)?);
    let mut sagen = |was: String, soll: char| -> Result<(), String> {
        hin.write_all(was.as_bytes()).map_err(f)?;
        loop {
            let mut z = String::new();
            her.read_line(&mut z).map_err(f)?;
            if !z.starts_with(soll) {
                return Err(format!("SMTP: {z}"));
            }
            if z.as_bytes().get(3) != Some(&b'-') {
                return Ok(());
            }
        }
    };
    sagen(String::new(), '2')?;
    sagen("EHLO kunde.internal\r\n".into(), '2')?;
    sagen(format!("MAIL FROM:<{von}>\r\n"), '2')?;
    sagen(format!("RCPT TO:<{an}>\r\n"), '2')?;
    sagen("DATA\r\n".into(), '3')?;
    sagen(format!("From: {von}\r\nTo: {an}\r\nMIME-Version: 1.0\r\n{}\r\n.\r\n", roh.replace('\n', "\r\n")), '2')?;
    sagen("QUIT\r\n".into(), '2')
}

/// Mails, die es in sich haben. Läuft in der Test-VM, braucht dort `rechte.ps1`: Pascal darf Toms Posteingang nur lesen.
#[test]
#[ignore = "braucht den Exchange in der Test-VM"]
fn schwierige_mails() {
    schwierige_mails_mit(Weg::Exchange);
}

/// Dasselbe ohne Exchange.
#[test]
#[ignore = "braucht den Testserver, siehe oben"]
fn schwierige_mails_jmap() {
    testserver::freigeben(windows_zone).unwrap();
    schwierige_mails_mit(Weg::Jmap);
}

#[test]
#[ignore = "braucht den Testserver, siehe oben"]
fn schwierige_mails_imap() {
    schwierige_mails_mit(Weg::Imap);
}

fn schwierige_mails_mit(art: Weg) {
    use base64::prelude::*;
    let als = |n| als(n, art);
    // Der Testserver hat nur drei Leute.
    let dritte = if art != Weg::Exchange { "tom" } else { "mia" };
    let (mut ich, mut jana, mut tom, mut mia) = (als("pascal"), als("jana"), als("tom"), als(dritte));
    let mut b = Bericht::default();
    let m = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis().to_string();
    let m = &m[5..];
    let ein = ordner(&mut ich, Art::Eingang).unwrap().id;
    let jein = ordner(&mut jana, Art::Eingang).unwrap().id;
    let tein = ordner(&mut tom, Art::Eingang).unwrap().id;
    let brief = |s: &mut S, wo: &str, betreff: &str| -> Result<(Kopf, deskpulse_konto::Brief), String> {
        let k = warten(|| finden(s, wo, betreff))?;
        let x = t(s.mail(&k.id))?;
        Ok((k, x))
    };
    let html = |x: &deskpulse_konto::Brief| match &x.inhalt {
        Inhalt::Html(t) | Inhalt::Text(t) => t.clone(),
        i => format!("{i:?}"),
    };

    println!("\nBilder im Text");
    let mit_bild = |an: String, betreff: &str, n: u8| Ausgang {
        text: "Oben\n\n[Bild.png]\n\nUnten".into(),
        gestalt: vec![Marke { ort: 0..4, stil: Stil::Rot }, Marke { ort: 0..4, stil: Stil::Gross }],
        dateien: vec![("Bild.png".into(), bild(n))],
        ..mail(an, betreff)
    };
    let a = mit_bild(an("jana"), &format!("Bild {m}"), 1);
    let r = t(ich.senden(&a)).and_then(|()| brief(&mut jana, &jein, &a.betreff));
    b.schritt(
        "Bild steht im Text, nicht als Anhang",
        r.and_then(|(_, x)| {
            let h = html(&x);
            let ort = (h.find("Oben"), h.find(&als_quelle(&bild(1))), h.find("Unten"));
            let da = matches!(ort, (Some(a), Some(b), Some(c)) if a < b && b < c);
            soll(da && x.anhaenge.is_empty() && h.contains("#c00000") && h.contains("16pt"), (ort, &x.anhaenge, h.len()))
        }),
    );
    // Beide Bilder der alten Mail heißen gleich, wie bei Outlook oft.
    let teil = |cid: &str, n: u8| {
        format!(
            "--G\nContent-Type: image/png; name=image001.png\nContent-Disposition: inline; filename=image001.png\nContent-ID: <{cid}>\nContent-Transfer-Encoding: base64\n\n{}\n",
            BASE64_STANDARD.encode(bild(n))
        )
    };
    let betreff = format!("Zwei Bilder {m}");
    let roh = format!(
        "Subject: {betreff}\nContent-Type: multipart/related; boundary=G\n\n--G\nContent-Type: text/html\n\n<p>Eins <img src=\"cid:eins@x\"> Zwei <img src=\"cid:zwei@x\"></p>\n{}{}--G--",
        teil("eins@x", 11),
        teil("zwei@x", 12)
    );
    let r = von_draussen("kunde@kunde.internal", &an("pascal"), &roh).and_then(|()| brief(&mut ich, &ein, &betreff));
    if let Some((k, x)) = b.schritt("Mail mit zwei Bildern", r) {
        let h = html(&x);
        let ort = (h.find(&als_quelle(&bild(11))), h.find(&als_quelle(&bild(12))));
        b.schritt("Beide zu sehen, nicht vertauscht", soll(ort.0.is_some() && ort.0 < ort.1 && x.anhaenge.is_empty(), &ort));
        for (name, wie) in [("Antwort", Antwort::Absender), ("Weiterleitung", Antwort::Weiter)] {
            let a = Ausgang { auf: Some((k.id.clone(), wie)), ..mit_bild(an("jana"), &format!("{name} mit Bild {m}"), 13) };
            let r = t(ich.senden(&a)).and_then(|()| brief(&mut jana, &jein, &a.betreff));
            b.schritt(
                &format!("{name} mit eigenem und alten Bildern"),
                r.and_then(|(_, x)| {
                    let h = html(&x);
                    let ort = [13, 11, 12].map(|n| h.find(&als_quelle(&bild(n))));
                    soll(ort.iter().all(Option::is_some) && ort.is_sorted() && x.anhaenge.is_empty(), (ort, &x.anhaenge))
                }),
            );
        }
        // Ohne eigenes Bild geht die Antwort einen anderen Weg.
        let a = Ausgang { auf: Some((k.id, Antwort::Absender)), ..mail(an("jana"), &format!("Schlichte Antwort {m}")) };
        let r = t(ich.senden(&a)).and_then(|()| brief(&mut jana, &jein, &a.betreff));
        b.schritt(
            "Schlichte Antwort behält die alten Bilder",
            r.and_then(|(_, x)| soll([11, 12].iter().all(|n| html(&x).contains(&als_quelle(&bild(*n)))), &x.anhaenge)),
        );
    }

    println!("\nEntwürfe und Dateien");
    let entwuerfe = ordner(&mut ich, Art::Entwuerfe).unwrap().id;
    let gross: Vec<u8> = (0..9_000_000u32).map(|i| (i.wrapping_mul(2_654_435_761) >> 24) as u8).collect();
    let datei = ("Plan & Übersicht.xlsx".to_string(), gross[..200_000].to_vec());
    let e = Ausgang { dateien: vec![datei.clone()], ..mail(an("jana"), &format!("Halb {m}")) };
    let r = t(ich.entwurf(&e)).and_then(|()| brief(&mut ich, &entwuerfe, &e.betreff));
    if let Some((k, x)) = b.schritt("Entwurf mit Datei", r) {
        let da = x.anhaenge.first().ok_or("ohne Anhang".to_string());
        let da = da.and_then(|a| Ok((a.name.clone(), t(ich.anhang(&a.id))?)));
        let da = b.schritt("Datei ist unverändert", da.and_then(|d| soll(d == datei, (&d.0, d.1.len())).map(|()| d)));
        let (text, gestalt) = deskpulse_kern::html::mit_marken(&html(&x));
        b.schritt("Text und Fettschrift sind da", soll(text == e.text && gestalt == e.gestalt, &text));
        let weiter = Ausgang { text: format!("{text}\nDazu"), gestalt, dateien: da.into_iter().collect(), alt: Some(k.id), ..e };
        let r = t(ich.entwurf(&weiter)).and_then(|()| t(ich.mails(&entwuerfe, 0, 100)));
        let r = r.map(|l| l.mails.into_iter().filter(|k| k.betreff == weiter.betreff).collect::<Vec<_>>());
        let r = r.and_then(|l| soll(l.len() == 1, l.len()).map(|()| l[0].id.clone()));
        if let Some(id) = b.schritt("Weitergeschrieben, liegt nur einmal da", r) {
            let r = t(ich.senden(&Ausgang { alt: Some(id), ..weiter.clone() }));
            let r = r.and_then(|()| brief(&mut jana, &jein, &weiter.betreff));
            b.schritt("Kommt mit allem an", r.and_then(|(_, x)| soll(x.anhaenge.len() == 1 && html(&x).contains("Dazu"), &x)));
        }
    }
    let morgen = Zeit::neu(deskpulse_konto::zeit::heute(windows_zone) + 1, 495);
    let p = Ausgang { quittung: true, spaeter: Some(morgen), ..mail(an("jana"), &format!("Geplant {m}")) };
    let r = t(ich.senden(&p)).and_then(|()| brief(&mut ich, &entwuerfe, &p.betreff));
    if art == Weg::Imap {
        b.schritt("Später senden wird abgelehnt", soll(r.is_err(), "ging hinaus"));
    } else if let Some((k, x)) = b.schritt("Geplante Mail liegt in den Entwürfen", r) {
        b.schritt("Zeit und Lesebestätigung sind da", soll(x.quittung && x.spaeter == p.spaeter, (x.quittung, x.spaeter)));
        // So wie die App es macht, wenn jemand daran weiterschreibt und dann doch gleich sendet.
        let doch = Ausgang { spaeter: None, betreff: format!("Doch gleich {m}"), alt: Some(k.id), ..p.clone() };
        b.schritt("Doch gleich senden", t(ich.senden(&doch)).and_then(|()| brief(&mut jana, &jein, &doch.betreff)).map(|_| ()));
        let l = t(ich.mails(&entwuerfe, 0, 100));
        b.schritt("Die geplante ist weg", l.and_then(|l| soll(l.mails.iter().all(|k| k.betreff != p.betreff), "liegt noch da")));
    }
    for name in ["Weber Ja", "Jana Web"].into_iter().filter(|_| art != Weg::Imap) {
        let r = t(ich.personen(name));
        b.schritt(
            &format!("Adressbuch findet „{name}“"),
            r.and_then(|l| soll(l.iter().any(|p| p.adresse.starts_with("jana@")), l)),
        );
    }
    let g = Ausgang { dateien: vec![("Groß.bin".into(), gross.clone())], ..mail(an("jana"), &format!("Neun MB {m}")) };
    let r = t(ich.senden(&g)).and_then(|()| brief(&mut jana, &jein, &g.betreff));
    b.schritt(
        "9 MB kommen unverändert an",
        r.and_then(|(_, x)| t(jana.anhang(&x.anhaenge.first().ok_or("fehlt")?.id))).and_then(|d| soll(d == gross, d.len())),
    );
    let zu_gross = Ausgang { dateien: vec![("Zu groß.bin".into(), vec![7; 24 << 20])], betreff: format!("24 MB {m}"), ..g };
    let r = ich.senden(&zu_gross);
    println!("          24 MB: {r:?}");
    b.schritt(
        "Zu groß für den Server: kommt an oder sagt es klar",
        match r {
            Ok(()) => brief(&mut jana, &jein, &zu_gross.betreff).map(|_| ()),
            Err(f) => soll(matches!(&f, deskpulse_konto::Fehler::Fehlt(t) if t.contains("größer")), f),
        },
    );

    println!("\nMail als Anhang, gefälschter Absender");
    let betreff = format!("Umschlag {m}");
    let roh = format!(
        "Subject: {betreff}\nContent-Type: multipart/mixed; boundary=G\n\n--G\nContent-Type: text/plain\n\nSiehe Anhang\n--G\nContent-Type: message/rfc822\nContent-Disposition: attachment\n\nFrom: innen@kunde.internal\nTo: x@kunde.internal\nSubject: Innen {m}\nContent-Type: text/plain\n\nDas ist innen\n--G--"
    );
    let r = von_draussen("kunde@kunde.internal", &an("pascal"), &roh).and_then(|()| brief(&mut ich, &ein, &betreff));
    b.schritt(
        "Angehängte Mail lässt sich öffnen",
        r.and_then(|(_, x)| {
            let a = x.anhaenge.first().ok_or("ohne Anhang")?;
            let d = String::from_utf8_lossy(&t(ich.anhang(&a.id))?).into_owned();
            soll(a.name == format!("Innen {m}.eml") && d.contains("Das ist innen"), (&a.name, d.len()))
        }),
    );
    for (wie, falsch) in [("fail", true), ("pass", false)] {
        let betreff = format!("Echt {wie} {m}");
        let roh = format!(
            "Subject: {betreff}\nAuthentication-Results: mx.firma.internal; spf=none; dmarc={wie} header.from=kunde.internal\n\nBitte zahlen"
        );
        let r = von_draussen("chef@kunde.internal", &an("pascal"), &roh).and_then(|()| brief(&mut ich, &ein, &betreff));
        if let Some((k, _)) =
            b.schritt(&format!("dmarc={wie}"), r.and_then(|(k, x)| soll(x.gefaelscht == falsch, &x).map(|()| (k, x))))
            && falsch
        {
            let datei = t(ich.mail_datei(&k.id));
            let a = |d| Ausgang { dateien: vec![("Verdacht.eml".into(), d)], ..mail(an("jana"), &format!("An die IT {m}")) };
            let r = datei.and_then(|d| t(ich.senden(&a(d)))).and_then(|()| brief(&mut jana, &jein, &format!("An die IT {m}")));
            b.schritt(
                "Als Anhang weitergeleitet, mit allem im Kopf",
                r.and_then(|(_, x)| {
                    let a = x.anhaenge.first().ok_or("ohne Anhang")?;
                    let d = String::from_utf8_lossy(&t(jana.anhang(&a.id))?).into_owned();
                    soll(a.name.ends_with(".eml") && d.contains("dmarc=fail") && d.contains("Bitte zahlen"), (&a.name, d.len()))
                }),
            );
        }
    }

    println!("\nLesebestätigung und Abwesenheit");
    let q = Ausgang { quittung: true, ..mail(an("jana"), &format!("Quittung {m}")) };
    let r = t(ich.senden(&q)).and_then(|()| brief(&mut jana, &jein, &q.betreff));
    if let Some((k, _)) = b.schritt("Bittet um Bestätigung", r) {
        b.schritt(
            "Die Bitte steht in der Mail",
            t(jana.mail_datei(&k.id)).and_then(|d| {
                let d = String::from_utf8_lossy(&d).to_lowercase();
                soll(d.contains("disposition-notification-to:") && d.contains("pascal@"), "fehlt")
            }),
        );
        b.schritt("Gelesen ohne Bestätigung", t(jana.aendern(&k.id, Tat::Gelesen(true), "")));
        let papier = ordner(&mut jana, Art::Geloescht).unwrap().id;
        let r = t(jana.aendern(&k.id, Tat::Gelesen(false), "")).and_then(|_| t(jana.aendern(&k.id, Tat::Nach(0), &papier)));
        let r = r.and_then(|_| finden(&mut jana, &papier, &q.betreff)).and_then(|k| t(jana.aendern(&k.id, Tat::Weg, "")));
        b.schritt("Ungelesen endgültig gelöscht", r);
        sleep(Duration::from_secs(6));
        let l = t(ich.mails(&ein, 0, 50)).map(|l| l.mails.into_iter().find(|k| k.betreff.contains(&q.betreff)));
        b.schritt("Der Absender bekommt keine Meldung", l.and_then(|l| soll(l.is_none(), l)));
    }
    // So schickt Outlook die Bestätigung, wenn jemand zustimmt.
    let betreff = format!("Gelesen: Bericht {m}");
    let roh = format!(
        "Subject: {betreff}\nContent-Type: multipart/report; report-type=disposition-notification; boundary=G\n\n--G\nContent-Type: text/plain\n\nIhre Nachricht wurde gelesen\n--G\nContent-Type: message/disposition-notification\n\nReporting-UA: x\nFinal-Recipient: rfc822; jana@firma.internal\nOriginal-Message-ID: <{m}@firma.internal>\nDisposition: manual-action/MDN-sent-manually; displayed\n\n--G--"
    );
    let r = von_draussen("jana@firma.internal", &an("pascal"), &roh).and_then(|()| brief(&mut ich, &ein, &betreff));
    if let Some((k, x)) = b.schritt("Bestätigung kommt an und geht auf", r) {
        b.schritt("Darin steht etwas", soll(!html(&x).trim().is_empty(), &x));
        for (name, tat) in
            [("Bestätigung gelesen", Tat::Gelesen(true)), ("Bestätigung mit Fahne", Tat::Fahne(Fahne::Offen(None)))]
        {
            b.schritt(name, t(ich.aendern(&k.id, tat, "")));
        }
        b.schritt("Bestätigung löschen", t(ich.aendern(&k.id, Tat::Weg, "")));
    }
    if art == Weg::Imap {
        println!("\n{} gut, {} nicht: {:?}", b.gut, b.schlecht.len(), b.schlecht);
        assert!(b.schlecht.is_empty());
        return;
    }
    let weg = Abwesend { an: true, zeit: None, innen: format!("Bin im Urlaub {m}"), aussen: String::new(), wer: Aussen::Niemand };
    b.schritt("Mia ist weg", t(mia.abwesend_setzen(&weg)));
    let r = t(jana.senden(&mail(an(dritte), &format!("Bist du da {m}"))));
    let mut da = r.and(Err(String::new()));
    for _ in 0..6 {
        da = warten(|| {
            let l = t(jana.mails(&jein, 0, 30))?.mails;
            for k in l.iter().filter(|k| k.betreff.contains(&format!("Bist du da {m}"))) {
                if html(&t(jana.mail(&k.id))?).contains(&weg.innen) {
                    return Ok(());
                }
            }
            Err(format!("keine Antwort unter {:?}", l.iter().map(|k| &k.betreff).take(5).collect::<Vec<_>>()))
        });
        if da.is_ok() {
            break;
        }
    }
    b.schritt("Die Kollegin bekommt die Antwort", da);
    b.schritt("Mia ist wieder da", t(mia.abwesend_setzen(&Abwesend { an: false, ..weg })));

    println!("\nPostfach mit Leserecht");
    let post = mail(an("tom"), &format!("Nur lesen {m}"));
    let r = t(jana.senden(&post)).and_then(|()| warten(|| finden(&mut tom, &tein, &post.betreff))).map(|_| ());
    let r = r.and_then(|()| t(ich.ordner_von(&an("tom")))).and_then(|o| {
        let o = o.into_iter().find(|o| o.art == Art::Eingang).ok_or("ohne Posteingang")?;
        brief(&mut ich, &o.id, &post.betreff)
    });
    if let Some((k, _)) = b.schritt("Fremde Mail lesen", r) {
        let papier = ordner(&mut ich, Art::Geloescht).unwrap().id;
        for (name, tat) in [("Löschen", Tat::Nach(0)), ("Endgültig löschen", Tat::Weg), ("Fahne", Tat::Fahne(Fahne::Erledigt))]
        {
            let r = ich.aendern(&k.id, tat, &papier);
            println!("          {name}: {r:?}");
            b.schritt(&format!("{name} wird abgelehnt"), soll(r.is_err(), r));
        }
        b.schritt("Sie liegt noch bei Tom", finden(&mut tom, &tein, &post.betreff));
        b.schritt("Und nicht bei mir", soll(finden(&mut ich, &papier, &post.betreff).is_err(), "doch"));
    }

    println!("\n{} gut, {} nicht: {:?}", b.gut, b.schlecht.len(), b.schlecht);
    assert!(b.schlecht.is_empty());
}

/// Termine, die es in sich haben. Läuft in der Test-VM, braucht dort `rechte.ps1`: Pascal darf Janas Kalender lesen.
/// Eine gestaltete Signatur mit Links und Logo, so wie sie beim Empfänger und in den Entwürfen ankommt.
#[test]
#[ignore = "braucht den Testserver, siehe oben"]
fn signaturen() {
    let schlecht: Vec<String> = [("EWS", Weg::Exchange), ("JMAP", Weg::Jmap), ("IMAP", Weg::Imap)]
        .into_iter()
        .flat_map(|(name, art)| signaturen_mit(name, art).into_iter().map(move |f| format!("{name}: {f}")))
        .collect();
    assert!(schlecht.is_empty(), "{schlecht:?}");
}

fn signaturen_mit(weg: &str, art: Weg) -> Vec<String> {
    println!("\nSignaturen über {weg}");
    let (mut ich, mut jana, mut b) = (als("pascal", art), als("jana", art), Bericht::default());
    let m = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis();
    let roh = r#"<p>Viele Grüße</p><p>&nbsp;</p><p><b style="color:#c00000">Pascal Beispiel</b></p>
        <p><a href="https://firma.example/?a=1&amp;b=2">Unsere Seite</a>, <a href="tel:+4930123">Büro</a></p>
        <p><img src="Logo/image001.png" width=123></p>"#;
    let (s, fehlen) = aus_outlook("Firma", roh.as_bytes(), |_| Some(bild(77)));
    assert_eq!((fehlen, s.bilder.len(), s.links.len()), (0, 1, 2));
    let vorn = "Hallo Jana,\n\n";
    let hin = |o: &std::ops::Range<usize>| o.start + vorn.len()..o.end + vorn.len();
    let a = Ausgang {
        text: format!("{vorn}{}", s.text),
        gestalt: s.gestalt.iter().map(|m| Marke { ort: hin(&m.ort), stil: m.stil }).collect(),
        links: s.links.iter().map(|l| Link { ort: hin(&l.ort), ziel: l.ziel.clone() }).collect(),
        breiten: vec![(s.bilder[0].name.clone(), 123)],
        dateien: vec![(s.bilder[0].name.clone(), bild(77))],
        ..mail(an("jana"), &format!("Signatur {weg} {m}"))
    };
    let pruefen = |x: &deskpulse_konto::Brief| {
        let Inhalt::Html(h) = &x.inhalt else { return Err(format!("kein HTML: {:?}", x.inhalt)) };
        let g = deskpulse_kern::html::lesen(h);
        let ort = s.finden(&g.text).map(|o| o.start);
        let ziele: Vec<_> = g.links.iter().map(|l| l.ziel.as_str()).collect();
        let bunt = g.marken == a.gestalt;
        soll(
            ort == Some(vorn.len())
                && bunt
                && ziele == ["https://firma.example/?a=1&b=2", "tel:+4930123"]
                && h.contains(&als_quelle(&bild(77)))
                && matches!(g.breiten.as_slice(), [(_, 123)])
                && x.anhaenge.is_empty(),
            (ort, &g, &x.anhaenge),
        )
    };
    let brief = |s: &mut S, wo: &str| {
        let k = warten(|| finden(s, wo, &a.betreff))?;
        t(s.mail(&k.id)).map(|x| (k, x))
    };
    let jein = ordner(&mut jana, Art::Eingang).unwrap().id;
    let entwuerfe = ordner(&mut ich, Art::Entwuerfe).unwrap().id;
    let r = t(ich.entwurf(&a)).and_then(|()| brief(&mut ich, &entwuerfe));
    if let Some((k, x)) = b.schritt("Entwurf gesichert", r) {
        b.schritt("Im Entwurf ist die Signatur wiederzufinden", pruefen(&x));
        let r = t(ich.senden(&Ausgang { alt: Some(k.id), ..a.clone() })).and_then(|()| brief(&mut jana, &jein));
        b.schritt("Kommt mit Farbe, Links und Logo an", r.and_then(|(_, x)| pruefen(&x)));
    }
    b.schlecht
}

#[test]
#[ignore = "braucht den Exchange in der Test-VM"]
fn schwierige_termine() {
    schwierige_termine_mit(Weg::Exchange);
}

/// Dasselbe ohne Exchange.
#[test]
#[ignore = "braucht den Testserver, siehe oben"]
fn schwierige_termine_jmap() {
    testserver::freigeben(windows_zone).unwrap();
    schwierige_termine_mit(Weg::Jmap);
}

fn schwierige_termine_mit(art: Weg) {
    use deskpulse_konto::termin::{Ergebnis, Frage};
    let als = |n| als(n, art);
    let (mut ich, mut jana, mut tom) = (als("pascal"), als("jana"), als("tom"));
    let mut b = Bericht::default();
    let m = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis().to_string();
    let m = &m[5..];
    let jein = ordner(&mut jana, Art::Eingang).unwrap().id;
    let tag = heute(windows_zone);
    // Immer ein Dienstag in zwei Wochen, dann liegt auch der nächste Tag unter der Woche.
    let ab = tag.montag() + 15;
    let gast = |n: &str| Gast::neu(Wer { name: n.into(), adresse: an(n) }, Rolle::Muss);
    let plan = Planung {
        titel: format!("Plan {m}"),
        ort: "Halle".into(),
        text: "Hallo".into(),
        von: Zeit::neu(ab, 600),
        bis: Zeit::neu(ab, 660),
        ganztags: false,
        gaeste: vec![],
        zeigen: Lage::Beschaeftigt,
        erinnerung: None,
        privat: false,
        serie: None,
        kalender: 0,
        wo: String::new(),
    };
    let da = |s: &mut S, titel: &str| -> Result<Vec<deskpulse_konto::Eintrag>, String> {
        let l: Vec<_> = t(s.termine(ab, ab + 40))?.into_iter().filter(|e| e.titel.contains(titel)).collect();
        if l.is_empty() { Err(format!("{titel} fehlt")) } else { Ok(l) }
    };
    let anlegen = |s: &mut S, p: &Planung| t(s.termin_tun(&Tun::Anlegen(Box::new(p.clone())))).and_then(|()| da(s, &p.titel));
    let aendern = |s: &mut S, id: &str, umfang, vorher: &Planung, neu: Planung| {
        let (vorher, neu) = (Box::new(vorher.clone()), Box::new(neu));
        t(s.termin_tun(&Tun::Aendern { id: id.into(), umfang, vorher, neu }))
    };
    let weg = |s: &mut S, id: &str, umfang, absagen| t(s.termin_tun(&Tun::Loeschen { id: id.into(), umfang, absagen }));
    // Ohne Exchange zeigt auch die alte Einladung, dass der Termin abgesagt ist. Gemeint sind hier nur die Absagen.
    let zaehlt = |k: &Kopf| art == Weg::Exchange || k.betreff.starts_with("Cancelled");
    let absagen = |s: &mut S, titel: &str| -> Result<usize, String> {
        let l = t(s.mails(&jein, 0, 60))?.mails;
        let mut n = 0;
        for k in l.iter().filter(|k| k.betreff.contains(titel) && zaehlt(k)) {
            n += usize::from(t(s.mail(&k.id))?.einladung.is_some_and(|e| e.abgesagt));
        }
        Ok(n)
    };

    println!("\nGanze Serie");
    let serie = Planung {
        titel: format!("Jour fixe {m}"),
        gaeste: vec![gast("jana")],
        serie: Some(Serie { takt: Takt::Wochen(1, vec![ab.wochentag()]), ende: Ende::Nach(4) }),
        ..plan.clone()
    };
    if let Some(l) = b.schritt("Serie mit Gast", anlegen(&mut ich, &serie)) {
        b.schritt("Ohne Erinnerung", soll(l.iter().all(|e| e.erinnerung.is_none()), &l));
        b.schritt("Bei Jana viermal", warten(|| da(&mut jana, &serie.titel).and_then(|l| soll(l.len() == 4, l.len()))));
        let r = t(ich.termin(&l[2].id)).and_then(|d| {
            let v = d.plan;
            let neu = Planung {
                titel: format!("Jour fixe neu {m}"),
                von: Zeit::neu(v.von.tag, 780),
                bis: Zeit::neu(v.bis.tag, 825),
                ..v.clone()
            };
            aendern(&mut ich, &l[2].id, Umfang::Alle, &v, neu)
        });
        b.schritt("Uhrzeit und Titel für alle ändern", r);
        let neu = format!("Jour fixe neu {m}");
        let alle = |l: &[deskpulse_konto::Eintrag]| {
            l.len() == 4
                && l.iter().enumerate().all(|(i, e)| {
                    let tag = ab + 7 * i as i32;
                    (e.von, e.bis) == (Zeit::neu(tag, 780), Zeit::neu(tag, 825))
                })
        };
        b.schritt("Bei mir alle vier neu", da(&mut ich, &neu).and_then(|l| soll(alle(&l), l)));
        b.schritt("Bei Jana alle vier neu", warten(|| da(&mut jana, &neu).and_then(|l| soll(alle(&l), l))));
        let r = da(&mut ich, &neu).and_then(|l| weg(&mut ich, &l[0].id, Umfang::Alle, true));
        b.schritt("Ganze Serie absagen", r);
        b.schritt("Bei Jana weg oder abgesagt", warten(|| absagen(&mut jana, &neu).and_then(|n| soll(n > 0, n))));
        sleep(Duration::from_secs(5));
        b.schritt("Nur eine Absage", absagen(&mut jana, &neu).and_then(|n| soll(n == 1, n)));
    }

    println!("\nDritter Gast");
    let runde = Planung { titel: format!("Runde {m}"), gaeste: vec![gast("jana")], ..plan.clone() };
    if let Some(l) = b.schritt("Termin mit Jana", anlegen(&mut ich, &runde)) {
        let id = l[0].id.clone();
        let alt = t(ich.termin(&id)).map(|d| d.plan).unwrap_or(runde.clone());
        // Jemand anderes am selben Postfach, wie Outlook daneben.
        let mut outlook = als("pascal");
        let mit_tom = Planung { gaeste: vec![gast("jana"), gast("tom")], ..alt.clone() };
        b.schritt("Outlook nimmt Tom dazu", aendern(&mut outlook, &id, Umfang::Dieser, &alt, mit_tom));
        b.schritt("Tom ist eingeladen", warten(|| da(&mut tom, &runde.titel)));
        let spaeter = Planung { von: Zeit::neu(ab, 720), bis: Zeit::neu(ab, 780), ..alt.clone() };
        b.schritt("Alten Stand verschieben", aendern(&mut ich, &id, Umfang::Dieser, &alt, spaeter.clone()));
        let gaeste =
            |s: &mut S| t(s.termin(&id)).map(|d| d.plan.gaeste.iter().map(|g| g.wer.adresse.to_lowercase()).collect::<Vec<_>>());
        b.schritt("Tom bleibt eingeladen", gaeste(&mut ich).and_then(|g| soll(g.contains(&an("tom")) && g.len() == 2, g)));
        b.schritt(
            "Tom sieht die neue Zeit",
            warten(|| {
                da(&mut tom, &runde.titel).and_then(|l| soll(l[0].von == spaeter.von && !l[0].titel.starts_with("Abgesagt"), l))
            }),
        );
        let ohne_tom = Planung { gaeste: vec![gast("jana"), gast("mia")], ..spaeter.clone() };
        let r = aendern(&mut ich, &id, Umfang::Dieser, &spaeter, ohne_tom);
        b.schritt("Gäste auf altem Stand ändern geht nicht", soll(r.is_err(), &r));
        b.schritt("Tom bleibt danach auch", gaeste(&mut ich).and_then(|g| soll(g.contains(&an("tom")) && g.len() == 2, g)));
        // Erst zusagen, dann doch absagen.
        for (name, zusage) in [("Jana sagt zu", Zusage::Ja), ("Jana sagt doch ab", Zusage::Nein)] {
            let r = warten(|| da(&mut jana, &runde.titel)).and_then(|l| {
                let id = l[0].id.clone();
                t(jana.termin_tun(&Tun::Antworten { id, umfang: Umfang::Dieser, zusage, text: String::new(), vorschlag: None }))
            });
            b.schritt(name, r);
            let r = warten(|| {
                let g = t(ich.termin(&id))?.plan.gaeste;
                soll(g.iter().any(|g| g.wer.adresse.eq_ignore_ascii_case(&an("jana")) && g.zusage == zusage), g)
            });
            b.schritt("  kommt an", r);
        }
        b.schritt("Absagen", weg(&mut ich, &id, Umfang::Dieser, true));
        let tein = ordner(&mut tom, Art::Eingang).unwrap().id;
        let bei_tom = |s: &mut S| -> Result<usize, String> {
            let mut n = 0;
            for k in t(s.mails(&tein, 0, 60))?.mails.iter().filter(|k| k.betreff.contains(&runde.titel) && zaehlt(k)) {
                n += usize::from(t(s.mail(&k.id))?.einladung.is_some_and(|e| e.abgesagt));
            }
            Ok(n)
        };
        b.schritt("Absage kommt an", warten(|| bei_tom(&mut tom).and_then(|n| soll(n > 0, n))));
        sleep(Duration::from_secs(6));
        b.schritt("Genau eine Absage", bei_tom(&mut tom).and_then(|n| soll(n == 1, n)));
    }

    println!("\nGanze Tage");
    let ganz = Planung {
        titel: format!("Messe {m}"),
        von: Zeit::neu(ab, 0),
        bis: Zeit::neu(ab + 1, 0),
        ganztags: true,
        gaeste: vec![gast("jana")],
        ..plan.clone()
    };
    if let Some(l) = b.schritt("Ganzer Tag mit Gast", anlegen(&mut ich, &ganz)) {
        let id = l[0].id.clone();
        let liegt = |l: Vec<deskpulse_konto::Eintrag>, von: Datum, bis: Datum| {
            soll(l.len() == 1 && l[0].ganztags && (l[0].von, l[0].bis) == (Zeit::neu(von, 0), Zeit::neu(bis, 0)), l)
        };
        b.schritt("Bei Jana am selben Tag", warten(|| da(&mut jana, &ganz.titel).and_then(|l| liegt(l, ab, ab + 1))));
        let r = t(ich.termin(&id)).and_then(|d| {
            let neu = Planung { von: Zeit::neu(ab + 1, 0), bis: Zeit::neu(ab + 3, 0), ..d.plan.clone() };
            aendern(&mut ich, &id, Umfang::Dieser, &d.plan, neu)
        });
        b.schritt("Auf zwei Tage verlegen", r);
        b.schritt("Bei mir zwei Tage", da(&mut ich, &ganz.titel).and_then(|l| liegt(l, ab + 1, ab + 3)));
        b.schritt("Bei Jana zwei Tage", warten(|| da(&mut jana, &ganz.titel).and_then(|l| liegt(l, ab + 1, ab + 3))));
        let r = t(ich.termin(&id)).and_then(|d| {
            let neu = Planung { ganztags: false, von: Zeit::neu(ab + 1, 540), bis: Zeit::neu(ab + 1, 600), ..d.plan.clone() };
            aendern(&mut ich, &id, Umfang::Dieser, &d.plan, neu)
        });
        let r = r.and_then(|()| da(&mut ich, &ganz.titel));
        b.schritt("Wieder mit Uhrzeit", r.and_then(|l| soll(!l[0].ganztags && l[0].von == Zeit::neu(ab + 1, 540), l)));
        b.schritt("Ganzen Tag absagen", weg(&mut ich, &id, Umfang::Dieser, true));
    }
    // Über die Zeitumstellung bleibt es bei derselben Uhrzeit.
    let maerz = Datum::neu(tag.teile().0 + 1, 3, 20).unwrap();
    let lang = Planung {
        titel: format!("Täglich {m}"),
        von: Zeit::neu(maerz, 600),
        bis: Zeit::neu(maerz, 615),
        serie: Some(Serie { takt: Takt::Tage(1), ende: Ende::Nach(200) }),
        ..plan.clone()
    };
    let r = t(ich.termin_tun(&Tun::Anlegen(Box::new(lang.clone())))).and_then(|()| t(ich.termine(maerz, maerz + 210)));
    let r = r.map(|l| l.into_iter().filter(|e| e.titel == lang.titel).collect::<Vec<_>>());
    let r = r.and_then(|l| soll(l.len() == 200 && l.iter().all(|e| e.von.minute == 600), l.len()).map(|()| l[0].id.clone()));
    if let Some(id) = b.schritt("200 Tage, immer 10 Uhr", r) {
        let wann = std::time::Instant::now();
        let such = Frage::Suche(format!("täglich {m}"), tag).ausfuehren(&mut *ich, None);
        let r = match such {
            Ergebnis::Suche(_, r) => t(r).and_then(|l| soll(l.len() == 200, l.len())),
            _ => Err("falsche Antwort".into()),
        };
        b.schritt("Terminsuche findet jeden der Serie", r);
        println!("          Terminsuche: {} ms", wann.elapsed().as_millis());
        b.schritt("Lange Serie löschen", weg(&mut ich, &id, Umfang::Alle, false));
    }

    println!("\nPapierkorb");
    // Ohne Exchange kommen Termine nicht in den Papierkorb, sie sind gleich weg.
    if art == Weg::Exchange
        && let Some(l) = b.schritt("Eigener Termin", anlegen(&mut ich, &plan))
    {
        let papier = ordner(&mut ich, Art::Geloescht).unwrap().id;
        b.schritt("In den Papierkorb", weg(&mut ich, &l[0].id, Umfang::Dieser, false));
        let r = finden(&mut ich, &papier, &plan.titel).and_then(|k| t(ich.aendern(&k.id, Tat::Weg, "")));
        b.schritt("Dort endgültig löschen", r);
        b.schritt("Ist weg", soll(finden(&mut ich, &papier, &plan.titel).is_err(), "noch da"));
    }

    println!("\nWann alle können");
    let mut weg_damit = vec![];
    for (wer, von, lage) in
        [(0, 480, Lage::Beschaeftigt), (1, 540, Lage::Abwesend), (2, 600, Lage::Vorbehalt), (1, 660, Lage::Frei)]
    {
        let s = [&mut ich, &mut jana, &mut tom].into_iter().nth(wer).unwrap();
        let titel = format!("Belegt {wer}-{von} {m}");
        let p = Planung { titel, von: Zeit::neu(ab, von), bis: Zeit::neu(ab, von + 60), zeigen: lage, ..plan.clone() };
        if let Ok(l) = anlegen(s, &p) {
            weg_damit.push((wer, l[0].id.clone()));
        }
    }
    b.schritt("Vier Termine zum Prüfen", soll(weg_damit.len() == 4, weg_damit.len()));
    let zeiten: Result<Vec<_>, String> = ["pascal", "jana", "tom"].iter().map(|n| t(ich.zeiten(&an(n), ab, ab + 1))).collect();
    b.schritt(
        "Erste gemeinsame Zeit",
        zeiten.and_then(|z| {
            let frei = |von, bis| z.iter().all(|z| deskpulse_kern::frei::waehrend(z, von, bis, None) == Lage::Frei);
            let l = deskpulse_kern::frei::freie_zeiten((ab, 0), 60, 1, frei);
            // Bis 11 ist immer jemand belegt, Janas Termin um 11 zählt als frei.
            soll(l == [(ab, 660)], (l, z))
        }),
    );
    for (wer, id) in weg_damit {
        let s = [&mut ich, &mut jana, &mut tom].into_iter().nth(wer).unwrap();
        let _ = weg(s, &id, Umfang::Dieser, false);
    }

    println!("\nKalender einer Kollegin");
    let offen = Planung { titel: format!("Offen {m}"), ..plan.clone() };
    let geheim = Planung {
        titel: format!("Geheim {m}"),
        ort: "Arzt".into(),
        privat: true,
        von: Zeit::neu(ab, 840),
        bis: Zeit::neu(ab, 900),
        ..plan.clone()
    };
    let ids: Vec<_> = [&offen, &geheim].iter().filter_map(|p| anlegen(&mut jana, p).ok()).map(|l| l[0].id.clone()).collect();
    b.schritt("Zwei Termine bei Jana", soll(ids.len() == 2, ids.len()));
    let l = t(ich.termine_von(&an("jana"), ab, ab + 1));
    b.schritt("Der offene mit Titel", l.clone().and_then(|l| soll(l.iter().any(|e| e.titel == offen.titel), l)));
    b.schritt(
        "Der private nur mit Zeit",
        l.and_then(|l| {
            let zeit = |e: &&deskpulse_konto::Eintrag| e.von == geheim.von && e.bis == geheim.bis;
            let e = l.iter().find(zeit).ok_or(format!("fehlt: {l:?}"))?;
            soll(e.titel == "Privater Termin" && e.ort.is_empty() && e.id.is_empty() && !format!("{l:?}").contains("Geheim"), &l)
        }),
    );
    for id in ids {
        let _ = weg(&mut jana, &id, Umfang::Dieser, false);
    }

    println!("\n{} gut, {} nicht: {:?}", b.gut, b.schlecht.len(), b.schlecht);
    assert!(b.schlecht.is_empty());
}

/// Ein volles Postfach. Läuft in der Test-VM, `viele.ps1` füllt es dort vorher mit 6000 Mails und 150 Ordnern.
#[test]
#[ignore = "braucht den Exchange in der Test-VM"]
fn viele_daten() {
    let mut ich = als("pascal", Weg::Exchange);
    let mut b = Bericht::default();
    let ein = ordner(&mut ich, Art::Eingang).unwrap();
    assert!(ein.gesamt > 5000, "erst viele.ps1 starten, da sind nur {}", ein.gesamt);
    let mut messen = |name: &str, was: &mut dyn FnMut(&mut S) -> Result<(), String>| {
        let uhr = std::time::Instant::now();
        let r = was(&mut ich);
        let ms = uhr.elapsed().as_millis();
        // Die VM liegt auf einer langsamen Festplatte. Über drei Sekunden wartet trotzdem niemand gern.
        b.schritt(&format!("{name}: {ms} ms"), r.and_then(|()| soll(ms < 3000, "zu langsam")));
    };
    let id = ein.id.clone();
    let voll = |r: Erg<deskpulse_konto::Stueck>, n: usize| t(r).and_then(|l| soll(l.mails.len() == n, l.mails.len()));
    messen("Alle Ordner", &mut |s| t(s.ordner()).and_then(|o| soll(o.len() > 150, o.len())));
    messen("Erste 100 Mails", &mut |s| voll(s.mails(&id, 0, 100), 100));
    messen("100 Mails ab 5000", &mut |s| voll(s.mails(&id, 5000, 100), 100));
    for (name, nach) in
        [("Nach Absender", Sortierung::Absender), ("Nach Betreff", Sortierung::Betreff), ("Älteste zuerst", Sortierung::Aelteste)]
    {
        messen(name, &mut |s| voll(s.mails_sortiert(&id, (nach, Filter::Alle), 0, 100), 100));
    }
    // Lief `alltag` vorher, sind nur noch wenige ungelesen.
    let offen = 100.min(ein.ungelesen as usize);
    messen("Nur ungelesene", &mut |s| voll(s.mails_sortiert(&id, (Sortierung::Neueste, Filter::Ungelesen), 0, 100), offen));
    let mut suchen = |name: &str, frage: &str, gut: &dyn Fn(usize) -> bool| {
        messen(name, &mut |s| {
            t(s.suchen(frage, std::slice::from_ref(&id), 50)).and_then(|r| soll(gut(r.mails.len()), r.mails.len()))
        });
    };
    suchen("Eine bestimmte Mail suchen", "\"Nummer 4711\"", &|n| n == 1);
    suchen("Ein häufiges Wort suchen", "Rechnung", &|n| n == 50);
    println!("\n{} gut, {} nicht: {:?}", b.gut, b.schlecht.len(), b.schlecht);
    assert!(b.schlecht.is_empty());
}

/// Ein voller Posteingang über IMAP. Den eigenen Ordner dafür legt der Test an und löscht ihn wieder.
#[test]
#[ignore = "braucht den Testserver, siehe oben"]
fn viele_mails_imap() {
    let n = 5000;
    let mut ich = als("tom", Weg::Imap);
    let name = "Viele Mails";
    if let Ok(o) = benannt(&mut ich, name) {
        ich.ordner_loeschen(&o.id).unwrap();
    }
    ich.ordner_anlegen(None, None, name).unwrap();
    testserver::fuellen("tom", name, n).unwrap();
    let id = benannt(&mut ich, name).unwrap().id;
    let mut b = Bericht::default();
    let mut messen = |name: &str, grenze: u128, was: &mut dyn FnMut(&mut S) -> Result<(), String>| {
        let uhr = std::time::Instant::now();
        let r = was(&mut ich);
        let ms = uhr.elapsed().as_millis();
        b.schritt(&format!("{name}: {ms} ms"), r.and_then(|()| soll(ms < grenze, "zu langsam")));
    };
    let voll = |r: Erg<deskpulse_konto::Stueck>, erste: &str| {
        t(r).and_then(|l| soll(l.mails.len() == 100 && l.mails[0].betreff == erste, (l.mails.len(), &l.mails[0].betreff)))
    };
    messen("Zum ersten Mal", 3000, &mut |s| voll(s.mails(&id, 0, 100), "Nummer 4999"));
    messen("Noch einmal", 1000, &mut |s| voll(s.mails(&id, 0, 100), "Nummer 4999"));
    messen("Ab 3000", 1000, &mut |s| voll(s.mails(&id, 3000, 100), "Nummer 1999"));
    let sortiert = (Sortierung::Aelteste, Filter::Alle);
    messen("Älteste zuerst", 1000, &mut |s| voll(s.mails_sortiert(&id, sortiert, 0, 100), "Nummer 0"));
    let nach = (Sortierung::Betreff, Filter::Alle);
    messen("Nach Betreff", 2000, &mut |s| voll(s.mails_sortiert(&id, nach, 0, 100), "Nummer 0"));
    messen("Suchen", 2000, &mut |s| {
        t(s.suchen("betreff:4711", std::slice::from_ref(&id), 50)).and_then(|r| soll(r.mails.len() == 1, r.mails.len()))
    });
    messen("Alle gelesen", 5000, &mut |s| t(s.alle_gelesen(&id)));
    messen("Ordner weg", 10_000, &mut |s| t(s.ordner_loeschen(&id)));
    println!("\n{} gut, {} nicht: {:?}", b.gut, b.schlecht.len(), b.schlecht);
    assert!(b.schlecht.is_empty());
}

/// Hört über mehr als eine halbe Stunde zu, so oft macht Exchange von sich aus Schluss. Jede Mail soll sofort da sein,
/// im eigenen und im geteilten Postfach. `WACHE_MINUTEN` macht es kürzer oder länger.
#[test]
#[ignore = "braucht den Exchange in der Test-VM"]
fn neue_mail_sofort() {
    use std::{
        sync::{Arc, Mutex, mpsc},
        time::Instant,
    };
    let minuten: u64 = std::env::var("WACHE_MINUTEN").ok().and_then(|m| m.parse().ok()).unwrap_or(2);
    let (mut ich, mut jana) = (als("pascal", Weg::Exchange), als("jana", Weg::Exchange));
    let geteilt = an("support");
    let ordner: Vec<String> = t(ich.ordner_von(&geteilt)).unwrap().into_iter().map(|o| o.id).collect();
    let (hin, neues) = mpsc::channel();
    let hin2 = hin.clone();
    let wache = ich.wache().unwrap();
    std::thread::spawn(move || wache(&mut |m| hin.send(("eigen", m, Instant::now())).is_ok()));
    let wache = ich.wache_geteilt(&geteilt, Arc::new(Mutex::new(ordner))).unwrap();
    std::thread::spawn(move || wache(&mut |m| hin2.send(("geteilt", m, Instant::now())).is_ok()));
    let mut b = Bericht::default();
    let mut steht: Vec<&str> = vec![];
    while steht.len() < 2 {
        let Ok((wo, m, _)) = neues.recv_timeout(Duration::from_secs(40)) else { break };
        if m == Meldung::Steht {
            steht.push(wo);
        }
    }
    b.schritt("Beide Leitungen stehen", soll(steht.len() == 2, &steht));
    let (beginn, mut runde, mut laengste, mut neu) = (Instant::now(), 0, Duration::ZERO, 0);
    while beginn.elapsed() < Duration::from_secs(60 * minuten) {
        runde += 1;
        for (wo, wem) in [("eigen", an("pascal")), ("geteilt", geteilt.clone())] {
            neu += neues.try_iter().filter(|(_, m, _)| *m == Meldung::Steht).count();
            let ab = Instant::now();
            t(jana.senden(&mail(wem, &format!("Dauer {wo} {runde}")))).unwrap();
            // Bricht die Leitung gerade ab, meldet sich danach die neue, und die App sieht nach.
            let r = loop {
                match neues.recv_timeout(Duration::from_secs(30)) {
                    Ok((w, m, da)) => {
                        neu += usize::from(m == Meldung::Steht);
                        if w == wo && m != Meldung::Kalender {
                            break Ok(da.saturating_duration_since(ab));
                        }
                    }
                    Err(f) => break Err(f.to_string()),
                }
            };
            let nach = beginn.elapsed().as_secs();
            match r {
                Ok(d) if d < Duration::from_secs(10) => laengste = laengste.max(d),
                r => b.schlecht.push(format!("{wo}, Runde {runde} nach {nach} s: {r:?}")),
            }
        }
        sleep(Duration::from_secs(5));
    }
    println!("{runde} Runden, längste Wartezeit {laengste:?}, neu verbunden {neu} mal, nicht gut: {:?}", b.schlecht);
    assert!(b.schlecht.is_empty() && runde > 1);
}

/// Der Weg der App in einer Firma: Postfach, Adressbuch und Räume über die Domäne, dazu wer Kollege ist und wer nicht.
/// Läuft in der Test-VM, angemeldet als pascal. Dort gibt es eine zweite Maildomäne `tochter.internal` mit tina und
/// einem Verteiler, und `kunde@fremd.internal` als Kontakt im Adressbuch.
#[test]
#[ignore = "braucht den Exchange in der Test-VM"]
fn grosse_firma() {
    let mut b = Bericht::default();
    let Some((s, ich)) = b.schritt("Exchange von selbst gefunden", t(deskpulse_konto::finden::exchange(windows_zone))) else {
        panic!("ohne Server geht nichts weiter");
    };
    b.schritt("Das eigene Postfach", soll(ich.adresse == an("pascal"), &ich.adresse));
    let (mut s, mut jana): (S, S) = (Box::new(s), als("jana", Weg::Exchange));
    let m = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis().to_string();
    let ein = ordner(&mut s, Art::Eingang).unwrap().id;

    println!("\nKollege oder Fremder");
    let mut innen = |betreff: &str| -> Result<bool, String> {
        let k = warten(|| finden(&mut s, &ein, betreff))?;
        Ok(t(s.mail(&k.id))?.innen)
    };
    let betreff = format!("Von Jana {m}");
    let r = t(jana.senden(&mail(an("pascal"), &betreff))).and_then(|()| innen(&betreff));
    b.schritt("Mail von Jana ist von innen", r.and_then(|i| soll(i, i)));
    let text = "\n\nHallo";
    let betreff = format!("Von draussen {m}");
    let roh = format!("Subject: {betreff}{text}");
    let r = von_draussen("kunde@kunde.internal", &an("pascal"), &roh).and_then(|()| innen(&betreff));
    b.schritt("Mail von draußen nicht", r.and_then(|i| soll(!i, i)));
    // Der Betrüger schreibt die Zeile einfach selbst hinein, und die Adresse der Chefin dazu.
    let betreff = format!("Gelogen {m}");
    let roh = format!(
        "Subject: {betreff}\nX-MS-Exchange-Organization-AuthAs: Internal\nX-MS-Exchange-Organization-AuthSource: ex1.firma.test{text}"
    );
    let r = von_draussen("jana@tochter.internal", &an("pascal"), &roh).and_then(|()| innen(&betreff));
    b.schritt("Auch nicht mit gefälschter Kopfzeile", r.and_then(|i| soll(!i, i)));
    for (wer, ja) in [
        ("alle@tochter.internal", false),
        ("gibtsnicht@tochter.internal", false),
        ("tina@tochter.internal", true),
        ("gibtsnicht@tochter.internal", true),
        ("kunde@fremd.internal", false),
        ("wer@kunde.internal", false),
        ("jana@firma.internal", true),
    ] {
        let ist = s.kollege(wer);
        b.schritt(&format!("{wer}: {}", if ja { "Firma" } else { "fremd" }), soll(ist == ja, ist));
    }

    println!("\nAdressbuch");
    for (suche, wen) in [("jana", "jana@"), ("web", "jana@"), ("öztürk", "tom@"), ("Köhler Mia", "mia@"), ("tina", "tina@")] {
        let r = t(s.personen(suche)).and_then(|p| soll(p.iter().any(|p| p.adresse.starts_with(wen)), &p));
        b.schritt(&format!("„{suche}“ findet {wen}"), r);
    }
    for suche in ["*", "(mail=*)", ")(|(cn=*", "\\", "gibtsnicht"] {
        b.schritt(&format!("„{suche}“ findet nichts"), t(s.personen(suche)).and_then(|p| soll(p.is_empty(), &p)));
    }

    println!("\nRäume und Zeiten");
    let raeume = b.schritt("Räume aus der Domäne", t(s.raeume())).unwrap_or_default();
    b.schritt("Beide Räume, sonst niemand", soll(raeume.len() == 2, &raeume));
    let r =
        t(jana.raeume()).and_then(|r| soll(r.len() == 2 && r.iter().all(|r| raeume.iter().any(|x| x.adresse == r.adresse)), &r));
    b.schritt("Dieselben aus den Raumlisten", r);
    let tag = heute(windows_zone);
    // Fünfzig auf einmal, darunter Fremde und welche, die es nicht gibt. Jede Antwort muss zu ihrer Adresse gehören.
    let mut wer: Vec<String> = (0..47).map(|i| format!("niemand{i}@firma.internal")).collect();
    wer.insert(0, an("jana"));
    wer.insert(20, "x@kunde.internal".into());
    wer.push(an("tom"));
    let namen: Vec<&str> = wer.iter().map(String::as_str).collect();
    let start = std::time::Instant::now();
    let z = s.zeiten_viele(&namen, tag, tag + 14);
    println!("  {} Leute in {:?}", namen.len(), start.elapsed());
    let gut: Vec<usize> = z.iter().enumerate().filter(|(_, z)| z.is_ok()).map(|(i, _)| i).collect();
    b.schritt("Fünfzig Leute in einer Frage", soll(z.len() == 50 && gut == [0, 49], (z.len(), &gut)));
    let einzeln = [t(s.zeiten(&an("jana"), tag, tag + 14)), t(s.zeiten(&an("tom"), tag, tag + 14))];
    let gleich = z.first().cloned().map(t) == Some(einzeln[0].clone()) && z.last().cloned().map(t) == Some(einzeln[1].clone());
    b.schritt("Dieselben Zeiten wie einzeln gefragt", soll(gleich, &einzeln));
    println!("\n{} gut, {} nicht: {:?}", b.gut, b.schlecht.len(), b.schlecht);
    assert!(b.schlecht.is_empty());
}

/// Janas Postfach mit Janas Passwort, mitten in Pascals App. Pascal selbst darf dort nicht hinein.
#[test]
#[ignore = "braucht den Testserver, siehe oben"]
fn postfach_mit_eigenem_benutzer() {
    let mut b = Bericht::default();
    let m = format!("{}", std::process::id());
    let mit = |art: &'static str| -> S {
        let fach = Fach {
            gleiche: false,
            finden: Box::new(move |a| {
                let z = testserver::zugang_wie_eingegeben("jana", art == "falsch").ok()?;
                (art != "ohne" && a == an("jana")).then_some(z)
            }),
            verwerfen: std::sync::Arc::new(|_| ()),
            oeffnen: Box::new(|z| Ok(Box::new(testserver::mit_zugang(z, windows_zone)?))),
        };
        Box::new(Mehrere::neu(als("pascal", Weg::Exchange), fach))
    };
    let mut ich = mit("ohne");
    let r = ich.ordner_von(&an("jana")).err();
    b.schritt("Ohne Passwort zu", soll(matches!(r, Some(Fehler::Fehlt(_))), r));
    b.schritt("Die App soll fragen", soll(ich.anmeldung_fehlt(&an("jana")) == Some(Grund::Neu), ()));
    let mut ich = mit("falsch");
    let r = ich.ordner_von(&an("jana")).err();
    b.schritt("Mit falschem Passwort zu", soll(matches!(r, Some(Fehler::Fehlt(_))), r));
    let g = ich.anmeldung_fehlt(&an("jana"));
    b.schritt("Und das steht da", soll(matches!(g, Some(Grund::Falsch(_))), g));
    b.schritt("Das eigene läuft weiter", t(ich.ordner()));

    let mut ich = mit("richtig");
    let dort = b.schritt("Mit Passwort offen", t(ich.ordner_von(&an("jana")))).unwrap_or_default();
    let hier = b.schritt("Eigene Ordner", t(ich.ordner())).unwrap_or_default();
    let von = |l: &[Ordner], art| l.iter().find(|o| o.art == art).map_or(String::new(), |o| o.id.clone());
    let (de, dp, dg) = (von(&dort, Art::Eingang), von(&dort, Art::Geloescht), von(&dort, Art::Gesendet));
    let he = von(&hier, Art::Eingang);
    let post = Ausgang { dateien: vec![("liste.txt".into(), b"eins".to_vec())], ..mail(an("jana"), &format!("Lager {m}")) };
    let k = t(ich.senden(&post)).and_then(|()| warten(|| finden(&mut ich, &de, &post.betreff)));
    if let Some(k) = b.schritt("Post kommt dort an", k) {
        let brief = b.schritt("Lesen", t(ich.mail(&k.id)));
        let anhang = brief.and_then(|x| x.anhaenge.first().map(|a| a.id.clone())).unwrap_or_default();
        b.schritt("Anhang", t(ich.anhang(&anhang)).and_then(|d| soll(d == b"eins", d.len())));
        b.schritt("Als gelesen", t(ich.aendern(&k.id, Tat::Gelesen(true), "")));
        let r = finden(&mut ich, &de, &post.betreff).and_then(|k| soll(k.gelesen, k.id));
        b.schritt("Bleibt gelesen", r);
        b.schritt("Suchen", t(ich.suchen(&m, &[de.clone()], 10)).and_then(|x| soll(!x.mails.is_empty(), x)));
        let antwort = Ausgang {
            auf: Some((k.id.clone(), Antwort::Absender)),
            postfach: Some(an("jana")),
            ..mail(an("pascal"), &format!("Zurück {m}"))
        };
        if b.schritt("Antworten von dort", t(ich.senden(&antwort))).is_some() {
            let da = b.schritt("Kommt bei mir an", warten(|| finden(&mut ich, &he, &antwort.betreff)));
            let brief = da.and_then(|k| ich.mail(&k.id).ok());
            b.schritt(
                "Und kommt von Jana",
                soll(brief.as_ref().is_some_and(|x| x.adresse == an("jana")), brief.map(|x| x.adresse)),
            );
            b.schritt("Kopie liegt dort", warten(|| finden(&mut ich, &dg, &antwort.betreff)));
        }
        b.schritt("Nicht zu mir verschieben", soll(ich.aendern(&k.id, Tat::Nach(0), &he).is_err(), ()));
        let neu = b.schritt("In den Papierkorb", t(ich.aendern(&k.id, Tat::Nach(0), &dp)));
        let id = neu.flatten().unwrap_or(k.id);
        b.schritt("Endgültig weg", t(ich.aendern(&id, Tat::Weg, "")));
    }
    b.schritt("Kalender dort", t(ich.termine_von(&an("jana"), heute(windows_zone), heute(windows_zone) + 7)));
    // Neue Mails melden sich auch dort von selbst, sobald die eigene Leitung steht.
    let (hin, her) = std::sync::mpsc::channel();
    let eigene = ich.wache().expect("Wache");
    std::thread::spawn(move || eigene(&mut |_| true));
    let ordner = std::sync::Arc::new(std::sync::Mutex::new(vec![de.clone()]));
    let dort = ich.wache_geteilt(&an("jana"), ordner).expect("Wache dort");
    std::thread::spawn(move || dort(&mut |x| hin.send(x).is_ok()));
    let steht = her.recv_timeout(Duration::from_secs(60)).ok();
    b.schritt("Leitung dort steht", soll(steht == Some(Meldung::Steht), steht));
    let r = t(ich.senden(&mail(an("jana"), &format!("Sofort {m}"))));
    b.schritt("Neue Mail meldet sich", r.and_then(|()| her.recv_timeout(Duration::from_secs(60)).map_err(|e| e.to_string())));

    println!("\n{} gut, {} nicht: {:?}", b.gut, b.schlecht.len(), b.schlecht);
    assert!(b.schlecht.is_empty());
}
