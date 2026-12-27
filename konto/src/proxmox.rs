//! Server mit Proxmox.
//!
//! # Zertifikate, auch für die Einstellungen
//!
//! Proxmox stellt sich sein Zertifikat oft selbst aus. Windows vertraut dem nicht, darum merkt
//! sich die App nach einer Bestätigung den Fingerabdruck. Der Ablauf:
//!
//! 1. `fingerabdruck(adresse)`: `None` heißt, das Zertifikat ist ohnehin gültig, oder die Adresse
//!    ist der eigene PC. Sonst steht da der Abdruck, den man zeigt. Dabei geht keine Anmeldung hinaus.
//! 2. Sagt jemand ja: `bestaetigen(adresse, abdruck)` mit genau dem gezeigten Text.
//! 3. `pruefen` und `Client::verbinden` nehmen die Verbindung dann an. Ohne gültiges Zertifikat und
//!    ohne Bestätigung geben sie `Fehler::Unsicher` zurück und schicken das Token nicht los.
//!
//! `vertrauen(adresse)` sagt alles in einem Schritt, auch ob sich der Abdruck geändert hat. Dann
//! muss die App warnen. `vergessen(adresse)` gehört zum Löschen eines Zugangs.
//! Gemerkt wird je Server und Port in `%LOCALAPPDATA%\DeskPulse-Probe\vertraut.json`. Ein Abdruck
//! ist nicht geheim.

use crate::{
    Erg, Fehler,
    netz::{Adresse, Anmeldung, Frage, Leitung, WinHttp},
    siegel::{self, Fest},
    tresor::Zugang,
    zeit::{Zeit, Zone},
};
use deskpulse_kern::{
    ablage,
    datum::Datum,
    systeme::{Art, Aufgabe, Farm, Maschine, Punkt, Schnappschuss},
    text::zeigbar,
};
use deskpulse_kern::{t, tf};
use serde_json::Value;
use std::{
    collections::{BTreeMap, HashSet},
    path::{Path, PathBuf},
    sync::Mutex,
};

#[derive(Clone, Debug, PartialEq)]
pub enum Vertrauen {
    /// Windows vertraut dem Zertifikat, oder die Adresse ist der eigene PC.
    Gueltig,
    /// Selbst ausgestellt und schon bestätigt.
    Bestaetigt,
    /// Selbst ausgestellt. Erst fragen.
    Unbekannt(String),
    /// Vorher war es ein anderes. Anhalten und warnen.
    Geaendert { alt: String, neu: String },
}

fn merkdatei() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("DeskPulse-Probe").join("vertraut.json"))
}

fn stelle(a: &Adresse) -> String {
    format!("{}:{}", a.host, a.port)
}

/// Einstellungen und Systeme laufen in verschiedenen Fäden.
static DATEI: Mutex<()> = Mutex::new(());

fn aendern(datei: Option<&Path>, f: impl FnOnce(&mut BTreeMap<String, String>)) -> Erg<()> {
    let nein = || Fehler::Fehlt(t!("Windows speichert die Bestätigung nicht.").into());
    let datei = datei.ok_or_else(nein)?;
    let _allein = DATEI.lock().unwrap_or_else(|e| e.into_inner());
    let mut alle = ablage::laden(datei);
    f(&mut alle);
    ablage::sichern(datei, &alle).map_err(|_| nein())
}

fn gemerkt(datei: Option<&Path>, a: &Adresse) -> Option<String> {
    let _allein = DATEI.lock().unwrap_or_else(|e| e.into_inner());
    ablage::laden::<BTreeMap<String, String>>(datei?).remove(&stelle(a))
}

/// Der SHA-256-Abdruck eines Zertifikats, dem Windows nicht vertraut. `None`, wenn es gültig ist.
/// Fragt den Server ohne Anmeldung.
pub fn fingerabdruck(adresse: &str) -> Erg<Option<String>> {
    abdruck(&Adresse::lesen(adresse)?)
}

fn abdruck(a: &Adresse) -> Erg<Option<String>> {
    if !a.tls {
        return Ok(None);
    }
    match siegel::ansehen(a, true).status {
        Err(Fehler::Unsicher(_)) => {
            let b = siegel::ansehen(a, false);
            match b.zertifikat {
                Some(z) => Ok(Some(siegel::als_text(&z.abdruck))),
                None => Err(b.status.err().unwrap_or(Fehler::Unsicher(t!("Der Server zeigt kein Zertifikat.").into()))),
            }
        }
        Err(Fehler::Netz(s)) if a.port == 443 => Err(Fehler::Netz(tf!("{s} Fehlt der Port? Bei Proxmox ist es meist :8006."; s))),
        r => r.map(|_| None),
    }
}

