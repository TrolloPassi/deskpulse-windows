//! Termine und Räume.
//!
//! Wie in der iOS-App: Ein Raum ist belegt, wenn ein Termin ihn als Ort nennt.
//! So klappt es mit jedem gemeinsamen Kalender.

use crate::{
    datum::{Datum, Minute, TAG_ENDE},
    frei::Punkt,
};
use crate::{t, tf};
use std::collections::HashMap;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Termin {
    pub id: usize,
    pub titel: String,
    pub ort: String,
    pub kalender: usize,
    pub tag: Datum,
    pub von: Minute,
    pub bis: Minute,
    pub ganztags: bool,
    /// Wie der Server ihn nennt. Leer bei der Belegung eines Raums.
    pub schluessel: String,
    /// Der ganze Termin, auch wenn er über mehrere Tage geht und hier nur ein Stück davon steht.
    pub ganz: (Punkt, Punkt),
    /// Gehört zu einer Serie.
    pub serie: bool,
    /// Eine Einladung, die noch keine Antwort hat.
    pub offen: bool,
    /// So viele Minuten vorher erinnert der Kalender. Ohne gar nicht.
    pub erinnerung: Option<u32>,
}

#[derive(Clone, Debug)]
pub struct Kalender {
    pub name: String,
    pub an: bool,
    /// Wessen Kalender. Leer beim eigenen, alle anderen sind nur zum Ansehen.
    pub adresse: String,
    /// Selbst dazugeholt, lässt sich also auch wieder entfernen.
    pub von_hand: bool,
}

impl Kalender {
    pub fn eigener(name: impl Into<String>) -> Self {
        Self { name: name.into(), an: true, adresse: String::new(), von_hand: false }
    }

    /// Von einem Kollegen oder einem geteilten Postfach. Geteilte sind erst aus, sonst wird es voll.
    pub fn fremd(name: impl Into<String>, adresse: impl Into<String>, von_hand: bool) -> Self {
        Self { name: name.into(), an: von_hand, adresse: adresse.into(), von_hand }
    }
}

#[derive(Clone, Debug)]
pub struct Raum {
    pub name: String,
    pub info: String,
    /// Dorthin geht die Buchung.
    pub adresse: String,
    /// Ob seine Termine im eigenen Kalender mit dastehen.
    pub an: bool,
}

impl Raum {
    /// Der Name muss als ganzes Wort im Ort stehen: „Elbe" steht nicht in „Elbestraße".
    pub fn in_ort(&self, ort: &str) -> bool {
        let (name, ort) = (self.name.trim().to_lowercase(), ort.to_lowercase());
        let wort = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
        !name.is_empty()
            && ort
                .match_indices(&name)
                .any(|(i, _)| !wort(ort[..i].chars().next_back()) && !wort(ort[i + name.len()..].chars().next()))
    }
}

/// Ein Termin an seinem Platz: Was sich überschneidet, steht nebeneinander.
#[derive(Clone, Debug, PartialEq)]
pub struct Platz {
    pub id: usize,
    pub von: Minute,
    pub bis: Minute,
    pub spur: usize,
    pub spuren: usize,
}

impl Termin {
    pub fn spanne(&self) -> String {
        use crate::datum::uhr;
        if self.ganztags { t!("ganztägig").into() } else { tf!("{} bis {}", uhr(self.von), uhr(self.bis)) }
    }
}

/// Kein echter Kalender: So steht im Buch, wann der Server einen Raum belegt nennt.
pub const BELEGUNG: usize = usize::MAX;

/// Was über einen Raum an einem Tag bekannt ist. Nur bei `Bekannt` darf „frei" dastehen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Stand {
    Bekannt,
    Laedt,
    Unbekannt,
}

pub struct Buch {
    pub kalender: Vec<Kalender>,
    pub raeume: Vec<Raum>,
    /// Belegt ist ein Raum nur, wenn der Server es sagt. Sonst zählt der Ort im Termin.
    pub vom_server: bool,
    /// Je Raum und Monatsanfang, ob der Server etwas sagte.
    gefragt: HashMap<(usize, Datum), bool>,
    termine: Vec<Termin>,
    naechste: usize,
}

impl Buch {
    pub fn neu(kalender: Vec<Kalender>, raeume: Vec<Raum>, mut termine: Vec<Termin>) -> Self {
        for (i, t) in termine.iter_mut().enumerate() {
            t.id = i;
        }
        Self { kalender, raeume, vom_server: false, gefragt: HashMap::new(), naechste: termine.len(), termine }
    }

