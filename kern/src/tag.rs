//! Was heute ansteht.

use crate::{t, tf};
use std::time::Duration;

#[derive(Clone, Debug)]
pub struct Sache {
    pub titel: String,
    pub wo: String,
    pub stand: String,
    pub dringend: bool,
    /// Stunde, seit der die Sache offen ist.
    pub seit: f32,
}

#[derive(Clone, Debug)]
pub struct Termin {
    pub titel: String,
    pub von: f32,
    pub bis: f32,
}

#[derive(Clone, Debug)]
pub struct Tag {
    pub datum: String,
    pub jetzt: f32,
    pub sachen: Vec<Sache>,
    pub termine: Vec<Termin>,
}

impl Tag {
    pub fn ueberschrift(&self) -> String {
        match self.sachen.len() {
            0 => t!("Gerade braucht dich nichts").into(),
            1 => t!("1 Ding braucht dich").into(),
            n => tf!("{n} Dinge brauchen dich"; n),
        }
    }

    pub fn unterzeile(&self) -> String {
        match self.termine.iter().filter(|t| t.bis > self.jetzt).count() {
            0 => t!("Heute keine Termine mehr").into(),
            1 => t!("Heute noch 1 Termin").into(),
            n => tf!("Heute noch {n} Termine"; n),
        }
    }
}

pub fn uhrzeit(stunde: f32) -> String {
    let minuten = (stunde * 60.0).round() as u32;
    format!("{}:{:02}", minuten / 60, minuten % 60)
}

pub fn dauer(d: Duration) -> String {
    format!("{}:{:02}", d.as_secs() / 60, d.as_secs() % 60)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demo;

    #[test]
    fn einzahl_und_mehrzahl() {
        let mut t = demo::arbeit();
        assert_eq!(t.ueberschrift(), "2 Dinge brauchen dich");
        assert_eq!(t.unterzeile(), "Heute noch 2 Termine");
        t.sachen.pop();
        t.termine.pop();
        assert_eq!(t.ueberschrift(), "1 Ding braucht dich");
        assert_eq!(t.unterzeile(), "Heute noch 1 Termin");
        t.sachen.clear();
        t.jetzt = 23.0;
        assert_eq!(t.ueberschrift(), "Gerade braucht dich nichts");
        assert_eq!(t.unterzeile(), "Heute keine Termine mehr");
    }

    #[test]
    fn zeiten() {
        assert_eq!(uhrzeit(9.5), "9:30");
        assert_eq!(uhrzeit(14.999), "15:00");
        assert_eq!(dauer(Duration::from_secs(62)), "1:02");
    }
}
