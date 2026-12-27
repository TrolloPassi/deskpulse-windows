//! Gegen einen echten RDP-Server. Läuft nur, wenn `FERN_ZIEL` (host:port) und `FERN_WORT` gesetzt sind:
//!
//!     cargo test -p deskpulse-fern --test server -- --ignored --nocapture

use deskpulse_fern::{DA, Grund, Meldung, Sitzung, Ton, Ziel, maus};
use std::{
    env,
    sync::mpsc::{Receiver, channel},
    time::{Duration, Instant},
};

fn verbinden(wort: &str, breite: u32, hoehe: u32) -> (Sitzung, Receiver<Meldung>) {
    let ziel = env::var("FERN_ZIEL").expect("FERN_ZIEL fehlt");
    let (host, port) = ziel.split_once(':').unwrap();
    let (senden, post) = channel();
    let ziel = Ziel {
        host: host.into(),
        port: port.parse().unwrap(),
        benutzer: "test".into(),
        domaene: String::new(),
        passwort: wort.into(),
        ordner: env::temp_dir().join("deskpulse-fern-probe").to_string_lossy().into_owned(),
        breite,
        hoehe,
        massstab: 100,
        ton: Ton::Hier,
        tastatur: 0x407,
    };
    (Sitzung::neu(ziel, Box::new(move |m| drop(senden.send(m)))).unwrap(), post)
}

/// Wartet auf eine Meldung und beantwortet dabei die Frage nach dem Zertifikat.
fn bis<T>(post: &Receiver<Meldung>, ja: bool, mut f: impl FnMut(&Meldung) -> Option<T>) -> T {
    let ende = Instant::now() + Duration::from_secs(20);
    loop {
        let m = post.recv_timeout(ende.saturating_duration_since(Instant::now())).expect("keine Antwort");
        if let Meldung::Vertrauen { abdruck, antwort } = &m {
            assert!(abdruck.len() >= 59, "{abdruck}");
            antwort.send(ja).unwrap();
        }
        if let Some(t) = f(&m) {
            return t;
        }
        assert!(!matches!(m, Meldung::Zu(..)), "{m:?}");
    }
}

fn zu(m: &Meldung) -> Option<Grund> {
    if let Meldung::Zu(g, _) = m { Some(*g) } else { None }
}

#[test]
#[ignore = "braucht einen RDP-Server"]
fn am_server() {
    assert!(DA, "ohne FreeRDP gebaut");
    let wort = env::var("FERN_WORT").expect("FERN_WORT fehlt");

    // Falsches Passwort und abgelehntes Zertifikat haben jeweils ihren eigenen Grund.
    let (_s, post) = verbinden("falsch", 800, 600);
    assert_eq!(bis(&post, true, zu), Grund::Anmeldung);
    let (_s, post) = verbinden(&wort, 800, 600);
    assert_eq!(bis(&post, false, zu), Grund::NichtVertraut);

    let beginn = Instant::now();
    let (s, post) = verbinden(&wort, 1280, 800);
    let (b, h) = bis(&post, true, |m| if let Meldung::Groesse(b, h) = m { Some((*b, *h)) } else { None });
    println!("verbunden nach {:?}, {b}x{h}", beginn.elapsed());
    bis(&post, true, |m| matches!(m, Meldung::Bild(_)).then_some(()));
    println!("erstes Bild nach {:?}", beginn.elapsed());
    // Der Schreibtisch dort braucht einen Moment.
    std::thread::sleep(Duration::from_secs(4));
    if let Ok(datei) = env::var("FERN_BILD") {
        s.mit_bild(|b| {
            let mut kopf = vec![0u8; 54];
            kopf[..2].copy_from_slice(b"BM");
            for (wo, was) in [(10, 54), (14, 40), (18, b.breite as i32), (22, -(b.hoehe as i32)), (26, 32 << 16 | 1)] {
                kopf[wo..wo + 4].copy_from_slice(&was.to_le_bytes());
            }
            kopf.extend_from_slice(&b.punkte);
            std::fs::write(datei, kopf).unwrap();
        });
    }
    let bunt = s.mit_bild(|b| {
        b.punkte.chunks_exact(4).step_by(997).map(|p| [p[0], p[1], p[2]]).collect::<std::collections::HashSet<_>>().len()
    });
    assert!(bunt > 3, "Das Bild ist einfarbig ({bunt}).");
    let (von, mut n) = (Instant::now(), 0);
    while von.elapsed() < Duration::from_secs(3) {
        n += usize::from(matches!(post.recv_timeout(Duration::from_secs(1)), Ok(Meldung::Bild(_))));
    }
    println!("{} Bilder je Sekunde", n / 3);
    for i in 0..200 {
        s.maus(maus::BEWEGT, 100 + i, 100 + i);
    }
    s.taste(0x1E, true, false);
    s.taste(0x1E, false, false);
    s.tasten_los(2);
    s.sichtbar(false);
    std::thread::sleep(Duration::from_millis(1500));
    while post.try_recv().is_ok() {}
    s.sichtbar(true);
    bis(&post, true, |m| matches!(m, Meldung::Bild(_)).then_some(()));
    s.trennen();
    assert_eq!(bis(&post, true, zu), Grund::Ende);
    // Danach darf jeder Befehl noch kommen, er tut nur nichts mehr.
    s.maus(maus::BEWEGT, 1, 1);
    s.einfuegen(Some("zu spät"));

    // Zehnmal auf und zu, auch mitten im Verbinden.
    for i in 0..10u64 {
        let (s, post) = verbinden(&wort, 800, 600);
        std::thread::sleep(Duration::from_millis(i * 60));
        drop(s);
        bis(&post, true, zu);
    }
}

#[test]
#[ignore = "geht ins Netz dieses PCs"]
fn niemand_da() {
    // Auf diesem Port hört niemand.
    let (_s, post) = {
        let (senden, post) = channel();
        let ziel = Ziel {
            host: "127.0.0.1".into(),
            port: 9,
            benutzer: "test".into(),
            domaene: String::new(),
            passwort: "x".into(),
            ordner: env::temp_dir().to_string_lossy().into_owned(),
            breite: 800,
            hoehe: 600,
            massstab: 100,
            ton: Ton::Aus,
            tastatur: 0x407,
        };
        (Sitzung::neu(ziel, Box::new(move |m| drop(senden.send(m)))).unwrap(), post)
    };
    assert_eq!(bis(&post, true, zu), Grund::NichtErreichbar);
}
