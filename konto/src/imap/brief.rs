//! Der Inhalt einer Mail, vom Aufbau bis zum Anhang.

use super::sprache::{Antwort, Arg, Sprache, Wert};
use crate::{
    Brief, Erg, Fehler,
    ews::{BILDER, bildart},
};
use base64::prelude::*;
use deskpulse_kern::t;
use deskpulse_kern::{
    html,
    mail::{Anhang, Inhalt, Wer},
    schutz,
};
use mail_parser::{AddressList, Message, MessageParser, MessagePart, PartKind};
use std::collections::HashMap;

/// Bis hier kommt eine Mail in einem Stück. Darüber bleiben die großen Anhänge auf dem Server, bis jemand sie öffnet.
const GANZ: u32 = 256 << 10;
/// So viel kommt schon mit der ersten Frage. Bei den meisten Mails ist das alles, und jede Runde zum Server dauert.
const GLEICH: u32 = 128 << 10;
/// Text darf größer sein als ein Anhang, irgendwo ist aber Schluss.
const TEXT: u32 = 8 << 20;
/// So viel vom Anfang einer angehängten Mail, darin steht ihr Betreff.
const ANFANG: u32 = 16 << 10;

/// Ein Teil einer Mail, wie ihn BODYSTRUCTURE nennt.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Teil {
    /// Seine Nummer für `BODY[1.2]`. Leer bei einer Mail aus mehreren Teilen selbst.
    pub nr: String,
    pub art: String,
    /// So groß ist er auf dem Weg, also noch verpackt.
    pub byte: u32,
    base64: bool,
    grenze: String,
    lage: String,
    cid: bool,
    kinder: Vec<Teil>,
}

fn angabe(l: &Wert, name: &str) -> String {
    l.liste().chunks_exact(2).find(|p| p[0].text().eq_ignore_ascii_case(name)).map_or(String::new(), |p| p[1].text())
}

pub(super) fn aufbau(w: &Wert, nr: &str) -> Teil {
    let l = w.liste();
    let unter = |i: usize| if nr.is_empty() { i.to_string() } else { format!("{nr}.{i}") };
    if matches!(l.first(), Some(Wert::Liste(_))) {
        let kinder: Vec<Teil> =
            l.iter().take_while(|w| matches!(w, Wert::Liste(_))).enumerate().map(|(i, w)| aufbau(w, &unter(i + 1))).collect();
        let rest = &l[kinder.len()..];
        return Teil {
            nr: nr.into(),
            art: format!("multipart/{}", rest.first().map_or(String::new(), Wert::text).to_lowercase()),
            grenze: rest.get(1).map_or(String::new(), |a| angabe(a, "boundary")),
            kinder,
            ..Teil::default()
        };
    }
    let text = |i: usize| l.get(i).map_or(String::new(), Wert::text).to_lowercase();
    // Die Lage steht hinten, je nach Art an einer anderen Stelle. Sie ist die einzige Liste, die so anfängt.
    let lage = l.iter().skip(7).find_map(|w| Some(w.liste().first()?.text().to_lowercase()).filter(|t| lage(t)));
    Teil {
        nr: if nr.is_empty() { "1".into() } else { nr.into() },
        art: format!("{}/{}", text(0), text(1)),
        byte: l.get(6).and_then(Wert::zahl).unwrap_or(0),
        base64: text(5) == "base64",
        lage: lage.unwrap_or_default(),
        cid: !text(3).is_empty(),
        ..Teil::default()
    }
}

fn lage(t: &str) -> bool {
    matches!(t, "attachment" | "inline")
}

impl Teil {
    fn blaetter<'a>(&'a self, aus: &mut Vec<&'a Self>) {
        if self.kinder.is_empty() {
            aus.push(self);
        }
        self.kinder.iter().for_each(|k| k.blaetter(aus));
    }

    pub fn alle(&self) -> Vec<&Self> {
        let mut aus = vec![];
        self.blaetter(&mut aus);
        aus
    }

    /// Steht in der Liste die Klammer? Bilder im Text zählen nicht.
    pub fn anhang(&self) -> bool {
        self.alle().iter().any(|t| {
            t.lage == "attachment"
                || t.art == "message/rfc822"
                || (!t.art.starts_with("text/") && !t.art.starts_with("multipart/") && !t.cid && t.art != "application/ics")
        })
    }

    /// Ohne die Verpackung.
    fn echt(&self) -> u64 {
        // Je Zeile 76 Zeichen und das Zeilenende.
        if self.base64 { u64::from(self.byte) * 76 / 78 * 3 / 4 } else { self.byte.into() }
    }

    /// Was von einem Blatt zum Anzeigen nötig ist.
    fn holen(&self, platz: &mut u32) -> Option<String> {
        let klein = self.byte <= GANZ / 4;
        let bild = self.art.starts_with("image/") && self.cid && self.byte <= *platz;
        if bild {
            *platz -= self.byte;
        }
        let text = self.art.starts_with("text/") && self.lage != "attachment" && self.byte <= TEXT;
        match self.art.as_str() {
            _ if klein || bild || text => Some(format!("BODY.PEEK[{}]", self.nr)),
            "message/rfc822" => Some(format!("BODY.PEEK[{}]<0.{ANFANG}>", self.nr)),
            _ => None,
        }
    }
}

