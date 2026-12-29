//! Der erste Start: Die Pulslinie läuft durchs Fenster und kommt mit jedem Schritt weiter, bis das Postfach da ist.
//!
//! Exchange findet die App in der Firma allein. Sonst reicht die Mailadresse, den Server sucht sie selbst.

use crate::stil::px;
use crate::{draussen, einstellungen, protokoll, stil::*, teile::*};
use deskpulse_kern::{
    einstellungen::{Aussehen as Farben, Einstellungen, adresse_ordnen, mailadresse},
    linie, t, tf,
};
use deskpulse_konto::{
    ausweis::{Anfrage, Bei},
    finden::{self, Eingerichtet},
    imap,
    netz::{Adresse, Geheim},
    tresor::{self, Dienst, Zugang},
    verzeichnis::Ich,
    wegweiser::{self, Fund},
    zeit::windows_zone,
};
use gpui_kit::{
    base::{
        Button,
        input::{InputEvent, InputState},
    },
    prelude::*,
    *,
};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    time::Duration,
};

/// Wo die Linie in jedem Schritt steht, als Anteil der Breite. Davor liegt je ein Ausschlag.
const HALTE: [f32; 4] = [0.2, 0.42, 0.66, 1.0];
/// Jeder Ausschlag mit Ort und Höhe. Der letzte ist der größte.
const SCHLAEGE: [(f32, f32); 4] = [(0.14, 46.), (0.36, 30.), (0.6, 38.), (0.84, 58.)];

/// Welches Postfach es wird.
pub enum Wahl {
    Echt,
    Demo,
}

/// Wer zurückgeht, wartet auch nicht mehr auf den Browser.
struct Halt(Arc<AtomicBool>);

impl Drop for Halt {
    fn drop(&mut self) {
        self.0.store(true, Relaxed);
    }
}

type Fertig = Box<dyn FnOnce(Wahl, Einstellungen, &mut Window, &mut App)>;

