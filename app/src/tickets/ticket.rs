//! Das offene Ticket: Kopf mit den Auswahlen, Verlauf, Details und was darin aufklappt.

use super::*;
use deskpulse_kern::{
    datum::{Datum, uhr, uhr_lesen},
    html,
};
use deskpulse_kern::{t, tf};
use deskpulse_konto::zammad::{Artikel, Mehr, Person, Schritt, naechste_mail_an};
use gpui_kit::base::{
    Theme,
    text::{TextView, TextViewStyle},
};
use std::collections::HashSet;

/// So viele Beiträge stehen da, bevor man die älteren aufklappt.
const BEITRAEGE: usize = 20;
/// Längere Texte sind erst einmal gekürzt, meist hängt nur der alte Verlauf darunter.
const ZEILEN: usize = 40;
const LAENGE: usize = 4_000;

impl Offen {
    /// An wen eine Mail zu diesem Ticket geht: wer zuletzt geschrieben hat, sonst der Kunde.
    pub(super) fn antwort_an(&self) -> String {
        let artikel: Vec<&Artikel> = self.artikel.iter().flatten().map(|k| &k.a).collect();
        let kunde = || self.mehr.as_ref().and_then(|m| m.kunde.as_ref()).map(|k| k.mail.clone());
        naechste_mail_an(&artikel).or_else(kunde).unwrap_or_default()
    }
}

/// Ein Beitrag, fertig zum Zeichnen.
struct Karte {
    a: Artikel,
    voll: SharedString,
    kurz: Option<SharedString>,
}

impl Karte {
    fn neu(a: Artikel) -> Self {
        let mut kurz = a.text.lines().take(ZEILEN).collect::<Vec<_>>().join("\n");
        if let Some((i, _)) = kurz.char_indices().nth(LAENGE) {
            kurz.truncate(i);
        }
        let gekuerzt = kurz.trim_end().len() < a.text.trim_end().len();
        Self {
            voll: html::aus_text(&a.text).into(),
            kurz: gekuerzt.then(|| html::aus_text(&format!("{} …", kurz.trim_end())).into()),
            a,
        }
    }
}

type Geholt<T> = Option<Result<T, String>>;

/// Was unter dem Kopf aufklappt. Immer nur eins.
pub(super) enum Blatt {
    Titel(Entity<InputState>),
    Warten {
        status: u64,
        tag: Entity<InputState>,
        uhrzeit: Entity<InputState>,
        fehler: Option<SharedString>,
    },
    Suche {
        /// Zusammenführen statt nur verknüpfen.
        zusammen: bool,
        eingabe: Entity<InputState>,
        wort: String,
        treffer: Geholt<Vec<Ticket>>,
        /// Damit soll zusammengeführt werden, wenn jemand zustimmt.
        ziel: Option<Ticket>,
        _abo: Subscription,
        _warten: Task<()>,
    },
    Zeit(Entity<InputState>, Option<SharedString>),
    Verlauf(Geholt<Vec<Schritt>>),
    Kunde(Geholt<Vec<Ticket>>),
}

pub(super) struct Offen {
    pub ticket: Ticket,
    artikel: Option<Vec<Karte>>,
    pub mehr: Option<Mehr>,
    pub fehler: Option<SharedString>,
    /// Der Fehler kam beim Laden und ist mit dem nächsten Erfolg erledigt.
    pub ladefehler: bool,
    /// Was unterwegs ist, und ob Zammad es schon bestätigt hat.
    pub laeuft: Vec<(Tat, bool)>,
    pub blatt: Option<Blatt>,
    alle: bool,
    lang: HashSet<u64>,
    pub(super) tag: Entity<InputState>,
    pub(super) punkt: Entity<InputState>,
    pub rollen: ScrollHandle,
    _abos: [Subscription; 2],
}

impl Offen {
    pub(super) fn erste_datei(&self) -> Option<(u64, zammad::Datei)> {
        self.artikel.iter().flatten().find_map(|k| Some((k.a.id, k.a.dateien.first()?.clone())))
    }

    /// Was gerade gewählt wurde, aber noch unterwegs ist.
    fn wunsch<T>(&self, f: impl Fn(&Tat) -> Option<T>) -> Option<T> {
        self.laeuft.iter().rev().find_map(|(t, _)| f(t))
    }
}

/// Mit Uhrzeit, und mit Tag, wenn es nicht heute war.
fn wann(z: Zeit) -> String {
    let heute = jetzt().tag;
    match z.tag {
        t if t == heute => uhr(z.minute),
        t if t.teile().0 == heute.teile().0 => format!("{}, {}", t.kurz(), uhr(z.minute)),
        t => format!("{t}, {}", uhr(z.minute)),
    }
}

pub(super) fn groesse(n: u64) -> String {
    match n {
        n if n < 1_000 => tf!("{n} Byte"; n),
        n if n < 1_000_000 => format!("{} KB", n.div_ceil(1_000)),
        n => deskpulse_kern::sprache::komma(format!("{:.1} MB", n as f64 / 1e6)),
    }
}

