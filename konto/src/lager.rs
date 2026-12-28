//! Mails der letzten Monate auf diesem PC, zum Lesen ohne Verbindung.
//!
//! Jede Datei verschlüsselt Windows (DPAPI) für den, der angemeldet ist. Eine Kopie auf einem anderen PC
//! oder unter einem anderen Konto lässt sich nicht öffnen. Im Dateinamen steht nur eine Nummer.
//! Anhänge bleiben auf dem Server, geändert wird hier nichts.

use crate::{
    Abwesend, Aufgabe, Brief, Eintrag, Erg, Fehler, Kontakt, Kopf, Ordner, Person, Raum, Server, Spanne, Stueck, Treffer,
    anzeige, verzeichnis::Ich, zeit::Zeit,
};
use deskpulse_kern::{
    ablage,
    datum::Datum,
    frei::Zeitraum,
    html,
    mail::{Art, Filter, Inhalt, Reihe, Sortierung},
    suche::Frage,
};
use deskpulse_kern::{t, tf};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    collections::{HashMap, HashSet},
    fs, io,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::{HLOCAL, LocalFree},
        Security::Cryptography::{CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData},
        Storage::FileSystem::GetDiskFreeSpaceExW,
    },
    core::PCWSTR,
};

/// So weit reicht es zurück.
pub const MONATE: i32 = 6;
/// Mehr nimmt es sich auf der Platte nicht. Die neuesten kommen zuerst.
const PLATZ: u64 = 3 << 30;
/// So viel muss auf der Platte frei bleiben, sonst legt es nichts mehr dazu.
const FREI: u64 = 5 << 30;
/// Zeigt ein Ordner dieselben Zahlen wie zuletzt, liest die App seine Liste erst nach dieser Zeit wieder.
/// Neue Fahnen und Kategorien von anderswo stehen ohne Verbindung also so viel später da.
const GLEICH_BIS: Duration = Duration::from_secs(4 * 3600);
/// Köpfe je Anfrage.
const SEITE: usize = 200;
/// Nach so vielen Mails steht auch das Verzeichnis wieder auf der Platte.
const SICHERN: usize = 250;
/// Oder nach dieser Zeit. Geht die App zu, fehlt höchstens das, was danach kam.
const SICHERN_NACH: Duration = Duration::from_secs(30);
/// Nach so vielen Mails ohne Antwort liegt es am Server und nicht an der Mail.
const PANNEN: usize = 3;
/// Länger sucht niemand gern.
const SUCHZEIT: Duration = Duration::from_secs(8);

const VERZEICHNIS: &str = "verzeichnis";

#[derive(Default, Serialize, Deserialize)]
struct Stand {
    name: String,
    adresse: String,
    ordner: Vec<Ordner>,
    mails: HashMap<String, Post>,
    naechste: u64,
    /// Wann die Listen zuletzt so waren wie auf dem Server.
    zeit: Option<Zeit>,
    /// Mit ihren Farben, sonst sähen sie ohne Verbindung anders aus.
    #[serde(default)]
    kategorien: Vec<(String, i32)>,
}

#[derive(Serialize, Deserialize)]
struct Post {
    ordner: String,
    kopf: Kopf,
    /// Der Platz in der Liste vom Server, die neueste zuerst. Der Kopf kennt nur Minuten.
    #[serde(default)]
    rang: usize,
    /// Die Nummer der Datei und wie groß sie ist.
    datei: Option<(u64, u64)>,
    /// Ließ sich nicht holen. Erst nach dem nächsten Start versucht die App es wieder.
    #[serde(skip)]
    unlesbar: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Zustand {
    pub mails: usize,
    /// So viele davon sind ganz da.
    pub da: usize,
    pub byte: u64,
    pub zeit: Option<Zeit>,
}

/// Was der Abgleich vom Server wissen will.
#[derive(Clone, Debug, PartialEq)]
pub enum Bedarf {
    Ordner,
    /// Welcher Ordner, ab welcher Mail.
    Liste(String, usize),
    Mails(Vec<String>),
}

/// So viele Köpfe und Mails kommen im Hintergrund auf einmal.
pub const LISTE: usize = 50;
const PAKET: usize = 20;

/// Woher der Abgleich seine Mails hat: vom Server oder aus dem, was schon geholt ist.
pub trait Quelle {
    fn kategorien(&mut self) -> Erg<Vec<(String, i32)>>;
    fn liste(&mut self, ordner: &str, ab: usize) -> Erg<Stueck>;
    fn eine(&mut self, id: &str) -> Erg<Brief>;
}

impl<S: Server + ?Sized> Quelle for S {
    fn kategorien(&mut self) -> Erg<Vec<(String, i32)>> {
        Server::kategorien(self)
    }
    fn liste(&mut self, ordner: &str, ab: usize) -> Erg<Stueck> {
        self.mails(ordner, ab, SEITE)
    }
    fn eine(&mut self, id: &str) -> Erg<Brief> {
        self.mail(id)
    }
}

pub struct Lager {
    ort: PathBuf,
    stand: Stand,
    /// Wann die Liste eines Ordners zuletzt ganz gelesen war.
    gelesen: HashMap<String, Instant>,
    /// Immer `PLATZ`, nur die Tests haben weniger.
    platz: u64,
}

/// Ein Vergleich mit dem Server, Stück für Stück. Dazwischen kommt dran, worauf jemand wartet.
pub struct Abgleich {
    ab: Datum,
    ordner: Vec<Ordner>,
    /// Welcher Ordner gerade dran ist und ab welcher Mail.
    wo: (usize, usize),
    neu: HashMap<String, (String, Kopf, usize)>,
    /// Ordner, die der Server gerade nicht zeigt. Was von ihnen da ist, bleibt.
    stumm: HashSet<String>,
    /// Ordner, in denen sich nichts getan hat. Auch von ihnen bleibt alles, ohne zu fragen.
    gleich: HashSet<String>,
    /// Was noch fehlt, die neueste hinten. Nichts, solange die Köpfe laufen.
    fehlen: Option<Vec<String>>,
    seit: usize,
    gesichert: Instant,
    /// So oft kam zuletzt hintereinander keine Antwort.
    pannen: usize,
}

/// Freier Platz dort, wo der Ordner liegt. Sagt Windows nichts, gilt es als genug.
fn frei(ort: &Path) -> u64 {
    let ort = crate::netz::breit(&ort.to_string_lossy());
    let mut frei = u64::MAX;
    // SAFETY: Der Pfad endet mit 0 und lebt länger als der Aufruf, `frei` ist ein gültiger, eigener Wert.
    let da = unsafe { GetDiskFreeSpaceExW(PCWSTR(ort.as_ptr()), Some(&mut frei), None, None) };
    if da.is_ok() { frei } else { u64::MAX }
}

fn platte(e: &io::Error) -> Fehler {
    Fehler::Fehlt(tf!("Auf diesem PC ließ sich nichts speichern: {e}"; e))
}

fn kaputt() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, t!("Windows öffnet die Datei nicht"))
}

