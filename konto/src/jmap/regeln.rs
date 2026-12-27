//! Regeln, gesperrte Absender und Abwesenheit. Alles läuft auf dem Server, auch wenn die App zu ist.
//!
//! Der Server führt immer nur ein Skript aus. Darum steht alles zusammen in einem, das DeskPulse schreibt.
//! In dessen erster Zeile liegt, woraus es entstand, sonst ließe es sich nicht wieder lesen.

use super::*;
use crate::{Aussen, Regel};
use deskpulse_kern::{t, tf};
use serde::{Deserialize, Serialize};

const NAME: &str = "deskpulse";
const VORN: &str = "# deskpulse ";
/// So viele Kontakte kommen höchstens in die Liste für „nur Bekannte“.
const BEKANNTE: usize = 2000;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Sortiert {
    id: u32,
    von: String,
    nach: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Fort {
    an: bool,
    von: Option<Zeit>,
    bis: Option<Zeit>,
    innen: String,
    aussen: String,
    /// `alle`, `bekannte` oder leer für niemand.
    wer: String,
    bekannte: Vec<String>,
}

/// Alles, was im Skript steht.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Buch {
    regeln: Vec<Sortiert>,
    gesperrt: Vec<String>,
    kategorien: Vec<(String, i32)>,
    fort: Fort,
}

/// Text in Anführungszeichen, wie Sieve ihn will.
fn zitat(t: &str) -> String {
    let t: String = t.chars().filter(|c| *c != '\0' && *c != '\r').collect();
    // „${…}“ füllte der Server sonst selbst aus.
    format!("\"{}\"", t.replace('\\', "\\\\").replace('"', "\\\"").replace("${", "${dollar}{").replace('\n', "\r\n"))
}

fn zitate(l: &[String]) -> String {
    format!("[{}]", l.iter().map(|t| zitat(t)).collect::<Vec<_>>().join(", "))
}

impl Buch {
    fn lesen(skript: &str) -> Option<Self> {
        serde_json::from_str(skript.lines().next()?.strip_prefix(VORN)?).ok()
    }

    fn sieve(&self, ich: &str, zone: Zone) -> Erg<String> {
        // JSON schreibt Zeilenumbrüche als \n, es bleibt also eine Zeile.
        let mut s = format!("{VORN}{}\r\n", serde_json::to_string(self).map_err(|_| Fehler::Antwort(t!("Regeln").into()))?);
        s += "require [\"fileinto\", \"mailboxid\", \"special-use\", \"vacation\", \"date\", \"relational\", \"variables\"];\r\nset \"dollar\" \"$\";\r\n";
        if !self.gesperrt.is_empty() {
            let von = zitate(&self.gesperrt);
            s += &format!("if address :is :all \"from\" {von} {{ fileinto :specialuse \"\\\\Junk\" \"INBOX\"; stop; }}\r\n");
        }
        let f = &self.fort;
        if f.an {
            s += "if header :matches \"subject\" \"*\" { set \"betreff\" \"${1}\"; }\r\n";
            let mut wenn = vec![];
            // Beide Seiten sind gleich geschrieben, darum stimmt auch der Vergleich als Text.
            for (z, wie) in [(f.von, "ge"), (f.bis, "lt")] {
                if let Some(z) = z {
                    let utc = z.als_utc(zone);
                    let (tag, uhr) = utc.trim_end_matches('Z').split_once('T').unwrap_or_default();
                    let streng = if wie == "ge" { "gt" } else { "lt" };
                    wenn.push(format!(
                        "anyof (currentdate :zone \"+0000\" :value \"{streng}\" \"date\" \"{tag}\", allof (currentdate :zone \"+0000\" :value \"eq\" \"date\" \"{tag}\", currentdate :zone \"+0000\" :value \"{wie}\" \"time\" \"{uhr}\"))"
                    ));
                }
            }
            let firma = ich.rsplit_once('@').map_or("", |(_, d)| d);
            let antwort = |text: &str, nr: &str| {
                let brief = format!("Content-Type: text/html; charset=utf-8\n\n{text}");
                format!(
                    "vacation :days 1 :handle \"deskpulse-{nr}\" :subject \"Automatische Antwort: ${{betreff}}\" :addresses [{}] :mime {};",
                    zitat(ich),
                    zitat(&brief)
                )
            };
            let innen = format!("if address :is :domain \"from\" {} {{ {} }}", zitat(firma), antwort(&f.innen, "innen"));
            let aussen = match f.wer.as_str() {
                "alle" => format!(" else {{ {} }}", antwort(&f.aussen, "aussen")),
                "bekannte" if !f.bekannte.is_empty() => {
                    format!(" elsif address :is :all \"from\" {} {{ {} }}", zitate(&f.bekannte), antwort(&f.aussen, "aussen"))
                }
                _ => String::new(),
            };
            s += &match wenn.is_empty() {
                true => format!("{innen}{aussen}\r\n"),
                false => format!("if allof ({}, true) {{\r\n{innen}{aussen}\r\n}}\r\n", wenn.join(", ")),
            };
        }
        for r in &self.regeln {
            // Gibt es den Ordner nicht mehr, bleibt die Mail im Posteingang.
            let (von, nach) = (zitat(&r.von), zitat(&r.nach));
            s += &format!("if address :is :all \"from\" {von} {{ fileinto :mailboxid {nach} \"INBOX\"; stop; }}\r\n");
        }
        Ok(s)
    }
}

