#![cfg_attr(not(test), windows_subsystem = "windows")]
//! Probe von DeskPulse für Windows. Ohne Schalter ist alles erfunden und nichts geht ins Netz.
//! Mit `--echt` ist es das eigene Postfach auf Exchange.

mod abwesend;
mod angefangen;
mod anmelden;
mod aufgaben;
mod datei;
mod draussen;
mod druck;
mod echt;
mod einstellungen;
mod feld;
mod fernbild;
mod hinten;
mod hinweis;
mod kalender;
mod kontakte;
mod mail;
mod mailfenster;
mod mess;
mod nutzer;
mod protokoll;
mod putty;
mod regeln;
mod schreibfenster;
mod signatur;
mod start;
mod stil;
mod symbolzahl;
mod system;
mod systeme;
mod teile;
mod ticketdatei;
mod ticketdraht;
mod tickets;
mod viren;
mod web;
mod willkommen;

use crate::stil::px;
use abwesend::AntwortSetzen;
use deskpulse_kern::sprache::Wahl as Sprache;
use deskpulse_kern::{
    ablage::Fensterplatz,
    brauche::{self, Melder, Ziel, moment},
    demo,
    einstellungen::{self as wahl, Einstellungen},
    kalender::{Buch, Kalender, Raum, Termin},
    mail::{Antwort, Art as Ablage, Filter, Konto, Postfach},
};
use deskpulse_kern::{t, tf};
use deskpulse_konto::{
    Abwesend, Meldung, mehrere,
    termin::{self, Ergebnis},
    tresor::Dienst,
    zeit,
};
use echt::{Auftrag, Draht, Fehlend, Nachricht, Quelle};
use einstellungen::{AlsMail, EinstellungsSeite, Geaendert, NeuStarten, NeuVerbinden, Post, ZugaengeNeu};
use feld::{Feld, FeldTun, Stelle};
use futures::{StreamExt as _, channel::mpsc};
use gpui_kit::{base::Button, prelude::*, *};
use kalender::{DruckAn, KalenderSeite, Kollegen, MailAn};
use mail::{Ansicht, Bausteine, Dichte, MailSeite, Sortiert, Spalten, Stand, Tun, Unterhaltungen, ZumKalender};
use start::{Gehe, Lage, Start};
use std::{
    borrow::Cow,
    collections::{HashSet, VecDeque},
    path::PathBuf,
    time::Duration,
};
use stil::*;
use systeme::SystemSeite;
use teile::*;
use tickets::TicketSeite;
use windows::Win32::Foundation::HWND;

/// Wechselt den Bereich, Strg+1 bis Strg+6.
#[derive(Clone, PartialEq, Debug, Action)]
#[action(no_json)]
pub struct Bereich(pub usize);

/// Ein Kürzel, das im Bereich mit Mails oder Terminen etwas tut.
#[derive(Clone, PartialEq, Debug, Action)]
#[action(no_json)]
pub struct Befehl(pub Tun);

gpui_kit::actions!(deskpulse, [Zurueck, Suchen, FehlerMelden, Groesser, Kleiner, Normalgross, Rechtschreibung]);

/// Der Hinweis, dass eine Mail liegen blieb. Kein Bereich, sondern die offene Mail.
const NICHT_HINAUS: usize = 101;
/// Es gibt eine neue Fassung. Öffnet die Seite dazu.
const FASSUNG: usize = 102;

const BEREICHE: [(&str, &str); 6] = [
    ("start", "Start"),
    ("mail", "Mails"),
    ("calendar", "Kalender"),
    ("tickets", "Tickets"),
    ("systems", "Systeme"),
    ("settings", "Einstellungen"),
];

/// Schalter zum Prüfen und Messen, siehe README.
#[derive(Default)]
struct Schalter {
    aussehen: Option<Aussehen>,
    /// `de` oder `en`, zum Prüfen. Gewinnt gegen die Einstellung.
    sprache: Option<Sprache>,
    bereich: Option<usize>,
    mails: Option<usize>,
    mail: Option<usize>,
    einfach: bool,
    fragen: bool,
    backup: bool,
    ruhig: bool,
    messen: Option<String>,
    ansicht: Option<usize>,
    /// Ein RDP-Server zum Testen, `host:port`. Benutzer ist „test“, das Passwort steht in `FERN_WORT`.
    fern: Option<String>,
    /// Liest beim Start diese Datei aus Royal TS ein.
    royal: Option<PathBuf>,
    neu: bool,
    antworten: bool,
    dauer: Option<u64>,
    ausgabe: Option<PathBuf>,
    /// Echtes Postfach. `echt-probe` lädt genauso, aber von einem erfundenen Server.
    echt: bool,
    erfunden: bool,
    /// Statt des erfundenen Servers der aus `werkzeug/testserver.py`.
    testserver: bool,
    /// Und zwar über JMAP, also ohne Exchange.
    jmap: bool,
    /// Oder über IMAP.
    imap: bool,
    /// Oder an dem nachgestellten Domino aus `werkzeug/dominoserver.py`.
    domino: bool,
    /// Nur die Bereiche, die ab Werk an sind. Mit fester Größe sind sonst alle da.
    schlank: bool,
    /// Erzwingt die Demo, egal was eingestellt ist.
    demo: bool,
    /// Zeigt Hinweise von Windows auch mit `--echt-probe`.
    hinweise: bool,
    /// Tut so, als gäbe es diese Fassung schon. Zum Ansehen, fragt niemanden.
    fassung: Option<String>,
    groesse: Option<(f32, f32)>,
    /// Schriftgröße in Prozent, zum Prüfen.
    zoom: Option<u32>,
    /// Startzahl für einen virtuellen Nutzer, dazu die Zahl der Schritte.
    nutzer: Option<u64>,
    schritte: Option<usize>,
    /// Das Fenster geht auf dem Nebenbildschirm auf, ohne die Tastatur zu nehmen. Für Bilder.
    neben: bool,
    /// Zieht nach ein paar Sekunden diese Datei ins Fenster, wie aus dem Explorer. Zum Prüfen.
    faellt: Option<PathBuf>,
    /// Der erfundene Server ist mal langsam und lehnt mal ab.
    launen: Option<u64>,
    /// Der erfundene Server ist nicht zu erreichen.
    weg: bool,
    /// Hier liegen die erfundenen Mails zum Lesen ohne Verbindung, auch nach dem Beenden.
    lager: Option<PathBuf>,
    /// Zeigt den ersten Start, mit `firma` so, als gäbe es dort Exchange. Alles daran ist erfunden, außer bei `echt`.
    willkommen: Option<String>,
    /// Das DeskPulse, das sich gerade neu startet.
    nach: Option<u32>,
}

impl Schalter {
    fn lesen(mut worte: impl Iterator<Item = String>) -> Self {
        let mut s = Self::default();
        while let Some(wort) = worte.next() {
            let mut wert = || worte.next().unwrap_or_default();
            match wort.as_str() {
                "--aussehen" => {
                    s.aussehen = match wert().as_str() {
                        "hell" => Some(Aussehen::Hell),
                        "dunkel" => Some(Aussehen::Dunkel),
                        "kontrast" => Some(Aussehen::Kontrast),
                        _ => None,
                    }
                }
                "--sprache" => s.sprache = Sprache::lesen(&wert()),
                "--bereich" => s.bereich = Some(wert().parse::<usize>().unwrap_or(1).clamp(1, BEREICHE.len()) - 1),
                "--mails" => s.mails = wert().parse().ok(),
                "--mail" => s.mail = wert().parse().ok(),
                "--einfach" => s.einfach = true,
                "--neu" => s.neu = true,
                "--antworten" => s.antworten = true,
                "--fern" => s.fern = Some(wert()),
                "--royal" => s.royal = Some(wert().into()),
                "--ansicht" => s.ansicht = wert().parse::<usize>().ok().and_then(|n| n.checked_sub(1)),
                "--fragen" => s.fragen = true,
                "--backup" => s.backup = true,
                "--echt" => s.echt = true,
                "--echt-probe" => (s.echt, s.erfunden) = (true, true),
                "--testserver" => (s.echt, s.erfunden, s.testserver) = (true, true, true),
                "--testserver-jmap" => (s.echt, s.erfunden, s.testserver, s.jmap) = (true, true, true, true),
                "--testserver-imap" => (s.echt, s.erfunden, s.testserver, s.imap) = (true, true, true, true),
                "--testserver-domino" => (s.echt, s.erfunden, s.testserver, s.domino) = (true, true, true, true),
                system::NACH => s.nach = wert().parse().ok(),
                "--demo" => s.demo = true,
                "--schlank" => s.schlank = true,
                "--willkommen" => s.willkommen = Some(wert()),
                "--hinweise" => s.hinweise = true,
                "--neue-fassung" => s.fassung = Some(wert()),
                "--ruhig" => s.ruhig = true,
                "--messen" => s.messen = Some(wert()),
                "--dauer" => s.dauer = wert().parse().ok(),
                "--ausgabe" => s.ausgabe = Some(wert().into()),
                "--nutzer" => {
                    // Nur mit erfundenem Server, egal was sonst dasteht.
                    draussen::sperren();
                    s.nutzer = Some(wert().parse().unwrap_or(1));
                    (s.echt, s.erfunden, s.testserver) = (true, true, false);
                }
                "--neben" => {
                    // Ein Fehlklick in einer Prüfung soll beim Menschen am PC nichts öffnen.
                    draussen::sperren();
                    s.neben = true;
                }
                "--schritte" => s.schritte = wert().parse().ok(),
                "--faellt" => s.faellt = Some(wert().into()),
                "--ohne-netz" => (s.echt, s.erfunden, s.weg) = (true, true, true),
                "--lager" => s.lager = Some(PathBuf::from(wert())),
                "--raeume" => {
                    deskpulse_konto::probe::RAEUME.store(wert().parse().unwrap_or(0), std::sync::atomic::Ordering::Relaxed)
                }
                "--launen" => s.launen = wert().parse().ok(),
                "--zoom" => s.zoom = wert().parse().ok(),
                "--groesse" => s.groesse = wert().split_once('x').and_then(|(b, h)| Some((b.parse().ok()?, h.parse().ok()?))),
                _ => {}
            }
        }
        s
    }

    /// Wo die Einstellungen stehen. Beim Messen und Prüfen mit fester Größe gilt die Datei nicht.
    fn quelle(&self) -> Quelle {
        match (self.testserver, self.erfunden) {
            (true, _) if self.domino => Quelle::TestserverDomino,
            (true, _) if self.imap => Quelle::TestserverImap,
            (true, _) if self.jmap => Quelle::TestserverJmap,
            (true, _) => Quelle::Testserver,
            (_, true) if self.weg => {
                static WEG: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
                Quelle::Weg(&WEG)
            }
            (_, true) => Quelle::Erfunden(self.launen),
            _ => Quelle::echt(),
        }
    }

    fn dauer(&self) -> Duration {
        Duration::from_secs(self.dauer.unwrap_or(10))
    }

    /// Ob der erste Start wirklich ein Postfach einrichtet. Mit erfundenem Server nie.
    fn wirklich(&self) -> bool {
        self.willkommen.as_deref().is_none_or(|w| w == "echt") && !self.erfunden && !self.neben
    }

    /// Nur wer ganz neu anfängt, wird begrüßt, oder wer es in den Einstellungen will. Eine Prüfung sieht das nur, wenn sie danach fragt.
    fn begruessen(&self, w: &Einstellungen) -> bool {
        let echt = self.einstellungsdatei().is_some() && !self.echt && !self.demo && !self.neben && self.messen.is_none();
        self.willkommen.is_some() || (echt && !w.begruesst)
    }

    fn einstellungsdatei(&self) -> Option<PathBuf> {
        let gilt = self.nutzer.is_none() && self.groesse.is_none() && self.messen.is_none() && !self.testserver;
        system::ordner().filter(|_| gilt).map(|o| o.join("einstellungen.json"))
    }
}

/// Vergeht zwischen zwei Blicken auf die Uhr so viel Zeit, war der PC zugeklappt.
const SCHLAF: Duration = Duration::from_secs(90);