/// `zu`: verschlüsseln, sonst öffnen.
fn dpapi(daten: &[u8], zu: bool) -> io::Result<Vec<u8>> {
    let ein = CRYPT_INTEGER_BLOB { cbData: u32::try_from(daten.len()).map_err(|_| kaputt())?, pbData: daten.as_ptr().cast_mut() };
    let mut aus = CRYPT_INTEGER_BLOB::default();
    // SAFETY: Windows liest nur aus `ein`. `aus` legt Windows an, es wird kopiert und danach freigegeben.
    unsafe {
        if zu {
            CryptProtectData(&ein, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut aus)
        } else {
            CryptUnprotectData(&ein, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut aus)
        }
        .map_err(|_| kaputt())?;
        if aus.pbData.is_null() {
            return Ok(vec![]);
        }
        let kopie = std::slice::from_raw_parts(aus.pbData, aus.cbData as usize).to_vec();
        LocalFree(Some(HLOCAL(aus.pbData.cast())));
        Ok(kopie)
    }
}

/// Erst daneben, dann tauschen: Ein Absturz hinterlässt keine halbe Datei. Zurück kommt die Größe.
fn schreiben<T: Serialize>(datei: &Path, wert: &T) -> io::Result<u64> {
    let daten = dpapi(&serde_json::to_vec(wert)?, true)?;
    let daneben = datei.with_extension("neu");
    fs::write(&daneben, &daten)?;
    ablage::umbenennen(&daneben, datei)?;
    Ok(daten.len() as u64)
}

fn lesen<T: DeserializeOwned>(datei: &Path) -> io::Result<T> {
    Ok(serde_json::from_slice(&dpapi(&ablage::lesen(datei)?, false)?)?)
}

/// Eine einzelne Datei, die nur dieses Windows-Konto lesen kann. Sie übersteht auch einen Stromausfall.
pub fn geheim_sichern<T: Serialize>(datei: &Path, wert: &T) -> io::Result<()> {
    if let Some(ordner) = datei.parent() {
        fs::create_dir_all(ordner)?;
    }
    let daneben = datei.with_extension("neu");
    let mut f = fs::File::create(&daneben)?;
    io::Write::write_all(&mut f, &dpapi(&serde_json::to_vec(wert)?, true)?)?;
    f.sync_all()?;
    drop(f);
    ablage::umbenennen(&daneben, datei)
}

pub fn geheim_lesen<T: DeserializeOwned>(datei: &Path) -> io::Result<T> {
    lesen(datei)
}

/// Alle Räume der Firma. Sie ändern sich selten, und jede Frage danach kostet die Domäne viel.
#[derive(Serialize, Deserialize)]
struct Raumliste {
    /// Für welche Firma.
    firma: String,
    /// Sekunden seit 1970. Danach holt die App sie neu.
    bis: u64,
    raeume: Vec<Raum>,
}

const TAG: u64 = 24 * 3600;

fn sekunden() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// Die gemerkte Liste, solange sie gilt. Sonst fragt es und merkt sie sich drei bis sechs Tage,
/// jeder PC anders. Kommt nichts, ist die alte besser als keine.
pub(crate) fn raeume_gemerkt(datei: &Path, firma: &str, fragen: impl FnOnce() -> Erg<Vec<Raum>>) -> Erg<Vec<Raum>> {
    let alt = lesen::<Raumliste>(datei).ok().filter(|l| l.firma == firma);
    let jetzt = sekunden();
    let alt = match alt {
        // Ging die Uhr einmal falsch, gilt die Liste nicht bis in alle Ewigkeit.
        Some(l) if (jetzt..=jetzt + 6 * TAG).contains(&l.bis) => return Ok(l.raeume),
        alt => alt,
    };
    match (fragen(), alt) {
        (Ok(r), _) if !r.is_empty() => {
            let bis = jetzt + crate::ruhe::gestreut(Duration::from_secs(3 * TAG)).as_secs();
            let l = Raumliste { firma: firma.into(), bis, raeume: r };
            let _ = schreiben(datei, &l);
            Ok(l.raeume)
        }
        (_, Some(l)) => Ok(l.raeume),
        (r, None) => r,
    }
}

