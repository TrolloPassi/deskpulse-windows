//! Zugänge und wie die App aussieht.
//!
//! Geheimnisse gehen vom Eingabefeld geradewegs zum Prüfen und in den Tresor von Windows. Diese Seite
//! merkt sich nur Adresse und Name.

use crate::stil::px;
use crate::{
    abwesend::AbwesendKarte,
    draussen,
    echt::Fehlend,
    feld, protokoll,
    stil::*,
    system::{self, Vorgabe},
    teile::*,
};
use deskpulse_kern::{
    einstellungen::{
        Aussehen as Farben, Einstellungen, POSTFAECHER, SYSTEME, TICKETS, VORLAUF, WOERTER, adresse_ordnen, mailadresse,
        naechste_groesse,
    },
    mail::{Lesen, Sortierung},
    protokoll::bericht,
};
use deskpulse_kern::{sprache::Wahl as Sprache, t, tf};
use deskpulse_konto::{
    Erg, Fehler, Geteilt,
    finden::{self, Eingerichtet},
    imap,
    lager::Zustand,
    mehrere, meldung,
    netz::{Adresse, Geheim},
    proxmox::{self, Vertrauen},
    tresor::{self, Dienst, Zugang},
    verzeichnis::Ich,
    wegweiser::Fund,
    zammad,
    zeit::windows_zone,
};
use futures::channel::oneshot;
use gpui_kit::{
    base::{
        Button, Scrollbar, ScrollbarAxis,
        input::{IndentInline, InputAccessibility, InputEvent, InputState, OutdentInline, Textarea, TextareaState},
    },
    prelude::*,
    *,
};
use std::{path::PathBuf, time::Duration};

/// Warum die App nachfragt, bevor ein Passwort zu einem fremden Server geht.
pub fn fremder_server() -> &'static str {
    t!(
        "Der Eintrag für deine Mailadresse führt zu diesem Server, er gehört aber nicht zur selben Adresse. Nennt dein Anbieter ihn auch, passt es. Dein Passwort hat er noch nicht bekommen."
    )
}

const FIRMA: &str = "Das legt deine Firma fest.";
/// Mehr gemerkte Wörter zeigt die Seite nicht auf einmal.
const WOERTER_GEZEIGT: usize = 8;

/// Ein Zugang kam dazu oder ging weg. Tickets und Systeme verbinden sich dann neu.
pub struct ZugaengeNeu(pub Dienst);
/// Etwas an Aussehen oder Verhalten ist anders.
pub struct Geaendert;
/// Das Postfach soll sich neu verbinden.
pub struct NeuVerbinden;

/// Jemand will Benutzer und Passwort für dieses Postfach eingeben.
pub struct Anmelden(pub String);

impl EventEmitter<Anmelden> for EinstellungsSeite {}
/// Die App soll zugehen und gleich wieder auf.
pub struct NeuStarten;
/// Diese Fehlermeldung soll als neue Mail aufgehen.
pub struct AlsMail(pub String);

impl EventEmitter<ZugaengeNeu> for EinstellungsSeite {}
impl EventEmitter<Geaendert> for EinstellungsSeite {}
impl EventEmitter<NeuVerbinden> for EinstellungsSeite {}
impl EventEmitter<NeuStarten> for EinstellungsSeite {}
impl EventEmitter<AlsMail> for EinstellungsSeite {}

/// Wie es um das Postfach steht.
#[derive(Clone, Debug, PartialEq)]
pub enum Post {
    Demo,
    Verbindet,
    Da,
    /// Mit dem Grund, als Satz.
    Getrennt(String),
}

/// Ein gespeicherter Zugang, ohne sein Geheimnis.
struct Eintrag {
    adresse: String,
    /// Name auf dem Mailserver oder des Tokens, bei Zammad leer.
    name: String,
    /// Als wer man angemeldet ist, oder warum nicht. Leer, bis jemand prüft.
    stand: Option<Result<String, String>>,
    prueft: Option<Task<()>>,
    /// Die Rückfrage vor dem Trennen steht offen.
    trennt: bool,
}

