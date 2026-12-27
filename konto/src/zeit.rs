//! Zeiten vom Server, umgerechnet in die Zeit dieses PCs.

use deskpulse_kern::datum::{Datum, Minute, uhr};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
pub struct Zeit {
    pub tag: Datum,
    pub minute: Minute,
}

impl Zeit {
    pub fn neu(tag: Datum, minute: Minute) -> Self {
        Self { tag, minute }
    }

    fn aus(minuten: i64) -> Self {
        Self { tag: Datum(minuten.div_euclid(1440) as i32), minute: minuten.rem_euclid(1440) as Minute }
    }

    fn minuten(self) -> i64 {
        i64::from(self.tag.0) * 1440 + i64::from(self.minute)
    }

    pub fn plus(self, minuten: i64) -> Self {
        Self::aus(self.minuten() + minuten)
    }

    /// Wie viele Minuten es bis `z` sind.
    pub fn bis(self, z: Self) -> i64 {
        z.minuten() - self.minuten()
    }

    pub fn text(self) -> String {
        let (_, m, t) = self.tag.teile();
        if deskpulse_kern::sprache::englisch() {
            return format!("{} {}", self.tag.kurz(), uhr(self.minute));
        }
        format!("{t:02}.{m:02}. {}", uhr(self.minute))
    }

    /// `2026-12-23T14:45:00Z` für den Server.
    pub fn als_utc(self, zone: Zone) -> String {
        // Zweimal, weil der Abstand von der Zeit abhängt, die erst gesucht wird.
        let lokal = self.minuten();
        let grob = lokal - i64::from(zone(lokal));
        iso(Self::aus(lokal - i64::from(zone(grob)))) + "Z"
    }
}

/// Ohne Zone, so wie die Uhr an der Wand.
pub(crate) fn iso(z: Zeit) -> String {
    let (j, m, t) = z.tag.teile();
    format!("{j:04}-{m:02}-{t:02}T{:02}:{:02}:00", z.minute / 60, z.minute % 60)
}

/// Minuten seit 1970 in UTC hinein, Abstand der Ortszeit in Minuten heraus.
pub type Zone = fn(i64) -> i32;

/// Was der Server schrieb: die Uhrzeit darin und, falls dabei, ihr Abstand zu UTC.
fn lesen(text: &str) -> Option<(Zeit, Option<i64>)> {
    let text = text.trim();
    if !text.is_ascii() {
        return None;
    }
    let (tag, rest) = text.split_once('T').unwrap_or((text, ""));
    let mut t = tag.splitn(3, '-');
    let tag = Datum::neu(t.next()?.parse().ok()?, t.next()?.parse().ok()?, t.next()?.get(..2)?.parse().ok()?)?;
    if rest.is_empty() {
        return Some((Zeit::neu(tag, 0), None));
    }
    let (uhr, zone) = match rest.find(['Z', '+', '-']) {
        Some(i) => rest.split_at(i),
        None => (rest, ""),
    };
    let hm = |s: &str| -> Option<(i64, i64)> {
        let mut t = s.split(':');
        let (h, m) = (t.next()?.parse().ok()?, t.next()?.parse().ok()?);
        ((0..24).contains(&h) && (0..60).contains(&m)).then_some((h, m))
    };
    let (h, m) = hm(uhr)?;
    let abstand = match zone.chars().next() {
        None => None,
        Some('Z') => Some(0),
        Some(v) => {
            let (h, m) = hm(&zone[1..])?;
            Some(if v == '-' { -(h * 60 + m) } else { h * 60 + m })
        }
    };
    Some((Zeit::neu(tag, (h * 60 + m) as Minute), abstand))
}

/// Ein Zeitpunkt in Ortszeit. Ohne Zone im Text gilt er schon als Ortszeit.
pub fn lokal(text: &str, zone: Zone) -> Option<Zeit> {
    let (z, abstand) = lesen(text)?;
    Some(match abstand {
        None => z,
        Some(a) => {
            let utc = z.minuten() - a;
            Zeit::aus(utc + i64::from(zone(utc)))
        }
    })
}

/// Wie `lokal`, aber ohne Zone im Text ist UTC gemeint.
pub fn aus_utc(text: &str, zone: Zone) -> Option<Zeit> {
    let (z, abstand) = lesen(text)?;
    let utc = z.minuten() - abstand.unwrap_or(0);
    Some(Zeit::aus(utc + i64::from(zone(utc))))
}