impl Lager {
    /// Was schon da ist. Lässt es sich nicht lesen, fängt es leer an.
    pub fn oeffnen(ort: &Path) -> Erg<Self> {
        fs::create_dir_all(ort).map_err(|e| platte(&e))?;
        let stand = match lesen(&ort.join(VERZEICHNIS)) {
            Ok(s) => Some(s),
            Err(e) if matches!(e.kind(), io::ErrorKind::NotFound | io::ErrorKind::InvalidData | io::ErrorKind::UnexpectedEof) => {
                None
            }
            // Ein anderes Programm hält sie fest. Deshalb gleich alles neu zu laden, wäre falsch.
            Err(e) => return Err(platte(&e)),
        };
        let leer = stand.is_none();
        let mut l = Self { ort: ort.into(), stand: stand.unwrap_or_default(), gelesen: HashMap::new(), platz: PLATZ };
        if leer {
            l.leeren()?;
        } else {
            l.aufraeumen()?;
        }
        Ok(l)
    }

    /// Alles weg. Es darf auch schon fehlen.
    pub fn loeschen(ort: &Path) -> Erg<()> {
        match fs::remove_dir_all(ort) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(platte(&e)),
            _ => Ok(()),
        }
    }

    /// Ging die App mittendrin zu, liegen Dateien da, die im Verzeichnis fehlen. Oder andersherum, dann holt sie die wieder.
    fn aufraeumen(&mut self) -> Erg<()> {
        let mut da: HashMap<String, PathBuf> = HashMap::new();
        for d in fs::read_dir(&self.ort).map_err(|e| platte(&e))? {
            let d = d.map_err(|e| platte(&e))?;
            da.insert(d.file_name().to_string_lossy().into_owned(), d.path());
        }
        da.remove(VERZEICHNIS);
        for p in self.stand.mails.values_mut() {
            p.datei = p.datei.filter(|(n, _)| da.remove(&n.to_string()).is_some());
        }
        for d in da.values() {
            let _ = fs::remove_file(d);
        }
        Ok(())
    }

    /// Ist es voll, gehen alte Mails für neuere. Nichts geht, wenn hier schon alles neuer ist als diese.
    fn platz_machen(&mut self, fuer: Zeit, byte: u64) -> bool {
        if byte == 0 {
            return true;
        }
        let mut alte: Vec<_> = self
            .stand
            .mails
            .values()
            .filter(|p| p.kopf.eingang < fuer)
            .filter_map(|p| Some((p.kopf.eingang, p.datei?)))
            .collect();
        alte.sort_unstable();
        let (mut weg, mut summe) = (HashSet::new(), 0);
        for (_, (n, b)) in alte {
            if summe >= byte {
                break;
            }
            summe += b;
            weg.insert(n);
        }
        if summe < byte {
            return false;
        }
        for p in self.stand.mails.values_mut() {
            p.datei = p.datei.filter(|(n, _)| !weg.contains(n));
        }
        // Geht die App jetzt zu, fehlt die Datei nur. Das bringt der nächste Start in Ordnung.
        for n in weg {
            let _ = fs::remove_file(self.brief(n));
        }
        true
    }

    fn leeren(&mut self) -> Erg<()> {
        self.stand = Stand::default();
        self.gelesen.clear();
        Self::loeschen(&self.ort)?;
        fs::create_dir_all(&self.ort).map_err(|e| platte(&e))
    }

    /// Gehört es jemand anderem, fängt es neu an.
    pub fn fuer(&mut self, ich: &Ich) -> Erg<()> {
        if !self.stand.adresse.is_empty() && !self.stand.adresse.eq_ignore_ascii_case(&ich.adresse) {
            self.leeren()?;
        }
        (self.stand.name, self.stand.adresse) = (ich.name.clone(), ich.adresse.clone());
        Ok(())
    }

    /// Wem es gehört. Nichts, solange noch keine Mail da ist.
    pub fn ich(&self) -> Option<Ich> {
        let s = &self.stand;
        (!s.mails.is_empty()).then(|| Ich { name: s.name.clone(), adresse: s.adresse.clone() })
    }

    pub fn zustand(&self) -> Zustand {
        let da = || self.stand.mails.values().filter_map(|p| p.datei);
        Zustand {
            mails: self.stand.mails.values().filter(|p| !p.unlesbar).count(),
            da: da().count(),
            byte: da().map(|(_, b)| b).sum(),
            zeit: self.stand.zeit,
        }
    }

    fn brief(&self, nummer: u64) -> PathBuf {
        self.ort.join(nummer.to_string())
    }

    fn sichern(&self) -> Erg<()> {
        schreiben(&self.ort.join(VERZEICHNIS), &self.stand).map(|_| ()).map_err(|e| platte(&e))
    }

    /// `ordner`: die aus dem eigenen Postfach. Gelöschtes und Junk bleiben draußen.
    pub fn abgleich(&self, heute: Datum, ordner: Vec<Ordner>) -> Abgleich {
        let gleich = ordner.iter().filter(|o| {
            let alt = self.stand.ordner.iter().find(|a| a.id == o.id);
            self.gelesen.get(&o.id).is_some_and(|g| g.elapsed() < GLEICH_BIS)
                && alt.is_some_and(|a| (a.gesamt, a.ungelesen) == (o.gesamt, o.ungelesen))
        });
        Abgleich {
            gleich: gleich.map(|o| o.id.clone()).collect(),
            ab: heute.plus_monate(-MONATE),
            ordner: ordner.into_iter().filter(|o| !matches!(o.art, Art::Geloescht | Art::Junk)).collect(),
            wo: (0, 0),
            neu: HashMap::new(),
            stumm: HashSet::new(),
            fehlen: None,
            seit: 0,
            gesichert: Instant::now(),
            pannen: 0,
        }
    }

    /// Was `schritt` als Nächstes braucht. So kann es jemand vorher über eine andere Leitung holen.
    pub fn braucht(&self, a: &Abgleich) -> Option<Bedarf> {
        match &a.fehlen {
            None => {
                let o = a.ordner.iter().enumerate().skip(a.wo.0).find(|(_, o)| !a.gleich.contains(&o.id));
                // Kleinere Stücke als sonst: Über dieselbe Leitung kommt auch, was gleich jemand liest.
                o.map(|(i, o)| Bedarf::Liste(o.id.clone(), if i == a.wo.0 { a.wo.1 } else { 0 }))
            }
            Some(f) => (!f.is_empty()).then(|| Bedarf::Mails(f.iter().rev().take(PAKET).cloned().collect())),
        }
    }

    /// Eine Anfrage an den Server. Sagt, ob danach alles da ist.
    pub fn schritt<Q: Quelle + ?Sized>(&mut self, a: &mut Abgleich, server: &mut Q, jetzt: Zeit) -> Erg<bool> {
        let Some(fehlen) = &mut a.fehlen else {
            while a.ordner.get(a.wo.0).is_some_and(|o| a.gleich.contains(&o.id)) {
                a.wo = (a.wo.0 + 1, 0);
            }
            let Some(o) = a.ordner.get(a.wo.0) else {
                self.stand.zeit = Some(jetzt);
                if let Ok(k) = server.kategorien() {
                    self.stand.kategorien = k;
                }
                self.uebernehmen(a)?;
                return Ok(false);
            };
            let id = o.id.clone();
            match server.liste(&id, a.wo.1) {
                Ok(s) => {
                    let ende = s.ende || s.mails.is_empty() || s.mails.iter().any(|k| k.eingang.tag < a.ab);
                    let ab = a.wo.1;
                    a.wo = if ende { (a.wo.0 + 1, 0) } else { (a.wo.0, a.wo.1 + s.mails.len()) };
                    let mit_rang = s.mails.into_iter().zip(ab..).filter(|(k, _)| k.eingang.tag >= a.ab);
                    a.neu.extend(mit_rang.map(|(k, rang)| (k.id.clone(), (id.clone(), k, rang))));
                }
                Err(Fehler::Fehlt(_) | Fehler::Abgelehnt(..)) => {
                    a.stumm.insert(id);
                    a.wo = (a.wo.0 + 1, 0);
                }
                Err(f) => return Err(f),
            }
            return Ok(false);
        };
        let naechste = fehlen.pop();
        let eingang = naechste.as_ref().and_then(|id| self.stand.mails.get(id)).map(|p| p.kopf.eingang);
        // Ein Stück mehr als nötig, sonst wäre es nach jeder Mail wieder voll.
        let zu_viel = match self.zustand().byte {
            b if b >= self.platz => b - self.platz + self.platz / 100 + 1,
            _ if frei(&self.ort) < FREI => 1,
            _ => 0,
        };
        // Fast voll: Was älter ist als alles hier, bleibt weg. Sonst holte sie nach jeder neuen Mail wieder, was sie dafür wegwarf.
        let voll = self.zustand().byte >= self.platz - self.platz / 50;
        let aelteste = self.stand.mails.values().filter(|p| p.datei.is_some()).map(|p| p.kopf.eingang).min();
        let zu_alt = voll && eingang < aelteste;
        let Some(id) = naechste.filter(|_| !zu_alt && eingang.is_none_or(|z| self.platz_machen(z, zu_viel))) else {
            self.sichern()?;
            return Ok(true);
        };
        // Stolpert die App über diese Mail, versucht sie es nicht bei jedem Mal wieder.
        let Some(p) = self.stand.mails.get_mut(&id) else { return Ok(false) };
        p.unlesbar = true;
        match server.eine(&id) {
            Ok(b) => {
                a.pannen = 0;
                let nummer = self.stand.naechste;
                let byte = schreiben(&self.brief(nummer), &(&id, &b)).map_err(|e| platte(&e))?;
                self.stand.naechste += 1;
                if let Some(p) = self.stand.mails.get_mut(&id) {
                    (p.datei, p.unlesbar) = (Some((nummer, byte)), false);
                }
            }
            Err(f @ (Fehler::Netz(_) | Fehler::Anmeldung | Fehler::Unsicher(_))) => {
                if let Some(p) = self.stand.mails.get_mut(&id) {
                    p.unlesbar = false;
                }
                // Scheitert nur diese eine, sollen die älteren nicht ewig auf sie warten.
                a.pannen += 1;
                if a.pannen >= PANNEN || !matches!(f, Fehler::Netz(_)) {
                    self.sichern()?;
                    return Err(f);
                }
            }
            Err(_) => a.pannen = 0,
        }
        a.seit += 1;
        if a.seit >= SICHERN || a.gesichert.elapsed() >= SICHERN_NACH {
            (a.seit, a.gesichert) = (0, Instant::now());
            self.sichern()?;
        }
        Ok(false)
    }

    /// Alle Köpfe sind da: Was auf dem Server fehlt oder zu alt ist, geht auch hier.
    fn uebernehmen(&mut self, a: &mut Abgleich) -> Erg<()> {
        let mut weg = vec![];
        self.stand.mails.retain(|id, p| {
            let bleibt = a.neu.contains_key(id)
                || ((a.stumm.contains(&p.ordner) || a.gleich.contains(&p.ordner)) && p.kopf.eingang.tag >= a.ab);
            if !bleibt {
                weg.extend(p.datei.map(|(n, _)| n));
            }
            bleibt
        });
        for (id, (ordner, kopf, rang)) in std::mem::take(&mut a.neu) {
            match self.stand.mails.get_mut(&id) {
                Some(p) => {
                    // An einem Entwurf schreibt jemand vielleicht weiter.
                    if p.kopf.eingang != kopf.eingang || p.kopf.vorschau != kopf.vorschau || p.kopf.betreff != kopf.betreff {
                        weg.extend(p.datei.take().map(|(n, _)| n));
                    }
                    (p.ordner, p.kopf, p.rang) = (ordner, kopf, rang);
                }
                None => drop(self.stand.mails.insert(id, Post { ordner, kopf, rang, datei: None, unlesbar: false })),
            }
        }
        self.stand.ordner.clone_from(&a.ordner);
        for o in a.ordner.iter().filter(|o| !a.stumm.contains(&o.id) && !a.gleich.contains(&o.id)) {
            self.gelesen.insert(o.id.clone(), Instant::now());
        }
        self.sichern()?;
        // Erst danach, sonst zeigte das alte Verzeichnis nach einem Absturz auf Dateien, die fehlen.
        for n in weg {
            let _ = fs::remove_file(self.brief(n));
        }
        let mut fehlen: Vec<_> = self.stand.mails.iter().filter(|(_, p)| p.datei.is_none() && !p.unlesbar).collect();
        fehlen.sort_by_key(|(_, p)| p.kopf.eingang);
        a.fehlen = Some(fehlen.into_iter().map(|(id, _)| id.clone()).collect());
        Ok(())
    }

    /// Eine Mail, die hier genauso steht wie auf dem Server. Entwürfe und Einladungen ändern sich noch, die fehlen dabei.
    pub fn unveraendert(&self, id: &str) -> Option<Brief> {
        let ordner = &self.stand.mails.get(id)?.ordner;
        let entwurf = self.stand.ordner.iter().any(|o| o.id == *ordner && o.art == Art::Entwuerfe);
        self.holen(id).filter(|b| !entwurf && b.einladung.is_none())
    }

    /// Ob der Text dieser Mail hier liegt.
    pub fn liegt_da(&self, id: &str) -> bool {
        self.stand.mails.get(id).is_some_and(|p| p.datei.is_some())
    }

    fn holen(&self, id: &str) -> Option<Brief> {
        let (n, _) = self.stand.mails.get(id)?.datei?;
        // Eine vertauschte Datei darf nie unter einer anderen Mail stehen.
        lesen::<(String, Brief)>(&self.brief(n)).ok().filter(|(von, _)| von == id).map(|(_, b)| b)
    }
}