impl Jmap {
    fn sieve_konto(&self) -> Erg<String> {
        self.konto(SIEVE, t!("Regeln"))
    }

    /// Was gerade gilt, und die Kennung des Skripts, wenn es schon eins gibt.
    fn buch(&mut self) -> Erg<(Buch, Option<String>, bool)> {
        let k = self.sieve_konto()?;
        let a = self.rufen(&[SIEVE], &[("SieveScript/get", json!({"accountId": k, "ids": null}))])?;
        let alle = liste(&a[0]["list"]).to_vec();
        // Für den Server ist „DeskPulse“ derselbe Name.
        let ist = |s: &Value, n: &str| text(s, "name").eq_ignore_ascii_case(n);
        // Ein eigenes Skript, das jemand anderswo geschrieben hat, darf nicht still aufhören zu laufen.
        // „vacation“ und „managed“ legt der Server selbst an, wenn eine Abwesenheit läuft.
        let fremd = alle.iter().any(|s| s["isActive"] == true && !["vacation", "managed", NAME].iter().any(|n| ist(s, n)));
        let Some(s) = alle.iter().find(|s| ist(s, NAME)) else { return Ok((Buch::default(), None, fremd)) };
        let skript = self.herunterladen(&k, text(s, "blobId"))?;
        // Unlesbar überschriebe sonst alle Regeln mit einer leeren Liste.
        let buch = Buch::lesen(&String::from_utf8_lossy(&skript))
            .ok_or_else(|| Fehler::Fehlt(t!("Das Skript „deskpulse“ auf dem Server hat jemand von Hand geändert.").into()))?;
        Ok((buch, Some(text(s, "id").into()), fremd))
    }

    fn buch_sichern(&mut self, b: &Buch, id: Option<String>, fremd: bool) -> Erg<()> {
        let k = self.sieve_konto()?;
        let laeuft = b.fort.an || !b.regeln.is_empty() || !b.gesperrt.is_empty();
        if fremd && laeuft {
            return Err(Fehler::Fehlt(
                t!("Auf dem Server läuft schon ein eigenes Sieve-Skript. DeskPulse schaltet es nicht ab.").into(),
            ));
        }
        let skript = b.sieve(&self.name, self.zone)?;
        let blob = self.hochladen(&k, "application/sieve", skript.as_bytes())?;
        let mut ruf = json!({"accountId": k});
        match &id {
            Some(id) => ruf["update"] = json!({id: {"blobId": blob}}),
            None => ruf["create"] = json!({"s": {"name": NAME, "blobId": blob}}),
        }
        if laeuft {
            ruf["onSuccessActivateScript"] = json!(id.unwrap_or("#s".into()));
        }
        self.tun(&[SIEVE], &[("SieveScript/set", ruf)]).map(|_| ())
    }

