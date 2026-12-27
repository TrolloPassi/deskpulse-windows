//! Öffnet andere Rechner mit `mstsc.exe` und `ssh.exe` von Windows. Keine Shell dazwischen, jedes
//! Argument steht einzeln, und Passwörter kommen darin nie vor.

use deskpulse_kern::fern::{Aufruf, Rechner};
use deskpulse_kern::t;
use std::{
    ffi::OsString,
    fs, io,
    os::windows::{ffi::OsStringExt, process::CommandExt},
    path::{Path, PathBuf},
    process::{Child, Command},
};
use windows::Win32::System::SystemInformation::GetSystemDirectoryW;

/// Ein neues Konsolenfenster, `CREATE_NEW_CONSOLE`.
const NEUE_KONSOLE: u32 = 0x10;

#[derive(Clone, Debug, PartialEq)]
pub struct Start {
    /// Immer mit vollem Pfad, damit kein gleichnamiges Programm drankommt.
    pub programm: PathBuf,
    pub worte: Vec<OsString>,
    pub konsole: bool,
    /// Muss vorher geschrieben sein.
    pub datei: Option<(PathBuf, Vec<u8>)>,
}

fn system32() -> Option<PathBuf> {
    let mut puffer = [0u16; 512];
    // SAFETY: Windows schreibt höchstens so viel, wie der Puffer fasst.
    let n = unsafe { GetSystemDirectoryW(Some(&mut puffer)) } as usize;
    (n > 0 && n < puffer.len()).then(|| OsString::from_wide(&puffer[..n]).into())
}

pub fn rdp_datei(ordner: &Path, nr: u64) -> PathBuf {
    ordner.join("fern").join(format!("{nr}.rdp"))
}

/// Was gestartet würde. Startet und schreibt nichts.
pub fn planen(r: &Rechner, ordner: &Path, system: &Path) -> Result<Start, String> {
    Ok(match r.aufruf()? {
        Aufruf::Rdp(text) => {
            let datei = rdp_datei(ordner, r.nr);
            // So schreibt mstsc seine Dateien selbst: UTF-16 mit Kennung vorne.
            let daten = [0xFEFF].into_iter().chain(text.encode_utf16()).flat_map(u16::to_le_bytes).collect();
            Start {
                programm: system.join("mstsc.exe"),
                worte: vec![datei.clone().into()],
                konsole: false,
                datei: Some((datei, daten)),
            }
        }
        Aufruf::Ssh(worte) => Start {
            programm: system.join("OpenSSH").join("ssh.exe"),
            worte: worte.into_iter().map(OsString::from).collect(),
            konsole: true,
            datei: None,
        },
    })
}

fn befehl(s: &Start) -> Command {
    let mut c = Command::new(&s.programm);
    c.args(&s.worte);
    if s.konsole {
        c.creation_flags(NEUE_KONSOLE);
    }
    c
}

/// Das Fenster von SSH geht mit dem Programm zu, samt Fehlertext. Darum gibt es das Programm zurück, zum Abwarten.
pub fn starten(r: &Rechner, ordner: &Path) -> Result<Option<Child>, String> {
    let system = system32().ok_or(t!("Windows nennt seinen Programmordner nicht."))?;
    let s = planen(r, ordner, &system)?;
    if let Some((datei, daten)) = &s.datei {
        let schreiben = || -> io::Result<()> {
            fs::create_dir_all(datei.parent().unwrap_or(ordner))?;
            fs::write(datei, daten)
        };
        schreiben().map_err(|_| t!("Die Datei für Remotedesktop ließ sich nicht schreiben."))?;
    }
    befehl(&s).spawn().map(|c| s.konsole.then_some(c)).map_err(|e| match (e.kind(), s.konsole) {
        (io::ErrorKind::NotFound, true) => {
            t!("Auf diesem PC fehlt der OpenSSH-Client. Du findest ihn in Windows unter Optionale Features.").into()
        }
        (io::ErrorKind::NotFound, _) => t!("Auf diesem PC fehlt Remotedesktop.").into(),
        _ => t!("Windows hat das Programm nicht gestartet.").into(),
    })
}