fn ohne_netz<T>() -> Erg<T> {
    Err(Fehler::Netz(t!("Das steht nur auf dem Server.").into()))
}

/// Ohne Verbindung steht es für den Server da, aber nur zum Lesen.
impl Server for Lager {
    fn version(&self) -> String {
        t!("Mails auf diesem PC").into()
    }

    fn ordner(&mut self) -> Erg<Vec<Ordner>> {
        let mut zahlen: HashMap<&str, (usize, usize)> = HashMap::new();
        for p in self.stand.mails.values() {
            let z = zahlen.entry(&p.ordner).or_default();
            *z = (z.0 + 1, z.1 + usize::from(!p.kopf.gelesen));
        }
        let mit = |o: &Ordner| {
            let (gesamt, ungelesen) = zahlen.get(o.id.as_str()).copied().unwrap_or_default();
            Ordner { gesamt, ungelesen, ..o.clone() }
        };
        Ok(self.stand.ordner.iter().map(mit).collect())
    }

    fn mails(&mut self, ordner: &str, ab: usize, anzahl: usize) -> Erg<Stueck> {
        self.mails_sortiert(ordner, Reihe::default(), ab, anzahl)
    }

    fn mails_sortiert(&mut self, ordner: &str, (nach, filter): (Sortierung, Filter), ab: usize, anzahl: usize) -> Erg<Stueck> {
        let hier = self.stand.mails.values().filter(|p| p.ordner == ordner);
        let mut alle: Vec<_> = hier.map(|p| (anzeige::mail(p.kopf.clone(), 0), p)).filter(|(m, _)| filter.passt(m)).collect();
        alle.sort_by(|(a, p), (b, q)| nach.vergleichen(a, b).then(p.rang.cmp(&q.rang)).then_with(|| a.id.cmp(&b.id)));
        let ende = alle.len() <= ab + anzahl;
        Ok(Stueck { mails: alle.into_iter().skip(ab).take(anzahl).map(|(_, p)| p.kopf.clone()).collect(), ende })
    }

