//! Macht aus `design/tokens.json` Rust-Werte. Nichts davon wird abgeschrieben.

use serde_json::{Map, Value};
use std::{env, fmt::Write, fs, path::Path};

fn klein(name: &str) -> String {
    name.chars().fold(String::new(), |mut s, c| {
        if c.is_uppercase() {
            s.push('_');
        }
        s.extend(c.to_lowercase());
        s
    })
}

/// Packt `symbol.ico` so ein, wie es der Linker haben will. Das ist der Weg, der auch ohne `rc.exe` geht.
/// GPUI nimmt das Symbol mit der Nummer 1 für das Fenster, der Explorer das erste.
fn symbol() {
    println!("cargo:rerun-if-changed=symbol.ico");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let ico = fs::read("symbol.ico").expect("symbol.ico fehlt");
    let zahl = |ab: usize| u32::from_le_bytes(ico[ab..ab + 4].try_into().unwrap()) as usize;
    let anzahl = u16::from_le_bytes([ico[4], ico[5]]);
    let mut res = vec![];
    let mut dazu = |art: u16, nummer: u16, daten: &[u8]| {
        res.extend((daten.len() as u32).to_le_bytes());
        res.extend(32u32.to_le_bytes());
        let (merkmale, sprache) = if art == 0 { (0, 0) } else { (0x1010, 0x0407) };
        for n in [0xFFFF, art, 0xFFFF, nummer, 0, 0, merkmale, sprache, 0, 0, 0, 0] {
            res.extend(n.to_le_bytes());
        }
        res.extend(daten);
        res.resize(res.len().next_multiple_of(4), 0);
    };
    // Jede solche Datei beginnt mit einem leeren Eintrag.
    dazu(0, 0, &[]);
    let mut gruppe = ico[..6].to_vec();
    for i in 1..=anzahl {
        let e = 6 + 16 * (i as usize - 1);
        dazu(3, i, &ico[zahl(e + 12)..][..zahl(e + 8)]);
        gruppe.extend(&ico[e..e + 12]);
        gruppe.extend(i.to_le_bytes());
    }
    dazu(14, 1, &gruppe);
    let ziel = Path::new(&env::var("OUT_DIR").unwrap()).join("symbol.res");
    fs::write(&ziel, res).unwrap();
    println!("cargo:rustc-link-arg-bins={}", ziel.display());
}

fn main() {
    symbol();
    // Die Bibliotheken von Windows kommen nur aus System32. Eine untergeschobene neben der App lädt niemand.
    println!("cargo:rustc-link-arg-bins=/DEPENDENTLOADFLAG:0x800");
    // Der Prozessor merkt sich Rücksprünge selbst (CET). Wer sie im Speicher verbiegt, beendet nur die App.
    println!("cargo:rustc-link-arg-bins=/CETCOMPAT");
    // Windows gibt dem ersten Faden sonst 1 MB. GPUI zeichnet tief verschachtelt, und Virenscanner legen sich mit in den
    // Stapel. Zed nimmt darum auch 8 MB. Belegt wird nur, was wirklich gebraucht wird.
    println!("cargo:rustc-link-arg-bins=/STACK:8388608");
    let datei = Path::new(&env::var("CARGO_MANIFEST_DIR").unwrap()).join("../design/tokens.json");
    println!("cargo:rerun-if-changed={}", datei.display());
    println!("cargo:rerun-if-changed=build.rs");
    let t: Value = serde_json::from_slice(&fs::read(&datei).expect("tokens.json fehlt")).expect("tokens.json ist kaputt");
    let teil = |name: &str| -> Map<String, Value> { t[name].as_object().unwrap_or_else(|| panic!("{name} fehlt")).clone() };
    let zahl = |v: &Value| v.as_f64().expect("Zahl erwartet");
    let mut o = String::new();

    let farben = teil("color");
    writeln!(o, "#[derive(Clone, Copy, Debug)]\npub struct Farbwerte {{").unwrap();
    for name in farben.keys() {
        writeln!(o, "    pub {}: u32,", klein(name)).unwrap();
    }
    writeln!(o, "}}").unwrap();
    for (konstante, art) in [("HELL", "light"), ("DUNKEL", "dark")] {
        writeln!(o, "pub const {konstante}: Farbwerte = Farbwerte {{").unwrap();
        for (name, f) in &farben {
            writeln!(o, "    {}: 0x{},", klein(name), f[art].as_str().expect("Farbe").trim_start_matches('#')).unwrap();
        }
        writeln!(o, "}};").unwrap();
    }

    for (vorsatz, name) in [("ECKE", "radius"), ("ABSTAND", "space")] {
        for (k, v) in &teil(name) {
            writeln!(o, "pub const {vorsatz}_{}: f32 = {:?};", klein(k).to_uppercase(), zahl(v)).unwrap();
        }
    }
    for (k, v) in &teil("type") {
        let d = &v["desktop"];
        writeln!(
            o,
            "pub const SCHRIFT_{}: Schrift = Schrift {{ groesse: {:?}, zeile: {:?}, staerke: {:?}, breit: {} }};",
            klein(k).to_uppercase(),
            zahl(&d["size"]),
            zahl(&d["line"]),
            zahl(&v["weight"]),
            v["wide"]
        )
        .unwrap();
    }
    for (k, v) in &teil("spring") {
        writeln!(
            o,
            "pub const FEDER_{}: Feder = Feder {{ steife: {:?}, daempfung: {:?}, ms: {} }};",
            klein(k).to_uppercase(),
            zahl(&v["stiffness"]),
            zahl(&v["damping"]),
            v["ms"]
        )
        .unwrap();
    }

    let g = &t["glyph"];
    writeln!(o, "pub const SYMBOLE: &[(&str, &str)] = &[").unwrap();
    for (name, pfad) in g["paths"].as_object().expect("Symbole") {
        for (zusatz, breite) in [("", &g["stroke"]), ("-aktiv", &g["strokeActive"])] {
            let svg = format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {r} {r}" fill="none" stroke="black" stroke-width="{breite}" stroke-linecap="round" stroke-linejoin="round"><path d="{}"/></svg>"#,
                pfad.as_str().expect("Pfad"),
                r = g["grid"]
            );
            writeln!(o, "    ({:?}, {svg:?}),", format!("{name}{zusatz}")).unwrap();
        }
    }
    writeln!(o, "];").unwrap();
    fs::write(Path::new(&env::var("OUT_DIR").unwrap()).join("werte.rs"), o).unwrap();
}
