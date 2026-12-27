//! Kleine Dateien: Größe und Platz des Fensters, Listen.

use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    fs,
    io::{self, Write as _},
    path::{Path, PathBuf},
    sync::Mutex,
};

/// Diese Dateien gibt es, sie ließen sich aber nicht öffnen. Wer sie jetzt schriebe, ersetzte Echtes durch Leeres.
static VERSCHLOSSEN: Mutex<Vec<PathBuf>> = Mutex::new(vec![]);

/// Erst daneben schreiben, dann tauschen: Ein Absturz hinterlässt keine halbe Datei.
pub(crate) fn tauschen(datei: &Path, inhalt: &[u8]) -> io::Result<()> {
    if VERSCHLOSSEN.lock().is_ok_and(|v| v.iter().any(|d| d == datei)) {
        return Err(io::Error::other("ließ sich beim Start nicht lesen"));
    }
    if let Some(ordner) = datei.parent() {
        fs::create_dir_all(ordner)?;
    }
    let neu = datei.with_extension("neu");
    let mut f = fs::File::create(&neu)?;
    f.write_all(inhalt)?;
    // Sonst steht nach einem Stromausfall der neue Name über einer leeren Datei.
    f.sync_all()?;
    drop(f);
    umbenennen(&neu, datei)
}

/// Der Virenschutz sieht sich neue Dateien an und hält sie dabei kurz fest. Dann hilft warten.
fn geduldig<T>(tun: impl Fn() -> io::Result<T>) -> io::Result<T> {
    for _ in 0..10 {
        match tun() {
            Err(e) if e.kind() != io::ErrorKind::NotFound => std::thread::sleep(std::time::Duration::from_millis(50)),
            r => return r,
        }
    }
    tun()
}

pub fn umbenennen(von: &Path, nach: &Path) -> io::Result<()> {
    geduldig(|| fs::rename(von, nach))
}

pub fn lesen(datei: &Path) -> io::Result<Vec<u8>> {
    geduldig(|| fs::read(datei))
}

/// Eine Datei, die da ist, sich aber nicht lesen lässt. Beiseitegelegt überschreibt sie niemand.
pub(crate) fn beiseite(datei: &Path) {
    let _ = fs::rename(datei, datei.with_extension("kaputt"));
}

