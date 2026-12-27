//! Anhänge aus Tickets auf die Platte legen. Sie kommen von Fremden, darum bekommt jede Datei einen
//! harmlosen Namen und den Vermerk „aus dem Internet“, und Programme öffnet die App nie.

use deskpulse_kern::{t, tf};
use std::{
    fs,
    io::{self, Write as _},
    path::{Path, PathBuf},
};

fn endung(name: &str) -> String {
    name.rsplit_once('.').map_or(String::new(), |(_, e)| e.trim().to_lowercase())
}

/// Darf die App diese Datei öffnen? Ohne Endung weiß niemand, was es ist.
pub fn riskant(name: &str) -> bool {
    // Auf der Platte heißt sie vielleicht anders als in Zammad. Beides muss harmlos sein.
    deskpulse_kern::datei::ausfuehrbar(name) || deskpulse_kern::datei::ausfuehrbar(&saubern(name))
}

/// Die Art der Datei in höchstens vier Buchstaben, für das kleine Schild davor.
pub fn art(name: &str) -> String {
    let e: String = endung(&saubern(name)).chars().filter(|c| c.is_alphanumeric()).take(4).collect();
    if e.is_empty() { "?".into() } else { e.to_uppercase() }
}

/// Ein Name, der unter Windows geht und nirgendwo anders hinzeigt.
pub fn saubern(name: &str) -> String {
    // Unsichtbares und Zeichen, die die Schreibrichtung drehen: Aus „gpj.exe“ würde sonst „exe.jpg“.
    let name = deskpulse_kern::text::zeigbar(name);
    let name = name.rsplit(['/', '\\']).next().unwrap_or("");
    let name: String = name.chars().map(|c| if "<>:\"|?*".contains(c) { '_' } else { c }).collect();
    let name = name.trim_matches([' ', '.']);
    let (stamm, ende) = match name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() && e.chars().count() <= 20 => (s.trim_end_matches([' ', '.']), Some(e.trim())),
        _ => (name, None),
    };
    let mut stamm: String = stamm.chars().take(100).collect();
    // Diese Namen meinen unter Windows Geräte, auch mit Endung.
    let vorne = stamm.split('.').next().unwrap_or("").trim().to_uppercase();
    let geraet = ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"].contains(&vorne.as_str())
        || vorne.strip_prefix("COM").or(vorne.strip_prefix("LPT")).is_some_and(|r| r.chars().count() == 1);
    if geraet || stamm.is_empty() {
        stamm = tf!("Anhang {stamm}"; stamm).trim().into();
    }
    match ende {
        Some(e) if !e.is_empty() => format!("{stamm}.{e}"),
        _ => stamm,
    }
}

/// Legt die Datei in den Ordner. Gibt es dort schon eine andere mit dem Namen, bekommt sie eine Nummer.
pub fn ablegen(ordner: &Path, name: &str, daten: &[u8]) -> io::Result<PathBuf> {
    fs::create_dir_all(ordner)?;
    let name = saubern(name);
    let (stamm, ende) = name.rsplit_once('.').map_or((name.as_str(), String::new()), |(s, e)| (s, format!(".{e}")));
    for i in 1..1_000 {
        let pfad = ordner.join(if i == 1 { name.clone() } else { format!("{stamm} ({i}){ende}") });
        match fs::OpenOptions::new().write(true).create_new(true).open(&pfad) {
            Ok(datei) => return fuellen(datei, &pfad, daten).map(|()| pfad),
            // Dieselbe Datei noch einmal geöffnet: Die von vorhin genügt.
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                if fs::metadata(&pfad).is_ok_and(|m| m.is_file() && m.len() == daten.len() as u64)
                    && fs::read(&pfad).is_ok_and(|da| da == daten)
                {
                    return vermerken(&pfad).map(|()| pfad);
                }
            }
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::other(t!("zu viele Dateien mit diesem Namen")))
}

/// Speichert dorthin, wo jemand es im Fenster von Windows gewählt hat. Das Fenster hat schon gefragt, ob es ersetzen soll.
pub fn speichern(pfad: &Path, daten: &[u8]) -> io::Result<()> {
    fuellen(fs::File::create(pfad)?, pfad, daten)
}

