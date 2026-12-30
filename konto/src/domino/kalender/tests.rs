use super::*;
use crate::{netz::probe::Band, zeit::berlin};

const OSTEN: &str = "Z=5$DO=1$DL=3 2 1 11 1 1$ZX=40$ZN=Eastern";
const EUROPA: &str = "Z=-1$DO=1$DL=3 -1 1 10 -1 1$ZX=57$ZN=W. Europe";
const U: &str = "0123456789ABCDEF0123456789ABCDEF";

fn tag(m: u32, t: u32) -> Datum {
    Datum::neu(2026, m, t).unwrap()
}

fn z(m: u32, t: u32, stunde: u16) -> Zeit {
    Zeit::neu(tag(m, t), stunde * 60)
}

fn d(antworten: &[(u32, &str)]) -> (Domino, crate::netz::probe::Gefragt) {
    let (b, g) = Band::neu(antworten);
    let mut d = Domino::neu(b, Arc::new(Gemeinsam::neu(None)), berlin);
    d.ich = Ich { name: "Pascal Beispiel".into(), adresse: "pascal@firma.example".into() };
    (d, g)
}

fn termin(mehr: Value) -> Value {
    let mut v =
        json!({"uid": U, "title": "Runde", "start": "2026-03-02T09:00:00", "duration": "PT1H", "timeZone": "Europe/Berlin"});
    mehr.as_object().unwrap().iter().for_each(|(n, w)| v[n] = w.clone());
    v
}

fn leute(ich: &str) -> Value {
    json!({"a": {"email": "CN=Jana Weber/O=Firma", "roles": {"chair": true}, "participationStatus": "accepted"},
        "b": {"email": "pascal@firma.example", "roles": {"attendee": true}, "participationStatus": ich}})
}

fn dokument(unid: &str, zu: &str, art: &str, wann: &str, zeiten: &[&str]) -> Dok {
    let bis: Vec<_> = zeiten.iter().map(|t| t.replace(":00:00Z", ":30:00Z")).collect();
    let v = json!({"@meta": {"unid": unid, "created": wann}, "ApptUNID": zu, "noticetype": art, "StartDateTime": zeiten,
        "EndDateTime": bis, "Subject": "Schreiben", "Chair": "CN=Jana Weber/O=Firma"});
    dok(&v, berlin).unwrap()
}

#[test]
fn zonen() {
    let h = |m, t, stunde, zone| domino_abstand(z(m, t, stunde), zone).unwrap();
    // Die Umstellung in Amerika und in Europa liegt an verschiedenen Tagen.
    assert_eq!((h(3, 7, 12, OSTEN), h(3, 8, 1, OSTEN), h(3, 8, 3, OSTEN)), (-300, -300, -240));
    assert_eq!((h(11, 1, 1, OSTEN), h(11, 1, 2, OSTEN)), (-240, -300));
    assert_eq!((h(3, 28, 12, EUROPA), h(3, 29, 3, EUROPA)), (60, 120));
    assert_eq!((h(10, 25, 2, EUROPA), h(10, 25, 3, EUROPA)), (120, 60));
    assert_eq!(h(7, 1, 12, "Z=-3005$DO=0$ZN=India"), 330);
    assert_eq!(h(1, 15, 12, "Z=-10$DO=1$DL=10 1 1 4 1 1$ZN=AUS Eastern"), 660);
    assert_eq!(domino_abstand(z(1, 1, 1), "Unsinn"), None);
    assert_eq!(punkt("2026-03-10T10:00:00", OSTEN, berlin), Some(z(3, 10, 15)), "Amerika hat schon Sommerzeit");
    assert_eq!(punkt("2026-06-10T10:30:00", "Asia/Manila", berlin), Some(Zeit::neu(tag(6, 10), 4 * 60 + 30)));
    assert_eq!(punkt("2026-06-10T10:00:00", "Etc/UTC", berlin), Some(z(6, 10, 12)));
    assert_eq!(punkt("2026-06-10T10:00:00", "Mond/Krater", berlin), None);
}