/// Postfächer, die einen eigenen Benutzer brauchen. Gefragt wird nacheinander, und wer abbricht, hat bis zum nächsten
/// Start Ruhe.
#[derive(Default)]
struct Anmelden {
    /// Fehlt, wo nichts echt ist. Dort fragt niemand.
    fenster: Option<HWND>,
    offen: bool,
    warten: VecDeque<Fehlend>,
    abgebrochen: HashSet<String>,
    /// Es gibt einen neuen Zugang, danach verbindet sich die App neu.
    neu: bool,
}

struct Fenster {
    bereich: usize,
    start: Entity<Start>,
    mail: Entity<MailSeite>,
    kalender: Entity<KalenderSeite>,
    tickets: Entity<TicketSeite>,
    systeme: Entity<SystemSeite>,
    einstellungen: Entity<EinstellungsSeite>,
    leiste: Vec<FocusHandle>,
    aussehen_fest: Option<Aussehen>,
    ruhig_fest: bool,
    groesse_fest: Option<u32>,
    platz: Option<Fensterplatz>,
    platz_merken: bool,
    /// Das Menü auf Rechtsklick in einem Textfeld, und in welchem.
    feldmenue: Option<Menue<FeldTun>>,
    feld: Option<Feld>,
    draht: Option<Draht>,
    melder: Melder,
    /// Wo steht, welche Erinnerung schon da war.
    gemeldet: Option<PathBuf>,
    /// Erinnerungen, die noch niemand weggeklickt oder verschoben hat, die nächste zuerst.
    erinnert: Vec<Termin>,
    /// Wo in jedem Bereich die Tastatur stand.
    zuletzt: [Option<FocusHandle>; 6],
    /// Die Farbe vom ersten Start, die gerade von der App weggeht.
    vorhang: Option<Task<()>>,
    /// Das Postfach kommt über IMAP und hat keinen Kalender.
    nur_mails: bool,
    /// Wann die App zuletzt vor dem Schließen gewarnt hat. Beim zweiten Mal geht sie zu.
    zu_gefragt: Vec<(usize, std::time::Instant)>,
    /// Fehlt in der Demo, dort gibt es nichts Neues.
    hinweise: Option<hinweis::Hinweise>,
    /// Fehlt in der Demo und wenn die Taskleiste keine Zahlen kennt.
    symbolzahl: Option<symbolzahl::Symbolzahl>,
    anmelden: Anmelden,
    _abos: Vec<Subscription>,
    _hoeren: Task<()>,
    _echt: Option<[Task<()>; 3]>,
    _geklickt: Task<()>,
    /// Gibt es eine neuere, steht sie oben neben „Fehler melden“.
    neue_fassung: Option<String>,
    _fassung: Option<Task<()>>,
}

impl Fenster {
    fn neu(schalter: &Schalter, wahl: Einstellungen, bereich: usize, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let start = cx.new(|cx| Start::neu(window, cx));
        let (draht, post) = schalter
            .echt
            .then(|| match &schalter.lager {
                // Das echte Postfach bleibt immer an seinem Platz.
                Some(ort) if schalter.erfunden => Draht::mit_lager(schalter.quelle(), Some(ort.clone())),
                _ => Draht::neu(schalter.quelle()),
            })
            .unzip();
        let postfach = match &draht {
            Some(_) => Postfach::vom_server(vec![], vec![], vec![], zeit::heute(zeit::windows_zone)),
            None => demo::postfach(schalter.mails.unwrap_or(10_000)),
        };
        let mail = cx.new(|cx| MailSeite::neu(postfach, draht.clone(), window, cx));
        let echt = post.map(|mut post| {
            mail.update(cx, |m, cx| {
                m.postfaecher.clone_from(&wahl.postfaecher);
                // Vor dem Verbinden, damit auch der erste Versuch darauf zurückgreifen kann.
                m.lokal_setzen(system::lokal(&wahl));
                m.verbinden(cx);
            });
            let hoeren = cx.spawn(async move |this, cx| {
                while let Some(n) = post.next().await {
                    let _ = this.update(cx, |this, cx| this.nachricht(n, cx));
                }
            });
            // Neues meldet der Server selbst. Trotzdem alle zwei Minuten nachsehen: Buchungen von
            // anderen in den Räumen meldet er nicht, und nicht jeder Server meldet überhaupt etwas.
            let takt = cx.spawn(async move |this, cx| {
                let mut runde = 0u32;
                loop {
                    let warten = deskpulse_konto::ruhe::gestreut(Duration::from_secs(90));
                    cx.background_executor().timer(warten).await;
                    // Der Server ist überlastet: Nachsehen kann warten, was jemand anklickt nicht.
                    if !deskpulse_konto::ruhe::rest().is_zero() {
                        continue;
                    }
                    runde += 1;
                    // Meldet der Server Neues von selbst, reicht das Ganze jedes achte Mal, und Räume nur,
                    // solange jemand Kalender oder Startseite ansieht. In einer großen Firma fragen sonst zehntausende PCs ins Leere.
                    let ganz = !deskpulse_konto::ruhe::meldet() || runde % 8 == 0;
                    let da = this.update(cx, |this, cx| {
                        this.mail.update(cx, |m, _| m.verbinden_leise());
                        if !ganz {
                            if matches!(this.bereich, 0 | 2) && cx.active_window().is_some() {
                                this.kalender.update(cx, |k, _| k.nachsehen());
                            }
                            return;
                        }
                        this.alles_nachsehen(cx);
                        protokoll::aufraeumen();
                    });
                    if da.is_err() {
                        break;
                    }
                }
            });
            // Die Startseite zählt Minuten, und vor Terminen kommt ein Hinweis.
            let uhr = cx.spawn(async move |this, cx| {
                loop {
                    let vorher = std::time::SystemTime::now();
                    cx.background_executor().timer(Duration::from_secs(20)).await;
                    // Der PC hat geschlafen. Die offene Leitung zum Server ist tot, das merkt sie erst nach Minuten.
                    let geschlafen = vorher.elapsed().is_ok_and(|d| d > SCHLAF);
                    if geschlafen {
                        deskpulse_konto::ruhe::aufgewacht();
                    }
                    let da = this.update(cx, |this, cx| {
                        this.start_auffrischen(cx);
                        this.mail.update(cx, |m, cx| m.angefangenes_sichern(cx));
                        if geschlafen {
                            this.mail.update(cx, |m, _| m.verbinden_leise());
                            this.alles_nachsehen(cx);
                        }
                    });
                    if da.is_err() {
                        break;
                    }
                }
            });
            [hoeren, takt, uhr]
        });
        let (melden, mut empfang) = mpsc::unbounded();
        if let Some(hwnd) = system::fenster(window) {
            system::beobachten(hwnd, melden);
        }
        let hoeren = cx.spawn_in(window, async move |this, cx| {
            while let Some(erste) = empfang.next().await {
                // Windows meldet eine Änderung oft vielfach, einmal nachsehen reicht.
                let mut ende = matches!(erste, system::Windows::Ende);
                while let Ok(m) = empfang.try_recv() {
                    ende |= matches!(m, system::Windows::Ende);
                }
                let _ = this.update_in(cx, |this, window, cx| {
                    if !ende {
                        this.windows_folgen(window, cx);
                    } else if this.darf_zu(true, window, cx) {
                        cx.quit();
                    }
                });
            }
        });
        let netz = schalter.echt && !schalter.erfunden;
        let tickets = cx.new(|cx| TicketSeite::neu(netz, wahl.zeigt(wahl::TICKETS), window, cx));
        let systeme = cx.new(|cx| SystemSeite::neu(netz, wahl.zeigt(wahl::SYSTEME), window, cx));
        let datei = schalter.einstellungsdatei();
        if let Some(d) = datei.as_ref().filter(|_| netz) {
            start.update(cx, |s, _| s.spaeter_in(d.with_file_name("spaeter.json")));
        }
        // Mit erfundenem Server nur neben dessen Mails, nie bei den echten.
        let angefangen = match &schalter.lager {
            Some(ort) if schalter.erfunden => Some(ort.with_extension("angefangen")),
            _ if schalter.nutzer.is_some() => system::ordner().map(|o| o.join("angefangen")),
            _ => datei.as_ref().filter(|_| netz).map(|d| d.with_file_name("angefangen")),
        };
        if let Some(d) = angefangen {
            mail.update(cx, |m, _| m.sichern_in(d));
        }
        let gemeldet = datei.as_ref().filter(|_| netz).map(|d| d.with_file_name("gemeldet.json"));
        let mut melder = Melder::default();
        if let Some(d) = &gemeldet {
            melder.laden(d);
        }
        let einstellungen = cx.new(|cx| EinstellungsSeite::neu(netz, wahl, datei, window, cx));
        einstellungen.read(cx).signaturen.clone().update(cx, |k, _| k.mail = Some(mail.downgrade()));
        let (nach, spalten) = (einstellungen.read(cx).wahl.sortierung, einstellungen.read(cx).wahl.spalten);
        mail.update(cx, |m, _| {
            m.postfach.sortieren(nach);
            m.spalten = spalten;
        });
        if draht.is_some() {
            einstellungen.read(cx).abwesend.clone().update(cx, |k, _| k.mit_server());
        }
        let symbolzahl = system::fenster(window).filter(|_| draht.is_some()).and_then(symbolzahl::Symbolzahl::neu);
        let (geklickt, mut klicks) = mpsc::unbounded();
        let hinweise = (netz || (schalter.erfunden && schalter.hinweise))
            .then(|| system::fenster(window))
            .flatten()
            .and_then(|hwnd| hinweis::Hinweise::neu(hwnd, geklickt));
        let klicken = cx.spawn_in(window, async move |this, cx| {
            while let Some(bereich) = klicks.next().await {
                let _ = this.update_in(cx, |this, window, cx| {
                    if bereich == FASSUNG {
                        return draussen::projekt("/releases/latest", cx);
                    }
                    window.activate_window();
                    let ziel = match bereich {
                        2 => Ziel::Kalender,
                        // Die Mail steht dort schon wieder offen. Ein anderer Ordner machte sie zu.
                        NICHT_HINAUS => Ziel::Mails,
                        _ => Ziel::Posteingang,
                    };
                    this.gehe(ziel, window, cx);
                });
            }
        });
        let kalender = cx.new(|cx| KalenderSeite::neu(draht.clone(), window, cx));
        let abos = vec![
            cx.subscribe_in(&kalender, window, |this, _, MailAn(leute, titel), window, cx| {
                this.wechseln(1, window, cx);
                this.mail.update(cx, |m, cx| m.an_leute_schreiben(leute, titel, window, cx));
            }),
            cx.subscribe_in(&kalender, window, |this, _, DruckAn(titel, html), window, cx| {
                this.wechseln(1, window, cx);
                this.mail.update(cx, |m, cx| m.kalender_drucken(titel, html, window, cx));
            }),
            cx.subscribe_in(&mail, window, |this, _, ZumKalender, window, cx| {
                if this.bereich == 1 {
                    this.wechseln(2, window, cx);
                }
            }),
            cx.subscribe(&kalender, |this, _, Kollegen(l), cx| {
                this.einstellungen.update(cx, |e, cx| e.kollegen_merken(l.clone(), cx))
            }),
            cx.subscribe_in(&start, window, |this, _, Gehe(ziel), window, cx| this.gehe(ziel.clone(), window, cx)),
            cx.subscribe_in(&einstellungen, window, |this, _, _: &Geaendert, window, cx| this.windows_folgen(window, cx)),
            cx.subscribe_in(&einstellungen, window, |this, _, AlsMail(text), window, cx| {
                this.wechseln(1, window, cx);
                this.mail.update(cx, |m, cx| m.bericht_schreiben(text.clone(), window, cx));
            }),
            cx.subscribe(&einstellungen, |this, _, _: &NeuVerbinden, cx| {
                this.mail.update(cx, |m, cx| m.verbinden(cx));
                this.start_auffrischen(cx);
            }),
            cx.subscribe_in(&einstellungen, window, |this, _, _: &NeuStarten, window, cx| {
                system::neustart(true);
                // Angefangenes geht erst noch auf den Server. Danach schließt sich die App von selbst.
                if this.darf_zu(false, window, cx) {
                    cx.quit();
                }
            }),
            cx.subscribe(&einstellungen.read(cx).abwesend.clone(), |this, _, AntwortSetzen(a), cx| {
                this.abwesend_setzen(a.clone(), cx)
            }),
            cx.subscribe(&mail, |this, _, Spalten(b), cx| this.einstellungen.update(cx, |e, cx| e.spalten_merken(*b, cx))),
            cx.subscribe(&mail, |this, _, Bausteine(b), cx| {
                this.einstellungen.update(cx, |e, cx| e.bausteine_merken(b.clone(), cx))
            }),
            cx.subscribe(&mail, |this, _, Unterhaltungen(an), cx| {
                this.einstellungen.update(cx, |e, cx| e.unterhaltungen_merken(*an, cx))
            }),
            cx.subscribe(&mail, |this, _, Dichte(k), cx| this.einstellungen.update(cx, |e, cx| e.dichte_merken(*k, cx))),
            cx.subscribe(&mail, |this, _, Sortiert(s), cx| this.einstellungen.update(cx, |e, cx| e.sortierung_merken(*s, cx))),
            cx.subscribe(&mail, |this, _, AntwortSetzen(a), cx| this.abwesend_setzen(a.clone(), cx)),
            cx.subscribe(&start.read(cx).aufgaben.clone(), |this, _, aufgaben::AufgabenHolen(t), _| {
                if let Some(d) = &this.draht {
                    d.holen(Auftrag::Aufgaben(t.clone()));
                }
            }),
            cx.subscribe(&einstellungen.read(cx).kategorien.clone(), |this, _, regeln::KategorieNeu(n, f), _| {
                if let Some(d) = &this.draht {
                    d.holen(Auftrag::Kategorie(n.clone(), *f));
                }
            }),
            cx.subscribe(&einstellungen.read(cx).regeln.clone(), |this, _, regeln::RegelnHolen(t), _| {
                if let Some(d) = &this.draht {
                    d.holen(Auftrag::Regeln(t.clone()));
                }
            }),
            cx.subscribe(&einstellungen, |this, _, ZugaengeNeu(dienst), cx| match dienst {
                // Gilt ab dem Neustart, den bietet die Karte an.
                Dienst::Mailserver | Dienst::Fern | Dienst::Postfach => {}
                Dienst::Zammad => this.tickets.update(cx, |t, cx| t.verbinden(cx)),
                // Neu verbinden vergisst, was dort gerade läuft. Darum nur, wenn es auch darum geht.
                Dienst::Proxmox => this.systeme.update(cx, |s, cx| s.verbinden(cx)),
            }),
            cx.subscribe(&mail, |this, _, mail::Anmelden(a), cx| this.selbst_anmelden(a, cx)),
            cx.subscribe(&einstellungen, |this, _, einstellungen::Anmelden(a), cx| this.selbst_anmelden(a, cx)),
            cx.observe_window_activation(window, |this, window, cx| {
                if window.is_window_active() {
                    deskpulse_konto::ruhe::nach_vorn();
                    this.naechste_anmeldung(false, cx);
                }
            }),
            cx.observe(&mail, |this, _, cx| this.symbolzahl_zeigen(cx)),
            cx.observe_window_appearance(window, |this, window, cx| this.windows_folgen(window, cx)),
            cx.observe_window_bounds(window, |this, window, cx| {
                this.platz_ansehen(window);
                this.groesse_anpassen(window, cx);
            }),
        ];
        if let Some(d) = schalter.faellt.clone().filter(|_| schalter.erfunden) {
            window
                .spawn(cx, async move |cx| {
                    for (nach, tat) in nutzer::ziehen(d, point(gpui_kit::px(900.), gpui_kit::px(600.))).into_iter().enumerate() {
                        cx.background_executor().timer(Duration::from_millis([7000, 200, 2500][nach.min(2)])).await;
                        let _ = cx.update(|window, cx| window.dispatch_event(PlatformInput::FileDrop(tat), cx));
                    }
                })
                .detach();
        }
        let ich = cx.entity().downgrade();
        window.on_window_should_close(cx, move |window, cx| {
            // Wer selbst schließt, will sie zu haben.
            system::neustart(false);
            ich.update(cx, |this, cx| this.darf_zu(false, window, cx)).unwrap_or(true)
        });
        let mut this = Self {
            bereich,
            start,
            mail,
            kalender,
            tickets,
            systeme,
            einstellungen,
            leiste: BEREICHE.iter().map(|_| cx.focus_handle()).collect(),
            aussehen_fest: schalter.aussehen,
            ruhig_fest: schalter.ruhig,
            groesse_fest: schalter.zoom,
            platz: None,
            // Beim Prüfen mit fester Größe bleibt der gemerkte Platz, wie er war.
            platz_merken: schalter.groesse.is_none() && schalter.messen.is_none(),
            zuletzt: [const { None }; 6],
            vorhang: None,
            nur_mails: false,
            zu_gefragt: vec![],
            draht,
            melder,
            gemeldet,
            erinnert: vec![],
            hinweise,
            symbolzahl,
            anmelden: Anmelden { fenster: system::fenster(window).filter(|_| netz), ..Anmelden::default() },
            feldmenue: None,
            feld: None,
            _abos: abos,
            _hoeren: hoeren,
            _echt: echt,
            _geklickt: klicken,
            neue_fassung: schalter.fassung.clone().filter(|_| !netz),
            _fassung: (netz && !system::aus_store()).then(|| Self::nach_fassung_sehen(cx)),
        };
        if schalter.echt {
            this.start_auffrischen(cx);
        }
        this.windows_folgen(window, cx);
        let ich = cx.weak_entity();
        let merkt = ich.clone();
        feld::anmelden(
            move |f, ort, window, cx| {
                let stelle = f.getroffen(cx);
                let _ = ich.update(cx, |this, cx| this.feldmenue_auf(f, stelle, ort, window, cx));
            },
            move |wort, cx| {
                let _ = merkt.update(cx, |this, cx| this.einstellungen.update(cx, |e, cx| e.wort_merken(wort, cx)));
            },
            cx,
        );
        this
    }