    /// Ein Kalender auf einem Server. Die Termine kommen monatsweise.
    pub fn vom_server(kalender: Vec<Kalender>, raeume: Vec<Raum>) -> Self {
        Self { vom_server: true, ..Self::neu(kalender, raeume, vec![]) }
    }

    fn ersetzen(&mut self, monat: Datum, weg: impl Fn(&Termin) -> bool, neue: Vec<Termin>) {
        // Wer gerade einen Termin zieht oder sein Menü offen hat, meint ihn auch nach dem Nachladen.
        let wer = |t: &Termin| (t.schluessel.clone(), t.kalender, t.tag);
        let mut alt = HashMap::new();
        self.termine.retain(|t| {
            let bleibt = t.tag.monatsanfang() != monat || !weg(t);
            if !bleibt && !t.schluessel.is_empty() {
                alt.insert(wer(t), t.id);
            }
            bleibt
        });
        for mut t in neue.into_iter().filter(|t| t.tag.monatsanfang() == monat) {
            t.id = alt.remove(&wer(&t)).unwrap_or(self.naechste);
            self.naechste += usize::from(t.id == self.naechste);
            self.termine.push(t);
        }
    }

    /// Alle eigenen Termine eines Monats, `monat` ist sein erster Tag.
    pub fn monat_setzen(&mut self, monat: Datum, neue: Vec<Termin>) {
        // Auf dem Server gehört nur der erste mir, die anderen kommen einzeln.
        let server = self.vom_server;
        self.ersetzen(monat, |t| if server { t.kalender == 0 } else { t.kalender != BELEGUNG }, neue);
    }

    fn fremder(&self, adresse: &str) -> Option<usize> {
        self.kalender.iter().position(|k| !adresse.is_empty() && k.adresse.eq_ignore_ascii_case(adresse))
    }

    /// Ein Monat aus dem Kalender eines anderen. Was man darin darf, sagt der Server erst beim Öffnen.
    pub fn fremd_setzen(&mut self, adresse: &str, monat: Datum, neue: Vec<Termin>) {
        let Some(k) = self.fremder(adresse) else { return };
        let neue = neue.into_iter().map(|t| Termin { kalender: k, offen: false, ..t }).collect();
        self.ersetzen(monat, |t| t.kalender == k, neue);
    }

    /// Kommt dazu, wenn er noch nicht da ist. War er nur aus, geht er an.
    pub fn kalender_dazu(&mut self, k: Kalender) {
        match self.fremder(&k.adresse) {
            Some(i) => {
                self.kalender[i].an = true;
                self.kalender[i].von_hand |= k.von_hand;
            }
            None => self.kalender.push(k),
        }
    }

    pub fn kalender_weg(&mut self, i: usize) {
        if i == 0 || i >= self.kalender.len() {
            return;
        }
        self.kalender.remove(i);
        self.termine.retain(|t| t.kalender != i);
        for t in self.termine.iter_mut().filter(|t| t.kalender != BELEGUNG && t.kalender > i) {
            t.kalender -= 1;
        }
    }

    /// Wer schon da ist, kommt nicht noch einmal.
    pub fn raum_dazu(&mut self, r: Raum) {
        if !self.raeume.iter().any(|x| x.name == r.name) {
            self.raeume.push(r);
        }
    }

    pub fn raum_weg(&mut self, i: usize) {
        if i >= self.raeume.len() {
            return;
        }
        let r = self.raeume.remove(i);
        self.termine.retain(|t| t.kalender != BELEGUNG || t.ort != r.name);
        // Die dahinter rücken auf.
        let neu = |n: usize| if n > i { n - 1 } else { n };
        self.gefragt = self.gefragt.drain().filter(|((n, _), _)| *n != i).map(|((n, m), g)| ((neu(n), m), g)).collect();
    }

    /// Mit einem Server nur, was im eigenen Kalender steht, auch wenn er ausgeschaltet ist.
    pub fn meine(&self, tag: Datum) -> Vec<&Termin> {
        if !self.vom_server {
            return self.eigene(tag);
        }
        let mut liste: Vec<&Termin> = self.termine.iter().filter(|t| t.tag == tag && t.kalender == 0).collect();
        liste.sort_by_key(|t| (!t.ganztags, t.von, t.bis, t.id));
        liste
    }

    pub fn nur_ansehen(&self, t: &Termin) -> bool {
        t.kalender == BELEGUNG || self.kalender.get(t.kalender).is_some_and(|k| !k.adresse.is_empty())
    }