/// Setzt die Mail wieder zusammen, nur ohne die großen Anhänge. Der Aufbau bleibt gleich, also auch die Nummern der Teile.
fn zusammen(t: &Teil, wurzel: bool, da: &HashMap<String, Vec<u8>>, aus: &mut Vec<u8>) {
    let leer = vec![];
    if !wurzel {
        let kopf = da.get(&format!("{}.MIME", t.nr)).unwrap_or(&leer);
        aus.extend_from_slice(kopf);
        if !kopf.ends_with(b"\r\n\r\n") {
            aus.extend_from_slice(b"\r\n");
        }
    }
    if t.kinder.is_empty() {
        aus.extend_from_slice(da.get(&t.nr).unwrap_or(&leer));
        return;
    }
    for k in &t.kinder {
        aus.extend_from_slice(format!("\r\n--{}\r\n", t.grenze).as_bytes());
        zusammen(k, false, da, aus);
    }
    aus.extend_from_slice(format!("\r\n--{}--\r\n", t.grenze).as_bytes());
}

/// Der Name in der Antwort auf `BODY.PEEK[1.2]<0.99>` ist `BODY[1.2]<0>`.
fn nummer(name: &str) -> Option<String> {
    let g = name.to_ascii_uppercase();
    g.strip_prefix("BODY[").and_then(|r| r.split_once(']')).map(|(n, _)| n.to_string())
}

fn stuecke(a: &Antwort, uid: u32) -> HashMap<String, Vec<u8>> {
    let mut aus = HashMap::new();
    for m in mail(a, uid) {
        for p in m.liste().chunks_exact(2) {
            if let (Wert::Wort(n), Wert::Text(d)) = (&p[0], &p[1])
                && let Some(n) = nummer(n)
            {
                aus.insert(n, d.clone());
            }
        }
    }
    aus
}

/// Alles, was der Server zu dieser Mail schickte. Neue Fahnen anderer Mails kommen manchmal dazwischen.
pub(super) fn mail(a: &Antwort, uid: u32) -> impl Iterator<Item = &Wert> {
    fetch(a).filter(move |m| m.zu("UID").zahl() == Some(uid))
}

pub(super) fn fetch(a: &Antwort) -> impl Iterator<Item = &Wert> {
    a.zeilen.iter().filter(|z| z.get(1).is_some_and(|w| w.ist("FETCH"))).filter_map(|z| z.get(2))
}

fn weg() -> Fehler {
    Fehler::Fehlt(t!("Diese Mail gibt es nicht mehr.").into())
}

/// Die ganze Mail, so wie sie auf dem Server liegt.
pub(super) fn roh(s: &mut Sprache, uid: u32) -> Erg<Vec<u8>> {
    let a = s.tun(&format!("UID FETCH {uid} (UID BODY.PEEK[])"))?;
    stuecke(&a, uid).remove("").ok_or_else(weg)
}

/// Der Rohtext einer Mail und wie groß ihre Anhänge wirklich sind.
pub(super) type Roh = (Vec<u8>, Vec<u64>);

/// Genug, um die Mail zu zeigen.
pub(super) fn sparsam(s: &mut Sprache, uid: u32) -> Erg<Roh> {
    viele(s, &[uid])?.pop().unwrap_or_else(|| Err(weg()))
}