/// Hält sie gerade ein anderes Programm fest, etwa der Virenschutz, hilft kurz warten.
pub(crate) fn holen(datei: &Path) -> Option<Vec<u8>> {
    match lesen(datei) {
        Ok(d) => return Some(d),
        Err(e) if e.kind() == io::ErrorKind::NotFound => return None,
        Err(_) => {}
    }
    if let Ok(mut v) = VERSCHLOSSEN.lock() {
        v.push(datei.into());
    }
    None
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Fensterplatz {
    pub x: f32,
    pub y: f32,
    pub breite: f32,
    pub hoehe: f32,
    #[serde(default)]
    pub maximiert: bool,
}

impl Fensterplatz {
    /// Eine kaputte oder fehlende Datei ist kein Fehler, dann gilt der Standardplatz.
    pub fn laden(datei: &Path) -> Option<Self> {
        let platz: Self = serde_json::from_slice(&fs::read(datei).ok()?).ok()?;
        let zahlen = [platz.x, platz.y, platz.breite, platz.hoehe];
        (zahlen.iter().all(|z| z.is_finite() && z.abs() < 100_000.0) && platz.breite >= 200.0 && platz.hoehe >= 200.0)
            .then_some(platz)
    }

    pub fn sichern(&self, datei: &Path) -> io::Result<()> {
        sichern(datei, self)
    }

    /// Wie viel vom Fenster auf diesem Bildschirm liegt.
    pub fn flaeche(&self, (x, y, b, h): (f32, f32, f32, f32)) -> f32 {
        let breit = (self.x + self.breite).min(x + b) - self.x.max(x);
        let hoch = (self.y + self.hoehe).min(y + h) - self.y.max(y);
        breit.max(0.) * hoch.max(0.)
    }

    /// Ist auf diesem Bildschirm (x, y, Breite, Höhe) genug vom Fensterkopf zu sehen, um es zu greifen?
    pub fn greifbar(&self, (x, y, b, h): (f32, f32, f32, f32)) -> bool {
        let sichtbar = (self.x + self.breite).min(x + b) - self.x.max(x);
        sichtbar >= 120.0 && self.y >= y - 10.0 && self.y + 40.0 <= y + h
    }
}

/// Erst daneben schreiben, dann tauschen: Ein Absturz hinterlässt keine halbe Datei.
pub fn sichern<T: Serialize + ?Sized>(datei: &Path, wert: &T) -> io::Result<()> {
    tauschen(datei, &serde_json::to_vec(wert)?)
}

/// Fehlt die Datei, gilt der leere Wert. Eine unlesbare wird beiseitegelegt, damit das nächste
/// Sichern sie nicht überschreibt.
pub fn laden<T: DeserializeOwned + Default>(datei: &Path) -> T {
    let Some(daten) = holen(datei) else { return T::default() };
    serde_json::from_slice(&daten).unwrap_or_else(|_| {
        beiseite(datei);
        T::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn platz() -> Fensterplatz {
        Fensterplatz { x: 100.0, y: 50.0, breite: 1200.0, hoehe: 800.0, maximiert: false }
    }

    #[test]
    fn hin_und_zurueck_und_kaputte_dateien() {
        let ordner = std::env::temp_dir().join(format!("deskpulse-kern-{}", std::process::id()));
        let datei = ordner.join("fenster.json");
        assert_eq!(Fensterplatz::laden(&datei), None);
        platz().sichern(&datei).unwrap();
        platz().sichern(&datei).unwrap();
        assert_eq!(Fensterplatz::laden(&datei), Some(platz()));
        for kaputt in ["", "{", r#"{"x":0,"y":0,"breite":1,"hoehe":1}"#, r#"{"x":1e30,"y":0,"breite":900,"hoehe":900}"#] {
            fs::write(&datei, kaputt).unwrap();
            assert_eq!(Fensterplatz::laden(&datei), None, "{kaputt}");
        }
        fs::remove_dir_all(ordner).unwrap();
    }

    #[test]
    fn listen() {
        let ordner = std::env::temp_dir().join(format!("deskpulse-listen-{}", std::process::id()));
        let datei = ordner.join("liste.json");
        assert!(laden::<Vec<String>>(&datei).is_empty());
        sichern(&datei, &["Büro"]).unwrap();
        assert_eq!(laden::<Vec<String>>(&datei), ["Büro"]);
        fs::write(&datei, "[1, kaputt").unwrap();
        assert!(laden::<Vec<String>>(&datei).is_empty());
        assert_eq!(fs::read_to_string(ordner.join("liste.kaputt")).unwrap(), "[1, kaputt");
        fs::remove_dir_all(ordner).unwrap();
    }

    #[test]
    fn verschlossene_datei_bleibt_wie_sie_ist() {
        // Ein Ordner lässt sich nicht als Datei lesen, ist aber da.
        let datei = std::env::temp_dir().join(format!("deskpulse-zu-{}.json", std::process::id()));
        fs::create_dir_all(&datei).unwrap();
        assert!(laden::<Vec<String>>(&datei).is_empty() && datei.exists());
        fs::remove_dir(&datei).unwrap();
        fs::write(&datei, "[\"Büro\"]").unwrap();
        assert!(sichern(&datei, &["leer"]).is_err());
        assert_eq!(fs::read_to_string(&datei).unwrap(), "[\"Büro\"]");
        fs::remove_file(&datei).unwrap();
    }

    #[test]
    fn bildschirm_weg() {
        let schirm = (0.0, 0.0, 1920.0, 1080.0);
        assert!(platz().greifbar(schirm));
        assert!(!Fensterplatz { x: 2500.0, ..platz() }.greifbar(schirm));
        assert!(!Fensterplatz { x: -1150.0, ..platz() }.greifbar(schirm));
        assert!(!Fensterplatz { y: 1060.0, ..platz() }.greifbar(schirm));
        assert!(Fensterplatz { x: -900.0, ..platz() }.greifbar((-1920.0, 0.0, 1920.0, 1080.0)));
    }
}