    /// Wann der Raum in dem Monat belegt ist. `None`, wenn der Server es nicht sagt.
    pub fn belegung_setzen(&mut self, raum: usize, monat: Datum, zeiten: Option<Vec<Termin>>) {
        let Some(name) = self.raeume.get(raum).map(|r| r.name.clone()) else { return };
        self.gefragt.insert((raum, monat), zeiten.is_some());
        let neue = zeiten.unwrap_or_default().into_iter().map(|t| {
            let mein = self.termine.iter().find(|m| {
                m.kalender != BELEGUNG
                    && (!self.vom_server || m.kalender == 0)
                    && (m.tag, m.von, m.bis) == (t.tag, t.von, t.bis)
                    && self.raeume[raum].in_ort(&m.ort)
            });
            // Exchange ersetzt den Titel im Raum oft durch den Namen dessen, der gebucht hat.
            let titel = mein.map(|m| m.titel.clone()).unwrap_or(if t.titel.is_empty() { t!("Belegt").into() } else { t.titel });
            Termin { titel, ort: name.clone(), kalender: BELEGUNG, ..t }
        });
        let neue = neue.collect();
        self.ersetzen(monat, |t| t.kalender == BELEGUNG && t.ort == name, neue);
    }

    pub fn stand(&self, raum: usize, tag: Datum) -> Stand {
        match (self.vom_server, self.gefragt.get(&(raum, tag.monatsanfang()))) {
            (false, _) | (_, Some(true)) => Stand::Bekannt,
            (_, Some(false)) => Stand::Unbekannt,
            _ => Stand::Laedt,
        }
    }

    /// Vom Server zählt nur, was er selbst zum Raum sagt, nicht der Text im Ort.
    fn dort(&self, raum: &Raum, t: &Termin) -> bool {
        if self.vom_server { t.kalender == BELEGUNG && t.ort == raum.name } else { raum.in_ort(&t.ort) }
    }

    pub fn termin(&self, id: usize) -> Option<&Termin> {
        self.termine.iter().find(|t| t.id == id)
    }

    /// Der Raum, zu dem eine Belegung vom Server gehört.
    pub fn raum_von(&self, t: &Termin) -> Option<&Raum> {
        self.raeume.iter().find(|r| t.kalender == BELEGUNG && r.name == t.ort)
    }

    /// Was an dem Tag zu sehen ist: eigene Termine und die der eingeschalteten Räume.
    /// Den eigenen Termin im Raum gibt es nur einmal.
    pub fn am(&self, tag: Datum) -> Vec<&Termin> {
        let mut liste = self.eigene(tag);
        let raeume: Vec<&Termin> = self
            .termine
            .iter()
            .filter(|t| t.tag == tag && self.raum_von(t).is_some_and(|r| r.an))
            .filter(|t| {
                !liste.iter().filter(|m| !self.nur_ansehen(m)).any(|m| {
                    (m.von, m.bis) == (t.von, t.bis) && (m.titel == t.titel || self.raum_von(t).is_some_and(|r| r.in_ort(&m.ort)))
                })
            })
            .collect();
        liste.extend(raeume);
        liste.sort_by_key(|t| (!t.ganztags, t.von, t.bis, t.id));
        liste
    }

    /// Was an dem Tag in den eigenen eingeschalteten Kalendern steht. Ganztägiges zuerst.
    pub fn eigene(&self, tag: Datum) -> Vec<&Termin> {
        let an = |t: &Termin| t.kalender != BELEGUNG && self.kalender.get(t.kalender).is_none_or(|k| k.an);
        let mut liste: Vec<&Termin> = self.termine.iter().filter(|t| t.tag == tag && an(t)).collect();
        liste.sort_by_key(|t| (!t.ganztags, t.von, t.bis, t.id));
        liste
    }

    /// Was im Raum steht. Ausgeschaltete Kalender zählen mit, der Raum ist ja trotzdem belegt.
    pub fn im_raum(&self, raum: &Raum, tag: Datum) -> Vec<&Termin> {
        let mut liste: Vec<&Termin> = self.termine.iter().filter(|t| t.tag == tag && !t.ganztags && self.dort(raum, t)).collect();
        liste.sort_by_key(|t| t.von);
        liste
    }

