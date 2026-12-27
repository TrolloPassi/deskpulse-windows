//! Automatische Antworten, bei Exchange „Out of Office“.

use super::{Befehl, Ews, pruefen};
use crate::{
    Abwesend, Aussen, Erg, Fehler,
    xml::{Knoten, sicher},
    zeit::aus_utc,
};
use deskpulse_kern::t;

/// Weiter kommt keine Antwort, das Limit von Exchange liegt bei 128 KB.
const LANG: usize = 100_000;

impl Ews {
    fn wessen(&self) -> Erg<String> {
        let p =
            self.postfach.as_deref().ok_or_else(|| Fehler::Fehlt(t!("Es ist nicht klar, zu wem das Postfach gehört.").into()))?;
        Ok(format!("<t:Mailbox><t:Address>{}</t:Address></t:Mailbox>", sicher(p)))
    }

    pub(super) fn abwesenheit(&mut self) -> Erg<Abwesend> {
        let k = self.fragen(Befehl::GetUserOofSettings, "", &self.wessen()?)?;
        gut(&k)?;
        let alle = k.alle("OofSettings");
        let o = alle.first().ok_or_else(|| Fehler::Antwort(t!("nichts über die Abwesenheit").into()))?;
        let zeit = |n| aus_utc(o.wert(&["Duration", n]), self.zone);
        let art = o.wert(&["OofState"]);
        Ok(Abwesend {
            an: matches!(art, "Enabled" | "Scheduled"),
            // Ohne lesbare Zeit lieber ein Fehler als „bis jemand sie ausschaltet“.
            zeit: match art {
                "Scheduled" => Some(
                    zeit("StartTime")
                        .zip(zeit("EndTime"))
                        .ok_or_else(|| Fehler::Antwort(t!("keine Zeit zur Abwesenheit").into()))?,
                ),
                _ => None,
            },
            innen: o.wert(&["InternalReply", "Message"]).into(),
            aussen: o.wert(&["ExternalReply", "Message"]).into(),
            wer: match o.wert(&["ExternalAudience"]) {
                "All" => Aussen::Alle,
                "Known" => Aussen::Bekannte,
                _ => Aussen::Niemand,
            },
        })
    }

    pub(super) fn abwesenheit_setzen(&mut self, a: &Abwesend) -> Erg<()> {
        if a.innen.len().max(a.aussen.len()) > LANG {
            return Err(Fehler::Fehlt(t!("Der Text ist zu lang.").into()));
        }
        let art = match (a.an, a.zeit) {
            (false, _) => "Disabled",
            (true, None) => "Enabled",
            (true, Some(_)) => "Scheduled",
        };
        let wer = match a.wer {
            Aussen::Alle => "All",
            Aussen::Bekannte => "Known",
            Aussen::Niemand => "None",
        };
        let zeit = a.zeit.map(|(von, bis)| {
            let (von, bis) = (von.als_utc(self.zone), bis.als_utc(self.zone));
            format!("<t:Duration><t:StartTime>{von}</t:StartTime><t:EndTime>{bis}</t:EndTime></t:Duration>")
        });
        let innen = format!(
            "{}<t:UserOofSettings><t:OofState>{art}</t:OofState><t:ExternalAudience>{wer}</t:ExternalAudience>{}<t:InternalReply><t:Message>{}</t:Message></t:InternalReply><t:ExternalReply><t:Message>{}</t:Message></t:ExternalReply></t:UserOofSettings>",
            self.wessen()?,
            zeit.unwrap_or_default(),
            sicher(&a.innen),
            sicher(&a.aussen)
        );
        gut(&self.fragen(Befehl::SetUserOofSettings, "", &innen)?)
    }
}

/// Nur ein ausdrückliches Ja zählt.
fn gut(k: &Knoten) -> Erg<()> {
    let alle = k.alle("ResponseMessage");
    let a = alle.first().ok_or_else(|| Fehler::Antwort(t!("keine Antwort zur Abwesenheit").into()))?;
    pruefen(a)
}

#[cfg(test)]
mod tests {
    use super::super::tests::ews;
    use super::*;
    use crate::{Server, zeit::Zeit};
    use deskpulse_kern::datum::Datum;

    const JA: &str = r#"<ResponseMessage ResponseClass="Success"><ResponseCode>NoError</ResponseCode></ResponseMessage>"#;

    fn mit(antworten: &[&str]) -> (Ews, crate::netz::probe::Gefragt) {
        let (e, g) = ews(antworten);
        (Ews { postfach: Some("ich&du@firma.example".into()), ..e }, g)
    }

    fn antwort(art: &str, zeit: &str) -> String {
        format!(
            "<GetUserOofSettingsResponse>{JA}<OofSettings><OofState>{art}</OofState><ExternalAudience>Known</ExternalAudience><Duration>{zeit}</Duration><InternalReply><Message>&lt;p&gt;Weg&lt;/p&gt;</Message></InternalReply><ExternalReply><Message/></ExternalReply></OofSettings></GetUserOofSettingsResponse>"
        )
    }

    #[test]
    fn hin_und_zurueck() {
        let zeit = "<StartTime>2026-12-24T11:00:00</StartTime><EndTime>2027-01-07T23:00:00Z</EndTime>";
        let setzen = format!("<SetUserOofSettingsResponse>{JA}</SetUserOofSettingsResponse>");
        let (mut e, g) = mit(&[&antwort("Scheduled", zeit), &antwort("Disabled", zeit), &antwort("Scheduled", ""), &setzen]);
        let a = e.abwesend().unwrap();
        let z = |j, m, t, h: u16| Zeit::neu(Datum::neu(j, m, t).unwrap(), h * 60);
        assert_eq!(a.zeit, Some((z(2026, 12, 24, 12), z(2027, 1, 8, 0))));
        assert_eq!((a.an, a.wer, a.innen.as_str(), a.aussen.as_str()), (true, Aussen::Bekannte, "<p>Weg</p>", ""));
        assert!(a.gilt(z(2026, 12, 1, 0)) && !a.gilt(z(2027, 1, 8, 0)));
        let aus = e.abwesend().unwrap();
        assert!(!aus.an && aus.zeit.is_none());
        assert!(e.abwesend().is_err(), "ohne Zeit wüsste niemand, wann es endet");
        e.abwesend_setzen(&a).unwrap();
        let f = &g.borrow()[3];
        for t in [
            "<t:Address>ich&amp;du@firma.example</t:Address>",
            "<t:OofState>Scheduled</t:OofState><t:ExternalAudience>Known</t:ExternalAudience><t:Duration><t:StartTime>2026-12-24T11:00:00Z</t:StartTime><t:EndTime>2027-01-07T23:00:00Z</t:EndTime></t:Duration><t:InternalReply><t:Message>&lt;p&gt;Weg&lt;/p&gt;",
        ] {
            assert!(f.contains(t), "{f}");
        }
    }

    #[test]
    fn nur_ein_ja_zaehlt() {
        let nein = r#"<SetUserOofSettingsResponse><ResponseMessage ResponseClass="Error"><ResponseCode>ErrorAccessDenied</ResponseCode></ResponseMessage></SetUserOofSettingsResponse>"#;
        let (mut e, _) = mit(&[nein, "<SetUserOofSettingsResponse/>"]);
        assert!(e.abwesend_setzen(&Abwesend::default()).is_err());
        assert!(e.abwesend_setzen(&Abwesend::default()).is_err());
        assert!(ews(&[]).0.abwesend().is_err());
    }
}