/// Dasselbe für mehrere Mails im offenen Ordner. Die kleinen kommen alle mit einer Frage.
pub(super) fn viele(s: &mut Sprache, uids: &[u32]) -> Erg<Vec<Erg<Roh>>> {
    let menge = uids.iter().map(u32::to_string).collect::<Vec<_>>().join(",");
    let a = s.tun(&format!("UID FETCH {menge} (UID RFC822.SIZE BODYSTRUCTURE BODY.PEEK[]<0.{GLEICH}>)"))?;
    let mut aus = Vec::with_capacity(uids.len());
    for &uid in uids {
        aus.push(match rest(s, &a, uid) {
            Err(f @ (Fehler::Netz(_) | Fehler::Antwort(_) | Fehler::Unsicher(_))) => return Err(f),
            r => r,
        });
    }
    Ok(aus)
}

fn rest(s: &mut Sprache, a: &Antwort, uid: u32) -> Erg<Roh> {
    let m = mail(a, uid).find(|m| *m.zu("BODYSTRUCTURE") != Wert::Nichts);
    let gross = mail(a, uid).find_map(|m| m.zu("RFC822.SIZE").zahl()).ok_or_else(weg)?;
    let bau = m.map(|m| aufbau(m.zu("BODYSTRUCTURE"), "")).unwrap_or_default();
    let groessen = bau.alle().iter().map(|t| t.echt()).collect();
    // Weniger als gefragt heißt: Mehr ist nicht da. Die Größe sagt das nicht sicher, manche Server verrechnen sich.
    if let Some(alles) = stuecke(a, uid).remove("").filter(|t| !t.is_empty() && t.len() < GLEICH as usize) {
        return Ok((alles, groessen));
    }
    if gross <= GANZ || bau.kinder.is_empty() || bau.grenze.is_empty() {
        return Ok((roh(s, uid)?, groessen));
    }
    fn koepfe(t: &Teil, aus: &mut Vec<String>) {
        for k in &t.kinder {
            aus.push(format!("BODY.PEEK[{}.MIME]", k.nr));
            koepfe(k, aus);
        }
    }
    let mut was = vec!["BODY.PEEK[HEADER]".to_string()];
    koepfe(&bau, &mut was);
    let mut platz = BILDER as u32;
    was.extend(bau.alle().iter().filter_map(|t| t.holen(&mut platz)));
    let mut da = HashMap::new();
    // Ein Befehl darf nicht beliebig lang sein.
    for teil in was.chunks(100) {
        let a = s.befehl(&[Arg::Roh(&format!("UID FETCH {uid} (UID {})", teil.join(" ")))])?;
        da.extend(stuecke(&a, uid));
    }
    let mut aus = da.remove("HEADER").ok_or_else(weg)?;
    zusammen(&bau, true, &da, &mut aus);
    Ok((aus, groessen))
}

pub(crate) fn zerlegen(roh: &[u8]) -> Erg<Message<'_>> {
    // Die Kopfzeilen, die nur diese App als Adresse oder Rohtext braucht, liest sie selbst.
    MessageParser::new().parse(roh).ok_or_else(|| Fehler::Antwort(t!("eine leere Mail").into()))
}

pub(crate) fn leute(l: Option<AddressList>) -> Vec<Wer> {
    let je = |m: mail_parser::Mailbox| Wer { name: m.name().unwrap_or("").into(), adresse: m.address().unwrap_or("").into() };
    l.map_or(vec![], |l| l.mailboxes().map(je).filter(|w| !w.adresse.is_empty() || !w.name.is_empty()).collect())
}

/// Eine Kopfzeile, wie sie dasteht.
pub(super) fn zeile(m: &Message, name: &str) -> String {
    let h = m.root().headers().all(name).next().map(|h| String::from_utf8_lossy(h.raw_value()).into_owned());
    h.map_or(String::new(), |t| t.split_whitespace().collect::<Vec<_>>().join(" "))
}

/// Die Teile ohne Unterteile, in der Reihenfolge der Mail. Angehängte Mails sind ein Teil.
fn blaetter<'m>(m: &'m Message) -> Vec<MessagePart<'m>> {
    m.root().parts().filter(|p| !p.is_multipart()).collect()
}

fn im_text(p: &MessagePart) -> bool {
    p.is_text() && (p.in_html_body() || p.in_text_body())
}

/// Der Text und ob er HTML ist.
pub(super) fn text(m: &Message) -> (bool, String) {
    let teile: Vec<_> = m
        .root()
        .html_body()
        .filter_map(|p| match p.kind() {
            PartKind::Html => Some((true, p.text()?.into_owned())),
            PartKind::Text => Some((false, p.text()?.into_owned())),
            _ => None,
        })
        .collect();
    if teile.iter().any(|(h, _)| *h) {
        let je = |(h, t): &(bool, String)| if *h { t.clone() } else { format!("<pre>{}</pre>", crate::xml::sicher(t)) };
        (true, teile.iter().map(je).collect())
    } else {
        (false, teile.into_iter().map(|(_, t)| t).collect::<Vec<_>>().join("\n"))
    }
}