    /// Ob das Fenster jetzt zugehen kann. Angefangenes muss erst auf den Server oder jemand sagt zweimal, dass es weg darf.
    fn darf_zu(&mut self, ende: bool, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.platz_ansehen(window);
        self.platz_sichern();
        self.einstellungen.update(cx, |e, cx| e.signatur_merken(cx));
        if self.draht.is_none() {
            return true;
        }
        // Fährt Windows herunter, sind die Mails zuerst dran: Die brauchen niemanden.
        let mail = ende && self.mail_darf_zu(window, cx);
        if self.warnen(window, cx) {
            self.mail.update(cx, |m, _| m.nicht_zu());
            return false;
        }
        if ende { mail } else { self.mail_darf_zu(window, cx) }
    }

    fn mail_darf_zu(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let gut = self.mail.update(cx, |m, cx| {
            let gut = m.darf_zu(window, cx);
            m.angefangenes_sichern(cx);
            gut
        });
        if !gut {
            // Warum das Fenster noch da ist, steht bei den Mails.
            if self.bereich != 1 {
                self.wechseln(1, window, cx);
            }
            window.activate_window();
        }
        gut
    }

    /// Der erste Bereich, in dem beim Schließen etwas verloren ginge, ohne dass die App davor gewarnt hat.
    fn ungefragt(&self, cx: &App) -> Option<usize> {
        let offen = [
            (1, self.mail.read(cx).kontakt_offen(cx)),
            (2, self.kalender.read(cx).angefangen(cx) || self.kalender.read(cx).getippt(cx)),
            (3, self.tickets.read(cx).geht_verloren(cx).is_some()),
            (4, self.systeme.read(cx).setzt_gerade_zurueck()),
            (5, self.einstellungen.read(cx).abwesend.read(cx).offen()),
        ];
        let gefragt = |i: usize| self.zu_gefragt.iter().any(|(b, _)| *b == i);
        offen.into_iter().find(|(i, an)| *an && !gefragt(*i)).map(|(i, _)| i)
    }

    /// Warnt je Bereich einmal. Wer dann noch einmal schließt, meint es so.
    fn warnen(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.zu_gefragt.retain(|(_, z)| z.elapsed() < Duration::from_secs(30));
        // Ein Doppelklick aufs Kreuz ist noch keine Antwort.
        if self.zu_gefragt.iter().any(|(_, z)| z.elapsed() < mail::DOPPELKLICK) {
            return true;
        }
        let Some(i) = self.ungefragt(cx) else { return false };
        match i {
            1 => self.mail.update(cx, |m, cx| m.kontakt_vor_dem_schliessen(cx)),
            2 => self.kalender.update(cx, |k, cx| {
                let text = if k.angefangen(cx) {
                    t!("Der Termin ist noch nicht gesichert. Schließt du DeskPulse noch einmal, ist er weg.")
                } else {
                    t!("Was du beim Termin geschrieben hast, ist noch nicht gesendet. Schließt du DeskPulse noch einmal, ist es weg.")
                };
                k.sagen(text, cx)
            }),
            3 => self.tickets.update(cx, |t, cx| t.vor_dem_schliessen(window, cx)),
            4 => self.systeme.update(cx, |s, cx| s.vor_dem_schliessen(cx)),
            _ => {
                let karte = self.einstellungen.read(cx).abwesend.clone();
                karte.update(cx, |k, cx| k.vor_dem_schliessen(cx));
            }
        }
        let jetzt = std::time::Instant::now();
        // Die Warnungen davor gelten weiter, solange jemand noch dabei ist.
        self.zu_gefragt.iter_mut().for_each(|(_, z)| *z = jetzt);
        self.zu_gefragt.push((i, jetzt));
        self.wechseln(i, window, cx);
        window.activate_window();
        true
    }

    fn abwesend_setzen(&mut self, a: Abwesend, cx: &mut Context<Self>) {
        match &self.draht {
            Some(d) => d.holen(Auftrag::Abwesend(Some(Box::new(a)))),
            None => self.nachricht(Nachricht::Abwesend(Ok(a), true), cx),
        }
    }

    /// Jemand hat selbst auf „Anmelden“ geklickt.
    fn selbst_anmelden(&mut self, adresse: &str, cx: &mut Context<Self>) {
        let f = self.einstellungen.read(cx).fehlen.iter().find(|f| f.adresse.eq_ignore_ascii_case(adresse)).cloned();
        self.anmelden.warten.retain(|w| !w.adresse.eq_ignore_ascii_case(adresse));
        self.anmelden.warten.extend(f);
        self.naechste_anmeldung(true, cx);
    }

    /// Fragt nach dem nächsten Postfach. Von selbst nur, wenn gerade jemand in der App ist, sonst platzt das Fenster in
    /// eine andere Arbeit.
    fn naechste_anmeldung(&mut self, gewollt: bool, cx: &mut Context<Self>) {
        let a = &mut self.anmelden;
        let Some(fenster) = a.fenster.filter(|f| !a.offen && (gewollt || system::vorne(*f))) else { return };
        let Some((f, grund)) = a.warten.pop_front().and_then(|f| f.frage.clone().map(|g| (f, g))) else {
            if std::mem::take(&mut a.neu) {
                self.mail.update(cx, |m, cx| m.verbinden(cx));
                self.start_auffrischen(cx);
            }
            return;
        };
        a.offen = true;
        let antwort = anmelden::fragen(fenster, f.adresse.clone(), grund);
        cx.spawn(async move |this, cx| {
            let e = antwort.await.ok().flatten();
            let _ = this.update(cx, |this, cx| {
                let a = &mut this.anmelden;
                a.offen = false;
                match e {
                    Some(e) => {
                        a.abgebrochen.remove(&f.adresse);
                        a.neu = true;
                        // Will Windows es nicht speichern, gilt es wenigstens, bis die App zugeht.
                        if mehrere::merken(&f.adresse, &e.name, e.geheim.clone(), e.merken).is_err() {
                            let _ = mehrere::merken(&f.adresse, &e.name, e.geheim, false);
                        }
                    }
                    None => {
                        a.abgebrochen.insert(f.adresse);
                    }
                }
                this.naechste_anmeldung(true, cx);
            });
        })
        .detach();
    }

