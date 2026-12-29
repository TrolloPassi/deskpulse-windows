//! Ein Kalender, der nur im Speicher liegt. Ihn benutzen die Demo und der erfundene Server.
//! Er verschickt nichts und vergisst alles, wenn die App zugeht.

use crate::{
    Brief, Eintrag, Erg, Fehler, Ordner, Person, Raum, Server, Spanne, Stueck,
    termin::{Details, Gast, Planung, Rolle, Tun, Umfang, Zusage, auf_serie, geaendert, weg},
    zeit::Zeit,
};
use deskpulse_kern::t;
use deskpulse_kern::{
    datum::Datum,
    demo,
    frei::{Lage, Zeitraum},
    kalender,
    mail::Wer,
    serie::Art,
};

struct Fest {
    nummer: usize,
    d: Details,
    /// Tage der Serie, die es nicht mehr oder nur noch als eigenen Termin gibt.
    ohne: Vec<Datum>,
}

pub struct Speicher {
    heute: Datum,
    alle: Vec<Fest>,
    naechste: usize,
}

fn wer(name: &str, adresse: &str) -> Wer {
    Wer { name: name.into(), adresse: adresse.into() }
}

/// Ein Termin ohne alles Weitere.
pub fn einfach(titel: &str, ort: &str, von: Zeit, bis: Zeit) -> Planung {
    Planung {
        titel: titel.into(),
        ort: ort.into(),
        text: String::new(),
        von,
        bis,
        ganztags: von.minute == 0 && bis.minute == 0,
        gaeste: vec![],
        zeigen: Lage::Beschaeftigt,
        erinnerung: Some(15),
        privat: false,
        serie: None,
        kalender: 0,
        wo: String::new(),
    }
}

impl Speicher {
    pub fn neu(heute: Datum) -> Self {
        Self { heute, alle: vec![], naechste: 1 }
    }

    /// Alles aus der Demo, mit ein paar Einladungen und einer Serie.
    pub fn demo() -> Self {
        let mut s = Self::neu(demo::HEUTE);
        let buch = demo::buch();
        for t in (-7..14).flat_map(|n| buch.eigene(demo::HEUTE + n)) {
            let bis = if t.ganztags { Zeit::neu(t.tag + 1, 0) } else { Zeit::neu(t.tag, t.bis) };
            let mut p = einfach(&t.titel, &t.ort, Zeit::neu(t.tag, t.von), bis);
            p.kalender = t.kalender;
            let raum = |r: &kalender::Raum| Gast::neu(wer(&r.name, &r.adresse), Rolle::Raum);
            p.gaeste = buch.raeume.iter().filter(|r| r.in_ort(&t.ort)).map(raum).collect();
            if t.ganztags {
                (p.zeigen, p.erinnerung) = (Lage::Frei, None);
            }
            s.dazu(p);
        }
        s.beleben();
        s
    }

    /// Gäste, Text und Antworten für die bekannten Titel.
    pub fn beleben(&mut self) {
        let gast = |n, a, zusage| Gast { zusage, ..Gast::neu(wer(n, a), Rolle::Muss) };
        let jana = || gast("Jana Weber", "jana@nordwind.example", Zusage::Ja);
        let tom = || gast("Tom Öztürk", "tom@nordwind.example", Zusage::Offen);
        for f in &mut self.alle {
            let p = &mut f.d.plan;
            match p.titel.as_str() {
                "Planung Januar" => {
                    p.gaeste.splice(0..0, [jana(), tom(), gast("Mia Köhler", "mia@example.org", Zusage::Nein)]);
                    p.text = "Was steht im Januar an?\nBitte bringt eure Urlaubstage mit.".into();
                }
                "Wochenrunde" => {
                    p.gaeste.splice(0..0, [gast(t!("Pascal Beispiel"), "pascal@firma.example", Zusage::Offen), tom()]);
                    p.text = "Kurz reihum: Was läuft, was klemmt?".into();
                    f.d.organisator = Some(jana().wer);
                    (f.d.ich_leite, f.d.meine) = (false, Zusage::Offen);
                }
                "Wochenstart" => p.serie = Art::Woechentlich.serie(p.von.tag, 1, None).ok(),
                _ => {}
            }
            if !p.ort.is_empty() && !p.gaeste.is_empty() && !p.gaeste.iter().any(|g| g.rolle == Rolle::Raum) {
                let adresse = format!("{}@firma.example", p.ort.to_lowercase());
                p.gaeste.push(Gast { zusage: Zusage::Ja, ..Gast::neu(wer(&p.ort, &adresse), Rolle::Raum) });
            }
            f.d.in_serie = p.serie.is_some();
        }
    }

