//! Server, Gäste, Speicher und Webseiten: was davon zu zeigen ist und was jemanden braucht.

use crate::{t, tf};
use serde::{Deserialize, Serialize};

/// Ab hier gilt etwas als voll.
pub const VOLL: f64 = 0.85;
/// So viele Tage vorher warnt die App vor dem Ende eines Zertifikats.
pub const WARNTAGE: i64 = 14;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Art {
    Server,
    Vm,
    Container,
    Speicher,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Maschine {
    pub id: String,
    pub art: Art,
    /// Der Server, auf dem sie liegt. Bei einem Server er selbst.
    pub server: String,
    pub name: String,
    pub nummer: u32,
    pub laeuft: bool,
    /// Anteil von 0 bis 1.
    pub cpu: f64,
    pub kerne: f64,
    pub ram: f64,
    pub ram_max: f64,
    pub platte: f64,
    pub platte_max: f64,
    /// Sekunden.
    pub laufzeit: f64,
}

fn anteil(teil: f64, ganz: f64) -> f64 {
    if ganz > 0.0 { (teil / ganz).clamp(0.0, 1.0) } else { 0.0 }
}

impl Maschine {
    pub fn ram_anteil(&self) -> f64 {
        anteil(self.ram, self.ram_max)
    }

    pub fn platte_anteil(&self) -> f64 {
        anteil(self.platte, self.platte_max)
    }

    /// „VM 101"
    pub fn sorte(&self) -> String {
        match self.art {
            Art::Server => "Server".into(),
            Art::Vm => format!("VM {}", self.nummer),
            Art::Container => tf!("Container {}", self.nummer),
            Art::Speicher => t!("Speicher").into(),
        }
    }

    pub fn zustand(&self) -> String {
        match (self.laeuft, self.art) {
            (true, _) => tf!("{}, läuft seit {}", self.sorte(), seit(self.laufzeit)),
            (_, Art::Server) => tf!("{}, offline", self.sorte()),
            _ => tf!("{}, aus", self.sorte()),
        }
    }
}

/// Ein Punkt im Verlauf. Anteile von 0 bis 1, leer, wenn der Server dazu nichts weiß.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Punkt {
    pub zeit: i64,
    pub cpu: Option<f64>,
    pub ram: Option<f64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Schnappschuss {
    pub name: String,
    pub notiz: String,
    pub zeit: i64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Aufgabe {
    pub id: String,
    pub server: String,
    /// Wie der Server sie nennt, zum Beispiel `vzdump`.
    pub typ: String,
    /// Meist die Nummer der VM. Kann leer sein.
    pub ziel: String,
    pub beginn: i64,
    /// Fehlt, solange sie läuft.
    pub ende: Option<i64>,
    pub stand: String,
}

/// Warnungen zählen in Proxmox als geschafft.
pub fn geschafft(stand: &str) -> bool {
    stand == "OK" || stand.starts_with("WARNINGS")
}

impl Aufgabe {
    pub fn laeuft(&self) -> bool {
        self.ende.is_none()
    }

    pub fn gut(&self) -> bool {
        self.laeuft() || geschafft(&self.stand)
    }

    pub fn backup(&self) -> bool {
        self.typ == "vzdump"
    }

    pub fn name(&self) -> String {
        let was = match self.typ.as_str() {
            "vzdump" => t!("Backup"),
            "qmstart" | "vzstart" => "Start",
            "qmstop" | "vzstop" => t!("Ausschalten"),
            "qmshutdown" | "vzshutdown" => t!("Herunterfahren"),
            "qmreboot" | "vzreboot" => t!("Neustart"),
            "qmreset" => t!("Harter Neustart"),
            "qmsnapshot" | "vzsnapshot" => "Snapshot",
            "qmdelsnapshot" | "vzdelsnapshot" => t!("Snapshot löschen"),
            "qmrollback" | "vzrollback" => t!("Zurücksetzen"),
            "qmcreate" | "vzcreate" => t!("Anlegen"),
            "qmdestroy" | "vzdestroy" => t!("Löschen"),
            "qmrestore" | "vzrestore" => t!("Wiederherstellen"),
            "qmigrate" | "vzmigrate" => t!("Umzug"),
            "qmclone" | "vzclone" => t!("Kopieren"),
            "vncproxy" | "vncshell" | "termproxy" | "spiceproxy" | "spiceshell" => t!("Konsole"),
            "aptupdate" => t!("Paketliste holen"),
            "aptupgrade" => t!("Updates einspielen"),
            "startall" => t!("Alle starten"),
            "stopall" => t!("Alle herunterfahren"),
            "imgcopy" | "download" => t!("Datei kopieren"),
            "imgdel" => t!("Datei löschen"),
            andere => andere,
        };
        if self.ziel.is_empty() { was.into() } else { format!("{was} {}", self.ziel) }
    }

    /// „Läuft gerade", „1 Std. 12 Min." oder warum es nicht ging.
    pub fn ergebnis(&self) -> String {
        match self.ende {
            None => t!("Läuft gerade").into(),
            Some(_) if !self.gut() => tf!("Fehlgeschlagen: {}", self.stand),
            Some(e) => dauer((e - self.beginn) as f64),
        }
    }
}

/// Was ein Server oder ein Verbund gerade meldet.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Farm {
    pub server: Vec<Maschine>,
    pub gaeste: Vec<Maschine>,
    pub speicher: Vec<Maschine>,
    /// Die neuesten zuerst.
    pub aufgaben: Vec<Aufgabe>,
}

impl Farm {
    pub fn maschine(&self, id: &str) -> Option<&Maschine> {
        self.server.iter().chain(&self.gaeste).find(|m| m.id == id)
    }

    pub fn backups(&self) -> impl Iterator<Item = &Aufgabe> {
        self.aufgaben.iter().filter(|a| a.backup())
    }

    /// Überschrift und Erklärung zu allem, was jemanden braucht.
    pub fn warnungen(&self) -> Vec<(String, String)> {
        let weg = self.server.iter().filter(|m| !m.laeuft);
        let mut aus: Vec<_> =
            weg.map(|m| (tf!("{} ist offline", m.name), t!("Proxmox erreicht diesen Server nicht.").to_string())).collect();
        // Speicher, der nicht da ist, meldet nur alte Zahlen.
        for m in self.speicher.iter().filter(|m| m.laeuft && m.platte_anteil() >= VOLL) {
            let frei = bytes(m.platte_max - m.platte);
            aus.push((tf!("{} läuft voll", m.name), tf!("{} belegt, noch {frei} frei.", prozent(m.platte_anteil()); frei)));
        }
        if let Some(b) = self.backups().next().filter(|b| !b.gut()) {
            aus.push((t!("Letztes Backup ist fehlgeschlagen").into(), b.stand.clone()));
        }
        aus
    }
}

/// Eine Webseite, auf die die App aufpasst.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Seite {
    pub nr: u64,
    #[serde(default)]
    pub name: String,
    pub adresse: String,
}