    /// Diese Postfächer gehen nicht auf. Wo ein anderer Benutzer hilft, fragt die App danach.
    fn postfaecher_fehlen(&mut self, fehlen: Vec<Fehlend>, cx: &mut Context<Self>) {
        let mit = fehlen.iter().filter(|f| f.frage.is_some());
        self.anmelden.warten = mit.clone().filter(|f| !self.anmelden.abgebrochen.contains(&f.adresse)).cloned().collect();
        let zeigen = mit.map(|f| f.adresse.clone()).collect();
        self.mail.update(cx, |m, cx| {
            m.zum_anmelden = zeigen;
            cx.notify();
        });
        self.einstellungen.update(cx, |e, cx| {
            e.fehlen = fehlen;
            cx.notify();
        });
        self.naechste_anmeldung(false, cx);
    }

    /// Etwas kam vom Server.
    fn nachricht(&mut self, n: Nachricht, cx: &mut Context<Self>) {
        n.protokollieren();
        let geaendert = n.geaendert().filter(|_| self.draht.is_some());
        if let Some(d) = self.draht.as_ref().filter(|_| geaendert.is_some()) {
            d.beantwortet();
        }
        let wo = match &n {
            Nachricht::Termin(_) => Some(t!("Eine Änderung am Kalender kam nicht an.")),
            Nachricht::Kategorie(..) => Some(t!("Die Kategorie ließ sich nicht anlegen.")),
            Nachricht::Aufgaben(..) => Some(t!("Die Aufgabe ließ sich nicht ändern.")),
            Nachricht::Kontakte(..) => Some(t!("Der Kontakt ließ sich nicht ändern.")),
            Nachricht::Regeln(..) => Some(t!("Die Regel ließ sich nicht ändern.")),
            Nachricht::Abwesend(..) => Some(t!("Die automatische Antwort ließ sich nicht ändern.")),
            _ => None,
        };
        match n {
            Nachricht::Neues(m) => {
                mess::notiz("neues", m as usize);
                if m != Meldung::Kalender {
                    self.mail.update(cx, |p, cx| p.nachsehen(cx));
                    self.posteingang_nachsehen(cx);
                }
                if m != Meldung::Mails {
                    self.kalender.update(cx, |k, _| k.nachsehen());
                }
            }
            Nachricht::Verbunden { ich, server, ordner, zahlen, raeume, geteilt, fehlen, kategorien, nur_mails } => {
                self.nur_mails = nur_mails;
                self.mail.update(cx, |m, _| m.nur_mails = nur_mails);
                let wer = format!("{}, {}", ich.name, ich.adresse);
                if let Some(d) = &self.draht {
                    d.holen(Auftrag::Gesehen);
                    d.holen(Auftrag::Abwesend(None));
                    d.holen(Auftrag::Aufgaben(None));
                    d.holen(Auftrag::Kontakte(None));
                }
                self.einstellungen.update(cx, |e, _| (e.wer, e.geteilt) = (Some((wer, server)), geteilt.clone()));
                mess::notiz("ordner", ordner.len());
                mess::notiz("raeume", raeume.len());
                let karte = self.einstellungen.read(cx).kategorien.clone();
                karte.update(cx, |k, _| k.liste = Some(kategorien.clone()));
                let mut konten = vec![Konto { name: ich.adresse.clone(), adresse: ich.adresse, zu: false }];
                let mut kalender = vec![Kalender::eigener(ich.name)];
                kalender.extend(geteilt.iter().map(|g| Kalender::fremd(g.name.clone(), g.adresse.clone(), false)));
                let dazu = self.einstellungen.read(cx).wahl.kalender.clone();
                konten.extend(geteilt.into_iter().map(|g| Konto { name: g.name, adresse: g.adresse, zu: false }));
                let p = Postfach::vom_server(konten, ordner, zahlen, zeit::heute(zeit::windows_zone));
                let aus = kalender::raeume_aus();
                // Die Belegung hängt am Namen, darum darf es jeden nur einmal geben.
                let mut namen: std::collections::HashMap<String, usize> = Default::default();
                raeume.iter().for_each(|r| *namen.entry(r.name.clone()).or_default() += 1);
                let raeume = raeume
                    .into_iter()
                    .map(|mut r| {
                        if namen.get(&r.name).is_some_and(|n| *n > 1) {
                            r.name = format!("{} ({})", r.name, r.adresse);
                        }
                        r
                    })
                    .map(|r| Raum { an: !aus.contains(&r.name), name: r.name, info: r.info, adresse: r.adresse })
                    .collect();
                let (raeume, alle_raeume) = kalender::raeume_waehlen(raeume);
                let mut buch = Buch::vom_server(kalender, raeume);
                // Wer schon als geteiltes Postfach dasteht, kommt nicht noch einmal.
                dazu.into_iter().for_each(|a| buch.kalender_dazu(Kalender::fremd(a.clone(), a, true)));
                let eigene = p.konten.first().map_or(String::new(), |k| k.adresse.clone());
                self.mail.update(cx, |m, cx| {
                    m.kategorien = kategorien;
                    m.verbunden(p, cx);
                });
                self.kalender.update(cx, |k, cx| {
                    k.eigene = eigene;
                    k.verbunden(buch, alle_raeume, cx);
                });
                self.postfaecher_fehlen(fehlen, cx);
            }
            Nachricht::Abgelehnt(f) => {
                let mut alle = self.einstellungen.read(cx).fehlen.clone();
                alle.retain(|a| a.adresse != f.adresse);
                alle.push(f);
                self.postfaecher_fehlen(alle, cx);
            }
            Nachricht::Getrennt(f) => {
                self.mail.update(cx, |m, cx| m.getrennt(&f, cx));
                self.kalender.update(cx, |k, cx| k.getrennt(f.text(), cx));
            }
            Nachricht::ErstVonHier(zeit) => {
                self.mail.update(cx, |m, cx| m.erst_von_hier(zeit, cx));
                self.start_auffrischen(cx);
            }
            Nachricht::OhneNetz(zeit, grund) => {
                self.mail.update(cx, |m, cx| m.ohne_netz(zeit, grund, cx));
                self.start_auffrischen(cx);
            }
            Nachricht::Lokal(z, fehler) => self.einstellungen.update(cx, |e, cx| {
                e.lager = (z, fehler);
                cx.notify();
            }),
            Nachricht::Zahlen(z) => self.mail.update(cx, |m, cx| {
                m.postfach.zaehlen(z, zeit::heute(zeit::windows_zone));
                cx.notify();
            }),
            Nachricht::Mails { ordner, ab, erg } => self.mail.update(cx, |m, cx| m.mails_da(ordner, ab, erg, cx)),
            Nachricht::Gefunden { text, erg, fertig, mehr, fehlen } => {
                self.mail.update(cx, |m, cx| m.gefunden(&text, erg, fertig, (mehr, fehlen), cx))
            }
            Nachricht::Abwesend(erg, geaendert) => {
                self.mail.update(cx, |m, cx| m.abwesend_da(erg.clone(), geaendert, cx));
                let karte = self.einstellungen.read(cx).abwesend.clone();
                karte.update(cx, |k, cx| k.da(erg, geaendert, cx));
            }
            Nachricht::Kategorie(name, farbe, erg) => {
                if erg.is_ok() {
                    self.mail.update(cx, |m, _| m.kategorien.push((name.clone(), farbe)));
                }
                let karte = self.einstellungen.read(cx).kategorien.clone();
                karte.update(cx, |k, cx| k.da(&name, farbe, erg, cx));
            }
            Nachricht::Aufgaben(getan, liste) => {
                let karte = self.start.read(cx).aufgaben.clone();
                karte.update(cx, |k, cx| k.da(getan, liste, cx));
            }
            Nachricht::Kontakte(getan, liste) => self.mail.update(cx, |m, cx| m.kontakte_da(getan, liste, cx)),
            Nachricht::Regeln(erg, tat) => {
                let fehler = erg.as_ref().err().map(|f| f.text());
                let karte = self.einstellungen.read(cx).regeln.clone();
                let namen: Vec<_> = self.mail.read(cx).postfach.alle_ordner().iter().map(|o| o.name.clone()).collect();
                karte.update(cx, |k, cx| k.da(erg, &|i| namen.get(i).cloned(), cx));
                if let Some(echt::RegelTat::Neu(von, i)) = tat {
                    self.mail.update(cx, |m, cx| m.regel_da(&von, i, fehler, cx));
                }
            }
            Nachricht::AlsAnhang(erg) => self.mail.update(cx, |m, cx| m.als_anhang_da(erg, cx)),
            Nachricht::NeuerOrdner(name, erg) => self.mail.update(cx, |m, cx| m.ordner_da(&name, erg, cx)),
            Nachricht::OrdnerGeaendert(i, tat, erg) => self.mail.update(cx, |m, cx| m.ordner_geaendert(i, &tat, erg, cx)),
            Nachricht::Sortiert { wie, ordner, erg } => self.mail.update(cx, |m, cx| m.sortiert_da(wie, ordner, erg, cx)),
            Nachricht::Mail(id, erg) => self.mail.update(cx, |m, cx| m.mail_da(&id, erg, cx)),
            Nachricht::Voraus(id, b) => self.mail.update(cx, |m, cx| m.voraus_da(&id, *b, cx)),
            Nachricht::Person(adresse, a) => self.mail.update(cx, |m, cx| m.person_da(&adresse, a, cx)),
            Nachricht::Schritt(s, erg) => self.mail.update(cx, |m, cx| m.schritt_da(&s, erg, cx)),
            Nachricht::Anhang(h, erg) => self.mail.update(cx, |m, cx| m.anhang_da(h, erg, cx)),
            Nachricht::Hinaus(nummer, senden, erg) => {
                let schief = senden && erg.is_err();
                self.mail.update(cx, |m, cx| {
                    m.hinaus_da(nummer, senden, erg, cx);
                    m.angefangenes_sichern(cx);
                });
                // Wer woanders arbeitet, hält sie sonst für verschickt.
                if schief && (self.bereich != 1 || cx.active_window().is_none()) {
                    if let Some(h) = &self.hinweise {
                        h.zeigen(t!("Eine Mail ging nicht hinaus"), t!("Sie liegt noch bei deinen Mails."), NICHT_HINAUS);
                    }
                }
            }
            Nachricht::Leute(text, erg) => self.mail.update(cx, |m, cx| m.leute_da(&text, erg, cx)),
            Nachricht::Termine(monat, erg) => self.kalender.update(cx, |k, cx| k.termine_da(monat, erg, cx)),
            Nachricht::Fremd(wer, monat, erg) => self.kalender.update(cx, |k, cx| k.fremd_da(&wer, monat, erg, cx)),
            Nachricht::Termin(e) => match *e {
                // Auf eine Einladung lässt sich auch in der Mail antworten.
                Ergebnis::Getan(termin::Tun::Antworten { id, zusage, .. }, erg) if self.mail.read(cx).antwortet_auf(&id) => {
                    let gut = erg.is_ok();
                    self.mail.update(cx, |m, cx| m.einladung_beantwortet(zusage, erg, cx));
                    if gut {
                        self.kalender.update(cx, |k, _| k.neu_laden());
                    }
                }
                e => self.kalender.update(cx, |k, cx| k.ergebnis(e, cx)),
            },
            Nachricht::Belegt(raum, monat, z, netz) => self.kalender.update(cx, |k, cx| k.belegung_da(&raum, monat, z, netz, cx)),
        }
        // Wartete das Schließen nur noch darauf, geht die App jetzt zu.
        if let Some(gut) = geaendert
            && self.mail.update(cx, |m, cx| m.zu_weiter(gut, wo, cx))
            && self.ungefragt(cx).is_none()
        {
            cx.quit();
        }
        self.start_auffrischen(cx);
    }

    fn alles_nachsehen(&mut self, cx: &mut Context<Self>) {
        self.mail.update(cx, |m, cx| m.nachsehen(cx));
        self.posteingang_nachsehen(cx);
        self.kalender.update(cx, |k, _| k.nachsehen());
        // Die automatische Antwort stellt jemand vielleicht in Outlook um.
        if let Some(d) = &self.draht {
            d.holen(Auftrag::Abwesend(None));
        }
    }