enum Schritt {
    Hallo,
    /// Exchange antwortet noch.
    Firma,
    /// Es ist schon eins da, von Exchange oder von früher.
    Gefunden {
        name: String,
        adresse: String,
        frueher: bool,
    },
    Adresse,
    // Die Aufgabe lebt, solange sie hier steht. Wer zurückgeht, bekommt kein Ergebnis mehr.
    Sucht(#[allow(dead_code)] Task<()>),
    /// Der gefundene Server gehört jemand anderem. Dann entscheidet ein Mensch, bevor das Passwort hingeht.
    Fragen {
        zugang: Zugang,
        /// Das Passwort steht schon da, nach dem Ja geht es gleich weiter.
        gleich: bool,
    },
    Passwort,
    Meldet(#[allow(dead_code)] Task<()>),
    Fertig(String),
}

pub struct Willkommen {
    schritt: Schritt,
    /// Zählt mit, damit jeder Schritt neu hereinkommt.
    nr: usize,
    vorher: f32,
    /// Ohne ist alles erfunden: Nichts geht ins Netz und nichts in den Tresor.
    netz: bool,
    adresse: Entity<InputState>,
    geheim: Entity<InputState>,
    name: Entity<InputState>,
    server: Entity<InputState>,
    /// Das Feld für den Server steht offen.
    selbst: bool,
    /// Lieber ein App-Passwort als die Anmeldung im Browser.
    passwort: bool,
    /// Was der Wegweiser gefunden hat, so wie der Zugang es speichert.
    fund: Option<String>,
    fehler: Option<String>,
    /// Die Antwort von Exchange. Gefragt wird schon, während jemand noch die Begrüßung liest.
    exchange: Option<Result<Ich, String>>,
    /// Der Zugang von früher. Er geht weg, sobald ein anderer gilt.
    frueher: Vec<Zugang>,
    wahl: Einstellungen,
    aussehen_fest: Option<Aussehen>,
    ruhig_fest: bool,
    groesse_fest: Option<u32>,
    los: FocusHandle,
    rollen: ScrollHandle,
    fertig: Option<Fertig>,
    /// Es ist das Postfach der Firma. Nur daneben gehen weitere auf.
    firma: bool,
    _firma: Task<()>,
    _abos: Vec<Subscription>,
}

pub struct Fest {
    pub netz: bool,
    /// Zum Ansehen: Tut so, als stünde der PC in einer Firma mit Exchange.
    pub firma: bool,
    pub aussehen: Option<Aussehen>,
    pub ruhig: bool,
    pub groesse: Option<u32>,
}

impl Willkommen {
    pub fn neu(fest: Fest, wahl: Einstellungen, fertig: Fertig, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let adresse = eingabe(t!("Mailadresse"), "", "name@firma.example", window, cx);
        let geheim = geheimfeld(t!("Passwort"), window, cx);
        let name = eingabe(t!("Dein Name, so sehen ihn andere"), "", "Jana Weber", window, cx);
        let server = eingabe("Server", "", "imap.firma.example", window, cx);
        let mut abos: Vec<_> = [&adresse, &geheim, &name, &server]
            .into_iter()
            .map(|e| {
                cx.subscribe_in(e, window, |this, _, e: &InputEvent, window, cx| match e {
                    InputEvent::Change => {
                        this.fehler = None;
                        cx.notify();
                    }
                    InputEvent::PressEnter { .. } => match this.schritt {
                        Schritt::Adresse => this.suchen(window, cx),
                        Schritt::Passwort => this.melden(window, cx),
                        _ => {}
                    },
                    _ => {}
                })
            })
            .collect();
        abos.push(cx.observe_window_appearance(window, |this, window, cx| this.optik(window, cx)));
        abos.push(cx.observe_window_bounds(window, |this, window, cx| this.optik(window, cx)));
        let (netz, firma) = (fest.netz, fest.firma);
        let frueher = if netz { tresor::alle(Dienst::Mailserver) } else { vec![] };
        let warten = einstellungen::im_faden(move || {
            if netz {
                return finden::exchange(windows_zone).map(|(_, ich)| ich).map_err(|f| f.text());
            }
            std::thread::sleep(Duration::from_millis(900));
            let jana = Ich { name: "Jana Weber".into(), adresse: "jana@firma.example".into() };
            if firma { Ok(jana) } else { Err(String::new()) }
        });
        let suche = cx.spawn_in(window, async move |this, cx| {
            let Ok(r) = warten.await else { return };
            let _ = this.update_in(cx, |this, window, cx| {
                this.exchange = Some(r);
                if matches!(this.schritt, Schritt::Firma) {
                    this.nach_der_firma(window, cx);
                }
            });
        });
        let this = Self {
            schritt: Schritt::Hallo,
            nr: 0,
            vorher: 0.,
            netz,
            adresse,
            geheim,
            name,
            server,
            selbst: false,
            passwort: false,
            fund: None,
            fehler: None,
            exchange: None,
            frueher,
            wahl,
            aussehen_fest: fest.aussehen,
            ruhig_fest: fest.ruhig,
            groesse_fest: fest.groesse,
            los: cx.focus_handle().tab_stop(true),
            rollen: ScrollHandle::new(),
            fertig: Some(fertig),
            firma: false,
            _firma: suche,
            _abos: abos,
        };
        this.optik(window, cx);
        this.los.focus(window, cx);
        this
    }

    fn optik(&self, window: &Window, cx: &mut App) {
        crate::groesse_wie(&self.wahl, self.groesse_fest, window);
        crate::optik(&self.wahl, self.aussehen_fest, self.ruhig_fest, window, cx);
    }

    fn stelle(&self) -> f32 {
        HALTE[match self.schritt {
            Schritt::Hallo | Schritt::Firma => 0,
            Schritt::Gefunden { .. } | Schritt::Adresse | Schritt::Sucht(_) | Schritt::Fragen { .. } => 1,
            Schritt::Passwort | Schritt::Meldet(_) => 2,
            Schritt::Fertig(_) => 3,
        }]
    }

    fn wartet(&self) -> bool {
        matches!(self.schritt, Schritt::Firma | Schritt::Sucht(_) | Schritt::Meldet(_))
    }

    fn weiter(&mut self, neu: Schritt, window: &mut Window, cx: &mut Context<Self>) {
        // Beim Suchen und Anmelden bleibt das Blatt stehen, nur das Licht läuft.
        let bleibt =
            matches!((&self.schritt, &neu), (Schritt::Adresse, Schritt::Sucht(_)) | (Schritt::Sucht(_), Schritt::Adresse))
                || matches!(
                    (&self.schritt, &neu),
                    (Schritt::Passwort | Schritt::Meldet(_), Schritt::Meldet(_)) | (Schritt::Meldet(_), Schritt::Passwort)
                );
        self.vorher = self.stelle();
        self.schritt = neu;
        if !bleibt {
            self.nr += 1;
            self.rollen.set_offset(Point::default());
        }
        match &self.schritt {
            Schritt::Adresse => self.adresse.update(cx, |e, cx| e.focus(window, cx)),
            // Enter im Namen öffnet den Browser.
            Schritt::Passwort if self.bei().is_some() => self.name.update(cx, |e, cx| e.focus(window, cx)),
            Schritt::Passwort => self.geheim.update(cx, |e, cx| e.focus(window, cx)),
            _ => self.los.focus(window, cx),
        }
        cx.notify();
    }

    fn anfangen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(z) = self.frueher.first() {
            let (name, adresse) = imap::name_und_anmeldung(&z.name);
            let neu = Schritt::Gefunden { name: name.into(), adresse: adresse.into(), frueher: true };
            return self.weiter(neu, window, cx);
        }
        self.nach_der_firma(window, cx);
    }

    fn nach_der_firma(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let neu = match &self.exchange {
            None => Schritt::Firma,
            Some(Ok(ich)) => Schritt::Gefunden { name: ich.name.clone(), adresse: ich.adresse.clone(), frueher: false },
            Some(Err(_)) => Schritt::Adresse,
        };
        self.weiter(neu, window, cx);
    }

    /// Ein anderes Postfach als das gefundene.
    fn anderes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.firma = false;
        if matches!(self.schritt, Schritt::Gefunden { frueher: true, .. }) {
            return self.nach_der_firma(window, cx);
        }
        self.weiter(Schritt::Adresse, window, cx);
    }

    fn zurueck(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let neu = match self.schritt {
            Schritt::Hallo | Schritt::Fertig(_) => return,
            Schritt::Firma | Schritt::Gefunden { .. } | Schritt::Adresse => Schritt::Hallo,
            Schritt::Sucht(_) | Schritt::Passwort | Schritt::Fragen { gleich: false, .. } => Schritt::Adresse,
            Schritt::Meldet(_) | Schritt::Fragen { gleich: true, .. } => Schritt::Passwort,
        };
        self.fehler = None;
        self.weiter(neu, window, cx);
    }

    fn sagen(&mut self, grund: String, cx: &mut Context<Self>) {
        self.fehler = Some(grund);
        cx.notify();
    }