impl Seite {
    pub fn titel(&self) -> &str {
        if self.name.is_empty() { &self.adresse } else { &self.name }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Seitenstand {
    pub ok: bool,
    pub text: String,
    pub millis: u32,
    /// Ende des Zertifikats in Sekunden seit 1970.
    pub ablauf: Option<i64>,
    /// So oft nacheinander nicht erreicht. Ein einzelner Aussetzer zählt noch nicht.
    pub fehlt: u32,
}

impl Seitenstand {
    /// Nimmt mit, was vorher bekannt war.
    pub fn nach(mut self, alt: Option<&Self>) -> Self {
        if !self.ok {
            self.fehlt = alt.map_or(0, |a| a.fehlt) + 1;
            self.ablauf = self.ablauf.or(alt.and_then(|a| a.ablauf));
        }
        self
    }

    pub fn weg(&self) -> bool {
        self.fehlt >= 2
    }

    pub fn tage(&self, jetzt: i64) -> Option<i64> {
        self.ablauf.map(|a| (a - jetzt).div_euclid(86_400))
    }

    pub fn laeuft_ab(&self, jetzt: i64) -> bool {
        self.tage(jetzt).is_some_and(|t| t < WARNTAGE)
    }

    /// „Zertifikat noch 6 Tage"
    pub fn zertifikat(&self, jetzt: i64) -> Option<String> {
        Some(match self.tage(jetzt)? {
            ..0 => t!("Zertifikat ist abgelaufen").into(),
            0 => t!("Zertifikat läuft heute ab").into(),
            1 => t!("Zertifikat noch 1 Tag").into(),
            t => tf!("Zertifikat noch {t} Tage"; t),
        })
    }

    pub fn problem(&self, titel: &str, jetzt: i64) -> Option<String> {
        if self.weg() {
            return Some(tf!("{titel} antwortet nicht"; titel));
        }
        self.zertifikat(jetzt).filter(|_| self.laeuft_ab(jetzt)).map(|t| format!("{titel}: {t}"))
    }
}

pub fn prozent(anteil: f64) -> String {
    format!("{}{}%", (anteil * 100.0).round() as i64, if crate::sprache::englisch() { "" } else { " " })
}

/// „1,8 TB", in Schritten von 1024 wie bei Proxmox.
pub fn bytes(b: f64) -> String {
    let (mut wert, mut i) = (b.max(0.0), 0);
    const NAMEN: [&str; 6] = ["Byte", "KB", "MB", "GB", "TB", "PB"];
    while wert >= 1023.5 && i + 1 < NAMEN.len() {
        wert /= 1024.0;
        i += 1;
    }
    let text = if i > 0 && wert < 9.95 { crate::sprache::komma(format!("{wert:.1}")) } else { format!("{wert:.0}") };
    format!(
        "{} {}",
        text.strip_suffix([',', '.'].map(|c| format!("{c}0")).iter().find(|e| text.ends_with(*e)).map_or("-", |e| e))
            .unwrap_or(&text),
        t!(NAMEN[i])
    )
}

/// Passt hinter „seit": „41 Tagen", „3 Std.".
pub fn seit(sekunden: f64) -> String {
    let s = sekunden.max(0.0) as i64;
    match (s / 86_400, s / 3600) {
        (0, 0) if s < 60 => t!("eben").into(),
        (0, 0) => tf!("{} Min.", s / 60),
        (0, h) => tf!("{h} Std."; h),
        (1, _) => t!("1 Tag").into(),
        (t, _) => tf!("{t} Tagen"; t),
    }
}

/// „1 Std. 12 Min."
pub fn dauer(sekunden: f64) -> String {
    let m = (sekunden.max(0.0) / 60.0).round() as i64;
    match (m / 60, m % 60) {
        (0, 0) => t!("unter 1 Min.").into(),
        (0, m) => tf!("{m} Min."; m),
        (h, 0) => tf!("{h} Std."; h),
        (h, m) => tf!("{h} Std. {m} Min."; h, m),
    }
}

/// Die Werte als Linie auf einer Fläche von 1 × 1, oben ist 0. Der Ausschnitt passt sich an,
/// sonst wäre ein ruhiger Server nur ein Strich.
pub fn welle(werte: &[f64]) -> Vec<(f32, f32)> {
    let gut: Vec<f64> = werte.iter().copied().filter(|w| w.is_finite()).collect();
    if gut.len() < 2 {
        return vec![(0.0, 0.5), (1.0, 0.5)];
    }
    let tief = gut.iter().copied().fold(f64::MAX, f64::min);
    let hoch = gut.iter().copied().fold(f64::MIN, f64::max);
    let spanne = (hoch - tief).max(0.12);
    let schritt = 1.0 / (gut.len() - 1) as f32;
    gut.iter().enumerate().map(|(i, w)| (i as f32 * schritt, 1.0 - ((w - tief) / spanne) as f32)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(art: Art, name: &str, laeuft: bool, platte: f64) -> Maschine {
        Maschine {
            id: name.into(),
            art,
            server: "nord-01".into(),
            name: name.into(),
            nummer: 101,
            laeuft,
            cpu: 0.2,
            kerne: 4.0,
            ram: 1.0,
            ram_max: 4.0,
            platte,
            platte_max: 100.0,
            laufzeit: 90_000.0,
        }
    }

    fn a(typ: &str, ende: Option<i64>, stand: &str) -> Aufgabe {
        Aufgabe {
            id: "1".into(),
            server: "nord-01".into(),
            typ: typ.into(),
            ziel: "101".into(),
            beginn: 0,
            ende,
            stand: stand.into(),
        }
    }

    #[test]
    fn texte() {
        assert_eq!([bytes(0.0), bytes(1536.0), bytes(1_860.0 * 1_073_741_824.0)], ["0 Byte", "1,5 KB", "1,8 TB"]);
        assert_eq!([bytes(1024.0), bytes(64.0 * 1_073_741_824.0), bytes(1023.9)], ["1 KB", "64 GB", "1 KB"]);
        assert_eq!([seit(59.0), seit(7300.0), seit(90_000.0), seit(200_000.0)], ["eben", "2 Std.", "1 Tag", "2 Tagen"]);
        assert_eq!(
            [dauer(5.0), dauer(4300.0), dauer(3600.0), dauer(-4.0)],
            ["unter 1 Min.", "1 Std. 12 Min.", "1 Std.", "unter 1 Min."]
        );
        assert_eq!(m(Art::Vm, "wiki", true, 0.0).zustand(), "VM 101, läuft seit 1 Tag");
        assert_eq!(m(Art::Server, "nord-01", false, 0.0).zustand(), "Server, offline");
    }

    #[test]
    fn aufgaben() {
        assert_eq!(a("vzdump", Some(120), "OK").ergebnis(), "2 Min.");
        assert_eq!(a("vzdump", None, "").ergebnis(), "Läuft gerade");
        let kaputt = a("qmstart", Some(3), "timeout");
        assert_eq!((kaputt.name(), kaputt.ergebnis()), ("Start 101".into(), "Fehlgeschlagen: timeout".into()));
        assert!(a("x", Some(1), "WARNINGS: 2").gut() && !a("x", Some(1), "").gut());
    }

    #[test]
    fn was_jemanden_braucht() {
        let mut f = Farm {
            server: vec![m(Art::Server, "nord-01", true, 0.0), m(Art::Server, "nord-02", false, 0.0)],
            speicher: vec![
                m(Art::Speicher, "vm", true, 91.0),
                m(Art::Speicher, "alt", false, 99.0),
                m(Art::Speicher, "x", true, 84.0),
            ],
            aufgaben: vec![a("qmstart", Some(1), "nein"), a("vzdump", None, ""), a("vzdump", Some(1), "kaputt")],
            ..Default::default()
        };
        let titel = |f: &Farm| f.warnungen().into_iter().map(|w| w.0).collect::<Vec<_>>();
        assert_eq!(titel(&f), ["nord-02 ist offline", "vm läuft voll"]);
        f.aufgaben.remove(1);
        assert_eq!(titel(&f).last().unwrap(), "Letztes Backup ist fehlgeschlagen");
        assert_eq!(f.warnungen()[1].1, "91 % belegt, noch 9 Byte frei.");
    }

    #[test]
    fn webseiten() {
        let tag = 86_400;
        let gut = Seitenstand { ok: true, ablauf: Some(6 * tag + 5), ..Default::default() };
        assert_eq!(gut.problem("Portal", 0).unwrap(), "Portal: Zertifikat noch 6 Tage");
        assert_eq!(Seitenstand { ablauf: Some(14 * tag), ..gut.clone() }.problem("Portal", 0), None);
        assert_eq!(Seitenstand { ablauf: Some(-1), ..gut.clone() }.zertifikat(0).unwrap(), "Zertifikat ist abgelaufen");
        let nein = Seitenstand { text: "x".into(), ..Default::default() };
        let eins = nein.clone().nach(Some(&gut));
        assert!(!eins.weg() && eins.ablauf == gut.ablauf);
        let zwei = nein.nach(Some(&eins));
        assert_eq!(zwei.problem("Portal", 0).unwrap(), "Portal antwortet nicht");
        assert_eq!(gut.clone().nach(Some(&zwei)).fehlt, 0);
    }

    #[test]
    fn wellen_bleiben_im_bild() {
        assert_eq!(welle(&[]), [(0.0, 0.5), (1.0, 0.5)]);
        for w in [vec![0.2, 0.9, 0.1], vec![0.3, 0.3], vec![f64::NAN, 0.1, 0.2, 0.15]] {
            let p = welle(&w);
            assert!(p.iter().all(|(x, y)| (0.0..=1.0001).contains(x) && (0.0..=1.0001).contains(y)), "{p:?}");
            assert!((p.last().unwrap().0 - 1.0).abs() < 1e-4);
        }
    }
}