    /// Steht ein anderer Ordner offen, erführe die App von neuen Mails sonst nur die Zahl.
    fn posteingang_nachsehen(&self, cx: &App) {
        let (Some(d), p) = (&self.draht, &self.mail.read(cx).postfach) else { return };
        if let Some(i) = p.finden(0, Ablage::Eingang).filter(|i| *i != p.offener()) {
            d.holen(Auftrag::Mails(i, 0));
        }
    }

    /// Die Startseite zeigt mit echtem Postfach nur Echtes. Hier fällt auch auf, was neu ist.
    fn start_auffrischen(&mut self, cx: &mut Context<Self>) {
        let jetzt = zeit::jetzt(zeit::windows_zone);
        let (heute, minute) = (jetzt.tag, jetzt.minute);
        let (termine, raeume) = self.kalender.read_with(cx, |k, _| (k.termine_heute(), k.raeume_jetzt()));
        let mail = self.mail.read(cx);
        let post = match &mail.stand {
            Stand::Demo => Post::Demo,
            Stand::Verbindet => Post::Verbindet,
            Stand::Da => Post::Da,
            Stand::Getrennt(grund) => Post::Getrennt(grund.clone()),
        };
        let mut sachen = vec![];
        if let Post::Getrennt(grund) = &post {
            sachen.push(brauche::getrennt(grund));
        }
        // Ohne Grund: Die Verbindung entsteht gerade, das ist keine Störung.
        if let Some((_, grund)) = mail.ohne.as_ref().filter(|(_, g)| !g.is_empty()) {
            sachen.push(brauche::getrennt(grund));
        }
        let ohne = mail.ohne.clone();
        sachen.extend(brauche::systeme(&self.systeme.read(cx).probleme()));
        let bald = |t: &&deskpulse_kern::kalender::Termin| t.von <= minute + 60;
        let naechster = termine.as_deref().and_then(|t| brauche::naechster(t, minute)).filter(bald);
        sachen.extend(naechster.and_then(|t| brauche::termin(std::slice::from_ref(t), minute)));
        if let Some(betreff) = mail.nicht_gesendet(cx) {
            sachen.push(brauche::nicht_gesendet(&betreff));
        }
        if post == Post::Da {
            sachen.extend(brauche::mails(&mail.postfach));
        }
        sachen.extend(brauche::tickets(self.tickets.read(cx).offene()));

        let w = &self.einstellungen.read(cx).wahl;
        let mut hinweise = vec![];
        let neu = self.melder.mails(&mail.postfach, moment(heute, minute));
        // Wer die App gerade vor sich hat, sieht die Mail auch so.
        if !neu.is_empty() && w.hinweis_mail && cx.active_window().is_none() {
            hinweise.push((brauche::mail_hinweis(&neu, w.hinweis_inhalt), 1));
        }
        let bald = self.kalender.read(cx).termine_bald();
        let mut faellig = self.melder.termine(&bald, heute, minute);
        if !faellig.is_empty()
            && let Some(d) = &self.gemeldet
        {
            // Klappt es nicht, kommt der Hinweis nach dem nächsten Start eben noch einmal.
            let _ = self.melder.sichern(d);
        }
        // Der nächste steht am Ende und damit groß im Hinweis.
        faellig.sort_by_key(|t| std::cmp::Reverse((t.tag, t.von)));
        for t in faellig {
            if w.hinweis_termin {
                self.erinnert.insert(0, t.clone());
                hinweise.push((brauche::termin_hinweis(t, heute, minute, w.hinweis_inhalt), 2));
            }
        }
        // Was vorbei ist, braucht keine Erinnerung mehr. Die Minuten zählen weiter.
        let vorher = self.erinnert.len();
        self.erinnert.retain(|t| t.ganztags && t.tag >= heute || moment(t.tag, t.bis) > moment(heute, minute));
        if vorher > 0 {
            cx.notify();
        }
        if let Some(h) = &self.hinweise {
            // Windows sagt beim Klick nicht, auf welchen. Darum kommt immer nur einer, der alles nennt.
            if let Some(((titel, text), bereich)) = hinweise.pop() {
                let dazu: String = hinweise.iter().map(|((t, _), _)| format!("\n{t}")).collect();
                let text = text + &dazu;
                let da = h.zeigen(&titel, &text, bereich);
                mess::notiz("hinweis", usize::from(da));
            }
        }

        let laedt = post == Post::Verbindet;
        self.einstellungen.update(cx, |e, cx| {
            if e.ohne != ohne {
                e.ohne = ohne;
                cx.notify();
            }
            e.post_setzen(post, cx)
        });
        let lage = Lage { heute, jetzt: minute, laedt, sachen, nur_mails: self.nur_mails, termine, raeume };
        self.start.update(cx, |s, cx| s.echt(lage, cx));
    }

    /// Dorthin, worum es in einer Zeile oder einem Hinweis geht.
    fn gehe(&mut self, ziel: Ziel, window: &mut Window, cx: &mut Context<Self>) {
        let bereich = match ziel {
            Ziel::Ungelesene | Ziel::Posteingang | Ziel::Mail(_) | Ziel::Mails => 1,
            Ziel::Kalender | Ziel::Raeume => 2,
            Ziel::Tickets => 3,
            Ziel::Systeme => 4,
            Ziel::Einstellungen => 5,
        };
        self.wechseln(bereich, window, cx);
        if bereich == 2 {
            return self.kalender.update(cx, |k, cx| k.heute_zeigen(ziel == Ziel::Raeume, cx));
        }
        if bereich != 1 || ziel == Ziel::Mails {
            return;
        }
        self.mail.update(cx, |m, cx| {
            m.postfach.filtern(if ziel == Ziel::Ungelesene { Filter::Ungelesen } else { Filter::Alle });
            m.eigener_posteingang(window, cx);
            let Ziel::Mail(id) = ziel else { return };
            // Liegt sie inzwischen woanders, bleibt der Posteingang stehen.
            m.soll_auf = Some(id);
            cx.notify();
        });
    }

    /// Hell, Dunkel, hoher Kontrast und Bewegung so, wie Windows es gerade will.
    /// Wie viele Mails im eigenen Posteingang noch niemand gelesen hat. Geteilte Postfächer zählen nicht mit.
    fn symbolzahl_zeigen(&mut self, cx: &App) {
        let p = &self.mail.read(cx).postfach;
        let n = p.finden(0, Ablage::Eingang).map_or(0, |i| p.ungelesen(i));
        if let Some(z) = &mut self.symbolzahl {
            z.zeigen(n);
        }
    }

