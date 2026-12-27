//! Mails kommen von Fremden. Hier werden sie zufällig verstümmelt, vermischt und aufgeblasen:
//! Nichts davon darf abstürzen, hängen oder an der Sperre vorbeikommen.
//! Mehr Läufe: `KAPUTT_LAEUFE=200000 cargo test --release -p deskpulse-kern --test kaputt`

use deskpulse_kern::{
    demo::HTML_MAIL,
    farbe::Farbe,
    html::{self, Blatt},
    schutz, text,
    zufall::Zufall,
};
use std::time::{Duration, Instant};

const STUECKE: [&str; 54] = [
    "<title>",
    "</title>",
    "<textarea>",
    "<svg>",
    "<style-x>",
    "=\"",
    "='",
    " = ",
    "</<",
    "<!x",
    "<?",
    "meta http-equiv=refresh>",
    "script>",
    "</stylex>",
    "<xmp>",
    "/",
    "<script>",
    "</script>",
    "<script",
    "<iframe src=//b.test>",
    "<meta http-equiv=refresh content='0;url=//b.test'>",
    "<base href=//b.test>",
    "<object data=//b.test>",
    "<link rel=preload href=//b.test>",
    "<!--",
    "-->",
    "<!--[if mso]>",
    "<![endif]-->",
    "<style>",
    "</style>",
    "<style",
    "@import url(//b.test);",
    "color:#",
    "color: rgb(",
    "background:url(",
    "<a href=\"",
    "</a>",
    "<a",
    "\"",
    "'",
    ">",
    "<",
    "=",
    "&",
    "&#",
    "&#x110000;",
    "&amp;",
    "cid:",
    "ä🌿",
    "\u{202E}",
    "\0",
    "</",
    "<img src=\"https://b.test/a.png\" srcset=",
    "<svg onload=x()>",
];

fn blatt(dunkel: bool) -> Blatt {
    let f = Farbe::hex(0x101622);
    Blatt { dunkel, grund: f, schrift: f, link: f, bilder: false }
}

fn verstuemmeln(z: &mut Zufall) -> String {
    let mut t: Vec<char> = HTML_MAIL.chars().collect();
    let ab = z.bis(t.len());
    t = t.split_off(ab);
    t.truncate(z.bis(3000));
    for _ in 0..z.bis(25) {
        let i = z.bis(t.len() + 1);
        match z.bis(4) {
            0 if i < t.len() => t.truncate(i),
            1 if i < t.len() => {
                t.remove(i);
            }
            _ => {
                let s: Vec<char> = z.eins(&STUECKE).chars().collect();
                t.splice(i..i, s);
            }
        }
    }
    t.into_iter().collect()
}