fn fuellen(mut datei: fs::File, pfad: &Path, daten: &[u8]) -> io::Result<()> {
    let r = datei.write_all(daten);
    drop(datei);
    let r = r.and_then(|()| vermerken(pfad));
    if r.is_err() {
        // Ohne den Vermerk würde Windows ihr vertrauen.
        let _ = fs::remove_file(pfad);
    }
    r
}

/// „Aus dem Internet“, so wie es auch Browser vermerken. Word öffnet sie dann geschützt, Windows warnt.
fn vermerken(pfad: &Path) -> io::Result<()> {
    let mut strom = pfad.as_os_str().to_owned();
    strom.push(":Zone.Identifier");
    fs::write(strom, "[ZoneTransfer]\r\nZoneId=3\r\n")
}

pub fn ordner() -> Option<PathBuf> {
    Some(crate::system::ordner()?.join("anhaenge"))
}

#[cfg(test)]
mod tests {
    use super::{ablegen, art, riskant, saubern, speichern};
    use std::fs;

    #[test]
    fn namen() {
        for (roh, gut) in [
            ("Plan.pdf", "Plan.pdf"),
            ("..\\..\\Windows\\x.dll", "x.dll"),
            ("/etc/passwd", "passwd"),
            ("C:evil.txt", "C_evil.txt"),
            ("a.txt:strom.exe", "a.txt_strom.exe"),
            ("Rechnung\u{202E}fdp.exe", "Rechnungfdp.exe"),
            ("bild.exe. . ", "bild.exe"),
            ("bild.exe .", "bild.exe"),
            ("con.txt", "Anhang con.txt"),
            ("NUL", "Anhang NUL"),
            ("com1.tar.gz", "Anhang com1.tar.gz"),
            ("computer.txt", "computer.txt"),
            ("...", "Anhang"),
            ("", "Anhang"),
            ("a\r\nb?.csv", "a b_.csv"),
            ("Grüße 🌿.txt", "Grüße 🌿.txt"),
        ] {
            assert_eq!(saubern(roh), gut, "{roh:?}");
        }
        let lang = saubern(&format!("{}.pdf", "ü".repeat(400)));
        assert_eq!((lang.chars().count(), lang.ends_with(".pdf")), (104, true));
    }

    #[test]
    fn programme() {
        for n in [
            "x.exe",
            "Rechnung.pdf.EXE",
            "a.js",
            "b.vbs. ",
            "c.lnk",
            "d.hta",
            "e.msi",
            "f.ps1",
            "g.scr",
            "h.iso",
            "ohne",
            "x.bat\u{200B}",
        ] {
            assert!(riskant(n), "{n}");
        }
        // Lange Namen kürzt die App. Auch danach darf kein Programm herauskommen.
        for n in [
            format!("{}.exe.{}", "A".repeat(96), "b".repeat(21)),
            format!("{}.settingcontent-ms", "A".repeat(105)),
            format!("{}.searchconnector-ms", "A".repeat(119)),
        ] {
            assert!(riskant(&n) && riskant(&saubern(&n)), "{n}");
        }
        for n in ["Plan.pdf", "a.docx", "b.PNG", "c.txt", "d.zip", "e.xlsx", "exe.pdf"] {
            assert!(!riskant(n), "{n}");
        }
        assert_eq!((art("Plan.pdf"), art("ohne"), art("x.settingcontent-ms")), ("PDF".into(), "?".into(), "SETT".into()));
    }

    #[test]
    fn auf_die_platte() {
        let o = std::env::temp_dir().join(format!("deskpulse-anhang-{}", std::process::id()));
        let a = ablegen(&o, "../a.txt", b"eins").unwrap();
        assert_eq!(a, o.join("a.txt"));
        assert_eq!(ablegen(&o, "a.txt", b"eins").unwrap(), a);
        let b = ablegen(&o, "a.txt", b"zwei").unwrap();
        assert_eq!(b, o.join("a (2).txt"));
        assert_eq!((fs::read(&a).unwrap(), fs::read(&b).unwrap()), (b"eins".to_vec(), b"zwei".to_vec()));
        let vermerk = |p: &std::path::Path| fs::read_to_string(format!("{}:Zone.Identifier", p.display())).unwrap();
        assert!(vermerk(&b).contains("ZoneId=3"));
        speichern(&a, b"neu").unwrap();
        assert!(fs::read(&a).unwrap() == b"neu" && vermerk(&a).contains("ZoneId=3"));
        fs::remove_dir_all(o).unwrap();
    }
}