/// Wartet, bis SSH zu Ende ist. Ja heißt: Die Verbindung kam nicht zustande oder brach ab. Hat jemand das Fenster
/// geschlossen oder endete der letzte Befehl mit einem Fehler, ist das eine andere Zahl.
pub fn gescheitert(mut ssh: Child) -> bool {
    ssh.wait().is_ok_and(|s| s.code() == Some(255))
}

/// Gehört zum Löschen eines Rechners.
pub fn aufraeumen(ordner: &Path, nr: u64) {
    let _ = fs::remove_file(rdp_datei(ordner, nr));
}

#[cfg(test)]
mod tests {
    use super::*;
    use deskpulse_kern::fern::Art;

    fn r(art: Art, benutzer: &str) -> Rechner {
        Rechner { nr: 7, art, adresse: "buero.firma.example:2200".into(), benutzer: benutzer.into(), ..Default::default() }
    }

    #[test]
    fn ssh() {
        let s = planen(&r(Art::Ssh, "jana"), Path::new(r"C:\Ab lage"), Path::new(r"C:\Windows\System32")).unwrap();
        assert_eq!(s.programm, Path::new(r"C:\Windows\System32\OpenSSH\ssh.exe"));
        assert!(s.konsole && s.datei.is_none());
        let b = befehl(&s);
        assert_eq!(b.get_args().collect::<Vec<_>>(), ["-p", "2200", "-l", "jana", "--", "buero.firma.example"]);
        assert_eq!(b.get_program(), s.programm);
    }

    #[test]
    fn ssh_endet() {
        // Eine Option, die es nicht gibt: Damit endet ssh wie nach jedem eigenen Fehler, ohne Netz und ohne Fenster.
        const OHNE_FENSTER: u32 = 0x0800_0000;
        let ssh = system32().unwrap().join("OpenSSH").join("ssh.exe");
        if ssh.exists() {
            let start = |wort: &str| {
                let aus = || std::process::Stdio::null();
                Command::new(&ssh).arg(wort).creation_flags(OHNE_FENSTER).stdout(aus()).stderr(aus()).spawn().unwrap()
            };
            assert!(gescheitert(start("-oGibtsNicht=x")) && !gescheitert(start("-V")));
        }
    }

    #[test]
    fn rdp() {
        let s = planen(&r(Art::Rdp, r"FIRMA\jörg"), Path::new(r"C:\Ab lage"), Path::new(r"C:\Windows\System32")).unwrap();
        assert_eq!(s.programm, Path::new(r"C:\Windows\System32\mstsc.exe"));
        let (datei, daten) = s.datei.clone().unwrap();
        assert_eq!(befehl(&s).get_args().collect::<Vec<_>>(), [r"C:\Ab lage\fern\7.rdp"]);
        assert_eq!(datei, Path::new(r"C:\Ab lage\fern\7.rdp"));
        assert_eq!(daten[..2], [0xFF, 0xFE]);
        let zeichen: Vec<u16> = daten[2..].chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).collect();
        let text = String::from_utf16(&zeichen).unwrap();
        assert!(text.contains("full address:s:buero.firma.example:2200\r\n") && text.contains("username:s:FIRMA\\jörg\r\n"));
        assert!(!text.to_lowercase().contains("password"));
    }

    #[test]
    fn verdaechtiges_wird_kein_aufruf() {
        for art in [Art::Rdp, Art::Ssh] {
            for b in ["-oProxyCommand=x", "a b", "a\"b", "a\r\nb"] {
                assert!(planen(&r(art, b), Path::new("x"), Path::new("y")).is_err(), "{b:?}");
            }
        }
        assert!(system32().unwrap().is_absolute());
    }
}
