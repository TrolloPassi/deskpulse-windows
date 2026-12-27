//! Woran man Betrug in einer Mail erkennt: falsche Namen, nachgemachte Adressen, Links mit falschem Text.
//! Es sind Hinweise für Menschen. Fehlt einer, heißt das nicht, dass die Mail echt ist.

use crate::{
    html,
    text::{host, zeigbar},
};
use crate::{t, tf};

fn domaene(adresse: &str) -> Option<String> {
    let (_, d) = adresse.rsplit_once('@')?;
    let d = d.trim().trim_end_matches('.').to_lowercase();
    (!d.is_empty()).then_some(d)
}

/// Dieselbe Domäne oder eine darunter, in beide Richtungen.
fn gehoert(a: &str, b: &str) -> bool {
    let unter = |x: &str, y: &str| x.strip_suffix(y).is_some_and(|v| v.is_empty() || v.ends_with('.'));
    unter(a, b) || unter(b, a)
}

/// Kommt die Mail von außerhalb? Nichts, wenn sich das nicht sagen lässt.
pub fn von_aussen(adresse: &str, eigene: &[String]) -> Option<bool> {
    let d = domaene(adresse)?;
    let firma: Vec<String> = eigene.iter().filter_map(|a| domaene(a)).collect();
    (!firma.is_empty()).then(|| !firma.iter().any(|f| d == *f || d.ends_with(&format!(".{f}"))))
}

/// Die eigenen Adressen, dazu die eines Kollegen, für den der Server bürgt. Dann gilt auch dessen Domäne als Firma.
pub fn mit_kollege(mut eigene: Vec<String>, adresse: &str, innen: bool) -> Vec<String> {
    eigene.extend(innen.then(|| adresse.to_string()));
    eigene
}

/// Was auf den ersten Blick gleich aussieht, wird gleich.
fn anblick(d: &str) -> String {
    let d = d.replace("rn", "m").replace("vv", "w");
    d.chars()
        .map(|c| match c {
            '0' => 'o',
            '1' | 'i' | '|' => 'l',
            '5' => 's',
            '-' | '_' => '.',
            c => c,
        })
        .collect()
}

/// Höchstens ein Buchstabe anders, zu viel, zu wenig, oder zwei vertauscht.
fn fast_gleich(a: &str, b: &str) -> bool {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    if a.len().abs_diff(b.len()) > 1 {
        return false;
    }
    let vorn = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let (a, b) = (&a[vorn..], &b[vorn..]);
    match a.len().cmp(&b.len()) {
        std::cmp::Ordering::Less => a == &b[1..],
        std::cmp::Ordering::Greater => &a[1..] == b,
        std::cmp::Ordering::Equal if a.is_empty() => true,
        std::cmp::Ordering::Equal => a[1..] == b[1..] || (a.len() > 1 && a[0] == b[1] && a[1] == b[0] && a[2..] == b[2..]),
    }
}

/// Sagt der Mailserver, dass der Absender nicht stimmt? `Authentication-Results` aus dem Kopf der Mail.
/// Nur ein „fail“ zählt: Ein „pass“ könnte der Betrüger selbst hineingeschrieben haben.
pub fn gefaelscht(ergebnis: &str) -> bool {
    let mut tief = 0usize;
    // In Klammern stehen nur Bemerkungen.
    let ohne: String = ergebnis
        .chars()
        .filter(|c| {
            match c {
                '(' => tief += 1,
                ')' => {
                    tief = tief.saturating_sub(1);
                    return false;
                }
                _ => {}
            }
            tief == 0
        })
        .collect::<String>()
        .to_lowercase();
    ohne.split(';').any(|t| {
        let t: String = t.split_whitespace().collect::<Vec<_>>().join(" ").replace(" =", "=").replace("= ", "=");
        t.split(' ').next() == Some("dmarc=fail")
    })
}

