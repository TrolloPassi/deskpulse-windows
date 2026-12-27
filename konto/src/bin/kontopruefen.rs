//! Prüft in der Konsole, ob die App mit einem echten Server sprechen kann.
//! Liest nur. Merkt sich nichts und schreibt keine Datei.

use deskpulse_kern::mail::{Art, Inhalt};
use deskpulse_konto::{
    Fehler, Raum, Server,
    ews::{Ews, raum_von_hand},
    finden,
    jmap::Jmap,
    netz::{Adresse, Anmeldung, Geheim, WinHttp, leeren},
    zeit::{Zeit, heute, windows_zone},
};
use std::io::{self, IsTerminal, Write};
use windows::Win32::System::Console::*;

/// Was vom Server kommt, darf im Fenster nichts auslösen, nur dastehen.
fn rein(s: &str, laenge: usize) -> String {
    let s: String = s.chars().filter(|c| !c.is_control()).collect();
    if s.chars().count() <= laenge { s } else { s.chars().take(laenge - 1).chain(['…']).collect() }
}

fn zeile(frage: &str) -> io::Result<String> {
    print!("{frage}");
    io::stdout().flush()?;
    let mut s = String::new();
    if io::stdin().read_line(&mut s)? == 0 {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    Ok(s.trim().to_string())
}

/// Liest das Passwort, ohne es anzuzeigen.
fn passwort() -> io::Result<Geheim> {
    if !io::stdin().is_terminal() {
        return Ok(Geheim::neu(zeile("")?.encode_utf16().collect()));
    }
    print!("Passwort (wird nicht angezeigt): ");
    io::stdout().flush()?;
    let mut puffer = [0u16; 512];
    let mut n = 0;
    // SAFETY: Der Griff gehört zu dieser Konsole, der Puffer ist so lang wie angegeben.
    unsafe {
        let ein = GetStdHandle(STD_INPUT_HANDLE)?;
        let mut alt = CONSOLE_MODE::default();
        GetConsoleMode(ein, &mut alt)?;
        SetConsoleMode(ein, (alt & !ENABLE_ECHO_INPUT) | ENABLE_LINE_INPUT | ENABLE_PROCESSED_INPUT)?;
        let r = ReadConsoleW(ein, puffer.as_mut_ptr().cast(), puffer.len() as u32, &mut n, None);
        SetConsoleMode(ein, alt)?;
        println!();
        r?;
    }
    let ende = puffer[..n as usize].iter().position(|c| *c == 13 || *c == 10).unwrap_or(n as usize);
    let g = Geheim::neu(puffer[..ende].to_vec());
    leeren(&mut puffer);
    Ok(g)
}

/// Ergebnis ohne Namen und Inhalte, damit man es weitergeben kann.
struct Bericht(Vec<String>);

impl Bericht {
    /// Gibt den Wert weiter und schreibt auf, wie es lief.
    fn schritt<T>(&mut self, name: &str, r: Result<T, Fehler>, kurz: impl Fn(&T) -> String) -> Option<T> {
        println!("\n{name}");
        match r {
            Ok(t) => {
                self.0.push(format!("  ok      {name}: {}", kurz(&t)));
                Some(t)
            }
            Err(f) => {
                println!("  {}", rein(&f.text(), 300));
                // Was der Server wörtlich schrieb, könnte Namen enthalten.
                let grund = match &f {
                    Fehler::Abgelehnt(kuerzel, _) => format!("Der Server lehnt ab: {}", rein(kuerzel, 60)),
                    Fehler::Unsicher(_) => "Nicht sicher".into(),
                    f => f.text(),
                };
                self.0.push(format!("  FEHLER  {name}: {grund}"));
                None
            }
        }
    }
}

fn pruefen(s: &mut dyn Server, b: &mut Bericht, exchange: bool) -> io::Result<()> {
    let tag = heute(windows_zone);
    let bis = tag + 14;

    let Some(ordner) = b.schritt("Ordner", s.ordner(), |o| format!("{} Stück", o.len())) else {
        return Ok(());
    };
    println!("  {}", s.version());
    b.0.insert(0, format!("  {}", s.version()));
    for o in ordner.iter().take(40) {
        println!("  {}{}  ({} Mails, {} ungelesen)", "  ".repeat(o.tiefe), rein(&o.name, 50), o.gesamt, o.ungelesen);
    }

    if let Some(ein) = ordner.iter().find(|o| o.art == Art::Eingang) {
        let mails = b.schritt("Die neuesten Mails", s.mails(&ein.id, 0, 10).map(|s| s.mails), |m| format!("{} Stück", m.len()));
        for m in mails.iter().flatten() {
            let punkt = if m.gelesen { ' ' } else { '•' };
            println!("  {punkt} {}  {:<24}  {}", m.eingang.text(), rein(&m.von, 24), rein(&m.betreff, 60));
        }
        if let Some(m) = mails.as_ref().and_then(|m| m.first()) {
            let brief = b.schritt("Eine Mail öffnen", s.mail(&m.id), |m| {
                let (art, n) = match &m.inhalt {
                    Inhalt::Html(t) => ("HTML", t.len()),
                    Inhalt::Text(t) => ("Text", t.len()),
                    Inhalt::Fehlt | Inhalt::Fehler(_) => ("nichts", 0),
                };
                format!("{art}, {n} Zeichen, {} Anhänge", m.anhaenge.len())
            });
            if brief.is_some() {
                println!("  Geht. Sie bleibt ungelesen, wenn sie es war.");
            }
        }
    }

    let termine = b.schritt("Termine der nächsten 14 Tage", s.termine(tag, bis), |t| format!("{} Stück", t.len()));
    for t in termine.iter().flatten().take(30) {
        let wann = if t.ganztags {
            format!("{}  ganztags     ", &t.von.text()[..6])
        } else {
            format!("{} – {}", t.von.text(), &t.bis.text()[7..])
        };
        println!("  {wann}  {}  {}", rein(&t.titel, 50), rein(&t.ort, 30));
    }

    // Ein Buchstabe reicht zum Prüfen, zurück kommen höchstens fünfzig.
    b.schritt("Adressbuch", s.personen("a"), |p| format!("{} Treffer für „a“", p.len()));

    let mut raeume = b.schritt("Räume", s.raeume(), |r| format!("{} Stück", r.len())).unwrap_or_default();
    if raeume.is_empty() && exchange {
        let a = zeile("  Mailadresse eines Raums, sonst nur Enter: ")?;
        if !a.is_empty() {
            raeume.push(raum_von_hand(&a));
        }
    }
    for (i, r) in raeume.iter().take(5).enumerate() {
        belegung(s, b, r, i, (tag, bis));
    }
    if let Some(wache) = s.wache() {
        // Nur bis die Verbindung steht. Der Faden endet mit dem Programm.
        let (hin, her) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            wache(&mut |m| {
                let _ = hin.send(m);
                false
            })
        });
        let da = her.recv_timeout(std::time::Duration::from_secs(20));
        let da = da.map_err(|_| Fehler::Netz("Der Server meldet sich nicht.".into()));
        b.schritt("Sofort-Meldungen", da, |_| "Verbindung steht".into());
    }
    Ok(())
}

