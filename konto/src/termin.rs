//! Ein Termin mit allem, was dazugehört, und was man damit tun kann. Für jeden Server gleich.

use crate::{Erg, Fehler, Person, Server, anzeige, zeit::Zeit};
use deskpulse_kern::{
    datum::{Datum, uhr},
    frei::{Lage, Zeitraum},
    kalender::{self, Termin},
    mail::{Einladung, Wer},
    serie::Serie,
};
use deskpulse_kern::{t, tf};

pub use deskpulse_kern::mail::Zusage;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Rolle {
    Muss,
    Kann,
    Raum,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Gast {
    pub wer: Wer,
    pub rolle: Rolle,
    pub zusage: Zusage,
}

impl Gast {
    pub fn neu(wer: Wer, rolle: Rolle) -> Self {
        Self { wer, rolle, zusage: Zusage::Offen }
    }

    /// Derselbe Gast in derselben Rolle, egal was er geantwortet hat.
    fn gleich(&self, g: &Self) -> bool {
        self.rolle == g.rolle && self.wer.adresse.eq_ignore_ascii_case(&g.wer.adresse)
    }
}

/// So soll der Termin sein.
#[derive(Clone, Debug, PartialEq)]
pub struct Planung {
    pub titel: String,
    pub ort: String,
    pub text: String,
    pub von: Zeit,
    /// Bei ganzen Tagen der Anfang des Tages danach.
    pub bis: Zeit,
    pub ganztags: bool,
    /// Auch die Räume.
    pub gaeste: Vec<Gast>,
    pub zeigen: Lage,
    /// Minuten vorher.
    pub erinnerung: Option<u32>,
    /// Andere sehen dann nur, dass die Zeit belegt ist.
    pub privat: bool,
    pub serie: Option<Serie>,
    /// Nur die Demo hat mehrere.
    pub kalender: usize,
    /// In wessen Kalender er beim Anlegen kommt. Leer heißt: in den eigenen.
    pub wo: String,
}

/// Wer beim Sichern Post bekommt.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Versand {
    Niemand,
    /// Nur, wer dazukommt oder wegfällt.
    Geaenderte,
    Alle,
}