    fn windows_folgen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(z) = &mut self.symbolzahl {
            z.vergessen();
        }
        self.symbolzahl_zeigen(cx);
        let w = &self.einstellungen.read(cx).wahl;
        let signaturen = w.signaturen.clone();
        let ganz = w.clone();
        let postfaecher = w.postfaecher.clone();
        let bausteine = w.bausteine.clone();
        let (rechtschreibung, woerter) = (w.rechtschreibung, w.woerter.clone());
        let (kompakt, lesen, weiter, anhang) = (w.kompakt, w.lesen, w.weiter, w.anhang_pruefen);
        let (nachfragen, eigenes_schreiben) = (w.nachfragen, w.eigenes_schreiben);
        let (unterhaltungen, lokal) = (w.unterhaltungen, system::lokal(w));
        let (tickets, systeme) = (w.zeigt(wahl::TICKETS), w.zeigt(wahl::SYSTEME));
        self.tickets.update(cx, |t, cx| t.schalten(tickets, cx));
        self.systeme.update(cx, |s, cx| s.schalten(systeme, cx));
        self.start.update(cx, |s, cx| s.systeme_zeigen(systeme, cx));
        self.mail.update(cx, |m, cx| {
            m.signaturen = signaturen;
            m.bausteine = bausteine;
            m.anhang_pruefen = anhang;
            (m.nachfragen, m.eigenes_schreiben) = (nachfragen, eigenes_schreiben);
            m.fenster_nachziehen(cx);
            m.lesen_wie(lesen, weiter);
            m.postfaecher = postfaecher;
            m.lokal_setzen(lokal);
            if m.postfach.unterhaltungen() != unterhaltungen {
                m.postfach.unterhaltungen_zeigen(unterhaltungen);
                m.geaendert(cx);
            }
            if m.kompakt != kompakt {
                m.kompakt = kompakt;
                m.geaendert(cx);
            }
        });
        feld::einstellen(rechtschreibung, &woerter, cx);
        self.groesse_anpassen(window, cx);
        optik(&ganz, self.aussehen_fest, self.ruhig_fest, window, cx);
    }

    /// Schrift und alles andere so groß wie gewünscht, soweit das Fenster dafür reicht.
    fn groesse_anpassen(&mut self, window: &Window, cx: &mut Context<Self>) {
        let vorher = massstab();
        if groesse_wie(&self.einstellungen.read(cx).wahl, self.groesse_fest, window) {
            // Die Listen kennen ihre Höhen im Voraus.
            self.mail.update(cx, |m, cx| m.geaendert(cx));
            self.tickets.update(cx, |t, cx| t.hoehen_setzen(cx));
            self.kalender.read(cx).groesse_neu(massstab() / vorher);
            // Nicht gleich: Die Änderung kann gerade aus den Einstellungen kommen.
            let seite = self.einstellungen.downgrade();
            cx.defer(move |cx| drop(seite.update(cx, |e, cx| e.vorschau_neu(cx))));
            cx.refresh_windows();
        }
    }

    /// Was immer stimmen muss. Für den virtuellen Nutzer.
    /// Der virtuelle Nutzer tut, was er mit blindem Klicken fast nie erreicht.
    fn griff(&mut self, n: usize, window: &mut Window, cx: &mut Context<Self>) {
        match self.bereich {
            1 => self.mail.update(cx, |s, cx| s.griff(n, window, cx)),
            2 => self.kalender.update(cx, |s, cx| s.griff(n, window, cx)),
            3 => self.tickets.update(cx, |s, cx| s.griff(n, window, cx)),
            4 => self.systeme.update(cx, |s, cx| s.griff(n, window, cx)),
            _ => {}
        }
    }

    fn stimmt(&self, cx: &App) -> Result<(), String> {
        self.mail.read(cx).postfach.stimmt()
    }

    fn platz_ansehen(&mut self, window: &Window) {
        let (b, maximiert) = match window.window_bounds() {
            WindowBounds::Windowed(b) => (b, false),
            WindowBounds::Maximized(b) | WindowBounds::Fullscreen(b) => (b, true),
        };
        let z = |p: Pixels| p.as_f32();
        self.platz = Some(Fensterplatz {
            x: z(b.origin.x),
            y: z(b.origin.y),
            breite: z(b.size.width),
            hoehe: z(b.size.height),
            maximiert,
        });
    }

    fn platz_sichern(&self) {
        if let (true, Some(platz), Some(ordner)) = (self.platz_merken, &self.platz, system::ordner()) {
            // Klappt das nicht, öffnet das Fenster beim nächsten Mal am Standardplatz.
            let _ = platz.sichern(&ordner.join("fenster.json"));
        }
    }

    /// Kürzel gelten im ganzen Fenster, auch wenn gerade nichts den Fokus hat. Hingen sie an
    /// einem Element, wären sie tot, sobald der angeklickte Knopf verschwindet.
    fn kuerzel(window: &Window, cx: &mut Context<Self>) {
        Self::kurz(window, cx, |this, b: &Bereich, window, cx| {
            if this.in_der_leiste(b.0, cx) {
                this.wechseln(b.0, window, cx);
            }
        });
        Self::kurz(window, cx, |this, _: &Suchen, window, cx| {
            if this.bereich == 3 {
                return this.tickets.update(cx, |t, cx| t.suchen(window, cx));
            }
            if this.bereich == 2 {
                return this.kalender.update(cx, |k, cx| k.suchen(window, cx));
            }
            this.wechseln(1, window, cx);
            this.mail.update(cx, |m, cx| m.suchen(window, cx));
        });
        Self::kurz(window, cx, |this, _: &Groesser, _, cx| {
            this.einstellungen.update(cx, |e, cx| e.groesse_aendern(Some(true), cx));
        });
        Self::kurz(window, cx, |this, _: &Kleiner, _, cx| {
            this.einstellungen.update(cx, |e, cx| e.groesse_aendern(Some(false), cx));
        });
        Self::kurz(window, cx, |this, _: &Normalgross, _, cx| {
            this.einstellungen.update(cx, |e, cx| e.groesse_aendern(None, cx));
        });
        Self::kurz(window, cx, |this, _: &FehlerMelden, window, cx| {
            this.wechseln(5, window, cx);
            this.einstellungen.update(cx, |e, cx| e.bericht_auf(window, cx));
        });
        Self::kurz(window, cx, |this, b: &Befehl, window, cx| match this.bereich {
            // Dort gibt es nichts Eigenes anzulegen, also eine Mail wie im Posteingang.
            0 if b.0 == Tun::Neu => {
                this.wechseln(1, window, cx);
                this.mail.update(cx, |m, cx| m.kuerzel(Tun::Neu, window, cx));
            }
            // Weiterleiten lässt sich dort nichts, da sucht Strg+F wie in den meisten Programmen.
            0 | 2 if b.0 == Tun::Antwort(Antwort::Weiter) => window.dispatch_action(Box::new(Suchen), cx),
            1 => this.mail.update(cx, |m, cx| m.kuerzel(b.0, window, cx)),
            2 => this.kalender.update(cx, |k, cx| k.tun(b.0, window, cx)),
            3 => this.tickets.update(cx, |t, cx| match b.0 {
                Tun::Neu => t.neues(window, cx),
                Tun::Antwort(Antwort::Absender | Antwort::Alle) => t.antworten(window, cx),
                _ => {}
            }),
            _ => {}
        });
        Self::kurz(window, cx, |this, _: &Rechtschreibung, window, cx| {
            let sonst = || (this.bereich == 1).then(|| this.mail.read(cx).textfeld()).flatten();
            let Some(f) = feld::aktives(window, cx).or_else(sonst) else { return };
            this.menue_zu(window, cx);
            let Some(s) = feld::naechste(&f, window, cx) else { return };
            // Erst nach dem nächsten Bild steht fest, wo die Stelle liegt.
            cx.on_next_frame(window, move |this, window, cx| {
                let ort = f.platz(&s.ort, cx).unwrap_or_else(|| window.mouse_position());
                this.feldmenue_auf(f, Some(s), ort, window, cx);
            });
        });
        Self::kurz(window, cx, |this, _: &Zurueck, window, cx| {
            if this.menue_zu(window, cx) {
                return;
            }
            match this.bereich {
                0 => this.start.update(cx, |x, cx| x.schliessen(window, cx)),
                1 => this.mail.update(cx, |x, cx| x.schliessen(window, cx)),
                2 => this.kalender.update(cx, |x, cx| x.schliessen(window, cx)),
                3 => this.tickets.update(cx, |x, cx| x.schliessen(window, cx)),
                4 => this.systeme.update(cx, |x, cx| x.schliessen(window, cx)),
                _ => this.einstellungen.update(cx, |x, cx| x.schliessen(window, cx)),
            }
        });
    }

    fn kurz<A: Action + Clone>(window: &Window, cx: &mut Context<Self>, tun: fn(&mut Self, &A, &mut Window, &mut Context<Self>)) {
        let (griff, ich) = (window.window_handle(), cx.weak_entity());
        App::on_action(cx, move |a: &A, cx| {
            let (a, ich) = (a.clone(), ich.clone());
            // Das Fenster ist während der Taste noch in Arbeit, darum gleich danach.
            cx.defer(move |cx| {
                let _ = griff.update(cx, |_, window, cx| ich.update(cx, |this, cx| tun(this, &a, window, cx)));
            });
        });
    }

    fn wechseln(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.bereich != i {
            protokoll::notiz("Bereich", BEREICHE[i].1);
        }
        // Ein Knopf der Leiste gehört zu keinem Bereich.
        self.zuletzt[self.bereich] = window.focused(cx).filter(|f| !self.leiste.contains(f));
        self.bereich = i;
        if i != 1 {
            self.mail.update(cx, |m, _| m.original_verstecken());
        }
        if i != 4 {
            self.systeme.read(cx).fern_verstecken();
        }
        // Regeln stellt jemand vielleicht in Outlook um.
        if let Some(d) = self.draht.as_ref().filter(|_| i == 5) {
            d.holen(Auftrag::Regeln(None));
        }
        if let Some(d) = self.draht.as_ref().filter(|_| i == 0) {
            d.holen(Auftrag::Aufgaben(None));
        }
        // Solange niemand hinsah, blieben Räume und fremde Kalender, wie sie waren.
        if matches!(i, 0 | 2) {
            self.kalender.update(cx, |k, _| k.nachsehen_wenn_alt());
        }
        match i {
            1 => self.mail.read(cx).fokus_hier(self.zuletzt[i].as_ref(), cx).focus(window, cx),
            2 => self.kalender.read(cx).fokus_hier(self.zuletzt[i].as_ref(), cx).focus(window, cx),
            3 => self.tickets.read(cx).fokus_hier(self.zuletzt[i].as_ref(), cx).focus(window, cx),
            4 => self.systeme.read(cx).fokus.clone().focus(window, cx),
            5 => self.einstellungen.read(cx).fokus.clone().focus(window, cx),
            _ => self.leiste[i].focus(window, cx),
        }
        cx.notify();
    }

    /// Tickets und Systeme nur, wenn sie an sind, den Kalender nur, wenn das Postfach einen hat. Wo man gerade ist, das steht immer da.
    fn in_der_leiste(&self, i: usize, cx: &App) -> bool {
        i == self.bereich || self.einstellungen.read(cx).wahl.zeigt(i) && !(i == 2 && self.nur_mails)
    }

    fn seitenleiste(&self, schmal: bool, s: Stil, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("bereiche")
            .role(Role::Navigation)
            .aria_label(t!("Bereiche"))
            .flex()
            .flex_col()
            .flex_none()
            .gap(px(ABSTAND_XS))
            .h_full()
            .w(px(if schmal { 64. } else { 96. }))
            .px(px(if schmal { 8. } else { 6. }))
            .pt(px(20.))
            .overflow_y_scroll()
            .children(BEREICHE.iter().enumerate().filter(|(i, _)| self.in_der_leiste(*i, cx)).map(|(i, (zeichen, name))| {
                let an = self.bereich == i;
                let farbe = if an && s.kontrast { s.on_solid } else { s.ink };
                Button::new(("bereich", i))
                    .accessibility_label(t!(*name))
                    .role(Role::Tab)
                    .aria_selected(an)
                    .aria_keyshortcuts(tf!("Control+{}", i + 1))
                    .track_focus(&self.leiste[i])
                    .flex()
                    .flex_none()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(3.))
                    .h(px(if schmal { 48. } else { 58. }))
                    .rounded(px(14.))
                    .schrift(Schrift { staerke: if an { 600. } else { 400. }, ..SCHRIFT_SMALL })
                    .text_color(farbe)
                    .bg(match (an, s.kontrast) {
                        (true, true) => s.solid,
                        (true, false) => s.hauch(0.16),
                        _ => transparent_black(),
                    })
                    .when(!an, |b| b.drueber(s, move |b| b.bg(s.hauch(0.10))))
                    .focus_visible(move |b| ring(b, s.ground, s.accent))
                    .child(symbol(zeichen, an, farbe))
                    .when(!schmal, |b| b.child(t!(*name)))
                    .on_click(cx.listener(move |this, _, window, cx| this.wechseln(i, window, cx)))
            }))
    }

    /// Eine Minute nach dem Start, dann einmal am Tag. Ohne Netz bleibt es still.
    fn nach_fassung_sehen(cx: &mut Context<Self>) -> Task<()> {
        cx.spawn(async move |this, cx| {
            let mut warten = Duration::from_secs(60);
            loop {
                cx.background_executor().timer(warten).await;
                warten = Duration::from_secs(24 * 60 * 60);
                let soll = system::vorgabe(system::Vorgabe::Fassung);
                match this.read_with(cx, |this, cx| soll.unwrap_or(this.einstellungen.read(cx).wahl.hinweis_fassung)) {
                    Ok(true) => {}
                    Ok(false) => continue,
                    Err(_) => return,
                }
                let da = cx.background_spawn(async { deskpulse_konto::neues::neuere(env!("CARGO_PKG_VERSION")) }).await;
                let Ok(Some(nummer)) = da else { continue };
                let _ = this.update(cx, |this, cx| {
                    // Jede Fassung nur einmal, der Knopf oben bleibt.
                    if this.einstellungen.update(cx, |e, cx| e.fassung_melden(&nummer, cx))
                        && let Some(h) = &this.hinweise
                    {
                        h.zeigen(
                            &tf!("DeskPulse {nummer} ist da"; nummer),
                            t!("Klick hier, um sie auf GitHub zu laden."),
                            FASSUNG,
                        );
                    }
                    this.neue_fassung = Some(nummer);
                    cx.notify();
                });
            }
        })
    }

    fn titelleiste(&self, schmal: bool, window: &Window, s: Stil) -> impl IntoElement {
        let farbe = s.hero_ink;
        let knopf_oben = |id: &'static str| {
            Button::new(id)
                .schrift(SCHRIFT_SMALL)
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .gap(px(6.))
                .h(px(26.))
                .mt(px(4.))
                .mr(px(ABSTAND_XS))
                .px(px(10.))
                .rounded(px(8.))
                .text_color(farbe)
                .drueber(s, move |b| if s.kontrast { b.bg(s.solid).text_color(s.on_solid) } else { b.bg(farbe.opacity(0.12)) })
                .focus_visible(move |b| ring(b, s.hero, farbe))
        };
        div()
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .h(px(32.))
            .flex()
            .child(div().id("ziehen").flex_1().h_full().window_control_area(WindowControlArea::Drag))
            .children(self.neue_fassung.as_ref().map(|nummer| {
                knopf_oben("neue-fassung")
                    .accessibility_label(tf!("Neue Fassung {nummer}, auf GitHub ansehen"; nummer))
                    .child(if schmal { nummer.clone() } else { tf!("Neue Fassung {nummer}"; nummer) })
                    .tooltip(teile::kurzhilfe(t!("Auf GitHub ansehen und laden")))
                    .on_click(|_, _, cx| draussen::projekt("/releases/latest", cx))
            }))
            // In jedem Bereich an derselben Stelle: Wen etwas stört, der soll nicht suchen müssen.
            .child(
                knopf_oben("fehler-melden")
                    .accessibility_label(t!("Fehler melden"))
                    .aria_keyshortcuts("F1")
                    .child(teile::kleinzeichen(teile::zeichen::KAEFER, 14.))
                    .when(!schmal, |b| b.child(t!("Fehler melden")))
                    .tooltip(teile::kurzhilfe(t!("Fehler melden (F1)")))
                    .on_click(|_, window, cx| window.dispatch_action(Box::new(FehlerMelden), cx)),
            )
            .children(fensterknoepfe(window, s))
    }
}

/// Hell, Dunkel, hoher Kontrast und Bewegung so, wie Windows und die Einstellungen es wollen.
fn optik(w: &Einstellungen, fest: Option<Aussehen>, ruhig: bool, window: &Window, cx: &mut App) {
    let dunkel = matches!(window.appearance(), WindowAppearance::Dark | WindowAppearance::VibrantDark);
    // Hoher Kontrast geht vor: Wer ihn in Windows anschaltet, braucht ihn.
    let aussehen = fest.unwrap_or(match (system::hoher_kontrast(), w.aussehen) {
        (true, _) => Aussehen::Kontrast,
        (_, wahl::Aussehen::Dunkel) => Aussehen::Dunkel,
        (_, wahl::Aussehen::Windows) if dunkel => Aussehen::Dunkel,
        _ => Aussehen::Hell,
    });
    // Ohne echte Grafikkarte und aus der Ferne kostet jede Bewegung Prozessorzeit.
    let langsam = window.gpu_specs().is_some_and(|g| g.is_software_emulated) || system::fernsitzung();
    cx.set_reduce_motion(ruhig || w.ruhig || langsam || !system::bewegung_erwuenscht());
    let dunkel = match aussehen {
        Aussehen::Kontrast => Stil::neu(aussehen).ground.l < 0.5,
        a => a == Aussehen::Dunkel,
    };
    Stil::neu(aussehen).anwenden(dunkel, cx);
}