/// Der Tag eines ganztägigen Termins. Manche Server schreiben Mitternacht in UTC,
/// andere Mitternacht vor Ort: Wer genau 0:00 schreibt, meint diesen Tag.
pub fn ganzer_tag(text: &str, zone: Zone) -> Option<Datum> {
    let (z, _) = lesen(text)?;
    if z.minute == 0 {
        return Some(z.tag);
    }
    // Aus einer anderen Zone kann es um Stunden daneben liegen, dann zählt die nächste Mitternacht.
    Some(lokal(text, zone)?.plus(720).tag)
}

/// `P1DT2H30M` in Minuten.
pub fn dauer(text: &str) -> Option<i64> {
    let mut rest = text.trim().strip_prefix('P')?;
    let (mut summe, mut uhrzeit) = (0i64, false);
    while !rest.is_empty() {
        if let Some(r) = rest.strip_prefix('T') {
            (rest, uhrzeit) = (r, true);
            continue;
        }
        let i = rest.find(|c: char| !c.is_ascii_digit())?;
        let n: i64 = rest[..i].parse().ok()?;
        let e = rest[i..].chars().next()?;
        let mal = match (e, uhrzeit) {
            ('W', false) => 7 * 1440,
            ('D', false) => 1440,
            ('H', true) => 60,
            ('M', true) => 1,
            ('S', true) => 0,
            _ => return None,
        };
        summe = summe.checked_add(n.checked_mul(mal)?)?;
        rest = &rest[i + e.len_utf8()..];
    }
    // Mehr als hundert Jahre meint niemand.
    (summe <= 53_000_000).then_some(summe)
}

/// Die Zone, die in Windows eingestellt ist, mit Sommerzeit.
pub fn windows_zone(utc: i64) -> i32 {
    use windows::Win32::{Foundation::SYSTEMTIME, System::Time::SystemTimeToTzSpecificLocalTimeEx};
    let z = Zeit::aus(utc);
    let (j, m, t) = z.tag.teile();
    let hin = SYSTEMTIME {
        wYear: j as u16,
        wMonth: m as u16,
        wDay: t as u16,
        wHour: z.minute / 60,
        wMinute: z.minute % 60,
        ..Default::default()
    };
    let mut her = SYSTEMTIME::default();
    // SAFETY: Beide Zeiger zeigen auf eigene Werte, die den Aufruf überleben.
    if unsafe { SystemTimeToTzSpecificLocalTimeEx(None, &hin, &mut her) }.is_err() {
        return 0;
    }
    Datum::neu(her.wYear.into(), her.wMonth.into(), her.wDay.into())
        .map_or(0, |d| (Zeit::neu(d, her.wHour * 60 + her.wMinute).minuten() - utc) as i32)
}

/// Wie Windows die Zone nennt, „W. Europe Standard Time". Exchange benutzt dieselben Namen.
#[cfg(not(test))]
pub fn zonenname() -> String {
    use windows::Win32::System::Time::{DYNAMIC_TIME_ZONE_INFORMATION, GetDynamicTimeZoneInformation};
    let mut z = DYNAMIC_TIME_ZONE_INFORMATION::default();
    // SAFETY: Windows füllt nur diesen eigenen Wert.
    unsafe { GetDynamicTimeZoneInformation(&mut z) };
    let name = String::from_utf16_lossy(&z.TimeZoneKeyName);
    let name = name.split('\0').next().unwrap_or("");
    if name.is_empty() { "UTC".into() } else { name.into() }
}

#[cfg(test)]
pub fn zonenname() -> String {
    "W. Europe Standard Time".into()
}

/// Dieselbe Zone, wie sie außerhalb von Windows heißt: „Europe/Berlin“.
#[cfg(not(test))]
pub fn iana() -> String {
    let name = windows::Globalization::Calendar::new().and_then(|k| k.GetTimeZone());
    name.map(|n| n.to_string()).ok().filter(|n| !n.is_empty()).unwrap_or_else(|| "Etc/UTC".into())
}

#[cfg(test)]
pub fn iana() -> String {
    "Europe/Berlin".into()
}

/// Eine Uhrzeit aus einer anderen Zone, umgerechnet in UTC. Nichts, wenn Windows die Zone nicht kennt.
pub(crate) fn aus_zone(text: &str, zone: &str) -> Option<Zeit> {
    let (z, _) = lesen(text)?;
    let (j, m, t) = z.tag.teile();
    let utc = || -> windows::core::Result<i64> {
        let k = windows::Globalization::Calendar::new()?;
        k.ChangeCalendarSystem(&"GregorianCalendar".into())?;
        k.ChangeClock(&"24HourClock".into())?;
        k.ChangeTimeZone(&zone.into())?;
        // Erst der Erste, sonst gäbe es zwischendurch einen 31. Februar.
        k.SetDay(1)?;
        k.SetYear(j)?;
        k.SetMonth(m as i32)?;
        k.SetDay(t as i32)?;
        k.SetHour(i32::from(z.minute / 60))?;
        k.SetMinute(i32::from(z.minute % 60))?;
        Ok(k.GetDateTime()?.UniversalTime)
    };
    // Windows zählt in Zehntelmikrosekunden seit 1601.
    Some(Zeit::aus((utc().ok()? / 10_000_000 - 11_644_473_600).div_euclid(60)))
}