impl Planung {
    /// Der Satz, was noch fehlt.
    pub fn pruefen(&self) -> Result<(), &'static str> {
        if self.titel.trim().is_empty() {
            return Err(t!("Worum geht es? Gib dem Termin einen Namen."));
        }
        if self.bis <= self.von {
            return Err(t!("Das Ende muss nach dem Beginn liegen."));
        }
        Ok(())
    }

    /// Was die anderen angeht: worum, wann und wo.
    pub(crate) fn kern_gleich(&self, a: &Self) -> bool {
        (&self.titel, &self.ort, &self.text, self.von, self.bis, self.ganztags)
            == (&a.titel, &a.ort, &a.text, a.von, a.bis, a.ganztags)
    }

    pub(crate) fn gaeste_gleich(&self, a: &Self, rolle: Rolle) -> bool {
        let l = |p: &Self| p.gaeste.iter().filter(|g| g.rolle == rolle).cloned().collect::<Vec<_>>();
        let (x, y) = (l(self), l(a));
        x.len() == y.len() && x.iter().all(|g| y.iter().any(|h| g.gleich(h)))
    }

    /// Daran hängt, was auf dem Knopf steht: Geht Post hinaus, heißt er „Senden".
    pub fn versand(&self, vorher: Option<&Self>) -> Versand {
        let leer = |p: &Self| p.gaeste.is_empty();
        let Some(v) = vorher else { return if leer(self) { Versand::Niemand } else { Versand::Alle } };
        if leer(self) && leer(v) {
            Versand::Niemand
        } else if !self.kern_gleich(v) || self.serie != v.serie {
            Versand::Alle
        } else if [Rolle::Muss, Rolle::Kann, Rolle::Raum].iter().any(|r| !self.gaeste_gleich(v, *r)) {
            Versand::Geaenderte
        } else {
            Versand::Niemand
        }
    }

    /// Der Takt der Serie soll ein anderer werden.
    pub fn takt_neu(&self, vorher: &Self) -> bool {
        self.serie.is_some() && self.serie != vorher.serie
    }

    pub fn hat_raum(&self, adresse: &str) -> bool {
        self.gaeste.iter().any(|g| g.rolle == Rolle::Raum && g.wer.adresse.eq_ignore_ascii_case(adresse))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Details {
    pub plan: Planung,
    pub organisator: Option<Wer>,
    /// Der eigene Termin. Nur dann darf man ihn ändern und absagen.
    pub ich_leite: bool,
    pub meine: Zusage,
    /// Der Organisator hat abgesagt.
    pub abgesagt: bool,
    /// Einer von mehreren. `plan.serie` fehlt, wenn der Server das Muster nicht verrät.
    pub in_serie: bool,
    /// Was der Server mit dem Termin erlaubt, wichtig bei Kalendern von anderen.
    pub darf_aendern: bool,
    pub darf_loeschen: bool,
    /// Warum sich der eigene Termin hier nicht ändern lässt.
    pub nur_lesen: Option<&'static str>,
    /// Gelöschtes liegt danach bei den gelöschten Elementen. Falsch, wenn das niemand weiß.
    pub in_den_korb: bool,
}

impl Details {
    /// Was davon in der Mail steht, mit der die Einladung kam.
    pub fn einladung(&self, termin: String) -> Einladung {
        let p = &self.plan;
        let letzter = if p.ganztags { p.bis.tag + -1 } else { p.bis.tag };
        let wann = match (p.ganztags, letzter == p.von.tag) {
            (true, true) => tf!("{}, ganztägig", p.von.tag.lang()),
            (true, false) => tf!("{} bis {}", p.von.tag.lang(), letzter.lang()),
            (false, true) => tf!("{}, {} bis {}", p.von.tag.lang(), uhr(p.von.minute), uhr(p.bis.minute)),
            (false, false) => {
                tf!("{}, {} bis {}, {}", p.von.tag.lang(), uhr(p.von.minute), letzter.lang(), uhr(p.bis.minute))
            }
        };
        let wann = if self.in_serie { tf!("{wann}, wiederholt sich"; wann) } else { wann };
        Einladung {
            termin,
            wann,
            ort: p.ort.clone(),
            meine: self.meine,
            abgesagt: self.abgesagt,
            selbst: self.ich_leite,
            leitet: self.organisator.clone(),
        }
    }
}

/// Bei einer Serie: nur dieser Termin oder alle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Umfang {
    Dieser,
    Alle,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Tun {
    Anlegen(Box<Planung>),
    /// `vorher` ist der Stand, den man beim Ändern vor sich hatte. Steht auf dem Server etwas anderes, ändert sich nichts.
    Aendern {
        id: String,
        umfang: Umfang,
        vorher: Box<Planung>,
        neu: Box<Planung>,
    },
    /// Mit Absage an alle Gäste, wenn es der eigene Termin ist.
    Loeschen {
        id: String,
        umfang: Umfang,
        absagen: bool,
    },
    Antworten {
        id: String,
        umfang: Umfang,
        zusage: Zusage,
        text: String,
        /// Eine andere Zeit, die einem besser passt.
        vorschlag: Option<(Zeit, Zeit)>,
    },
    /// Schickt die Einladung an jemand Weiteren.
    Weiterleiten {
        id: String,
        an: Vec<String>,
        text: String,
    },
}

/// Womit die App zu einem Termin kommt.
#[derive(Clone, Debug, PartialEq)]
pub enum Frage {
    Oeffnen(String),
    Tun(Tun),
    /// Wann diese Leute beschäftigt sind. Der letzte Tag gehört nicht mehr dazu.
    Zeiten(Vec<String>, Datum, Datum),
    Leute(String),
    /// Der eigene Kalender, ein halbes Jahr zurück und ein Jahr voraus von diesem Tag.
    Suche(String, Datum),
}

/// Wann jemand beschäftigt ist, oder warum sich das nicht sagen lässt.
pub type Belegt = Result<Vec<Zeitraum>, String>;

pub enum Ergebnis {
    Offen(String, Erg<Details>),
    Getan(Tun, Erg<()>),
    Zeiten(Vec<(String, Belegt)>, Datum, Datum),
    Leute(String, Erg<Vec<Person>>),
    Suche(String, Erg<Vec<Termin>>),
}

impl Frage {
    /// `firma` ist alles hinter dem @ der eigenen Adresse. Nach Leuten von außerhalb wird nicht gefragt,
    /// sonst ginge die Frage womöglich nach draußen.
    pub fn ausfuehren(self, s: &mut dyn Server, firma: Option<&str>) -> Ergebnis {
        match self {
            Self::Oeffnen(id) => {
                let r = s.termin(&id);
                Ergebnis::Offen(id, r)
            }
            Self::Tun(t) => {
                let r = s.termin_tun(&t);
                Ergebnis::Getan(t, r)
            }
            Self::Zeiten(wer, von, bis) => {
                let gleich = |a: &str, f: &str| a.rsplit_once('@').is_some_and(|(_, d)| d.eq_ignore_ascii_case(f));
                let hier: Vec<bool> = wer.iter().map(|a| firma.is_none_or(|f| gleich(a, f)) || s.kollege(a)).collect();
                let fragen: Vec<&str> = wer.iter().zip(&hier).filter(|(_, h)| **h).map(|(a, _)| a.as_str()).collect();
                let mut da = if fragen.is_empty() { vec![] } else { s.zeiten_viele(&fragen, von, bis) }.into_iter();
                let r = hier.into_iter().map(|h| match h {
                    true => da.next().and_then(Result::ok).ok_or_else(|| t!("nicht bekannt").into()),
                    false => Err(t!("nicht aus der Firma").into()),
                });
                let r: Vec<Belegt> = r.collect();
                Ergebnis::Zeiten(wer.into_iter().zip(r).collect(), von, bis)
            }
            Self::Leute(text) => {
                let r = s.personen(&text);
                Ergebnis::Leute(text, r)
            }
            Self::Suche(text, heute) => {
                let r = suchen(s, &text, heute);
                Ergebnis::Suche(text, r)
            }
        }
    }
}

/// Exchange durchsucht bei Serien nur das Muster, nicht die einzelnen Termine. Darum holt die App sie stückweise,
/// mehr als 1000 auf einmal gibt der Server nicht her.
fn suchen(s: &mut dyn Server, text: &str, heute: Datum) -> Erg<Vec<Termin>> {
    let mut aus: Vec<Termin> = vec![];
    let anfang = heute.monatsanfang();
    for m in (-6..12).step_by(3) {
        let (von, bis) = (anfang.plus_monate(m), anfang.plus_monate(m + 3));
        let mut da = s.termine(von, bis)?;
        da.retain(|e| kalender::passt(&e.titel, &e.ort, text));
        // Geht einer über mehrere Tage, reicht der erste.
        for t in anzeige::termine(da, von, bis) {
            if !aus.iter().any(|a| a.schluessel == t.schluessel) {
                aus.push(t);
            }
        }
    }
    aus.sort_by_key(|t| (t.tag, t.von));
    Ok(aus)
}

/// Rechnet eine Änderung an einem Termin auf die ganze Serie um. `dort` ist die Serie, so wie sie auf dem Server steht.
pub(crate) fn auf_serie(alt: &mut Planung, neu: &mut Planung, dort: &Planung) -> Erg<()> {
    let takt = neu.takt_neu(alt);
    if !takt && neu.von.tag != alt.von.tag {
        return Err(anderer_tag());
    }
    // Wurde dieser eine verlegt, nähme sonst die ganze Serie seine Uhrzeit an.
    let zeit = |p: &Planung| (p.von.minute, p.bis.minute, p.ganztags);
    if zeit(alt) != zeit(dort) {
        if takt {
            return Err(anderer_takt());
        }
        if (zeit(alt), alt.bis) != (zeit(neu), neu.bis) {
            return Err(andere_uhrzeit());
        }
    }
    // Die Serie beginnt an ihrem ersten Tag, nur die Uhrzeiten kommen von hier.
    let ab = dort.von.tag;
    let neu_ab = neu.serie.as_ref().filter(|_| takt).map_or(ab, |s| s.anfang(ab, neu.von.tag));
    for (p, ab) in [(alt, ab), (neu, neu_ab)] {
        let tage = i64::from(ab.0 - p.von.tag.0) * 1440;
        (p.von, p.bis) = (p.von.plus(tage), p.bis.plus(tage));
    }
    Ok(())
}

pub(crate) fn weg() -> Fehler {
    Fehler::Fehlt(t!("Den Termin gibt es nicht mehr.").into())
}

pub(crate) fn geaendert() -> Fehler {
    Fehler::Fehlt(t!("Der Termin wurde inzwischen geändert. Öffne ihn noch einmal, dann siehst du den neuen Stand.").into())
}

pub(crate) fn andere_uhrzeit() -> Fehler {
    Fehler::Fehlt(
        t!("Dieser Termin liegt anders als der Rest der Serie. Seine Uhrzeit lässt sich nur für ihn allein ändern.").into(),
    )
}

pub(crate) fn anderer_takt() -> Fehler {
    Fehler::Fehlt(
        t!("Dieser Termin liegt anders als der Rest der Serie. Öffne einen anderen daraus und ändere die Serie dort.").into(),
    )
}

/// Statt der Worte des Servers, wenn der Kalender eines anderen den Termin nicht nimmt.
pub(crate) fn nicht_dort() -> Fehler {
    Fehler::Fehlt(t!("In diesen Kalender darfst du nichts eintragen. Das kann ändern, wem er gehört.").into())
}

pub(crate) fn anderer_tag() -> Fehler {
    Fehler::Fehlt(t!("Auf einen anderen Tag lässt sich nur ein einzelner Termin der Serie legen.").into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plan() -> Planung {
        let t = Datum(20_810);
        Planung {
            titel: "Runde".into(),
            ort: String::new(),
            text: String::new(),
            von: Zeit::neu(t, 600),
            bis: Zeit::neu(t, 660),
            ganztags: false,
            gaeste: vec![],
            zeigen: Lage::Beschaeftigt,
            erinnerung: Some(15),
            privat: false,
            serie: None,
            kalender: 0,
            wo: String::new(),
        }
    }

    fn gast(adresse: &str, rolle: Rolle) -> Gast {
        Gast::neu(Wer { name: String::new(), adresse: adresse.into() }, rolle)
    }

    #[test]
    fn wer_bekommt_post() {
        let allein = plan();
        assert_eq!(allein.versand(None), Versand::Niemand);
        let mit = Planung { gaeste: vec![gast("jana@firma.example", Rolle::Muss)], ..plan() };
        assert_eq!(mit.versand(None), Versand::Alle);
        assert_eq!(mit.versand(Some(&allein)), Versand::Geaenderte);
        assert_eq!(allein.versand(Some(&mit)), Versand::Geaenderte, "ausgeladen");
        let spaeter = Planung { bis: mit.bis.plus(30), ..mit.clone() };
        assert_eq!(spaeter.versand(Some(&mit)), Versand::Alle);
        // Nur für mich: Erinnerung, und dass jemand zugesagt hat.
        let mut ich = Planung { erinnerung: None, zeigen: Lage::Frei, privat: true, ..mit.clone() };
        ich.gaeste[0] = Gast { zusage: Zusage::Ja, ..gast("Jana@Firma.example", Rolle::Muss) };
        assert_eq!(ich.versand(Some(&mit)), Versand::Niemand);
        ich.gaeste[0].rolle = Rolle::Kann;
        assert_eq!(ich.versand(Some(&mit)), Versand::Geaenderte);
        assert_eq!(Planung { titel: "Neu".into(), ..plan() }.versand(Some(&allein)), Versand::Niemand);
    }

    #[test]
    fn zeiten_in_der_reihenfolge_der_leute() {
        let mut s = crate::probe::Probe::neu(Datum(20_000));
        let wer: Vec<String> = ["jana@firma.example", "kunde@nordwind.example", "tom@firma.example"].map(String::from).into();
        let Ergebnis::Zeiten(da, ..) =
            Frage::Zeiten(wer.clone(), Datum(20_000), Datum(20_007)).ausfuehren(&mut s, Some("firma.example"))
        else {
            panic!()
        };
        assert_eq!(da.iter().map(|(a, _)| a).collect::<Vec<_>>(), wer.iter().collect::<Vec<_>>());
        assert_eq!(da[1].1, Err(t!("nicht aus der Firma").to_string()));
        for i in [0, 2] {
            assert_eq!(da[i].1.clone().ok(), s.zeiten(&wer[i], Datum(20_000), Datum(20_007)).ok(), "{}", wer[i]);
        }
    }

    #[test]
    fn was_noch_fehlt() {
        assert!(plan().pruefen().is_ok());
        assert!(Planung { titel: " ".into(), ..plan() }.pruefen().is_err());
        assert!(Planung { bis: plan().von, ..plan() }.pruefen().is_err());
    }
}