pub(super) fn dateiname(p: &MessagePart) -> String {
    if let Some(n) = p.attachment_name().map(str::trim).filter(|n| !n.is_empty()) {
        return n.into();
    }
    if let Some(m) = p.nested() {
        let b = m.headers().subject().unwrap_or("").trim().to_string();
        return format!("{}.eml", if b.is_empty() { "Mail" } else { &b });
    }
    if p.is_content_type("text", "calendar") {
        return "Termin.ics".into();
    }
    t!("Anhang").into()
}

pub(crate) fn lesen(roh: &[u8], groessen: &[u64], id: &str) -> Erg<Brief> {
    let m = zerlegen(roh)?;
    let k = m.root().headers();
    let (ist_html, mut inhalt) = text(&m);
    let alle = blaetter(&m);
    let mut zu_sehen = vec![];
    if ist_html {
        let cids = html::cids(&inhalt);
        let (mut platz, mut bilder) = (BILDER, vec![]);
        for p in &alle {
            let Some(c) = p.content_id().filter(|c| cids.iter().any(|x| x == c)) else { continue };
            let daten = p.decoded();
            if daten.is_empty() || daten.len() > platz {
                continue;
            }
            platz -= daten.len();
            let daten = BASE64_STANDARD.encode(&daten);
            if let Some(art) = bildart(&daten) {
                bilder.push((c.to_string(), format!("data:image/{art};base64,{daten}")));
            }
        }
        if !bilder.is_empty() {
            (inhalt, zu_sehen) = html::bilder_einsetzen(&inhalt, &bilder, 2 * BILDER);
        }
    }
    let gleich = groessen.len() == alle.len();
    let anhaenge = alle
        .iter()
        .enumerate()
        .filter(|(_, p)| !im_text(p) && !p.content_id().is_some_and(|c| zu_sehen.iter().any(|z| z == c)))
        .map(|(i, p)| Anhang {
            id: format!("{i}/{id}"),
            name: dateiname(p),
            // Was auf dem Server blieb, ist hier leer. Der Server kennt die Größe.
            byte: groessen.get(i).copied().filter(|_| gleich).unwrap_or(p.decoded_len() as u64),
        })
        .collect();
    let echtheit = k.all("Authentication-Results").map(|h| String::from_utf8_lossy(h.raw_value()).into_owned());
    Ok(Brief {
        adresse: leute(k.from()).into_iter().next().map_or(String::new(), |w| w.adresse),
        an: leute(k.to()),
        cc: leute(k.cc()),
        bcc: leute(k.bcc()),
        antwort_an: leute(k.reply_to()),
        inhalt: if ist_html { Inhalt::Html(inhalt) } else { Inhalt::Text(inhalt.replace("\r\n", "\n")) },
        anhaenge,
        gefaelscht: echtheit.into_iter().any(|e| schutz::gefaelscht(&e)),
        innen: false,
        quittung: k.contains("Disposition-Notification-To"),
        spaeter: None,
        einladung: None,
    })
}

/// Der Inhalt eines Anhangs, `nr` zählt die Teile wie `lesen`.
pub(crate) fn anhang(roh: &[u8], nr: usize) -> Erg<Vec<u8>> {
    let m = zerlegen(roh)?;
    let teile = blaetter(&m);
    let p = teile.get(nr).ok_or_else(weg)?;
    // Bei einer angehängten Mail zählt sie selbst, nicht das, was der Zerleger daraus macht.
    Ok(match p.nested() {
        Some(innen) => innen.raw().to_vec(),
        None => p.decoded().into_owned(),
    })
}

/// Der Anfang des Texts für die Liste. `roh` ist nur der Kopf und ein Stück vom Text.
pub(crate) fn vorschau(m: &Message) -> String {
    let (h, t) = text(m);
    let t = if h { html::als_text(&t) } else { t };
    t.split_whitespace().take(60).collect::<Vec<_>>().join(" ").chars().take(255).collect()
}

#[cfg(test)]
mod tests {
    use super::super::sprache::tests::band;
    use super::*;

    const BILD: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";