enum Schritt {
    Eingeben,
    // Die Aufgabe lebt, solange sie hier steht. Wer abbricht, bekommt kein Ergebnis mehr.
    Prueft(#[allow(dead_code)] Task<()>),
    /// Der Server hat ein eigenes Zertifikat. Sein Fingerabdruck muss bestätigt werden.
    Bestaetigen {
        abdruck: String,
        /// Früher zeigte dieser Server ein anderes.
        geaendert: bool,
        zugang: Zugang,
    },
    /// Der gefundene Mailserver gehört jemand anderem.
    Fremd(Zugang),
}

struct Formular {
    adresse: Entity<InputState>,
    /// Fehlt bei Zammad.
    name: Option<Entity<InputState>>,
    geheim: Entity<InputState>,
    /// Nur beim Mailserver: So steht man bei anderen als Absender.
    anzeige: Option<Entity<InputState>>,
    schritt: Schritt,
    fehler: Option<String>,
    hilfe: bool,
    _abos: Vec<Subscription>,
}

struct Karte {
    dienst: Dienst,
    eintraege: Vec<Eintrag>,
    formular: Option<Formular>,
    knopf: FocusHandle,
    abbrechen: FocusHandle,
}

pub struct EinstellungsSeite {
    pub fokus: FocusHandle,
    /// Ohne ist alles erfunden: Nichts geht ins Netz und nichts in den Tresor.
    echt: bool,
    pub wahl: Einstellungen,
    /// Ohne gelten Änderungen nur, bis die App zugeht.
    datei: Option<PathBuf>,
    fehler: Option<String>,
    autostart: bool,
    autostart_fehler: Option<String>,
    post: Post,
    /// Was auf diesem PC liegt, und ob es klemmt.
    pub lager: (Zustand, Option<String>),
    /// Alles kommt gerade von diesem PC: seit wann und warum.
    pub ohne: Option<(String, String)>,
    /// Name und Adresse, dahinter der Server.
    pub wer: Option<(String, String)>,
    pub geteilt: Vec<Geteilt>,
    /// Geteilte Postfächer, die nicht aufgingen.
    pub fehlen: Vec<Fehlend>,
    neues_postfach: Entity<InputState>,
    postfach_fehler: Option<String>,
    pub abwesend: Entity<AbwesendKarte>,
    pub regeln: Entity<crate::regeln::RegelKarte>,
    pub kategorien: Entity<crate::regeln::KategorieKarte>,
    karten: [Karte; 3],
    /// Das Postfach kommt von dem Mailserver, der schon beim Start eingetragen war.
    ohne_exchange: bool,
    /// Der Mailserver ist jetzt ein anderer als beim Start.
    neustart: bool,
    signatur: Entity<TextareaState>,
    signatur_wartet: Option<Task<()>>,
    lizenzen: bool,
    rollen: ScrollHandle,
    reiter: Reiter,
    /// Was jemand zu einem Fehler schreibt.
    was: Entity<TextareaState>,
    mit_protokoll: bool,
    /// Die ganze Meldung, wie sie hinausginge. Offen, wenn sie jemand sehen will.
    vorschau: Option<String>,
    kopiert: bool,
    gesendet: Gesendet,
    _abos: [Subscription; 3],
}

/// Mehrere Zeilen Text in einer Karte.
pub fn textfeld(t: &Entity<TextareaState>, hoch: f32, aktiv: bool, s: Stil) -> Div {
    div()
        .h(px(hoch))
        .p(px(ABSTAND_M))
        .rounded(px(ECKE_FIELD))
        .bg(s.ground)
        .when(s.kontrast, |d| d.border_1().border_color(s.ink))
        .when(aktiv, |d| d.shadow(ringschatten(s.surface, s.accent)))
        .schrift(SCHRIFT_BODY)
        // Das Textfeld schriebe sonst einen Tabulator, und mit der Tastatur käme niemand mehr heraus.
        .capture_action(|_: &IndentInline, window, cx| {
            window.focus_next(cx);
            cx.stop_propagation();
        })
        .capture_action(|_: &OutdentInline, window, cx| {
            window.focus_prev(cx);
            cx.stop_propagation();
        })
        .child(div().size_full().child(Textarea::new(t)))
}

/// Wie es um die Meldung an die Entwickler steht.
enum Gesendet {
    Nein,
    Laeuft(#[allow(dead_code, reason = "Fällt er weg, bricht das Senden ab.")] Task<()>),
    Ja(u64),
    Fehler(String),
}

/// Womit die Seite unterteilt ist.
#[derive(Clone, Copy, PartialEq)]
enum Reiter {
    Zugaenge,
    Mails,
    Allgemein,
    Hilfe,
}

const REITER: [(Reiter, &str); 4] =
    [(Reiter::Zugaenge, "Zugänge"), (Reiter::Mails, "Mails"), (Reiter::Allgemein, "Allgemein"), (Reiter::Hilfe, "Hilfe")];

fn name_von(d: Dienst) -> &'static str {
    match d {
        Dienst::Mailserver => t!("Mailserver"),
        Dienst::Zammad => "Zammad",
        Dienst::Proxmox => "Proxmox",
        Dienst::Fern => t!("Fernzugriff"),
        Dienst::Postfach => t!("Postfach"),
    }
}

/// So heißen Adresse, Name und Geheimnis im Formular.
fn felder_von(d: Dienst) -> [&'static str; 3] {
    match d {
        Dienst::Mailserver => [t!("Server (leer lassen, dann suche ich ihn)"), t!("Mailadresse"), t!("Passwort")],
        Dienst::Zammad => [t!("Adresse"), "", "Token"],
        Dienst::Proxmox => [t!("Adresse"), t!("Name des Tokens"), t!("Geheimnis")],
        Dienst::Fern | Dienst::Postfach => [t!("Adresse"), t!("Benutzer"), t!("Passwort")],
    }
}

// Was in einem eigenen Faden läuft

pub fn im_faden<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> oneshot::Receiver<T> {
    let (hin, her) = oneshot::channel();
    std::thread::spawn(move || {
        // Schlägt nur fehl, wenn niemand mehr wartet.
        let _ = hin.send(f());
    });
    her
}

fn pruefen(z: &Zugang, echt: bool) -> Erg<String> {
    if !echt {
        std::thread::sleep(Duration::from_millis(700));
        // Damit sich in der Demo auch ansehen lässt, was bei einem Fehler passiert.
        return if z.adresse.contains("falsch") { Err(Fehler::Anmeldung) } else { Ok(t!("Pascal Beispiel").into()) };
    }
    match z.dienst {
        Dienst::Mailserver => finden::pruefen(z, windows_zone).map(|ich| ich.name),
        Dienst::Zammad => zammad::pruefen(z),
        Dienst::Proxmox => proxmox::pruefen(z),
        // Haben hier keine Karte, gefragt wird beim Verbinden.
        Dienst::Fern | Dienst::Postfach => Ok(z.name.clone()),
    }
}

/// Probiert einen neuen Zugang aus. Zurück kommt, wer man ist, und der Zugang so, wie er zu speichern ist.
pub fn einrichten(z: Zugang, echt: bool) -> Result<Eingerichtet, String> {
    if !echt && z.dienst == Dienst::Mailserver && z.adresse.contains("hoster") && !z.adresse.starts_with(finden::IMAP) {
        std::thread::sleep(Duration::from_millis(700));
        return Ok(Eingerichtet::Fragen(Zugang { adresse: probe_fremd().adresse, ..z }));
    }
    if !echt || z.dienst != Dienst::Mailserver {
        let fertig = |name| Eingerichtet::Fertig(Ich { name, adresse: String::new() }, z.clone());
        return pruefen(&z, echt).map(fertig).map_err(|f| f.text());
    }
    finden::einrichten(&z, windows_zone).map_err(|f| match f {
        Fehler::Anmeldung => {
            let absage = imap::absage().map_or(String::new(), |a| format!(" ({a})"));
            format!("{} {}{absage}", f.text(), imap::hinweis(&z.adresse)).trim_end().into()
        }
        f => f.text(),
    })
}

/// So sieht es in der Demo aus, wenn der Mailserver bei einem anderen steht.
pub fn probe_fremd() -> Fund {
    Fund { adresse: format!("{}mail.hoster.example?smtp=smtp.hoster.example:465", finden::IMAP), sicher: false }
}

/// Der Fingerabdruck, wenn Windows das Zertifikat des Servers nicht kennt und ihn noch niemand bestätigt
/// hat. Dahinter, ob es vorher ein anderer war.
fn fingerabdruck(z: &Zugang, echt: bool) -> Erg<Option<(String, bool)>> {
    if z.dienst != Dienst::Proxmox {
        return Ok(None);
    }
    if echt {
        return Ok(match proxmox::vertrauen(&z.adresse)? {
            Vertrauen::Gueltig | Vertrauen::Bestaetigt => None,
            Vertrauen::Unbekannt(a) => Some((a, false)),
            Vertrauen::Geaendert { neu, .. } => Some((neu, true)),
        });
    }
    std::thread::sleep(Duration::from_millis(400));
    let a = "DE:A0:4F:1C:77:A2:90:3B:5E:C8:11:6D:F4:09:BA:52:DE:A0:4F:1C:77:A2:90:3B:5E:C8:11:6D:F4:09:BA:52";
    Ok(Some((a.into(), z.adresse.contains("neu"))))
}

impl EinstellungsSeite {
    pub fn neu(echt: bool, wahl: Einstellungen, datei: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let karte = |dienst, cx: &mut Context<Self>| {
            let gespeichert = if echt { tresor::alle(dienst) } else { vec![] };
            let eintrag = |z: Zugang| Eintrag { adresse: z.adresse, name: z.name, stand: None, prueft: None, trennt: false };
            Karte {
                dienst,
                eintraege: gespeichert.into_iter().map(eintrag).collect(),
                formular: None,
                knopf: cx.focus_handle().tab_stop(true),
                abbrechen: cx.focus_handle().tab_stop(true),
            }
        };
        let signatur = cx.new(|cx| {
            let mut t =
                TextareaState::new(window, cx).placeholder(t!("Viele Grüße\nDein Name")).default_value(wahl.signatur.clone());
            t.set_accessibility(InputAccessibility::new(Some(Role::MultilineTextInput)).with_label(Some(t!("Signatur").into())));
            feld::mit_menue(&mut t, cx);
            t
        });
        feld::pruefen(&signatur, cx);
        let was = cx.new(|cx| {
            let mut t = TextareaState::new(window, cx).placeholder(t!("Was wolltest du tun, und was ist passiert?"));
            t.set_accessibility(
                InputAccessibility::new(Some(Role::MultilineTextInput)).with_label(Some(t!("Was ging schief?").into())),
            );
            feld::mit_menue(&mut t, cx);
            t
        });
        feld::pruefen(&was, cx);
        let abo_was = cx.subscribe(&was, |this, _, e: &InputEvent, cx| {
            if matches!(e, InputEvent::Change) {
                this.kopiert = false;
                if !matches!(this.gesendet, Gesendet::Laeuft(_)) {
                    this.gesendet = Gesendet::Nein;
                }
                this.vorschau_neu(cx);
                cx.notify();
            }
        });
        let abo = cx.subscribe(&signatur, |this, _, e: &InputEvent, cx| {
            if matches!(e, InputEvent::Change) {
                // Nicht bei jedem Buchstaben auf die Platte.
                this.signatur_wartet = Some(cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(Duration::from_millis(600)).await;
                    let _ = this.update(cx, |this, cx| this.signatur_merken(cx));
                }));
            }
        });
        let neues_postfach = eingabe(t!("Geteiltes Postfach"), "", "info@firma.example", window, cx);
        let abo_postfach = cx.subscribe_in(&neues_postfach, window, |this, _, e: &InputEvent, window, cx| match e {
            InputEvent::Change => {
                this.postfach_fehler = None;
                cx.notify();
            }
            InputEvent::PressEnter { .. } => this.postfach_dazu(window, cx),
            _ => {}
        });
        let karten = [Dienst::Mailserver, Dienst::Zammad, Dienst::Proxmox].map(|d| karte(d, cx));
        Self {
            fokus: cx.focus_handle().tab_stop(true),
            ohne_exchange: !karten[0].eintraege.is_empty(),
            neustart: false,
            echt,
            fehler: None,
            // Ohne Datei bleibt auch der Autostart nur gespielt.
            autostart: datei.is_some() && system::autostart(),
            autostart_fehler: None,
            wahl,
            datei,
            post: Post::Demo,
            lager: Default::default(),
            ohne: None,
            wer: None,
            geteilt: vec![],
            fehlen: vec![],
            neues_postfach,
            postfach_fehler: None,
            abwesend: cx.new(|cx| AbwesendKarte::neu(window, cx)),
            regeln: cx.new(crate::regeln::RegelKarte::neu),
            kategorien: cx.new(|cx| crate::regeln::KategorieKarte::neu(window, cx)),
            karten,
            signatur,
            signatur_wartet: None,
            lizenzen: false,
            rollen: ScrollHandle::new(),
            reiter: Reiter::Zugaenge,
            was,
            mit_protokoll: true,
            vorschau: None,
            kopiert: false,
            gesendet: Gesendet::Nein,
            _abos: [abo, abo_was, abo_postfach],
        }
    }

    pub fn post_setzen(&mut self, post: Post, cx: &mut Context<Self>) {
        if self.post != post {
            self.post = post;
            cx.notify();
        }
    }

    // Einstellungen

    fn aendern(&mut self, f: impl FnOnce(&mut Einstellungen), cx: &mut Context<Self>) {
        f(&mut self.wahl);
        self.fehler = self
            .datei
            .as_ref()
            .and_then(|d| self.wahl.sichern(d).err())
            .map(|_| t!("Das ließ sich nicht speichern. Beim nächsten Start gilt wieder das Alte.").into());
        cx.emit(Geaendert);
        cx.notify();
    }

    /// Sagt, ob diese Fassung noch nicht gemeldet war, und merkt sie sich.
    pub fn fassung_melden(&mut self, nummer: &str, cx: &mut Context<Self>) -> bool {
        let neu = self.wahl.fassung_gemeldet != nummer;
        if neu {
            self.aendern(|w| w.fassung_gemeldet = nummer.into(), cx);
        }
        neu
    }

    pub fn sortierung_merken(&mut self, s: Sortierung, cx: &mut Context<Self>) {
        self.aendern(|w| w.sortierung = s, cx);
    }

    pub fn bausteine_merken(&mut self, b: Vec<(String, String)>, cx: &mut Context<Self>) {
        self.aendern(|w| w.bausteine = b, cx);
    }

    pub fn unterhaltungen_merken(&mut self, an: bool, cx: &mut Context<Self>) {
        self.aendern(|w| w.unterhaltungen = an, cx);
    }

    pub fn dichte_merken(&mut self, kompakt: bool, cx: &mut Context<Self>) {
        self.aendern(|w| w.kompakt = kompakt, cx);
    }

    pub fn spalten_merken(&mut self, b: [Option<u32>; 2], cx: &mut Context<Self>) {
        self.aendern(|w| w.spalten = b, cx);
    }

    pub fn kollegen_merken(&mut self, l: Vec<String>, cx: &mut Context<Self>) {
        self.aendern(|w| w.kalender = l, cx);
    }

    pub fn wort_merken(&mut self, wort: String, cx: &mut Context<Self>) {
        if self.wahl.woerter.len() < WOERTER && !self.wahl.woerter.contains(&wort) {
            self.aendern(|w| w.woerter.push(wort), cx);
        }
    }

    /// Eigene Wörter, die neuesten zuerst.
    fn gemerkte_woerter(&self, s: Stil, cx: &mut Context<Self>) -> Div {
        let alle = &self.wahl.woerter;
        let mehr = alle.len().saturating_sub(WOERTER_GEZEIGT);
        div()
            .flex()
            .flex_col()
            .gap(px(ABSTAND_S))
            .child(satz("woerter", t!("Gemerkte Wörter"), SCHRIFT_SECONDARY, s.soft))
            .children(alle.iter().rev().take(WOERTER_GEZEIGT).enumerate().map(|(i, wort)| {
                let w = wort.clone();
                div()
                    .flex()
                    .items_center()
                    .gap(px(ABSTAND_S))
                    .child(div().flex_1().min_w_0().schrift(SCHRIFT_BODY).truncate().child(wort.clone()))
                    .child(
                        knopf(("wort-weg", i), t!("Entfernen"), Art::Ruhig, cx).tasten_bleiben().h(px(32.)).px(px(12.)).on_click(
                            cx.listener(move |this, _, _, cx| {
                                this.aendern(|e| e.woerter.retain(|x| *x != w), cx);
                            }),
                        ),
                    )
            }))
            .children((mehr > 0).then(|| satz("woerter-mehr", tf!("Und {mehr} ältere."; mehr), SCHRIFT_SMALL, s.soft)))
    }

    fn postfach_dazu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.neues_postfach.read(cx).value().to_string();
        let neu = match mailadresse(&text) {
            None => Err(t!("Schreib die ganze Mailadresse des Postfachs.")),
            Some(a) if self.wahl.postfaecher.contains(&a) || self.geteilt.iter().any(|g| g.adresse.eq_ignore_ascii_case(&a)) => {
                Err(t!("Das ist schon da."))
            }
            Some(_) if self.wahl.postfaecher.len() >= POSTFAECHER => Err(t!("Mehr als 20 gehen nicht.")),
            Some(a) => Ok(a),
        };
        match neu {
            Ok(a) => {
                self.neues_postfach.update(cx, |e, cx| e.set_value("", window, cx));
                self.aendern(|w| w.postfaecher.push(a), cx);
                cx.emit(NeuVerbinden);
            }
            Err(f) => self.postfach_fehler = Some(f.into()),
        }
        cx.notify();
    }

    /// Geteilte Postfächer: was da ist, was nicht aufging, und ein Feld für ein neues.
    fn geteilte(&self, s: Stil, window: &Window, cx: &mut Context<Self>) -> Div {
        let von_hand = |a: &str| self.wahl.postfaecher.iter().any(|p| p.eq_ignore_ascii_case(a));
        // Was mittendrin abgelehnt wurde, steht auch noch bei den offenen.
        let fehlt = |a: &str| self.fehlen.iter().any(|f| f.adresse.eq_ignore_ascii_case(a));
        let da = self.geteilt.iter().filter(|g| !fehlt(&g.adresse)).map(|g| (g.adresse.clone(), None, false));
        let nicht = self.fehlen.iter().map(|f| (f.adresse.clone(), Some(f.warum.clone()), f.frage.is_some()));
        let zeilen: Vec<_> = da.chain(nicht).collect();
        div()
            .flex()
            .flex_col()
            .gap(px(ABSTAND_S))
            .child(satz("geteilt", t!("Geteilte Postfächer"), SCHRIFT_SECONDARY, s.soft))
            .children(zeilen.into_iter().enumerate().map(|(i, (adresse, fehler, anmelden))| {
                let anmelden = anmelden.then(|| {
                    let a = adresse.clone();
                    knopf(("postfach-anmelden", i), t!("Anmelden"), Art::Voll, cx)
                        .tasten_bleiben()
                        .h(px(32.))
                        .px(px(12.))
                        .on_click(cx.listener(move |_, _, _, cx| cx.emit(Anmelden(a.clone()))))
                });
                let weg = von_hand(&adresse).then(|| {
                    let a = adresse.clone();
                    knopf(("postfach-weg", i), t!("Entfernen"), Art::Ruhig, cx).tasten_bleiben().h(px(32.)).px(px(12.)).on_click(
                        cx.listener(move |this, _, _, cx| {
                            this.aendern(|w| w.postfaecher.retain(|p| !p.eq_ignore_ascii_case(&a)), cx);
                            if this.echt {
                                let _ = mehrere::vergessen(&a);
                            }
                            cx.emit(NeuVerbinden);
                        }),
                    )
                });
                div()
                    .flex()
                    .items_center()
                    .gap(px(ABSTAND_S))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(div().schrift(SCHRIFT_BODY).truncate().child(adresse))
                            .children(fehler.map(|f| satz(("postfach-fehlt", i), f, SCHRIFT_SMALL, s.alert))),
                    )
                    .children(anmelden)
                    .children(weg)
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(ABSTAND_S))
                    .child(eingabefeld(&self.neues_postfach, window, cx).bg(s.ground).flex_1().min_w_0())
                    .child(
                        knopf("postfach-dazu", t!("Hinzufügen"), Art::Ruhig, cx)
                            .on_click(cx.listener(|this, _, window, cx| this.postfach_dazu(window, cx))),
                    ),
            )
            .children(self.postfach_fehler.clone().map(|f| satz("postfach-fehler", f, SCHRIFT_SECONDARY, s.alert)))
    }

    /// Nimmt die Signatur aus dem Feld, auch wenn die App gleich zugeht.
    pub fn signatur_merken(&mut self, cx: &mut Context<Self>) {
        self.signatur_wartet = None;
        let text = self.signatur.read(cx).value().to_string();
        if text != self.wahl.signatur {
            self.aendern(|w| w.signatur = text, cx);
        }
    }

    /// Strg und Plus, Minus oder 0.
    pub fn groesse_aendern(&mut self, groesser: Option<bool>, cx: &mut Context<Self>) {
        let jetzt = self.wahl.groesse.unwrap_or_else(system::textgroesse);
        let neu = groesser.map(|g| naechste_groesse(jetzt, g));
        self.aendern(|w| w.groesse = neu, cx);
    }

    // Fehler melden

    /// F1: Der Knopf ist von überall gleich nah.
    pub fn bericht_auf(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.reiter = Reiter::Hilfe;
        self.rollen.set_offset(point(px(0.), px(0.)));
        self.was.update(cx, |t, cx| t.focus(window, cx));
        cx.notify();
    }

    /// Eine offene Vorschau zeigt immer genau das, was hinausginge.
    pub fn vorschau_neu(&mut self, cx: &mut Context<Self>) {
        if self.vorschau.is_some() {
            self.vorschau = Some(self.meldung(cx));
            cx.notify();
        }
    }

    fn meldung(&self, cx: &App) -> String {
        let prozent = |f: f32| format!("{} %", (f * 100.).round());
        let mut technik = vec![
            ("DeskPulse", env!("CARGO_PKG_VERSION").to_string()),
            ("Windows", system::windows_bau()),
            (t!("Größe in DeskPulse"), prozent(massstab())),
            (t!("Fernsitzung"), if system::fernsitzung() { t!("ja") } else { t!("nein") }.into()),
            (t!("Hoher Kontrast"), if system::hoher_kontrast() { t!("ja") } else { t!("nein") }.into()),
        ];
        technik.push((
            t!("Postfach"),
            match &self.post {
                Post::Demo => "Demo",
                Post::Verbindet => t!("verbindet gerade"),
                Post::Da if self.ohne.is_some() => t!("ohne Verbindung"),
                Post::Da => t!("verbunden"),
                Post::Getrennt(_) => t!("getrennt"),
            }
            .into(),
        ));
        let log = (self.mit_protokoll && self.wahl.protokoll).then(protokoll::lesen);
        bericht(&self.was.read(cx).value(), &technik, log.as_deref())
    }

    /// Der erste Klick zeigt, was hinausgeht, erst der zweite schickt genau das.
    fn meldung_senden(&mut self, cx: &mut Context<Self>) {
        if matches!(self.gesendet, Gesendet::Laeuft(_) | Gesendet::Ja(_)) {
            return;
        }
        let Some(text) = self.vorschau.clone() else {
            self.vorschau = Some(self.meldung(cx));
            cx.notify();
            return;
        };
        let echt = self.echt;
        let warten = im_faden(move || {
            if !echt {
                std::thread::sleep(Duration::from_millis(700));
                return Ok(1);
            }
            meldung::senden(env!("CARGO_PKG_VERSION"), &text)
        });
        self.gesendet = Gesendet::Laeuft(cx.spawn(async move |this, cx| {
            let r = warten.await;
            let _ = this.update(cx, |this, cx| {
                this.gesendet = match r {
                    Ok(Ok(n)) => Gesendet::Ja(n),
                    Ok(Err(f)) => Gesendet::Fehler(f.text()),
                    Err(_) => Gesendet::Fehler(t!("Ob die Meldung ankam, ist unklar.").into()),
                };
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn melden(&self, s: Stil, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let mail_geht = matches!(self.post, Post::Demo | Post::Da);
        let direkt = !self.echt || !meldung::DIENST.is_empty();
        let senden = match &self.gesendet {
            Gesendet::Laeuft(_) => t!("Wird gesendet …"),
            Gesendet::Ja(_) => t!("Gesendet"),
            _ if self.vorschau.is_some() => t!("Jetzt senden"),
            _ => t!("An DeskPulse senden"),
        };
        let aktiv = self.was.focus_handle(cx).is_focused(window);
        karte("melden", t!("Fehler melden"), cx)
            .child(textfeld(&self.was, 96., aktiv, s))
            .when(self.wahl.protokoll, |d| {
                d.child(
                    haken(
                        "mit-protokoll",
                        t!("Protokoll mitschicken"),
                        t!("Welche Funktionen du benutzt hast und welche Fehler kamen. Nie Namen, Betreffe oder Texte"),
                        self.mit_protokoll,
                        s,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.mit_protokoll ^= true;
                        this.kopiert = false;
                        this.vorschau_neu(cx);
                        cx.notify();
                    })),
                )
            })
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(ABSTAND_S))
                    .when(direkt, |d| {
                        d.child(
                            knopf("melden-senden", senden, Art::Voll, cx)
                                .on_click(cx.listener(|this, _, _, cx| this.meldung_senden(cx))),
                        )
                    })
                    .when(mail_geht, |d| {
                        let art = if direkt { Art::Ruhig } else { Art::Voll };
                        d.child(knopf("melden-mail", t!("Als Mail öffnen"), art, cx).on_click(cx.listener(
                            |this, _, _, cx| {
                                cx.emit(AlsMail(this.meldung(cx)));
                            },
                        )))
                    })
                    .child(
                        knopf("melden-kopieren", if self.kopiert { t!("Kopiert") } else { t!("Kopieren") }, Art::Ruhig, cx)
                            .on_click(cx.listener(|this, _, _, cx| {
                                draussen::kopieren(this.meldung(cx), cx);
                                this.kopiert = true;
                                cx.notify();
                            })),
                    )
                    .child(
                        knopf(
                            "melden-ansehen",
                            t!("Ansehen"),
                            if self.vorschau.is_some() { Art::Gewaehlt } else { Art::Ruhig },
                            cx,
                        )
                        .aria_expanded(self.vorschau.is_some())
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.vorschau = if this.vorschau.is_some() { None } else { Some(this.meldung(cx)) };
                            cx.notify();
                        })),
                    ),
            )
            .children(self.vorschau.clone().map(|t| {
                div()
                    .id("melden-vorschau")
                    .role(Role::Label)
                    .aria_value(t.clone())
                    .max_h(px(260.))
                    .overflow_y_scroll()
                    .p(px(ABSTAND_M))
                    .rounded(px(ECKE_FIELD))
                    .bg(s.ground)
                    .when(s.kontrast, |d| d.border_1().border_color(s.ink))
                    .schrift(SCHRIFT_SMALL)
                    .text_color(s.soft)
                    .children(t.lines().map(|z| div().min_h(px(SCHRIFT_SMALL.zeile)).child(z.to_string())).collect::<Vec<_>>())
            }))
            .children(match &self.gesendet {
                Gesendet::Ja(n) => Some((tf!("Danke! Deine Meldung ist da, sie hat die Nummer {n}."; n), s.ink)),
                Gesendet::Fehler(f) => Some((f.clone(), s.alert)),
                _ => None,
            }
            .map(|(text, farbe)| satz("melden-ergebnis", text, SCHRIFT_SMALL, farbe)))
            .child(satz(
                "melden-hinweis",
                if direkt {
                    t!("Es geht nichts von allein hinaus. Vor dem Senden siehst du alles. Es landet nicht öffentlich, und eine Antwort bekommst du hier nicht.")
                } else {
                    t!("Es geht nichts von allein hinaus. Den Empfänger trägst du selbst ein.")
                },
                SCHRIFT_SMALL,
                s.soft,
            ))
            .child(
                haken(
                    "protokoll",
                    t!("Protokoll führen"),
                    t!("Bleibt auf diesem PC und wird nach 7 Tagen gelöscht"),
                    self.wahl.protokoll,
                    s,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.aendern(|w| w.protokoll ^= true, cx);
                    if this.datei.is_some() {
                        protokoll::schalten(protokoll::platz(), this.wahl.protokoll);
                    }
                    this.vorschau_neu(cx);
                })),
            )
            .into_any_element()
    }

    /// Wie Mails sich in der Liste und beim Schreiben verhalten.
    fn umgang(&self, s: Stil, cx: &mut Context<Self>) -> AnyElement {
        let w = &self.wahl;
        let gelesen =
            [(Lesen::Sofort, t!("Sofort")), (Lesen::Weiter, t!("Beim Weitergehen")), (Lesen::Selbst, t!("Nur von Hand"))];
        karte("umgang", t!("Mails"), cx)
            .child(self.auswahl(
                "dichte",
                t!("Liste"),
                w.kompakt,
                &[(false, t!("Mit Vorschau")), (true, t!("Kompakt"))],
                |e, x| e.kompakt = x,
                s,
                cx,
            ))
            .child(self.auswahl("gelesen-wann", t!("Als gelesen markieren"), w.lesen, &gelesen, |e, x| e.lesen = x, s, cx))
            .child(self.auswahl(
                "danach",
                t!("Nach dem Löschen oder Verschieben"),
                w.weiter,
                &[(true, t!("Nächste Mail öffnen")), (false, t!("Keine öffnen"))],
                |e, x| e.weiter = x,
                s,
                cx,
            ))
            .child(
                haken(
                    "anhang-pruefen",
                    t!("An vergessene Anhänge erinnern"),
                    t!("Wenn du von einem Anhang schreibst und keiner dranhängt"),
                    w.anhang_pruefen,
                    s,
                )
                .on_click(cx.listener(|this, _, _, cx| this.aendern(|w| w.anhang_pruefen ^= true, cx))),
            )
            .child(
                haken(
                    "rechtschreibung",
                    t!("Rechtschreibung prüfen"),
                    t!("Auch falsche Wochentage und Anreden. Alles bleibt auf diesem PC."),
                    w.rechtschreibung,
                    s,
                )
                .on_click(cx.listener(|this, _, _, cx| this.aendern(|w| w.rechtschreibung ^= true, cx))),
            )
            .when(self.post != Post::Demo, |d| {
                d.child(
                    haken(
                        "lokal",
                        t!("Auch ohne Verbindung lesen"),
                        t!(
                            "Mails der letzten 6 Monate liegen verschlüsselt auf diesem PC, ohne Anhänge. Ausschalten löscht sie."
                        ),
                        system::lokal(w),
                        s,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        if system::vorgabe(Vorgabe::Lokal).is_none() {
                            this.aendern(|w| w.lokal = Some(!system::lokal(w)), cx);
                        }
                    })),
                )
                .children(system::vorgabe(Vorgabe::Lokal).map(|_| satz("lokal-firma", t!(FIRMA), SCHRIFT_SECONDARY, s.soft)))
                .children(system::lokal(w).then(|| {
                    let (z, fehler) = &self.lager;
                    let (text, farbe) = match fehler {
                        Some(f) => (f.clone(), s.alert),
                        None => (lagerstand(z), s.soft),
                    };
                    satz("lagerstand", text, SCHRIFT_SECONDARY, farbe)
                }))
            })
            .children((w.rechtschreibung && !w.woerter.is_empty()).then(|| self.gemerkte_woerter(s, cx)))
            .into_any_element()
    }

    fn autostart_umschalten(&mut self, cx: &mut Context<Self>) {
        let an = !self.autostart;
        self.autostart_fehler = if self.datei.is_some() { system::autostart_setzen(an).err() } else { None };
        if self.autostart_fehler.is_none() {
            self.autostart = an;
        }
        cx.notify();
    }

    // Zugänge

    fn formular_auf(&mut self, k: usize, window: &mut Window, cx: &mut Context<Self>) {
        // Immer nur eins, das andere vergisst dabei, was darin stand.
        self.karten.iter_mut().for_each(|k| k.formular = None);
        let dienst = self.karten[k].dienst;
        let (beispiel, name) = match dienst {
            Dienst::Mailserver => ("mail.firma.example", Some("name@firma.example")),
            Dienst::Zammad => ("tickets.firma.example", None),
            Dienst::Proxmox => ("proxmox.firma.example:8006", Some("name@pam!deskpulse")),
            Dienst::Fern | Dienst::Postfach => ("pc.firma.example", Some("FIRMA\\name")),
        };
        let [_, name_heisst, was] = felder_von(dienst);
        let adresse = eingabe(t!("Adresse"), "", beispiel, window, cx);
        let name = name.map(|n| eingabe(name_heisst, "", n, window, cx));
        let geheim = geheimfeld(was, window, cx);
        let anzeige =
            (dienst == Dienst::Mailserver).then(|| eingabe(t!("Dein Name, so sehen ihn andere"), "", "Jana Weber", window, cx));
        let felder = [Some(&adresse), name.as_ref(), Some(&geheim), anzeige.as_ref()];
        let abos = felder
            .into_iter()
            .flatten()
            .map(|e| {
                cx.subscribe_in(e, window, move |this, _, e, window, cx| match e {
                    InputEvent::Change => {
                        if let Some(f) = &mut this.karten[k].formular {
                            f.fehler = None;
                        }
                        cx.notify();
                    }
                    InputEvent::PressEnter { .. } => this.verbinden(k, window, cx),
                    _ => {}
                })
            })
            .collect();
        let erstes = name.as_ref().filter(|_| dienst == Dienst::Mailserver).unwrap_or(&adresse);
        erstes.update(cx, |e, cx| e.focus(window, cx));
        self.karten[k].formular = Some(Formular {
            adresse,
            name,
            geheim,
            anzeige,
            schritt: Schritt::Eingeben,
            fehler: None,
            hilfe: false,
            _abos: abos,
        });
        cx.notify();
    }

    fn formular_zu(&mut self, k: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.karten[k].formular = None;
        self.karten[k].knopf.focus(window, cx);
        cx.notify();
    }

    /// Was im Formular steht, oder was daran fehlt.
    fn eingegeben(&self, k: usize, cx: &App) -> Result<Zugang, String> {
        let dienst = self.karten[k].dienst;
        let f = self.karten[k].formular.as_ref().ok_or("")?;
        let text = |e: &Entity<InputState>| e.read(cx).value().trim().to_string();
        let name = f.name.as_ref().map(text).unwrap_or_default();
        if dienst == Dienst::Mailserver && name.is_empty() {
            return Err(t!("Trag deine Mailadresse ein.").into());
        }
        let mut adresse = text(&f.adresse);
        if dienst == Dienst::Mailserver && adresse.is_empty() {
            // Der Teil hinter dem @ führt meist zum Server.
            adresse = name.rsplit_once('@').map_or(String::new(), |(_, d)| d.into());
        }
        if adresse.is_empty() {
            return Err(t!("Trag die Adresse ein.").into());
        }
        let adresse = adresse.strip_prefix("imap://").or(adresse.strip_prefix("imaps://")).unwrap_or(&adresse);
        let adresse = adresse_ordnen(adresse, (dienst == Dienst::Proxmox).then_some(8006));
        Adresse::lesen(&adresse).map_err(|e| match e {
            Fehler::Unsicher(_) => t!("Die Adresse muss mit https beginnen, sonst ginge der Zugang offen durchs Netz.").into(),
            _ => t!("Die Adresse stimmt nicht. Schreib sie so wie oben im Browser.").to_string(),
        })?;
        if dienst == Dienst::Proxmox
            && !name.split_once('@').is_some_and(|(vorn, rest)| {
                !vorn.is_empty() && rest.split_once('!').is_some_and(|(a, b)| !a.is_empty() && !b.is_empty())
            })
        {
            return Err(t!("Der Name des Tokens sieht so aus: name@pam!deskpulse").into());
        }
        // In einem Passwort zählt auch ein Leerzeichen am Rand, ein kopiertes Token hat nie eins.
        let geheim = match dienst {
            Dienst::Mailserver => f.geheim.read(cx).value().encode_utf16().collect(),
            _ => text(&f.geheim).encode_utf16().collect(),
        };
        let geheim = Geheim::neu(geheim);
        if geheim.leer() {
            return Err(tf!("Trag das {} ein.", felder_von(dienst)[2]));
        }
        let anzeige = f.anzeige.as_ref().map(text).unwrap_or_default().replace(['<', '>'], "");
        let name = if anzeige.is_empty() { name } else { format!("{anzeige} <{name}>") };
        Ok(Zugang { dienst, adresse, name, geheim })
    }

    fn verbinden(&mut self, k: usize, window: &mut Window, cx: &mut Context<Self>) {
        if !self.karten[k].formular.as_ref().is_some_and(|f| matches!(f.schritt, Schritt::Eingeben)) {
            return;
        }
        let zugang = match self.eingegeben(k, cx) {
            Ok(z) => z,
            Err(grund) => return self.formular_fehler(k, grund, cx),
        };
        let (echt, z) = (self.echt, zugang.clone());
        let warten = im_faden(move || fingerabdruck(&z, echt));
        let lauf = cx.spawn_in(window, async move |this, cx| {
            let Ok(r) = warten.await else { return };
            let _ = this.update_in(cx, |this, window, cx| match r {
                Ok(None) => this.anmelden(k, zugang, None, window, cx),
                Ok(Some((abdruck, geaendert))) => {
                    if let Some(f) = &mut this.karten[k].formular {
                        f.schritt = Schritt::Bestaetigen { abdruck, geaendert, zugang };
                        // Der sichere Knopf bekommt den Fokus.
                        this.karten[k].abbrechen.focus(window, cx);
                        cx.notify();
                    }
                }
                Err(e) => this.formular_fehler(k, e.text(), cx),
            });
        });
        if let Some(f) = &mut self.karten[k].formular {
            f.fehler = None;
            f.schritt = Schritt::Prueft(lauf);
        }
        cx.notify();
    }

    fn formular_fehler(&mut self, k: usize, grund: String, cx: &mut Context<Self>) {
        if let Some(f) = &mut self.karten[k].formular {
            f.schritt = Schritt::Eingeben;
            f.fehler = Some(grund);
        }
        cx.notify();
    }

    fn bestaetigt(&mut self, k: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(f) = &mut self.karten[k].formular else { return };
        match std::mem::replace(&mut f.schritt, Schritt::Eingeben) {
            Schritt::Bestaetigen { abdruck, zugang, .. } => self.anmelden(k, zugang, Some(abdruck), window, cx),
            Schritt::Fremd(zugang) => self.anmelden(k, zugang, None, window, cx),
            anderes => f.schritt = anderes,
        }
    }

    /// Erst prüfen, dann speichern. `abdruck` hat gerade jemand bestätigt, ohne ihn ginge das Token nicht hinaus.
    fn anmelden(&mut self, k: usize, zugang: Zugang, abdruck: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let echt = self.echt;
        let warten = im_faden(move || {
            if let Some(a) = abdruck.filter(|_| echt) {
                proxmox::bestaetigen(&zugang.adresse, &a).map_err(|f| f.text())?;
            }
            einrichten(zugang, echt)
        });
        let lauf = cx.spawn_in(window, async move |this, cx| {
            let Ok(r) = warten.await else { return };
            let _ = this.update_in(cx, |this, window, cx| {
                match r.and_then(|e| {
                    if let (Eingerichtet::Fertig(_, z), true) = (&e, this.echt) {
                        tresor::sichern(z).map_err(|f| f.text())?;
                    }
                    Ok(e)
                }) {
                    Ok(Eingerichtet::Fertig(ich, z)) => this.verbunden(k, z, ich.name, window, cx),
                    Ok(Eingerichtet::Fragen(z)) => {
                        if let Some(f) = &mut this.karten[k].formular {
                            f.schritt = Schritt::Fremd(z);
                            // Der sichere Knopf bekommt den Fokus.
                            this.karten[k].abbrechen.focus(window, cx);
                            cx.notify();
                        }
                    }
                    Err(grund) => this.formular_fehler(k, grund, cx),
                }
            });
        });
        if let Some(f) = &mut self.karten[k].formular {
            f.schritt = Schritt::Prueft(lauf);
        }
        cx.notify();
    }

    fn verbunden(&mut self, k: usize, z: Zugang, wer: String, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(f) = &self.karten[k].formular {
            f.geheim.update(cx, |e, cx| e.set_value("", window, cx));
        }
        let karte = &mut self.karten[k];
        karte.eintraege.retain(|e| e.adresse != z.adresse);
        karte.eintraege.push(Eintrag { adresse: z.adresse, name: z.name, stand: Some(Ok(wer)), prueft: None, trennt: false });
        self.formular_zu(k, window, cx);
        self.zugaenge_melden(k, cx);
    }

    fn zugaenge_melden(&mut self, k: usize, cx: &mut Context<Self>) {
        self.neustart |= self.karten[k].dienst == Dienst::Mailserver;
        if self.echt {
            cx.emit(ZugaengeNeu(self.karten[k].dienst));
        }
    }

    fn nachpruefen(&mut self, k: usize, i: usize, cx: &mut Context<Self>) {
        let (echt, dienst) = (self.echt, self.karten[k].dienst);
        let Some(e) = self.karten[k].eintraege.get_mut(i) else { return };
        let adresse = e.adresse.clone();
        let warten = im_faden(move || {
            let z = if echt {
                tresor::alle(dienst).into_iter().find(|z| z.adresse == adresse)
            } else {
                Some(Zugang { dienst, adresse, name: String::new(), geheim: Geheim::neu(vec![]) })
            };
            pruefen(&z.ok_or_else(|| Fehler::Fehlt(t!("Der Zugang ist nicht mehr in Windows gespeichert.").into()))?, echt)
        });
        let adresse = e.adresse.clone();
        e.prueft = Some(cx.spawn(async move |this, cx| {
            let Ok(r) = warten.await else { return };
            let _ = this.update(cx, |this, cx| {
                // Inzwischen kann ein anderer an dieser Stelle stehen.
                if let Some(e) = this.karten[k].eintraege.iter_mut().find(|e| e.adresse == adresse) {
                    e.stand = Some(r.map_err(|f| f.text()));
                    e.prueft = None;
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn trennen_fragen(&mut self, k: usize, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        for (n, e) in self.karten[k].eintraege.iter_mut().enumerate() {
            e.trennt = n == i;
        }
        self.karten[k].abbrechen.focus(window, cx);
        cx.notify();
    }

    fn trennen(&mut self, k: usize, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let dienst = self.karten[k].dienst;
        // Nur nach der Rückfrage. Ein zweiter schneller Klick träfe sonst den nächsten Zugang.
        let Some(e) = self.karten[k].eintraege.get_mut(i).filter(|e| e.trennt) else { return };
        e.trennt = false;
        if let Err(f) = if self.echt { tresor::loeschen(dienst, &e.adresse) } else { Ok(()) } {
            e.stand = Some(Err(f.text()));
            return cx.notify();
        }
        if self.echt && dienst == Dienst::Proxmox {
            // Bleibt es doch stehen, fragt die App beim nächsten Mal nur nicht noch einmal.
            let _ = proxmox::vergessen(&e.adresse);
        }
        self.karten[k].eintraege.remove(i);
        self.karten[k].knopf.focus(window, cx);
        self.zugaenge_melden(k, cx);
        cx.notify();
    }

    /// Esc: Rückfrage, Fingerabdruck, Formular.
    pub fn schliessen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for k in 0..self.karten.len() {
            let karte = &mut self.karten[k];
            if let Some(e) = karte.eintraege.iter_mut().find(|e| e.trennt) {
                e.trennt = false;
                karte.knopf.focus(window, cx);
                return cx.notify();
            }
            match &mut karte.formular {
                Some(f) if matches!(f.schritt, Schritt::Eingeben) => return self.formular_zu(k, window, cx),
                Some(_) => return self.zurueck_zur_eingabe(k, window, cx),
                None => {}
            }
        }
    }

    /// Bricht das Prüfen oder Bestätigen ab. Was eingegeben ist, bleibt stehen.
    fn zurueck_zur_eingabe(&mut self, k: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(f) = &mut self.karten[k].formular {
            f.schritt = Schritt::Eingeben;
            f.geheim.update(cx, |e, cx| e.focus(window, cx));
        }
        cx.notify();
    }

    // Anzeige

    fn zugang(&self, k: usize, s: Stil, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let karte_ = &self.karten[k];
        let leer = karte_.eintraege.is_empty();
        let (id, zweck) = match karte_.dienst {
            Dienst::Mailserver => (
                "mailserver",
                t!(
                    "Dein Postfach ohne Exchange: Google, iCloud, GMX, WEB.DE oder ein eigener Server. Kann der Server JMAP, kommen Kalender, Räume, Aufgaben und Kontakte dazu, sonst nur Mails."
                ),
            ),
            Dienst::Zammad => ("zammad", t!("Deine Tickets, hier und auf der Startseite.")),
            Dienst::Proxmox => ("proxmox", t!("Deine Server, VMs und Backups.")),
            Dienst::Fern | Dienst::Postfach => ("fern", ""),
        };
        let neustart = self.neustart && karte_.dienst == Dienst::Mailserver && karte_.formular.is_none();
        karte(id, name_von(karte_.dienst), cx)
            .when(leer && karte_.formular.is_none(), |d| d.child(satz(("zweck", k), zweck, SCHRIFT_BODY, s.soft)))
            .children(karte_.eintraege.iter().enumerate().map(|(i, e)| self.eintrag(k, i, e, s, cx)))
            .children(karte_.formular.as_ref().map(|f| self.formular(k, f, s, window, cx)))
            .when(neustart, |d| {
                let text =
                    if leer { t!("Nach dem Neustart gilt wieder Exchange.") } else { t!("Gilt, sobald DeskPulse neu startet.") };
                d.child(satz("neustart-warum", text, SCHRIFT_BODY, s.soft)).child(
                    div().flex().child(
                        knopf("neustart", t!("Neu starten"), Art::Voll, cx)
                            .accessibility_label(t!("DeskPulse neu starten"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                if this.echt {
                                    cx.emit(NeuStarten)
                                }
                            })),
                    ),
                )
            })
            // Mails und Tickets kommen von einer Stelle, Proxmox kann an mehreren Orten stehen.
            .when(karte_.formular.is_none() && (leer || karte_.dienst == Dienst::Proxmox), |d| {
                let text = if leer { t!("Verbinden") } else { t!("Weiteren Server verbinden") };
                d.child(
                    div().flex().child(
                        knopf(("verbinden", k), text, Art::Ruhig, cx)
                            .accessibility_label(if leer { tf!("{} verbinden", name_von(karte_.dienst)) } else { text.into() })
                            .track_focus(&karte_.knopf)
                            .on_click(cx.listener(move |this, _, window, cx| this.formular_auf(k, window, cx))),
                    ),
                )
            })
            .into_any_element()
    }

    fn eintrag(&self, k: usize, i: usize, e: &Eintrag, s: Stil, cx: &mut Context<Self>) -> AnyElement {
        let id = |was: &'static str| (was, k * 100 + i);
        let host = e.adresse.trim_start_matches("https://").trim_start_matches(finden::IMAP);
        // Dahinter steht nur, was sonst noch zum Anmelden gehört.
        let host = host.split('?').next().unwrap_or(host).to_string();
        let (text, farbe) = match (&e.prueft, &e.stand) {
            (Some(_), _) => (t!("Ich prüfe den Zugang.").to_string(), s.soft),
            (_, None) => (t!("Zugang gespeichert.").into(), s.soft),
            (_, Some(Ok(wer))) => (tf!("Angemeldet als {wer}."; wer), s.good),
            (_, Some(Err(f))) => (f.clone(), s.alert),
        };
        let zeile = div()
            .id(id("zugang"))
            .role(Role::Group)
            .aria_label(host.clone())
            .flex()
            .flex_col()
            .gap(px(ABSTAND_XS))
            .child(div().schrift(SCHRIFT_HEADLINE).truncate().child(host.clone()))
            .when(!e.name.is_empty(), |d| d.child(satz(id("zugangname"), e.name.clone(), SCHRIFT_SECONDARY, s.soft)))
            .child(satz(id("zugangstand"), text, SCHRIFT_SECONDARY, farbe));
        if e.trennt {
            let folge = match self.karten[k].dienst {
                Dienst::Mailserver => t!("Der Zugang wird aus Windows gelöscht. Deine Mails bleiben auf dem Server."),
                _ => t!("Der Zugang wird aus Windows gelöscht. Auf dem Server bleibt das Token, bis du es dort löschst."),
            };
            return zeile
                .child(ueberschrift(id("trennfrage"), t!("Trennen?"), SCHRIFT_HEADLINE, 3).pt(px(ABSTAND_S)))
                .child(satz(id("trennfolge"), folge, SCHRIFT_BODY, s.soft))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(10.))
                        .pt(px(ABSTAND_S))
                        .child(
                            knopf(id("trenn-ab"), t!("Abbrechen"), Art::Ruhig, cx)
                                .track_focus(&self.karten[k].abbrechen)
                                .on_click(cx.listener(|this, _, window, cx| this.schliessen(window, cx))),
                        )
                        .child(
                            knopf(id("trenn-ja"), t!("Trennen"), Art::Riskant, cx)
                                .on_click(cx.listener(move |this, _, window, cx| this.trennen(k, i, window, cx))),
                        ),
                )
                .into_any_element();
        }
        zeile
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(10.))
                    .pt(px(ABSTAND_S))
                    .child(
                        knopf(id("pruefen"), t!("Prüfen"), Art::Ruhig, cx)
                            .accessibility_label(tf!("{host} prüfen"; host))
                            .on_click(cx.listener(move |this, _, _, cx| this.nachpruefen(k, i, cx))),
                    )
                    .child(
                        knopf(id("trennen"), t!("Trennen"), Art::Ruhig, cx)
                            .accessibility_label(tf!("{host} trennen"; host))
                            .on_click(cx.listener(move |this, _, window, cx| this.trennen_fragen(k, i, window, cx))),
                    ),
            )
            .into_any_element()
    }

    /// Wie `teile::feld`, aber auf einer Karte. Dort wäre ein Feld in deren Farbe nicht zu sehen.
    fn feld(name: &'static str, e: &Entity<InputState>, s: Stil, window: &Window, cx: &App) -> Div {
        div()
            .flex()
            .flex_col()
            .gap(px(ABSTAND_XS))
            .child(div().schrift(SCHRIFT_SMALL).text_color(s.soft).child(name))
            .child(eingabefeld(e, window, cx).bg(s.ground))
    }

    fn formular(&self, k: usize, f: &Formular, s: Stil, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let dienst = self.karten[k].dienst;
        if let Schritt::Bestaetigen { abdruck, geaendert, .. } = &f.schritt {
            let (titel, warum) = if *geaendert {
                (
                    t!("Vorsicht, anderes Zertifikat"),
                    t!("Dieser Server zeigt ein anderes Zertifikat als beim letzten Mal. Hat es niemand erneuert, gibt sich \
                     vielleicht jemand für ihn aus. Vergleich den Fingerabdruck, bevor du weitermachst."),
                )
            } else {
                (
                    t!("Ist das dein Server?"),
                    t!("Windows kennt das Zertifikat dieses Servers nicht. Das ist bei Proxmox im eigenen Haus normal. \
                         Vergleich den Fingerabdruck mit dem in Proxmox: Server anklicken, dann „System“ und „Zertifikate“."),
                )
            };
            return div()
                .flex()
                .flex_col()
                .gap(px(ABSTAND_M))
                .child(ueberschrift("abdruck-titel", titel, SCHRIFT_HEADLINE, 3))
                .child(satz("abdruck-warum", warum, SCHRIFT_BODY, s.soft))
                .child(
                    satz("abdruck", abdruck.clone(), SCHRIFT_SECONDARY, s.ink)
                        .aria_label(t!("Fingerabdruck"))
                        .font_family("Consolas")
                        .p(px(ABSTAND_M))
                        .rounded(px(ECKE_FIELD))
                        .bg(s.ground)
                        .when(s.kontrast, |d| d.border_1().border_color(s.ink)),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(10.))
                        .child(
                            knopf("abdruck-nein", t!("Abbrechen"), Art::Ruhig, cx)
                                .track_focus(&self.karten[k].abbrechen)
                                .on_click(cx.listener(move |this, _, window, cx| this.zurueck_zur_eingabe(k, window, cx))),
                        )
                        .child(
                            knopf("abdruck-ja", t!("Stimmt überein"), Art::Voll, cx)
                                .on_click(cx.listener(move |this, _, window, cx| this.bestaetigt(k, window, cx))),
                        ),
                )
                .into_any_element();
        }
        if let Schritt::Fremd(z) = &f.schritt {
            return div()
                .flex()
                .flex_col()
                .gap(px(ABSTAND_M))
                .child(ueberschrift("fremd-titel", t!("Ist das dein Mailserver?"), SCHRIFT_HEADLINE, 3))
                .child(satz("fremd-warum", fremder_server(), SCHRIFT_BODY, s.soft))
                .child(crate::willkommen::server_zeilen(z, s.ground, s))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(10.))
                        .child(
                            knopf("fremd-nein", t!("Nein, zurück"), Art::Ruhig, cx)
                                .track_focus(&self.karten[k].abbrechen)
                                .on_click(cx.listener(move |this, _, window, cx| this.zurueck_zur_eingabe(k, window, cx))),
                        )
                        .child(
                            knopf("fremd-ja", t!("Ja, den kenne ich"), Art::Voll, cx)
                                .on_click(cx.listener(move |this, _, window, cx| this.bestaetigt(k, window, cx))),
                        ),
                )
                .into_any_element();
        }
        let prueft = matches!(f.schritt, Schritt::Prueft(_));
        let schritte: &[&str] = match dienst {
            Dienst::Mailserver => &[
                t!(
                    "Bei Google und iCloud brauchst du ein App-Passwort, von myaccount.google.com/apppasswords oder account.apple.com."
                ),
                t!("Bei GMX und WEB.DE musst du IMAP erst erlauben, in den Einstellungen deines Postfachs im Browser."),
                t!("Den Server sucht DeskPulse selbst. Findet es ihn nicht, trag den ein, den dein Anbieter für IMAP nennt."),
                t!("Fragt dein Anbieter im Browser nach einem Code, leg dort ein App-Passwort an und füg es hier ein."),
            ],
            Dienst::Zammad => &[
                t!("In Zammad unten links auf dein Bild klicken, dann „Profil“ und „Token-Zugriff“."),
                t!("Ein Token anlegen, mit dem Recht „ticket.agent“."),
                t!("Zammad zeigt das Token nur einmal. Kopier es und füg es hier ein."),
                t!("Fehlt „Token-Zugriff“, muss es in Zammad erst jemand unter „System“ und „API“ erlauben."),
            ],
            Dienst::Proxmox => &[
                t!("In Proxmox „Rechenzentrum“, dann „Berechtigungen“ und „API-Token“."),
                t!("„Hinzufügen“ klicken, Benutzer wählen und als Token-ID zum Beispiel deskpulse eintragen."),
                t!("Der Name hier ist die ganze Token-ID, etwa name@pam!deskpulse. Das Geheimnis zeigt Proxmox nur einmal."),
                t!("Unter „Berechtigungen“ braucht das Token eine Rolle. Zum Ansehen reicht PVEAuditor."),
            ],
            Dienst::Fern | Dienst::Postfach => &[],
        };
        let [adresse, name, geheim] = felder_von(dienst);
        div()
            .flex()
            .flex_col()
            .gap(px(ABSTAND_M))
            .when(dienst != Dienst::Mailserver, |d| d.child(Self::feld(adresse, &f.adresse, s, window, cx)))
            .children(f.name.as_ref().map(|n| Self::feld(name, n, s, window, cx)))
            .child(Self::feld(geheim, &f.geheim, s, window, cx))
            // Wer Adresse und Passwort hat, braucht den Rest oft nicht.
            .children(f.anzeige.as_ref().map(|n| Self::feld(t!("Dein Name, so sehen ihn andere"), n, s, window, cx)))
            .when(dienst == Dienst::Mailserver, |d| d.child(Self::feld(adresse, &f.adresse, s, window, cx)))
            .child(satz(
                "zugang-wohin",
                if self.echt {
                    t!("Gespeichert wird es in der Anmeldeinformationsverwaltung von Windows, nur für dich.")
                } else {
                    t!("In der Demo wird nichts verbunden und nichts gespeichert.")
                },
                SCHRIFT_SMALL,
                s.soft,
            ))
            .children(f.fehler.clone().map(|t| satz("zugang-fehler", t, SCHRIFT_SECONDARY, s.alert)))
            .when(prueft, |d| d.child(satz("zugang-prueft", t!("Ich prüfe den Zugang."), SCHRIFT_SECONDARY, s.soft)))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(10.))
                    .child(knopf("zugang-ab", t!("Abbrechen"), Art::Ruhig, cx).on_click(cx.listener(
                        move |this, _, window, cx| {
                            if prueft {
                                this.zurueck_zur_eingabe(k, window, cx);
                            } else {
                                this.formular_zu(k, window, cx);
                            }
                        },
                    )))
                    .when(!prueft, |d| {
                        d.child(
                            knopf("zugang-los", t!("Verbinden"), Art::Voll, cx)
                                .on_click(cx.listener(move |this, _, window, cx| this.verbinden(k, window, cx))),
                        )
                    })
                    .child(
                        knopf("zugang-hilfe", t!("Wo finde ich das?"), if f.hilfe { Art::Gewaehlt } else { Art::Ruhig }, cx)
                            .aria_expanded(f.hilfe)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(f) = &mut this.karten[k].formular {
                                    f.hilfe ^= true;
                                }
                                cx.notify();
                            })),
                    ),
            )
            .when(f.hilfe, |d| {
                d.child(div().id("hilfe").role(Role::List).flex().flex_col().gap(px(ABSTAND_S)).children(
                    schritte.iter().enumerate().map(|(i, t)| {
                        div()
                            .id(("hilfe", i))
                            .role(Role::ListItem)
                            .aria_label(*t)
                            .flex()
                            .gap(px(ABSTAND_S))
                            .schrift(SCHRIFT_SECONDARY)
                            .text_color(s.soft)
                            .child(div().flex_none().w(px(16.)).child(format!("{}.", i + 1)))
                            .child(div().flex_1().min_w_0().child(*t))
                    }),
                ))
            })
            .into_any_element()
    }

    fn postfach(&self, s: Stil, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let (text, farbe) = match &self.post {
            Post::Demo => (t!("Die Demo läuft. Alle Mails und Termine sind erfunden.").to_string(), s.soft),
            Post::Verbindet => (t!("Ich suche dein Postfach.").into(), s.soft),
            Post::Da => match &self.ohne {
                Some((stand, grund)) if grund.is_empty() => (format!("{stand}."), s.soft),
                Some((stand, grund)) => (format!("{stand}. {}", grund.trim_start_matches(t!("Keine Verbindung: "))), s.alert),
                None => (t!("Verbunden").into(), s.good),
            },
            Post::Getrennt(grund) => (grund.clone(), s.alert),
        };
        let demo = self.post == Post::Demo;
        karte("postfach", t!("Postfach"), cx)
            .children(self.wer.as_ref().filter(|_| self.post == Post::Da).map(|(wer, server)| {
                div()
                    .flex()
                    .flex_col()
                    .gap(px(ABSTAND_XS))
                    .child(Self::angabe("wer", t!("Angemeldet als"), wer, s))
                    .when(!server.is_empty(), |d| d.child(Self::angabe("server", "Server", server, s)))
            }))
            .child(satz("poststand", text, SCHRIFT_BODY, farbe))
            // Ohne Datei ist das eine Prüfung, dort startet nichts neu.
            .when(self.datei.is_some(), |d| {
                let (text, art) =
                    if demo { (t!("Postfach einrichten"), Art::Voll) } else { (t!("Anderes Postfach einrichten"), Art::Ruhig) };
                d.child(div().flex().child(knopf("einrichten", text, art, cx).on_click(cx.listener(|this, _, _, cx| {
                    this.aendern(|w| w.begruesst = false, cx);
                    cx.emit(NeuStarten);
                }))))
            })
            .when(!demo, |d| {
                d.child(satz(
                    "anmeldung",
                    if self.ohne_exchange {
                        t!("Die Anmeldung steht unter „Mailserver“.")
                    } else {
                        t!("Die Anmeldung kommt von Windows, du musst nichts eingeben.")
                    },
                    SCHRIFT_SECONDARY,
                    s.soft,
                ))
            })
            .when(self.post == Post::Da && self.ohne.is_none(), |d| d.child(self.geteilte(s, window, cx)))
            .when(!demo && self.post != Post::Verbindet, |d| {
                d.child(
                    div().flex().child(
                        knopf("neu-verbinden", t!("Neu verbinden"), Art::Ruhig, cx)
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(NeuVerbinden))),
                    ),
                )
            })
            .into_any_element()
    }

    fn angabe(id: &'static str, was: &'static str, wert: &str, s: Stil) -> Stateful<Div> {
        div()
            .id(id)
            .role(Role::Label)
            .aria_value(format!("{was}: {wert}"))
            .child(div().schrift(SCHRIFT_SMALL).text_color(s.soft).child(was))
            .child(div().schrift(SCHRIFT_BODY).child(wert.to_string()))
    }

    /// Eine Auswahl, von der genau eins gilt.
    fn auswahl<W: Clone + PartialEq + 'static>(
        &self,
        id: &'static str,
        name: &'static str,
        jetzt: W,
        werte: &[(W, &'static str)],
        setzen: fn(&mut Einstellungen, W),
        s: Stil,
        cx: &mut Context<Self>,
    ) -> Div {
        div().flex().flex_col().gap(px(ABSTAND_S)).child(div().schrift(SCHRIFT_SECONDARY).text_color(s.soft).child(name)).child(
            div().id(id).role(Role::RadioGroup).aria_label(name).flex().flex_wrap().gap(px(ABSTAND_S)).children(
                werte.iter().enumerate().map(|(i, (w, text))| {
                    let (an, w) = (*w == jetzt, w.clone());
                    knopf((id, i), *text, if an { Art::Gewaehlt } else { Art::Ruhig }, cx)
                        .role(Role::RadioButton)
                        .aria_toggled(if an { Toggled::True } else { Toggled::False })
                        .on_click(cx.listener(move |this, _, _, cx| this.aendern(|e| setzen(e, w.clone()), cx)))
                }),
            ),
        )
    }

    fn aussehen(&self, s: Stil, cx: &mut Context<Self>) -> AnyElement {
        let w = &self.wahl;
        let farben = [(Farben::Windows, t!("Wie Windows")), (Farben::Hell, t!("Hell")), (Farben::Dunkel, t!("Dunkel"))];
        let groessen = [
            (None, t!("Wie Windows")),
            (Some(90), "90 %"),
            (Some(100), "100 %"),
            (Some(110), "110 %"),
            (Some(125), "125 %"),
            (Some(150), "150 %"),
            (Some(175), "175 %"),
        ];
        let soll = w.groesse.unwrap_or_else(system::textgroesse);
        karte("aussehen", t!("Aussehen"), cx)
            .child(self.auswahl("groesse", t!("Schrift und Knöpfe"), w.groesse, &groessen, |e, x| e.groesse = x, s, cx))
            .child(satz(
                "groesse-tasten",
                if self.datei.is_some() && massstab() * 100. + 0.5 < soll as f32 {
                    t!("Für diese Größe ist das Fenster zu klein. Zieh es größer.")
                } else {
                    t!("Auch mit Strg und Plus, Minus oder 0.")
                },
                SCHRIFT_SMALL,
                s.soft,
            ))
            .child(self.auswahl("farben", t!("Farben"), w.aussehen, &farben, |e, x| e.aussehen = x, s, cx))
            .child(self.auswahl(
                "bewegung",
                t!("Bewegung"),
                w.ruhig,
                &[(false, t!("Wie Windows")), (true, t!("Ruhig"))],
                |e, x| e.ruhig = x,
                s,
                cx,
            ))
            .child(self.auswahl(
                "sprache",
                t!("Sprache"),
                w.sprache,
                // Die Namen bleiben so, sonst findet niemand zurück.
                &[(Sprache::Windows, t!("Wie Windows")), (Sprache::Deutsch, "Deutsch"), (Sprache::Englisch, "English")],
                |e, x| e.sprache = x,
                s,
                cx,
            ))
            .when(w.sprache.englisch(system::deutsch()) != deskpulse_kern::sprache::englisch(), |d| {
                d.child(satz("sprache-wann", t!("Gilt, sobald DeskPulse neu startet."), SCHRIFT_SMALL, s.soft)).child(
                    div().flex().child(
                        knopf("sprache-neustart", t!("Neu starten"), Art::Voll, cx)
                            .accessibility_label(t!("DeskPulse neu starten"))
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(NeuStarten))),
                    ),
                )
            })
            .when(s.kontrast, |d| {
                d.child(satz("kontrast", t!("Hoher Kontrast ist an. Dann gelten die Farben von Windows."), SCHRIFT_SMALL, s.soft))
            })
            .into_any_element()
    }

    /// Was außer Mails und Kalender in der Leiste steht. Aus heißt auch: keine Verbindung dorthin.
    fn bereiche(&self, s: Stil, cx: &mut Context<Self>) -> AnyElement {
        let w = &self.wahl;
        karte("bereiche-wahl", t!("Mehr als Mails und Kalender"), cx)
            .child(satz(
                "bereiche-text",
                t!("Schalte dazu, was du brauchst. Es steht dann links in der Leiste."),
                SCHRIFT_BODY,
                s.soft,
            ))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(
                        haken("bereich-tickets", "Tickets", t!("Mit Zammad"), w.zeigt(TICKETS), s)
                            .on_click(cx.listener(|this, _, _, cx| this.bereich_schalten(TICKETS, cx))),
                    )
                    .child(
                        haken(
                            "bereich-systeme",
                            t!("Systeme"),
                            t!("Server mit Proxmox, Fernzugriff und Webseiten"),
                            w.zeigt(SYSTEME),
                            s,
                        )
                        .on_click(cx.listener(|this, _, _, cx| this.bereich_schalten(SYSTEME, cx))),
                    ),
            )
            .into_any_element()
    }

    fn bereich_schalten(&mut self, bereich: usize, cx: &mut Context<Self>) {
        let an = Some(!self.wahl.zeigt(bereich));
        // Die Karte dazu verschwindet, ein halb ausgefülltes Formular darin auch.
        let k = if bereich == TICKETS { 1 } else { 2 };
        self.karten[k].formular = None;
        self.aendern(|w| if bereich == TICKETS { w.tickets = an } else { w.systeme = an }, cx);
    }

    fn start(&self, s: Stil, cx: &mut Context<Self>) -> AnyElement {
        let w = &self.wahl;
        let mut bereiche =
            vec![(0, "Start"), (1, t!("Mails")), (2, t!("Kalender")), (TICKETS, "Tickets"), (SYSTEME, t!("Systeme"))];
        bereiche.retain(|(b, _)| w.zeigt(*b));
        let (_, bereich) = w.beginn(false, false, None);
        karte("starten", t!("Beim Start"), cx)
            .child(self.auswahl("bereich-wahl", t!("Zuerst öffnen"), bereich, &bereiche, |e, x| e.startbereich = Some(x), s, cx))
            .child(self.auswahl(
                "womit",
                t!("Zeigen"),
                w.echt,
                &[(false, "Demo"), (true, t!("Echtes Postfach"))],
                |e, x| e.echt = x,
                s,
                cx,
            ))
            .child(satz("ab-wann", t!("Gilt ab dem nächsten Start."), SCHRIFT_SMALL, s.soft))
            .child(
                haken("autostart", t!("Mit Windows starten"), "", self.autostart, s)
                    .on_click(cx.listener(|this, _, _, cx| this.autostart_umschalten(cx))),
            )
            .children(self.autostart_fehler.clone().map(|t| satz("autostart-fehler", t, SCHRIFT_SECONDARY, s.alert)))
            .into_any_element()
    }

    fn mails(&self, s: Stil, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let w = &self.wahl;
        let aktiv = self.signatur.focus_handle(cx).is_focused(window);
        karte("signatur", t!("Signatur"), cx)
            .child(textfeld(&self.signatur, 120., aktiv, s))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(
                        haken("signatur-neu", t!("Unter neue Mails"), "", w.signatur_neu, s)
                            .on_click(cx.listener(|this, _, _, cx| this.aendern(|w| w.signatur_neu ^= true, cx))),
                    )
                    .child(
                        haken("signatur-antwort", t!("Unter Antworten und Weitergeleitetes"), "", w.signatur_antwort, s)
                            .on_click(cx.listener(|this, _, _, cx| this.aendern(|w| w.signatur_antwort ^= true, cx))),
                    ),
            )
            .into_any_element()
    }

    fn hinweise(&self, s: Stil, cx: &mut Context<Self>) -> AnyElement {
        const { assert!(VORLAUF == 15) };
        let w = &self.wahl;
        let haken = |id, name, dazu, an, um: fn(&mut Einstellungen), cx: &mut Context<Self>| {
            haken(id, name, dazu, an, s).on_click(cx.listener(move |this, _, _, cx| this.aendern(um, cx)))
        };
        karte("hinweise", t!("Hinweise von Windows"), cx)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(haken(
                        "hinweis-mail",
                        t!("Bei neuen Mails"),
                        t!("Nur, wenn DeskPulse offen, aber nicht vorne ist"),
                        w.hinweis_mail,
                        |w| w.hinweis_mail ^= true,
                        cx,
                    ))
                    .child(haken(
                        "hinweis-termin",
                        t!("Vor Terminen"),
                        t!("So lange vorher, wie es am Termin steht"),
                        w.hinweis_termin,
                        |w| w.hinweis_termin ^= true,
                        cx,
                    ))
                    .child(haken(
                        "hinweis-inhalt",
                        t!("Inhalt zeigen"),
                        t!("Absender, Betreff und Titel. Andere könnten mitlesen"),
                        w.hinweis_inhalt,
                        |w| w.hinweis_inhalt ^= true,
                        cx,
                    ))
                    // Aus dem Store kommen neue Fassungen von selbst.
                    .children((!system::aus_store()).then(|| {
                        haken(
                            "hinweis-fassung",
                            t!("Neue Fassung von DeskPulse"),
                            t!("Sieht einmal am Tag bei GitHub nach. Geladen wird nichts"),
                            system::vorgabe(Vorgabe::Fassung).unwrap_or(w.hinweis_fassung),
                            |w| {
                                if system::vorgabe(Vorgabe::Fassung).is_none() {
                                    w.hinweis_fassung ^= true;
                                }
                            },
                            cx,
                        )
                    }))
                    .children(
                        (system::vorgabe(Vorgabe::Fassung).filter(|_| !system::aus_store()))
                            .map(|_| satz("fassung-firma", t!(FIRMA), SCHRIFT_SECONDARY, s.soft)),
                    ),
            )
            .into_any_element()
    }

    fn ueber(&self, s: Stil, cx: &mut Context<Self>) -> AnyElement {
        const LIZENZEN: [&str; 3] = [
            "Oberfläche: GPUI und GPUI Kit (Apache 2.0). Gestaltete Mails: webview2-com (MIT).",
            "Dazu windows, serde, serde_json, futures, anyhow, base64, image, raw-window-handle (MIT oder Apache 2.0) und quick-xml (MIT). \
             Was diese Pakete selbst benutzen, steht unter MIT, Apache 2.0, BSD, Zlib, Unicode oder ähnlich freien Lizenzen.",
            "Schrift: Archivo Expanded (SIL Open Font License 1.1).",
        ];
        let ordner = system::ordner();
        let wo = ordner.as_ref().map_or(t!("Nirgends, Windows nennt keinen Ordner.").into(), |o| o.display().to_string());
        karte("ueber", t!("Über DeskPulse"), cx)
            .child(Self::angabe("version", "Version", env!("CARGO_PKG_VERSION"), s))
            .child(Self::angabe("ordner", t!("Einstellungen und Fensterplatz"), &wo, s))
            .child(Self::angabe("tresor", t!("Zugänge"), t!("Windows, Anmeldeinformationsverwaltung, unter „DeskPulse“"), s))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(10.))
                    .children(ordner.filter(|o| o.is_dir()).map(|o| {
                        knopf("ordner-auf", t!("Ordner öffnen"), Art::Ruhig, cx)
                            .on_click(move |_, _, cx| draussen::oeffnen(&o, cx))
                    }))
                    .child(
                        knopf("github", "GitHub", Art::Ruhig, cx)
                            .tooltip(crate::teile::kurzhilfe(t!("Quelltext, neue Fassungen und Fehlerliste")))
                            .on_click(|_, _, cx| draussen::projekt("", cx)),
                    )
                    .child(
                        knopf("lizenzen", t!("Lizenzen"), if self.lizenzen { Art::Gewaehlt } else { Art::Ruhig }, cx)
                            .aria_expanded(self.lizenzen)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.lizenzen ^= true;
                                cx.notify();
                            })),
                    ),
            )
            .when(self.lizenzen, |d| {
                d.children(LIZENZEN.iter().enumerate().map(|(i, t)| satz(("lizenz", i), t!(*t), SCHRIFT_SECONDARY, s.soft)))
                    .child(div().flex().child(knopf("lizenztexte", t!("Alle Texte öffnen"), Art::Ruhig, cx).on_click(
                        |_, _, cx| {
                            let datei = std::env::temp_dir().join(t!("DeskPulse-Lizenzen.txt"));
                            // Die Texte müssen mit in die exe, das verlangen MIT, BSD und Apache.
                            if std::fs::write(&datei, include_str!("../lizenzen.txt")).is_ok() {
                                draussen::oeffnen(&datei, cx);
                            }
                        },
                    )))
            })
            .into_any_element()
    }
}