    /// Bis wann der Raum heute ohne Pause belegt ist, wenn er es um `jetzt` ist.
    pub fn belegt_bis(&self, raum: &Raum, tag: Datum, jetzt: Minute) -> Option<Minute> {
        let mut ende = None;
        let mut dort: Vec<&Termin> = self.termine.iter().filter(|t| t.tag == tag && self.dort(raum, t)).collect();
        dort.sort_by_key(|t| t.von);
        for t in dort {
            if t.von <= ende.unwrap_or(jetzt) && t.bis > ende.unwrap_or(jetzt) {
                ende = Some(t.bis);
            }
        }
        ende
    }

    /// Was dem Raum in dieser Zeit im Weg steht. Hat `mein` Termin den Raum schon, steht er sich nicht selbst im Weg.
    pub fn belegt(&self, raum: &Raum, von: Punkt, bis: Punkt, mein: Option<&Termin>) -> Option<&Termin> {
        let eigen = |t: &Termin| {
            mein.is_some_and(|m| {
                let (a, b) = ((t.tag, t.von), (t.tag, t.bis));
                if t.kalender == BELEGUNG { m.ganz.0 <= a && b <= m.ganz.1 } else { t.schluessel == m.schluessel }
            })
        };
        self.termine.iter().find(|t| (t.tag, t.von) < bis && (t.tag, t.bis) > von && self.dort(raum, t) && !eigen(t))
    }
}

/// Verteilt überlappende Termine auf Spuren. Kurze werden mindestens eine halbe Stunde hoch gezeigt.
pub fn anordnen(termine: &[&Termin]) -> Vec<Platz> {
    let mut alle: Vec<Platz> = termine
        .iter()
        .filter(|t| !t.ganztags)
        .map(|t| Platz { id: t.id, von: t.von.min(TAG_ENDE - 30), bis: t.bis.max(t.von + 30).min(TAG_ENDE), spur: 0, spuren: 1 })
        .collect();
    alle.sort_by_key(|p| (p.von, p.bis));
    let mut erster = 0;
    while erster < alle.len() {
        let (mut enden, mut reicht, mut i) = (Vec::<Minute>::new(), alle[erster].bis, erster);
        while i < alle.len() && (i == erster || alle[i].von < reicht) {
            let spur = enden.iter().position(|&e| e <= alle[i].von).unwrap_or_else(|| {
                enden.push(0);
                enden.len() - 1
            });
            enden[spur] = alle[i].bis;
            alle[i].spur = spur;
            reicht = reicht.max(alle[i].bis);
            i += 1;
        }
        for p in &mut alle[erster..i] {
            p.spuren = enden.len();
        }
        erster = i;
    }
    alle
}

/// Passt der Termin zur Suche? Jedes Wort muss im Titel oder im Ort stehen.
pub fn passt(titel: &str, ort: &str, suche: &str) -> bool {
    let wo = format!("{titel} {ort}").to_lowercase();
    suche.to_lowercase().split_whitespace().all(|w| wo.contains(w))
}

/// Termine zum Drucken, je Tag oder Raum eine Überschrift.
pub fn zum_drucken(teile: &[(String, Vec<Termin>)]) -> String {
    let sicher = |t: &str| t.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    let mut aus = String::new();
    for (name, termine) in teile {
        aus += &format!(
            "<div style=\"break-inside:avoid\"><p style=\"margin:14px 0 4px;font-weight:600;border-bottom:1px solid #ccd2ea\">{}</p>",
            sicher(name)
        );
        if termine.is_empty() {
            aus += "<p style=\"margin:0\">Nichts eingetragen</p>";
        }
        aus += "<table style=\"border-collapse:collapse\">";
        for t in termine {
            let ort = if t.ort.is_empty() { String::new() } else { format!(" ({})", t.ort) };
            aus += &format!(
                "<tr><td style=\"width:130px;padding:2px 0;vertical-align:top\">{}</td><td style=\"padding:2px 0\">{}</td></tr>",
                t.spanne(),
                sicher(&(t.titel.clone() + &ort))
            );
        }
        aus += "</table></div>";
    }
    aus
}

#[cfg(test)]
mod tests {
    #[test]
    fn suchen_und_drucken() {
        assert!(passt("Planung Januar", "Elbe", "elbe plan") && !passt("Planung", "Elbe", "plan alster"));
        let t = Termin { titel: "A <b> & C".into(), ort: "Elbe".into(), von: 540, bis: 600, ..Termin::default() };
        let h = zum_drucken(&[("Montag".into(), vec![t]), ("Dienstag".into(), vec![])]);
        assert!(h.contains("A &lt;b&gt; &amp; C (Elbe)") && h.contains("Montag") && h.contains("Nichts eingetragen"));
    }