    pub(super) fn regeln_holen(&mut self) -> Erg<Regeln> {
        let (b, ..) = self.buch()?;
        let je = |(i, r): (usize, Sortiert)| Regel {
            id: r.id.to_string(),
            name: r.von.clone(),
            an: true,
            wenn: tf!("von {}", r.von),
            nach: Some(r.nach),
            tut: String::new(),
            rang: i as i32 + 1,
        };
        Ok(Regeln { liste: b.regeln.into_iter().enumerate().map(je).collect(), von_outlook: false })
    }

    pub(super) fn regel_dazu(&mut self, von: &str, ordner: &str) -> Erg<()> {
        let (k, nach) = self.trennen(MAIL, ordner)?;
        if k != self.sieve_konto()? {
            return Err(Fehler::Fehlt(t!("Regeln gehen nur in Ordner deines eigenen Postfachs.").into()));
        }
        let (mut b, id, fremd) = self.buch()?;
        // Zwei Regeln für dieselbe Adresse: Nur die erste liefe je.
        b.regeln.retain(|r| !r.von.eq_ignore_ascii_case(von.trim()));
        let nr = b.regeln.iter().map(|r| r.id).max().unwrap_or(0) + 1;
        b.regeln.push(Sortiert { id: nr, von: von.trim().into(), nach });
        self.buch_sichern(&b, id, fremd)
    }

    pub(super) fn regel_loeschen(&mut self, nr: &str) -> Erg<()> {
        let (mut b, id, fremd) = self.buch()?;
        b.regeln.retain(|r| r.id.to_string() != nr);
        self.buch_sichern(&b, id, fremd)
    }

    /// Von wem diese Mails sind, der landet ab jetzt im Junk-Ordner oder eben nicht mehr.
    pub(super) fn absender_sperren(&mut self, konto: &str, ids: &[String], ja: bool) -> Erg<()> {
        if konto != self.sieve_konto()? {
            return Ok(());
        }
        let gefragt = json!({"accountId": konto, "ids": ids, "properties": ["from"]});
        let a = self.rufen(&[MAIL], &[("Email/get", gefragt)])?;
        let wer: Vec<String> =
            liste(&a[0]["list"]).iter().filter_map(|m| m["from"].get(0)).map(|f| text(f, "email").to_lowercase()).collect();
        let (mut b, id, fremd) = self.buch()?;
        let vorher = b.gesperrt.clone();
        b.gesperrt.retain(|g| !wer.contains(g));
        if ja {
            // Sich selbst sperrt niemand absichtlich.
            b.gesperrt.extend(wer.into_iter().filter(|w| !w.is_empty() && !w.eq_ignore_ascii_case(&self.name)));
            b.gesperrt.sort();
            b.gesperrt.dedup();
        }
        if b.gesperrt == vorher { Ok(()) } else { self.buch_sichern(&b, id, fremd) }
    }

    pub(super) fn kategorien_holen(&mut self) -> Erg<Vec<(String, i32)>> {
        if self.sieve_konto().is_err() {
            return Ok(vec![]);
        }
        Ok(self.buch()?.0.kategorien)
    }

    pub(super) fn kategorie_dazu(&mut self, name: &str, farbe: i32) -> Erg<()> {
        let (mut b, id, fremd) = self.buch()?;
        if b.kategorien.iter().any(|(n, _)| n.to_lowercase() == name.trim().to_lowercase()) {
            return Err(Fehler::Fehlt(t!("Diese Kategorie gibt es schon.").into()));
        }
        b.kategorien.push((name.trim().into(), farbe));
        self.buch_sichern(&b, id, fremd)
    }

    /// Die Abwesenheit, die ein anderes Programm eingeschaltet hat.
    fn fremde_abwesenheit(&mut self) -> Option<Abwesend> {
        let k = self.konto(WEG, "Abwesenheit").ok()?;
        let a = self.rufen(&[WEG], &[("VacationResponse/get", json!({"accountId": k, "ids": null}))]).ok()?;
        let v = a[0]["list"].get(0).filter(|v| v["isEnabled"] == true)?;
        let text_ = match text(v, "htmlBody") {
            "" => html::aus_text(text(v, "textBody")),
            h => h.into(),
        };
        let zeit = |n: &str| lokal(text(v, n), self.zone);
        let offen = Zeit::neu(Datum::neu(2100, 1, 1)?, 0);
        let spanne = (zeit("fromDate").is_some() || zeit("toDate").is_some())
            .then(|| (zeit("fromDate").unwrap_or(crate::zeit::jetzt(self.zone)), zeit("toDate").unwrap_or(offen)));
        Some(Abwesend { an: true, zeit: spanne, innen: text_.clone(), aussen: text_, wer: Aussen::Alle })
    }