    fn domaene(&self, cx: &App) -> Option<String> {
        let a = mailadresse(&self.adresse.read(cx).value())?;
        a.rsplit_once('@').map(|(_, d)| d.to_string()).filter(|d| d.contains('.'))
    }

    /// Von der Adresse zum Server.
    fn suchen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(domaene) = self.domaene(cx) else {
            return self.sagen(t!("Schreib deine ganze Mailadresse, etwa name@firma.example.").into(), cx);
        };
        self.fund = None;
        self.passwort = false;
        self.fehler = None;
        let netz = self.netz;
        let warten = einstellungen::im_faden(move || {
            if netz {
                return wegweiser::suchen(&domaene).map_err(|f| f.text());
            }
            std::thread::sleep(Duration::from_millis(1200));
            Ok(probefund(&domaene))
        });
        let lauf = cx.spawn_in(window, async move |this, cx| {
            let Ok(r) = warten.await else { return };
            let _ = this.update_in(cx, |this, window, cx| match r {
                Ok(Some(f)) if !f.sicher => {
                    let zugang = this.zugang(f.adresse, cx);
                    this.weiter(Schritt::Fragen { zugang, gleich: false }, window, cx);
                }
                Ok(f) => {
                    this.fund = f.map(|f| f.adresse);
                    this.weiter(Schritt::Passwort, window, cx);
                }
                Err(grund) => {
                    this.weiter(Schritt::Adresse, window, cx);
                    this.sagen(grund, cx);
                }
            });
        });
        self.weiter(Schritt::Sucht(lauf), window, cx);
    }

    /// Hier meldet man sich im Browser an. In der Demo sieht man das auch ohne Nummer vom Anbieter.
    fn bei(&self) -> Option<Bei> {
        let bei = self.fund.as_deref().filter(|_| !self.passwort && !self.selbst).and_then(imap::im_browser)?;
        (!self.netz || bei.geht()).then_some(bei)
    }

    fn im_browser(&mut self, bei: Bei, window: &mut Window, cx: &mut Context<Self>) {
        self.fehler = None;
        let mut z = self.zugang(imap::adresse_mit(bei), cx);
        let halt = Halt(Arc::new(AtomicBool::new(false)));
        let anfrage = if self.netz {
            match Anfrage::neu(bei, imap::name_und_anmeldung(&z.name).1) {
                Ok(a) => Some(a),
                Err(f) => return self.sagen(f.text(), cx),
            }
        } else {
            None
        };
        if let Some(a) = &anfrage {
            draussen::im_browser(&a.seite, cx);
        }
        let abbruch = halt.0.clone();
        let warten = einstellungen::im_faden(move || match anfrage {
            Some(a) => a.warten(&abbruch).map_err(|f| f.text()),
            None => {
                std::thread::sleep(Duration::from_millis(2500));
                Ok(Geheim::neu(vec![1]))
            }
        });
        let lauf = cx.spawn_in(window, async move |this, cx| {
            let _halt = halt;
            let Ok(r) = warten.await else { return };
            let _ = this.update_in(cx, |this, window, cx| {
                if this.netz {
                    // Gerade war der Browser vorn, weiter geht es hier.
                    window.activate_window();
                }
                match r {
                    Ok(ausweis) => {
                        z.geheim = ausweis;
                        this.anmelden(z, window, cx);
                    }
                    Err(grund) => {
                        this.weiter(Schritt::Passwort, window, cx);
                        this.sagen(grund, cx);
                    }
                }
            });
        });
        self.weiter(Schritt::Meldet(lauf), window, cx);
    }

    fn zugang(&self, adresse: String, cx: &App) -> Zugang {
        let mail = self.adresse.read(cx).value().trim().to_string();
        let name = self.name.read(cx).value().trim().replace(['<', '>'], "");
        Zugang {
            dienst: Dienst::Mailserver,
            adresse,
            name: if name.is_empty() { mail } else { format!("{name} <{mail}>") },
            geheim: Geheim::neu(self.geheim.read(cx).value().encode_utf16().collect()),
        }
    }

    fn melden(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(bei) = self.bei() {
            return self.im_browser(bei, window, cx);
        }
        let server = self.server.read(cx).value().trim().to_string();
        let ziel = match &self.fund {
            _ if self.selbst && !server.is_empty() => {
                let s = server.strip_prefix("imap://").or(server.strip_prefix("imaps://")).unwrap_or(&server);
                adresse_ordnen(s, None)
            }
            Some(f) => f.clone(),
            None => adresse_ordnen(&self.domaene(cx).unwrap_or_default(), None),
        };
        if !ziel.starts_with(finden::IMAP) && Adresse::lesen(&finden::zum_pruefen(&ziel)).is_err() {
            return self.sagen(t!("Die Adresse vom Server stimmt nicht. Sie sieht so aus: imap.firma.example").into(), cx);
        }
        let z = self.zugang(ziel, cx);
        if z.geheim.leer() {
            return self.sagen(tf!("Trag das {} ein.", t!("Passwort")), cx);
        }
        self.anmelden(z, window, cx);
    }

    fn anmelden(&mut self, z: Zugang, window: &mut Window, cx: &mut Context<Self>) {
        self.fehler = None;
        let (netz, alte) = (self.netz, self.frueher.clone());
        let warten = einstellungen::im_faden(move || {
            let e = einstellungen::einrichten(z, netz)?;
            if let (Eingerichtet::Fertig(_, z), true) = (&e, netz) {
                tresor::sichern(z).map_err(|f| f.text())?;
                vergessen(&alte, Some(&z.adresse));
            }
            Ok::<_, String>(e)
        });
        let lauf = cx.spawn_in(window, async move |this, cx| {
            let Ok(r) = warten.await else { return };
            let _ = this.update_in(cx, |this, window, cx| match r {
                Ok(Eingerichtet::Fertig(ich, z)) => {
                    // Ab hier braucht das Passwort nur noch Windows.
                    this.geheim.update(cx, |e, cx| e.set_value("", window, cx));
                    let name = if ich.name.is_empty() { imap::name_und_anmeldung(&z.name).0.into() } else { ich.name };
                    this.weiter(Schritt::Fertig(name), window, cx);
                }
                Ok(Eingerichtet::Fragen(zugang)) => this.weiter(Schritt::Fragen { zugang, gleich: true }, window, cx),
                Err(grund) => {
                    this.weiter(Schritt::Passwort, window, cx);
                    this.sagen(grund, cx);
                }
            });
        });
        self.weiter(Schritt::Meldet(lauf), window, cx);
    }

    /// Jemand kennt den fremden Server.
    fn stimmt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Schritt::Fragen { zugang, gleich } = &self.schritt else { return };
        let (zugang, gleich) = (zugang.clone(), *gleich);
        self.fund = Some(zugang.adresse.clone());
        if gleich { self.anmelden(zugang, window, cx) } else { self.weiter(Schritt::Passwort, window, cx) }
    }

    fn nehmen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Schritt::Gefunden { name, frueher, .. } = &self.schritt else { return };
        let (name, frueher) = (name.clone(), *frueher);
        if !frueher && self.netz {
            // Mit einem gespeicherten Mailserver nähme die App sonst den.
            vergessen(&self.frueher, None);
        }
        self.firma = !frueher;
        self.weiter(Schritt::Fertig(name), window, cx);
    }

    fn schluss(&mut self, wahl: Wahl, window: &mut Window, cx: &mut Context<Self>) {
        let Some(fertig) = self.fertig.take() else { return };
        let mut w = self.wahl.clone();
        w.begruesst = true;
        w.echt = matches!(wahl, Wahl::Echt);
        // Danach gibt es diese Ansicht nicht mehr, darum erst, wenn hier alles fertig ist.
        window.defer(cx, move |window, cx| fertig(wahl, w, window, cx));
    }

    // Anzeige

    fn linie(&self, hoch: f32, s: Stil) -> impl IntoElement {
        let (von, bis) = (self.vorher, self.stelle());
        let farben = [s.hero_line.opacity(if s.kontrast { 1. } else { 0.32 }), s.pulse, s.hero_ink];
        let band = || div().absolute().inset_0();
        let lauf = if self.nr == 0 {
            Animation::new(Duration::from_millis(1700)).with_easing(ease_in_out)
        } else {
            FEDER_ARRIVE.animation()
        };
        div()
            .relative()
            .flex_none()
            .w_full()
            .h(px(hoch))
            .child(
                band().with_animation(("linie", self.nr), lauf, move |d, x| {
                    d.child(pulslinie(von + (bis - von) * x, None, farben))
                }),
            )
            .when(self.wartet(), |d| {
                let licht = Animation::new(Duration::from_millis(1500)).repeat();
                d.child(band().with_animation("licht", licht, move |d, x| d.child(pulslinie(x * 1.25, Some(0.22), farben))))
            })
    }

    fn inhalt(&self, s: Stil, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        match &self.schritt {
            Schritt::Hallo | Schritt::Firma => self.hallo(s, cx),
            Schritt::Gefunden { name, adresse, frueher } => self.gefunden(name, adresse, *frueher, s, cx),
            Schritt::Adresse | Schritt::Sucht(_) => self.mit_adresse(s, window, cx),
            Schritt::Fragen { zugang, .. } => self.fragen(zugang, s, cx),
            Schritt::Passwort | Schritt::Meldet(_) => match self.bei() {
                Some(bei) => self.mit_browser(bei, s, window, cx),
                None => self.mit_passwort(s, window, cx),
            },
            Schritt::Fertig(name) => self.geschafft(name, s, cx),
        }
    }

    fn hallo(&self, s: Stil, cx: &mut Context<Self>) -> AnyElement {
        let sucht = matches!(self.schritt, Schritt::Firma);
        let titel = Schrift { groesse: 44., zeile: 50., staerke: 800., breit: true };
        let text = if sucht {
            t!("Ich sehe nach, ob dein Postfach in deiner Firma liegt.")
        } else {
            t!("Mails und Kalender an einem Ort, schnell und ohne Werbung. Zuerst holen wir dein Postfach.")
        };
        div()
            .flex()
            .flex_col()
            .gap(px(ABSTAND_L))
            .child(self.kommt(ueberschrift("hallo", t!("Willkommen bei DeskPulse"), titel, 1).text_color(s.hero_ink), 500))
            .child(
                self.kommt(
                    satz("hallo-text", text, Schrift { groesse: 17., zeile: 25., staerke: 400., breit: false }, s.hero_soft)
                        .max_w(px(460.)),
                    640,
                ),
            )
            .child(
                self.kommt(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(ABSTAND_M))
                        .pt(px(ABSTAND_M))
                        .child(if sucht {
                            hero_knopf("selbst", t!("Selbst eintragen"), false, s)
                                .track_focus(&self.los)
                                .on_click(cx.listener(|this, _, window, cx| this.weiter(Schritt::Adresse, window, cx)))
                        } else {
                            hero_knopf("los", t!("Postfach einrichten"), true, s)
                                .track_focus(&self.los)
                                .on_click(cx.listener(|this, _, window, cx| this.anfangen(window, cx)))
                        })
                        .when(!sucht, |d| {
                            d.child(
                                hero_knopf("demo", t!("Erst umsehen, mit erfundenen Mails"), false, s)
                                    .on_click(cx.listener(|this, _, window, cx| this.schluss(Wahl::Demo, window, cx))),
                            )
                        }),
                    780,
                ),
            )
            .into_any_element()
    }

    fn gefunden(&self, name: &str, adresse: &str, frueher: bool, s: Stil, cx: &mut Context<Self>) -> AnyElement {
        let wer = if name.is_empty() { adresse } else { name };
        let text = if frueher {
            t!("Windows hat dieses Postfach noch von früher gespeichert. Richtest du ein anderes ein, vergisst Windows es.")
        } else {
            t!("Es liegt bei Exchange in deiner Firma. Ein Passwort brauchst du nicht, die Anmeldung kommt von Windows.")
        };
        self.blatt(t!("Ist das dein Postfach?"), text, s)
            .child(self.kommt(zeile("gefunden", wer, if name.is_empty() { "" } else { adresse }, zeichen::PERSON, s), 200))
            .child(
                knoepfe()
                    .child(
                        knopf("nehmen", t!("Ja, öffnen"), Art::Voll, cx)
                            .track_focus(&self.los)
                            .on_click(cx.listener(|this, _, window, cx| this.nehmen(window, cx))),
                    )
                    .child(
                        knopf("anderes", t!("Ein anderes"), Art::Ruhig, cx)
                            .on_click(cx.listener(|this, _, window, cx| this.anderes(window, cx))),
                    ),
            )
            .into_any_element()
    }

    fn mit_adresse(&self, s: Stil, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let sucht = matches!(self.schritt, Schritt::Sucht(_));
        let bekannt = self.domaene(cx).and_then(|d| imap::anbieter(&d)).and_then(|w| imap::name_von(&w.hin.host));
        // Nur im Firmennetz sagt es jemandem etwas, warum Exchange fehlt.
        let firma = match &self.exchange {
            Some(Err(grund)) if self.netz && std::env::var_os("USERDNSDOMAIN").is_some() => Some(grund.clone()),
            _ => None,
        };
        self.blatt(t!("Wie heißt deine Mailadresse?"), t!("Den Server dazu suche ich selbst."), s)
            .children(firma.map(|grund| {
                satz("firma", tf!("In deiner Firma fand ich kein Postfach: {grund}"; grund), SCHRIFT_SECONDARY, s.soft)
            }))
            .child(grosses_feld(t!("Mailadresse"), &self.adresse, s, window, cx))
            .children(bekannt.filter(|_| !sucht).map(|n| self.kommt(gut("anbieter", tf!("{n} kenne ich."; n), s), 0)))
            .children(self.fehlertext(s))
            .when(sucht, |d| d.child(status(t!("Ich suche deinen Mailserver."), s)))
            .child(
                knoepfe()
                    .when(!sucht, |d| {
                        d.child(
                            knopf("weiter", t!("Weiter"), Art::Voll, cx)
                                .on_click(cx.listener(|this, _, window, cx| this.suchen(window, cx))),
                        )
                    })
                    .child(self.zurueck_knopf(cx)),
            )
            .into_any_element()
    }

    fn fragen(&self, z: &Zugang, s: Stil, cx: &mut Context<Self>) -> AnyElement {
        self.blatt(t!("Ist das dein Mailserver?"), einstellungen::fremder_server(), s)
            .child(self.kommt(server_zeilen(z, s.surface, s), 200))
            .child(
                knoepfe()
                    .child(
                        knopf("fremd-nein", t!("Nein, zurück"), Art::Ruhig, cx)
                            // Der sichere Knopf bekommt den Fokus.
                            .track_focus(&self.los)
                            .on_click(cx.listener(|this, _, window, cx| this.zurueck(window, cx))),
                    )
                    .child(
                        knopf("fremd-ja", t!("Ja, den kenne ich"), Art::Voll, cx)
                            .on_click(cx.listener(|this, _, window, cx| this.stimmt(window, cx))),
                    ),
            )
            .into_any_element()
    }

    fn mit_browser(&self, bei: Bei, s: Stil, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let meldet = matches!(self.schritt, Schritt::Meldet(_));
        let titel = match bei {
            Bei::Google => t!("Mit Google anmelden"),
            Bei::Microsoft => t!("Mit Microsoft anmelden"),
        };
        let n = bei.name();
        let mail = self.adresse.read(cx).value().trim().to_string();
        let text = tf!("{mail} liegt bei {n}. Du meldest dich im Browser an, DeskPulse sieht dein Passwort nicht."; mail, n);
        self.blatt(titel, text, s)
            .child(grosses_feld(t!("Dein Name, so sehen ihn andere"), &self.name, s, window, cx))
            .when(!self.netz, |d| {
                let demo = t!("In der Demo wird nichts verbunden und nichts gespeichert.");
                d.child(satz("wohin", demo, SCHRIFT_SMALL, s.soft))
            })
            .children(self.fehlertext(s))
            .when(meldet, |d| d.child(status(t!("Melde dich im Browser an. Hier geht es dann von allein weiter."), s)))
            .child(
                knoepfe()
                    .when(!meldet, |d| {
                        d.child(
                            knopf("im-browser", titel, Art::Voll, cx)
                                .on_click(cx.listener(|this, _, window, cx| this.melden(window, cx))),
                        )
                    })
                    .child(self.zurueck_knopf(cx))
                    .when(!meldet && bei == Bei::Google, |d| {
                        d.child(knopf("app-passwort", t!("Lieber mit App-Passwort"), Art::Schlicht, cx).on_click(cx.listener(
                            |this, _, window, cx| {
                                this.passwort = true;
                                this.fehler = None;
                                this.weiter(Schritt::Passwort, window, cx);
                            },
                        )))
                    }),
            )
            .into_any_element()
    }

    fn mit_passwort(&self, s: Stil, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let meldet = matches!(self.schritt, Schritt::Meldet(_));
        let host =
            self.fund.as_ref().map(|f| f.split("://").last().unwrap_or(f).split([':', '?']).next().unwrap_or(f).to_string());
        let text = match &host {
            Some(h) => match imap::name_von(h) {
                Some(n) => tf!("Dein Postfach liegt bei {n}."; n),
                None => tf!("Gefunden: {h}"; h),
            },
            None => t!("Dein Anbieter nennt seinen Server nicht. Ich probiere gleich die üblichen Namen.").into(),
        };
        let hinweis = host.as_deref().map_or("", imap::hinweis);
        let seite = host.as_deref().and_then(imap::passwortseite);
        let titel = if seite.is_some() { t!("Jetzt das App-Passwort") } else { t!("Jetzt dein Passwort") };
        self.blatt(titel, text, s)
            .when(!hinweis.is_empty(), |d| {
                d.child(
                    self.kommt(
                        div()
                            .flex()
                            .flex_col()
                            .items_start()
                            .gap(px(ABSTAND_M))
                            .p(px(ABSTAND_L))
                            .rounded(px(ECKE_ROW))
                            .bg(s.surface)
                            .when(s.kontrast, |d| d.border_1().border_color(s.ink))
                            .child(satz("hinweis", hinweis, SCHRIFT_SECONDARY, s.ink))
                            .children(seite.map(|url| {
                                knopf("passwortseite", t!("App-Passwort anlegen"), Art::Ruhig, cx)
                                    .on_click(move |_, _, cx| draussen::im_browser(url, cx))
                            })),
                        200,
                    ),
                )
            })
            .child(grosses_feld(t!("Passwort"), &self.geheim, s, window, cx))
            .child(grosses_feld(t!("Dein Name, so sehen ihn andere"), &self.name, s, window, cx))
            .when(self.selbst, |d| {
                d.child(grosses_feld("Server", &self.server, s, window, cx)).child(satz(
                    "domino",
                    t!(
                        "HCL Domino: Schreib domino:// vor den Server, etwa domino://mail.firma.example. Das ist ein Versuch, noch nicht mit einem echten Server geprüft."
                    ),
                    SCHRIFT_SMALL,
                    s.soft,
                ))
            })
            .child(satz(
                "wohin",
                if self.netz {
                    t!("Das Passwort speichert Windows, nur für dich.")
                } else {
                    t!("In der Demo wird nichts verbunden und nichts gespeichert.")
                },
                SCHRIFT_SMALL,
                s.soft,
            ))
            .children(self.fehlertext(s))
            .when(meldet, |d| d.child(status(t!("Ich melde dich an."), s)))
            .child(
                knoepfe()
                    .when(!meldet, |d| {
                        d.child(
                            knopf("anmelden", t!("Anmelden"), Art::Voll, cx)
                                .on_click(cx.listener(|this, _, window, cx| this.melden(window, cx))),
                        )
                    })
                    .child(self.zurueck_knopf(cx))
                    .when(!meldet && !self.selbst, |d| {
                        d.child(knopf("server-selbst", t!("Server selbst eintragen"), Art::Schlicht, cx).on_click(cx.listener(
                            |this, _, window, cx| {
                                this.selbst = true;
                                this.server.update(cx, |e, cx| e.focus(window, cx));
                                cx.notify();
                            },
                        )))
                    }),
            )
            .into_any_element()
    }

    fn geschafft(&self, name: &str, s: Stil, cx: &mut Context<Self>) -> AnyElement {
        let vorname = name.split_whitespace().next().filter(|n| !n.contains(['@', ',']));
        let titel = vorname.map_or(t!("Alles bereit").to_string(), |n| tf!("Alles bereit, {n}"; n));
        let farben = [(Farben::Windows, t!("Wie Windows")), (Farben::Hell, t!("Hell")), (Farben::Dunkel, t!("Dunkel"))];
        self.blatt(titel, t!("Dein Postfach ist verbunden. Wie soll DeskPulse aussehen?"), s)
            .child(
                self.kommt(
                    div()
                        .id("aussehen")
                        .role(Role::RadioGroup)
                        .aria_label(t!("Aussehen"))
                        .flex()
                        .flex_wrap()
                        .gap(px(ABSTAND_S))
                        .children(farben.into_iter().enumerate().map(|(i, (f, text))| {
                            let an = self.wahl.aussehen == f;
                            knopf(("farbe", i), text, if an { Art::Gewaehlt } else { Art::Ruhig }, cx)
                                .role(Role::RadioButton)
                                .aria_toggled(if an { Toggled::True } else { Toggled::False })
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.wahl.aussehen = f;
                                    this.optik(window, cx);
                                    cx.notify();
                                }))
                        })),
                    200,
                ),
            )
            .child(satz("spaeter", t!("Ändern kannst du das jederzeit in den Einstellungen."), SCHRIFT_SMALL, s.soft))
            .when(self.firma, |d| {
                let text = t!("Ein zweites oder geteiltes Postfach fügst du in den Einstellungen unter „Zugänge“ hinzu.");
                d.child(satz("weitere", text, SCHRIFT_SMALL, s.soft))
            })
            .child(
                knoepfe().child(
                    knopf("oeffnen", t!("Zu meinen Mails"), Art::Voll, cx)
                        .track_focus(&self.los)
                        .on_click(cx.listener(|this, _, window, cx| this.schluss(Wahl::Echt, window, cx))),
                ),
            )
            .into_any_element()
    }

    fn zurueck_knopf(&self, cx: &mut Context<Self>) -> Button {
        let text = if self.wartet() { t!("Abbrechen") } else { t!("Zurück") };
        knopf("zurueck", text, Art::Ruhig, cx).on_click(cx.listener(|this, _, window, cx| this.zurueck(window, cx)))
    }

    fn fehlertext(&self, s: Stil) -> Option<Stateful<Div>> {
        self.fehler.clone().map(|f| satz("fehler", f, SCHRIFT_SECONDARY, s.alert).role(Role::Alert))
    }

    /// Kommt nach so vielen Millisekunden von unten herein. Ohne Bewegung ist es gleich da.
    fn kommt<E: Styled + IntoElement + 'static>(&self, e: E, nach: u64) -> impl IntoElement + use<E> {
        div().child(e).with_animation(("kommt", self.nr * 10_000 + nach as usize), FEDER_ARRIVE.nach(nach), |d, x| {
            d.relative().top(px(26. * (1. - x))).opacity(x.clamp(0., 1.))
        })
    }

    /// Das Blatt, auf dem ein Schritt steht.
    fn blatt(&self, titel: impl Into<SharedString>, text: impl Into<SharedString>, s: Stil) -> Div {
        div()
            .flex()
            .flex_col()
            .gap(px(ABSTAND_L))
            .p(px(28.))
            .rounded(px(ECKE_CARD_LARGE))
            .bg(s.ground)
            .text_color(s.ink)
            .when(s.kontrast, |d| d.border_1().border_color(s.ink))
            .when(!s.kontrast, |d| d.shadow(schatten()))
            .child(div().flex().flex_col().gap(px(ABSTAND_S)).child(ueberschrift("titel", titel, SCHRIFT_TITLE, 1)).child(satz(
                "text",
                text,
                SCHRIFT_BODY,
                s.soft,
            )))
    }
}

