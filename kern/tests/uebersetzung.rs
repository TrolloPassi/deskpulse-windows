//! Jeder Text aus `t!` und `tf!` braucht eine Zeile in `src/en.txt`. Sonst stünde in der englischen App plötzlich Deutsch.

use std::{collections::HashSet, fs, path::Path};

fn dateien(ordner: &Path, aus: &mut Vec<String>) {
    for e in fs::read_dir(ordner).unwrap().map(|e| e.unwrap().path()) {
        if e.is_dir() {
            dateien(&e, aus);
        } else if e.extension().is_some_and(|x| x == "rs") && !e.ends_with("sprache.rs") {
            aus.push(fs::read_to_string(e).unwrap());
        }
    }
}

/// Der Text hinter dem ersten Anführungszeichen, so wie ihn der Compiler liest.
fn literal(quelle: &str) -> String {
    let (mut aus, mut z) = (String::new(), quelle.chars().peekable());
    while let Some(c) = z.next() {
        match c {
            '"' => break,
            '\\' => match z.next() {
                Some('n') => aus.push('\n'),
                Some('r') => aus.push('\r'),
                Some('t') => aus.push('\t'),
                // Umbruch im Code: Die Einrückung danach gehört nicht zum Text.
                Some('\n') => while z.next_if(|c| c.is_whitespace()).is_some() {},
                Some(c) => aus.push(c),
                None => break,
            },
            c => aus.push(c),
        }
    }
    aus
}

#[test]
fn jeder_text_ist_uebersetzt() {
    let wurzel = Path::new(env!("CARGO_MANIFEST_DIR"));
    let tabelle: HashSet<String> =
        include_str!("../src/en.txt").lines().filter_map(|z| z.split_once('\t')).map(|(d, _)| d.replace("\\n", "\n")).collect();
    let mut quellen = vec![];
    for teil in ["src", "../app/src", "../konto/src"] {
        dateien(&wurzel.join(teil), &mut quellen);
    }
    let (mut fehlt, mut zahl) = (vec![], 0);
    for q in quellen.iter().map(|q| q.replace("\r\n", "\n")) {
        for marke in ["t!(", "tf!("] {
            for (i, _) in q.match_indices(marke) {
                // `format!(` und `assert!(` enden auch auf `t!(`.
                if q[..i].ends_with(|c: char| c.is_alphanumeric() || c == '_') {
                    continue;
                }
                let Some(rest) = q[i + marke.len()..].trim_start().strip_prefix('"') else { continue };
                let text = literal(rest);
                zahl += 1;
                if !tabelle.contains(&text) {
                    fehlt.push(text);
                }
            }
        }
    }
    assert!(zahl > 1000, "Nur {zahl} Texte gefunden, da stimmt die Suche nicht.");
    fehlt.sort();
    fehlt.dedup();
    assert!(fehlt.is_empty(), "Ohne Zeile in kern/src/en.txt:\n{}", fehlt.join("\n"));
}

/// Was der Server liest oder schreibt, heißt in jeder Sprache gleich.
#[test]
fn feldnamen_bleiben_wie_sie_sind() {
    let mut quellen = vec![];
    dateien(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../konto/src"), &mut quellen);
    let mut zahl = 0;
    for q in &quellen {
        for ruf in [".wert(&[", ".weg(&[", ".attribut(", ".kind("] {
            for (i, _) in q.match_indices(ruf) {
                let rest = &q[i + ruf.len()..];
                let innen = &rest[..rest.find([']', '\n']).unwrap_or(rest.len())];
                let innen = innen.split_once(ruf.ends_with('(').then_some(")").unwrap_or("]")).map_or(innen, |(a, _)| a);
                zahl += 1;
                assert!(!innen.contains("t!("), "Ein übersetztes Wort als Feldname: {ruf}{innen}");
            }
        }
    }
    assert!(zahl > 100, "Nur {zahl} Stellen gefunden, da stimmt die Suche nicht.");
}