/// Welche Marken ein Browser hier sieht, nach dem HTML-Standard. Eigens für den Test und anders gebaut
/// als in der App, damit er nicht denselben Fehler macht.
fn marken(html: &str) -> Vec<String> {
    let (b, mut i, mut aus) = (html.as_bytes(), 0, vec![]);
    let leer = |c: u8| matches!(c, b' ' | b'\t' | b'\n' | b'\r' | 12);
    let bis = |ab: usize, was: &dyn Fn(u8) -> bool| b[ab..].iter().position(|c| was(*c)).map_or(b.len(), |n| ab + n);
    let roh = |ab: usize, name: &str| {
        let ende = format!("</{name}");
        (ab..b.len())
            .find(|&n| {
                b[n..].len() > ende.len()
                    && b[n..n + ende.len()].eq_ignore_ascii_case(ende.as_bytes())
                    && (leer(b[n + ende.len()]) || matches!(b[n + ende.len()], b'/' | b'>'))
            })
            .unwrap_or(b.len())
    };
    'text: while i < b.len() {
        if b[i] != b'<' || i + 1 == b.len() {
            i += 1;
            continue;
        }
        if html[i..].starts_with("<!--") {
            i = (i + 2..b.len()).find(|&n| b[n..].starts_with(b"-->")).map_or(b.len(), |n| n + 3);
            continue;
        }
        let zu = b[i + 1] == b'/';
        let ab = i + 1 + usize::from(zu);
        if !b.get(ab).is_some_and(u8::is_ascii_alphabetic) {
            i = if zu || matches!(b[i + 1], b'!' | b'?') { bis(i, &|c| c == b'>') + 1 } else { i + 1 };
            continue;
        }
        let mut j = bis(ab, &|c| leer(c) || c == b'/' || c == b'>');
        let name = html[ab..j].to_ascii_lowercase();
        loop {
            j = bis(j, &|c| !leer(c) && c != b'/');
            if j >= b.len() {
                break 'text;
            }
            if b[j] == b'>' {
                break;
            }
            // Das erste Zeichen gehört immer zum Namen, auch ein `=`.
            j = bis(j + 1, &|c| leer(c) || matches!(c, b'/' | b'>' | b'='));
            let wert = bis(j, &|c| !leer(c));
            if b.get(wert) != Some(&b'=') {
                continue;
            }
            j = bis(wert + 1, &|c| !leer(c));
            j = match b.get(j) {
                Some(&q @ (b'"' | b'\'')) => bis(j + 1, &|c| c == q) + 1,
                _ => bis(j, &|c| leer(c) || c == b'>'),
            };
            if j >= b.len() {
                break 'text;
            }
        }
        i = j + 1;
        if !zu && ["style", "script", "title", "textarea", "xmp", "noembed", "noframes"].contains(&name.as_str()) {
            i = roh(i, &name);
        }
        if !zu {
            aus.push(name);
        }
    }
    aus
}

const VERBOTEN: [&str; 14] = [
    "script",
    "iframe",
    "object",
    "embed",
    "base",
    "link",
    "meta",
    "svg",
    "math",
    "textarea",
    "xmp",
    "noembed",
    "plaintext",
    "title",
];

/// Wege, auf denen sich eine Marke am Filter vorbeischmuggeln ließ oder ließe.
#[test]
fn bekannte_tricks() {
    let m = "<meta http-equiv=refresh content='0;url=//b.test'>";
    for t in [
        format!("<<script></script>{}", &m[1..]),
        format!("<<!-- -->{}", &m[1..]),
        format!("</<x ='>'{m}"),
        format!("<!x ='>{m}'>"),
        format!("<?x ='>{m}'>"),
        format!("<a =\">{m}\">"),
        format!("<a x=y=\">{m}\">"),
        format!("<a x==\">{m}\">"),
        format!("<title><a title=\"</title>{m}\">"),
        format!("<textarea><a title=\"</textarea>{m}\">"),
        format!("<svg><style>{m}</style></svg>"),
        format!("<style-x>{m}</style-x>"),
        format!("<style></stylex><a title=\"</style>{m}\">"),
        format!("<style><a title=\"</style>{m}\">"),
        format!("<xmp><p title=\"</xmp>{m}\">"),
        format!("<META/x {}", &m[6..]),
    ] {
        // Der Leser hier muss sie auch ohne Filter sehen können, sonst prüft er nichts.
        alles(&t);
    }
    assert_eq!(marken(&format!("<a =\">{m}\">")), ["a", "meta"]);
    assert_eq!(marken(&format!("<a x=\">{m}\">")), ["a"]);
    assert_eq!(marken(&format!("<style></stylex><a title=\"</style>{m}\">")), ["style", "meta"]);
}

fn alles(mail: &str) {
    for dunkel in [false, true] {
        let s = html::seite(mail, &blatt(dunkel));
        let da = marken(s.split_once("<body>").unwrap().1);
        for boese in VERBOTEN {
            assert!(!da.iter().any(|n| n == boese), "{boese} kommt durch: {mail:?}");
        }
        assert!(s.contains("default-src 'none'"));
    }
    let _ = (html::vereinfachen(mail), html::als_text(mail), html::breite(mail), html::bilder_im_netz(mail), html::cids(mail));
    for (ziel, name) in html::links(mail) {
        let _ = (schutz::link(&ziel, Some(mail)), text::host(&ziel), schutz::absender(&name, &ziel, &["a@firma.example".into()]));
    }
    let _ = (text::zeigbar(mail), text::kuerzel(mail));
}