/// Stimmt mit dem Absender etwas nicht, steht hier, was.
pub fn absender(name: &str, adresse: &str, eigene: &[String]) -> Option<String> {
    let d = domaene(adresse)?;
    let im_namen = name
        .split(|c: char| c.is_whitespace() || "<>()[]\"',;".contains(c))
        .filter_map(|w| domaene(w).filter(|n| n.contains('.')).map(|n| (w, n)))
        .find(|(_, n)| !gehoert(n, &d));
    if let Some((w, _)) = im_namen {
        return Some(tf!("Im Namen steht {w}, geschickt hat die Mail aber {adresse}."; w, adresse));
    }
    if von_aussen(adresse, eigene) != Some(true) {
        return None;
    }
    let nachgemacht = eigene.iter().filter_map(|a| domaene(a)).find(|f| {
        // Bei sehr kurzen Namen ist ein Buchstabe Unterschied noch kein Zeichen.
        f.split('.').next().is_some_and(|n| n.chars().count() >= 5) && (anblick(&d) == anblick(f) || fast_gleich(&d, f))
    });
    nachgemacht.map(|f| tf!("{d} sieht aus wie {f}, ist aber eine fremde Adresse."; d, f))
}

/// „sparkasse.de“, aber nicht „Rechnung.pdf“.
fn wie_domaene(t: &str) -> bool {
    let t = t.split('/').next().unwrap_or("").to_lowercase();
    let teile: Vec<&str> = t.split('.').collect();
    let ende = teile.last().copied().unwrap_or("");
    let datei =
        " pdf doc docx xls xlsx xlsm ppt pptx txt csv png jpg jpeg gif zip rar xml html htm log rtf odt ods msg eml mp3 mp4 js ";
    teile.len() > 1
        && ende.len() >= 2
        && ende.bytes().all(|c| c.is_ascii_lowercase())
        && !datei.contains(&format!(" {ende} "))
        && teile.iter().all(|t| !t.is_empty() && t.chars().all(|c| c.is_alphanumeric() || c == '-'))
}

/// Wohin ein Browser mit dieser Adresse ginge. Er nimmt auch `https:\\\\a`, `//a` und `%61` im Namen.
fn wohin(ziel: &str) -> Option<String> {
    let z: String = ziel.chars().filter(|c| !matches!(c, '\t' | '\n' | '\r')).collect();
    let z = z.trim_matches(|c: char| c <= ' ');
    let z = z[..z.find(['?', '#']).unwrap_or(z.len())].replace('\\', "/");
    let ohne = |art: &str| z.get(..art.len()).filter(|a| a.eq_ignore_ascii_case(art)).map(|_| &z[art.len()..]);
    let rest = ohne("https:").or_else(|| ohne("http:")).or_else(|| z.starts_with("//").then_some(&z[..]))?;
    let platz = rest.trim_start_matches('/').split('/').next()?;
    host(&format!("https://{}", html::entprozent(platz)))
}