/// Die Art der Datei als kleines Schild, etwa „PDF“.
pub(super) fn dateischild(name: &str, s: Stil) -> Div {
    div()
        .flex_none()
        .min_w(px(34.))
        .h(px(20.))
        .px(px(5.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(5.))
        .bg(s.hauch(0.24))
        .when(s.kontrast, |d| d.border_1().border_color(s.ink))
        .schrift(Schrift { groesse: 10.5, zeile: 14., staerke: 700., breit: false })
        .text_color(s.ink)
        .child(ticketdatei::art(name))
}

impl TicketSeite {
    pub(super) fn offen_id(&self) -> Option<u64> {
        self.offen.as_ref().map(|o| o.ticket.id)
    }

    pub(super) fn blatt(&mut self) -> Option<&mut Blatt> {
        self.offen.as_mut()?.blatt.as_mut()
    }

    pub(super) fn oeffnen(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        (self.glocken_an, self.ansichten_kurz) = (false, false);
        if self.formular.is_some() {
            self.formular_weglegen(cx);
            // Es wird gerade angelegt. Danach öffnet sich das neue Ticket.
            if self.formular.is_some() {
                return self.sagen(t!("Das neue Ticket wird noch angelegt."), cx);
            }
        }
        if self.offen_id() == Some(id) {
            self.draht.holen(Auftrag::Ticket(id));
            return cx.notify();
        }
        self.entwurf_merken(cx);
        self.schreiben = None;
        // Bis das ganze Ticket da ist, steht schon da, was die Liste weiß.
        let aus_blatt = |b: &Option<Blatt>| match b {
            Some(Blatt::Kunde(Some(Ok(l))) | Blatt::Suche { treffer: Some(Ok(l)), .. }) => l.iter().find(|t| t.id == id).cloned(),
            _ => None,
        };
        let bekannt = self.liste.iter().find(|t| t.id == id).cloned().or_else(|| {
            let o = self.offen.as_ref()?;
            let v = o.mehr.as_ref().and_then(|m| m.verknuepft.iter().find(|v| v.ticket.id == id));
            v.map(|v| v.ticket.clone()).or_else(|| aus_blatt(&o.blatt))
        });
        let ticket = bekannt.unwrap_or_else(|| Ticket {
            id,
            nummer: String::new(),
            titel: t!("Ticket wird geladen.").into(),
            firma: String::new(),
            kunde: String::new(),
            lage: Lage::Arbeit,
            status: 0,
            prio: 0,
            gruppe: 0,
            besitzer: 0,
            kunde_id: 0,
            checkliste: None,
            warten: None,
            frist: None,
            angelegt: None,
            geaendert: None,
        });
        if self.liste.iter().any(|t| t.id == id) {
            self.zeiger = Some(id);
        }
        let tag = eingabe(t!("Tag hinzufügen"), "", t!("Tag hinzufügen"), window, cx);
        let punkt = eingabe(t!("Punkt hinzufügen"), "", t!("Punkt hinzufügen"), window, cx);
        let dazu = |e: &Entity<InputState>, tat: fn(String) -> Tat, window: &mut Window, cx: &mut Context<Self>| {
            cx.subscribe_in(e, window, move |this, e, ereignis, window, cx| {
                if let InputEvent::PressEnter { .. } = ereignis {
                    let text = e.read(cx).value().trim().to_string();
                    if !text.is_empty() {
                        e.update(cx, |e, cx| e.set_value("", window, cx));
                        this.tun(id, tat(text), cx);
                    }
                }
            })
        };
        let abos = [dazu(&tag, |t| Tat::Tag(t, true), window, cx), dazu(&punkt, Tat::PunktDazu, window, cx)];
        self.offen = Some(Offen {
            ticket,
            artikel: None,
            mehr: None,
            fehler: None,
            ladefehler: false,
            laeuft: vec![],
            blatt: None,
            alle: false,
            lang: HashSet::new(),
            tag,
            punkt,
            rollen: ScrollHandle::new(),
            _abos: abos,
        });
        self.meldung = None;
        if !self.liegt.is_empty() {
            self.sagen(t!("Das angefangene Ticket liegt noch unter „Neues Ticket“."), cx);
        } else if let Some((_, weg)) = self.entwuerfe.keys().find(|(t, _)| *t == id) {
            self.sagen(tf!("Hier liegt noch ein Entwurf unter „{}“.", weg.name()), cx);
        }
        self.draht.holen(Auftrag::Ticket(id));
        cx.notify();
    }

    pub(super) fn ticket_da(&mut self, id: u64, erg: Result<(Ticket, Vec<Artikel>), String>, cx: &mut Context<Self>) {
        if let Ok((t, _)) = &erg {
            if let Some(alt) = self.liste.iter_mut().find(|a| a.id == id) {
                alt.clone_from(t);
            }
        }
        let Some(o) = self.offen.as_mut().filter(|o| o.ticket.id == id) else { return };
        match erg {
            Ok((t, artikel)) => {
                // Zuerst sieht man das Ende des Verlaufs. Wer schon liest, bleibt, wo er ist.
                if o.artikel.is_none() {
                    o.rollen.scroll_to_bottom();
                }
                if std::mem::take(&mut o.ladefehler) {
                    o.fehler = None;
                }
                o.ticket = t;
                o.artikel = Some(artikel.into_iter().map(Karte::neu).collect());
                o.laeuft.retain(|(t, fertig)| !(*fertig && matches!(t, Tat::Aendern(_) | Tat::Makro(_))));
            }
            Err(f) => {
                o.laeuft.retain(|(_, fertig)| !fertig);
                (o.fehler, o.ladefehler) = (Some(f.into()), true);
            }
        }
        cx.notify();
    }

    pub(super) fn mehr_da(&mut self, id: u64, erg: Result<Mehr, String>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(o) = self.offen.as_mut().filter(|o| o.ticket.id == id) else { return };
        o.laeuft.retain(|(_, fertig)| !fertig);
        match erg {
            Ok(m) => {
                if let Some(k) = &m.kunde {
                    o.ticket.kunde.clone_from(&k.name);
                }
                o.mehr = Some(m);
                let mail = o.antwort_an();
                self.empfaenger_vorschlagen(id, &mail, window, cx);
            }
            Err(f) => (o.fehler, o.ladefehler) = (Some(f.into()), true),
        }
    }

    // Was aufklappt

    pub(super) fn blatt_auf(&mut self, m: &Machen, window: &mut Window, cx: &mut Context<Self>) {
        let Some(o) = &self.offen else { return };
        let (id, kunde) = (o.ticket.id, o.ticket.kunde_id);
        let blatt = match m {
            Machen::Titel => {
                let e = eingabe(t!("Titel"), &o.ticket.titel, t!("Titel"), window, cx);
                e.update(cx, |e, cx| e.focus(window, cx));
                Blatt::Titel(e)
            }
            Machen::Zeit => {
                let e = eingabe(t!("Minuten"), "15", t!("Minuten"), window, cx);
                e.update(cx, |e, cx| e.focus(window, cx));
                Blatt::Zeit(e, None)
            }
            Machen::Verlauf => {
                self.draht.holen(Auftrag::Verlauf(id));
                Blatt::Verlauf(None)
            }
            Machen::Kunde => {
                self.draht.holen(Auftrag::VomKunden(kunde));
                Blatt::Kunde(None)
            }
            _ => {
                let e = eingabe(t!("Anderes Ticket suchen"), "", t!("Nummer, Kunde oder Wort"), window, cx);
                e.update(cx, |e, cx| e.focus(window, cx));
                let abo = cx.subscribe_in(&e, window, |this, e, ereignis, window, cx| {
                    if let InputEvent::Change = ereignis {
                        let neu = e.read(cx).value().trim().to_string();
                        this.blatt_suchen(neu, window, cx);
                    }
                });
                Blatt::Suche {
                    zusammen: *m == Machen::Zusammen,
                    eingabe: e,
                    wort: String::new(),
                    treffer: None,
                    ziel: None,
                    _abo: abo,
                    _warten: Task::ready(()),
                }
            }
        };
        self.blatt_setzen(blatt);
    }

    fn blatt_setzen(&mut self, b: Blatt) {
        if let Some(o) = &mut self.offen {
            o.blatt = Some(b);
        }
    }

    fn blatt_zu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(o) = &mut self.offen {
            o.blatt = None;
        }
        self.fokus.focus(window, cx);
        cx.notify();
    }

    /// Für den virtuellen Nutzer: Er tippt ein Wort, nimmt einen Treffer und stimmt zu. Falsch, wenn gerade niemand sucht.
    pub(super) fn im_blatt_suchen(&mut self, n: usize, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let ich = self.offen_id();
        let Some(Blatt::Suche { zusammen, eingabe, wort, treffer, ziel, .. }) = self.blatt() else { return false };
        if ziel.is_some() {
            self.blatt_fertig(window, cx);
        } else if let Some(t) = gut(treffer).iter().filter(|t| Some(t.id) != ich).nth(n % 3).cloned() {
            let zusammen = *zusammen;
            self.treffer_nehmen(zusammen, t, window, cx);
        } else if wort.is_empty() {
            let wort = ["drucker", "a", "gibt es nicht"][n % 3];
            // Beim Tippen meldet das Feld die Änderung, hier nicht.
            eingabe.clone().update(cx, |e, cx| e.set_value(wort, window, cx));
            self.blatt_suchen(wort.into(), window, cx);
        } else if n.is_multiple_of(4) {
            self.blatt_zu(window, cx);
        }
        true
    }

    fn treffer_nehmen(&mut self, zusammen: bool, t: Ticket, window: &mut Window, cx: &mut Context<Self>) {
        if zusammen {
            if let Some(Blatt::Suche { ziel, .. }) = self.blatt() {
                *ziel = Some(t);
            }
        } else if let Some(id) = self.offen_id() {
            self.blatt_zu(window, cx);
            self.tun(id, Tat::Verknuepfen(t.nummer), cx);
        }
        cx.notify();
    }

    fn blatt_suchen(&mut self, neu: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Blatt::Suche { wort, treffer, ziel, _warten, .. }) = self.blatt() else { return };
        if *wort == neu {
            return;
        }
        (*wort, *treffer, *ziel, *_warten) = (neu.clone(), None, None, Task::ready(()));
        if !neu.is_empty() {
            *_warten = cx.spawn_in(window, async move |this, cx| {
                cx.background_executor().timer(TIPPEN).await;
                let _ = this.update_in(cx, |this, _, _| this.draht.holen(Auftrag::Suchen(neu)));
            });
        }
        cx.notify();
    }

    pub(super) fn warten_fragen(&mut self, status: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(o) = &self.offen else { return };
        let bis = o.ticket.warten.filter(|w| *w > jetzt()).unwrap_or_else(|| zammad::morgen(jetzt()));
        let tag = eingabe(t!("Tag"), &bis.tag.to_string(), "24.12.2026", window, cx);
        let uhrzeit = eingabe(t!("Uhrzeit"), &uhr(bis.minute), "8:00", window, cx);
        tag.update(cx, |e, cx| e.focus(window, cx));
        self.blatt_setzen(Blatt::Warten { status, tag, uhrzeit, fehler: None });
    }

    pub(super) fn blatt_fertig(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.offen_id() else { return };
        let lesen = |e: &Entity<InputState>| e.read(cx).value().trim().to_string();
        let tat = match self.offen.as_mut().and_then(|o| o.blatt.as_mut()) {
            Some(Blatt::Titel(e)) => {
                let t = lesen(e);
                if t.is_empty() {
                    return;
                }
                Tat::Aendern(Aenderung::Titel(t))
            }
            Some(Blatt::Zeit(e, fehler)) => match lesen(e).parse::<u32>() {
                Ok(n) if (1..=6_000).contains(&n) => Tat::Zeit(n),
                _ => {
                    *fehler = Some(t!("Gib eine ganze Zahl ein.").into());
                    return cx.notify();
                }
            },
            Some(Blatt::Warten { status, tag, uhrzeit, fehler }) => {
                let bis = Datum::lesen(&lesen(tag), jetzt().tag)
                    .zip(uhr_lesen(&lesen(uhrzeit)).filter(|m| *m < 1440))
                    .map(|(t, m)| Zeit::neu(t, m));
                match bis {
                    Some(b) if b > jetzt() => Tat::Aendern(Aenderung::Status(*status, Some(b))),
                    Some(_) => {
                        *fehler = Some(t!("Das ist schon vorbei.").into());
                        return cx.notify();
                    }
                    None => {
                        *fehler = Some(t!("Schreib den Tag wie 24.12.2026 und die Uhrzeit wie 8:00.").into());
                        return cx.notify();
                    }
                }
            }
            Some(Blatt::Suche { ziel: Some(z), .. }) => Tat::Zusammen(z.nummer.clone(), z.id),
            _ => return,
        };
        self.blatt_zu(window, cx);
        self.tun(id, tat, cx);
    }

    /// Alles, was nicht jeden Tag gebraucht wird.
    pub(super) fn mehr_punkte(&self) -> Vec<Punkt<Machen>> {
        let Some(o) = &self.offen else { return vec![] };
        let t = &o.ticket;
        let mut p: Vec<_> = self
            .tisch
            .makros
            .iter()
            .filter(|m| m.gruppen.is_empty() || m.gruppen.contains(&t.gruppe))
            .map(|m| Punkt::neu(zeichen::BLITZ, tf!("Makro: {}", m.deutsch()), "", Machen::Tat(t.id, Tat::Makro(m.id))))
            .collect();
        p.extend([
            Punkt::neu(zeichen::STIFT, t!("Titel ändern"), "", Machen::Titel),
            Punkt::neu(zeichen::VERKNUEPFEN, t!("Mit Ticket verknüpfen"), "", Machen::Verknuepfen),
            Punkt::neu(zeichen::ZUSAMMEN, t!("Zusammenführen"), "", Machen::Zusammen),
            Punkt::neu(zeichen::UHR, t!("Zeit erfassen"), "", Machen::Zeit),
            Punkt::neu(zeichen::VERLAUF, t!("Änderungsverlauf"), "", Machen::Verlauf),
            Punkt::neu(zeichen::SPRECHEN, t!("Öffentliche Notiz"), "", Machen::Schreiben(Weg::Offen)),
            Punkt::neu(zeichen::TELEFON, t!("Telefonat festhalten"), "", Machen::Schreiben(Weg::Telefon)),
        ]);
        if self.seite.is_some() {
            p.push(Punkt::neu(zeichen::NETZ, t!("In Zammad öffnen"), "", Machen::ImBrowser(t.id)));
        }
        p
    }

    // Anzeige

    fn kopfkarte(&self, o: &Offen, schmal: bool, details: bool, s: Stil, window: &Window, cx: &mut Context<Self>) -> Div {
        let t = &o.ticket;
        let id = t.id;
        let geladen = o.artikel.is_some();
        let status = o.wunsch(|t| if let Tat::Aendern(Aenderung::Status(i, _)) = t { Some(*i) } else { None });
        let prio = o.wunsch(|t| if let Tat::Aendern(Aenderung::Prio(i)) = t { Some(*i) } else { None });
        let wer = o.wunsch(|t| if let Tat::Aendern(Aenderung::Besitzer(i)) = t { Some(*i) } else { None });
        let gruppe = o.wunsch(|t| if let Tat::Aendern(Aenderung::Gruppe(i)) = t { Some(*i) } else { None });
        let titel = o.wunsch(|t| if let Tat::Aendern(Aenderung::Titel(i)) = t { Some(i.clone()) } else { None });
        let status_name = match status {
            Some(i) => self.tisch.status.iter().find(|w| w.id == i).map_or(String::new(), |w| w.deutsch()),
            None => self.tisch.status_name(t),
        };
        let gruppe_name = self.tisch.gruppe(gruppe.unwrap_or(t.gruppe)).map_or(t!("Unbekannt").into(), |g| g.deutsch());
        let mut zeiten = vec![];
        if t.lage != Lage::Geloest {
            if let Some(f) = t.frist {
                let (text, spaet) = zammad::frist(jetzt(), f);
                zeiten.push((tf!("Antwort {text}"; text), spaet));
            }
        }
        if let Some(w) = t.warten {
            zeiten.push(if w > jetzt() {
                (tf!("Wartet bis {}", w.text()), false)
            } else {
                (tf!("Wartezeit ist seit {} um", w.text()), true)
            });
        }
        let von = [t.von(), t.schild()].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join(", ");
        div()
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(ABSTAND_M))
            .mx(px(ABSTAND_M))
            .mb(px(ABSTAND_S))
            .p(px(ABSTAND_L))
            .rounded(px(ECKE_ROW))
            .bg(s.surface)
            .when(s.kontrast, |d| d.border_1().border_color(s.ink))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(ABSTAND_S))
                    .when(schmal, |d| {
                        d.child(band_knopf("zurueck", zeichen::LINKS, t!("Zurück zur Liste"), t!("Esc"), false, cx).on_click(
                            cx.listener(|this, _, window, cx| {
                                this.entwurf_merken(cx);
                                (this.schreiben, this.offen) = (None, None);
                                this.fokus.focus(window, cx);
                                cx.notify();
                            }),
                        ))
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(ueberschrift("titel", titel.unwrap_or_else(|| t.titel.clone()), SCHRIFT_SECTION, 1))
                            .child(satz("von", von, SCHRIFT_SECONDARY, s.soft)),
                    )
                    .child(
                        band_knopf("details", zeichen::SEITE, t!("Details"), "", !schmal, cx)
                            .aria_expanded(self.details_an.unwrap_or(details))
                            .when(self.details_an.unwrap_or(details), |b| b.bg(s.hauch(0.16)))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.details_an = Some(!this.details_an.unwrap_or(details));
                                cx.notify();
                            })),
                    ),
            )
            .when(geladen, |d| {
                d.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(ABSTAND_XS))
                        .child(self.waehler(
                            "w-status",
                            t!("Status"),
                            status_name,
                            status.is_some(),
                            move |this| {
                                let Some(o) = &this.offen else { return vec![] };
                                let da = o.ticket.status;
                                this.tisch
                                    .waehlbar(da)
                                    .map(|w| {
                                        let taste = if w.wartet() { t!("bis …") } else { "" };
                                        Punkt::neu(haken(w.id == da), w.deutsch(), taste, Machen::Status(id, w.id))
                                    })
                                    .collect()
                            },
                            cx,
                        ))
                        .child(self.waehler(
                            "w-prio",
                            t!("Priorität"),
                            self.tisch.prio_name(prio.unwrap_or(t.prio)),
                            prio.is_some(),
                            move |this| {
                                let da = this.offen.as_ref().map_or(0, |o| o.ticket.prio);
                                let m = |w: u64| Machen::Tat(id, Tat::Aendern(Aenderung::Prio(w)));
                                this.tisch.prios.iter().map(|w| Punkt::neu(haken(w.id == da), w.deutsch(), "", m(w.id))).collect()
                            },
                            cx,
                        ))
                        .child(self.waehler(
                            "w-wer",
                            t!("Bearbeiter"),
                            self.tisch.besitzer(wer.unwrap_or(t.besitzer)),
                            wer.is_some(),
                            move |this| {
                                let da = this.offen.as_ref().map_or(0, |o| o.ticket.besitzer);
                                this.leute_punkte(da, move |w, _| Machen::Tat(id, Tat::Aendern(Aenderung::Besitzer(w))))
                            },
                            cx,
                        ))
                        .when(self.tisch.gruppen.len() > 1, |d| {
                            d.child(self.waehler(
                                "w-gruppe",
                                t!("Gruppe"),
                                gruppe_name,
                                gruppe.is_some(),
                                move |this| {
                                    let da = this.offen.as_ref().map_or(0, |o| o.ticket.gruppe);
                                    let m = |w: u64| Machen::Tat(id, Tat::Aendern(Aenderung::Gruppe(w)));
                                    this.tisch
                                        .gruppen
                                        .iter()
                                        .map(|w| Punkt::neu(haken(w.id == da), w.deutsch(), "", m(w.id)))
                                        .collect()
                                },
                                cx,
                            ))
                        }),
                )
            })
            .children(zeiten.into_iter().enumerate().map(|(i, (text, spaet))| {
                let farbe = if spaet { s.alert } else { s.soft };
                div().flex().items_center().gap(px(6.)).child(kleinzeichen(zeichen::UHR, 13.).text_color(farbe)).child(satz(
                    ("zeit", i),
                    text,
                    Schrift { staerke: if spaet { 600. } else { 400. }, ..SCHRIFT_SECONDARY },
                    farbe,
                ))
            }))
            .children(o.fehler.clone().map(|f| satz("ticketfehler", f, SCHRIFT_SECONDARY, s.alert)))
            .children(o.blatt.as_ref().map(|b| self.blatt_flaeche(b, s, window, cx)))
    }

    fn blatt_flaeche(&self, b: &Blatt, s: Stil, window: &Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let zu = |cx: &mut Context<Self>| {
            knopf("blatt-zu", t!("Schließen"), Art::Ruhig, cx)
                .on_click(cx.listener(|this, _, window, cx| this.blatt_zu(window, cx)))
        };
        let fertig = |text: &'static str, art: Art, cx: &mut Context<Self>| {
            knopf("blatt-fertig", text, art, cx).on_click(cx.listener(|this, _, window, cx| this.blatt_fertig(window, cx)))
        };
        let reihe = || div().flex().flex_wrap().items_end().gap(px(ABSTAND_S));
        let klage = |f: &Option<SharedString>| f.clone().map(|f| satz("blattfehler", f, SCHRIFT_SECONDARY, s.alert));
        let name = |t: &'static str| ueberschrift("blatt-titel", t, SCHRIFT_HEADLINE, 2);
        let d = div()
            .id("blatt")
            .flex()
            .flex_col()
            .gap(px(ABSTAND_S))
            .p(px(ABSTAND_M))
            .max_h(px(340.))
            .overflow_y_scroll()
            .rounded(px(ECKE_FIELD))
            .bg(s.ground)
            .when(s.kontrast, |d| d.border_1().border_color(s.ink))
            // Eingabe in einem Feld heißt: fertig. In der Suche tut sie nichts.
            .on_key_down(cx.listener(|this, e: &KeyDownEvent, window, cx| {
                // Auf einem Knopf gilt sie dem Knopf, sonst sicherte „Schließen“.
                let hier = |e: &Entity<InputState>| e.focus_handle(cx).is_focused(window);
                let feld = match this.blatt() {
                    Some(Blatt::Titel(e) | Blatt::Zeit(e, _)) => hier(e),
                    Some(Blatt::Warten { tag, uhrzeit, .. }) => hier(tag) || hier(uhrzeit),
                    _ => false,
                };
                if e.keystroke.key == "enter" && feld {
                    this.blatt_fertig(window, cx);
                    cx.stop_propagation();
                }
            }));
        match b {
            Blatt::Titel(e) => d
                .child(name(t!("Titel ändern")))
                .child(eingabefeld(e, window, cx).bg(s.surface))
                .child(reihe().child(zu(cx)).child(fertig(t!("Sichern"), Art::Gewaehlt, cx))),
            Blatt::Zeit(e, f) => d
                .child(name(t!("Zeit erfassen")))
                .child(satz(
                    "zeit-text",
                    t!("Zammad zählt in der Einheit, die ihr dort eingestellt habt, meist Minuten."),
                    SCHRIFT_SMALL,
                    s.soft,
                ))
                .children(klage(f))
                .child(reihe().child(eingabefeld(e, window, cx).bg(s.surface).w(px(110.))).child(zu(cx)).child(fertig(
                    t!("Sichern"),
                    Art::Gewaehlt,
                    cx,
                ))),
            Blatt::Warten { tag, uhrzeit, fehler, .. } => {
                d.child(name(t!("Bis wann soll es warten?"))).children(klage(fehler)).child(
                    reihe()
                        .child(feld(t!("Tag"), tag, window, cx).w(px(130.)))
                        .child(feld(t!("Uhrzeit"), uhrzeit, window, cx).w(px(90.)))
                        .child(zu(cx))
                        .child(fertig(t!("Warten"), Art::Gewaehlt, cx)),
                )
            }
            Blatt::Verlauf(l) => d
                .child(div().flex().items_center().child(name(t!("Änderungsverlauf")).flex_1()).child(zu(cx)))
                .children(warten_text(l, t!("Noch keine Änderungen."), s))
                .children(gut(l).iter().enumerate().map(|(i, x)| {
                    div()
                        .flex()
                        .flex_none()
                        .flex_col()
                        .child(satz(("schritt", i), x.text.clone(), SCHRIFT_SECONDARY, s.ink))
                        .child(satz(
                            ("schritt-wer", i),
                            format!("{}{}", x.wer, x.zeit.map_or(String::new(), |z| format!(", {}", wann(z)))),
                            SCHRIFT_SMALL,
                            s.soft,
                        ))
                })),
            Blatt::Kunde(l) => {
                let offen = self.offen_id();
                d.child(div().flex().items_center().child(name(t!("Tickets dieses Kunden")).flex_1()).child(zu(cx)))
                    .children(warten_text(l, t!("Keine weiteren Tickets."), s))
                    .children(gut(l).iter().filter(|t| Some(t.id) != offen).take(100).map(|t| {
                        let id = t.id;
                        self.ticketknopf(("kundenticket", id), t, None, s, cx).on_click(Self::klick(Machen::Oeffnen(id), cx))
                    }))
            }
            Blatt::Suche { zusammen: true, ziel: Some(z), .. } => d
                .child(name(t!("Zusammenführen?")))
                .child(satz(
                    "zusammen-text",
                    tf!("Alle Beiträge wandern nach {} „{}“. Das lässt sich nicht rückgängig machen.", z.schild(), z.titel),
                    SCHRIFT_BODY,
                    s.ink,
                ))
                .child(
                    reihe()
                        .child(knopf("doch-nicht", t!("Zurück"), Art::Ruhig, cx).on_click(cx.listener(|this, _, _, cx| {
                            if let Some(Blatt::Suche { ziel, .. }) = this.blatt() {
                                *ziel = None;
                            }
                            cx.notify();
                        })))
                        .child(fertig(t!("Zusammenführen"), Art::Riskant, cx)),
                ),
            Blatt::Suche { zusammen, eingabe, wort, treffer, .. } => {
                let (zusammen, ich) = (*zusammen, self.offen_id());
                d.child(name(if zusammen { t!("Womit zusammenführen?") } else { t!("Womit verknüpfen?") }))
                    .child(
                        div()
                            .flex()
                            .flex_none()
                            .gap(px(ABSTAND_S))
                            .child(eingabefeld(eingabe, window, cx).bg(s.surface).flex_1().min_w_0())
                            .child(zu(cx)),
                    )
                    .when(!wort.is_empty(), |d| {
                        d.children(warten_text(treffer, t!("Nichts gefunden. Versuch ein anderes Wort."), s))
                    })
                    .children(gut(treffer).iter().filter(|t| Some(t.id) != ich).take(20).map(|t| {
                        let t2 = t.clone();
                        self.ticketknopf(("treffer", t.id), t, None, s, cx).on_click(cx.listener(move |this, _, window, cx| {
                            this.treffer_nehmen(zusammen, t2.clone(), window, cx);
                        }))
                    }))
            }
        }
    }

    /// Ein anderes Ticket als anklickbare Zeile.
    fn ticketknopf(&self, id: impl Into<ElementId>, t: &Ticket, vorne: Option<&str>, s: Stil, _: &App) -> Button {
        let unten = [vorne.unwrap_or(""), &t.schild(), &self.tisch.status_name(t)]
            .into_iter()
            .filter(|t| !t.is_empty())
            .collect::<Vec<_>>()
            .join(", ");
        Button::new(id)
            .accessibility_label(format!("{}, {unten}", t.titel))
            .flex()
            .flex_none()
            .flex_col()
            .items_start()
            .w_full()
            .px(px(ABSTAND_S))
            .py(px(6.))
            .rounded(px(ECKE_FIELD))
            .drueber(s, move |b| b.bg(s.hauch(0.16)))
            .focus_visible(move |b| ring(b, s.ground, s.accent))
            .child(div().w_full().truncate().schrift(SCHRIFT_SECONDARY).text_color(s.ink).child(t.titel.clone()))
            .child(div().w_full().truncate().schrift(SCHRIFT_SMALL).text_color(s.soft).child(unten))
    }

    fn artikel_karte(&self, o: &Offen, k: &Karte, s: Stil, cx: &mut Context<Self>) -> Div {
        let a = &k.a;
        let id = a.id;
        let ganz = o.lang.contains(&id);
        let quelle = k.kurz.as_ref().filter(|_| !ganz).unwrap_or(&k.voll).clone();
        let art = a.art_name();
        let zeit = a.zeit.map_or(String::new(), wann);
        let glyph = match a.art.as_str() {
            _ if a.intern => zeichen::SCHLOSS,
            "email" => zeichen::EINGANG,
            "phone" => zeichen::TELEFON,
            "web" => zeichen::NETZ,
            _ => zeichen::SPRECHEN,
        };
        let innen = innen_farbe(s);
        let grund = if a.intern {
            innen.opacity(if s.kontrast { 0. } else { 0.18 })
        } else if a.vom_kunden {
            s.surface
        } else {
            s.hauch(0.18)
        };
        let text = a.text.clone();
        let intern = a.intern;
        let karte = div()
            .id(("artikel", id))
            .role(Role::Article)
            .aria_label(format!("{}, {art}{}, {zeit}", a.von, if a.intern { t!(", der Kunde sieht das nicht") } else { "" }))
            .flex()
            .flex_col()
            .gap(px(ABSTAND_S))
            .w_full()
            .p(px(ABSTAND_L))
            .rounded(px(ECKE_ROW))
            .bg(grund)
            .when(s.kontrast, |d| d.border_1().border_color(s.ink))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                    let p = vec![
                        Punkt::neu(zeichen::KOPIEREN, t!("Text kopieren"), "", Machen::Kopieren(text.clone())),
                        Punkt::neu(zeichen::NEU, t!("Als neues Ticket abspalten"), "", Machen::Abspalten(text.clone(), intern)),
                    ];
                    this.menue_auf(e.position, p, window, cx);
                    cx.stop_propagation();
                }),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_x(px(ABSTAND_S))
                    .schrift(SCHRIFT_SMALL)
                    .text_color(s.soft)
                    .child(kleinzeichen(glyph, 13.).text_color(if a.intern { innen } else { s.soft }))
                    .child(div().text_color(s.ink).font_weight(FontWeight(600.)).child(a.von.clone()))
                    .child(if a.intern {
                        div().text_color(innen).font_weight(FontWeight(600.)).child(tf!("{art}, nur für euch"; art))
                    } else {
                        div().child(art)
                    })
                    .child(zeit)
                    .when(!a.an.is_empty() && !a.vom_kunden, |d| d.child(div().min_w_0().truncate().child(tf!("An {}", a.an)))),
            )
            .when(!a.text.is_empty(), |d| {
                d.child(
                    div().w_full().schrift(SCHRIFT_BODY).text_color(s.ink).child(
                        TextView::html(("text", id * 2 + u64::from(ganz)), quelle)
                            .style(TextViewStyle::from_theme(&Theme::global(cx)))
                            // Hier steht nur Text. Käme doch einmal ein Link durch, soll er nichts öffnen.
                            .on_link_click(|_, _, _, _| {})
                            .selectable(true),
                    ),
                )
            })
            .when(k.kurz.is_some(), |d| {
                d.child(
                    div().flex().child(
                        knopf(("ganz", id), if ganz { t!("Weniger zeigen") } else { t!("Ganz zeigen") }, Art::Ruhig, cx)
                            .h(px(30.))
                            .px(px(14.))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(o) = &mut this.offen {
                                    if !o.lang.remove(&id) {
                                        o.lang.insert(id);
                                    }
                                }
                                cx.notify();
                            })),
                    ),
                )
            })
            .when(!a.dateien.is_empty(), |d| {
                d.child(
                    div().flex().flex_wrap().gap(px(ABSTAND_S)).children(a.dateien.iter().map(|f| self.dateiknopf(id, f, s, cx))),
                )
            });
        // Der Kunde steht links, das Team rechts. Farbe und Text sagen es auch.
        let rand = px(56.);
        div().flex_none().w_full().map(|d| if a.vom_kunden { d.pr(rand) } else { d.pl(rand) }).child(karte)
    }

    fn dateiknopf(&self, artikel: u64, f: &Datei, s: Stil, cx: &mut Context<Self>) -> Button {
        let groesse = f.groesse.map_or(String::new(), groesse);
        let nur = ticketdatei::riskant(&f.name);
        let hilfe = if nur { t!("Klick speichert die Datei, öffnet sie aber nicht") } else { t!("Klick öffnet die Datei") };
        let f2 = f.clone();
        Button::new(("datei", f.id))
            .accessibility_label(tf!("Anhang {}, {groesse}. {hilfe}", f.name; groesse, hilfe))
            .flex()
            .flex_none()
            .max_w_full()
            .items_center()
            .gap(px(ABSTAND_S))
            .h(px(36.))
            .px(px(10.))
            .rounded(px(ECKE_FIELD))
            .bg(s.ground)
            .when(s.kontrast, |b| b.border_1().border_color(s.ink))
            .schrift(SCHRIFT_SECONDARY)
            .text_color(s.ink)
            .drueber(s, move |b| b.bg(s.hauch(0.24)))
            .focus_visible(move |b| ring(b, s.surface, s.accent))
            .child(dateischild(&f.name, s))
            .child(div().min_w_0().truncate().child(f.name.clone()))
            .child(div().flex_none().schrift(SCHRIFT_SMALL).text_color(s.soft).child(groesse))
            .tooltip(kurzhilfe(tf!("{hilfe}. Rechtsklick für mehr."; hilfe)))
            .on_click(Self::klick(Machen::DateiOeffnen(artikel, f.clone()), cx))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                    let mut p = vec![];
                    if !nur {
                        p.push(Punkt::neu(zeichen::OEFFNEN, t!("Öffnen"), "", Machen::DateiOeffnen(artikel, f2.clone())));
                    }
                    p.push(Punkt::neu(
                        zeichen::SPEICHERN,
                        t!("Speichern unter …"),
                        "",
                        Machen::DateiSpeichern(artikel, f2.clone()),
                    ));
                    this.menue_auf(e.position, p, window, cx);
                    cx.stop_propagation();
                }),
            )
    }

    fn verlauf(&self, o: &Offen, s: Stil, cx: &mut Context<Self>) -> Div {
        let karten = o.artikel.as_deref().unwrap_or(&[]);
        let weg = if o.alle { 0 } else { karten.len().saturating_sub(BEITRAEGE) };
        let inhalt = div()
            .id("verlauf")
            .role(Role::Group)
            .aria_label(t!("Verlauf"))
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&o.rollen)
            .px(px(ABSTAND_M))
            .pt(px(ABSTAND_XS))
            .pb(px(ABSTAND_M))
            .when(o.artikel.is_none() && o.fehler.is_none(), |d| {
                d.child(satz("laedt", t!("Verlauf wird geladen."), SCHRIFT_BODY, s.soft).px(px(ABSTAND_L)))
            })
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(ABSTAND_S))
                    .w_full()
                    .max_w(px(820.))
                    .when(weg > 0, |d| {
                        d.child(div().flex().justify_center().child(
                            knopf("aeltere", tf!("{weg} ältere zeigen"; weg), Art::Ruhig, cx).on_click(cx.listener(
                                |this, _, _, cx| {
                                    if let Some(o) = &mut this.offen {
                                        o.alle = true;
                                    }
                                    cx.notify();
                                },
                            )),
                        ))
                    })
                    .children(karten[weg..].iter().map(|k| self.artikel_karte(o, k, s, cx))),
            );
        div()
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .child(inhalt)
            .child(div().absolute().inset_0().child(Scrollbar::vertical(&o.rollen)))
    }

    /// Kunde, Tags, Checkliste, Verknüpfungen und Abo.
    fn details(&self, o: &Offen, s: Stil, window: &Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let id = o.ticket.id;
        let leer = Mehr::default();
        let m = o.mehr.as_ref().unwrap_or(&leer);
        let teil = |name: &'static str| {
            div().flex().flex_none().flex_col().gap(px(ABSTAND_XS)).child(ueberschrift(name, name, SCHRIFT_HEADLINE, 2))
        };
        let weg = |kennung: ElementId, name: String, tat: Tat, cx: &mut Context<Self>| {
            Button::new(kennung)
                .tasten_bleiben()
                .accessibility_label(name)
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .size(px(28.))
                .rounded(px(8.))
                .text_color(s.soft)
                .drueber(s, move |b| b.bg(s.hauch(0.24)))
                .focus_visible(move |b| ring(b, s.surface, s.accent))
                .child(kleinzeichen(zeichen::WEG, 10.))
                .on_click(Self::klick(Machen::Tat(id, tat), cx))
        };
        let unterwegs = |f: &dyn Fn(&Tat) -> bool| o.laeuft.iter().any(|(t, _)| f(t));
        let abo = o.wunsch(|t| if let Tat::Abo(a) = t { Some(a.is_none()) } else { None });
        let abo_an = abo.unwrap_or(m.abo.is_some());
        let kunde = m.kunde.as_ref();
        let angabe = |i: usize, name: &'static str, wert: &str, cx: &mut Context<Self>| {
            let w = wert.to_string();
            (!wert.is_empty()).then(|| {
                Button::new(("angabe", i))
                    .accessibility_label(tf!("{name} {wert} kopieren"; name, wert))
                    .flex()
                    .w_full()
                    .items_center()
                    .gap(px(ABSTAND_S))
                    .h(px(30.))
                    .px(px(6.))
                    .mx(px(-6.))
                    .rounded(px(8.))
                    .schrift(SCHRIFT_SECONDARY)
                    .text_color(s.ink)
                    .drueber(s, move |b| b.bg(s.hauch(0.16)))
                    .focus_visible(move |b| ring(b, s.surface, s.accent))
                    .child(div().flex_1().min_w_0().truncate().child(wert.to_string()))
                    .child(kleinzeichen(zeichen::KOPIEREN, 12.).text_color(s.soft))
                    .on_click(Self::klick(Machen::Kopieren(w), cx))
            })
        };
        let k = kunde.cloned().unwrap_or_default();
        let Person { mail, telefon, handy, notiz, .. } = &k;
        div()
            .id("details-flaeche")
            .role(Role::Group)
            .aria_label(t!("Details"))
            .size_full()
            .overflow_y_scroll()
            .p(px(ABSTAND_L))
            .flex()
            .flex_col()
            .gap(px(ABSTAND_XL))
            .rounded(px(ECKE_ROW))
            .bg(s.surface)
            .when(s.kontrast, |d| d.border_1().border_color(s.ink))
            .when(o.mehr.is_none(), |d| d.child(satz("details-laden", t!("Details werden geladen."), SCHRIFT_SECONDARY, s.soft)))
            .when(o.mehr.is_some(), |d| {
                d.child(
                    teil(t!("Kunde"))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(ABSTAND_S))
                                .child(satz("kundenname", kunde.map_or(o.ticket.von(), |k| k.name.clone()), SCHRIFT_BODY, s.ink))
                                .when(k.vip, |d| {
                                    d.child(
                                        satz("vip", "VIP", Schrift { staerke: 700., ..SCHRIFT_SMALL }, s.ink)
                                            .px(px(7.))
                                            .rounded_full()
                                            .bg(s.hauch(0.24)),
                                    )
                                }),
                        )
                        .children(angabe(1, t!("E-Mail"), mail, cx))
                        .children(angabe(2, t!("Telefon"), telefon, cx))
                        .children(angabe(3, t!("Handy"), handy, cx))
                        .when(!notiz.is_empty(), |d| d.child(satz("kundennotiz", notiz.clone(), SCHRIFT_SMALL, s.soft)))
                        .child(
                            div().flex().pt(px(4.)).child(
                                knopf("vom-kunden", t!("Tickets des Kunden"), Art::Ruhig, cx)
                                    .on_click(Self::klick(Machen::Kunde, cx)),
                            ),
                        ),
                )
                .child(
                    teil(t!("Tags"))
                        .child(div().flex().flex_wrap().gap(px(ABSTAND_XS)).children(m.tags.iter().enumerate().map(|(i, t)| {
                            let geht = unterwegs(&|x| *x == Tat::Tag(t.clone(), false));
                            div()
                                .flex()
                                .items_center()
                                .pl(px(10.))
                                .rounded(px(ECKE_FIELD))
                                .bg(s.hauch(0.12))
                                .when(s.kontrast, |d| d.border_1().border_color(s.ink))
                                .when(geht, |d| d.opacity(0.5))
                                .child(satz(("tag", i), t.clone(), SCHRIFT_SECONDARY, s.ink))
                                .child(weg(("tag-weg", i).into(), tf!("Tag {t} entfernen"; t), Tat::Tag(t.clone(), false), cx))
                        })))
                        .child(eingabefeld(&o.tag, window, cx).bg(s.ground)),
                )
                .child(
                    teil(t!("Checkliste"))
                        .children(m.punkte.iter().map(|p| {
                            let wunsch = o.wunsch(|t| match t {
                                Tat::PunktSetzen(i, an) if *i == p.id => Some(*an),
                                _ => None,
                            });
                            let an = wunsch.unwrap_or(p.erledigt);
                            div()
                                .flex()
                                .items_center()
                                .child(
                                    Button::new(("punkt", p.id))
                                        .accessibility_label(p.text.clone())
                                        .role(Role::CheckBox)
                                        .aria_toggled(if an { Toggled::True } else { Toggled::False })
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .items_center()
                                        .gap(px(ABSTAND_S))
                                        .min_h(px(32.))
                                        .rounded(px(8.))
                                        .schrift(SCHRIFT_SECONDARY)
                                        .text_color(if an { s.soft } else { s.ink })
                                        .when(wunsch.is_some(), |b| b.opacity(0.6))
                                        .drueber(s, move |b| b.bg(s.hauch(0.12)))
                                        .focus_visible(move |b| ring(b, s.surface, s.accent))
                                        .child(
                                            kleinzeichen(if an { zeichen::KASTEN_AN } else { zeichen::KASTEN }, 16.)
                                                .text_color(if an { s.good } else { s.soft }),
                                        )
                                        .child(div().flex_1().min_w_0().when(an, |d| d.line_through()).child(p.text.clone()))
                                        .on_click(Self::klick(Machen::Tat(id, Tat::PunktSetzen(p.id, !an)), cx)),
                                )
                                .child(weg(("punkt-weg", p.id).into(), tf!("{} löschen", p.text), Tat::PunktWeg(p.id), cx))
                        }))
                        .child(eingabefeld(&o.punkt, window, cx).bg(s.ground)),
                )
                .child(
                    teil(t!("Verknüpfungen"))
                        .children(m.verknuepft.iter().enumerate().map(|(i, v)| {
                            div()
                                .flex()
                                .items_center()
                                .child(
                                    self.ticketknopf(("verknuepft", i), &v.ticket, Some(v.deutsch()), s, cx)
                                        .w_auto()
                                        .flex_1()
                                        .min_w_0()
                                        .on_click(Self::klick(Machen::Oeffnen(v.ticket.id), cx)),
                                )
                                .child(weg(
                                    ("loesen", i).into(),
                                    tf!("Verknüpfung mit {} lösen", v.ticket.schild()),
                                    Tat::Loesen(v.art.clone(), v.ticket.id),
                                    cx,
                                ))
                        }))
                        .child(
                            div().flex().child(
                                knopf("verknuepfen", t!("Ticket verknüpfen"), Art::Ruhig, cx)
                                    .on_click(Self::klick(Machen::Verknuepfen, cx)),
                            ),
                        ),
                )
                .child(
                    teil(t!("Mitteilungen"))
                        .child(satz(
                            "abo-text",
                            if abo_an {
                                t!("Du hörst, wenn sich hier etwas tut.")
                            } else {
                                t!("Du hörst nur von deinen eigenen Tickets.")
                            },
                            SCHRIFT_SECONDARY,
                            s.soft,
                        ))
                        .child(div().flex().child({
                            let b =
                                knopf("abo", if abo_an { t!("Nicht mehr abonnieren") } else { t!("Abonnieren") }, Art::Ruhig, cx);
                            let tat = Tat::Abo(m.abo);
                            if abo.is_some() { b.opacity(0.6) } else { b.on_click(Self::klick(Machen::Tat(id, tat), cx)) }
                        })),
                )
            })
    }

    pub(super) fn ticket_flaeche(
        &self,
        o: &Offen,
        schmal: bool,
        details: bool,
        s: Stil,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let an = self.details_an.unwrap_or(details);
        let kopf = self.kopfkarte(o, schmal, details, s, window, cx);
        // Neben dem Verlauf nur, wenn der Platz für beides reicht.
        let mitte = if an && !details {
            div()
                .flex_1()
                .min_h_0()
                .px(px(ABSTAND_M))
                .pb(px(ABSTAND_M))
                .child(div().size_full().max_w(px(720.)).child(self.details(o, s, window, cx)))
        } else {
            self.verlauf(o, s, cx)
        };
        let ticket = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .child(kopf)
            .child(mitte)
            .children(self.schreiben.as_ref().map(|x| self.schreibflaeche(x, o, s, window, cx)));
        div().size_full().flex().child(ticket).when(an && details, |d| {
            d.child(
                div().w(px(310.)).flex_none().h_full().pr(px(ABSTAND_M)).pb(px(ABSTAND_M)).child(self.details(o, s, window, cx)),
            )
        })
    }
}