/// Der Zugang gilt nicht mehr. Bleibt einer stehen, nähme die App womöglich den.
fn vergessen(alte: &[Zugang], ausser: Option<&str>) {
    for z in alte.iter().filter(|z| Some(z.adresse.as_str()) != ausser) {
        if tresor::loeschen(z.dienst, &z.adresse).is_err() {
            protokoll::notiz("App", t!("Ein alter Zugang ließ sich nicht löschen."));
        }
    }
}

/// In der Demo antwortet niemand. So lässt sich trotzdem jeder Weg ansehen.
fn probefund(domaene: &str) -> Option<Fund> {
    if let Some(w) = imap::anbieter(domaene) {
        return Some(Fund { adresse: format!("{}{}", finden::IMAP, w.hin.host), sicher: true });
    }
    if domaene.contains("hoster") {
        return Some(einstellungen::probe_fremd());
    }
    (!domaene.contains("ohne")).then(|| Fund { adresse: format!("{}imap.{domaene}", finden::IMAP), sicher: true })
}

fn knoepfe() -> Div {
    div().flex().flex_wrap().gap(px(10.)).pt(px(ABSTAND_XS))
}

fn status(text: &'static str, s: Stil) -> impl IntoElement {
    satz("stand", text, SCHRIFT_SECONDARY, s.soft).role(Role::Status)
}

