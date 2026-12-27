//! Rechnet die Farben einer Mail für dunklen Grund um: Helle Flächen werden dunkel, dunkle
//! Schrift wird hell, der Farbton bleibt. Was schon passt, bleibt, wie es ist.

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Farbe {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

/// Wofür eine Farbe steht. Davon hängt ab, in welche Richtung sie muss.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Rolle {
    Flaeche,
    Schrift,
    Rand,
}

const NAMEN: [(&str, u32); 24] = [
    ("white", 0xFFFFFF),
    ("black", 0),
    ("gray", 0x808080),
    ("grey", 0x808080),
    ("silver", 0xC0C0C0),
    ("lightgray", 0xD3D3D3),
    ("lightgrey", 0xD3D3D3),
    ("darkgray", 0xA9A9A9),
    ("dimgray", 0x696969),
    ("whitesmoke", 0xF5F5F5),
    ("gainsboro", 0xDCDCDC),
    ("snow", 0xFFFAFA),
    ("ivory", 0xFFFFF0),
    ("red", 0xFF0000),
    ("darkred", 0x8B0000),
    ("maroon", 0x800000),
    ("blue", 0x0000FF),
    ("navy", 0x000080),
    ("darkblue", 0x00008B),
    ("green", 0x008000),
    ("darkgreen", 0x006400),
    ("yellow", 0xFFFF00),
    ("orange", 0xFFA500),
    ("purple", 0x800080),
];

impl Farbe {
    pub const fn hex(x: u32) -> Self {
        const fn k(x: u32) -> f32 {
            (x & 255) as f32 / 255.
        }
        Self { r: k(x >> 16), g: k(x >> 8), b: k(x), a: 1. }
    }

    /// `#abc`, `#aabbcc`, mit Deckkraft, oder ein Name.
    pub fn lesen(t: &str) -> Option<Self> {
        if let Some((_, x)) = NAMEN.iter().find(|(n, _)| t.eq_ignore_ascii_case(n)) {
            return Some(Self::hex(*x));
        }
        let z: Vec<u32> = t.strip_prefix('#')?.chars().map(|c| c.to_digit(16)).collect::<Option<_>>()?;
        let k = match z.len() {
            3 | 4 => z.iter().map(|x| x * 17).collect::<Vec<_>>(),
            6 | 8 => z.chunks(2).map(|p| p[0] * 16 + p[1]).collect(),
            _ => return None,
        };
        let w = |i: usize| k.get(i).map_or(1., |x| *x as f32 / 255.);
        Some(Self { r: w(0), g: w(1), b: w(2), a: w(3) })
    }

    /// Was in `rgb(…)` oder `rgba(…)` steht.
    fn klammer(t: &str) -> Option<Self> {
        let mut z = t.split([',', ' ', '/']).filter(|s| !s.is_empty());
        let mut teil = |ganz: f32| -> Option<f32> {
            let s = z.next()?.trim();
            let w = match s.strip_suffix('%') {
                Some(p) => p.parse::<f32>().ok()? / 100.,
                None => s.parse::<f32>().ok()? / ganz,
            };
            w.is_finite().then(|| w.clamp(0., 1.))
        };
        Some(Self { r: teil(255.)?, g: teil(255.)?, b: teil(255.)?, a: teil(1.).unwrap_or(1.) })
    }

    /// Dieselbe Farbe, nur so viel dunkler oder heller, bis sie sich vom Grund abhebt.
    pub fn sichtbar(self, grund: Self, mindestens: f32) -> Self {
        let hell = grund.kontrast(Self::hex(0)) > grund.kontrast(Self::hex(0xFFFFFF));
        let k = |x: f32| if hell { x * 0.95 } else { x + (1. - x) * 0.05 };
        let mut f = self;
        for _ in 0..60 {
            if f.kontrast(grund) >= mindestens {
                break;
            }
            f = Self { r: k(f.r), g: k(f.g), b: k(f.b), a: f.a };
        }
        f
    }

    pub fn text(self) -> String {
        let b = |x: f32| (x * 255.).round() as u8;
        if self.a >= 1. {
            format!("#{:02x}{:02x}{:02x}", b(self.r), b(self.g), b(self.b))
        } else {
            format!("rgba({},{},{},{:.2})", b(self.r), b(self.g), b(self.b), self.a)
        }
    }

