//! Ein erfundenes Proxmox für die Demo. Es antwortet wie das echte, geht aber nie ins Netz.
//! Aufgaben laufen ein paar Sekunden, dann greift ihre Wirkung.

use crate::{
    Erg,
    netz::{Antwort, Frage, Leitung},
};
use deskpulse_kern::systeme::{Seite, Seitenstand};
use deskpulse_kern::t;
use serde_json::{Value, json};
use std::collections::HashMap;

const GB: f64 = 1_073_741_824.0;
const TAG: f64 = 86_400.0;
/// So lange läuft ein Backup.
const BACKUP: f64 = 25.0;

struct Gast(&'static str, u32, &'static str, &'static str, f64, f64, f64, f64);

/// Name, Nummer, Art, Server, Kerne, GB, belegter Anteil, Prozessor.
const GAESTE: [Gast; 8] = [
    Gast("tickets", 100, "qemu", "nord-01", 4.0, 8.0, 0.62, 0.11),
    Gast("mailserver", 101, "qemu", "nord-01", 4.0, 16.0, 0.71, 0.18),
    Gast("wiki", 102, "lxc", "nord-01", 2.0, 4.0, 0.34, 0.03),
    Gast("dateien", 103, "qemu", "nord-01", 4.0, 8.0, 0.55, 0.22),
    Gast("warenwirtschaft", 110, "qemu", "nord-02", 8.0, 32.0, 0.78, 0.37),
    Gast("monitoring", 111, "lxc", "nord-02", 2.0, 4.0, 0.48, 0.09),
    Gast("backup", 112, "qemu", "nord-02", 4.0, 8.0, 0.29, 0.05),
    Gast("testumgebung", 120, "qemu", "nord-02", 4.0, 16.0, 0.0, 0.0),
];

enum Wirkung {
    An(u32, bool),
    SnapDazu(u32, String, String),
    SnapWeg(u32, String),
    Nichts,
}

struct Arbeit {
    id: String,
    server: String,
    typ: &'static str,
    ziel: String,
    beginn: f64,
    ende: f64,
    /// Fehlt, sobald sie gegriffen hat.
    wirkung: Option<Wirkung>,
}

pub struct Probe {
    uhr: Box<dyn Fn() -> f64>,
    start: f64,
    arbeiten: Vec<Arbeit>,
    an: HashMap<u32, (bool, f64)>,
    snaps: HashMap<u32, Vec<(String, String, f64)>>,
}

impl Default for Probe {
    fn default() -> Self {
        Self::neu(Box::new(|| std::time::UNIX_EPOCH.elapsed().map_or(0.0, |d| d.as_secs_f64())))
    }
}

fn welle(saat: f64, zeit: f64) -> f64 {
    (zeit / 900.0 + saat).sin() * 0.6 + (zeit / 170.0 + saat * 3.0).sin() * 0.4
}

/// `a=1&b=x%20y`
fn felder(text: &str) -> HashMap<String, String> {
    let klar = |t: &str| {
        let (mut aus, mut b) = (vec![], t.bytes());
        while let Some(c) = b.next() {
            let hex = |b: &mut std::str::Bytes| char::from(b.next()?).to_digit(16);
            match c {
                b'%' => aus.push((hex(&mut b).unwrap_or(0) * 16 + hex(&mut b).unwrap_or(0)) as u8),
                c => aus.push(c),
            }
        }
        String::from_utf8_lossy(&aus).into_owned()
    };
    text.split('&').filter_map(|p| p.split_once('=')).map(|(k, v)| (k.into(), klar(v))).collect()
}

impl Probe {
    pub fn neu(uhr: Box<dyn Fn() -> f64>) -> Self {
        let start = uhr();
        let snap = ("vor-update".into(), t!("Vor dem Update auf die neue Version").into(), start - 5.0 * TAG);
        Self { uhr, start, arbeiten: vec![], an: HashMap::new(), snaps: HashMap::from([(100, vec![snap])]) }
    }

    fn laeuft(&self, g: &Gast) -> bool {
        self.an.get(&g.1).map_or(g.6 > 0.0, |a| a.0)
    }

    fn beginnen(&mut self, server: &str, typ: &'static str, ziel: &str, dauer: f64, wirkung: Wirkung) -> Value {
        let beginn = (self.uhr)();
        let id = format!("UPID:{server}:{:08X}:{typ}:{ziel}:demo@pve!probe:", self.arbeiten.len() + 1);
        self.arbeiten.push(Arbeit {
            id: id.clone(),
            server: server.into(),
            typ,
            ziel: ziel.into(),
            beginn,
            ende: beginn + dauer,
            wirkung: Some(wirkung),
        });
        id.into()
    }

    fn nachziehen(&mut self, jetzt: f64) {
        for a in self.arbeiten.iter_mut().filter(|a| a.ende <= jetzt) {
            match a.wirkung.take() {
                Some(Wirkung::An(nummer, an)) => {
                    self.an.insert(nummer, (an, a.ende));
                }
                Some(Wirkung::SnapDazu(nummer, name, notiz)) => {
                    self.snaps.entry(nummer).or_default().push((name, notiz, a.beginn))
                }
                Some(Wirkung::SnapWeg(nummer, name)) => self.snaps.entry(nummer).or_default().retain(|s| s.0 != name),
                Some(Wirkung::Nichts) | None => {}
            }
        }
    }

    fn tun(&mut self, verb: &str, worte: &[&str], f: &HashMap<String, String>) -> Option<Value> {
        let feld = |k: &str| f.get(k).cloned().unwrap_or_default();
        match *worte {
            ["nodes", server, "status"] => {
                self.beginnen(server, "reboot", "", 3.0, Wirkung::Nichts);
                Some(Value::Null)
            }
            ["nodes", server, "vzdump"] => Some(self.beginnen(server, "vzdump", &feld("vmid"), BACKUP, Wirkung::Nichts)),
            ["nodes", server, art, nummer, ref rest @ ..] => {
                let n = nummer.parse().ok()?;
                let vm = art == "qemu";
                let typ = |a, b| if vm { a } else { b };
                Some(match *rest {
                    ["status", "start"] => self.beginnen(server, typ("qmstart", "vzstart"), nummer, 3.0, Wirkung::An(n, true)),
                    ["status", "shutdown"] => {
                        self.beginnen(server, typ("qmshutdown", "vzshutdown"), nummer, 5.0, Wirkung::An(n, false))
                    }
                    ["status", "reboot"] => self.beginnen(server, typ("qmreboot", "vzreboot"), nummer, 5.0, Wirkung::An(n, true)),
                    ["status", "stop"] => self.beginnen(server, typ("qmstop", "vzstop"), nummer, 1.5, Wirkung::An(n, false)),
                    ["snapshot"] => {
                        let w = Wirkung::SnapDazu(n, feld("snapname"), feld("description"));
                        self.beginnen(server, typ("qmsnapshot", "vzsnapshot"), nummer, 3.0, w)
                    }
                    ["snapshot", _, "rollback"] => {
                        // Wie echt: Ohne gesicherten Arbeitsspeicher ist die Maschine danach aus.
                        self.beginnen(server, typ("qmrollback", "vzrollback"), nummer, 4.0, Wirkung::An(n, false))
                    }
                    ["snapshot", name] if verb == "DELETE" => self.beginnen(
                        server,
                        typ("qmdelsnapshot", "vzdelsnapshot"),
                        nummer,
                        2.0,
                        Wirkung::SnapWeg(n, name.into()),
                    ),
                    _ => return None,
                })
            }
            _ => None,
        }
    }

    fn zeigen(&self, worte: &[&str], f: &HashMap<String, String>, jetzt: f64) -> Option<Value> {
        let gast = |nummer: &str| GAESTE.iter().find(|g| g.1.to_string() == nummer);
        match *worte {
            ["cluster", "resources"] => Some(self.alles(jetzt)),
            ["access", "permissions"] => {
                Some(json!({"/": {"VM.PowerMgmt": 1, "VM.Snapshot": 1, "VM.Backup": 1, "Sys.PowerMgmt": 1}}))
            }
            ["nodes", server, "storage"] if server == "nord-01" => {
                Some(json!([{"storage": "backups", "active": 1}, {"storage": "aussenlager", "active": 1}]))
            }
            ["nodes", _, "storage"] => Some(json!([{"storage": "backups", "active": 1}])),
            ["nodes", server, "tasks"] => Some(self.aufgaben(server, f.get("typefilter").is_some(), jetzt)),
            ["nodes", _, "tasks", id, "status"] => {
                let a = self.arbeiten.iter().find(|a| a.id == id)?;
                Some(if a.ende > jetzt { json!({"status": "running"}) } else { json!({"status": "stopped", "exitstatus": "OK"}) })
            }
            ["nodes", _, "tasks", id, "log"] => {
                let a = self.arbeiten.iter().find(|a| a.id == id)?;
                let teil = ((jetzt - a.beginn) / (a.ende - a.beginn) * 100.0).clamp(0.0, 100.0) as i64;
                Some(json!([{"n": teil + 1, "t": format!("INFO: {teil:3}% (von erfundenen Daten)")}]))
            }
            ["nodes", _, _, nummer, "status", "current"] => {
                Some(json!({"status": if self.laeuft(gast(nummer)?) { "running" } else { "stopped" }}))
            }
            ["nodes", _, _, nummer, "snapshot"] => {
                let da = self.snaps.get(&nummer.parse().ok()?).cloned().unwrap_or_default();
                let mut l: Vec<Value> = da.iter().map(|s| json!({"name": s.0, "description": s.1, "snaptime": s.2})).collect();
                l.push(json!({"name": "current"}));
                Some(l.into())
            }
            ["nodes", server, ref rest @ .., "rrddata"] => {
                let schritt = match f.get("timeframe").map(String::as_str) {
                    Some("day") => 1_200.0,
                    Some("week") => 10_080.0,
                    Some("month") => 43_200.0,
                    _ => 60.0,
                };
                let g = rest.last().and_then(|n| gast(n));
                let saat = g.map_or(server.len() as f64 + f64::from(server.ends_with('2')), |g| f64::from(g.1));
                let (cpu, ram, gross) = g.map_or((0.2, 0.61, 64.0), |g| (g.7, g.6, g.5));
                let punkte = (0..70).map(|i| {
                    let zeit = jetzt - f64::from(69 - i) * schritt;
                    let last = (cpu * (1.0 + welle(saat, zeit) * 0.5)).max(0.0);
                    let belegt = gross * GB * (ram + welle(saat + 5.0, zeit) * 0.02).clamp(0.0, 0.98);
                    json!({"time": zeit, "cpu": last, "mem": belegt, "maxmem": gross * GB})
                });
                Some(punkte.collect::<Vec<_>>().into())
            }
            _ => None,
        }
    }

    fn alles(&self, jetzt: f64) -> Value {
        let dauer = jetzt - self.start + 41.0 * TAG;
        let mut l = vec![];
        for (i, name) in ["nord-01", "nord-02"].iter().enumerate() {
            let gross = 64.0 * (i + 1) as f64;
            let cpu = 0.16 + 0.09 * i as f64 + welle(i as f64, jetzt) * 0.04;
            l.push(json!({"id": format!("node/{name}"), "type": "node", "node": name, "status": "online", "cpu": cpu,
                "maxcpu": 16 + i * 8, "mem": gross * 0.61 * GB, "maxmem": gross * GB, "disk": 38.0 * GB,
                "maxdisk": 94.0 * GB, "uptime": dauer}));
        }
        for g in &GAESTE {
            let an = self.laeuft(g);
            let seit = self.an.get(&g.1).map_or(dauer, |a| jetzt - a.1);
            let cpu = if an { (g.7.max(0.03) * (1.0 + welle(f64::from(g.1), jetzt) * 0.4)).max(0.005) } else { 0.0 };
            let ram = if an { g.5 * if g.6 > 0.0 { g.6 } else { 0.4 } } else { 0.0 };
            l.push(json!({"id": format!("{}/{}", g.2, g.1), "type": g.2, "node": g.3, "name": g.0, "vmid": g.1,
                "status": if an { "running" } else { "stopped" }, "cpu": cpu, "maxcpu": g.4, "mem": ram * GB,
                "maxmem": g.5 * GB, "disk": if g.2 == "lxc" { 21.0 * GB } else { 0.0 }, "maxdisk": 120.0 * GB,
                "uptime": if an { seit } else { 0.0 }}));
        }
        for (name, belegt, gross) in [("vm-speicher", 1_690.0, 1_860.0), ("backups", 5_120.0, 10_990.0), ("local", 38.0, 94.0)] {
            l.push(json!({"id": format!("storage/nord-01/{name}"), "type": "storage", "node": "nord-01", "storage": name,
                "status": "available", "disk": belegt * GB, "maxdisk": gross * GB}));
        }
        l.into()
    }

    fn aufgaben(&self, server: &str, nur_backups: bool, jetzt: f64) -> Value {
        let eigene = self.arbeiten.iter().rev().filter(|a| a.server == server && (!nur_backups || a.typ == "vzdump")).map(|a| {
            let mut v = json!({"upid": a.id, "type": a.typ, "id": a.ziel, "starttime": a.beginn});
            if a.ende <= jetzt {
                v["endtime"] = a.ende.into();
                v["status"] = "OK".into();
            }
            v
        });
        let nacht = (self.start / TAG).floor() * TAG + 3_600.0;
        let alte = (0..6).map(|i| nacht - f64::from(i) * TAG).filter(|b| *b + 4_300.0 < jetzt).take(5);
        let alte = alte.filter(|_| server == "nord-01").enumerate().map(|(i, beginn)| {
            let gut = i != 3;
            json!({"upid": format!("UPID:nord-01:{beginn}"), "type": "vzdump", "id": "", "starttime": beginn,
                "endtime": beginn + if gut { 4_300.0 } else { 240.0 }, "status": if gut { "OK" } else { t!("kein Platz mehr") }})
        });
        let updates = (server == "nord-02" && !nur_backups).then(|| {
            json!({"upid": "UPID:nord-02:apt", "type": "aptupdate", "id": "", "starttime": nacht + 7_000.0 - TAG,
                "endtime": nacht + 7_012.0 - TAG, "status": "OK"})
        });
        eigene.chain(alte).chain(updates).collect::<Vec<_>>().into()
    }
}

impl Leitung for Probe {
    fn senden(&mut self, frage: &Frage) -> Erg<Antwort> {
        let jetzt = (self.uhr)();
        self.nachziehen(jetzt);
        let (pfad, suche) = frage.pfad.split_once('?').unwrap_or((frage.pfad, ""));
        let klar: Vec<String> = pfad
            .trim_start_matches("/api2/json/")
            .split('/')
            .map(|w| felder(&format!("w={w}")).remove("w").unwrap_or_default())
            .collect();
        let worte: Vec<&str> = klar.iter().map(String::as_str).collect();
        let verb = frage.verb.unwrap_or("GET");
        let daten = match verb {
            "GET" => self.zeigen(&worte, &felder(suche), jetzt),
            _ => self.tun(verb, &worte, &felder(frage.inhalt.map_or("", |i| i.1))),
        };
        Ok(match daten {
            Some(d) => Antwort { status: 200, text: json!({"data": d}).to_string(), ..Default::default() },
            None => Antwort { status: 404, ..Default::default() },
        })
    }
}

/// Die Webseiten der Demo.
pub fn seiten() -> Vec<Seite> {
    [("Webseite", "www.nordwind.example"), ("Kundenportal", "portal.nordwind.example"), ("Webmail", "mail.nordwind.example")]
        .into_iter()
        .zip(1..)
        .map(|((name, adresse), nr)| Seite { nr, name: t!(name).into(), adresse: adresse.into() })
        .collect()
}

/// Wie es ihnen geht, ohne nachzusehen.
pub fn seitenstand(s: &Seite, jetzt: i64) -> Seitenstand {
    let (millis, tage) = match s.nr {
        1 => (84, 71),
        2 => (131, 6),
        _ => (62, 48),
    };
    Seitenstand { ok: true, text: t!("Erreichbar").into(), millis, ablauf: Some(jetzt + tage * 86_400 + 3_600), fehlt: 0 }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proxmox::{Client, Rahmen, Schalten};
    use deskpulse_kern::{datum::Datum, systeme::Maschine};
    use std::{cell::Cell, rc::Rc};

    fn aufbau() -> (Client, Rc<Cell<f64>>) {
        let zeit = Rc::new(Cell::new(1_798_033_500.0));
        let z = zeit.clone();
        (Client::mit(Box::new(Probe::neu(Box::new(move || z.get()))), ""), zeit)
    }

    fn gast(c: &mut Client, name: &str) -> Maschine {
        c.farm().unwrap().gaeste.into_iter().find(|m| m.name == name).unwrap()
    }

    #[test]
    fn zeigt_alles() {
        let (mut c, _) = aufbau();
        let f = c.farm().unwrap();
        assert_eq!((f.server.len(), f.gaeste.len(), f.speicher.len()), (2, 8, 3));
        assert_eq!(f.warnungen().iter().map(|w| w.0.as_str()).collect::<Vec<_>>(), ["vm-speicher läuft voll"]);
        assert!(f.backups().count() >= 4 && f.aufgaben.len() > f.backups().count());
        for m in f.server.iter().chain(&f.gaeste) {
            assert_eq!(c.verlauf(m, Rahmen::Woche).unwrap().len(), 70, "{}", m.name);
        }
        assert_eq!(c.rechte().unwrap().nur_ansehen(), false);
    }

    #[test]
    fn schalten_wirkt_erst_am_ende() {
        let (mut c, zeit) = aufbau();
        let m = gast(&mut c, "wiki");
        let id = c.schalten(&m, Schalten::Herunterfahren).unwrap().unwrap();
        assert_eq!(c.ergebnis(&m.server, &id), Ok(None));
        assert!(gast(&mut c, "wiki").laeuft);
        zeit.set(zeit.get() + 6.0);
        assert_eq!(c.ergebnis(&m.server, &id), Ok(Some("OK".into())));
        assert!(!gast(&mut c, "wiki").laeuft && !c.laeuft(&m).unwrap());
    }

    #[test]
    fn snapshots_und_backup() {
        let (mut c, zeit) = aufbau();
        let m = gast(&mut c, "tickets");
        assert_eq!(c.snapshots(&m).unwrap().len(), 1);
        c.snapshot(&m, crate::zeit::Zeit::neu(Datum(20_000), 0), 1, "Für später").unwrap();
        zeit.set(zeit.get() + 4.0);
        let s = c.snapshots(&m).unwrap();
        assert_eq!((s.len(), s[0].notiz.as_str()), (2, "Für später"));
        c.snapshot_loeschen(&m, &s[0].name).unwrap();
        zeit.set(zeit.get() + 4.0);
        assert_eq!(c.snapshots(&m).unwrap().len(), 1);
        assert_eq!(c.backupziele("nord-01").unwrap(), ["aussenlager", "backups"]);
        let vorher = c.farm().unwrap().backups().count();
        let id = c.backup(&m, "backups").unwrap();
        zeit.set(zeit.get() + 10.0);
        let (teil, ab) = c.fortschritt(&m.server, &id, 0).unwrap();
        assert!(teil == Some(0.4) && ab > 0);
        let f = c.farm().unwrap();
        // Die alten bleiben.
        assert!(f.backups().count() == vorher + 1 && f.backups().next().unwrap().laeuft());
    }
}