    use super::*;
    use crate::demo;

    fn t(titel: &str, ort: &str, von: Minute, bis: Minute) -> Termin {
        Termin {
            id: 0,
            titel: titel.into(),
            ort: ort.into(),
            kalender: 0,
            tag: demo::HEUTE,
            von,
            bis,
            ganz: ((demo::HEUTE, von), (demo::HEUTE, bis)),
            schluessel: titel.into(),
            ..Default::default()
        }
    }

    fn buch(termine: Vec<Termin>) -> Buch {
        let raum = |n: &str| Raum { name: n.into(), info: String::new(), adresse: String::new(), an: false };
        Buch::neu(vec![Kalender::eigener("Arbeit")], vec![raum("Elbe"), raum("Alster")], termine)
    }

    #[test]
    fn raum_nur_als_ganzes_wort() {
        let r = Raum { name: "Elbe".into(), info: String::new(), adresse: String::new(), an: false };
        assert!(r.in_ort("Raum ELBE, 2. Stock") && r.in_ort("Elbe"));
        assert!(!r.in_ort("Elbestraße 4") && !r.in_ort("Kelbe") && !r.in_ort(""));
        assert!(!Raum { name: " ".into(), info: String::new(), adresse: String::new(), an: false }.in_ort("Elbe "));
    }

    #[test]
    fn raum_ist_belegt() {
        let mut b = buch(vec![t("Runde", "Elbe", 600, 660)]);
        let h = demo::HEUTE;
        let elbe = b.raeume[0].clone();
        let f = |b: &Buch, von, bis, m: Option<&Termin>| b.belegt(&elbe, (h, von), (h, bis), m).is_some();
        assert!(f(&b, 630, 690, None) && !f(&b, 660, 690, None) && !f(&b, 540, 600, None));
        assert!(b.belegt(&b.raeume[1], (h, 630), (h, 690), None).is_none(), "ein anderer Raum");
        assert!(b.belegt(&elbe, (h + -1, 0), (h + 1, 0), None).is_some(), "mehrere Tage");
        assert!(b.belegt(&elbe, (h + 1, 0), (h + 2, 0), None).is_none());
        // Sich selbst steht ein Termin nicht im Weg.
        let ich = b.termin(0).unwrap().clone();
        assert!(!f(&b, 610, 690, Some(&ich)));
        // Ausgeschaltet ist er nicht zu sehen, belegt ist der Raum trotzdem.
        b.kalender[0].an = false;
        assert!(b.am(h).is_empty() && f(&b, 630, 690, None));
        assert_eq!(b.im_raum(&elbe, h).len(), 1);
        let voll = buch(vec![t("C", "Elbe", 660, 720), t("A", "Elbe", 540, 600), t("B", "Elbe", 600, 640)]);
        assert_eq!([500, 570, 640, 660].map(|m| voll.belegt_bis(&elbe, h, m)), [None, Some(640), None, Some(720)]);
        // Vom Server kommt die eigene Buchung noch einmal, ohne Kennung.
        let mut b = Buch::vom_server(vec![], vec![elbe.clone()]);
        b.belegung_setzen(0, h.monatsanfang(), Some(vec![t("", "", 600, 660), t("", "", 700, 720)]));
        assert!(f(&b, 610, 690, None) && !f(&b, 610, 690, Some(&ich)) && f(&b, 610, 710, Some(&ich)));
    }

    #[test]
    fn ueberschneidungen_stehen_nebeneinander() {
        let (a, mut b, mut c, mut d) = (t("a", "", 600, 720), t("b", "", 630, 660), t("c", "", 660, 700), t("d", "", 800, 805));
        (b.id, c.id, d.id) = (1, 2, 3);
        let p = anordnen(&[&a, &b, &c, &d]);
        assert_eq!(p.iter().map(|p| (p.id, p.spur, p.spuren)).collect::<Vec<_>>(), [(0, 0, 2), (1, 1, 2), (2, 1, 2), (3, 0, 1)]);
        assert_eq!(p[3].bis, 830);
        assert_eq!(anordnen(&[&t("spät", "", 1439, 1440)])[0].von, 1410);
    }