/// So groß wie gewünscht, soweit das Fenster dafür reicht. Sagt, ob es sich geändert hat.
fn groesse_wie(w: &Einstellungen, fest: Option<u32>, window: &Window) -> bool {
    let wunsch = fest.or(w.groesse).unwrap_or_else(system::textgroesse);
    let platz = window.viewport_size();
    groesse_setzen(wahl::passende_groesse(wunsch, platz.width.as_f32(), platz.height.as_f32()))
}

/// Minimieren, Maximieren, Schließen. Wir zeichnen sie, bedient werden sie von Windows. So klappen auch die Snap-Layouts.
fn fensterknoepfe(window: &Window, s: Stil) -> [Stateful<Div>; 3] {
    let farbe = s.hero_ink;
    let voll = if window.is_maximized() { ("\u{E923}", t!("Verkleinern")) } else { ("\u{E922}", t!("Maximieren")) };
    let knoepfe = [
        ("min", "\u{E921}", t!("Minimieren"), WindowControlArea::Min),
        ("max", voll.0, voll.1, WindowControlArea::Max),
        ("zu", "\u{E8BB}", t!("Schließen"), WindowControlArea::Close),
    ];
    knoepfe.map(|(id, zeichen, name, art)| {
        let zu = art == WindowControlArea::Close;
        div()
            .id(id)
            .role(Role::Button)
            .aria_label(name)
            .window_control_area(art)
            .w(px(46.))
            .h_full()
            .flex()
            .items_center()
            .justify_center()
            .font_family("Segoe Fluent Icons")
            .font_fallbacks_mdl2()
            .text_size(px(10.))
            .text_color(farbe)
            .drueber(s, move |d| match (zu, s.kontrast) {
                (_, true) => d.bg(s.solid).text_color(s.on_solid),
                // Das Rot von Windows für Schließen.
                (true, _) => d.bg(rgb(0xC42B1C)).text_color(white()),
                _ => d.bg(farbe.opacity(0.12)),
            })
            .child(zeichen)
    })
}

trait Rueckfall: Styled + Sized {
    /// Windows 10 kennt „Segoe Fluent Icons“ noch nicht.
    fn font_fallbacks_mdl2(mut self) -> Self {
        self.text_style().font_fallbacks = Some(FontFallbacks::from_fonts(vec!["Segoe MDL2 Assets".into()]));
        self
    }
}
impl<T: Styled> Rueckfall for T {}

impl MitMenue<FeldTun> for Fenster {
    fn menue(&mut self) -> &mut Option<Menue<FeldTun>> {
        &mut self.feldmenue
    }
    fn menue_tun(&mut self, tun: FeldTun, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(f) = self.feld.take() {
            // Manches davon ändert dieses Fenster, darum erst danach.
            window.defer(cx, move |window, cx| feld::tun(&f, tun, window, cx));
        }
    }
}

impl Fenster {
    fn feldmenue_auf(
        &mut self,
        f: Feld,
        stelle: Option<Stelle>,
        ort: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (kopf, punkte) = feld::punkte(&f, stelle.as_ref(), cx);
        self.feld = Some(f);
        self.menue_auf(ort, punkte, window, cx);
        if let Some(m) = &mut self.feldmenue {
            m.kopf = kopf;
        }
    }
}

impl Fenster {
    /// Verschiebt die gezeigte Erinnerung oder nimmt sie weg.
    fn erinnerung_weg(&mut self, minuten: Option<u32>, cx: &mut Context<Self>) {
        if self.erinnert.is_empty() {
            return;
        }
        let t = self.erinnert.remove(0);
        if let Some(n) = minuten {
            let jetzt = zeit::jetzt(zeit::windows_zone);
            self.melder.verschieben(&t, moment(jetzt.tag, jetzt.minute) + i64::from(n));
            if let Some(d) = &self.gemeldet {
                // Klappt es nicht, gilt es bis zum Schließen der App.
                let _ = self.melder.sichern(d);
            }
        }
        cx.notify();
    }

    /// Unten im Fenster und nicht darüber: Eine gestaltete Mail läge sonst davor.
    fn erinnerung(&self, schmal: bool, s: Stil, cx: &mut Context<Self>) -> Option<Div> {
        let t = self.erinnert.first()?;
        let jetzt = zeit::jetzt(zeit::windows_zone);
        let (titel, text) = brauche::termin_hinweis(t, jetzt.tag, jetzt.minute, true);
        let mehr = match self.erinnert.len() - 1 {
            0 => String::new(),
            n => tf!(", danach noch {n}"; n),
        };
        let tu = |id: &'static str, text: &'static str, cx: &mut Context<Self>| {
            knopf(id, text, Art::Ruhig, cx).h(px(32.)).px(px(12.)).tasten_bleiben()
        };
        let noch = i64::from(t.tag.0 - jetzt.tag.0) * 1440 + i64::from(t.von) - i64::from(jetzt.minute);
        Some(
            div()
                .flex()
                .flex_none()
                .flex_wrap()
                .items_center()
                .gap(px(ABSTAND_S))
                .mx(px(ABSTAND_M))
                .my(px(ABSTAND_S))
                .px(px(ABSTAND_L))
                .py(px(ABSTAND_S))
                .rounded(px(ECKE_ROW))
                .bg(s.surface)
                .when(s.kontrast, |d| d.border_1().border_color(s.ink))
                .child(kleinzeichen(zeichen::GLOCKE, 16.).flex_none().text_color(s.accent))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(if schmal { 160. } else { 240. }))
                        .child(satz("erinnerung", titel, SCHRIFT_HEADLINE, s.ink).truncate())
                        .child(satz("erinnerung-wann", format!("{text}{mehr}"), SCHRIFT_SECONDARY, s.soft).truncate()),
                )
                .when(!schmal, |d| {
                    d.child(tu("erinnerung-kalender", t!("Ansehen"), cx).on_click(cx.listener(|this, _, window, cx| {
                        this.gehe(Ziel::Kalender, window, cx);
                    })))
                })
                .child(
                    tu("erinnerung-5", t!("In 5 Minuten"), cx)
                        .on_click(cx.listener(|this, _, _, cx| this.erinnerung_weg(Some(5), cx))),
                )
                .when(noch > 5, |d| {
                    d.child(
                        tu("erinnerung-beginn", t!("Zum Beginn"), cx)
                            .on_click(cx.listener(move |this, _, _, cx| this.erinnerung_weg(Some(noch as u32), cx))),
                    )
                })
                .child(
                    tu("erinnerung-weg", t!("Schließen"), cx)
                        .on_click(cx.listener(|this, _, _, cx| this.erinnerung_weg(None, cx))),
                ),
        )
    }
}

impl Render for Fenster {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        nutzer::BILDER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        datei::schaerfe(window.scale_factor());
        // Der virtuelle Nutzer hat keine echte Maus.
        let maus = window.is_window_hovered() || draussen::gesperrt();
        if Stil::von(cx).maus != maus {
            cx.global_mut::<Stil>().maus = maus;
        }
        let s = Stil::von(cx);
        let verdeckt = self.feldmenue.is_some();
        // Danach fragt Windows vor dem Herunterfahren.
        let mensch = self.kalender.read(cx).etwas_offen()
            || self.tickets.read(cx).etwas_offen()
            || self.systeme.read(cx).setzt_gerade_zurueck()
            || self.einstellungen.read(cx).abwesend.read(cx).offen();
        let offen = match () {
            () if self.draht.is_none() => 0,
            () if mensch => system::BRAUCHT_DICH,
            () => u8::from(self.mail.read(cx).etwas_offen()),
        };
        system::ANGEFANGEN.store(offen, std::sync::atomic::Ordering::Relaxed);
        if self.mail.update(cx, |m, _| std::mem::take(&mut m.herzeigen)) {
            cx.defer_in(window, |this, window, cx| {
                if this.bereich != 1 {
                    this.wechseln(1, window, cx);
                }
                window.activate_window();
            });
        }
        if self.systeme.read(cx).verdeckt != verdeckt {
            self.systeme.update(cx, |x, cx| {
                x.verdeckt = verdeckt;
                cx.notify();
            });
        }
        if self.mail.read(cx).verdeckt != verdeckt {
            self.mail.update(cx, |m, cx| {
                m.verdeckt = verdeckt;
                cx.notify();
            });
        }
        let schmal = window.viewport_size().width < px(760.);
        div()
            .size_full()
            // Nach dem Tippen übersieht GPUI die Maus, bis sie sich bewegt. Beim Ziehen aus dem Explorer meldet
            // Windows das aber anders, und die Datei fiele ins Leere.
            .on_drag_move(|e: &DragMoveEvent<ExternalPaths>, window, cx| {
                if window.last_input_was_keyboard() {
                    let e = e.event.clone();
                    window.defer(cx, |window, cx| {
                        window.dispatch_event(PlatformInput::MouseMove(e), cx);
                    });
                }
            })
            .relative()
            .flex()
            .bg(s.ground)
            .text_color(s.ink)
            .schrift(SCHRIFT_BODY)
            .child(self.seitenleiste(schmal, s, cx))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .flex_col()
                    .child(div().flex_1().min_h_0().w_full().map(|d| match self.bereich {
                        0 => d.child(self.start.clone()),
                        1 => d.child(self.mail.clone()),
                        2 => d.child(self.kalender.clone()),
                        3 => d.child(self.tickets.clone()),
                        4 => d.child(self.systeme.clone()),
                        _ => d.child(self.einstellungen.clone()),
                    }))
                    .children(self.erinnerung(schmal, s, cx)),
            )
            .child(self.titelleiste(schmal, window, s))
            .children(self.menue_zeichnen(cx))
            .when(self.vorhang.is_some(), |d| {
                d.child(div().absolute().inset_0().bg(s.hero).with_animation(
                    "vorhang",
                    Animation::new(VORHANG).with_easing(ease_in_out),
                    |d, x| d.opacity(1. - x),
                ))
            })
    }
}

/// Oben links auf dem ersten Bildschirm, der nicht der Hauptbildschirm ist. Gibt es keinen, kommt es danach mit `beiseite` aus dem Bild.
fn nebenplatz(schalter: &Schalter, cx: &App) -> (WindowBounds, Option<DisplayId>) {
    let (b, h) = schalter.groesse.unwrap_or((1240., 820.));
    let haupt = cx.primary_display().map(|d| d.id());
    let neben = cx.displays().into_iter().find(|d| Some(d.id()) != haupt);
    let ort = neben.as_ref().map_or(Point::default(), |d| d.bounds().origin);
    (WindowBounds::Windowed(Bounds::new(ort, size(gpui_kit::px(b), gpui_kit::px(h)))), neben.map(|d| d.id()))
}

/// Der gemerkte Platz, wenn sein Bildschirm noch da ist. Sonst mittig.
fn fensterplatz(schalter: &Schalter, cx: &App) -> (WindowBounds, Option<DisplayId>) {
    if let Some((b, h)) = schalter.groesse {
        return (WindowBounds::Windowed(Bounds::centered(None, size(gpui_kit::px(b), gpui_kit::px(h)), cx)), None);
    }
    let gemerkt = system::ordner().and_then(|o| Fensterplatz::laden(&o.join("fenster.json"))).and_then(|p| {
        let maße = |d: &std::rc::Rc<dyn PlatformDisplay>| {
            let b = d.visible_bounds();
            (b.origin.x.as_f32(), b.origin.y.as_f32(), b.size.width.as_f32(), b.size.height.as_f32())
        };
        // Ragt es über den Rand, gehört es dorthin, wo das meiste davon liegt.
        let passend = cx.displays().into_iter().filter(|d| p.greifbar(maße(d)));
        let schirm = passend.max_by(|a, b| p.flaeche(maße(a)).total_cmp(&p.flaeche(maße(b))))?;
        let b = Bounds::new(point(gpui_kit::px(p.x), gpui_kit::px(p.y)), size(gpui_kit::px(p.breite), gpui_kit::px(p.hoehe)));
        Some((if p.maximiert { WindowBounds::Maximized(b) } else { WindowBounds::Windowed(b) }, Some(schirm.id())))
    });
    gemerkt.unwrap_or_else(|| {
        (WindowBounds::Windowed(Bounds::centered(None, size(gpui_kit::px(1240.), gpui_kit::px(820.)), cx)), None)
    })
}