fn gut(id: &'static str, text: String, s: Stil) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(ABSTAND_S))
        .child(kleinzeichen(zeichen::HAKEN, 14.).flex_none().text_color(s.good))
        .child(satz(id, text, SCHRIFT_SECONDARY, s.good))
}

fn zeile(id: &'static str, oben: &str, unten: &str, z: &'static str, s: Stil) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(ABSTAND_M))
        .p(px(ABSTAND_L))
        .rounded(px(ECKE_ROW))
        .bg(s.surface)
        .when(s.kontrast, |d| d.border_1().border_color(s.ink))
        .child(kleinzeichen(z, 20.).flex_none().text_color(s.accent))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(satz((id, 0usize), oben.to_string(), SCHRIFT_HEADLINE, s.ink))
                .when(!unten.is_empty(), |d| d.child(satz((id, 1usize), unten.to_string(), SCHRIFT_SECONDARY, s.soft))),
        )
}

/// Empfang und Versand eines gefundenen Servers.
pub fn server_zeilen(z: &Zugang, grund: Hsla, s: Stil) -> Div {
    let (ein, aus) = finden::server_von(z);
    div()
        .flex()
        .flex_col()
        .gap(px(ABSTAND_S))
        .child(zeile("ein", &ein, t!("Hier kommen deine Mails an"), zeichen::EINGANG, s).bg(grund))
        .child(zeile("aus", &aus, t!("Hier gehen sie hinaus"), zeichen::SENDEN, s).bg(grund))
}