    /// Wie hell das Auge sie sieht, 0 bis 1.
    pub fn helligkeit(self) -> f32 {
        let k = |x: f32| if x <= 0.04045 { x / 12.92 } else { ((x + 0.055) / 1.055).powf(2.4) };
        0.2126 * k(self.r) + 0.7152 * k(self.g) + 0.0722 * k(self.b)
    }

    pub fn kontrast(self, zu: Self) -> f32 {
        let (a, b) = (self.helligkeit(), zu.helligkeit());
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    fn buntheit(self) -> f32 {
        self.r.max(self.g).max(self.b) - self.r.min(self.g).min(self.b)
    }

    fn mischen(self, zu: Self, t: f32) -> Self {
        let m = |a: f32, b: f32| a + (b - a) * t;
        Self { r: m(self.r, zu.r), g: m(self.g, zu.g), b: m(self.b, zu.b), a: self.a }
    }

    /// Derselbe Ton, so weit nach Schwarz oder Weiß geschoben, bis die Helligkeit stimmt.
    pub fn mit_helligkeit(self, ziel: f32) -> Self {
        let ende = if self.helligkeit() > ziel { Self::hex(0) } else { Self::hex(0xFFFFFF) };
        let (mut a, mut b) = (0., 1.);
        for _ in 0..12 {
            let m = (a + b) / 2.;
            if (self.mischen(ende, m).helligkeit() > ziel) == (self.helligkeit() > ziel) { a = m } else { b = m }
        }
        self.mischen(ende, b)
    }

    /// Derselbe Ton, so hell es ohne Weiß geht.
    fn kraeftig(self) -> Self {
        let k = 1. / self.r.max(self.g).max(self.b).max(0.01);
        Self { r: self.r * k, g: self.g * k, b: self.b * k, a: self.a }
    }

    /// Nimmt Pastellfarben das Weiß, sonst bliebe im Dunkeln nur Grau übrig.
    fn kraeftiger(self) -> Self {
        let w = self.r.min(self.g).min(self.b) * 0.85;
        let k = 1. / (self.r.max(self.g).max(self.b) - w).max(0.01);
        Self { r: (self.r - w) * k, g: (self.g - w) * k, b: (self.b - w) * k, a: self.a }
    }

    pub fn dunkel(self, rolle: Rolle, grund: Self) -> Self {
        let (h, grau) = (self.helligkeit(), self.buntheit() < 0.07);
        let hell = (self.r + self.g + self.b) / 3.;
        let neu = match rolle {
            Rolle::Flaeche if h <= 0.13 => self,
            // Weiß wird zum Grund der App, Grau hebt sich davon etwas ab.
            Rolle::Flaeche if grau => grund.mischen(Self::hex(0x8590B8), ((1. - hell) * 1.6).min(0.4)),
            Rolle::Flaeche => self.kraeftiger().mit_helligkeit(if h > 0.6 && self.buntheit() < 0.5 { 0.04 } else { 0.11 }),
            Rolle::Schrift if h >= 0.5 => self,
            // Fast schwarzes Blau ist als Schwarz gemeint.
            Rolle::Schrift if grau || self.r.max(self.g).max(self.b) < 0.3 => {
                Self::hex(0xFFFFFF).mischen(Self::hex(0x8590B8), (hell * 1.1).min(0.6))
            }
            Rolle::Schrift => self.mit_helligkeit(0.5),
            Rolle::Rand if grau => Self::hex(0x3A4676),
            // Dunkles Rot wird erst kräftig. Mit Weiß aufgehellt würde es rosa.
            Rolle::Rand if h < 0.12 && self.kraeftig().helligkeit() > 0.12 => self.kraeftig().mit_helligkeit(0.12),
            Rolle::Rand => self.mit_helligkeit(h.clamp(0.12, 0.3)),
        };
        Self { a: self.a, ..neu }
    }
}

fn rolle(eigenschaft: &str) -> Option<Rolle> {
    match eigenschaft {
        "color" | "fill" | "-webkit-text-fill-color" => Some(Rolle::Schrift),
        "background" | "background-color" | "background-image" => Some(Rolle::Flaeche),
        e if e.starts_with("border") || e.starts_with("outline") => Some(Rolle::Rand),
        _ => None,
    }
}

/// Rechnet jede Farbe in einem Stück CSS um. Alles andere bleibt Zeichen für Zeichen gleich.
pub fn css(t: &str, grund: Farbe) -> String {
    let b = t.as_bytes();
    let mut aus = String::with_capacity(t.len() + 32);
    // `bis`: So weit steht schon alles in `aus`. `ab`: Hier begann die Angabe.
    let (mut i, mut bis, mut ab) = (0, 0, 0);
    let mut wert: Option<Option<Rolle>> = None;
    let hinter = |i: usize, ende: &str| t[i..].find(ende).map_or(t.len(), |n| i + n + ende.len());
    while i < b.len() {
        match b[i] {
            b'/' if b.get(i + 1) == Some(&b'*') => i = hinter(i + 2, "*/"),
            q @ (b'"' | b'\'') => i = hinter(i + 1, if q == b'"' { "\"" } else { "'" }),
            // `&quot;` enthält ein Semikolon, das nichts beendet.
            b'&' => {
                let ende = t[i..].bytes().take(10).position(|c| c == b';');
                i += ende.map_or(1, |n| n + 1);
            }
            b';' | b'{' | b'}' => {
                wert = None;
                i += 1;
                ab = i;
            }
            b':' if wert.is_none() => {
                wert = Some(rolle(&t[ab..i].trim().to_ascii_lowercase()));
                i += 1;
            }
            c if c == b'#' || c.is_ascii_alphabetic() => {
                let mut ende = i + 1;
                while b.get(ende).is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'-') {
                    ende += 1;
                }
                let wort = &t[i..ende];
                let klammer = b.get(ende) == Some(&b'(');
                if klammer && wort.eq_ignore_ascii_case("url") {
                    i = hinter(ende, ")");
                    continue;
                }
                let mut farbe = None;
                if klammer && (wort.eq_ignore_ascii_case("rgb") || wort.eq_ignore_ascii_case("rgba")) {
                    let zu = hinter(ende, ")");
                    farbe = Farbe::klammer(t[ende + 1..zu].trim_end_matches(')'));
                    ende = zu;
                } else if !klammer {
                    farbe = Farbe::lesen(wort);
                }
                if let (Some(f), Some(Some(r))) = (farbe, wert) {
                    aus.push_str(&t[bis..i]);
                    aus.push_str(&f.dunkel(r, grund).text());
                    bis = ende;
                }
                i = ende;
            }
            _ => i += 1,
        }
    }
    aus.push_str(&t[bis..]);
    aus
}