/// Merkt sich, dass jemand diesen Abdruck gesehen und ja gesagt hat. Einen alten ersetzt er.
pub fn bestaetigen(adresse: &str, abdruck: &str) -> Erg<()> {
    bestaetigen_in(merkdatei().as_deref(), adresse, abdruck)
}

fn bestaetigen_in(datei: Option<&Path>, adresse: &str, abdruck: &str) -> Erg<()> {
    let a = Adresse::lesen(adresse)?;
    let abdruck = siegel::aus_text(abdruck).ok_or(Fehler::Antwort(t!("Das ist kein Fingerabdruck.").into()))?;
    aendern(datei, |m| {
        m.insert(stelle(&a), siegel::als_text(&abdruck));
    })
}

pub fn vergessen(adresse: &str) -> Erg<()> {
    let a = Adresse::lesen(adresse)?;
    aendern(merkdatei().as_deref(), |m| {
        m.remove(&stelle(&a));
    })
}

/// Wie es um das Zertifikat dieses Servers steht. Fragt ihn ohne Anmeldung.
pub fn vertrauen(adresse: &str) -> Erg<Vertrauen> {
    let a = Adresse::lesen(adresse)?;
    Ok(urteil(abdruck(&a)?, gemerkt(merkdatei().as_deref(), &a)))
}

fn urteil(neu: Option<String>, alt: Option<String>) -> Vertrauen {
    match (neu, alt) {
        (None, _) => Vertrauen::Gueltig,
        (Some(neu), Some(alt)) if neu == alt => Vertrauen::Bestaetigt,
        (Some(neu), Some(alt)) => Vertrauen::Geaendert { alt, neu },
        (Some(neu), None) => Vertrauen::Unbekannt(neu),
    }
}

/// Meldet sich an und sagt, als wer. Ändert nichts.
pub fn pruefen(zugang: &Zugang) -> Erg<String> {
    Client::verbinden(zugang)?.wer(&zugang.name)
}

/// Die Uhrzeit hier zu Sekunden seit 1970.
pub fn ortszeit(sekunden: i64, zone: Zone) -> Zeit {
    let utc = sekunden.div_euclid(60);
    let m = utc + i64::from(zone(utc));
    Zeit::neu(Datum(m.div_euclid(1440) as i32), m.rem_euclid(1440) as u16)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Schalten {
    Starten,
    Herunterfahren,
    NeuStarten,
    Ausschalten,
}

impl Schalten {
    fn wort(self) -> &'static str {
        match self {
            Self::Starten => "start",
            Self::Herunterfahren => "shutdown",
            Self::NeuStarten => "reboot",
            Self::Ausschalten => "stop",
        }
    }
}

/// Was dieser Zugang irgendwo darf. Ob genau hier, sagt der Server beim Versuch.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rechte {
    pub schalten: bool,
    pub snapshot: bool,
    pub zurueck: bool,
    pub backup: bool,
    pub server: bool,
}

impl Rechte {
    pub const ALLE: Self = Self { schalten: true, snapshot: true, zurueck: true, backup: true, server: true };