/// Der erste Start ist durch: Im selben Fenster geht die App auf.
fn nach_der_begruessung(
    mut schalter: Schalter,
    was: willkommen::Wahl,
    mut wahl: Einstellungen,
    window: &mut Window,
    cx: &mut App,
) {
    let netz = schalter.wirklich();
    if let Some(d) = schalter.einstellungsdatei().filter(|_| netz)
        && wahl.sichern(&d).is_err()
    {
        protokoll::notiz("App", t!("Die Einstellungen ließen sich nicht speichern."));
    }
    schalter.demo = matches!(was, willkommen::Wahl::Demo);
    if !netz && !schalter.demo {
        // Beim Ansehen kommt danach der erfundene Server, nie das echte Postfach.
        (schalter.echt, schalter.erfunden) = (true, true);
    } else if !schalter.demo {
        system::bereiche_behalten(&mut wahl);
    }
    let (echt, bereich) = wahl.beginn(schalter.echt, schalter.demo, schalter.bereich);
    schalter.echt = echt;
    let fenster = aufbauen(schalter, wahl, bereich, window, cx);
    fenster.update(cx, |f, cx| {
        f.vorhang = Some(cx.spawn(async |this: WeakEntity<Fenster>, cx| {
            cx.background_executor().timer(VORHANG).await;
            let _ = this.update(cx, |this, cx| {
                this.vorhang = None;
                cx.notify();
            });
        }));
    });
    window.replace_root(cx, |window, cx| gpui_kit::base::Root::new(fenster, window, cx));
}

/// Das Fenster mit allem darin, dazu, was die Schalter gleich am Anfang wollen.
fn aufbauen(schalter: Schalter, wahl: Einstellungen, bereich: usize, window: &mut Window, cx: &mut App) -> Entity<Fenster> {
    let fenster = cx.new(|cx| Fenster::neu(&schalter, wahl, bereich, window, cx));
    let dauer = schalter.dauer();
    let (start, mail) = (fenster.read(cx).start.clone(), fenster.read(cx).mail.clone());
    let kalender = fenster.read(cx).kalender.clone();
    if let Some(p) = schalter.royal.clone() {
        fenster.read(cx).systeme.clone().update(cx, |s, cx| s.fern_einlesen(p, cx));
    }
    if let Some(z) = schalter.fern.clone() {
        fenster.read(cx).systeme.clone().update(cx, |s, cx| s.fern_probe(z, window, cx));
    }
    if let Some(i) = schalter.ansicht.filter(|_| bereich == 4) {
        fenster.read(cx).systeme.clone().update(cx, |s, cx| s.reiter_waehlen(i, cx));
    } else if let Some(i) = schalter.ansicht {
        kalender.update(cx, |k, cx| k.ansicht_waehlen(i, cx));
    }
    if let Some(i) = schalter.mail.filter(|_| bereich == 3) {
        fenster.read(cx).tickets.clone().update(cx, |t, _| t.anfangs(i, schalter.antworten));
    } else if let Some(i) = schalter.mail {
        mail.update(cx, |m, cx| m.oeffnen_nummer(i, window, cx));
    }
    let ganz = fenster.clone();
    ganz.update(cx, |_, cx| Fenster::kuerzel(window, cx));
    window.on_next_frame(move |window, cx| {
        mess::fenster_fertig(window);
        // Sonst hätte am Anfang nichts den Fokus und die Pfeiltasten täten nichts.
        ganz.update(cx, |f, cx| f.wechseln(f.bereich, window, cx));
        if let Some(hwnd) = system::fenster(window) {
            system::aktiv_nachmelden(hwnd);
        }
        if let Some(start) = schalter.nutzer {
            let f = ganz.clone();
            nutzer::starten(start, schalter.schritte.unwrap_or(1000), f, window, cx);
        }
        if schalter.fragen {
            start.update(cx, |x, cx| x.fragen(window, cx));
        }
        if schalter.backup {
            start.update(cx, |x, cx| x.backup(cx));
        }
        if schalter.antworten {
            mail.update(cx, |m, cx| m.tun(Tun::Antwort(Antwort::Alle), window, cx));
        }
        if schalter.neu && bereich == 2 {
            kalender.update(cx, |k, cx| k.tun(Tun::Neu, window, cx));
        }
        if schalter.einfach {
            mail.update(cx, |m, cx| m.ansicht_waehlen(Ansicht::Einfach, cx));
        }
        if schalter.messen.as_deref() == Some("scrollen") {
            mess::scrollen(mail.read(cx).liste.base_handle().clone(), mail.entity_id(), dauer, window);
        }
    });
    fenster
}

/// So lange blendet der erste Start in die App über.
const VORHANG: Duration = Duration::from_millis(550);

struct Hauptfenster(WindowId);

impl Global for Hauptfenster {}

fn main() {
    let mut schalter = Schalter::lesen(std::env::args().skip(1));
    if let Some(n) = schalter.nach {
        system::abwarten(n);
    }
    let mut wahl = schalter.einstellungsdatei().map_or_else(Einstellungen::default, |d| Einstellungen::laden(&d));
    deskpulse_kern::sprache::englisch_setzen(schalter.sprache.unwrap_or(wahl.sprache).englisch(system::deutsch()));
    if schalter.einstellungsdatei().is_none() && !schalter.schlank {
        (wahl.tickets, wahl.systeme) = (Some(true), Some(true));
    } else if (schalter.echt || wahl.echt) && !schalter.demo && !schalter.erfunden {
        system::bereiche_behalten(&mut wahl);
    }
    let (echt, bereich) = wahl.beginn(schalter.echt, schalter.demo, schalter.bereich);
    schalter.echt = echt;
    if schalter.lager.is_some() && schalter.erfunden {
        wahl.lokal = Some(true);
    }
    let geprueft = schalter.neben || schalter.nutzer.is_some() || schalter.messen.is_some();
    // Auch die Demo schreibt in dieselben Einstellungen.
    if schalter.einstellungsdatei().is_some() && !schalter.erfunden && !geprueft && system::schon_da() {
        return;
    }
    if let Some(o) = system::ordner().filter(|_| !schalter.erfunden) {
        deskpulse_konto::domino::merken_in(o.join("domino-abgelehnt"));
    }
    mess::einrichten(schalter.ausgabe.clone());
    // Beim Messen und Prüfen mit fester Größe schreibt die App nichts mit.
    protokoll::schalten(schalter.einstellungsdatei().and_then(|_| protokoll::platz()), wahl.protokoll);
    protokoll::abstuerze();
    protokoll::notiz(
        "App",
        match (schalter.echt, schalter.erfunden) {
            (false, _) => t!("Start mit Demo"),
            (true, true) => t!("Start mit erfundenem Server"),
            (true, false) => t!("Start mit echtem Postfach"),
        },
    );
    std::thread::spawn(datei::aufraeumen);
    if draussen::gesperrt() {
        std::thread::spawn(datei::proben_aufraeumen);
    }
    gpui_kit::application().with_assets(Symbole).run(move |cx| {
        gpui_kit::init(cx);
        feld::einrichten(cx);
        // Ohne die Schrift springt Segoe UI ein, die App läuft trotzdem.
        let _ = cx.text_system().add_fonts(vec![Cow::Borrowed(include_bytes!("../schrift/ArchivoExpanded-ExtraBold.ttf"))]);
        let tasten = ["ctrl-1", "ctrl-2", "ctrl-3", "ctrl-4", "ctrl-5", "ctrl-6"];
        cx.bind_keys(tasten.into_iter().enumerate().map(|(i, taste)| KeyBinding::new(taste, Bereich(i), None)));
        cx.bind_keys([
            KeyBinding::new("escape", Zurueck, None),
            KeyBinding::new("ctrl-e", Suchen, None),
            KeyBinding::new("f3", Suchen, None),
            KeyBinding::new("f1", FehlerMelden, None),
            KeyBinding::new("f7", Rechtschreibung, None),
            KeyBinding::new("ctrl-+", Groesser, None),
            KeyBinding::new("ctrl-=", Groesser, None),
            KeyBinding::new("ctrl--", Kleiner, None),
            KeyBinding::new("ctrl-0", Normalgross, None),
        ]);
        // Dieselben Kürzel wie in Outlook.
        cx.bind_keys(
            [
                ("ctrl-n", Tun::Neu),
                ("ctrl-r", Tun::Antwort(Antwort::Absender)),
                ("ctrl-shift-r", Tun::Antwort(Antwort::Alle)),
                ("ctrl-f", Tun::Antwort(Antwort::Weiter)),
                ("ctrl-p", Tun::Drucken),
                ("ctrl-u", Tun::Gelesen(false)),
                ("ctrl-q", Tun::Gelesen(true)),
                ("ctrl-shift-v", Tun::VerschiebenWohin),
                ("ctrl-shift-i", Tun::Posteingang),
                ("ctrl-shift-b", Tun::Adressbuch),
            ]
            .map(|(taste, tun)| KeyBinding::new(taste, Befehl(tun), None)),
        );
        // Eine Mail in ihrem eigenen Fenster darf zugehen, ohne dass die App endet.
        cx.on_window_closed(|cx, id| {
            if cx.try_global::<Hauptfenster>().is_none_or(|h| h.0 == id) {
                cx.quit();
            }
        })
        .detach();
        Stil::neu(Aussehen::Hell).anwenden(false, cx);

        let (platz, schirm) = fensterplatz(&schalter, cx);
        let messen = schalter.messen.is_some();
        // Prüfungen stören niemanden bei der Arbeit: Sie laufen auf einem Nebenbildschirm und nehmen keine Tastatur weg.
        let still = schalter.nutzer.is_some() || schalter.neben;
        let (platz, schirm) = if still { nebenplatz(&schalter, cx) } else { (platz, schirm) };
        let optionen = WindowOptions {
            focus: !still,
            window_bounds: Some(platz),
            display_id: schirm,
            titlebar: Some(TitlebarOptions {
                title: Some("DeskPulse".into()),
                appears_transparent: true,
                traffic_light_position: None,
            }),
            window_min_size: Some(size(gpui_kit::px(480.), gpui_kit::px(420.))),
            // Beim Messen soll ein Fenster im Hintergrund nicht gebremst werden.
            inactive_frame_interval: if messen || schalter.nutzer.is_some() {
                None
            } else {
                WindowOptions::default().inactive_frame_interval
            },
            ..Default::default()
        };
        let dauer = schalter.dauer();
        if schalter.messen.as_deref() == Some("bild") {
            gpui_kit::open_window(optionen, cx, move |_, cx| cx.new(|_| mess::Bildprobe::neu(dauer))).detach();
            return;
        }
        let allein = still && cx.displays().len() < 2;
        if schalter.begruessen(&wahl) {
            gpui_kit::open_window(optionen, cx, move |window, cx| {
                cx.set_global(Hauptfenster(window.window_handle().window_id()));
                if let Some(hwnd) = system::fenster(window).filter(|_| allein) {
                    system::beiseite(hwnd);
                }
                let fest = willkommen::Fest {
                    netz: schalter.wirklich(),
                    firma: schalter.willkommen.as_deref() == Some("firma"),
                    aussehen: schalter.aussehen,
                    ruhig: schalter.ruhig,
                    groesse: schalter.zoom,
                };
                let danach = Box::new(move |was, wahl, window: &mut Window, cx: &mut App| {
                    nach_der_begruessung(schalter, was, wahl, window, cx)
                });
                cx.new(|cx| willkommen::Willkommen::neu(fest, wahl, danach, window, cx))
            })
            .detach();
            return;
        }
        gpui_kit::open_window(optionen, cx, move |window, cx| {
            cx.set_global(Hauptfenster(window.window_handle().window_id()));
            // Den einzigen Bildschirm braucht der Mensch am PC selbst.
            if let Some(hwnd) = system::fenster(window).filter(|_| allein) {
                system::beiseite(hwnd);
            }
            aufbauen(schalter, wahl, bereich, window, cx)
        })
        .detach();
    });
    system::neu_starten();
    druck::ende();
}
