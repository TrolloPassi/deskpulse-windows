//! Schreibt das Protokoll für Fehlermeldungen. Es bleibt auf diesem PC, bis jemand es selbst verschickt.

use crate::system;
use deskpulse_kern::{
    datum::Datum,
    protokoll::{self as kern, Dazu},
};
use deskpulse_konto::{Fehler, zeit};
use std::{io::Write as _, path::PathBuf, sync::Mutex};

/// Wohin es geht. Nichts, solange es aus ist.
static ORDNER: Mutex<Option<PathBuf>> = Mutex::new(None);

pub fn platz() -> Option<PathBuf> {
    Some(system::ordner()?.join("protokoll"))
}

fn jetzt() -> (Datum, u32) {
    let j = zeit::jetzt(zeit::windows_zone);
    let s = std::time::UNIX_EPOCH.elapsed().map_or(0, |d| d.as_secs() % 60);
    (j.tag, u32::from(j.minute) * 60 + s as u32)
}

fn dateien(ordner: &PathBuf) -> Vec<PathBuf> {
    let mut l: Vec<_> = std::fs::read_dir(ordner).into_iter().flatten().flatten().map(|e| e.path()).collect();
    l.retain(|p| p.extension().is_some_and(|e| e == "txt"));
    l.sort();
    l
}

/// Schaltet es an oder aus. Aus heißt auch: Was da war, ist weg.
pub fn schalten(ordner: Option<PathBuf>, an: bool) {
    if let Some(o) = &ordner {
        let heute = jetzt().0;
        for p in dateien(o) {
            let name = p.file_name().unwrap_or_default().to_string_lossy();
            if !an || kern::abgelaufen(&name, heute) {
                let _ = std::fs::remove_file(&p);
            }
        }
    }
    if let Ok(mut z) = ORDNER.lock() {
        *z = ordner.filter(|_| an);
    }
}

/// Läuft die App tagelang, wird auch dabei Altes weggeworfen.
pub fn aufraeumen() {
    let Some(o) = ORDNER.lock().ok().and_then(|o| o.clone()) else { return };
    let heute = jetzt().0;
    for p in dateien(&o) {
        if kern::abgelaufen(&p.file_name().unwrap_or_default().to_string_lossy(), heute) {
            let _ = std::fs::remove_file(&p);
        }
    }
}

/// Auch ein Absturz kommt hinein, aber nur die Stelle. In der Meldung dazu könnte ein Stück Text stehen.
pub fn abstuerze() {
    let vorher = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |i| {
        // Der Name der Datei gehört zum Programm, die Bindung daran kennt `Location` nur nicht.
        let stelle = i.location().map(|l| Dazu::stelle(String::leak(l.file().to_string()), l.line()));
        schreiben("App", "Absturz", stelle);
        vorher(i);
    }));
}

fn schreiben(bereich: &'static str, was: &'static str, dazu: Option<Dazu>) {
    if crate::draussen::gesperrt() {
        // Die virtuellen Nutzer zeigen damit, wie weit sie kommen.
        return crate::mess::zeile(format!("> {bereich}: {was}"));
    }
    // `try_lock`: Ein Absturz mitten im Schreiben darf hier nicht hängen bleiben.
    let Ok(z) = ORDNER.try_lock().or_else(|_| {
        std::thread::sleep(std::time::Duration::from_millis(5));
        ORDNER.try_lock()
    }) else {
        return;
    };
    let Some(o) = z.as_ref() else { return };
    let (tag, sekunde) = jetzt();
    let text = kern::zeile(tag, sekunde, bereich, was, dazu.as_ref());
    // Klappt es nicht, läuft die App trotzdem weiter.
    let _ = std::fs::create_dir_all(o);
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(o.join(kern::dateiname(tag))) {
        let _ = writeln!(f, "{text}");
    }
}

pub fn notiz(bereich: &'static str, was: &'static str) {
    schreiben(bereich, was, None);
}

pub fn anzahl(bereich: &'static str, was: &'static str, n: usize) {
    schreiben(bereich, was, Some(Dazu::zahl(n)));
}

/// Etwas ging nicht, ohne dass es ein Fehler vom Server ist.
pub fn schlug_fehl(bereich: &'static str, was: &'static str) {
    schreiben(bereich, was, Some(Dazu::wort("fehlgeschlagen")));
}

pub fn fehler(bereich: &'static str, was: &'static str, f: &Fehler) {
    let (art, kuerzel) = match f {
        Fehler::Netz(_) => ("keine Verbindung", ""),
        Fehler::Unsicher(_) => ("nicht sicher", ""),
        Fehler::Anmeldung => ("Anmeldung abgelehnt", ""),
        Fehler::Fehlt(_) => ("geht hier nicht", ""),
        Fehler::Antwort(_) => ("unerwartete Antwort", ""),
        Fehler::Abgelehnt(k, _) => ("abgelehnt", k.as_str()),
    };
    schreiben(bereich, was, Some(Dazu::fehler(art, kuerzel)));
}

/// Alles, was noch da ist, das Neueste zuletzt.
pub fn lesen() -> String {
    let ordner = ORDNER.lock().ok().and_then(|o| o.clone());
    let texte = ordner.map_or(vec![], |o| dateien(&o)).into_iter().filter_map(|p| std::fs::read_to_string(p).ok());
    texte.collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schreiben_lesen_und_wegwerfen() {
        let o = std::env::temp_dir().join(format!("deskpulse-protokoll-{}", std::process::id()));
        std::fs::create_dir_all(&o).unwrap();
        std::fs::write(o.join("2020-01-01.txt"), "alt\n").unwrap();
        std::fs::write(o.join("fremd.txt"), "").unwrap();
        schalten(Some(o.clone()), true);
        assert!(!o.join("2020-01-01.txt").exists() && o.join("fremd.txt").exists());
        anzahl("Mails", "Löschen", 2);
        fehler("Mails", "Löschen", &Fehler::Abgelehnt("ErrorAccessDenied".into(), "Postfach von Jana Weber".into()));
        fehler("Mails", "Laden", &Fehler::Netz("mail.firma.example".into()));
        let t = lesen();
        assert!(t.contains("Mails: Löschen (2)\n") && t.contains("(abgelehnt, ErrorAccessDenied)"), "{t}");
        assert!(!t.contains("Jana") && !t.contains("firma"), "{t}");
        schalten(Some(o.clone()), false);
        notiz("Mails", "Neu");
        assert!(lesen().is_empty() && dateien(&o).is_empty());
        std::fs::remove_dir_all(o).unwrap();
    }
}