    pub fn nur_ansehen(&self) -> bool {
        !(self.schalten || self.snapshot || self.zurueck || self.backup || self.server)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Rahmen {
    Stunde,
    Tag,
    Woche,
    Monat,
}

impl Rahmen {
    fn wort(self) -> &'static str {
        match self {
            Self::Stunde => "hour",
            Self::Tag => "day",
            Self::Woche => "week",
            Self::Monat => "month",
        }
    }
}

pub struct Client {
    leitung: Box<dyn Leitung>,
    pfad: String,
}

/// Alles außer Buchstaben und Ziffern als `%xx`. In einer Kennung stehen `:`, `@` und `!`.
fn maskiert(t: &str) -> String {
    t.bytes()
        .map(|b| if b.is_ascii_alphanumeric() || b"-_.".contains(&b) { char::from(b).to_string() } else { format!("%{b:02X}") })
        .collect()
}

/// Proxmox schickt Zahlen mal als Zahl und mal als Text.
fn zahl(v: &Value) -> Option<f64> {
    v.as_f64().or_else(|| v.as_str()?.trim().parse().ok()).filter(|z| z.is_finite())
}

fn wort(v: &Value) -> String {
    zeigbar(v.as_str().unwrap_or_default())
}

fn liste(v: &Value) -> Erg<&Vec<Value>> {
    v.as_array().ok_or(Fehler::Antwort(t!("Das ist keine Liste.").into()))
}

/// Die Kennung einer Aufgabe.
fn kennung(v: Value) -> Erg<String> {
    v.as_str().map(String::from).ok_or(Fehler::Antwort(t!("Proxmox nennt keine Aufgabe.").into()))
}

fn fehler_aus(status: u32, text: &str) -> Fehler {
    match status {
        300..=399 => Fehler::Fehlt(t!("Vor Proxmox sitzt eine andere Anmeldung. Damit kann DeskPulse nicht umgehen.").into()),
        401 => Fehler::Anmeldung,
        403 => Fehler::Fehlt(t!("Dieser Zugang darf das in Proxmox nicht.").into()),
        404 | 501 => Fehler::Fehlt(t!("Unter dieser Adresse antwortet kein Proxmox.").into()),
        502..=504 | 520..=530 | 595..=599 => Fehler::Netz(tf!("Proxmox ist gerade nicht erreichbar ({status})."; status)),
        _ => {
            let v: Value = serde_json::from_str(text).unwrap_or_default();
            let einzeln = v["errors"].as_object().into_iter().flatten().map(|(k, v)| format!("{k}: {}", wort(v)));
            let mut worte: Vec<String> = [wort(&v["message"])].into_iter().chain(einzeln).filter(|t| !t.is_empty()).collect();
            worte.truncate(4);
            Fehler::Abgelehnt(status.to_string(), worte.join(" "))
        }
    }
}

impl Client {
    /// Prüft erst das Zertifikat. Erst danach ist das Token überhaupt im Spiel.
    pub fn verbinden(z: &Zugang) -> Erg<Self> {
        let a = Adresse::lesen(&z.adresse)?;
        let sauber = |t: &str| t.contains('!') && t.contains('@') && t.chars().all(|c| !c.is_control() && c != ' ' && c != '=');
        if !sauber(&z.name) || z.geheim.leer() || z.geheim.zeichen().iter().any(|c| *c <= 32) {
            return Err(Fehler::Fehlt(
                t!("Das ist kein vollständiges API-Token. Der Name sieht so aus: benutzer@pve!deskpulse").into(),
            ));
        }
        let kopf = z.geheim.mit(&format!("PVEAPIToken={}=", z.name));
        let datei = merkdatei();
        let leitung: Box<dyn Leitung> = match abdruck(&a)? {
            None => Box::new(WinHttp::neu(&a, Anmeldung::Kopf(kopf))?),
            Some(neu) => match urteil(Some(neu.clone()), gemerkt(datei.as_deref(), &a)) {
                Vertrauen::Bestaetigt => {
                    let fest = siegel::aus_text(&neu).ok_or(Fehler::Unsicher(t!("Der Fingerabdruck ist unlesbar.").into()))?;
                    Box::new(Fest::neu(&a, fest, kopf)?)
                }
                Vertrauen::Geaendert { .. } => {
                    return Err(Fehler::Unsicher(t!("Der Server zeigt ein anderes Zertifikat als bisher.").into()));
                }
                _ => return Err(Fehler::Unsicher(t!("Das Zertifikat ist selbst ausgestellt und noch nicht bestätigt.").into())),
            },
        };
        Ok(Self::mit(leitung, &a.pfad))
    }

    pub fn mit(leitung: Box<dyn Leitung>, pfad: &str) -> Self {
        Self { leitung, pfad: format!("{}/api2/json/", pfad.trim_end_matches('/')) }
    }

    fn rufen(&mut self, verb: &str, pfad: &str, felder: Option<&[(&str, &str)]>) -> Erg<Value> {
        let text = felder.map(|f| f.iter().map(|(k, v)| format!("{k}={}", maskiert(v))).collect::<Vec<_>>().join("&"));
        let a = self.leitung.senden(&Frage {
            verb: Some(verb),
            pfad: &format!("{}{pfad}", self.pfad),
            inhalt: text.as_deref().map(|t| ("application/x-www-form-urlencoded", t)),
            ..Frage::default()
        })?;
        if !(200..300).contains(&a.status) {
            return Err(fehler_aus(a.status, &a.text));
        }
        let mut v: Value = serde_json::from_str(&a.text)
            .map_err(|_| Fehler::Antwort(t!("Unter dieser Adresse antwortet kein Proxmox.").into()))?;
        Ok(v["data"].take())
    }

    fn holen(&mut self, pfad: &str) -> Erg<Value> {
        self.rufen("GET", pfad, None)
    }

    fn wer(&mut self, name: &str) -> Erg<String> {
        let da = self.holen("cluster/resources")?;
        if !liste(&da)?.iter().any(|v| v["type"] == "node") {
            return Err(Fehler::Fehlt(
                t!("Der Zugang sieht keinen Server. Gib dem Token in Proxmox die Rolle PVEAuditor.").into(),
            ));
        }
        Ok(name.split('!').next().unwrap_or(name).into())
    }

