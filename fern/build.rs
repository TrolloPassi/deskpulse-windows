//! Bindet FreeRDP ein, wenn `werkzeug/freerdp.py` es gebaut hat. Ohne baut die App trotzdem und öffnet
//! Remotedesktop dann mit dem Programm von Windows.

use std::{env, fs, path::PathBuf};

fn main() {
    println!("cargo:rustc-check-cfg=cfg(mit_rdp)");
    println!("cargo:rerun-if-env-changed=DESKPULSE_FREERDP");
    println!("cargo:rerun-if-changed=bruecke");
    let hier = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let ort = env::var_os("DESKPULSE_FREERDP").map_or_else(|| hier.join("../target/freerdp/fertig"), PathBuf::from);
    let (lib, include) = (ort.join("lib"), ort.join("include"));
    println!("cargo:rerun-if-changed={}", lib.display());
    if !lib.join("libssl.lib").exists() || !include.join("freerdp3").exists() {
        println!("cargo:warning=Ohne FreeRDP gebaut, siehe werkzeug/freerdp.py. Remotedesktop öffnet das Programm von Windows.");
        return;
    }
    println!("cargo:rustc-cfg=mit_rdp");
    cc::Build::new()
        .file("bruecke/deskrdp.c")
        .include("bruecke")
        .include(&include)
        .include(include.join("freerdp3"))
        .include(include.join("winpr3"))
        .flag("/utf-8")
        .flag("/std:c11")
        // Derselbe Schutz wie für FreeRDP und OpenSSL in `werkzeug/freerdp.py`.
        .flag("/guard:cf")
        .flag("/guard:ehcont")
        .flag("/Qspectre")
        .warnings(false)
        .compile("deskrdp");
    println!("cargo:rustc-link-search=native={}", lib.display());
    println!("cargo:rustc-link-search=native={}", lib.join("freerdp3").display());
    // Alles, was FreeRDP abgelegt hat, dazu OpenSSL.
    let mut namen: Vec<String> = [lib.clone(), lib.join("freerdp3")]
        .iter()
        .filter_map(|o| fs::read_dir(o).ok())
        .flatten()
        .filter_map(|e| e.ok()?.path().file_name()?.to_str()?.strip_suffix(".lib").map(String::from))
        .collect();
    // Wer andere braucht, steht vor ihnen.
    namen.sort_by_key(|n| ["client", "freerdp", "winpr", "libssl", "libcrypto"].iter().rposition(|t| n.contains(t)));
    for n in namen {
        // Nicht in die Rust-Bibliothek kopieren, das wären 200 MB je Bau.
        println!("cargo:rustc-link-lib=static:-bundle={n}");
    }
    for n in "ws2_32 crypt32 rpcrt4 winmm shlwapi ntdsapi credui secur32 bcrypt ncrypt userenv dbghelp version iphlpapi ole32 oleaut32 uuid strmiids mfuuid \
              setupapi avrt gdi32 user32 advapi32 shell32 dnsapi netapi32 wtsapi32"
        .split_whitespace()
    {
        println!("cargo:rustc-link-lib={n}");
    }
}