/// Bernstein für alles, was nur das Team sieht. Dazu stehen immer das Schloss und ein Satz.
pub(super) fn innen_farbe(s: Stil) -> Hsla {
    s.ordnerfarbe(deskpulse_kern::mail::Art::Entwuerfe)
}

fn gut<T>(l: &Geholt<Vec<T>>) -> &[T] {
    l.as_ref().and_then(|r| r.as_ref().ok()).map_or(&[], |l| l)
}

/// Lädt noch, ging schief oder ist leer. Sonst nichts.
fn warten_text<T>(l: &Geholt<Vec<T>>, leer: &'static str, s: Stil) -> Option<Stateful<Div>> {
    let (text, farbe): (SharedString, _) = match l {
        None => (t!("Wird geladen.").into(), s.soft),
        Some(Err(f)) => (f.clone().into(), s.alert),
        Some(Ok(l)) if l.is_empty() => (leer.into(), s.soft),
        _ => return None,
    };
    Some(satz("blatt-stand", text, SCHRIFT_SECONDARY, farbe))
}

#[cfg(test)]
mod tests {
    use super::{Karte, groesse};
    use deskpulse_konto::zammad::Artikel;

    #[test]
    fn groessen() {
        assert_eq!([groesse(12), groesse(1_001), groesse(2_340_000)], ["12 Byte", "2 KB", "2,3 MB"]);
    }

    #[test]
    fn lange_texte_sind_gekuerzt() {
        let a = |text: String| Artikel {
            id: 1,
            von: "Jana".into(),
            an: String::new(),
            text,
            intern: false,
            art: "note".into(),
            vom_kunden: true,
            antwort_an: String::new(),
            zeit: None,
            dateien: vec![],
        };
        assert!(Karte::neu(a("<b>kurz</b>\nzwei".into())).kurz.is_none());
        assert!(!Karte::neu(a("<b>kurz</b>".into())).voll.contains("<b>"));
        assert!(Karte::neu(a("zeile\n".repeat(41))).kurz.is_some());
        assert!(Karte::neu(a("ü".repeat(4_001))).kurz.is_some_and(|k| k.contains('…')));
    }
}