/// Echte Betrugsmails, etwa aus https://github.com/rf-peixoto/phishing_pot. Jede Datei ist der HTML-Teil einer Mail.
/// Mit `SEITEN=<Ordner>` legt er dort ab, was die App dem Browser gäbe.
/// `MAILS=<Ordner> cargo test --release -p deskpulse-kern --test kaputt echte -- --ignored --nocapture`
#[test]
#[ignore = "braucht einen Ordner mit Mails"]
fn echte_betrugsmails() {
    let (mut zahl, mut gewarnt, mut laengste) = (0, 0, Duration::ZERO);
    for d in std::fs::read_dir(std::env::var("MAILS").unwrap()).unwrap() {
        let pfad = d.unwrap().path();
        let mail = String::from_utf8_lossy(&std::fs::read(&pfad).unwrap()).into_owned();
        let ab = Instant::now();
        alles(&mail);
        laengste = laengste.max(ab.elapsed());
        if let Ok(o) = std::env::var("SEITEN") {
            std::fs::write(std::path::Path::new(&o).join(pfad.file_name().unwrap()), html::seite(&mail, &blatt(false))).unwrap();
        }
        zahl += 1;
        gewarnt += usize::from(html::links(&mail).iter().any(|(ziel, _)| schutz::link(ziel, Some(&mail)).is_some()));
    }
    println!("{zahl} Mails, bei {gewarnt} warnt schon der Link, längste {laengste:?}");
    assert!(zahl > 0);
}

#[test]
fn verstuemmelte_mails() {
    let laeufe = std::env::var("KAPUTT_LAEUFE").ok().and_then(|n| n.parse().ok()).unwrap_or(4000);
    for start in 0..laeufe {
        alles(&verstuemmeln(&mut Zufall::neu(start)));
    }
}

/// Zu tief Verschachteltes verliert Marken, aber keinen Text. Gewöhnliche Mails bleiben, wie sie sind.
#[test]
fn nicht_zu_tief() {
    let tief = format!("{}Hallo{}", "<div></x>".repeat(5000), "</div>".repeat(5000));
    let flach = html::vereinfachen(&tief);
    assert!(flach.contains("Hallo") && flach.matches("<div>").count() == 80);
    let viele = "<p>Absatz<br>mit <b>Fett</b>".repeat(300);
    assert_eq!(html::vereinfachen(&viele), viele);
}

/// Zehnmal so viel darf nicht hundertmal so lange dauern.
#[test]
fn riesige_mails_haengen_nicht() {
    for s in STUECKE.iter().chain(&[
        "<div>",
        "<a href=x>",
        "<a href=\"https://b.test\">x.test</a>",
        "<b",
        "<p style=\"color:red\">",
        "width:",
    ]) {
        let mail = s.repeat(1_500_000 / s.len());
        let f: [(&str, fn(&str)); 7] = [
            ("seite", |m| drop(html::seite(m, &blatt(true)))),
            ("vereinfachen", |m| drop(html::vereinfachen(m))),
            ("als_text", |m| drop(html::als_text(m))),
            ("links", |m| drop(html::links(m))),
            ("cids", |m| drop(html::cids(m))),
            ("breite", |m| _ = html::breite(m)),
            ("bilder", |m| _ = html::bilder_im_netz(m)),
        ];
        for (name, f) in f {
            let (m, (hin, her)) = (mail.clone(), std::sync::mpsc::channel());
            std::thread::spawn(move || {
                let ab = Instant::now();
                f(&m);
                let _ = hin.send(ab.elapsed());
            });
            match her.recv_timeout(Duration::from_secs(3)) {
                Ok(d) => assert!(d < Duration::from_millis(1500), "{name} ist zu langsam bei {s:?}: {d:?}"),
                Err(_) => panic!("{name} hängt bei {s:?}"),
            }
        }
    }
}