/// Führt der Link woanders hin, als sein Text sagt, oder versteckt er sein Ziel?
pub fn link(ziel: &str, mail: Option<&str>) -> Option<String> {
    let h = host(ziel)?;
    let platz = ziel.split("://").nth(1).unwrap_or("").split(['/', '?', '#', '\\']).next().unwrap_or("");
    if platz.contains('@') {
        return Some(t!("Die Adresse täuscht vorne einen anderen Namen vor.").into());
    }
    if h.split('.').any(|t| t.starts_with("xn--")) || !h.is_ascii() {
        return Some(t!("Die Adresse enthält Sonderzeichen, die wie andere Buchstaben aussehen können.").into());
    }
    if h.starts_with('[') || h.split('.').all(|t| t.parse::<u8>().is_ok()) {
        return Some(t!("Der Link nennt nur eine Nummer statt eines Namens.").into());
    }
    // Schreibt die Mail den Namen mit anderen Zeichen, etwa breiten, macht erst der Browser daraus den echten.
    // Aus einem gewöhnlichen Umlaut wird dabei nie ein anderer Name.
    let fremd = |w: &str| w.chars().any(|c| !c.is_ascii() && !matches!(c, 'À'..='ÿ'));
    let gemeint = |z: &str| wohin(z).filter(|w| *w == h || fremd(w));
    let links = html::links(mail?).into_iter().filter_map(|(z, text)| Some((gemeint(&z)?, text)));
    let falsch = links.into_iter().find_map(|(dort, text)| {
        let text = zeigbar(&text).replace(['．', '。', '｡'], ".");
        let rand = |c: char| !c.is_alphanumeric() && c != '/' && c != '[';
        let text = text.trim_end_matches(rand).trim_start_matches(rand);
        let wort = text.split_whitespace().map(|w| w.trim_matches(rand)).find(|w| w.contains('.') && !w.contains('@'))?;
        // Auch ein nacktes „sparkasse.de“ verspricht ein Ziel, wenn sonst nichts dasteht.
        let nackt = || wort.to_lowercase().starts_with("www.") || (text == wort && wie_domaene(wort));
        let gezeigt = host(wort).or_else(|| nackt().then(|| host(&format!("https://{wort}")))?)?;
        (gezeigt.contains('.') && !gehoert(&gezeigt, &h) && !gehoert(&gezeigt, &dort)).then_some(gezeigt)
    });
    falsch.map(|g| tf!("Im Text steht {g}, der Link führt aber zu {h}."; g, h))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nackte_namen() {
        let mail = |t: &str| format!("<a href=\"https://boese.test/x\">{t}</a>");
        assert!(link("https://boese.test/x", Some(&mail("sparkasse.de"))).is_some());
        for t in ["Rechnung.pdf", "hier klicken", "z.B.", "mail.boese.test", "Version 2.1", "Mehr auf node.js"] {
            assert_eq!(link("https://boese.test/x", Some(&mail(t))), None, "{t}");
        }
    }

    #[test]
    fn umgeschriebene_ziele() {
        let fuell = "<i></i>".repeat(2000);
        for (href, vorn) in [
            ("https:boese.test/x", ""),
            ("https:\\\\boese.test\\x", ""),
            ("//boese.test/x", ""),
            ("https://%62oese.test/x", ""),
            (" ht\ntps:/boese.test", ""),
            ("https://boese.test/x", fuell.as_str()),
        ] {
            let mail = format!("<a href=\"{href}\">{vorn}sparkasse.de</a>");
            assert!(link("https://boese.test/x", Some(&mail)).is_some(), "{href}");
        }
        for href in [
            "https://boese&period;test",
            "https&colon;//boese.test",
            "https://boese&#46test",
            "https://boese&#x0000000000002E;test",
            "https://ｂoese.test",
            "https://bo&#173;ese.test",
        ] {
            let mail = format!("<a href=\"{href}\">sparkasse.de</a>");
            assert!(link("https://boese.test/", Some(&mail)).is_some(), "{href}");
        }
        for text in [
            "<abbr></abbr>sparkasse.de",
            "<i title=\"<!--\"></i>sparkasse.de<i title=\"-->\"></i>",
            "<i title='</a>'></i>sparkasse.de",
            "spar&shy;kasse.de",
            "sparkasse&#8203;.de",
            "<style>i{}</style>sparkasse.de",
            "sparkasse.de.",
            "(sparkasse.de)",
            "sparkasse&period;de",
            "<table><td><a></a>sparkasse.de</table>",
            "<!-- x --><!---->sparkasse.de",
        ] {
            let mail = format!("<a href=\"https://boese.test/\">{text}</a>");
            assert!(link("https://boese.test/", Some(&mail)).is_some(), "{text}");
        }
        // Der ehrliche Link mit Umlaut macht den anderen nicht verdächtig.
        let zwei = "<a href='https://müller.example'>müller.example</a> <a href='https://gut.example'>hier</a>";
        assert_eq!(link("https://gut.example/", Some(zwei)), None);
        let zwei = "<a href='https://www.müller.example'>www.mueller.example</a> <a href='https://gut.example'>hier</a>";
        assert_eq!(link("https://gut.example/", Some(zwei)), None);
        assert_eq!((wohin("mailto:a@b.example"), wohin("/x"), wohin("")), (None, None, None));
    }

    fn ich() -> Vec<String> {
        vec!["ich@nordwind.example".into()]
    }

    #[test]
    fn aussen_und_innen() {
        for (a, soll) in [
            ("jana@nordwind.example", Some(false)),
            ("jana@Mail.Nordwind.example", Some(false)),
            ("jana@boesenordwind.example", Some(true)),
            ("jana@nordwind.example.boese.test", Some(true)),
            ("", None),
        ] {
            assert_eq!(von_aussen(a, &ich()), soll, "{a}");
        }
        assert_eq!(von_aussen("a@b.example", &[]), None);
        // Eine Tochterfirma, für die Exchange bürgt. Ohne die Bürgschaft sähe sie nachgemacht aus.
        let ich = vec!["pascal@nordwind.example".to_string()];
        let tom = "tom@nordwinds.example";
        assert!(absender("Tom", tom, &mit_kollege(ich.clone(), tom, false)).is_some());
        let mit = mit_kollege(ich, tom, true);
        assert_eq!((absender("Tom", tom, &mit), von_aussen(tom, &mit)), (None, Some(false)));
    }

    #[test]
    fn falsche_absender() {
        for (name, a) in [
            ("jana@nordwind.example", "x@boese.test"),
            ("Jana Weber <jana@nordwind.example>", "x@boese.test"),
            ("Jana Weber", "jana@n0rdwind.example"),
            ("Jana Weber", "jana@nordvvind.example"),
            ("Jana Weber", "jana@nordwnid.example"),
            ("Jana Weber", "jana@nordwinds.example"),
            ("Jana Weber", "jana@nordwind.exampl"),
        ] {
            assert!(absender(name, a, &ich()).is_some(), "{name} {a}");
        }
        for (name, a) in [
            ("Jana Weber", "jana@nordwind.example"),
            ("jana@nordwind.example", "jana@mail.nordwind.example"),
            ("Shop", "rechnung@laden.test"),
            ("Shop @home", "rechnung@laden.test"),
            ("Nordwind", "info@nordwind-reisen.test"),
            ("Jana", ""),
        ] {
            assert_eq!(absender(name, a, &ich()), None, "{name} {a}");
        }
        // Zu kurz, um sicher zu sein.
        assert_eq!(absender("A", "a@abd.test", &["b@abc.test".into()]), None);
    }

    #[test]
    fn falsche_links() {
        let mail = "<a href=\"https://boese.test/x?a=1&amp;b=2\">www.<b>bank</b>.example</a> <A HREF='https://bank.example/hilfe'>https://www.bank.example</A> \
                    <a href=https://laden.test/a>Hier klicken</a> <a href=\"https://klick.test/z\">Mehr auf https://laden.test/b</a>";
        assert_eq!(
            link("https://boese.test/x?a=1&b=2", Some(mail)).unwrap(),
            "Im Text steht www.bank.example, der Link führt aber zu boese.test."
        );
        assert!(link("https://klick.test/z", Some(mail)).is_some());
        assert_eq!(link("https://bank.example/hilfe", Some(mail)), None);
        assert_eq!(link("https://laden.test/a", Some(mail)), None);
        for u in
            ["https://bank.example@boese.test/", "https://xn--bnk-5cd.example/", "http://192.168.1.7/a", "https://bänk.example"]
        {
            assert!(link(u, None).is_some(), "{u}");
        }
        assert_eq!(link("mailto:a@b.c", None), None);
    }

    #[test]
    fn urteil_des_mailservers() {
        for (kopf, ist) in [
            (
                "mx.firma.example; spf=fail smtp.mailfrom=x.example; dkim=none; dmarc=fail (p=reject) header.from=bank.example",
                true,
            ),
            ("mx.firma.example;\r\n\tDMARC = Fail action=none", true),
            ("mx.firma.example; spf=fail; dkim=pass; dmarc=pass", false),
            ("mx.firma.example; dmarc=pass (früher; dmarc=fail) header.from=a.example", false),
            ("mx.firma.example; dkim=pass header.d=dmarc=fail", false),
            ("mx.firma.example; dmarc=failover", false),
            ("((((;dmarc=fail", false),
            ("", false),
        ] {
            assert_eq!(gefaelscht(kopf), ist, "{kopf}");
        }
    }
}
