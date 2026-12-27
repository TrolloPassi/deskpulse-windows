//! Deutsch und Englisch. Der deutsche Text steht im Code und ist der Schlüssel, das Englische dazu in `en.txt`.
//! Ein Schlüssel wie `Alle#mails` unterscheidet gleiche deutsche Wörter, gezeigt wird nur der Teil vor dem `#`.

use std::{
    collections::HashMap,
    fmt::{Display, Write},
    sync::{
        LazyLock,
        atomic::{AtomicBool, Ordering},
    },
};

/// Was in den Einstellungen gewählt ist.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Wahl {
    #[default]
    Windows,
    Deutsch,
    Englisch,
}

impl Wahl {
    pub fn name(self) -> &'static str {
        match self {
            Self::Windows => "windows",
            Self::Deutsch => "de",
            Self::Englisch => "en",
        }
    }

    pub fn lesen(name: &str) -> Option<Self> {
        [Self::Windows, Self::Deutsch, Self::Englisch].into_iter().find(|w| w.name() == name)
    }

    /// `windows_deutsch` sagt, ob Windows selbst auf Deutsch ist. In jeder anderen Sprache gilt Englisch.
    pub fn englisch(self, windows_deutsch: bool) -> bool {
        match self {
            Self::Windows => !windows_deutsch,
            w => w == Self::Englisch,
        }
    }
}

/// Ab Werk Deutsch, damit Tests nicht vom Windows abhängen. Die App stellt es beim Start ein.
static ENGLISCH: AtomicBool = AtomicBool::new(false);

static TABELLE: LazyLock<HashMap<String, String>> = LazyLock::new(|| {
    let zeilen = include_str!("en.txt").lines().filter(|z| !z.starts_with("//"));
    zeilen.filter_map(|z| z.split_once('\t')).map(|(de, en)| (de.replace("\\n", "\n"), en.replace("\\n", "\n"))).collect()
});

pub fn englisch() -> bool {
    ENGLISCH.load(Ordering::Relaxed)
}

pub fn englisch_setzen(an: bool) {
    ENGLISCH.store(an, Ordering::Relaxed);
}

/// Der Text in der eingestellten Sprache. Was nicht in der Tabelle steht, bleibt, wie es ist.
pub fn t(de: &str) -> &str {
    if englisch()
        && let Some(en) = TABELLE.get(de)
    {
        return en;
    }
    match de.split_once('#') {
        Some((vorne, marke)) if marke.starts_with(|c: char| c.is_ascii_lowercase()) => vorne,
        _ => de,
    }
}

/// Setzt die Werte ein. `{name}` nimmt den Wert mit diesem Namen, `{}` den nächsten ohne Namen.
pub fn fuellen(muster: &str, werte: &[(&str, &dyn Display)]) -> String {
    let mut ohne = werte.iter().filter(|(n, _)| n.is_empty());
    let mut aus = String::with_capacity(muster.len() + 16);
    let mut rest = muster;
    while let Some((vorne, hinten)) = rest.split_once('{') {
        aus.push_str(vorne);
        let Some((name, danach)) = hinten.split_once('}') else { break };
        let wert = if name.is_empty() { ohne.next() } else { werte.iter().find(|(n, _)| *n == name) };
        if let Some((_, w)) = wert {
            let _ = write!(aus, "{w}");
        }
        rest = danach;
    }
    aus + rest
}

/// `t!("Heute")`. Ein Makro, weil `t` im Code oft schon ein Wert ist.
#[macro_export]
macro_rules! t {
    ($text:expr) => {
        $crate::sprache::t($text)
    };
}

/// Wie `format!`, nur übersetzt: `tf!("{} von {alle}", da; alle)`. Werte mit Namen stehen nach dem Strichpunkt.
#[macro_export]
macro_rules! tf {
    ($text:literal $(, $wert:expr)* $(,)? $(; $($name:ident),+)?) => {
        $crate::sprache::fuellen(
            $crate::sprache::t($text),
            &[$(("", &$wert as &dyn std::fmt::Display),)* $($((stringify!($name), &$name as &dyn std::fmt::Display),)+)?],
        )
    };
}

/// Eine feste Liste zur Auswahl, übersetzt.
pub fn liste<A: Copy, const N: usize>(l: &[(A, &'static str); N]) -> [(A, &'static str); N] {
    l.map(|(a, de)| (a, t(de)))
}

/// „1,5" oder „1.5".
pub fn komma(zahl: String) -> String {
    if englisch() { zahl } else { zahl.replace('.', ",") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn einsetzen() {
        let (alle, da) = (7, 3);
        assert_eq!(tf!("{} von {alle}, {}", da, "x"; alle), "3 von 7, x");
        assert_eq!(tf!("ohne Werte"), "ohne Werte");
        // Geschweifte Klammern in einem Wert bleiben Text.
        assert_eq!(tf!("„{}“", "{alle}"), "„{alle}“");
        assert_eq!((t("Alle#mails"), t("Ticket #12"), t("C#")), ("Alle", "Ticket #12", "C#"));
    }

    #[test]
    fn wahl_der_sprache() {
        for w in [Wahl::Windows, Wahl::Deutsch, Wahl::Englisch] {
            assert_eq!(Wahl::lesen(w.name()), Some(w));
        }
        assert_eq!(Wahl::lesen("fr"), None);
        assert_eq!([true, false].map(|d| Wahl::Windows.englisch(d)), [false, true]);
        assert_eq!([true, false].map(|d| Wahl::Deutsch.englisch(d)), [false; 2]);
        assert_eq!([true, false].map(|d| Wahl::Englisch.englisch(d)), [true; 2]);
    }

    fn felder(s: &str) -> Vec<&str> {
        let mut f: Vec<&str> = s.split('{').skip(1).filter_map(|x| x.split_once('}')).map(|(n, _)| n).collect();
        f.sort_unstable();
        f
    }

    #[test]
    fn tabelle_ist_heil() {
        let mut da = std::collections::HashSet::new();
        for z in include_str!("en.txt").lines().filter(|z| !z.starts_with("//")) {
            let (de, en) = z.split_once('\t').unwrap_or_else(|| panic!("ohne Tabulator: {z}"));
            assert!(da.insert(de), "doppelt: {de}");
            assert_eq!(felder(de), felder(en), "andere Felder: {de}");
            assert!(!en.contains('\t') && !en.is_empty(), "{z}");
            for f in [str::starts_with::<char>, str::ends_with::<char>] {
                assert_eq!(f(de, ' '), f(en, ' '), "Leerzeichen am Rand: {z}");
            }
        }
    }
}