    pub fn dazu(&mut self, mut plan: Planung) {
        for g in plan.gaeste.iter_mut().filter(|g| g.rolle == Rolle::Raum) {
            g.zusage = Zusage::Ja;
        }
        let in_serie = plan.serie.is_some();
        let d = Details {
            plan,
            organisator: None,
            ich_leite: true,
            meine: Zusage::Offen,
            abgesagt: false,
            in_serie,
            darf_aendern: true,
            darf_loeschen: true,
            nur_lesen: None,
            in_den_korb: true,
        };
        self.alle.push(Fest { nummer: self.naechste, d, ohne: vec![] });
        self.naechste += 1;
    }

    /// Der Kalender und der Termin. Serien kommen als einzelne Termine.
    pub fn liste(&self, von: Datum, bis: Datum) -> Vec<(usize, Eintrag)> {
        let mut aus = vec![];
        for f in &self.alle {
            let p = &f.d.plan;
            let laenge = p.bis.tag.0 - p.von.tag.0;
            let tage = match &p.serie {
                Some(s) => s.tage(p.von.tag, von + -laenge, bis),
                None => vec![p.von.tag],
            };
            for tag in tage.into_iter().filter(|t| !f.ohne.contains(t)) {
                let (a, b) = (Zeit::neu(tag, p.von.minute), Zeit::neu(tag + laenge, p.bis.minute));
                if a < Zeit::neu(bis, 0) && b > Zeit::neu(von, 0) {
                    let e = Eintrag {
                        id: format!("{}#{}", f.nummer, tag.0),
                        titel: p.titel.clone(),
                        ort: p.ort.clone(),
                        von: a,
                        bis: b,
                        ganztags: p.ganztags,
                        serie: f.d.in_serie,
                        offen: !f.d.ich_leite && f.d.meine == Zusage::Offen,
                        erinnerung: p.erinnerung,
                    };
                    aus.push((p.kalender, e));
                }
            }
        }
        aus.sort_by_key(|(_, e)| (e.von, e.bis));
        aus
    }

    /// Wo der Termin liegt und welcher Tag der Serie gemeint ist.
    fn finden(&self, id: &str) -> Erg<(usize, Datum)> {
        let (n, tag) = id.split_once('#').ok_or_else(weg)?;
        let (n, tag): (usize, i32) = (n.parse().map_err(|_| weg())?, tag.parse().map_err(|_| weg())?);
        let i = self.alle.iter().position(|f| f.nummer == n).ok_or_else(weg)?;
        if self.alle[i].ohne.contains(&Datum(tag)) { Err(weg()) } else { Ok((i, Datum(tag))) }
    }

    fn details(&self, i: usize, tag: Datum) -> Details {
        let mut d = self.alle[i].d.clone();
        let versatz = i64::from(tag.0 - d.plan.von.tag.0) * 1440;
        if d.plan.serie.is_some() {
            (d.plan.von, d.plan.bis) = (d.plan.von.plus(versatz), d.plan.bis.plus(versatz));
        }
        d
    }

    /// Löst einen Tag aus der Serie heraus, danach ist er ein eigener Termin.
    fn einzeln(&mut self, i: usize, tag: Datum) -> usize {
        if self.alle[i].d.plan.serie.is_none() {
            return i;
        }
        let mut d = self.details(i, tag);
        d.plan.serie = None;
        self.alle[i].ohne.push(tag);
        self.alle.push(Fest { nummer: self.naechste, d, ohne: vec![] });
        self.naechste += 1;
        self.alle.len() - 1
    }
}

impl Server for Speicher {
    fn version(&self) -> String {
        "Erfunden".into()
    }
    fn ordner(&mut self) -> Erg<Vec<Ordner>> {
        Ok(vec![])
    }
    fn mails(&mut self, _: &str, _: usize, _: usize) -> Erg<Stueck> {
        Ok(Stueck { ende: true, ..Stueck::default() })
    }
    fn mail(&mut self, _: &str) -> Erg<Brief> {
        Err(Fehler::Fehlt(t!("Hier gibt es nur Termine.").into()))
    }
    fn raeume(&mut self) -> Erg<Vec<Raum>> {
        Ok(vec![])
    }

    fn termine(&mut self, von: Datum, bis: Datum) -> Erg<Vec<Eintrag>> {
        Ok(self.liste(von, bis).into_iter().map(|(_, e)| e).collect())
    }

    fn personen(&mut self, text: &str) -> Erg<Vec<Person>> {
        let p = |(name, adresse): (&str, &str)| Person {
            name: name.into(),
            adresse: adresse.into(),
            abteilung: String::new(),
            telefon: String::new(),
        };
        Ok(demo::leute(text).into_iter().map(p).collect())
    }