    fn suchen(&mut self, text: &str, ordner: &[String], je: usize) -> Erg<Treffer> {
        let (anfang, heute) = (Instant::now(), crate::zeit::heute(crate::zeit::windows_zone));
        let frage = Frage { hier: false, ..Frage::lesen(text, heute) };
        let mut alle: Vec<_> = self.stand.mails.iter().filter(|(_, p)| ordner.contains(&p.ordner)).collect();
        alle.sort_by_key(|(_, p)| std::cmp::Reverse(p.kopf.eingang));
        let mut aus = Treffer::default();
        let mut schon: HashMap<&str, usize> = HashMap::new();
        for (id, p) in alle {
            if anfang.elapsed() > SUCHZEIT {
                aus.mehr = true;
                break;
            }
            let mut m = anzeige::mail(p.kopf.clone(), 0);
            if !frage.rahmen(&m, 0) {
                continue;
            }
            let mut worte = format!("{}\n{}\n{}", m.von, m.betreff, m.vorschau).to_lowercase();
            if !frage.passt(&m, &worte) {
                let Some(b) = self.holen(id) else { continue };
                m.adresse.clone_from(&b.adresse);
                let leute = b.an.iter().chain(&b.cc).map(|w| format!("{} {}\n", w.name, w.adresse)).collect::<String>();
                let inhalt = match b.inhalt {
                    Inhalt::Html(h) => html::als_text(&h),
                    Inhalt::Text(t) => t,
                    _ => String::new(),
                };
                worte.push_str(&format!("\n{leute}{inhalt}").to_lowercase());
                if !frage.passt(&m, &worte) {
                    continue;
                }
            }
            let n = schon.entry(&p.ordner).or_default();
            *n += 1;
            if *n > je {
                aus.mehr = true;
            } else {
                aus.mails.push((p.ordner.clone(), p.kopf.clone()));
            }
        }
        Ok(aus)
    }