fn belegung(
    s: &mut dyn Server,
    b: &mut Bericht,
    r: &Raum,
    i: usize,
    (von, bis): (deskpulse_kern::datum::Datum, deskpulse_kern::datum::Datum),
) {
    let Some(l) = b.schritt(&format!("Raum {}", i + 1), s.belegt(r, von, bis), |l| {
        format!("{} mal belegt, {} mit Titel", l.len(), l.iter().filter(|(_, t)| !t.is_empty()).count())
    }) else {
        return;
    };
    println!("  {}: {}", rein(&r.name, 50), if l.is_empty() { "frei" } else { "belegt" });
    for ((a, z), _) in l.iter().take(10) {
        let ende: Zeit = *z;
        println!("    {} – {}", a.text(), ende.text());
    }
}

fn los() -> io::Result<()> {
    println!("DeskPulse Kontoprüfung");
    println!("Liest nur. Sendet keine Mail, ändert nichts, speichert nichts.\n");
    let exchange = match zeile("Nur Enter = Exchange selbst finden, 1 = Exchange, 2 = JMAP: ")?.as_str() {
        "" => {
            let mut b = Bericht(Vec::new());
            match finden::exchange(windows_zone) {
                Ok((mut s, ich)) => {
                    println!("\nPostfach: {} <{}>", rein(&ich.name, 60), rein(&ich.adresse, 80));
                    b.0.push("  ok      Server selbst gefunden".into());
                    pruefen(&mut s, &mut b, true)?;
                    let heute = deskpulse_konto::zeit::heute(windows_zone);
                    b.schritt("Eigene Zeiten, wie andere sie sehen", s.zeiten(&ich.adresse, heute, heute + 14), |z| {
                        format!("{} Stück", z.len())
                    });
                }
                Err(f) => {
                    b.schritt("Server finden", Err::<(), _>(f), |()| String::new());
                }
            }
            return zeigen(&b, "Exchange, selbst gefunden");
        }
        "1" => true,
        "2" => false,
        _ => {
            println!("Bitte 1, 2 oder nur Enter.");
            return Ok(());
        }
    };
    let ziel = match Adresse::lesen(&zeile("Server, zum Beispiel mail.firma.de: ")?) {
        Ok(z) => z,
        Err(f) => {
            println!("{}", f.text());
            return Ok(());
        }
    };
    let name = zeile("Benutzername, nur Enter nimmt deine Windows-Anmeldung: ")?;
    let wer = if name.is_empty() { Anmeldung::Windows } else { Anmeldung::Name(name, passwort()?) };

    let mut b = Bericht(Vec::new());
    let server: Result<Box<dyn Server>, Fehler> = WinHttp::neu(&ziel, wer).and_then(|w| {
        Ok(if exchange {
            Box::new(Ews::neu(Box::new(w), &ziel.pfad, windows_zone)) as Box<dyn Server>
        } else {
            Box::new(Jmap::neu(Box::new(w), &ziel, windows_zone)?)
        })
    });
    match server {
        Ok(mut s) => pruefen(&mut *s, &mut b, exchange)?,
        Err(f) => {
            b.schritt("Verbindung", Err::<(), _>(f), |()| String::new());
        }
    }
    zeigen(&b, if exchange { "Exchange (EWS)" } else { "JMAP" })
}

fn zeigen(b: &Bericht, womit: &str) -> io::Result<()> {
    println!("\n──── Ohne Namen und Inhalte, das kannst du weitergeben ────\n  {womit}");
    b.0.iter().for_each(|z| println!("{z}"));
    Ok(())
}

fn main() {
    if let Err(e) = los() {
        println!("\nAbgebrochen: {e}");
    }
    // Nach einem Doppelklick wäre das Fenster sonst sofort zu.
    if io::stdin().is_terminal() {
        let _ = zeile("\nEnter schließt das Fenster. ");
    }
}