fn grosses_feld(name: &'static str, e: &Entity<InputState>, s: Stil, window: &Window, cx: &App) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(6.))
        .child(div().schrift(SCHRIFT_SMALL).text_color(s.soft).child(name))
        .child(eingabefeld(e, window, cx).h(px(46.)).px(px(ABSTAND_L)))
}

fn hero_knopf(id: &'static str, text: &'static str, voll: bool, s: Stil) -> Button {
    let (grund, farbe) = match (voll, s.kontrast) {
        (true, true) => (s.solid, s.on_solid),
        (true, false) => (s.hero_ink, s.hero),
        (false, _) => (s.hero_ink.opacity(0.14), s.hero_ink),
    };
    let grund = if s.kontrast && !voll { s.ground } else { grund };
    Button::new(id)
        .accessibility_label(text)
        .schrift(SCHRIFT_BUTTON)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .h(px(46.))
        .px(px(24.))
        .rounded_full()
        .bg(grund)
        .text_color(farbe)
        .when(s.kontrast, |b| b.border_1().border_color(s.ink))
        .drueber(s, move |b| b.opacity(0.88))
        .active(|b| b.opacity(0.75))
        .focus_visible(move |b| ring(b, s.hero, s.hero_ink))
        .child(text)
}

/// So viele Lagen hat der Schein um die Linie.
const SCHEIN: usize = 10;