    fn mail(&mut self, id: &str) -> Erg<Brief> {
        self.holen(id).ok_or_else(|| Fehler::Netz(t!("Diese Mail liegt noch nicht auf diesem PC.").into()))
    }

    fn anhang(&mut self, _: &str) -> Erg<Vec<u8>> {
        Err(Fehler::Netz(t!("Anhänge bleiben auf dem Server.").into()))
    }

    fn termine(&mut self, _: Datum, _: Datum) -> Erg<Vec<Eintrag>> {
        ohne_netz()
    }

    fn kategorien(&mut self) -> Erg<Vec<(String, i32)>> {
        Ok(self.stand.kategorien.clone())
    }

    fn raeume(&mut self) -> Erg<Vec<Raum>> {
        Ok(vec![])
    }

    fn personen(&mut self, _: &str) -> Erg<Vec<Person>> {
        ohne_netz()
    }

    fn zeiten(&mut self, _: &str, _: Datum, _: Datum) -> Erg<Vec<Zeitraum>> {
        ohne_netz()
    }

    fn aufgaben(&mut self) -> Erg<Vec<Aufgabe>> {
        ohne_netz()
    }

    fn kontakte(&mut self) -> Erg<Vec<Kontakt>> {
        ohne_netz()
    }

    fn abwesend(&mut self) -> Erg<Abwesend> {
        ohne_netz()
    }

