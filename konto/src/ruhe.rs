//! Schont den Mailserver. Bedienen viele Leute dieselbe App, darf sie nicht bei allen im selben Takt anklopfen,
//! und sagt der Server „später", gilt das für alles, worauf gerade niemand wartet.

use std::{
    hash::{BuildHasher, RandomState},
    sync::{
        Mutex, PoisonError,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    time::{Duration, Instant},
};

/// Nennt der Server keine Zeit, reicht das.
const OHNE_ANGABE: Duration = Duration::from_secs(30);
/// Länger schweigt die App nicht, egal was der Server schreibt.
const HOECHSTENS: Duration = Duration::from_secs(300);
/// Langsamer wird der Abgleich nicht.
const LANGSAMSTENS: Duration = Duration::from_secs(20);

static BIS: Mutex<Option<Instant>> = Mutex::new(None);

fn dauer(millis: Option<u64>) -> Duration {
    millis.map_or(OHNE_ANGABE, Duration::from_millis).clamp(Duration::from_secs(1), HOECHSTENS)
}

/// Der Server ist überlastet und nennt vielleicht, wie lange. Eine längere Pause von vorher bleibt.
pub(crate) fn verlangt(millis: Option<u64>) {
    let neu = Instant::now() + dauer(millis);
    let mut bis = BIS.lock().unwrap_or_else(PoisonError::into_inner);
    *bis = Some(bis.map_or(neu, |b| b.max(neu)));
}

/// So lange möchte der Server noch Ruhe. Null, wenn er nichts gesagt hat.
pub fn rest() -> Duration {
    let bis = *BIS.lock().unwrap_or_else(PoisonError::into_inner);
    bis.map_or(Duration::ZERO, |b| b.saturating_duration_since(Instant::now()))
}

/// Irgendwo zwischen null und `bis`, auf jedem PC anders.
pub fn irgendwann(bis: Duration) -> Duration {
    let z = RandomState::new().hash_one(Instant::now()) % 1000;
    bis.mul_f64(z as f64 / 1000.0)
}

/// Mindestens `d`, höchstens doppelt so lang.
pub fn gestreut(d: Duration) -> Duration {
    d + irgendwann(d)
}

static MELDET: AtomicBool = AtomicBool::new(false);

/// Der Server sagt gerade von selbst, wenn sich im Postfach etwas tut. Dann muss niemand ständig nachfragen.
pub fn meldet() -> bool {
    MELDET.load(Relaxed)
}

pub(crate) fn meldet_jetzt(an: bool) {
    MELDET.store(an, Relaxed);
}

/// Die Pause vor einem neuen Versuch, um den niemand gebeten hat.
pub(crate) fn vor_neuem_versuch(sekunden: u64) -> Duration {
    gestreut(Duration::from_secs(sekunden)).max(rest())
}

/// Braucht der Server länger, bekommt er auch länger Pause.
pub fn nach_antwort(gebraucht: Duration, mindestens: Duration) -> Duration {
    (gebraucht * 2).clamp(mindestens, LANGSAMSTENS)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pausen_bleiben_im_rahmen() {
        assert_eq!([dauer(None), dauer(Some(0)), dauer(Some(u64::MAX))], [OHNE_ANGABE, Duration::from_secs(1), HOECHSTENS]);
        let d = Duration::from_secs(100);
        let viele: Vec<_> = (0..200).map(|_| gestreut(d)).collect();
        assert!(viele.iter().all(|x| (d..=d * 2).contains(x)));
        // Nicht alle zugleich: In jeder Hälfte liegen welche.
        assert!(viele.iter().any(|x| *x < d * 3 / 2) && viele.iter().any(|x| *x > d * 3 / 2));
        let kurz = Duration::from_millis(40);
        let nach = |ms| nach_antwort(Duration::from_millis(ms), kurz);
        assert_eq!([nach(5), nach(300), nach(60_000)], [kurz, Duration::from_millis(600), LANGSAMSTENS]);
    }
}