    fn zeiten(&mut self, adresse: &str, _: Datum, _: Datum) -> Erg<Vec<Zeitraum>> {
        if demo::leute(adresse).is_empty() {
            return Err(Fehler::Fehlt(t!("Den Kalender siehst du hier nicht.").into()));
        }
        Ok(demo::zeiten(adresse, self.heute))
    }

    /// Nur, was von hier aus gebucht ist.
    fn belegt(&mut self, raum: &Raum, von: Datum, bis: Datum) -> Erg<Vec<(Spanne, String)>> {
        let mut aus = vec![];
        for (_, e) in self.liste(von, bis) {
            if let Ok((i, _)) = self.finden(&e.id)
                && self.alle[i].d.plan.hat_raum(&raum.adresse)
            {
                aus.push(((e.von, e.bis), e.titel));
            }
        }
        Ok(aus)
    }

    fn termin(&mut self, id: &str) -> Erg<Details> {
        let (i, tag) = self.finden(id)?;
        Ok(self.details(i, tag))
    }

    fn termin_tun(&mut self, was: &Tun) -> Erg<()> {
        match was {
            Tun::Anlegen(p) => self.dazu((**p).clone()),
            Tun::Aendern { id, umfang, vorher, neu } => {
                let (i, tag) = self.finden(id)?;
                if !self.details(i, tag).plan.kern_gleich(vorher) {
                    return Err(geaendert());
                }
                let mut neu = (**neu).clone();
                for g in neu.gaeste.iter_mut().filter(|g| g.rolle == Rolle::Raum) {
                    g.zusage = Zusage::Ja;
                }
                if *umfang == Umfang::Alle {
                    let mut alt = (**vorher).clone();
                    auf_serie(&mut alt, &mut neu, &self.alle[i].d.plan)?;
                    if neu.takt_neu(&alt) {
                        self.alle[i].ohne.clear();
                    }
                    self.alle[i].d.plan = neu;
                } else {
                    let i = self.einzeln(i, tag);
                    if self.alle[i].d.in_serie {
                        neu.serie = None;
                    }
                    self.alle[i].d.in_serie |= neu.serie.is_some();
                    self.alle[i].d.plan = neu;
                }
            }
            Tun::Loeschen { id, umfang, .. } => {
                let (i, tag) = self.finden(id)?;
                if *umfang == Umfang::Alle || self.alle[i].d.plan.serie.is_none() {
                    self.alle.remove(i);
                } else {
                    self.alle[i].ohne.push(tag);
                }
            }
            Tun::Weiterleiten { id, .. } => drop(self.finden(id)?),
            Tun::Antworten { id, umfang, zusage, .. } => {
                let (i, tag) = self.finden(id)?;
                let i = if *umfang == Umfang::Alle { i } else { self.einzeln(i, tag) };
                // Wer ablehnt, hat den Termin danach nicht mehr im Kalender.
                if *zusage == Zusage::Nein {
                    self.alle.remove(i);
                    return Ok(());
                }
                let d = &mut self.alle[i].d;
                d.meine = *zusage;
                d.plan.zeigen = if *zusage == Zusage::Ja { Lage::Beschaeftigt } else { Lage::Vorbehalt };
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const H: Datum = demo::HEUTE;

    fn titel(s: &Speicher, von: Datum, bis: Datum) -> Vec<String> {
        s.liste(von, bis).into_iter().map(|(_, e)| format!("{} {}", e.titel, e.von.text())).collect()
    }

    fn serie() -> Speicher {
        let mut s = Speicher::neu(H);
        let mut p = einfach("Runde", "Elbe", Zeit::neu(H, 600), Zeit::neu(H, 660));
        p.serie = Art::Taeglich.serie(H, 1, Some(H + 3)).ok();
        s.termin_tun(&Tun::Anlegen(p.into())).unwrap();
        s
    }

    fn aendern(s: &mut Speicher, id: &str, umfang: Umfang, f: impl Fn(&mut Planung)) -> Erg<()> {
        let vorher = s.termin(id)?.plan;
        let mut neu = vorher.clone();
        f(&mut neu);
        s.termin_tun(&Tun::Aendern { id: id.into(), umfang, vorher: vorher.into(), neu: neu.into() })
    }

    #[test]
    fn anderer_takt() {
        let mut s = serie();
        let id = s.liste(H + 2, H + 3)[0].1.id.clone();
        aendern(&mut s, &id, Umfang::Alle, |p| p.serie = Art::Taeglich.serie(H + 2, 2, Some(H + 6)).ok()).unwrap();
        let tage: Vec<_> = s.liste(H + -9, H + 20).iter().map(|(_, e)| e.von.tag.0 - H.0).collect();
        assert_eq!(tage, [0, 2, 4, 6], "der geöffnete Tag bleibt dabei");
    }

    #[test]
    fn einer_oder_alle() {
        let mut s = serie();
        assert_eq!(titel(&s, H, H + 9).len(), 4);
        let id = s.liste(H + 1, H + 2)[0].1.id.clone();
        // Nur dieser wandert, auch auf einen anderen Tag.
        aendern(&mut s, &id, Umfang::Dieser, |p| (p.von, p.bis) = (p.von.plus(5 * 1440), p.bis.plus(5 * 1440))).unwrap();
        assert_eq!(titel(&s, H, H + 9), ["Runde 23.12. 10:00", "Runde 25.12. 10:00", "Runde 26.12. 10:00", "Runde 29.12. 10:00"]);
        assert!(s.termin(&id).is_err());
        // Alle: die Uhrzeit ja, der Tag nein. Der einzelne bleibt, wie er ist.
        let id = s.liste(H + 2, H + 3)[0].1.id.clone();
        aendern(&mut s, &id, Umfang::Alle, |p| (p.von, p.bis) = (p.von.plus(60), p.bis.plus(90))).unwrap();
        assert_eq!(titel(&s, H, H + 9), ["Runde 23.12. 11:00", "Runde 25.12. 11:00", "Runde 26.12. 11:00", "Runde 29.12. 10:00"]);
        assert!(aendern(&mut s, &id, Umfang::Alle, |p| p.von = p.von.plus(-1440)).is_err());
        let l = |umfang| Tun::Loeschen { id: id.clone(), umfang, absagen: false };
        s.termin_tun(&l(Umfang::Dieser)).unwrap();
        assert_eq!(titel(&s, H, H + 9).len(), 3);
        assert!(s.termin_tun(&l(Umfang::Alle)).is_err(), "den Tag gibt es nicht mehr");
    }

    #[test]
    fn suche_findet_jeden_einer_serie() {
        let mut s = serie();
        s.termin_tun(&Tun::Anlegen(einfach("Runde ums Haus", "", Zeit::neu(H + 200, 600), Zeit::neu(H + 202, 660)).into()))
            .unwrap();
        s.termin_tun(&Tun::Anlegen(einfach("Anderes", "", Zeit::neu(H, 600), Zeit::neu(H, 660)).into())).unwrap();
        let crate::termin::Ergebnis::Suche(_, Ok(t)) = crate::termin::Frage::Suche("runde".into(), H).ausfuehren(&mut s, None)
        else {
            panic!()
        };
        assert_eq!(t.iter().map(|t| t.tag.0 - H.0).collect::<Vec<_>>(), [0, 1, 2, 3, 200]);
    }

    #[test]
    fn inzwischen_geaendert() {
        let mut s = serie();
        let id = s.liste(H, H + 1)[0].1.id.clone();
        let vorher = Box::new(s.termin(&id).unwrap().plan);
        aendern(&mut s, &id, Umfang::Alle, |p| p.titel = "Neu".into()).unwrap();
        let t = Tun::Aendern { id, umfang: Umfang::Dieser, neu: vorher.clone(), vorher };
        assert_eq!(s.termin_tun(&t), Err(geaendert()));
    }

    #[test]
    fn einladung() {
        let mut s = Speicher::demo();
        let f = |s: &Speicher| s.liste(H, H + 1).into_iter().find(|(_, e)| e.titel == "Wochenrunde").map(|(_, e)| e);
        let e = f(&s).unwrap();
        assert!(e.offen);
        let t = |zusage| Tun::Antworten { id: e.id.clone(), umfang: Umfang::Alle, zusage, text: String::new(), vorschlag: None };
        s.termin_tun(&t(Zusage::Vorbehalt)).unwrap();
        let d = s.termin(&e.id).unwrap();
        assert!(!f(&s).unwrap().offen && d.meine == Zusage::Vorbehalt && d.plan.zeigen == Lage::Vorbehalt);
        s.termin_tun(&t(Zusage::Nein)).unwrap();
        assert!(f(&s).is_none());
    }

    #[test]
    fn eigene_buchung_belegt_den_raum() {
        let mut s = Speicher::neu(H);
        let raum = Raum { id: "e".into(), name: "Elbe".into(), adresse: "elbe@firma.example".into(), info: String::new() };
        let mut p = einfach("Runde", "Elbe", Zeit::neu(H, 600), Zeit::neu(H, 660));
        s.dazu(p.clone());
        assert!(s.belegt(&raum, H, H + 1).unwrap().is_empty(), "der Ort allein bucht nichts");
        p.gaeste = vec![Gast::neu(wer("Elbe", "Elbe@firma.example"), Rolle::Raum)];
        s.dazu(p);
        assert_eq!(s.belegt(&raum, H, H + 1).unwrap(), [((Zeit::neu(H, 600), Zeit::neu(H, 660)), "Runde".to_string())]);
    }
}
