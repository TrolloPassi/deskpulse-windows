//! Spricht im Hintergrund mit Zammad, damit das Fenster nie auf den Server wartet.
//! Alles läuft nacheinander über eine Leitung, so überholt keine Änderung die andere.

use crate::ticketdatei;
use deskpulse_kern::{t, tf};
use deskpulse_konto::{
    Erg, Fehler,
    netz::Adresse,
    ticketprobe::Probe,
    tresor::{self, Dienst},
    zammad::{
        Aenderung, Artikel, Beitrag, Datei, Folge, Glocke, Mehr, NeuesTicket, Person, SEITE, Schritt, Sicht, Ticket, Tisch,
        Uebersicht, Weg, Zammad, satz,
    },
    zeit,
};
use futures::channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
use std::{
    path::PathBuf,
    sync::mpsc::{Receiver, Sender, channel},
};

/// Was man an einem Ticket tun kann.
#[derive(Clone, Debug, PartialEq)]
pub enum Tat {
    Aendern(Aenderung),
    /// Der Tag und ob er dazukommt.
    Tag(String, bool),
    /// Die Nummer des Abos, das endet. Ohne beginnt eins.
    Abo(Option<u64>),
    Verknuepfen(String),
    Loesen(String, u64),
    PunktDazu(String),
    PunktSetzen(u64, bool),
    PunktWeg(u64),
    Zeit(u32),
    /// Nummer und Kennung des Tickets, in das alles wandert.
    Zusammen(String, u64),
    Makro(u64),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Auftrag {
    Verbinden,
    /// Welche Liste und welche Seiten, `bis` gehört nicht mehr dazu.
    Liste {
        sicht: Sicht,
        folge: Folge,
        ab: usize,
        bis: usize,
    },
    Ticket(u64),
    /// Wie viel in den Ansichten steht und was es Neues gibt.
    Zahlen,
    Leute(String),
    /// Ein Ticket zum Verknüpfen oder Zusammenführen.
    Suchen(String),
    VomKunden(u64),
    Verlauf(u64),
    /// Ticket, Artikel, Datei und der gewählte Platz. Ohne kommt sie in den eigenen Ordner.
    Datei(u64, u64, Datei, Option<PathBuf>),
    Tun(Vec<u64>, Tat),
    Schreiben(u64, Beitrag, Option<Aenderung>),
    /// Dazu das Ticket, aus dem es abgespalten ist.
    Anlegen(NeuesTicket, Option<String>),
    GlockenAus,
}

impl Auftrag {
    /// Was jemand gerade angeklickt hat, kommt zuerst. Gleiches bleibt in seiner Reihenfolge.
    fn rang(&self) -> u8 {
        match self {
            Self::Verbinden => 0,
            Self::Tun(..) | Self::Schreiben(..) | Self::Anlegen(..) | Self::GlockenAus => 1,
            Self::Ticket(_) | Self::Leute(_) | Self::Suchen(_) | Self::VomKunden(_) | Self::Verlauf(_) => 2,
            Self::Liste { .. } | Self::Datei(..) => 3,
            Self::Zahlen => 4,
        }
    }

    /// Fragt nur. Kommt dieselbe Frage noch einmal, genügt eine. Eine Änderung darf nie wegfallen.
    fn fragt(&self) -> bool {
        self.rang() != 1
    }
}

pub struct Start {
    pub tisch: Tisch,
    pub zahlen: Zahlen,
    /// Unter dieser Adresse liegt Zammad im Browser. In der Demo nichts.
    pub seite: Option<String>,
}

pub struct Zahlen {
    pub uebersichten: Vec<Uebersicht>,
    pub glocken: Vec<Glocke>,
    /// Meine offenen Tickets.
    pub meine: usize,
}

type Satz<T> = Result<T, String>;

pub enum Nachricht {
    /// Es ist kein Zugang gespeichert.
    Ohne,
    Verbunden(Box<Start>),
    /// Der Grund, und ob es sich lohnt, es später von selbst wieder zu versuchen.
    Getrennt(String, bool),
    Zahlen(Zahlen),
    /// Ab welcher Seite, bis zu welcher, und ob das alle waren.
    Liste {
        sicht: Sicht,
        folge: Folge,
        ab: usize,
        bis: usize,
        erg: Satz<(Vec<Ticket>, bool)>,
    },
    Ticket(u64, Satz<(Ticket, Vec<Artikel>)>),
    Mehr(u64, Satz<Mehr>),
    Leute(String, Satz<Vec<Person>>),
    Suchen(String, Satz<Vec<Ticket>>),
    VomKunden(u64, Satz<Vec<Ticket>>),
    Verlauf(u64, Satz<Vec<Schritt>>),
    /// Name der Datei, wo sie liegt, und ob jemand den Platz selbst gewählt hat.
    Datei(String, Satz<PathBuf>, bool),
    /// Bei welchen es nicht geklappt hat, und der Grund.
    Getan {
        ids: Vec<u64>,
        tat: Tat,
        offen: Vec<u64>,
        fehler: Option<String>,
    },
    Geschrieben(u64, Weg, Satz<()>),
    /// Das neue Ticket. Dahinter ein Hinweis, wenn nur das Verknüpfen nicht ging.
    Angelegt(Satz<(Ticket, Option<String>)>),
    GlockenAus(Satz<()>),
}

#[derive(Clone)]
pub struct Draht(Sender<Auftrag>);

impl Draht {
    pub fn neu(echt: bool) -> (Self, UnboundedReceiver<Nachricht>) {
        let (hin, auftraege) = channel();
        let (melden, her) = unbounded();
        std::thread::spawn(move || arbeiten(&auftraege, &melden, echt));
        (Self(hin), her)
    }