    #[test]
    fn belegung_vom_server() {
        let raum = |n: &str| Raum { name: n.into(), info: String::new(), adresse: String::new(), an: false };
        let mut b = Buch::vom_server(vec![], vec![raum("Elbe"), raum("Elbe groß")]);
        let monat = demo::HEUTE.monatsanfang();
        assert_eq!(b.stand(0, demo::HEUTE), Stand::Laedt);
        b.monat_setzen(monat, vec![t("Runde", "Elbe groß", 600, 660)]);
        let fremd = || Some(vec![t("", "", 600, 660), t("", "", 700, 720)]);
        b.belegung_setzen(1, monat, fremd());
        b.belegung_setzen(1, monat, fremd());
        b.belegung_setzen(0, monat, None);
        assert_eq!((b.stand(0, demo::HEUTE), b.stand(1, demo::HEUTE)), (Stand::Unbekannt, Stand::Bekannt));
        assert_eq!(b.stand(1, monat + 40), Stand::Laedt);
        let titel: Vec<_> = b.im_raum(&raum("Elbe groß"), demo::HEUTE).iter().map(|t| t.titel.clone()).collect();
        assert_eq!(titel, ["Runde", "Belegt"]);
        // „Elbe" steckt im Namen des anderen Raums, belegt ist er deshalb nicht.
        assert!(b.im_raum(&raum("Elbe"), demo::HEUTE).is_empty());
        assert_eq!(b.am(demo::HEUTE).len(), 1, "fremde Belegung steht nicht im eigenen Kalender");
        // Eingeschaltet steht die fremde Buchung dabei, die eigene nicht doppelt.
        b.raeume[1].an = true;
        b.belegung_setzen(1, monat, Some(vec![t("Weber", "", 600, 660), t("Köhler", "", 700, 720)]));
        assert_eq!(b.am(demo::HEUTE).iter().map(|t| t.titel.as_str()).collect::<Vec<_>>(), ["Runde", "Köhler"]);
        assert_eq!(b.eigene(demo::HEUTE).len(), 1);
        b.raeume[1].an = false;
        b.monat_setzen(monat, vec![]);
        assert!(b.am(demo::HEUTE).is_empty());
        assert_eq!(b.im_raum(&raum("Elbe groß"), demo::HEUTE).len(), 2);
        // Geht einer weg, bleibt vom nächsten alles bekannt.
        b.raum_weg(0);
        assert_eq!((b.raeume.len(), b.stand(0, demo::HEUTE)), (1, Stand::Bekannt));
        assert_eq!(b.im_raum(&raum("Elbe groß"), demo::HEUTE).len(), 2);
        b.raum_dazu(raum("Elbe groß"));
        b.raum_dazu(raum("Alster"));
        assert_eq!((b.raeume.len(), b.stand(1, demo::HEUTE)), (2, Stand::Laedt));
        b.raum_weg(0);
        assert!(b.im_raum(&raum("Elbe groß"), demo::HEUTE).is_empty());
    }

    #[test]
    fn fremde_kalender_nur_zum_ansehen() {
        let d = Datum::neu(2026, 12, 24).unwrap();
        let m = d.monatsanfang();
        let t =
            |titel: &str| Termin { titel: titel.into(), schluessel: "x".into(), tag: d, von: 540, bis: 600, ..Termin::default() };
        let mut b = Buch::vom_server(vec![Kalender::eigener("Ich")], vec![]);
        for a in ["a@b.c", "d@b.c", "A@b.c"] {
            b.kalender_dazu(Kalender::fremd(a, a, true));
        }
        assert_eq!(b.kalender.len(), 3, "zweimal derselbe ist einmal da");
        b.monat_setzen(m, vec![t("mein")]);
        b.fremd_setzen("a@b.c", m, vec![t("Anna")]);
        b.fremd_setzen("d@b.c", m, vec![t("Dora")]);
        b.fremd_setzen("weg@b.c", m, vec![t("niemand")]);
        // Der eigene Monat kommt neu, die anderen bleiben.
        b.monat_setzen(m, vec![t("mein")]);
        let namen = |b: &Buch| b.am(d).iter().map(|t| t.titel.clone()).collect::<Vec<_>>();
        assert_eq!(namen(&b).len(), 3);
        assert!(b.am(d).iter().all(|t| b.nur_ansehen(t) == (t.titel != "mein")));
        assert_eq!(b.meine(d).len(), 1);
        b.kalender_weg(0);
        b.kalender_weg(1);
        assert_eq!(namen(&b).iter().filter(|n| *n == "Dora").count(), 1);
        b.fremd_setzen("d@b.c", m, vec![]);
        assert_eq!(namen(&b), ["mein"]);
    }
}