#[test]
fn serien() {
    let tage = |regel: Value, mehr: Value| {
        let mut v = termin(mehr);
        v["recurrenceRules"] = json!([regel]);
        male(&v, None, tag(3, 1), tag(4, 1), berlin).into_iter().map(|m| m.von).collect::<Vec<_>>()
    };
    assert_eq!(
        tage(json!({"frequency": "daily", "interval": 10}), json!({})),
        [z(3, 2, 9), z(3, 12, 9), z(3, 22, 9), z(4, 1, 9)]
    );
    assert_eq!(tage(json!({"frequency": "daily", "count": 2}), json!({})), [z(3, 2, 9), z(3, 3, 9)]);
    let woche = json!({"frequency": "weekly", "byDay": [{"day": "mo"}], "until": "2026-03-16T09:00:00"});
    assert_eq!(tage(woche, json!({})), [z(3, 2, 9), z(3, 9, 9), z(3, 16, 9)]);
    // Neun Uhr in Berlin bleibt neun Uhr, auch nach der Umstellung am 29. März.
    let v = json!({"frequency": "weekly", "byDay": [{"day": "mo"}]});
    assert_eq!(tage(v.clone(), json!({}))[4..], [z(3, 30, 9)]);
    // Neun Uhr in New York ist drei Wochen lang eine Stunde früher.
    let ny = tage(v.clone(), json!({"timeZone": OSTEN}));
    assert_eq!(ny, [z(3, 2, 15), z(3, 9, 14), z(3, 16, 14), z(3, 23, 14), z(3, 30, 15)]);
    // Einer verschoben, einer gelöscht.
    let mehr = json!({"recurrenceOverrides": {"2026-03-09T09:00:00": {"start": "2026-03-10T11:00:00"}, "2026-03-16T09:00:00": {"excluded": true}}});
    assert_eq!(tage(v, mehr), [z(3, 2, 9), z(3, 10, 11), z(3, 23, 9), z(3, 30, 9)]);
    let monat = termin(json!({"recurrenceRules": [{"frequency": "monthly", "byDay": [{"day": "fr", "nthOfPeriod": -1}]}]}));
    assert_eq!(serie(&monat).unwrap().takt, Takt::MonateAm(1, 5, 4));
    let selten = termin(json!({"recurrenceRules": [{"frequency": "monthly", "bySetPosition": [2]}]}));
    assert_eq!((serie(&selten).unwrap().takt, male(&selten, None, tag(3, 1), tag(4, 1), berlin).len()), (Takt::Anders, 1));
}

#[test]
fn ganze_tage() {
    let v =
        termin(json!({"start": "2026-03-28T00:00:00", "duration": "P2D", "showWithoutTime": true, "timeZone": "Asia/Manila"}));
    assert_eq!(zeiten(&v, berlin), Some((z(3, 28, 0), z(3, 30, 0))));
    let (d, _) = d(&[]);
    let e = d.aus_ereignis(&v, None).unwrap();
    assert!(e.plan.ganztags && e.ich_leite && !e.darf_aendern && !e.darf_loeschen && e.nur_lesen.is_some());
}

#[test]
fn verlegt_und_abgesagt() {
    let (d, _) = d(&[]);
    let serie = termin(
        json!({"participants": leute("accepted"), "recurrenceRules": [{"frequency": "weekly", "byDay": [{"day": "mo"}]}]}),
    );
    let alle: HashMap<_, _> = [(U.to_string(), serie)].into();
    let mut neu = dokument("AA", U, "U", "2026-02-01T10:00:00Z", &["2026-03-10T13:00:00Z"]);
    neu.nur = vec![z(3, 9, 9)];
    let mut weg = dokument("BB", U, "C", "2026-02-01T11:00:00Z", &["2026-03-16T08:00:00Z"]);
    weg.nur = vec![z(3, 16, 9)];
    let zeiten = |doks: &[Dok]| {
        let mut l: Vec<_> =
            d.zusammen(&alle, doks, tag(3, 1), tag(3, 24)).into_iter().map(|e| (e.von, e.offen, e.id.len() == 2)).collect();
        l.sort();
        l
    };
    assert_eq!(
        zeiten(&[neu.clone(), weg.clone()]),
        [(z(3, 2, 9), false, false), (z(3, 10, 14), true, true), (z(3, 23, 9), false, false)]
    );
    // Das neueste Schreiben zählt: Erst verlegt, dann abgesagt.
    let spaeter = Dok { nur: neu.nur.clone(), ..dokument("CC", U, "C", "2026-02-02T10:00:00Z", &["2026-03-10T13:00:00Z"]) };
    assert_eq!(zeiten(&[spaeter, neu]).len(), 3);
    // Ohne Tag gilt die Absage für alles.
    assert!(zeiten(&[dokument("DD", U, "C", "2026-02-01T10:00:00Z", &["2026-03-02T08:00:00Z"])]).is_empty());
}