pub fn heute(zone: Zone) -> Datum {
    jetzt(zone).tag
}

pub fn jetzt(zone: Zone) -> Zeit {
    let s = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let utc = (s / 60) as i64;
    Zeit::aus(utc + i64::from(zone(utc)))
}

/// Berlin im Jahr 2026, damit die Tests nicht am PC hängen.
#[cfg(test)]
pub(crate) fn berlin(utc: i64) -> i32 {
    let ab = |m, t| Zeit::neu(Datum::neu(2026, m, t).unwrap(), 60).minuten();
    if (ab(3, 29)..ab(10, 25)).contains(&utc) { 120 } else { 60 }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn z(m: u32, t: u32, h: u16, min: u16) -> Zeit {
        Zeit::neu(Datum::neu(2026, m, t).unwrap(), h * 60 + min)
    }

    #[test]
    fn fremde_zonen() {
        let z = |t: &str, zone: &str| aus_zone(t, zone).map(iso);
        assert_eq!(z("2026-07-01T09:00:00", "America/New_York").as_deref(), Some("2026-07-01T13:00:00"));
        assert_eq!(z("2026-01-31T00:30:00", "Asia/Tokyo").as_deref(), Some("2026-01-30T15:30:00"));
        assert_eq!(z("2026-01-31T00:30:00", "Mond/Krater"), None);
    }

    #[test]
    fn schreibweisen() {
        let f = |s| lokal(s, berlin);
        assert_eq!(f("2026-12-23T13:45:00Z"), Some(z(12, 23, 14, 45)));
        assert_eq!(f("2026-07-01T22:30:00.123Z"), Some(z(7, 2, 0, 30)));
        assert_eq!(f("2026-12-23T14:45:00+01:00"), Some(z(12, 23, 14, 45)));
        assert_eq!(f("2026-12-23T08:45:00-05:00"), Some(z(12, 23, 14, 45)));
        assert_eq!(f("2026-12-23T14:45:00"), Some(z(12, 23, 14, 45)));
        assert_eq!(aus_utc("2026-12-23T13:45:00", berlin), Some(z(12, 23, 14, 45)));
        for s in [
            "",
            "T",
            "2026-13-01T00:00:00Z",
            "2026-12-23T25:00:00Z",
            "2026-12-23T1",
            "gestern",
            "2026-12-2ü",
            "2026-12-23T10:00+",
        ] {
            assert_eq!(f(s), None, "{s}");
        }
    }

    #[test]
    fn hin_und_zurueck() {
        for z in
            [z(3, 28, 12, 0), z(3, 29, 0, 0), z(3, 30, 0, 0), z(7, 1, 0, 0), z(10, 25, 0, 0), z(10, 26, 0, 0), z(12, 31, 23, 59)]
        {
            assert_eq!(lokal(&z.als_utc(berlin), berlin), Some(z));
        }
        assert_eq!(z(7, 1, 0, 0).als_utc(berlin), "2026-06-30T22:00:00Z");
    }

    #[test]
    fn ganze_tage() {
        let d = Datum::neu(2026, 12, 24);
        for s in
            ["2026-12-24T00:00:00Z", "2026-12-23T23:00:00Z", "2026-12-24T00:00:00+01:00", "2026-12-24", "2026-12-24T05:00:00Z"]
        {
            assert_eq!(ganzer_tag(s, berlin), d, "{s}");
        }
    }

    #[test]
    fn dauern() {
        assert_eq!(dauer("PT1H30M"), Some(90));
        assert_eq!(dauer("P1D"), Some(1440));
        assert_eq!(dauer("P1W"), Some(10080));
        assert_eq!(dauer("P1DT2H"), Some(1560));
        for s in ["", "1H", "PT", "P1", "P1H", "P99999999999999999999D", "P9999999999999D"] {
            assert!(dauer(s).is_none_or(|n| n == 0), "{s}");
        }
    }

    #[test]
    fn zone_von_windows() {
        let a = windows_zone(Zeit::neu(Datum::neu(2026, 7, 1).unwrap(), 0).minuten());
        assert!((-720..=840).contains(&a));
    }
}
