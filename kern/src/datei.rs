//! Namen von Dateien, die von fremden Leuten kommen.

use crate::t;
/// Dateien, die Windows beim Öffnen ausführt, die Einstellungen ändern oder die zu einem fremden Server
/// führen können. Dem verrät Windows sonst die Anmeldung (Outlook, November 2026). Die speichert die App nur.
const AUSFUEHRBAR: &str = " \
    ade adp app appcontent-ms appinstaller application appref-ms appx appxbundle arc arj asp aspx asx bas bat \
    bgi cab cdxml cer chm cmd cnt com cpl crt csh der deskthemepack desktop desktopthemepackfile diagcab diagpkg \
    diskcab dll dqy drv exe fxp gadget grp hlp hpj hta htc htm html img inf ins iqy iso isp its jar jnlp js jse ksh \
    library-ms lnk m3u mad maf mag mam maq mar mas mat mau mav maw mcf mda mdb mde mdt mdw mdz mht mhtml msc msg \
    msh msh1 msh1xml msh2 msh2xml mshxml msi msix msixbundle msp msrcincident mst msu ocx odc oft one onepkg ops oqy osd pcd \
    pif pl plg ppa ppam ppkg prf prg printerexport ps1 ps1xml ps2 ps2xml psc1 psc2 psd1 psdm1 psm1 pst py pyc pyo pyw \
    pyz pyzw rb rdp reg rqy scf scr sct search-ms searchconnector-ms settingcontent-ms sh shb shs shtml slk svg sys \
    theme themepack tmp udl url vb vbe vbp vbs vhd vhdx vsmacros vsw wax webpnp website wim wll wmx ws wsb wsc \
    wsf wsh wvx xbap xht xhtml xla xlam xll xnk ";

/// Die Endung in Kleinbuchstaben, ohne Punkt.
pub fn endung(name: &str) -> String {
    name.rsplit_once('.').map_or(String::new(), |(_, e)| e.trim().to_lowercase())
}

/// Ohne Endung weiß niemand, was es ist, darum gilt auch das als riskant.
pub fn ausfuehrbar(name: &str) -> bool {
    let e = endung(&sauberer_name(name));
    e.is_empty() || AUSFUEHRBAR.split_whitespace().any(|a| a == e)
}

/// Ein Name, unter dem sich die Datei sicher ablegen lässt: ohne Pfad, ohne Zeichen, die Windows
/// nicht mag, und ohne unsichtbare, die eine andere Endung vortäuschen.
pub fn sauberer_name(name: &str) -> String {
    let unsichtbar =
        |c: char| matches!(c, '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2069}' | '\u{FEFF}');
    let gut: String = name
        .chars()
        .filter(|c| !c.is_control() && !unsichtbar(*c))
        .map(|c| if matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') { '_' } else { c })
        .collect();
    // Punkte und Leerzeichen am Ende schneidet Windows still ab.
    let gut = gut.trim().trim_end_matches(['.', ' ']);
    if gut.is_empty() {
        return t!("Datei").into();
    }
    let (stamm, ende) = match gut.rsplit_once('.') {
        Some((s, e)) if e.chars().count() <= 24 => (s, format!(".{e}")),
        _ => (gut, String::new()),
    };
    let ganz = stamm.chars().count() <= 120;
    let mut stamm: String = stamm.chars().take(120).collect();
    // Der Schnitt soll keine neue Endung machen.
    if !ganz && ende.is_empty() {
        stamm = stamm.replace('.', "_");
    }
    // „CON“, „LPT1“ und Ähnliches sind Geräte, egal was dahinter steht.
    let kopf = stamm.split('.').next().unwrap_or("").trim().to_uppercase();
    let geraet = matches!(kopf.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$")
        || (kopf.chars().count() == 4 && (kopf.starts_with("COM") || kopf.starts_with("LPT")));
    format!("{}{stamm}{ende}", if geraet { "_" } else { "" })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn namen() {
        for (roh, gut) in [
            ("Plan.pdf", "Plan.pdf"),
            ("..\\..\\Autostart\\x.txt", ".._.._Autostart_x.txt"),
            ("C:/a?b*.txt", "C__a_b_.txt"),
            ("Rechnung\u{202E}fdp.exe", "Rechnungfdp.exe"),
            ("x.exe. . ", "x.exe"),
            ("con.txt", "_con.txt"),
            ("COM1", "_COM1"),
            ("Komma.txt", "Komma.txt"),
            (" \u{7}", "Datei"),
            ("...", "Datei"),
        ] {
            assert_eq!(sauberer_name(roh), gut, "{roh:?}");
        }
        assert!(ausfuehrbar(&format!("{}.settingcontent-ms", "A".repeat(130))) && ausfuehrbar("Rechnung.html"));
        assert!(!sauberer_name(&format!("{}.exe.{}", "A".repeat(116), "b".repeat(25))).ends_with(".exe"));
        assert!(sauberer_name(&format!("{}.pdf", "ä".repeat(400))).chars().count() < 130);
    }

    #[test]
    fn ausfuehrbares() {
        for n in [
            "a.exe",
            "a.pdf.JS",
            "x.lnk",
            "y.PS1 ",
            "z.iso",
            "a.hta",
            "r.rdp",
            "ohne",
            "x.bat\u{200B}",
            "b.vbs. ",
            "Nachricht.msg",
            "x.searchConnector-ms",
            "lied.asx",
        ] {
            assert!(ausfuehrbar(n), "{n}");
        }
        for n in ["a.pdf", "bild.jpg", "liste.xlsx", "mail.eml", "a.exe.txt"] {
            assert!(!ausfuehrbar(n), "{n}");
        }
    }
}