#[test]
fn einladung_bis_zur_antwort() {
    let (d, _) = d(&[]);
    let i = dokument(U, U, "I", "2026-02-01T10:00:00Z", &["2026-03-05T08:00:00Z"]);
    let l = d.zusammen(&HashMap::new(), std::slice::from_ref(&i), tag(3, 1), tag(4, 1));
    assert_eq!((l.len(), l[0].offen, l[0].von, l[0].erinnerung), (1, true, z(3, 5, 9), None));
    let e = d.aus_dok(&i, None, String::new());
    assert_eq!((e.ich_leite, e.meine, e.organisator.unwrap().name), (false, Zusage::Offen, "Jana Weber".into()));
    let ja: HashMap<_, _> = [(U.to_string(), termin(json!({"participants": leute("accepted")})))].into();
    let l = d.zusammen(&ja, &[i], tag(3, 1), tag(4, 1));
    assert_eq!((l.len(), l[0].offen, l[0].von), (1, false, z(3, 2, 9)));
    let nein: HashMap<_, _> = [(U.to_string(), termin(json!({"participants": leute("declined")})))].into();
    assert!(d.zusammen(&nein, &[], tag(3, 1), tag(4, 1)).is_empty());
}

fn plan() -> Planung {
    Planung {
        titel: "Öl kaufen".into(),
        ort: "Lager".into(),
        text: "Zwei Kannen".into(),
        von: z(7, 1, 10),
        bis: z(7, 1, 11),
        ganztags: false,
        gaeste: vec![],
        zeigen: Lage::Beschaeftigt,
        erinnerung: Some(VORHER),
        privat: false,
        serie: None,
        kalender: 0,
        wo: String::new(),
    }
}

fn gespeichert(start: &str) -> String {
    json!({"uid": U, "title": "Öl kaufen", "start": start, "duration": "PT60M", "timeZone": "Etc/UTC", "description": "Zwei Kannen",
        "privacy": "public", "locations": {"x": {"name": "Lager"}}, "eigenes": 7})
    .to_string()
}

#[test]
fn anlegen_immer_in_utc() {
    let da = gespeichert("2026-07-01T08:00:00");
    let (mut dom, g) = d(&[(200, &da), (200, &da)]);
    assert_eq!(dom.termin_aendern(&Tun::Anlegen(plan().into())), Ok(()));
    let f = g.borrow();
    assert!(f[0].contains("/calendar/default?send=false") && f[0].contains("\"start\":\"2026-07-01T08:00:00\""), "{}", f[0]);
    assert!(f[0].contains("\"timeZone\":\"Etc/UTC\"") && f[0].contains("\\u00d6l") && f[0].is_ascii());
    // Der Server legte ihn still eine Stunde daneben.
    let falsch = gespeichert("2026-07-01T09:00:00");
    let (mut dom, _) = d(&[(200, &da), (200, &falsch)]);
    assert!(matches!(dom.termin_aendern(&Tun::Anlegen(plan().into())), Err(Fehler::Antwort(t)) if t.contains("11:00")));
}

#[test]
fn was_verloren_ginge_bleibt_aus() {
    let (mut dom, g) = d(&[]);
    let gast = Gast::neu(wer("jana@firma.example"), Rolle::Muss);
    for p in [
        Planung { gaeste: vec![gast], ..plan() },
        Planung { ganztags: true, ..plan() },
        Planung { serie: Some(Serie { takt: Takt::Tage(1), ende: Ende::Nie }), ..plan() },
        Planung { bis: z(7, 2, 1), ..plan() },
        Planung { erinnerung: None, ..plan() },
        Planung { zeigen: Lage::Frei, ..plan() },
    ] {
        assert!(matches!(dom.termin_aendern(&Tun::Anlegen(p.into())), Err(Fehler::Fehlt(_))));
    }
    assert!(g.borrow().is_empty());
    let mit_gast = termin(json!({"participants": {"a": {"email": "pascal@firma.example", "roles": {"chair": true}},
        "b": {"email": "tom@firma.example", "roles": {"attendee": true}}}}));
    let (mut dom, g) = d(&[(200, &mit_gast.to_string())]);
    let r = dom.termin_aendern(&Tun::Loeschen { id: U.into(), umfang: Umfang::Dieser, absagen: true });
    assert_eq!((r, g.borrow().len()), (Err(fehlt(nur_lesen())), 1));
}