/// Die Linie bis zu dieser Stelle, mit einem Punkt an der Spitze. Mit `schweif` nur das letzte Stück, als laufendes Licht.
fn pulslinie(bis: f32, schweif: Option<f32>, [ruhig, puls, spitze]: [Hsla; 3]) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |b, _, window, _| {
            let (breite, hoch) = (b.size.width.as_f32(), b.size.height.as_f32());
            let mass = massstab().min(hoch / 96.);
            let grund = hoch * 0.64;
            let ganz = linie::puls(breite / mass, &SCHLAEGE);
            let zug = |punkte: Vec<(f32, f32)>, dick: f32, farbe: Hsla, window: &mut Window| {
                let mut pfad = strich(dick * mass);
                for (i, (x, y)) in punkte.into_iter().enumerate() {
                    let p = b.origin + point(gpui_kit::px(x * mass), gpui_kit::px(grund + y * mass));
                    if i == 0 { pfad.move_to(p) } else { pfad.line_to(p) }
                }
                malen(pfad, farbe, window);
            };
            let x = bis * breite / mass;
            if let Some(lang) = schweif {
                let ab = x - lang * breite / mass;
                for (i, teil) in [0., 0.35, 0.7].into_iter().enumerate() {
                    let von = ab + (x - ab) * teil;
                    zug(linie::ausschnitt(&ganz, von, x), 5., spitze.opacity(0.3 + 0.25 * i as f32), window);
                }
                return;
            }
            zug(ganz.clone(), 4., ruhig, window);
            let da = linie::ausschnitt(&ganz, 0., x);
            let ende = da.last().copied();
            // Der Schein liegt breit und blass darunter. Viele dünne Lagen, sonst sieht man Stufen.
            for i in 0..SCHEIN {
                zug(da.clone(), 24. - 18. * i as f32 / SCHEIN as f32, puls.opacity(0.035), window);
            }
            zug(da, 5.5, puls, window);
            if let Some((ex, ey)) = ende.filter(|(ex, _)| *ex > 1. && *ex < breite / mass - 1.) {
                let m = b.origin + point(gpui_kit::px(ex * mass), gpui_kit::px(grund + ey * mass));
                for (r, f) in [(15., spitze.opacity(0.16)), (7., spitze)] {
                    let r = gpui_kit::px(r * mass);
                    window.paint_quad(fill(Bounds::new(m - point(r, r), size(r * 2., r * 2.)), f).corner_radii(r));
                }
            }
        },
    )
    .size_full()
}