    /// Alle Server, Gäste, Speicher und die letzten Aufgaben.
    pub fn farm(&mut self) -> Erg<Farm> {
        let da = self.holen("cluster/resources")?;
        let mut farm = Farm::default();
        let mut geteilt = HashSet::new();
        for v in liste(&da)? {
            let art = match v["type"].as_str() {
                Some("node") => Art::Server,
                Some("qemu") => Art::Vm,
                Some("lxc") => Art::Container,
                Some("storage") => Art::Speicher,
                _ => continue,
            };
            let z = |k: &str| zahl(&v[k]).unwrap_or(0.0).max(0.0);
            // Vorlagen laufen nie.
            if z("template") == 1.0 {
                continue;
            }
            let nummer = z("vmid") as u32;
            let name = ["name", "storage", "node"].iter().map(|k| wort(&v[*k])).find(|t| !t.is_empty());
            let m = Maschine {
                id: wort(&v["id"]),
                art,
                server: wort(&v["node"]),
                name: name.filter(|_| nummer == 0 || v["name"].is_string()).unwrap_or(nummer.to_string()),
                nummer,
                laeuft: matches!(v["status"].as_str(), Some("online" | "running" | "available")),
                cpu: z("cpu"),
                kerne: z("maxcpu"),
                ram: z("mem"),
                ram_max: z("maxmem"),
                platte: z("disk"),
                platte_max: z("maxdisk"),
                laufzeit: z("uptime"),
            };
            match art {
                Art::Server => farm.server.push(m),
                // Geteilter kommt je Server noch einmal. Ist einer davon aus, zählt, was ein anderer sagt.
                Art::Speicher if z("shared") == 1.0 => {
                    match farm.speicher.iter_mut().find(|s| geteilt.contains(&s.id) && s.name == m.name) {
                        Some(alt) if m.laeuft && !alt.laeuft => {
                            geteilt.insert(m.id.clone());
                            *alt = m;
                        }
                        Some(_) => {}
                        None => {
                            geteilt.insert(m.id.clone());
                            farm.speicher.push(m);
                        }
                    }
                }
                Art::Speicher => farm.speicher.push(m),
                _ => farm.gaeste.push(m),
            }
        }
        farm.server.sort_by(|a, b| a.name.cmp(&b.name));
        farm.gaeste.sort_by_key(|m| (!m.laeuft, m.nummer));
        farm.speicher.sort_by(|a, b| b.platte_anteil().total_cmp(&a.platte_anteil()));
        for s in farm.server.iter().filter(|s| s.laeuft) {
            // Fehlt das Recht dafür, geht der Rest trotzdem.
            for was in ["typefilter=vzdump&limit=10", "limit=20"] {
                let da = self.holen(&format!("nodes/{}/tasks?source=all&{was}", maskiert(&s.server))).unwrap_or_default();
                for a in da.as_array().into_iter().flatten().filter_map(|v| aufgabe(v, &s.server)) {
                    if !farm.aufgaben.iter().any(|b| b.id == a.id) {
                        farm.aufgaben.push(a);
                    }
                }
            }
        }
        farm.aufgaben.sort_by(|a, b| b.beginn.cmp(&a.beginn));
        Ok(farm)
    }

    pub fn rechte(&mut self) -> Erg<Rechte> {
        let da = self.holen("access/permissions")?;
        let alle: HashSet<&str> = da
            .as_object()
            .ok_or(Fehler::Antwort(t!("Rechte unlesbar.").into()))?
            .values()
            .filter_map(Value::as_object)
            .flat_map(|o| o.keys().map(String::as_str))
            .collect();
        let hat = |t| alle.contains(t);
        Ok(Rechte {
            schalten: hat("VM.PowerMgmt"),
            snapshot: hat("VM.Snapshot"),
            zurueck: hat("VM.Snapshot") || hat("VM.Snapshot.Rollback"),
            backup: hat("VM.Backup"),
            server: hat("Sys.PowerMgmt"),
        })
    }