impl Render for EinstellungsSeite {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let s = Stil::von(cx);
        let breit = window.viewport_size().width >= px(980.);
        let spalte = || div().flex_1().min_w_0().w_full().flex().flex_col().gap(px(ABSTAND_L));
        let nur_jetzt = t!("Mit fester Größe gestartet: Was du hier änderst, gilt nur, bis du DeskPulse schließt.");
        let (links, rechts) = match self.reiter {
            Reiter::Zugaenge => (
                spalte().child(self.postfach(s, window, cx)).child(self.zugang(0, s, window, cx)),
                spalte()
                    .child(self.bereiche(s, cx))
                    .when(self.wahl.zeigt(TICKETS), |d| d.child(self.zugang(1, s, window, cx)))
                    .when(self.wahl.zeigt(SYSTEME), |d| d.child(self.zugang(2, s, window, cx))),
            ),
            Reiter::Mails => (
                spalte().child(self.mails(s, window, cx)).child(self.abwesend.clone()),
                spalte().child(self.umgang(s, cx)).child(self.regeln.clone()).child(self.kategorien.clone()),
            ),
            Reiter::Allgemein => {
                (spalte().child(self.aussehen(s, cx)), spalte().child(self.start(s, cx)).child(self.hinweise(s, cx)))
            }
            Reiter::Hilfe => (spalte().child(self.melden(s, window, cx)), spalte().child(self.ueber(s, cx))),
        };
        let reiter = kopf_reiter(
            "einstellungsreiter",
            t!("Teil der Einstellungen"),
            &deskpulse_kern::sprache::liste(&REITER),
            self.reiter,
            |this: &mut Self, r, _, cx| {
                this.reiter = r;
                this.rollen.set_offset(Point::default());
                cx.notify();
            },
            cx,
        );
        let seite = div()
            .id("einstellungsseite")
            .track_focus(&self.fokus)
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scroll()
            .track_scroll(&self.rollen)
            // Wer mit Tab weitergeht, sieht auch, wo er ist.
            .map(|d| Scrollbar::bind_scroll_parent(d, std::rc::Rc::new(self.rollen.clone()), ScrollbarAxis::Vertical))
            .child(
                div()
                    .px(px(ABSTAND_PAGE))
                    .pt(px(ABSTAND_L))
                    .pb(px(ABSTAND_PAGE))
                    .max_w(px(1240.))
                    .flex()
                    .flex_col()
                    .gap(px(ABSTAND_L))
                    .when(self.datei.is_none(), |d| d.child(satz("nur-jetzt", nur_jetzt, SCHRIFT_SECONDARY, s.soft)))
                    .children(self.fehler.clone().map(|t| satz("nicht-gespeichert", t, SCHRIFT_BODY, s.alert)))
                    .child(
                        div().flex().when(!breit, |d| d.flex_col()).items_start().gap(px(ABSTAND_L)).child(links).child(rechts),
                    ),
            );
        div().size_full().flex().flex_col().child(kopf_titel(t!("Einstellungen"), "einstellungen", reiter, s)).child(seite)
    }
}
fn lagerstand(z: &Zustand) -> String {
    let mb = z.byte.div_ceil(1 << 20);
    match (z.da == z.mails, z.zeit) {
        (_, None) if z.mails == 0 => t!("Beginnt, sobald die Verbindung steht.").into(),
        (true, Some(_)) => tf!("{} Mails, {mb} MB. Alles da.", crate::mail::punkte(z.da); mb),
        _ => tf!("{} von {} Mails, {mb} MB", crate::mail::punkte(z.da), crate::mail::punkte(z.mails); mb),
    }
}