impl Render for Willkommen {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let maus = window.is_window_hovered() || draussen::gesperrt();
        if Stil::von(cx).maus != maus {
            cx.global_mut::<Stil>().maus = maus;
        }
        let s = Stil::von(cx);
        let hoch = masse(window.viewport_size().height);
        let band = (hoch * 0.26).clamp(84., 230.);
        div()
            .id("willkommen")
            .role(Role::Main)
            .aria_label(t!("DeskPulse einrichten"))
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .bg(s.hero)
            .text_color(s.hero_ink)
            .schrift(SCHRIFT_BODY)
            .on_action(cx.listener(|this, _: &crate::Zurueck, window, cx| this.zurueck(window, cx)))
            .pt(px(32.))
            .child(self.linie(band, s))
            .child(div().id("blatt").flex_1().min_h_0().w_full().overflow_y_scroll().track_scroll(&self.rollen).child(
                div().w_full().max_w(px(620.)).mx_auto().px(px(ABSTAND_PAGE)).pt(px(ABSTAND_S)).pb(px(40.)).child(
                    div().child(self.inhalt(s, window, cx)).with_animation(
                        ("blatt", self.nr),
                        // Die Begrüßung kommt Zeile für Zeile.
                        if self.nr == 0 { Animation::new(Duration::from_millis(1)) } else { FEDER_ARRIVE.animation() },
                        |d, x| d.relative().top(px(34. * (1. - x))).opacity((x * 1.6).clamp(0., 1.)),
                    ),
                ),
            ))
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .h(px(32.))
                    .flex()
                    .child(div().id("ziehen").flex_1().h_full().window_control_area(WindowControlArea::Drag))
                    .children(crate::fensterknoepfe(window, s)),
            )
    }
}