    pub fn holen(&self, a: Auftrag) {
        let was = match &a {
            Auftrag::Verbinden => t!("Verbinden"),
            Auftrag::Ticket(_) => t!("Ticket öffnen"),
            Auftrag::Suchen(_) => t!("Ticket suchen"),
            Auftrag::Datei(..) => t!("Anhang holen"),
            Auftrag::Tun(_, Tat::Verknuepfen(_)) => t!("Ticket verknüpfen"),
            Auftrag::Tun(..) => t!("Ticket ändern"),
            Auftrag::Schreiben(..) => t!("Ins Ticket schreiben"),
            Auftrag::Anlegen(..) => t!("Ticket anlegen"),
            _ => "",
        };
        if !was.is_empty() {
            crate::protokoll::notiz("Tickets", was);
        }
        // Schlägt nur fehl, wenn die App gerade zugeht.
        let _ = self.0.send(a);
    }
}

/// Ohne Zugang im Tresor gibt es nichts zu verbinden.
fn verbinden(echt: bool, probe: &mut Option<Probe>) -> Erg<Option<(Zammad, Start)>> {
    let (mut c, seite) = if echt {
        let Some(z) = tresor::alle(Dienst::Zammad).into_iter().next() else { return Ok(None) };
        let a = Adresse::lesen(&z.adresse)?;
        let schema = if a.tls { "https" } else { "http" };
        (Zammad::neu(&z)?, Some(format!("{schema}://{}:{}{}", a.host, a.port, a.pfad.trim_end_matches('/'))))
    } else {
        let p = probe.take().unwrap_or_else(Probe::gemaechlich);
        (Zammad::mit(Box::new(p), "", zeit::windows_zone), None)
    };
    let tisch = c.tisch()?;
    let zahlen = zahlen(&mut c, tisch.ich.id)?;
    Ok(Some((c, Start { tisch, zahlen, seite })))
}

fn zahlen(c: &mut Zammad, ich: u64) -> Erg<Zahlen> {
    let uebersichten = c.uebersichten()?;
    let meine = match uebersichten.iter().find(|u| u.meine) {
        Some(u) => u.anzahl,
        None => c.meine_zaehlen(ich)?,
    };
    Ok(Zahlen { uebersichten, glocken: c.glocken()?, meine })
}

fn tun(c: &mut Zammad, id: u64, tat: &Tat) -> Erg<()> {
    match tat {
        Tat::Aendern(a) => c.aendern(id, a).map(|_| ()),
        Tat::Tag(name, dazu) => c.tag(id, name, *dazu),
        Tat::Abo(abo) => c.abonnieren(id, *abo),
        Tat::Verknuepfen(nummer) => c.verknuepfen(id, nummer),
        Tat::Loesen(art, anderes) => c.loesen(id, art, *anderes),
        Tat::PunktDazu(text) => {
            let t = c.ticket(id)?;
            c.punkt_dazu(&t, text)
        }
        Tat::PunktSetzen(p, an) => c.punkt_setzen(*p, *an),
        Tat::PunktWeg(p) => c.punkt_weg(*p),
        Tat::Zeit(menge) => c.zeit_buchen(id, *menge),
        Tat::Zusammen(nummer, _) => c.zusammenfuehren(id, nummer),
        Tat::Makro(m) => c.makro(*m, &[id]),
    }
}

fn seiten(c: &mut Zammad, sicht: &Sicht, folge: Folge, ab: usize, bis: usize) -> Erg<(Vec<Ticket>, bool)> {
    let mut alle: Vec<Ticket> = Vec::with_capacity((bis - ab) * SEITE);
    for s in ab..bis {
        let (neue, ende) = c.liste(sicht, folge, s)?;
        let vorher = alle.len();
        for t in neue {
            if !alle.iter().any(|a| a.id == t.id) {
                alle.push(t);
            }
        }
        // Kennt der Server keine Seiten, kommt immer dasselbe. Dann ist Schluss.
        if ende || alle.len() == vorher {
            return Ok((alle, true));
        }
    }
    Ok((alle, false))
}

fn arbeiten(auftraege: &Receiver<Auftrag>, melden: &UnboundedSender<Nachricht>, echt: bool) {
    let sagen = |n| melden.unbounded_send(n).is_ok();
    let mut offen: Vec<Auftrag> = vec![];
    let mut verbindung: Option<(Zammad, u64)> = None;
    let mut probe = None;
    loop {
        if offen.is_empty() {
            match auftraege.recv() {
                Ok(a) => offen.push(a),
                Err(_) => return,
            }
        }
        for a in auftraege.try_iter() {
            // Wer schnell durch die Liste blättert, wartet nur auf das letzte.
            offen.retain(|b| {
                !matches!(
                    (&a, b),
                    (Auftrag::Ticket(_), Auftrag::Ticket(_))
                        | (Auftrag::Leute(_), Auftrag::Leute(_))
                        | (Auftrag::Suchen(_), Auftrag::Suchen(_))
                )
            });
            if !(a.fragt() && offen.contains(&a)) {
                offen.push(a);
            }
        }
        let Some(i) = (0..offen.len()).min_by_key(|&i| offen[i].rang()) else { continue };
        let a = offen.remove(i);
        if a == Auftrag::Verbinden {
            verbindung = None;
            let n = match verbinden(echt, &mut probe) {
                Ok(None) => Nachricht::Ohne,
                Ok(Some((c, start))) => {
                    verbindung = Some((c, start.tisch.ich.id));
                    Nachricht::Verbunden(Box::new(start))
                }
                Err(f) => Nachricht::Getrennt(satz(&f), f != Fehler::Anmeldung),
            };
            if !sagen(n) {
                return;
            }
            continue;
        }
        let Some((c, ich)) = &mut verbindung else {
            // Eine Änderung verschwindet nie still.
            if let Some(n) = abgesagt(a, t!("Keine Verbindung zu Zammad. Es ist nichts passiert.")) {
                sagen(n);
            }
            continue;
        };
        // Nimmt Zammad den Zugang nicht mehr an, hat alles Weitere keinen Sinn.
        let mut raus = false;
        let mut s = |f: Fehler| {
            raus |= f == Fehler::Anmeldung;
            crate::protokoll::fehler("Tickets", t!("Antwort vom Server"), &f);
            satz(&f)
        };
        let fuer = a.clone();
        let tun_es = std::panic::AssertUnwindSafe(|| match a {
            Auftrag::Verbinden => true,
            Auftrag::Liste { sicht, folge, ab, bis } => {
                let erg = seiten(c, &sicht, folge, ab, bis).map_err(&mut s);
                sagen(Nachricht::Liste { sicht, folge, ab, bis, erg })
            }
            Auftrag::Ticket(id) => match c.ticket(id).and_then(|t| Ok((c.artikel(id)?, t))) {
                Ok((artikel, t)) => {
                    let da = sagen(Nachricht::Ticket(id, Ok((t.clone(), artikel))));
                    let m = c.mehr(&t, *ich).map_err(&mut s);
                    da && sagen(Nachricht::Mehr(id, m))
                }
                Err(f) => sagen(Nachricht::Ticket(id, Err(s(f)))),
            },
            Auftrag::Zahlen => match zahlen(c, *ich) {
                Ok(z) => sagen(Nachricht::Zahlen(z)),
                Err(f) => {
                    // Fällt sonst beim nächsten Klick auf.
                    s(f);
                    true
                }
            },
            Auftrag::Leute(wort) => {
                let r = c.leute(&wort).map_err(&mut s);
                sagen(Nachricht::Leute(wort, r))
            }
            Auftrag::Suchen(wort) => {
                let r = c.liste(&Sicht::Suche(wort.clone()), Folge::Geaendert, 0).map(|l| l.0).map_err(&mut s);
                sagen(Nachricht::Suchen(wort, r))
            }
            Auftrag::VomKunden(id) => {
                let r = c.vom_kunden(id).map_err(&mut s);
                sagen(Nachricht::VomKunden(id, r))
            }
            Auftrag::Verlauf(id) => {
                let r = c.verlauf(id).map_err(&mut s);
                sagen(Nachricht::Verlauf(id, r))
            }
            Auftrag::Datei(ticket, artikel, d, wohin) => {
                let gewaehlt = wohin.is_some();
                let r = c.laden(ticket, artikel, d.id).map_err(&mut s).and_then(|daten| {
                    crate::viren::pruefen(&d.name, &daten)?;
                    let r = match (wohin, ticketdatei::ordner()) {
                        (Some(p), _) => ticketdatei::speichern(&p, &daten).map(|()| p),
                        (None, Some(o)) => ticketdatei::ablegen(&o, &d.name, &daten),
                        (None, None) => Err(std::io::ErrorKind::NotFound.into()),
                    };
                    r.map_err(|_| t!("Die Datei ließ sich nicht speichern.").into())
                });
                sagen(Nachricht::Datei(d.name, r, gewaehlt))
            }
            Auftrag::Tun(ids, tat) => {
                let (mut nicht, mut fehler) = (vec![], None);
                for (i, id) in ids.iter().enumerate() {
                    match tun(c, *id, &tat) {
                        Ok(()) => {}
                        Err(f) => {
                            let schluss = matches!(f, Fehler::Netz(_) | Fehler::Anmeldung);
                            let text = s(f.clone());
                            // Bei Zeit, Makro und Checkliste zählt ein zweites Mal doppelt.
                            let doppelt = matches!(tat, Tat::Zeit(_) | Tat::Makro(_) | Tat::PunktDazu(_));
                            fehler = Some(if doppelt { unklar(&f, text) } else { text });
                            if schluss {
                                nicht.extend(&ids[i..]);
                                break;
                            }
                            nicht.push(*id);
                        }
                    }
                }
                sagen(Nachricht::Getan { ids, tat, offen: nicht, fehler })
            }
            Auftrag::Schreiben(id, b, danach) => {
                let r = c.schreiben(id, &b, danach.as_ref()).map(|_| ()).map_err(|f| unklar(&f, s(f.clone())));
                sagen(Nachricht::Geschrieben(id, b.weg, r))
            }
            Auftrag::Anlegen(n, aus) => {
                let r = c.anlegen(&n).map_err(|f| unklar(&f, s(f.clone()))).map(|t| {
                    let hinweis = aus
                        .and_then(|nummer| c.verknuepfen(t.id, &nummer).err())
                        .map(|f| tf!("Angelegt, aber nicht mit dem alten Ticket verknüpft. {}", satz(&f)));
                    (t, hinweis)
                });
                sagen(Nachricht::Angelegt(r))
            }
            Auftrag::GlockenAus => {
                let r = c.glocken_aus().map_err(&mut s);
                sagen(Nachricht::GlockenAus(r))
            }
        });
        // Stolpert die App über etwas in einem Ticket, soll sie danach weiterlaufen.
        let da = std::panic::catch_unwind(tun_es).unwrap_or_else(|_| {
            let grund = t!("Dabei ging in DeskPulse etwas schief. Sieh nach, ob es trotzdem angekommen ist.");
            let n = match fuer {
                Auftrag::Ticket(id) => Some(Nachricht::Ticket(id, Err(grund.into()))),
                Auftrag::Liste { sicht, folge, ab, bis } => {
                    Some(Nachricht::Liste { sicht, folge, ab, bis, erg: Err(grund.into()) })
                }
                a => abgesagt(a, grund),
            };
            n.is_none_or(sagen)
        });
        if raus {
            verbindung = None;
            sagen(Nachricht::Getrennt(satz(&Fehler::Anmeldung), false));
        }
        if !da {
            return;
        }
    }
}

fn abgesagt(a: Auftrag, grund: &str) -> Option<Nachricht> {
    let grund = || grund.to_string();
    Some(match a {
        Auftrag::Tun(ids, tat) => Nachricht::Getan { offen: ids.clone(), ids, tat, fehler: Some(grund()) },
        Auftrag::Schreiben(id, b, _) => Nachricht::Geschrieben(id, b.weg, Err(grund())),
        Auftrag::Anlegen(..) => Nachricht::Angelegt(Err(grund())),
        Auftrag::GlockenAus => Nachricht::GlockenAus(Err(grund())),
        Auftrag::Datei(_, _, d, w) => Nachricht::Datei(d.name, Err(grund()), w.is_some()),
        _ => return None,
    })
}

/// Bricht die Verbindung beim Absenden ab, kann Zammad es trotzdem schon haben. Zweimal soll es niemand schicken.
fn unklar(f: &Fehler, text: String) -> String {
    match f {
        Fehler::Netz(_) | Fehler::Antwort(_) => {
            tf!("{text} Sieh nach, ob es angekommen ist, bevor du es nochmal schickst."; text)
        }
        _ => text,
    }
}