    fn schwer() -> String {
        format!(
            "From: =?iso-8859-1?Q?J=F6rg?= <joerg@firma.example>\r\nTo: a@firma.example, \"B, C\" <b@firma.example>\r\nSubject: x\r\n\
             Authentication-Results: mx; dmarc=fail\r\nMIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=\"m\"\r\n\r\n\
             --m\r\nContent-Type: multipart/related; boundary=r\r\n\r\n--r\r\nContent-Type: multipart/alternative; boundary=a\r\n\r\n\
             --a\r\nContent-Type: text/plain; charset=iso-8859-1\r\nContent-Transfer-Encoding: quoted-printable\r\n\r\nGr=FC=DFe\r\n\
             --a\r\nContent-Type: text/html; charset=windows-1252\r\nContent-Transfer-Encoding: quoted-printable\r\n\r\n<p>Gr=FC=DFe</p><img src=3D\"cid:b@x\">\r\n--a--\r\n\
             --r\r\nContent-Type: image/png\r\nContent-ID: <b@x>\r\nContent-Transfer-Encoding: base64\r\n\r\n{BILD}\r\n--r--\r\n\
             --m\r\nContent-Type: application/pdf; name=\"=?utf-8?B?w5xiZXJzaWNodC5wZGY=?=\"\r\nContent-Disposition: attachment\r\nContent-Transfer-Encoding: base64\r\n\r\nSGFsbG8=\r\n\
             --m\r\nContent-Type: message/rfc822\r\n\r\nSubject: Innen\r\n\r\nText\r\n--m--\r\n"
        )
    }

    #[test]
    fn schwere_mail() {
        let r = schwer();
        let b = lesen(r.as_bytes(), &[], "9.7.INBOX").unwrap();
        assert_eq!(b.adresse, "joerg@firma.example");
        assert_eq!(b.an[1], Wer { name: "B, C".into(), adresse: "b@firma.example".into() });
        let Inhalt::Html(t) = &b.inhalt else { panic!() };
        assert!(t.contains("Grüße") && t.contains("data:image/png"), "{t}");
        assert!(b.gefaelscht);
        let namen: Vec<_> = b.anhaenge.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(namen, ["Übersicht.pdf", "Innen.eml"], "das Bild steht schon im Text");
        let nr = |i: usize| b.anhaenge[i].id.split_once('/').unwrap().0.parse().unwrap();
        assert_eq!(anhang(r.as_bytes(), nr(0)).unwrap(), b"Hallo");
        assert!(anhang(r.as_bytes(), nr(1)).unwrap().starts_with(b"Subject: Innen"));
        assert!(anhang(r.as_bytes(), 99).is_err());
    }

    #[test]
    fn kleine_mail_in_einer_runde() {
        let mail = "From: a@b.example\r\nSubject: Kurz\r\n\r\nHallo";
        let bau = r#"("TEXT" "PLAIN" ("CHARSET" "utf-8") NIL NIL "7BIT" 5 1 NIL NIL NIL NIL)"#;
        let l = |t: &str| format!("{{{}}}\r\n{t}", t.len());
        let eins = |gross: usize| {
            format!("* 1 FETCH (UID 7 RFC822.SIZE {gross} BODYSTRUCTURE {bau} BODY[]<0> {})\r\na1 OK\r\n", l(mail))
        };
        let (mut s, g) = band(&eins(mail.len()));
        assert_eq!(sparsam(&mut s, 7).unwrap().0, mail.as_bytes());
        assert_eq!(String::from_utf8(g.borrow().clone()).unwrap().matches("UID FETCH").count(), 1);
        // Verrechnet sich der Server bei der Größe, fragt trotzdem niemand noch einmal.
        let (mut s, g) = band(&eins(mail.len() + 40));
        assert_eq!(sparsam(&mut s, 7).unwrap().0, mail.as_bytes());
        assert_eq!(String::from_utf8(g.borrow().clone()).unwrap().matches("UID FETCH").count(), 1);
        // Ist der Anfang voll, kommt noch mehr. Dann holt die App die ganze.
        let lang = format!("{mail}{}", "x".repeat(GLEICH as usize));
        let anfang = &lang[..GLEICH as usize];
        let text = format!(
            "* 1 FETCH (UID 7 RFC822.SIZE {} BODYSTRUCTURE {bau} BODY[]<0> {})\r\na1 OK\r\n* 1 FETCH (UID 7 BODY[] {})\r\na2 OK\r\n",
            lang.len(),
            l(anfang),
            l(&lang)
        );
        let (mut s, _) = band(&text);
        assert_eq!(sparsam(&mut s, 7).unwrap().0, lang.as_bytes());
    }