    pub(super) fn abwesenheit(&mut self) -> Erg<Abwesend> {
        if let Some(a) = self.fremde_abwesenheit() {
            return Ok(a);
        }
        let f = self.buch()?.0.fort;
        Ok(Abwesend {
            an: f.an,
            zeit: f.von.zip(f.bis),
            innen: f.innen,
            aussen: f.aussen,
            wer: match f.wer.as_str() {
                "alle" => Aussen::Alle,
                "bekannte" => Aussen::Bekannte,
                _ => Aussen::Niemand,
            },
        })
    }

    pub(super) fn abwesenheit_setzen(&mut self, a: &Abwesend) -> Erg<()> {
        if a.innen.len().max(a.aussen.len()) > 100_000 {
            return Err(Fehler::Fehlt(t!("Der Text ist zu lang.").into()));
        }
        let (mut b, id, fremd) = self.buch()?;
        let mut bekannte = vec![];
        if a.an && a.wer == Aussen::Bekannte {
            bekannte = self.kontakte_holen()?.into_iter().map(|k| k.adresse.to_lowercase()).filter(|k| !k.is_empty()).collect();
            bekannte.truncate(BEKANNTE);
        }
        b.fort = Fort {
            an: a.an,
            von: a.zeit.map(|z| z.0),
            bis: a.zeit.map(|z| z.1),
            innen: a.innen.clone(),
            aussen: a.aussen.clone(),
            wer: match a.wer {
                Aussen::Alle => "alle",
                Aussen::Bekannte => "bekannte",
                Aussen::Niemand => "",
            }
            .into(),
            bekannte,
        };
        // Sonst kämen zwei Antworten, und die alte ließe sich hier nicht mehr abschalten.
        if self.fremde_abwesenheit().is_some() {
            let k = self.konto(WEG, "Abwesenheit")?;
            let aus = json!({"accountId": k, "update": {"singleton": {"isEnabled": false}}});
            self.tun(&[WEG], &[("VacationResponse/set", aus)])?;
        }
        self.buch_sichern(&b, id, fremd)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::zeit::berlin;

    #[test]
    fn skript_hin_und_zurueck() {
        let z = |t, m| Some(Zeit::neu(Datum::neu(2026, 12, t).unwrap(), m));
        let b = Buch {
            regeln: vec![Sortiert { id: 3, von: "tom\"@firma.example".into(), nach: "k1".into() }],
            gesperrt: vec!["werbung@boese.example".into()],
            kategorien: vec![("Übergabe".into(), 4)],
            fort: Fort {
                an: true,
                von: z(28, 480),
                bis: z(30, 1020),
                innen: "<p>Bin \\ \"weg\"</p>\n.${betreff}".into(),
                aussen: "Weg".into(),
                wer: "bekannte".into(),
                bekannte: vec!["kunde@nord.example".into()],
            },
        };
        let s = b.sieve("pascal@firma.example", berlin).unwrap();
        assert_eq!(Buch::lesen(&s), Some(b.clone()));
        assert!(s.contains(r#""from" "tom\"@firma.example" { fileinto :mailboxid "k1" "INBOX"; stop; }"#), "{s}");
        assert!(s.contains(r#""ge" "time" "07:00:00""#) && s.contains(r#""lt" "time" "16:00:00""#), "{s}");
        assert!(
            s.contains(r#"<p>Bin \\ \"weg\"</p>"#)
                && s.contains("\n.${dollar}{betreff}\"")
                && s.contains(r#"elsif address :is :all "from" ["kunde@nord.example"]"#)
        );
        let ohne = Buch { fort: Fort { wer: String::new(), ..b.fort.clone() }, ..b };
        assert!(!ohne.sieve("pascal@firma.example", berlin).unwrap().contains("aussen\" :subject"));
        assert_eq!(Buch::lesen("require [];"), None);
        assert_eq!(Buch::lesen("# deskpulse {}"), Some(Buch::default()), "auch ältere bleiben lesbar");
    }
}