    pub fn verlauf(&mut self, m: &Maschine, rahmen: Rahmen) -> Erg<Vec<Punkt>> {
        let da = self.holen(&format!("{}/rrddata?timeframe={}&cf=AVERAGE", pfad(m), rahmen.wort()))?;
        let mut aus: Vec<Punkt> = liste(&da)?
            .iter()
            .filter_map(|v| {
                let benutzt = zahl(&v["memused"]).or(zahl(&v["mem"]));
                let ganz = zahl(&v["memtotal"]).or(zahl(&v["maxmem"])).unwrap_or(m.ram_max);
                Some(Punkt {
                    zeit: zahl(&v["time"])? as i64,
                    cpu: zahl(&v["cpu"]).map(|c| c.clamp(0.0, 1.0)),
                    ram: benutzt.filter(|_| ganz > 0.0).map(|b| (b / ganz).clamp(0.0, 1.0)),
                })
            })
            .collect();
        aus.sort_by_key(|p| p.zeit);
        Ok(aus)
    }

    /// Läuft in Proxmox als Aufgabe weiter, zurück kommt deren Kennung. Ein Server nennt keine.
    pub fn schalten(&mut self, m: &Maschine, was: Schalten) -> Erg<Option<String>> {
        if m.art == Art::Server {
            if !matches!(was, Schalten::NeuStarten | Schalten::Herunterfahren) {
                return Err(Fehler::Fehlt(t!("Einen Server kannst du nur neu starten oder herunterfahren.").into()));
            }
            self.rufen("POST", &format!("{}/status", pfad(m)), Some(&[("command", was.wort())]))?;
            return Ok(None);
        }
        kennung(self.rufen("POST", &format!("{}/status/{}", pfad(m), was.wort()), Some(&[]))?).map(Some)
    }

    pub fn laeuft(&mut self, m: &Maschine) -> Erg<bool> {
        Ok(self.holen(&format!("{}/status/current", pfad(m)))?["status"] == "running")
    }

    /// Die neuesten zuerst.
    pub fn snapshots(&mut self, m: &Maschine) -> Erg<Vec<Schnappschuss>> {
        let da = self.holen(&format!("{}/snapshot", pfad(m)))?;
        let mut aus: Vec<_> = liste(&da)?
            .iter()
            .filter(|v| v["name"] != "current")
            .filter_map(|v| {
                let zeit = zahl(&v["snaptime"])? as i64;
                Some(Schnappschuss { name: v["name"].as_str()?.into(), notiz: wort(&v["description"]), zeit })
            })
            .collect();
        aus.sort_by_key(|s| -s.zeit);
        Ok(aus)
    }

    pub fn snapshot(&mut self, m: &Maschine, jetzt: Zeit, sekunde: u32, notiz: &str) -> Erg<String> {
        let (j, mo, t) = jetzt.tag.teile();
        let (h, mi) = (jetzt.minute / 60, jetzt.minute % 60);
        let name = format!("deskpulse-{j:04}{mo:02}{t:02}-{h:02}{mi:02}{:02}", sekunde % 60);
        kennung(self.rufen("POST", &format!("{}/snapshot", pfad(m)), Some(&[("snapname", &name), ("description", notiz)]))?)
    }

    pub fn zuruecksetzen(&mut self, m: &Maschine, name: &str) -> Erg<String> {
        kennung(self.rufen("POST", &format!("{}/snapshot/{}/rollback", pfad(m), maskiert(name)), Some(&[]))?)
    }

    pub fn snapshot_loeschen(&mut self, m: &Maschine, name: &str) -> Erg<String> {
        kennung(self.rufen("DELETE", &format!("{}/snapshot/{}", pfad(m), maskiert(name)), None)?)
    }

    /// Wo auf diesem Server Backups liegen dürfen.
    pub fn backupziele(&mut self, server: &str) -> Erg<Vec<String>> {
        let da = self.holen(&format!("nodes/{}/storage?content=backup&enabled=1", maskiert(server)))?;
        let mut aus: Vec<_> = liste(&da)?
            .iter()
            .filter(|v| zahl(&v["active"]) != Some(0.0))
            .filter_map(|v| v["storage"].as_str().map(String::from))
            .collect();
        aus.sort();
        Ok(aus)
    }

    /// `remove=0`: Ein Backup von hier räumt nie ältere weg.
    pub fn backup(&mut self, m: &Maschine, speicher: &str) -> Erg<String> {
        let nummer = m.nummer.to_string();
        let felder = [("vmid", &*nummer), ("storage", speicher), ("mode", "snapshot"), ("compress", "zstd"), ("remove", "0")];
        kennung(self.rufen("POST", &format!("nodes/{}/vzdump", maskiert(&m.server)), Some(&felder))?)
    }