    fn belegt(&mut self, _: &Raum, _: Datum, _: Datum) -> Erg<Vec<(Spanne, String)>> {
        ohne_netz()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::probe::Probe;

    fn ganz(l: &mut Lager, server: &mut dyn Server, heute: Datum) {
        let mut a = l.abgleich(heute, server.ordner().unwrap());
        for _ in 0..5000 {
            if l.schritt(&mut a, server, Zeit::neu(heute, 60)).unwrap() {
                return;
            }
        }
        panic!("wird nicht fertig");
    }

    #[test]
    fn lesen_und_suchen_ohne_server() {
        let ort = std::env::temp_dir().join(format!("deskpulse-lager-{}", std::process::id()));
        Lager::loeschen(&ort).unwrap();
        let heute = Datum::neu(2026, 12, 24).unwrap();
        let mut server = Probe::neu(heute);
        let mut l = Lager::oeffnen(&ort).unwrap();
        l.fuer(&Probe::ich()).unwrap();
        assert!(l.ich().is_none());
        ganz(&mut l, &mut server, heute);

        // Nach einem Neustart steht dasselbe da wie auf dem Server. Verwaistes geht dabei weg.
        fs::write(ort.join("99999"), b"halb").unwrap();
        let mut l = Lager::oeffnen(&ort).unwrap();
        assert!(!ort.join("99999").exists());
        assert_eq!(l.ich().unwrap().adresse, Probe::ich().adresse);
        let eingang = server.ordner().unwrap().into_iter().find(|o| o.art == Art::Eingang).unwrap();
        assert_eq!(l.ordner().unwrap().iter().find(|o| o.id == eingang.id).map(|o| o.ungelesen), Some(eingang.ungelesen));
        assert!(l.ordner().unwrap().iter().all(|o| !matches!(o.art, Art::Junk | Art::Geloescht)));
        let (hier, dort) = (l.mails(&eingang.id, 10, 5).unwrap(), server.mails(&eingang.id, 10, 5).unwrap());
        assert_eq!((hier.mails.clone(), hier.ende), (dort.mails, false));
        let id = &hier.mails[0].id;
        assert_eq!(l.mail(id).unwrap(), server.mail(id).unwrap());
        let z = l.zustand();
        // Mail 4 gibt der erfundene Server nie her. Die anderen kommen trotzdem.
        assert!(z.da + 1 == z.mails && z.da > 100 && z.byte > 0 && z.zeit.is_some(), "{z:?}");
        let t = l.suchen("drucker", std::slice::from_ref(&eingang.id), 3).unwrap();
        assert!(t.mails.len() == 3 && t.mehr, "{:?}", (t.mails.len(), t.mehr, l.zustand()));
        // Das Wort darf auch nur im Text der Mail stehen.
        for (_, k) in &t.mails {
            let ganz = format!("{k:?} {:?}", l.mail(&k.id));
            assert!(ganz.to_lowercase().contains("drucker"), "{ganz}");
        }
        assert!(l.suchen("gibtsnicht", std::slice::from_ref(&eingang.id), 3).unwrap().mails.is_empty());
        assert!(l.anhang("x").is_err() && l.senden(&Default::default()).is_err());

        // Auf der Platte steht nichts Lesbares.
        for d in fs::read_dir(&ort).unwrap() {
            let daten = fs::read(d.unwrap().path()).unwrap();
            assert!(["Drucker", "firma", "Erfunden"].iter().all(|w| !daten.windows(w.len()).any(|f| f == w.as_bytes())));
        }

        // Ein halbes Jahr später ist alles zu alt, auch die Dateien gehen.
        ganz(&mut l, &mut server, heute.plus_monate(MONATE + 6));
        assert_eq!((l.zustand().mails, fs::read_dir(&ort).unwrap().count()), (0, 1));

        // Ein anderes Konto sieht davon nichts.
        ganz(&mut l, &mut server, heute);
        l.fuer(&Ich { name: "Tom".into(), adresse: "tom@firma.example".into() }).unwrap();
        assert!(l.ich().is_none() && fs::read_dir(&ort).unwrap().count() == 0);
        Lager::loeschen(&ort).unwrap();
        assert!(!ort.exists());
    }

    #[test]
    fn dieselbe_minute_bleibt_in_der_folge_vom_server() {
        let ort = std::env::temp_dir().join(format!("deskpulse-lager-folge-{}", std::process::id()));
        Lager::loeschen(&ort).unwrap();
        let heute = Datum::neu(2026, 12, 24).unwrap();
        let mut server = Probe::neu(heute);
        let id = server.ordner().unwrap().into_iter().find(|o| o.art == Art::Eingang).unwrap().id;
        let mut l = Lager::oeffnen(&ort).unwrap();
        let mut a = l.abgleich(heute, server.ordner().unwrap());
        let dort: Vec<_> = server.mails(&id, 0, 5).unwrap().mails.into_iter().map(|k| k.id).collect();
        while a.fehlen.is_none() {
            l.schritt(&mut a, &mut server, Zeit::neu(heute, 60)).unwrap();
            // Alle kamen in derselben Minute.
            a.neu.values_mut().for_each(|(_, k, _)| k.eingang = Zeit::neu(heute, 5));
        }
        let hier: Vec<_> = l.mails(&id, 0, 5).unwrap().mails.into_iter().map(|k| k.id).collect();
        assert_eq!(hier, dort);
        Lager::loeschen(&ort).unwrap();
    }

    #[test]
    fn neue_mails_haben_vorrang() {
        let ort = std::env::temp_dir().join(format!("deskpulse-lager-voll-{}", std::process::id()));
        Lager::loeschen(&ort).unwrap();
        let heute = Datum::neu(2026, 12, 24).unwrap();
        let mut server = Probe::neu(heute);
        let mut l = Lager::oeffnen(&ort).unwrap();
        ganz(&mut l, &mut server, heute);
        let alle = l.zustand();
        // Etwas zu wenig Platz, und die neueste fehlt: Sie muss trotzdem herein, die alten gehen.
        l.platz = alle.byte / 10 * 9;
        let da = |l: &Lager| {
            let mut m: Vec<_> = l.stand.mails.values().filter(|p| !p.unlesbar).map(|p| (p.kopf.eingang, p.datei)).collect();
            m.sort_unstable();
            m
        };
        let neueste = da(&l).last().unwrap().0;
        for p in l.stand.mails.values_mut().filter(|p| p.kopf.eingang == neueste) {
            p.datei = None;
        }
        ganz(&mut l, &mut server, heute);
        let m = da(&l);
        assert!(m.last().unwrap().1.is_some() && m[0].1.is_none(), "{:?}", l.zustand());
        let z = l.zustand();
        assert!(z.byte <= l.platz + l.platz / 10 && z.byte > l.platz / 2 && z.mails == alle.mails, "{z:?}");
        // Danach ist Ruhe: Es holt keine alten, nur um sie gleich wieder wegzuwerfen.
        ganz(&mut l, &mut server, heute);
        assert_eq!(da(&l), m);
        // Eine verlorene Datei kommt nach dem nächsten Start wieder.
        let mut l = Lager::oeffnen(&ort).unwrap();
        assert_eq!(l.zustand().da, z.da);
        let (nummer, _) = da(&l).last().unwrap().1.unwrap();
        fs::remove_file(ort.join(nummer.to_string())).unwrap();
        l = Lager::oeffnen(&ort).unwrap();
        assert_eq!(l.zustand().da, z.da - 1);
        ganz(&mut l, &mut server, heute);
        assert!(l.zustand().da > z.da && da(&l).last().unwrap().1.is_some());
        Lager::loeschen(&ort).unwrap();
    }

    /// Zählt, welche Listen die App wirklich liest.
    fn gelesene(l: &mut Lager, server: &mut dyn Server, heute: Datum) -> usize {
        let mut a = l.abgleich(heute, server.ordner().unwrap());
        let mut n = 0;
        while a.fehlen.is_none() {
            let vorher = a.wo;
            l.schritt(&mut a, server, Zeit::neu(heute, 60)).unwrap();
            n += usize::from(a.fehlen.is_none() && a.wo != vorher);
        }
        n
    }

    #[test]
    fn unveraenderte_ordner_fragt_niemand() {
        let ort = std::env::temp_dir().join(format!("deskpulse-lager-gleich-{}", std::process::id()));
        Lager::loeschen(&ort).unwrap();
        let heute = Datum::neu(2026, 12, 24).unwrap();
        let mut server = Probe::neu(heute);
        let mut l = Lager::oeffnen(&ort).unwrap();
        assert!(gelesene(&mut l, &mut server, heute) > 3);
        let alle = l.stand.mails.len();
        // Nichts getan: Nur der eine Ordner, den der Server nicht hergibt, ist wieder dran. Alles andere ist noch da.
        assert_eq!(gelesene(&mut l, &mut server, heute), 1);
        assert_eq!(l.stand.mails.len(), alle);
        // Eine gelesene Mail ändert die Zahlen: Nur ihr Ordner ist wieder dran.
        let eingang = server.ordner().unwrap().into_iter().find(|o| o.art == Art::Eingang).unwrap().id;
        let neu = server.mails(&eingang, 0, 200).unwrap().mails.into_iter().find(|k| !k.gelesen).unwrap().id;
        server.aendern(&neu, deskpulse_kern::mail::Tat::Gelesen(true), "").unwrap();
        // 230 Mails sind zwei Seiten.
        assert_eq!(gelesene(&mut l, &mut server, heute), 3);
        assert!(l.stand.mails[&neu].kopf.gelesen && l.stand.mails.len() == alle);
        // Nach einem Neustart sieht sie einmal überall nach.
        let mut l = Lager::oeffnen(&ort).unwrap();
        assert!(gelesene(&mut l, &mut server, heute) > 3);
        Lager::loeschen(&ort).unwrap();
    }

    #[test]
    fn raeume_nicht_jedes_mal() {
        let ort = std::env::temp_dir().join(format!("deskpulse-raeume-{}", std::process::id()));
        fs::create_dir_all(&ort).unwrap();
        let datei = ort.join("raeume");
        let r = |n: &str| vec![Raum { id: n.into(), name: n.into(), adresse: n.into(), info: String::new() }];
        let nie = || -> Erg<Vec<Raum>> { panic!("Die Liste gilt noch") };
        assert_eq!(raeume_gemerkt(&datei, "a", || Err(Fehler::Anmeldung)), Err(Fehler::Anmeldung));
        assert_eq!(raeume_gemerkt(&datei, "a", || Ok(vec![])), Ok(vec![]));
        assert_eq!(raeume_gemerkt(&datei, "a", || Ok(r("eins"))), Ok(r("eins")));
        assert_eq!(raeume_gemerkt(&datei, "a", nie), Ok(r("eins")));
        // Eine andere Firma bekommt nichts davon.
        assert_eq!(raeume_gemerkt(&datei, "b", || Ok(r("zwei"))), Ok(r("zwei")));
        // Abgelaufen, oder die Uhr ging falsch.
        for bis in [sekunden() - 1, sekunden() + 90 * TAG] {
            schreiben(&datei, &Raumliste { firma: "b".into(), bis, raeume: r("alt") }).unwrap();
            assert_eq!(raeume_gemerkt(&datei, "b", || Err(Fehler::Netz("weg".into()))), Ok(r("alt")));
            assert_eq!(raeume_gemerkt(&datei, "b", || Ok(r("neu"))), Ok(r("neu")));
        }
        fs::remove_dir_all(&ort).unwrap();
    }

    #[test]
    fn festgehalten_ist_nicht_kaputt() {
        use std::os::windows::fs::OpenOptionsExt as _;
        let ort = std::env::temp_dir().join(format!("deskpulse-lager-fest-{}", std::process::id()));
        Lager::loeschen(&ort).unwrap();
        let heute = Datum::neu(2026, 12, 24).unwrap();
        let mut l = Lager::oeffnen(&ort).unwrap();
        ganz(&mut l, &mut Probe::neu(heute), heute);
        let da = l.zustand().da;
        let fest = |ms: u64| {
            let f = fs::OpenOptions::new().read(true).share_mode(0).open(ort.join(VERZEICHNIS)).unwrap();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(ms));
                drop(f);
            })
        };
        // Zu lange: Es sagt Bescheid und wirft nichts weg.
        let t = fest(1500);
        assert!(Lager::oeffnen(&ort).is_err());
        t.join().unwrap();
        // Kurz: Es wartet einfach.
        let t = fest(150);
        assert_eq!(Lager::oeffnen(&ort).unwrap().zustand().da, da);
        t.join().unwrap();
        assert!(frei(&ort) < u64::MAX);
        Lager::loeschen(&ort).unwrap();
    }

    #[test]
    fn kaputte_dateien_schaden_nicht() {
        let ort = std::env::temp_dir().join(format!("deskpulse-lager-kaputt-{}", std::process::id()));
        fs::create_dir_all(&ort).unwrap();
        fs::write(ort.join(VERZEICHNIS), b"kein Verzeichnis").unwrap();
        fs::write(ort.join("7"), b"alt").unwrap();
        let l = Lager::oeffnen(&ort).unwrap();
        assert!(l.ich().is_none() && !ort.join("7").exists());
        Lager::loeschen(&ort).unwrap();
    }
}