/// Eine feste Farbe je Name, damit man Absender wiedererkennt. Von 0 bis 1 rund um den Farbkreis,
/// dieselbe Rechnung wie in der iPhone-App.
pub fn farbton(name: &str) -> f32 {
    name.to_lowercase().chars().fold(7u32, |a, c| (a * 31 + c as u32) % 360) as f32 / 360.
}

/// Kräftig, aber so dunkel, dass weiße Schrift darauf gut zu lesen ist.
pub fn absender(name: &str) -> Farbe {
    let h = farbton(name) * 6.;
    let k = |n: f32| {
        let x = (n + h) % 6.;
        0.68 - 0.68 * 0.62 * x.min(4. - x).clamp(0., 1.)
    };
    let f = Farbe { r: k(5.), g: k(3.), b: k(1.), a: 1. };
    if f.kontrast(Farbe::hex(0xFFFFFF)) < 4.6 { f.mit_helligkeit(0.178) } else { f }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GRUND: Farbe = Farbe::hex(0x0C1124);
    const WEISS: Farbe = Farbe::hex(0xFFFFFF);

    #[test]
    fn sichtbar_auf_jedem_grund() {
        for grund in [GRUND, WEISS] {
            for x in [0xFFFE3D, 0x1C1C1C, 0x3267B8, 0, 0xFFFFFF] {
                assert!(Farbe::hex(x).sichtbar(grund, 1.6).kontrast(grund) >= 1.6, "{x:06x}");
            }
        }
        let gelb = Farbe::hex(0xFFFE3D).sichtbar(WEISS, 1.6);
        assert!(gelb.r > gelb.b * 2., "bleibt gelb: {}", gelb.text());
        assert_eq!(Farbe::hex(0x3267B8).sichtbar(WEISS, 1.6), Farbe::hex(0x3267B8));
    }

    #[test]
    fn lesen_und_schreiben() {
        for (t, x) in [("#fff", "#ffffff"), ("#12AB9f", "#12ab9f"), ("White", "#ffffff"), ("#0008", "rgba(0,0,0,0.53)")] {
            assert_eq!(Farbe::lesen(t).unwrap().text(), x);
        }
        for t in ["#ff", "#ggg", "inherit", "", "#", "ä"] {
            assert_eq!(Farbe::lesen(t), None, "{t}");
        }
        assert_eq!(Farbe::klammer("255, 0,0, .5").unwrap().text(), "rgba(255,0,0,0.50)");
        assert_eq!(Farbe::klammer("100% 0% 0%").unwrap().text(), "#ff0000");
        assert_eq!(Farbe::klammer("a,b"), None);
    }

    /// Alle Farben im Raster: Schrift muss auf jeder Fläche lesbar bleiben, auf der sie es vorher war.
    #[test]
    fn im_dunkeln_lesbar() {
        let stufen = [0u32, 0x33, 0x66, 0x99, 0xCC, 0xFF];
        let mut alle = vec![];
        for r in stufen {
            for g in stufen {
                for b in stufen {
                    alle.push(Farbe::hex(r << 16 | g << 8 | b));
                }
            }
        }
        for s in &alle {
            assert!(s.dunkel(Rolle::Schrift, GRUND).kontrast(GRUND) >= 4.5, "{}", s.text());
            assert!(s.dunkel(Rolle::Flaeche, GRUND).kontrast(WEISS) >= 4.5, "{}", s.text());
        }
        for s in &alle {
            for f in alle.iter().filter(|f| f.kontrast(*s) >= 4.5) {
                let k = s.dunkel(Rolle::Schrift, GRUND).kontrast(f.dunkel(Rolle::Flaeche, GRUND));
                assert!(k >= 3., "{} auf {}: {k}", s.text(), f.text());
            }
        }
        assert_eq!(WEISS.dunkel(Rolle::Schrift, GRUND), WEISS);
    }

    #[test]
    fn nur_farben_aendern_sich() {
        let c = |t: &str| css(t, GRUND);
        assert_eq!(c("color:#000;margin:0 auto"), "color:#ffffff;margin:0 auto");
        assert_eq!(c("a:hover{color:black}"), "a:hover{color:#ffffff}");
        assert_eq!(c("font-family:&quot;Black&quot;,serif;COLOR : black"), "font-family:&quot;Black&quot;,serif;COLOR : #ffffff");
        let gleich = [
            "#fff{margin:0}",
            "background:url(data:image/png;base64,#fff)",
            "content:'#fff'",
            "color:inherit",
            "background:#2337a6;color:#ffffff",
            "/* color:#000 */",
            "color:windowtext",
            "x:rgb(",
            "ä:ö;ü",
            "'",
            "&",
        ];
        for t in gleich {
            assert_eq!(c(t), t);
        }
        assert!(!c("background:linear-gradient(1deg,#fff,rgba(255,255,255,.5))").contains("#fff,"));
        assert!(c("border:1px solid #ddd").starts_with("border:1px solid #3a4676"));
        assert!(c("@media (max-width:1px){.a{background-color:#FFFFFF!important}}").ends_with("!important}}"));
    }

    #[test]
    fn absender_sind_bunt_und_lesbar() {
        let namen = ["Jana Weber", "Tom Öztürk", "Mia Köhler", "Lager Süd", "a", "", "Zoë", "Hausverwaltung Groß"];
        for n in namen {
            assert!(absender(n).kontrast(WEISS) >= 4.5, "{n}");
            assert!(absender(n).buntheit() > 0.2, "{n}");
        }
        assert_eq!(farbton("Jana"), farbton("jana"));
        assert_ne!(farbton("Jana Weber"), farbton("Mia Köhler"));
    }
}
