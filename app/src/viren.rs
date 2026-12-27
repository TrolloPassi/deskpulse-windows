//! Fragt das Virenprogramm auf diesem PC, bevor ein Anhang auf die Platte kommt (AMSI). Windows reicht die
//! Frage an das weiter, das gerade zuständig ist.

use crate::protokoll;
use deskpulse_kern::t;
use windows::{
    Win32::System::Antimalware::{
        AMSI_RESULT, AMSI_RESULT_BLOCKED_BY_ADMIN_END, AMSI_RESULT_BLOCKED_BY_ADMIN_START, AMSI_RESULT_DETECTED, AmsiInitialize,
        AmsiScanBuffer, AmsiUninitialize, HAMSICONTEXT,
    },
    core::{HSTRING, w},
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Befund {
    Sauber,
    Gefaehrlich,
    /// Kein Virenprogramm hat geantwortet. Beim Speichern sieht es die Datei meist trotzdem.
    Unbekannt,
}

fn deuten(r: AMSI_RESULT) -> Befund {
    let gesperrt = (AMSI_RESULT_BLOCKED_BY_ADMIN_START.0..=AMSI_RESULT_BLOCKED_BY_ADMIN_END.0).contains(&r.0);
    if gesperrt || r.0 >= AMSI_RESULT_DETECTED.0 { Befund::Gefaehrlich } else { Befund::Sauber }
}

pub fn fragen(name: &str, daten: &[u8]) -> Befund {
    let Ok(laenge) = u32::try_from(daten.len()) else { return Befund::Unbekannt };
    if laenge == 0 {
        return Befund::Sauber;
    }
    let name = HSTRING::from(name);
    // SAFETY: Name und Daten leben bis nach der Prüfung, `laenge` ist ihre Länge. Was `AmsiInitialize`
    // öffnet, wird genau einmal wieder geschlossen.
    let r = unsafe {
        let Ok(k): windows::core::Result<HAMSICONTEXT> = AmsiInitialize(w!("DeskPulse")) else { return Befund::Unbekannt };
        let r = AmsiScanBuffer(k, daten.as_ptr().cast(), laenge, &name, None);
        AmsiUninitialize(k);
        r
    };
    r.map_or(Befund::Unbekannt, deuten)
}

/// Lässt nur durch, wovor niemand warnt.
pub fn pruefen(name: &str, daten: &[u8]) -> Result<(), String> {
    match fragen(name, daten) {
        Befund::Sauber => Ok(()),
        Befund::Unbekannt => {
            protokoll::notiz("Anhang", "Kein Virenprogramm hat geantwortet");
            Ok(())
        }
        Befund::Gefaehrlich => {
            protokoll::notiz("Anhang", "Vom Virenprogramm gesperrt");
            Err(t!("Dein Virenprogramm warnt vor dieser Datei. DeskPulse hat sie nicht gespeichert.").into())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn antworten_deuten() {
        for (zahl, b) in [
            (0, Befund::Sauber),
            (1, Befund::Sauber),
            (0x4000, Befund::Gefaehrlich),
            (0x4fff, Befund::Gefaehrlich),
            (0x5000, Befund::Sauber),
            (0x8000, Befund::Gefaehrlich),
            (0x9000, Befund::Gefaehrlich),
        ] {
            assert_eq!(deuten(AMSI_RESULT(zahl)), b, "{zahl:#x}");
        }
    }

    /// Das Prüfmuster von Microsoft ist harmlos. In Stücken, sonst meldet das Virenprogramm diese Datei.
    #[test]
    #[ignore = "braucht ein Virenprogramm, das über AMSI antwortet"]
    fn echtes_virenprogramm() {
        let muster = ["AMSI Test Sample: ", "7e72c3ce-861b-4339-", "8740-0ac1484c1386"].concat();
        assert_eq!(fragen("probe.txt", muster.as_bytes()), Befund::Gefaehrlich);
        assert_eq!(fragen("probe.txt", b"Hallo"), Befund::Sauber);
    }
}
