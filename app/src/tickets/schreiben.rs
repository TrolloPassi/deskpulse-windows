//! Antworten, Notizen und neue Tickets. Was der Kunde sehen kann, fragt vor dem Abschicken nach.

use super::{
    ticket::{dateischild, groesse, innen_farbe},
    *,
};
use crate::datei::Kopiert;
use crate::{feld, stil::px};
use deskpulse_kern::{t, tf};
use deskpulse_konto::zammad::{ANHANG_GRENZE, Beilage, Beitrag, Kunde, NeuesTicket, Person};
use gpui_kit::base::input::{Textarea, TextareaState};

/// Angefangenes, solange sein Ticket nicht offen ist.
#[derive(Clone, Default)]
pub(super) struct Entwurf {
    text: String,
    an: String,
    cc: String,
    beilagen: Vec<Beilage>,
    danach: Option<u64>,
    pub nummer: String,
}

pub(super) struct Schreiben {
    ticket: u64,
    nummer: String,
    weg: Weg,
    text: Entity<TextareaState>,
    an: Entity<InputState>,
    cc: Entity<InputState>,
    beilagen: Vec<Beilage>,
    /// Der Status, den das Ticket danach bekommt. Ohne bleibt er.
    pub danach: Option<u64>,
    /// Zeigt gerade, an wen es geht, und wartet auf ein Ja.
    fragt: bool,
    sendet: bool,
    fehler: Option<SharedString>,
    zurueck: FocusHandle,
}

pub(super) struct Formular {
    suche: Entity<InputState>,
    /// Wonach zuletzt gesucht wurde und wer passt.
    wort: String,
    treffer: Vec<Person>,
    kunde: Option<Person>,
    titel: Entity<InputState>,
    text: Entity<TextareaState>,
    weg: Weg,
    pub gruppe: u64,
    pub prio: u64,
    pub besitzer: u64,
    tags: Entity<InputState>,
    beilagen: Vec<Beilage>,
    /// Zeigt gerade, dass es der Kunde sieht, und wartet auf ein Ja.
    fragt: bool,
    zurueck: FocusHandle,
    /// Nummer des Tickets, aus dem dieses abgespalten wird.
    aus: Option<String>,
    sendet: bool,
    fehler: Option<SharedString>,
    _abo: Subscription,
    _warten: Task<()>,
}

impl Schreiben {
    /// Die Nummer des Tickets, wenn hier schon etwas steht.
    pub fn angefangen(&self, cx: &App) -> Option<String> {
        let leer = self.text.read(cx).value().trim().is_empty() && self.beilagen.is_empty();
        (!leer).then(|| self.nummer.clone())
    }
}

impl Formular {
    /// Nimmt die Rückfrage vor dem Anlegen zurück.
    pub fn frage_weg(&mut self) -> bool {
        std::mem::take(&mut self.fragt)
    }

    pub fn laeuft(&self) -> bool {
        self.sendet
    }

    pub fn angefangen(&self, cx: &App) -> bool {
        let leer = self.titel.read(cx).value().trim().is_empty() && self.text.read(cx).value().trim().is_empty();
        !leer || !self.beilagen.is_empty()
    }

    pub fn vorgaben(&mut self, t: &Tisch) {
        if self.gruppe == 0 {
            self.gruppe = t.gruppen.first().map_or(0, |g| g.id);
        }
        if self.prio == 0 {
            self.prio = t.prios.iter().find(|p| p.name.starts_with('2')).or(t.prios.first()).map_or(0, |p| p.id);
        }
    }
}

fn textfeld(
    name: &'static str,
    wert: &str,
    hinweis: &'static str,
    window: &mut Window,
    cx: &mut Context<TicketSeite>,
) -> Entity<TextareaState> {
    let wert = wert.to_string();
    let neu = cx.new(|cx| {
        let mut t = TextareaState::new(window, cx).placeholder(hinweis).default_value(wert);
        t.set_accessibility(InputAccessibility::new(Some(Role::MultilineTextInput)).with_label(Some(name.into())));
        feld::mit_menue(&mut t, cx);
        t
    });
    feld::pruefen(&neu, cx);
    neu
}

const LIEST: &str = "Eine Datei wird noch gelesen. Versuch es gleich noch einmal.";

fn hinweis(weg: Weg) -> &'static str {
    match weg {
        Weg::Intern => t!("Nur für euch"),
        Weg::Offen => t!("Auch der Kunde sieht das"),
        Weg::Mail => t!("Antwort an den Kunden"),
        Weg::Telefon => t!("Worum ging es am Telefon?"),
    }
}

/// Liest die gewählten Dateien. Zusammen dürfen sie nicht zu groß sein.
fn einlesen(pfade: Vec<PathBuf>, schon: usize) -> Result<Vec<Beilage>, String> {
    let zu_gross = || tf!("Alle Anhänge zusammen dürfen höchstens {} MB groß sein.", ANHANG_GRENZE / 1_000_000);
    let (mut aus, mut summe) = (vec![], schon as u64);
    for p in pfade {
        let nein = |_| t!("Die Datei ließ sich nicht lesen.").to_string();
        summe += std::fs::metadata(&p).map_err(nein)?.len();
        if summe > ANHANG_GRENZE as u64 {
            return Err(zu_gross());
        }
        let daten = std::fs::read(&p).map_err(nein)?;
        aus.push(Beilage { name: p.file_name().map_or(t!("Datei").into(), |n| n.to_string_lossy().into_owned()), daten });
    }
    Ok(aus)
}

/// Wohin eine Datei soll. Ein Formular ist an seinem Textfeld zu erkennen.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Ziel {
    Antwort(u64, Weg),
    Formular(EntityId),
}

/// Was zuletzt verworfen wurde.
pub(super) enum Verworfen {
    Antwort(u64, Weg, Entwurf),
    Formular(Box<Formular>),
}

impl TicketSeite {
    /// Wohin die Tastatur gehört, wenn jemand hierher zurückkommt.
    pub fn fokus_hier(&self, zuletzt: Option<&FocusHandle>, cx: &App) -> FocusHandle {
        let (felder, sonst) = match (&self.formular, &self.schreiben) {
            (Some(f), _) if f.fragt => return f.zurueck.clone(),
            (_, Some(x)) if x.fragt => return x.zurueck.clone(),
            (Some(f), _) if !f.sendet => (vec![&f.suche, &f.titel, &f.tags], f.text.focus_handle(cx)),
            (_, Some(x)) if !x.sendet => (vec![&x.an, &x.cc], x.text.focus_handle(cx)),
            _ => return self.fokus.clone(),
        };
        felder.into_iter().map(|f| f.focus_handle(cx)).find(|f| Some(f) == zuletzt).unwrap_or(sonst)
    }

    // Antworten und Notizen