/// Etwas zum An- und Ausschalten.
pub fn haken(id: &'static str, name: &'static str, dazu: &'static str, an: bool, s: Stil) -> Button {
    Button::new(id)
        .accessibility_label(name)
        .role(Role::CheckBox)
        .aria_toggled(if an { Toggled::True } else { Toggled::False })
        .flex()
        .items_center()
        .justify_start()
        .text_left()
        .gap(px(ABSTAND_M))
        .min_h(px(36.))
        .py(px(6.))
        .px(px(ABSTAND_S))
        .mx(px(-ABSTAND_S))
        .rounded(px(ECKE_FIELD))
        .text_color(s.ink)
        .drueber(s, move |b| b.bg(s.hauch(0.10)))
        .focus_visible(move |b| ring(b, s.surface, s.accent))
        .child(
            div()
                .size(px(20.))
                .flex_none()
                .rounded(px(6.))
                .flex()
                .items_center()
                .justify_center()
                .border_2()
                .border_color(if an { s.accent } else { s.soft })
                .when(an, |d| d.bg(s.accent).text_color(if s.kontrast { s.on_solid } else { s.hero_ink }))
                .when(an, |d| d.child(kleinzeichen(zeichen::HAKEN, 12.))),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(div().schrift(SCHRIFT_BODY).child(name))
                .when(!dazu.is_empty(), |d| d.child(div().schrift(SCHRIFT_SMALL).text_color(s.soft).child(dazu))),
        )
        .when(!dazu.is_empty(), |b| b.aria_description(dazu))
}