    #[test]
    fn mehrere_mails_in_einer_runde() {
        let bau = r#"("TEXT" "PLAIN" NIL NIL NIL "7BIT" 5 1 NIL NIL NIL NIL)"#;
        let l = |t: &str| format!("{{{}}}\r\n{t}", t.len());
        let je = |uid: u32, t: &str| {
            format!("* 1 FETCH (UID {uid} RFC822.SIZE {} BODYSTRUCTURE {bau} BODY[]<0> {})\r\n", t.len(), l(t))
        };
        // Der Server hält sich nicht an die Reihenfolge, und die 8 gibt es nicht mehr.
        let (mut s, g) = band(&format!("{}{}a1 OK\r\n", je(9, "A: 9\r\n\r\nneun"), je(7, "A: 7\r\n\r\nsieben")));
        let da = viele(&mut s, &[7, 8, 9]).unwrap();
        assert!(da[0].as_ref().unwrap().0.ends_with(b"sieben") && da[2].as_ref().unwrap().0.ends_with(b"neun"));
        assert!(matches!(da[1], Err(Fehler::Fehlt(_))));
        assert_eq!(String::from_utf8(g.borrow().clone()).unwrap().matches("UID FETCH").count(), 1);
    }

    #[test]
    fn grosse_anhaenge_bleiben_dort() {
        let bau = r#"(("TEXT" "PLAIN" ("CHARSET" "utf-8") NIL NIL "7BIT" 5 1 NIL NIL NIL NIL)("APPLICATION" "PDF" ("NAME" "a.pdf") NIL NIL "BASE64" 7800000 NIL ("ATTACHMENT" ("FILENAME" "a.pdf")) NIL NIL) "MIXED" ("BOUNDARY" "g") NIL NIL NIL)"#;
        let kopf = "From: a@b.example\r\nContent-Type: multipart/mixed; boundary=g\r\n\r\n";
        let eins = "Content-Type: text/plain\r\n\r\n";
        let zwei = "Content-Type: application/pdf; name=a.pdf\r\nContent-Transfer-Encoding: base64\r\n\r\n";
        let l = |t: &str| format!("{{{}}}\r\n{t}", t.len());
        let text = format!(
            "* 1 FETCH (UID 7 RFC822.SIZE 7900000 BODYSTRUCTURE {bau})\r\na1 OK\r\n* 1 FETCH (UID 7 BODY[HEADER] {} BODY[1.MIME] {} BODY[2.MIME] {} BODY[1] {})\r\na2 OK\r\n",
            l(kopf),
            l(eins),
            l(zwei),
            l("Hallo")
        );
        let (mut s, g) = band(&text);
        let (roh, gross) = sparsam(&mut s, 7).unwrap();
        let g = String::from_utf8(g.borrow().clone()).unwrap();
        assert!(!g.contains("BODY.PEEK[2]") && !g.contains("BODY.PEEK[])"), "{g}");
        let b = lesen(&roh, &gross, "x").unwrap();
        assert_eq!(b.inhalt, Inhalt::Text("Hallo".into()));
        assert_eq!((b.anhaenge.len(), b.anhaenge[0].name.as_str(), b.anhaenge[0].byte), (1, "a.pdf", 5_700_000));
    }

    #[test]
    fn klammer_in_der_liste() {
        let bau = |t: &str| {
            let (mut s, _) = band(&format!("* 1 FETCH (BODYSTRUCTURE {t})\r\na1 OK\r\n"));
            aufbau(fetch(&s.tun("X").unwrap()).next().unwrap().zu("BODYSTRUCTURE"), "")
        };
        let text = r#"("text" "plain" NIL NIL NIL "7bit" 5 1 NIL NIL NIL)"#;
        let logo = r#"("image" "png" NIL "<b@x>" NIL "base64" 500 NIL ("inline" NIL) NIL)"#;
        assert!(!bau(text).anhang());
        assert_eq!(bau(text).nr, "1");
        assert!(!bau(&format!("({text}{logo} \"related\")")).anhang());
        let t = bau(&format!(r#"(({text}{logo} "related")("application" "zip" NIL NIL NIL "base64" 9 NIL NIL NIL) "mixed")"#));
        assert!(t.anhang());
        assert_eq!(t.alle().iter().map(|t| t.nr.as_str()).collect::<Vec<_>>(), ["1.1", "1.2", "2"]);
    }
}