#[test]
fn aendern_behaelt_fremdes() {
    let (alt, neu) = (gespeichert("2026-07-01T08:00:00"), gespeichert("2026-07-01T12:00:00"));
    let (mut dom, g) = d(&[(200, &alt), (200, &neu), (200, &neu)]);
    let nachher = Planung { von: z(7, 1, 14), bis: z(7, 1, 15), ..plan() };
    let tun = Tun::Aendern { id: U.into(), umfang: Umfang::Dieser, vorher: plan().into(), neu: nachher.into() };
    assert_eq!(dom.termin_aendern(&tun), Ok(()));
    assert!(g.borrow()[1].contains("\"eigenes\":7") && g.borrow()[1].contains("2026-07-01T12:00:00"));
    // Nur der Titel ist neu: Beginn, Dauer und Zone gehen trotzdem mit, und zwar in UTC.
    let mut v = json!({"start": "2026-07-01T10:00:00", "duration": "PT60M", "timeZone": "Europe/Berlin"});
    felder(&mut v, &Planung { titel: "Fett".into(), ..plan() }, Some(&plan()), berlin);
    assert_eq!((text(&v, "start"), text(&v, "duration"), text(&v, "timeZone")), ("2026-07-01T08:00:00", "PT60M", "Etc/UTC"));
    // Inzwischen hat ihn jemand verlegt.
    let (mut dom, g) = d(&[(200, &neu)]);
    assert_eq!((dom.termin_aendern(&tun), g.borrow().len()), (Err(geaendert()), 1));
}

#[test]
fn antworten() {
    let i = |art: &str| {
        json!({"@meta": {"unid": U}, "NoticeType": art, "StartDateTime": "2026-07-01T08:00:00Z", "EndDateTime": "2026-07-01T09:00:00Z",
            "Chair": "jana@firma.example", "Subject": "Fahrt"})
        .to_string()
    };
    let ja =
        |vorschlag| Tun::Antworten {
            id: U.into(), umfang: Umfang::Dieser, zusage: Zusage::Ja, text: "Gern ü".into(), vorschlag
        };
    let (offen, zu) = (i("I"), i("A"));
    let (mut dom, g) = d(&[(404, "{}"), (200, &offen), (404, "{}"), (200, "{}"), (200, &zu), (404, "{}")]);
    assert_eq!(dom.termin_aendern(&ja(None)), Ok(()));
    assert!(g.borrow()[3].contains("/calendarresponse/default/") && g.borrow()[3].contains("\"accepted\""));
    // Bestätigt, aber nicht behalten.
    let (mut dom, _) = d(&[(404, "{}"), (200, &offen), (404, "{}"), (200, "{}"), (200, &offen)]);
    assert!(matches!(dom.termin_aendern(&ja(None)), Err(Fehler::Antwort(_))));
    let (mut dom, g) = d(&[(404, "{}"), (200, &offen), (404, "{}"), (200, "{}")]);
    assert_eq!(dom.termin_aendern(&ja(Some((z(7, 2, 10), z(7, 2, 11))))), Ok(()));
    assert!(g.borrow()[3].contains("\"counter\"") && g.borrow()[3].contains("2026-07-02T08:00:00Z"));
    // Eine Serie bekommt eine einzige Antwort.
    let m = Mal { von: z(7, 1, 10), bis: z(7, 1, 11), titel: None, eigentlich: z(7, 1, 10) };
    let id = mal_id(U, &m, berlin);
    assert_eq!(mal_lesen(&id, berlin), (U, Some((m.von, m.bis))));
    let (mut dom, g) = d(&[(404, "{}"), (200, &offen), (404, "{}")]);
    let einer = Tun::Antworten { id, umfang: Umfang::Dieser, zusage: Zusage::Ja, text: String::new(), vorschlag: None };
    assert!(matches!(dom.termin_aendern(&einer), Err(Fehler::Fehlt(t)) if t.contains("Serie")));
    assert_eq!(g.borrow().len(), 3);
}