    /// `None`, solange die Aufgabe läuft, danach ihr Ergebnis.
    pub fn ergebnis(&mut self, server: &str, aufgabe: &str) -> Erg<Option<String>> {
        let da = self.holen(&format!("nodes/{}/tasks/{}/status", maskiert(server), maskiert(aufgabe)))?;
        match da["status"].as_str() {
            Some("running") => Ok(None),
            Some("stopped") => {
                let t = wort(&da["exitstatus"]);
                Ok(Some(if t.is_empty() { t!("Proxmox nennt kein Ergebnis.").into() } else { t }))
            }
            _ => Err(Fehler::Antwort(t!("Der Stand der Aufgabe ist unlesbar.").into())),
        }
    }

    /// Wie weit ein Backup ist, laut seinem Protokoll ab Zeile `ab`. Gibt auch die nächste Zeile zurück.
    pub fn fortschritt(&mut self, server: &str, aufgabe: &str, ab: usize) -> Erg<(Option<f32>, usize)> {
        let da = self.holen(&format!("nodes/{}/tasks/{}/log?start={ab}&limit=500", maskiert(server), maskiert(aufgabe)))?;
        let zeilen = liste(&da)?;
        let anteil = zeilen.iter().rev().filter_map(|z| z["t"].as_str()).find_map(prozent_aus);
        // Eine einzelne leere Zeile heißt in Proxmox „noch nichts da".
        let neu = zeilen.iter().filter_map(|z| zahl(&z["n"])).fold(ab as f64, f64::max) as usize;
        let leer = zeilen.iter().all(|z| z["t"].as_str().is_none_or(|t| t.is_empty() || t == "no content"));
        Ok((anteil, if leer { ab } else { neu }))
    }
}

/// „INFO:  12% (3.9 GiB of 32.0 GiB) in 10s"
fn prozent_aus(zeile: &str) -> Option<f32> {
    let (zahl, _) = zeile.strip_prefix("INFO:")?.trim_start().split_once('%')?;
    zahl.parse::<f32>().ok().filter(|z| (0.0..=100.0).contains(z)).map(|z| z / 100.0)
}

fn pfad(m: &Maschine) -> String {
    let server = maskiert(&m.server);
    match m.art {
        Art::Server | Art::Speicher => format!("nodes/{server}"),
        Art::Vm => format!("nodes/{server}/qemu/{}", m.nummer),
        Art::Container => format!("nodes/{server}/lxc/{}", m.nummer),
    }
}

fn aufgabe(v: &Value, server: &str) -> Option<Aufgabe> {
    Some(Aufgabe {
        id: v["upid"].as_str()?.into(),
        server: server.into(),
        typ: wort(&v["type"]),
        ziel: wort(&v["id"]),
        beginn: zahl(&v["starttime"])? as i64,
        ende: zahl(&v["endtime"]).map(|e| e as i64),
        stand: wort(&v["status"]),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        netz::{Geheim, probe::Band},
        tresor::Dienst,
        zeit::berlin,
    };

    fn client(a: &[(u32, &str)]) -> (Client, crate::netz::probe::Gefragt) {
        let (b, g) = Band::neu(a);
        (Client::mit(b, "/pve/"), g)
    }

    fn vm() -> Maschine {
        let (mut c, _) = client(&[(
            200,
            r#"{"data":[{"id":"qemu/101","type":"qemu","node":"nord-01","name":"wiki","vmid":101,"status":"running","maxmem":100}]}"#,
        )]);
        c.farm().unwrap().gaeste.remove(0)
    }

    #[test]
    fn farm_mit_zahlen_als_text() {
        let (mut c, g) = client(&[
            (
                200,
                r#"{"data":[
                {"id":"node/nord-01","type":"node","node":"nord-01","status":"online","cpu":"0.25","maxcpu":16,"mem":"50","maxmem":100,"uptime":90000},
                {"id":"node/nord-02","type":"node","node":"nord-02","status":"offline"},
                {"id":"lxc/9","type":"lxc","node":"nord-01","vmid":"9","status":"stopped"},
                {"id":"qemu/101","type":"qemu","node":"nord-01","name":"wiki\u202e","vmid":101,"status":"running"},
                {"id":"qemu/900","type":"qemu","node":"nord-01","name":"vorlage","vmid":900,"template":1},
                {"id":"storage/nord-01/bak","type":"storage","node":"nord-01","storage":"bak","shared":1,"status":"unknown"},
                {"id":"storage/nord-02/bak","type":"storage","node":"nord-02","storage":"bak","shared":1,"status":"available","disk":9,"maxdisk":10},
                {"id":"sdn/x","type":"sdn"}]}"#,
            ),
            (200, r#"{"data":[{"upid":"UPID:a","type":"vzdump","id":"101","starttime":100,"endtime":"400","status":"OK"}]}"#),
            (
                200,
                r#"{"data":[{"upid":"UPID:a","type":"vzdump","id":"101","starttime":100,"endtime":400,"status":"OK"},{"upid":"UPID:b","type":"qmstart","id":"101","starttime":500}]}"#,
            ),
        ]);
        let f = c.farm().unwrap();
        assert_eq!((f.server[0].cpu, f.server[0].ram_anteil()), (0.25, 0.5));
        assert_eq!(f.gaeste.iter().map(|m| m.name.as_str()).collect::<Vec<_>>(), ["wiki", "9"]);
        assert_eq!(f.speicher.len(), 1);
        assert_eq!(
            f.aufgaben.iter().map(|a| (a.id.as_str(), a.ende)).collect::<Vec<_>>(),
            [("UPID:b", None), ("UPID:a", Some(400))]
        );
        assert_eq!(f.warnungen().len(), 2);
        let g = g.borrow();
        assert_eq!(g[0], "GET /pve/api2/json/cluster/resources ");
        assert!(g.len() == 3 && g[2].starts_with("GET /pve/api2/json/nodes/nord-01/tasks?source=all&limit=20"));
    }

    #[test]
    fn steuern_schickt_genau_das() {
        let upid = r#"{"data":"UPID:nord-01:1:jana@pve!x:"}"#;
        let (mut c, g) = client(&[(200, upid), (200, upid), (200, upid), (200, upid), (200, upid), (200, r#"{"data":null}"#)]);
        let m = vm();
        assert!(c.schalten(&m, Schalten::Ausschalten).unwrap().is_some());
        c.backup(&m, "bak platz").unwrap();
        c.snapshot(&m, Zeit::neu(Datum::neu(2026, 12, 3).unwrap(), 65), 7, "vor & nach").unwrap();
        c.zuruecksetzen(&m, "a/../b").unwrap();
        c.snapshot_loeschen(&m, "alt").unwrap();
        let server = Maschine { art: Art::Server, ..m };
        assert_eq!(c.schalten(&server, Schalten::NeuStarten).unwrap(), None);
        assert!(c.schalten(&server, Schalten::Ausschalten).is_err());
        let p = "/pve/api2/json/nodes/nord-01";
        assert_eq!(
            *g.borrow(),
            [
                format!("POST {p}/qemu/101/status/stop "),
                format!("POST {p}/vzdump vmid=101&storage=bak%20platz&mode=snapshot&compress=zstd&remove=0"),
                format!("POST {p}/qemu/101/snapshot snapname=deskpulse-20261203-010507&description=vor%20%26%20nach"),
                format!("POST {p}/qemu/101/snapshot/a%2F..%2Fb/rollback "),
                format!("DELETE {p}/qemu/101/snapshot/alt "),
                format!("POST {p}/status command=reboot"),
            ]
        );
    }

    #[test]
    fn aufgabe_bis_zum_ende() {
        let (mut c, g) = client(&[
            (200, r#"{"data":{"status":"running"}}"#),
            (200, r#"{"data":{"status":"stopped","exitstatus":"OK"}}"#),
            (200, r#"{"data":{"status":"stopped"}}"#),
            (200, r#"{"data":null}"#),
            (
                200,
                r#"{"data":[{"n":1,"t":"INFO: starting"},{"n":2,"t":"INFO:  12% (3.9 GiB of 32.0 GiB) in 10s"},{"n":3,"t":"INFO: x"}]}"#,
            ),
            (200, r#"{"data":[{"n":4,"t":"no content"}]}"#),
        ]);
        let mut e = || c.ergebnis("nord-01", "UPID:a@b!c:");
        assert_eq!(e(), Ok(None));
        assert_eq!(e(), Ok(Some("OK".into())));
        assert!(!deskpulse_kern::systeme::geschafft(&e().unwrap().unwrap()));
        assert!(e().is_err());
        assert_eq!(c.fortschritt("nord-01", "u", 0), Ok((Some(0.12), 3)));
        assert_eq!(c.fortschritt("nord-01", "u", 3), Ok((None, 3)));
        assert!(g.borrow()[0].contains("/tasks/UPID%3Aa%40b%21c%3A/status"));
    }

    #[test]
    fn verlauf_snapshots_ziele_rechte() {
        let (mut c, _) = client(&[
            (200, r#"{"data":[{"time":120,"cpu":0.5,"mem":40},{"time":60,"memused":10,"memtotal":20},{"cpu":1}]}"#),
            (
                200,
                r#"{"data":[{"name":"a","snaptime":5,"description":"vor Update\n"},{"name":"b","snaptime":9},{"name":"current","snaptime":1}]}"#,
            ),
            (200, r#"{"data":[{"storage":"z","active":1},{"storage":"a"},{"storage":"tot","active":0}]}"#),
            (200, r#"{"data":{"/":{"VM.Audit":1},"/vms/101":{"VM.PowerMgmt":1}}}"#),
        ]);
        let m = vm();
        let v = c.verlauf(&m, Rahmen::Stunde).unwrap();
        assert_eq!(v[0], Punkt { zeit: 60, cpu: None, ram: Some(0.5) });
        assert_eq!(v[1], Punkt { zeit: 120, cpu: Some(0.5), ram: Some(0.4) });
        let s = c.snapshots(&m).unwrap();
        assert_eq!((s.len(), s[0].name.as_str(), s[1].notiz.as_str()), (2, "b", "vor Update"));
        assert_eq!(c.backupziele("nord-01").unwrap(), ["a", "z"]);
        let r = c.rechte().unwrap();
        assert!(r.schalten && !r.backup && !r.nur_ansehen());
    }

    #[test]
    fn fehler_als_satz() {
        for (status, text, soll) in [
            (401, "", "nimmt diese Anmeldung nicht an"),
            (403, "", "darf das in Proxmox nicht"),
            (595, "", "nicht erreichbar (595)"),
            (302, "", "andere Anmeldung"),
            (500, r#"{"data":null,"message":"VM is locked (backup)\n"}"#, "500 VM is locked (backup)"),
            (400, r#"{"errors":{"storage":"gibt es nicht"}}"#, "storage: gibt es nicht"),
            (200, "<html>", "kein Proxmox"),
        ] {
            let (mut c, _) = client(&[(status, text)]);
            let f = c.farm().unwrap_err().text();
            assert!(f.contains(soll), "{f}");
        }
        let (mut c, _) = client(&[(200, r#"{"data":[]}"#)]);
        assert!(c.wer("jana@pve!x").unwrap_err().text().contains("sieht keinen Server"));
        let (mut c, _) = client(&[(200, r#"{"data":[{"type":"node"}]}"#)]);
        assert_eq!(c.wer("jana@pve!x").unwrap(), "jana@pve");
    }

    #[test]
    fn vertrauen_je_server_und_port() {
        let ordner = std::env::temp_dir().join(format!("deskpulse-vertraut-{}", std::process::id()));
        let datei = ordner.join("vertraut.json");
        let d = Some(datei.as_path());
        let (a, b) = (siegel::als_text(&[1; 32]), siegel::als_text(&[2; 32]));
        let lies = |t: &str| Adresse::lesen(t).unwrap();
        assert_eq!(gemerkt(d, &lies("pve.firma.example:8006")), None);
        bestaetigen_in(d, "https://PVE.firma.example:8006/", &a).unwrap();
        assert!(bestaetigen_in(d, "https://pve.firma.example", "ja").is_err());
        let alt = gemerkt(d, &lies("pve.firma.example:8006"));
        assert_eq!(gemerkt(d, &lies("pve.firma.example")), None);
        std::fs::remove_dir_all(ordner).unwrap();
        assert_eq!(urteil(Some(a.clone()), alt.clone()), Vertrauen::Bestaetigt);
        assert_eq!(urteil(Some(b.clone()), alt.clone()), Vertrauen::Geaendert { alt: a.clone(), neu: b });
        assert_eq!(urteil(None, alt), Vertrauen::Gueltig);
        assert_eq!(urteil(Some(a.clone()), None), Vertrauen::Unbekannt(a));
        // Der eigene PC ohne https braucht keins.
        assert_eq!(fingerabdruck("http://127.0.0.1:1"), Ok(None));
    }

    #[test]
    fn kaputtes_token_geht_nicht_hinaus() {
        // Die Adresse ist zu, eine Anfrage gäbe also einen Fehler vom Netz.
        for (name, geheim) in
            [("jana", "x"), ("jana@pve!x", ""), ("jana@pve!x\r\nX: y", "x"), ("jana@pve!x", "a\r\nb"), ("a@b!c=d", "x")]
        {
            let z = Zugang {
                dienst: Dienst::Proxmox,
                adresse: "http://127.0.0.1:1".into(),
                name: name.into(),
                geheim: Geheim::neu(geheim.encode_utf16().collect()),
            };
            assert!(matches!(pruefen(&z), Err(Fehler::Fehlt(_))), "{name:?}");
        }
    }

    #[test]
    fn ortszeiten() {
        let z = ortszeit(1_798_033_500, berlin);
        assert_eq!(z.tag.teile().0, 2026);
        assert_eq!(ortszeit(0, |_| 60), Zeit::neu(Datum(0), 60));
        assert_eq!(ortszeit(-60, |_| 0), Zeit::neu(Datum(-1), 1439));
    }
}