    fn verworfen(&mut self, was: Verworfen, cx: &mut Context<Self>) {
        self.meldung = None;
        self.verworfen = Some(was);
        self._verworfen_weg = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(120)).await;
            let _ = this.update(cx, |this, cx| {
                this.verworfen = None;
                cx.notify();
            });
        });
    }

    pub(super) fn zurueckholen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Was gerade hinausgeht, hat Vorrang.
        if self.formular.as_ref().is_some_and(|f| f.sendet) || self.schreiben.as_ref().is_some_and(|x| x.sendet) {
            return self.sagen(t!("Warte kurz, hier wird noch etwas gesendet."), cx);
        }
        match self.verworfen.take() {
            None => {}
            Some(Verworfen::Antwort(ticket, weg, e)) => {
                // Steht dort schon wieder etwas, soll es bleiben. Das zählt, bevor sich etwas anderes schließt.
                self.entwurf_merken(cx);
                if self.entwuerfe.contains_key(&(ticket, weg)) {
                    self.sagen(tf!("In #{} steht schon ein neuer Text. Verwirf erst den.", e.nummer), cx);
                    self.verworfen = Some(Verworfen::Antwort(ticket, weg, e));
                    return;
                }
                if self.offen_id() != Some(ticket) || self.formular.is_some() {
                    self.oeffnen(ticket, window, cx);
                }
                self.schreiben = None;
                self.entwuerfe.insert((ticket, weg), e);
                self.schreiben_beginnen(weg, window, cx);
            }
            Some(Verworfen::Formular(f)) => {
                if self.formular.is_some() {
                    self.formular_weglegen(cx);
                }
                self.entwurf_merken(cx);
                self.schreiben = None;
                f.text.focus_handle(cx).focus(window, cx);
                self.glocken_an = false;
                self.formular = Some(*f);
            }
        }
        cx.notify();
    }

    pub(super) fn entwurf_merken(&mut self, cx: &App) {
        let Some(x) = &self.schreiben else { return };
        let e = Entwurf {
            text: x.text.read(cx).value().to_string(),
            an: x.an.read(cx).value().to_string(),
            cc: x.cc.read(cx).value().to_string(),
            beilagen: x.beilagen.clone(),
            danach: x.danach,
            nummer: x.nummer.clone(),
        };
        if e.text.trim().is_empty() && e.beilagen.is_empty() {
            self.entwuerfe.remove(&(x.ticket, x.weg));
        } else {
            self.entwuerfe.insert((x.ticket, x.weg), e);
        }
    }

    pub(super) fn schreiben_beginnen(&mut self, weg: Weg, window: &mut Window, cx: &mut Context<Self>) {
        let Some(o) = &self.offen else { return };
        let (ticket, mail) = (o.ticket.id, o.antwort_an());
        if let Some(x) = &self.schreiben {
            if x.sendet {
                return;
            }
            if x.weg == weg && x.ticket == ticket {
                return x.text.clone().update(cx, |t, cx| t.focus(window, cx));
            }
        }
        if self.unterwegs.contains(&(ticket, weg)) {
            return self.sagen(t!("Das Letzte wird noch gesendet. Warte kurz."), cx);
        }
        self.entwurf_merken(cx);
        if self.formular.is_some() {
            self.formular_weglegen(cx);
            if self.formular.is_some() {
                return self.sagen(t!("Das neue Ticket wird noch angelegt."), cx);
            }
        }
        self.glocken_an = false;
        let mut e = self.entwuerfe.get(&(ticket, weg)).cloned().unwrap_or_default();
        if e.an.is_empty() {
            e.an = mail;
        }
        let text = textfeld(weg.name(), &e.text, hinweis(weg), window, cx);
        text.update(cx, |t, cx| t.focus(window, cx));
        // Von intern nach außen wandert nie etwas von selbst. Es soll aber niemand denken, der Text sei weg.
        let woanders = [Weg::Intern, Weg::Offen, Weg::Mail, Weg::Telefon]
            .into_iter()
            .filter(|_| e.text.is_empty())
            .find(|w| *w != weg && self.entwuerfe.contains_key(&(ticket, *w)));
        self.schreiben = Some(Schreiben {
            ticket,
            nummer: self.offen.as_ref().map_or(String::new(), |o| o.ticket.nummer.clone()),
            weg,
            text,
            an: eingabe(t!("An"), &e.an, "name@firma.example", window, cx),
            cc: eingabe(t!("Kopie"), &e.cc, t!("Freiwillig"), window, cx),
            beilagen: e.beilagen,
            danach: e.danach,
            fragt: false,
            sendet: false,
            fehler: None,
            zurueck: cx.focus_handle().tab_stop(true),
        });
        // Die letzte Nachricht soll beim Schreiben zu sehen sein.
        if window.viewport_size().width < px(DETAILS_AB) {
            self.details_an = None;
        }
        if let Some(o) = &self.offen {
            o.rollen.scroll_to_bottom();
        }
        self.meldung = None;
        if let Some(w) = woanders {
            self.sagen(tf!("Dein anderer Text liegt noch bei „{}“.", w.name()), cx);
        }
        cx.notify();
    }

    /// Die Adresse des Kunden kommt erst mit den Details.
    pub(super) fn empfaenger_vorschlagen(&mut self, id: u64, mail: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(x) = self.schreiben.as_ref().filter(|x| x.ticket == id && x.an.read(cx).value().is_empty()) {
            if !x.an.focus_handle(cx).is_focused(window) {
                x.an.clone().update(cx, |e, cx| e.set_value(mail.to_string(), window, cx));
            }
        }
    }

    /// Schließt das Schreiben. Angefangenes bleibt beim Ticket liegen.
    pub(super) fn schreiben_zu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(x) = self.schreiben.as_mut().filter(|x| x.fragt) {
            x.fragt = false;
            x.text.clone().update(cx, |t, cx| t.focus(window, cx));
            return cx.notify();
        }
        self.entwurf_merken(cx);
        if let Some(x) = self.schreiben.take() {
            if self.entwuerfe.contains_key(&(x.ticket, x.weg)) && !x.sendet {
                self.sagen(t!("Der Entwurf bleibt bei diesem Ticket, bis du DeskPulse schließt."), cx);
            }
        }
        self.fokus.focus(window, cx);
        cx.notify();
    }

    fn verwerfen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Erst merken: So liegt genau das bereit, was gerade dasteht.
        self.entwurf_merken(cx);
        if let Some(x) = self.schreiben.take() {
            if let Some(e) = self.entwuerfe.remove(&(x.ticket, x.weg)) {
                self.verworfen(Verworfen::Antwort(x.ticket, x.weg, e), cx);
            }
        }
        self.fokus.focus(window, cx);
        cx.notify();
    }

    /// Prüft und schickt ab. Ist es für den Kunden sichtbar, kommt beim ersten Mal nur die Rückfrage.
    fn abschicken(&mut self, bestaetigt: bool, window: &mut Window, cx: &mut Context<Self>) {
        let betreff = self.offen.as_ref().map_or(String::new(), |o| o.ticket.titel.clone());
        let kann_mail = self.kann_mail();
        let liest = self.schreiben.as_ref().is_some_and(|x| self.liest.contains(&Ziel::Antwort(x.ticket, x.weg)));
        let Some(x) = self.schreiben.as_mut().filter(|x| !x.sendet) else { return };
        let lesen = |e: &Entity<InputState>| e.read(cx).value().trim().to_string();
        let (an, cc, text) = (lesen(&x.an), lesen(&x.cc), x.text.read(cx).value().trim().to_string());
        let klage = if text.is_empty() {
            Some(t!("Schreib erst etwas."))
        } else if liest {
            Some(t!(LIEST))
        } else if x.weg == Weg::Mail && !kann_mail {
            Some(t!("Diese Gruppe kann keine E-Mails senden."))
        } else if x.weg == Weg::Mail && zammad::empfaenger(&an).is_none() {
            Some(t!("Bei „An“ stimmt eine Adresse nicht."))
        } else if x.weg == Weg::Mail && !cc.is_empty() && zammad::empfaenger(&cc).is_none() {
            Some(t!("Bei „Kopie“ stimmt eine Adresse nicht."))
        } else {
            None
        };
        x.fehler = klage.map(Into::into);
        cx.notify();
        if klage.is_some() {
            x.fragt = false;
            return;
        }
        if x.weg.sichtbar() && !(bestaetigt && x.fragt) {
            x.fragt = true;
            // Eine festgehaltene Eingabetaste darf nichts abschicken.
            x.zurueck.clone().focus(window, cx);
            return;
        }
        (x.fragt, x.sendet) = (false, true);
        let b = Beitrag { weg: x.weg, text, an, cc, betreff, beilagen: x.beilagen.clone() };
        let danach = x.danach.map(|s| {
            let wartet = self.tisch.status.iter().any(|w| w.id == s && w.wartet());
            Aenderung::Status(s, wartet.then(|| zammad::morgen(jetzt())))
        });
        self.unterwegs.insert((x.ticket, x.weg));
        self.draht.holen(Auftrag::Schreiben(x.ticket, b, danach));
    }

    pub(super) fn geschrieben(
        &mut self,
        id: u64,
        weg: Weg,
        erg: Result<(), String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.unterwegs.remove(&(id, weg));
        let tastatur = self.tastatur_hier(window, cx);
        let hier = self.schreiben.as_mut().filter(|x| (x.ticket, x.weg, x.sendet) == (id, weg, true));
        match (erg, hier) {
            (Ok(()), hier) => {
                let da = hier.is_some();
                self.entwuerfe.remove(&(id, weg));
                self.sagen(if weg == Weg::Mail { t!("E-Mail an Zammad übergeben.") } else { t!("Gespeichert.") }, cx);
                if da {
                    self.schreiben = None;
                    if tastatur {
                        self.fokus.focus(window, cx);
                    }
                    if let Some(o) = &self.offen {
                        o.rollen.scroll_to_bottom();
                    }
                }
            }
            (Err(f), Some(x)) => {
                x.sendet = false;
                x.fehler = Some(f.into());
            }
            // Das Ticket ist nicht mehr offen, der Text liegt aber noch als Entwurf da.
            (Err(f), None) => {
                let nummer = self.entwuerfe.get(&(id, weg)).map_or(String::new(), |e| tf!(" in #{}", e.nummer));
                self.klagen(tf!("Nicht gesendet{nummer}: {f}"; nummer, f), cx);
            }
        }
        self.auffrischen();
    }

    /// Die Leitung ist neu, die Antwort auf das Letzte kommt nicht mehr an. Nichts darf darauf warten.
    pub(super) fn unterbrochen(&mut self) {
        let text = || Some(t!("Unklar, ob das noch angekommen ist. Sieh nach, bevor du es nochmal schickst.").into());
        self.laufen = 0;
        if let Some(x) = self.schreiben.as_mut().filter(|x| x.sendet) {
            self.unterwegs.remove(&(x.ticket, x.weg));
            (x.sendet, x.fehler) = (false, text());
        }
        if let Some(f) = self.formular.as_mut().filter(|f| f.sendet) {
            (f.sendet, f.fehler) = (false, text());
        }
        if let Some(e) = self.unterwegs.iter().next().and_then(|u| self.entwuerfe.get(u)) {
            let text = tf!("#{}: Unklar, ob das noch angekommen ist. Sieh nach, bevor du es nochmal schickst.", e.nummer);
            self.meldung = Some(Meldung { text: text.into(), fehler: true, datei: None });
        }
        self.unterwegs.clear();
        if let Some(o) = &mut self.offen {
            o.laeuft.clear();
        }
    }

    /// Nur Gruppen mit Absenderadresse können Mails senden.
    fn kann_mail(&self) -> bool {
        self.offen.as_ref().is_some_and(|o| self.tisch.gruppe(o.ticket.gruppe).is_some_and(|g| g.mail))
    }

    pub(super) fn baustein(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(x), Some(o), Some(b)) = (&self.schreiben, &self.offen, self.tisch.bausteine.get(i)) else { return };
        let kunde = o.mehr.as_ref().and_then(|m| m.kunde.as_ref());
        let neu = zammad::einsetzen(b, &o.ticket, kunde, &self.tisch.ich);
        x.text.clone().update(cx, |t, cx| {
            // An der Schreibmarke, und mit Strg+Z wieder weg.
            t.focus(window, cx);
            t.replace(neu, window, cx);
        });
    }

    fn anhaengen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let wahl = crate::draussen::waehlen(
            PathPromptOptions { files: true, directories: false, multiple: true, prompt: Some(t!("Anhängen").into()) },
            cx,
        );
        self.dateien_dazu(async move { wahl.await.unwrap_or_default() }, window, cx);
    }

    /// Kopierte Dateien und Bilder hängt Einfügen an.
    pub(super) fn einfuegen(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.formular.is_none() && self.schreiben.is_none() {
            return false;
        }
        match crate::datei::kopiert(cx) {
            Some(Kopiert::Dateien(d)) => self.dateien_dazu(async move { d }, window, cx),
            Some(Kopiert::Bild(b)) => {
                let fertig = cx.background_spawn(async move { crate::datei::bild_ablegen(&b, t!("Bild.png")) });
                self.dateien_dazu(async move { fertig.await.into_iter().collect() }, window, cx);
            }
            None => return false,
        }
        true
    }

    /// Dateien, die jemand hereinzieht.
    pub(super) fn fallen(&mut self, pfade: &[PathBuf], window: &mut Window, cx: &mut Context<Self>) {
        if self.formular.is_none() && self.schreiben.is_none() {
            return self.klagen(t!("Beginn erst eine Antwort oder ein Ticket, dann zieh die Datei hinein."), cx);
        }
        let pfade = pfade.to_vec();
        self.dateien_dazu(async move { pfade }, window, cx);
    }

    fn dateien_dazu(&mut self, pfade: impl Future<Output = Vec<PathBuf>> + 'static, window: &mut Window, cx: &mut Context<Self>) {
        // Ins Formular oder in die Antwort, je nachdem was offen war, als es losging.
        let ziel = match (&self.formular, &self.schreiben) {
            (Some(f), _) => Ziel::Formular(f.text.entity_id()),
            (_, Some(x)) => Ziel::Antwort(x.ticket, x.weg),
            _ => return,
        };
        cx.spawn_in(window, async move |this, cx| {
            let pfade = pfade.await;
            if pfade.is_empty() {
                return;
            }
            let namen = pfade.iter().filter_map(|p| p.file_name()).map(|n| n.to_string_lossy()).collect::<Vec<_>>().join(", ");
            let schon = this.update(cx, |this, cx| {
                this.liest.push(ziel);
                cx.notify();
                this.beilagen(ziel).map_or(0, |b| b.iter().map(|b| b.daten.len()).sum())
            });
            let Ok(schon) = schon else { return };
            let neu = cx.background_spawn(async move { einlesen(pfade, schon) }).await;
            let _ = this.update_in(cx, |this, _, cx| {
                if let Some(i) = this.liest.iter().position(|z| *z == ziel) {
                    this.liest.remove(i);
                }
                match (neu, this.beilagen(ziel)) {
                    (Ok(neu), Some(b)) => b.extend(neu),
                    (Ok(_), None) => this.klagen(tf!("Nicht angehängt: {namen}. Die Antwort war schon zu."; namen), cx),
                    (Err(f), _) => this.klagen(f, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn beilagen(&mut self, ziel: Ziel) -> Option<&mut Vec<Beilage>> {
        match ziel {
            Ziel::Formular(id) => {
                let weg =
                    self.verworfen.as_mut().and_then(|v| if let Verworfen::Formular(f) = v { Some(&mut **f) } else { None });
                let alle = self.formular.iter_mut().chain(weg);
                alle.into_iter().find(|f| f.text.entity_id() == id && !f.sendet).map(|f| &mut f.beilagen)
            }
            Ziel::Antwort(ticket, weg) => match &mut self.schreiben {
                Some(x) if (x.ticket, x.weg) == (ticket, weg) => Some(&mut x.beilagen).filter(|_| !x.sendet),
                _ => self.entwuerfe.get_mut(&(ticket, weg)).map(|e| &mut e.beilagen),
            },
        }
    }

    fn beilagen_zeile(&self, l: &[Beilage], ziel: Ziel, s: Stil, cx: &mut Context<Self>) -> Option<Div> {
        if self.liest.contains(&ziel) {
            return Some(div().flex_none().child(satz("liest", t!("Eine Datei wird gelesen."), SCHRIFT_SECONDARY, s.soft)));
        }
        if l.is_empty() {
            return None;
        }
        Some(div().flex().flex_none().flex_wrap().gap(px(ABSTAND_S)).children(l.iter().enumerate().map(|(i, b)| {
            let name = b.name.clone();
            div()
                .flex()
                .max_w_full()
                .items_center()
                .gap(px(ABSTAND_S))
                .h(px(34.))
                .pl(px(8.))
                .rounded(px(ECKE_FIELD))
                .bg(s.ground)
                .when(s.kontrast, |d| d.border_1().border_color(s.ink))
                .child(dateischild(&b.name, s))
                .child(satz(("beilage", i), b.name.clone(), SCHRIFT_SECONDARY, s.ink).min_w_0().truncate())
                .child(div().flex_none().schrift(SCHRIFT_SMALL).text_color(s.soft).child(groesse(b.daten.len() as u64)))
                .child(
                    Button::new(("beilage-weg", i))
                        .tasten_bleiben()
                        .accessibility_label(tf!("{} entfernen", b.name))
                        .flex()
                        .flex_none()
                        .items_center()
                        .justify_center()
                        .size(px(30.))
                        .rounded(px(8.))
                        .text_color(s.soft)
                        .drueber(s, move |b| b.bg(s.hauch(0.24)))
                        .focus_visible(move |b| ring(b, s.ground, s.accent))
                        .child(kleinzeichen(zeichen::WEG, 10.))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(b) = this.beilagen(ziel).filter(|b| b.get(i).is_some_and(|b| b.name == name)) {
                                b.remove(i);
                            }
                            cx.notify();
                        })),
                )
        })))
    }

    fn textflaeche(t: &Entity<TextareaState>, hoch: f32, s: Stil, window: &Window, cx: &App) -> Div {
        let aktiv = t.focus_handle(cx).is_focused(window);
        div()
            .flex_none()
            .h(px(hoch))
            .p(px(ABSTAND_M))
            .rounded(px(ECKE_FIELD))
            .bg(s.ground)
            .when(s.kontrast, |d| d.border_1().border_color(s.ink))
            .when(aktiv, |d| d.shadow(ringschatten(s.surface, s.accent)))
            .schrift(SCHRIFT_BODY)
            .child(div().size_full().child(Textarea::new(t)))
    }

    /// Auswahl als Reihe, höchstens eins ist an.
    fn wegreiter(
        id: &'static str,
        l: &'static [(Weg, &'static str)],
        jetzt: Weg,
        s: Stil,
        cx: &mut Context<Self>,
        tun: fn(&mut Self, Weg, &mut Window, &mut Context<Self>),
    ) -> Stateful<Div> {
        div().id(id).role(Role::RadioGroup).aria_label(t!("Art")).flex().flex_wrap().gap(px(2.)).children(l.iter().map(
            |(weg, name)| {
                let (weg, an) = (*weg, *weg == jetzt);
                Button::new((id, weg as usize))
                    .accessibility_label(t!(*name))
                    .role(Role::RadioButton)
                    .aria_selected(an)
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .h(px(32.))
                    .px(px(12.))
                    .rounded_full()
                    .schrift(Schrift { staerke: if an { 600. } else { 400. }, ..SCHRIFT_SECONDARY })
                    .text_color(if an && s.kontrast { s.on_solid } else { s.ink })
                    .when(an, |b| b.bg(if s.kontrast { s.solid } else { s.hauch(0.24) }))
                    .drueber(s, move |b| if an { b } else { b.bg(s.hauch(0.12)) })
                    .focus_visible(move |b| ring(b, s.surface, s.accent))
                    .child(kleinzeichen(wegzeichen(weg), 12.))
                    .child(t!(*name))
                    .on_click(cx.listener(move |this, _, window, cx| tun(this, weg, window, cx)))
            },
        ))
    }

    pub(super) fn schreibflaeche(
        &self,
        x: &Schreiben,
        o: &Offen,
        s: Stil,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        const WEGE: [(Weg, &str); 4] =
            [(Weg::Intern, "Intern"), (Weg::Mail, "E-Mail"), (Weg::Offen, "Öffentlich"), (Weg::Telefon, "Telefonat")];
        let intern = x.weg == Weg::Intern;
        let innen = innen_farbe(s);
        let an = x.an.read(cx).value().trim().to_string();
        let cc = x.cc.read(cx).value().trim().to_string();
        let sagt = match x.weg {
            Weg::Intern => t!("Nur für euch. Der Kunde sieht das nicht."),
            Weg::Mail => t!("Geht als E-Mail hinaus."),
            Weg::Offen => t!("Keine E-Mail, aber der Kunde kann es in Zammad lesen."),
            Weg::Telefon => t!("Der Kunde kann es in Zammad lesen."),
        };
        let karte = div()
            .id("schreiben")
            .role(Role::Group)
            .aria_label(x.weg.name())
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(ABSTAND_S))
            .mx(px(ABSTAND_M))
            .mb(px(ABSTAND_M))
            .max_w(px(820.))
            .max_h(relative(0.72))
            .overflow_y_scroll()
            .p(px(ABSTAND_L))
            .rounded(px(ECKE_ROW))
            .bg(s.surface)
            .when(s.kontrast, |d| d.border_1().border_color(s.ink));
        if x.sendet {
            return karte.child(satz("sendet", t!("Wird gesendet."), SCHRIFT_BODY, s.soft)).into_any_element();
        }
        if x.fragt {
            let (frage, ja) = match x.weg {
                Weg::Mail => {
                    let kopie = if cc.is_empty() { String::new() } else { tf!(", Kopie an {cc}"; cc) };
                    (tf!("Diese E-Mail geht an {an}{kopie}."; an, kopie), t!("An Kunden senden"))
                }
                _ => (t!("Der Kunde kann das danach in Zammad lesen.").into(), t!("Sichtbar speichern")),
            };
            let text = x.text.read(cx).value();
            let kurz: String = text.trim().chars().take(400).collect();
            let gekuerzt = kurz.len() < text.trim().len();
            return karte
                .child(ueberschrift(
                    "frage",
                    if x.weg == Weg::Mail { t!("E-Mail senden?") } else { t!("Für den Kunden sichtbar?") },
                    SCHRIFT_CARD_TITLE,
                    2,
                ))
                .child(satz("frage-text", frage, SCHRIFT_BODY, s.ink))
                .child(satz("frage-inhalt", format!("{kurz}{}", if gekuerzt { " …" } else { "" }), SCHRIFT_SECONDARY, s.soft))
                .when(!x.beilagen.is_empty(), |d| {
                    let namen = x.beilagen.iter().map(|b| b.name.as_str()).collect::<Vec<_>>().join(", ");
                    d.child(satz("frage-anhang", tf!("Mit Anhang: {namen}"; namen), SCHRIFT_SECONDARY, s.ink))
                })
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(ABSTAND_S))
                        .child(
                            knopf("frage-nein", t!("Zurück"), Art::Ruhig, cx)
                                .track_focus(&x.zurueck)
                                .on_click(cx.listener(|this, _, window, cx| this.schreiben_zu(window, cx))),
                        )
                        .child(
                            knopf("frage-ja", ja, Art::Voll, cx)
                                .on_click(cx.listener(|this, _, window, cx| this.abschicken(true, window, cx))),
                        ),
                )
                .into_any_element();
        }
        let zeile = |name: &'static str, e: &Entity<InputState>, cx: &App| {
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap(px(ABSTAND_M))
                .child(div().w(px(48.)).flex_none().schrift(SCHRIFT_SECONDARY).text_color(s.soft).child(name))
                .child(eingabefeld(e, window, cx).bg(s.ground).flex_1())
        };
        let ziel = Ziel::Antwort(x.ticket, x.weg);
        let danach = x
            .danach
            .and_then(|i| self.tisch.status.iter().find(|w| w.id == i))
            .map_or(t!("Bleibt").into(), |w| if w.wartet() { tf!("{} bis morgen 8 Uhr", w.deutsch()) } else { w.deutsch() });
        let ohne_mail = x.weg == Weg::Mail && !self.kann_mail();
        let hoch = if window.viewport_size().height < px(640.) { 76. } else { 120. };
        karte
            // Das Textfeld kennt Strg+Eingabe selbst, darum vor ihm nachsehen.
            .capture_key_down(cx.listener(|this, e: &KeyDownEvent, window, cx| {
                if e.keystroke.modifiers.control && e.keystroke.key == "enter" {
                    this.abschicken(false, window, cx);
                    cx.stop_propagation();
                }
            }))
            .child(Self::wegreiter("weg", &WEGE, x.weg, s, cx, |this, weg, window, cx| this.schreiben_beginnen(weg, window, cx)))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(6.))
                    .px(px(ABSTAND_M))
                    .py(px(6.))
                    .rounded(px(ECKE_FIELD))
                    .when(intern && !s.kontrast, |d| d.bg(innen.opacity(0.18)))
                    .child(kleinzeichen(wegzeichen(x.weg), 13.).text_color(if intern { innen } else { s.soft }))
                    .child(satz(
                        "weg-text",
                        sagt,
                        Schrift { staerke: if intern { 600. } else { 400. }, ..SCHRIFT_SECONDARY },
                        if intern { innen } else { s.soft },
                    )),
            )
            .when(ohne_mail, |d| {
                d.child(satz(
                    "ohne-mail",
                    t!("Die Gruppe dieses Tickets hat in Zammad keine Absenderadresse. Darum kann sie keine E-Mails senden."),
                    SCHRIFT_SECONDARY,
                    s.alert,
                ))
            })
            .when(x.weg == Weg::Mail && !ohne_mail, |d| {
                d.child(zeile(t!("An"), &x.an, cx)).child(zeile(t!("Kopie"), &x.cc, cx)).child(satz(
                    "betreff",
                    tf!("Betreff: {}", o.ticket.titel),
                    SCHRIFT_SMALL,
                    s.soft,
                ))
            })
            .child(Self::textflaeche(&x.text, hoch, s, window, cx))
            .children(self.beilagen_zeile(&x.beilagen, ziel, s, cx))
            .children(x.fehler.clone().map(|f| satz("schreibfehler", f, SCHRIFT_SECONDARY, s.alert)))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .flex_wrap()
                    .items_center()
                    .gap(px(ABSTAND_S))
                    .child(
                        band_knopf("anhaengen", zeichen::ANHANG, t!("Anhängen"), "", false, cx)
                            .on_click(cx.listener(|this, _, window, cx| this.anhaengen(window, cx))),
                    )
                    .when(!self.tisch.bausteine.is_empty(), |d| {
                        d.child(band_knopf("bausteine", zeichen::SPRECHEN, t!("Textbausteine"), "", false, cx).on_click(
                            Self::klick_menue(
                                |this| {
                                    let l = this.tisch.bausteine.iter().enumerate();
                                    l.map(|(i, b)| Punkt::neu(zeichen::LEER, b.name.clone(), "", Machen::Baustein(i))).collect()
                                },
                                cx,
                            ),
                        ))
                    })
                    .child(self.waehler(
                        "danach",
                        t!("Status danach"),
                        danach,
                        false,
                        |this| {
                            let an = this.schreiben.as_ref().and_then(|x| x.danach);
                            let da = this.offen.as_ref().map_or(0, |o| o.ticket.status);
                            let mut l = vec![Punkt::neu(haken(an.is_none()), t!("Bleibt"), "", Machen::Danach(None))];
                            l.extend(this.tisch.waehlbar(0).filter(|w| w.id != da).map(|w| {
                                let taste = if w.wartet() { t!("bis morgen 8 Uhr") } else { "" };
                                Punkt::neu(haken(an == Some(w.id)), w.deutsch(), taste, Machen::Danach(Some(w.id)))
                            }));
                            l
                        },
                        cx,
                    ))
                    .child(
                        div()
                            .flex()
                            .flex_none()
                            .ml_auto()
                            .gap(px(ABSTAND_S))
                            .child(
                                knopf("verwerfen", t!("Verwerfen"), Art::Ruhig, cx)
                                    .on_click(cx.listener(|this, _, window, cx| this.verwerfen(window, cx))),
                            )
                            .child(
                                knopf("senden", if intern { t!("Notiz speichern") } else { t!("Weiter") }, Art::Voll, cx)
                                    .aria_keyshortcuts(t!("Control+Enter"))
                                    .on_click(cx.listener(|this, _, window, cx| this.abschicken(false, window, cx))),
                            ),
                    ),
            )
            .into_any_element()
    }

    // Neues Ticket

    /// `abspalten` ist der Text, aus dem das neue Ticket entsteht, und ob er intern ist.
    pub(super) fn formular_auf(&mut self, abspalten: Option<(String, bool)>, window: &mut Window, cx: &mut Context<Self>) {
        if self.formular.is_some() {
            return self.fokus_hier(None, cx).focus(window, cx);
        }
        self.entwurf_merken(cx);
        (self.schreiben, self.ansichten_kurz) = (None, false);
        if abspalten.is_none()
            && let Some(f) = self.liegt.pop()
        {
            // Beim Nachsehen in einem anderen Ticket liegen geblieben.
            (self.formular, self.meldung, self.glocken_an) = (Some(f), None, false);
            self.fokus_hier(None, cx).focus(window, cx);
            return cx.notify();
        }
        let alt = self.offen.as_ref().filter(|_| abspalten.is_some());
        let text = textfeld(t!("Beschreibung"), abspalten.as_ref().map_or("", |(t, _)| t), t!("Was ist passiert?"), window, cx);
        let titel = eingabe(t!("Titel"), alt.map_or("", |o| &o.ticket.titel), t!("Kurz, worum es geht"), window, cx);
        let suche = eingabe(t!("Kunde"), "", t!("Name oder E-Mail"), window, cx);
        let tags = eingabe(t!("Tags"), "", t!("Mit Komma getrennt"), window, cx);
        let abo = cx.subscribe_in(&suche, window, |this, e, ereignis, window, cx| {
            if let InputEvent::Change = ereignis {
                let wort = e.read(cx).value().trim().to_string();
                this.kunde_suchen(wort, window, cx);
            }
        });
        let kunde = alt.and_then(|o| o.mehr.as_ref()?.kunde.clone());
        if kunde.is_some() { &titel } else { &suche }.clone().update(cx, |e, cx| e.focus(window, cx));
        let mut f = Formular {
            suche,
            wort: String::new(),
            treffer: vec![],
            kunde,
            titel,
            text,
            // Was intern war, bleibt es auch im neuen Ticket.
            weg: match abspalten {
                Some((_, true)) => Weg::Intern,
                Some(_) => Weg::Offen,
                None => Weg::Telefon,
            },
            gruppe: alt.map_or(0, |o| o.ticket.gruppe),
            prio: alt.map_or(0, |o| o.ticket.prio),
            besitzer: 0,
            tags,
            beilagen: vec![],
            fragt: false,
            zurueck: cx.focus_handle().tab_stop(true),
            aus: alt.map(|o| o.ticket.nummer.clone()),
            sendet: false,
            fehler: None,
            _abo: abo,
            _warten: Task::ready(()),
        };
        f.vorgaben(&self.tisch);
        (self.formular, self.meldung) = (Some(f), None);
        cx.notify();
    }

    pub(super) fn formular_setzen(&mut self, f: impl FnOnce(&mut Formular)) {
        if let Some(x) = &mut self.formular {
            f(x);
        }
    }

    pub(super) fn formular_zu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Während es unterwegs ist, bleibt es stehen, sonst wäre der Text bei einem Fehler weg.
        if self.formular.as_ref().is_some_and(|f| f.sendet) {
            return;
        }
        if let Some(f) = self.formular.take() {
            if f.angefangen(cx) {
                self.verworfen(Verworfen::Formular(Box::new(f)), cx);
            }
        }
        self.fokus.focus(window, cx);
        cx.notify();
    }

    /// Wer nur kurz woanders nachsieht, findet das neue Ticket danach unter „Neues Ticket“ wieder.
    pub(super) fn formular_weglegen(&mut self, cx: &mut Context<Self>) {
        let Some(mut f) = self.formular.take_if(|f| !f.sendet) else { return };
        f.fragt = false;
        if f.angefangen(cx) {
            // Liegt da schon eins, kommt es unter „Neues Ticket“ danach wieder.
            self.liegt.push(f);
        }
        cx.notify();
    }

    /// Ob die Tastatur bei den Tickets ist und nicht in einem anderen Bereich oder im Suchfeld.
    fn tastatur_hier(&self, window: &Window, cx: &App) -> bool {
        let Some(f) = window.focused(cx) else { return true };
        let antwort = self
            .schreiben
            .iter()
            .flat_map(|x| [x.text.focus_handle(cx), x.an.focus_handle(cx), x.cc.focus_handle(cx), x.zurueck.clone()]);
        let formular = self.formular.iter().flat_map(|x| [x.text.focus_handle(cx), x.titel.focus_handle(cx), x.zurueck.clone()]);
        f == self.fokus || antwort.chain(formular).any(|h| h == f)
    }

    fn kunde_suchen(&mut self, wort: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(f) = &mut self.formular else { return };
        if f.wort == wort {
            return;
        }
        (f.wort, f._warten) = (wort.clone(), Task::ready(()));
        if wort.chars().count() < 2 {
            f.treffer.clear();
        } else {
            f._warten = cx.spawn_in(window, async move |this, cx| {
                cx.background_executor().timer(TIPPEN).await;
                let _ = this.update_in(cx, |this, _, _| this.draht.holen(Auftrag::Leute(wort)));
            });
        }
        cx.notify();
    }

    pub(super) fn leute_da(&mut self, wort: &str, erg: Result<Vec<Person>, String>, cx: &mut Context<Self>) {
        let Some(f) = self.formular.as_mut().filter(|f| f.wort == wort) else { return };
        match erg {
            Ok(l) => f.treffer = l,
            Err(e) => f.fehler = Some(e.into()),
        }
        cx.notify();
    }

    /// Was der virtuelle Nutzer hier gezielt tut. Nur, wofür gerade auch ein Knopf dasteht.
    pub fn griff(&mut self, n: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(f) = &self.formular {
            if !f.fragt && !f.sendet {
                let (suche, titel, text) = (f.suche.clone(), f.titel.clone(), f.text.clone());
                suche.update(cx, |e, cx| e.set_value("jana@firma.example", window, cx));
                titel.update(cx, |e, cx| e.set_value("Drucker druckt nicht", window, cx));
                text.update(cx, |e, cx| e.set_value("Seit heute früh.", window, cx));
            }
            return self.anlegen(f.fragt, window, cx);
        }
        if let Some(x) = &self.schreiben {
            if !x.fragt && !x.sendet {
                x.text.clone().update(cx, |e, cx| e.set_value("Danke, schau ich mir an.", window, cx));
            }
            return self.abschicken(x.fragt, window, cx);
        }
        if self.im_blatt_suchen(n, window, cx) {
            return;
        }
        let Some(o) = &self.offen else {
            return match self.liste.get(n % self.liste.len().max(1)).map(|t| t.id) {
                Some(id) => self.oeffnen(id, window, cx),
                None => self.machen(Machen::Neu, window, cx),
            };
        };
        if matches!(o.blatt, Some(ticket::Blatt::Titel(_) | ticket::Blatt::Zeit(..) | ticket::Blatt::Warten { .. })) {
            return self.blatt_fertig(window, cx);
        }
        let datei = o.erste_datei();
        let m = match (n % 14, datei) {
            (i @ 0..=3, _) => Machen::Schreiben(Weg::ALLE[i]),
            (4 | 5, Some((a, d))) => Machen::DateiOeffnen(a, d),
            (4..=6, _) => Machen::Neu,
            (7, _) => Machen::Titel,
            (8, _) => Machen::Zeit,
            (9, _) => Machen::Zusammen,
            (10, _) => Machen::Verknuepfen,
            (11, _) => Machen::Verlauf,
            (12, _) => Machen::Kunde,
            _ => match self.tisch.status.get(n % self.tisch.status.len().max(1)) {
                Some(s) => Machen::Status(o.ticket.id, s.id),
                None => return,
            },
        };
        self.machen(m, window, cx);
    }

    fn anlegen(&mut self, bestaetigt: bool, window: &mut Window, cx: &mut Context<Self>) {
        let liest = self.formular.as_ref().is_some_and(|f| self.liest.contains(&Ziel::Formular(f.text.entity_id())));
        let Some(f) = self.formular.as_mut().filter(|f| !f.sendet) else { return };
        let lesen = |e: &Entity<InputState>| e.read(cx).value().trim().to_string();
        let (mail, titel, tags) = (lesen(&f.suche), lesen(&f.titel), lesen(&f.tags));
        let text = f.text.read(cx).value().trim().to_string();
        let kunde = match &f.kunde {
            Some(k) => Some(Kunde::Bekannt(k.id)),
            None => zammad::mail_ok(&mail).then_some(Kunde::Mail(mail)),
        };
        let klage = if kunde.is_none() {
            Some(t!("Wähl einen Kunden aus oder gib seine Mailadresse ein."))
        } else if titel.is_empty() {
            Some(t!("Der Titel fehlt."))
        } else if text.is_empty() {
            Some(t!("Die Beschreibung fehlt."))
        } else if f.gruppe == 0 {
            Some(t!("Du darfst in keiner Gruppe Tickets anlegen."))
        } else if liest {
            Some(t!(LIEST))
        } else {
            None
        };
        f.fehler = klage.map(Into::into);
        cx.notify();
        let (Some(kunde), None) = (kunde, klage) else { return f.fragt = false };
        if f.weg.sichtbar() && !(bestaetigt && f.fragt) {
            f.fragt = true;
            // Eine festgehaltene Eingabetaste darf nichts anlegen.
            f.zurueck.clone().focus(window, cx);
            return;
        }
        (f.fragt, f.sendet) = (false, true);
        self.fokus.focus(window, cx);
        let beitrag = Beitrag {
            weg: f.weg,
            text,
            an: String::new(),
            cc: String::new(),
            betreff: String::new(),
            beilagen: f.beilagen.clone(),
        };
        let neu = NeuesTicket { titel, kunde, gruppe: f.gruppe, prio: f.prio, besitzer: f.besitzer, tags, beitrag };
        self.draht.holen(Auftrag::Anlegen(neu, f.aus.clone()));
    }

    pub(super) fn angelegt(
        &mut self,
        erg: Result<(Ticket, Option<String>), String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let tastatur = self.tastatur_hier(window, cx);
        match erg {
            Ok((t, hinweis)) => {
                self.formular = None;
                let id = t.id;
                self.liste.insert(0, t);
                self.geaendert();
                self.oeffnen(id, window, cx);
                match hinweis {
                    Some(h) => self.klagen(h, cx),
                    None => self.sagen(t!("Ticket angelegt."), cx),
                }
                if tastatur {
                    self.fokus.focus(window, cx);
                }
                self.auffrischen();
            }
            Err(f) => match &mut self.formular {
                Some(x) => (x.sendet, x.fehler) = (false, Some(f.into())),
                None => self.klagen(f, cx),
            },
        }
    }

    pub(super) fn formular_flaeche(&self, f: &Formular, s: Stil, window: &Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let sagt = match f.weg {
            Weg::Intern => t!("Der Kunde sieht diese Beschreibung nicht."),
            _ => t!("Der Kunde kann das lesen. Je nach Einstellung schickt ihm Zammad dazu von selbst eine Mail."),
        };
        let frage = match &f.kunde {
            Some(k) if f.weg.sichtbar() => tf!("Kunde: {}. {sagt}", k.name; sagt),
            _ => sagt.to_string(),
        };
        let titel = f.aus.as_ref().map_or(t!("Neues Ticket").into(), |n| tf!("Neues Ticket aus #{n}"; n));
        let neu = f.treffer.is_empty() && zammad::mail_ok(&f.wort);
        div()
            .id("formular")
            .role(Role::Form)
            .aria_label(titel.clone())
            .on_key_down(cx.listener(|this, e: &KeyDownEvent, window, cx| {
                if e.keystroke.modifiers.control && e.keystroke.key == "enter" && !e.is_held {
                    this.anlegen(false, window, cx);
                    cx.stop_propagation();
                }
            }))
            .size_full()
            .overflow_y_scroll()
            .px(px(ABSTAND_XL))
            .pt(px(ABSTAND_S))
            .pb(px(ABSTAND_L))
            .child(
                div()
                    .max_w(px(720.))
                    .flex()
                    .flex_col()
                    .gap(px(ABSTAND_M))
                    .child(
                        div()
                            .flex()
                            .flex_none()
                            .flex_wrap()
                            .items_center()
                            .gap(px(ABSTAND_S))
                            .child(ueberschrift("formular-titel", titel, SCHRIFT_SECTION, 1).flex_1())
                            .when(!f.sendet && !f.fragt, |d| {
                                d.child(
                                    knopf("formular-zu", t!("Verwerfen"), Art::Ruhig, cx)
                                        .on_click(cx.listener(|this, _, window, cx| this.formular_zu(window, cx))),
                                )
                                .child(
                                    knopf("anlegen", if f.weg.sichtbar() { t!("Weiter") } else { t!("Anlegen") }, Art::Voll, cx)
                                        .on_click(cx.listener(|this, _, window, cx| this.anlegen(false, window, cx))),
                                )
                            }),
                    )
                    .when(f.fragt, |d| {
                        d.child(satz("formular-frage", frage, SCHRIFT_BODY, s.ink)).child(
                            div()
                                .flex()
                                .gap(px(ABSTAND_S))
                                .child(knopf("formular-nein", t!("Zurück"), Art::Ruhig, cx).track_focus(&f.zurueck).on_click(
                                    cx.listener(|this, _, window, cx| {
                                        this.formular_setzen(|f| f.fragt = false);
                                        this.fokus_hier(None, cx).focus(window, cx);
                                        cx.notify();
                                    }),
                                ))
                                .child(
                                    knopf("formular-ja", t!("Sichtbar anlegen"), Art::Voll, cx)
                                        .on_click(cx.listener(|this, _, window, cx| this.anlegen(true, window, cx))),
                                ),
                        )
                    })
                    .when(f.sendet, |d| d.child(satz("legt-an", t!("Wird angelegt."), SCHRIFT_BODY, s.soft)))
                    .children(f.fehler.clone().map(|f| satz("formularfehler", f, SCHRIFT_SECONDARY, s.alert)))
                    .when(!f.sendet, |d| self.formular_felder(d, f, neu, sagt, s, window, cx)),
            )
    }

    /// Beim Anlegen sind sie weg, sonst tippt jemand in etwas, das schon unterwegs ist.
    #[allow(clippy::too_many_arguments)]
    fn formular_felder(
        &self,
        d: Div,
        f: &Formular,
        neu: bool,
        sagt: &'static str,
        s: Stil,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        const WEGE: [(Weg, &str); 3] =
            [(Weg::Telefon, "Anruf vom Kunden"), (Weg::Offen, "Öffentliche Notiz"), (Weg::Intern, "Interne Notiz")];
        let reihe = || div().flex().flex_none().flex_wrap().gap(px(ABSTAND_XS));
        d.map(|d| match &f.kunde {
            Some(k) => d.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(ABSTAND_M))
                    .p(px(ABSTAND_M))
                    .rounded(px(ECKE_FIELD))
                    .bg(s.surface)
                    .when(s.kontrast, |d| d.border_1().border_color(s.ink))
                    .child(kreis(&k.name, 36., s))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(satz("kunde", tf!("Kunde: {}", k.name), SCHRIFT_HEADLINE, s.ink))
                            .child(satz("kunde-mail", k.mail.clone(), SCHRIFT_SECONDARY, s.soft)),
                    )
                    .child(knopf("anderer", t!("Ändern"), Art::Ruhig, cx).on_click(cx.listener(|this, _, window, cx| {
                        if let Some(f) = &mut this.formular {
                            f.kunde = None;
                            f.suche.clone().update(cx, |e, cx| e.focus(window, cx));
                        }
                        cx.notify();
                    }))),
            ),
            None => d
                .child(feld(t!("Kunde"), &f.suche, window, cx))
                .children(f.treffer.iter().map(|p| {
                    let k = p.clone();
                    Button::new(("kunde-wahl", p.id))
                        .accessibility_label(format!("{}, {}", p.name, p.mail))
                        .flex()
                        .flex_none()
                        .items_center()
                        .gap(px(ABSTAND_M))
                        .h(px(44.))
                        .px(px(ABSTAND_S))
                        .rounded(px(ECKE_FIELD))
                        .drueber(s, move |b| b.bg(s.hauch(0.12)))
                        .focus_visible(move |b| ring(b, s.ground, s.accent))
                        .child(kreis(&p.name, 30., s))
                        .child(div().schrift(SCHRIFT_BODY).text_color(s.ink).child(p.name.clone()))
                        .child(div().min_w_0().truncate().schrift(SCHRIFT_SECONDARY).text_color(s.soft).child(p.mail.clone()))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            if let Some(f) = &mut this.formular {
                                f.kunde = Some(k.clone());
                                f.titel.clone().update(cx, |e, cx| e.focus(window, cx));
                            }
                            cx.notify();
                        }))
                }))
                .when(neu, |d| d.child(satz("kunde-neu", t!("Zammad legt diesen Kunden neu an."), SCHRIFT_SMALL, s.soft))),
        })
        .child(feld(t!("Titel"), &f.titel, window, cx))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(ABSTAND_XS))
                .child(div().schrift(SCHRIFT_SMALL).text_color(s.soft).child(t!("Beschreibung")))
                .child(Self::textflaeche(&f.text, 170., s, window, cx).bg(s.surface)),
        )
        .child(Self::wegreiter("formular-weg", &WEGE, f.weg, s, cx, |this, weg, _, cx| {
            this.formular_setzen(|f| (f.weg, f.fragt) = (weg, false));
            cx.notify();
        }))
        .child(satz("formular-weg-text", sagt, SCHRIFT_SECONDARY, s.soft))
        .child(
            reihe()
                .when(self.tisch.gruppen.len() > 1, |d| {
                    d.child(
                        self.waehler(
                            "f-gruppe",
                            t!("Gruppe"),
                            self.tisch.gruppe(f.gruppe).map_or(String::new(), |g| g.deutsch()),
                            false,
                            |this| {
                                let an = this.formular.as_ref().map_or(0, |f| f.gruppe);
                                let l = this.tisch.gruppen.iter();
                                l.map(|w| Punkt::neu(haken(w.id == an), w.deutsch(), "", Machen::FormGruppe(w.id))).collect()
                            },
                            cx,
                        )
                        .bg(s.surface),
                    )
                })
                .child(
                    self.waehler(
                        "f-prio",
                        t!("Priorität"),
                        self.tisch.prio_name(f.prio),
                        false,
                        |this| {
                            let an = this.formular.as_ref().map_or(0, |f| f.prio);
                            let l = this.tisch.prios.iter();
                            l.map(|w| Punkt::neu(haken(w.id == an), w.deutsch(), "", Machen::FormPrio(w.id))).collect()
                        },
                        cx,
                    )
                    .bg(s.surface),
                )
                .child(
                    self.waehler(
                        "f-wer",
                        t!("Bearbeiter"),
                        self.tisch.besitzer(f.besitzer),
                        false,
                        |this| {
                            let an = this.formular.as_ref().map_or(0, |f| f.besitzer);
                            this.leute_punkte(an, |id, _| Machen::FormBesitzer(id))
                        },
                        cx,
                    )
                    .bg(s.surface),
                ),
        )
        .child(feld(t!("Tags"), &f.tags, window, cx))
        .children(self.beilagen_zeile(&f.beilagen, Ziel::Formular(f.text.entity_id()), s, cx))
        .child(
            div().flex().child(
                band_knopf("f-anhaengen", zeichen::ANHANG, t!("Anhängen"), "", true, cx)
                    .on_click(cx.listener(|this, _, window, cx| this.anhaengen(window, cx))),
            ),
        )
    }
}

fn wegzeichen(weg: Weg) -> &'static str {
    match weg {
        Weg::Intern => zeichen::SCHLOSS,
        Weg::Mail => zeichen::EINGANG,
        Weg::Offen => zeichen::SPRECHEN,
        Weg::Telefon => zeichen::TELEFON,
    }
}

#[cfg(test)]
mod tests {
    use super::einlesen;

    #[test]
    fn beilagen_lesen() {
        let p = std::env::temp_dir().join(format!("deskpulse-beilage-{}.txt", std::process::id()));
        std::fs::write(&p, b"Hallo").unwrap();
        let b = einlesen(vec![p.clone()], 0).unwrap();
        assert_eq!((b.len(), b[0].daten.as_slice()), (1, &b"Hallo"[..]));
        assert!(einlesen(vec![p.clone()], 19_999_999).unwrap_err().contains("20 MB"));
        std::fs::remove_file(&p).unwrap();
        assert!(einlesen(vec![p], 0).is_err());
    }
}
