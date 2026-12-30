//! Anhänge auf der Platte: ablegen, öffnen und das Bild, das Windows für die Art der Datei hat.

use crate::{
    stil::{massstab, px},
    system,
};
use anyhow::{Context as _, Result, bail};
use deskpulse_kern::datei;
use deskpulse_kern::t;
use gpui_kit::{App, ClipboardEntry, ImageSource, Img, RenderImage, Styled as _, img};
use std::{
    cell::RefCell,
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, SystemTime},
};
use windows::{
    Win32::{
        Graphics::Gdi::*,
        Storage::FileSystem::FILE_ATTRIBUTE_NORMAL,
        UI::{
            Controls::{IImageList, ILD_TRANSPARENT},
            Shell::{
                SHFILEINFOW, SHGFI_SYSICONINDEX, SHGFI_USEFILEATTRIBUTES, SHGetFileInfoW, SHGetImageList, SHIL_EXTRALARGE,
                ShellExecuteW,
            },
            WindowsAndMessaging::{DestroyIcon, GetIconInfo, HICON, ICONINFO, SW_SHOWNORMAL},
        },
    },
    core::{HSTRING, PCWSTR, w},
};

fn wurzel() -> Result<PathBuf> {
    Ok(system::ordner().context(t!("Kein Platz für Anhänge."))?.join("anhaenge"))
}

/// Ein neuer leerer Ordner. Die Zählung trennt, was im selben Augenblick kommt.
fn eigener_ordner() -> Result<PathBuf> {
    static NUMMER: AtomicUsize = AtomicUsize::new(0);
    let zeit = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH)?.as_nanos();
    let ordner = wurzel()?.join(format!("{zeit:x}-{}", NUMMER.fetch_add(1, Ordering::Relaxed)));
    std::fs::create_dir_all(&ordner)?;
    Ok(ordner)
}

/// Legt eine Datei von einem Fremden in einen eigenen Ordner, unter sauberem Namen.
pub fn ablegen(name: &str, daten: &[u8]) -> Result<PathBuf> {
    let pfad = eigener_ordner()?.join(datei::sauberer_name(name));
    schreiben(&pfad, daten)?;
    Ok(pfad)
}

/// Schreibt die Datei und merkt dazu, dass sie von draußen kommt. Word und andere öffnen sie dann geschützt.
pub fn schreiben(pfad: &Path, daten: &[u8]) -> Result<()> {
    std::fs::write(pfad, daten)?;
    let mut marke = pfad.as_os_str().to_owned();
    marke.push(":Zone.Identifier");
    // Auf Laufwerken ohne NTFS gibt es diesen zweiten Teil nicht.
    let _ = std::fs::write(marke, "[ZoneTransfer]\r\nZoneId=3\r\n");
    Ok(())
}

/// Hält fest, wie die Datei beim Anhängen war. Bis zum Senden kann sie sich ändern oder weg sein,
/// etwa wenn sie aus einem Zip-Ordner kam.
pub fn mitnehmen(quelle: &Path) -> Result<PathBuf> {
    let daten = std::fs::read(quelle)?;
    let name = quelle.file_name().context(t!("Die Datei hat keinen Namen."))?;
    let pfad = eigener_ordner()?.join(name);
    std::fs::write(&pfad, daten)?;
    Ok(pfad)
}

/// Ein kopiertes Bild, zum Beispiel vom Bildschirm, als PNG.
pub fn bild_ablegen(daten: &[u8], name: &str) -> Result<PathBuf> {
    let bild = image::load_from_memory(daten)?;
    let pfad = eigener_ordner()?.join(name);
    // Windows lässt die Deckkraft oft leer, das Bild wäre dann unsichtbar.
    let klar = bild.to_rgba8().pixels().all(|p| p.0[3] == 0);
    if klar {
        bild.to_rgb8().save(&pfad)?
    } else {
        bild.save_with_format(&pfad, image::ImageFormat::Png)?
    }
    Ok(pfad)
}

/// Was außer Text in der Zwischenablage liegt.
pub enum Kopiert {
    Dateien(Vec<PathBuf>),
    Bild(Vec<u8>),
}

/// Text geht wie immer ins Feld, auch der aus Excel. Dort legt Windows immer ein Bild der Zellen dazu.
pub fn kopiert(cx: &App) -> Option<Kopiert> {
    let da = cx.read_from_clipboard()?;
    let dateien = da.entries().iter().find_map(|e| match e {
        ClipboardEntry::ExternalPaths(p) if !p.paths().is_empty() => Some(p.paths().to_vec()),
        _ => None,
    });
    if let Some(d) = dateien {
        return Some(Kopiert::Dateien(d));
    }
    if da.text().is_some_and(|t| !t.is_empty()) {
        return None;
    }
    da.entries().iter().find_map(|e| match e {
        ClipboardEntry::Image(b) => Some(Kopiert::Bild(b.bytes.clone())),
        _ => None,
    })
}

/// Räumt eine Kopie von `mitnehmen` weg. Alles außerhalb des eigenen Ordners bleibt.
pub fn kopie_weg(pfad: &Path) {
    let Some(ordner) = pfad.parent() else { return };
    if wurzel().is_ok_and(|w| ordner.parent() == Some(w.as_path())) {
        let _ = std::fs::remove_dir_all(ordner);
    }
}

/// Öffnet die Datei mit dem Programm, das Windows dafür kennt.
pub fn oeffnen(pfad: &Path) -> Result<()> {
    if datei::ausfuehrbar(&pfad.to_string_lossy()) {
        bail!(t!("Diese Art Datei kann deinem PC schaden. Speichere sie, wenn du dem Absender vertraust."));
    }
    if crate::draussen::gesperrt() {
        return Ok(());
    }
    let p = HSTRING::from(pfad);
    // SAFETY: Beide Texte enden mit 0 und leben bis nach dem Aufruf.
    let r = unsafe { ShellExecuteW(None, w!("open"), &p, PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL) };
    match r.0 as usize {
        0..=32 => bail!(t!("Windows kennt kein Programm für diese Datei.")),
        _ => Ok(()),
    }
}

/// Räumt weg, was vor über drei Tagen geöffnet wurde. Was noch offen ist, bleibt liegen.
pub fn aufraeumen() {
    let Ok(liste) = wurzel().and_then(|w| Ok(std::fs::read_dir(w)?)) else { return };
    for e in liste.flatten() {
        let alt =
            e.metadata().and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|a| a > Duration::from_secs(3 * 86_400)));
        if alt {
            // Mails legen je Anhang einen Ordner an, Tickets die Datei selbst.
            let _ = if e.path().is_dir() { std::fs::remove_dir_all(e.path()) } else { std::fs::remove_file(e.path()) };
        }
    }
}

thread_local! {
    static BILDER: RefCell<HashMap<(String, u32), Option<Arc<RenderImage>>>> = RefCell::default();
}

/// So groß stehen sie neben dem Namen.
const BILD: f32 = 20.;
/// Bildpunkte je Punkt im Fenster, das gerade gezeichnet wird, in Hundertsteln.
static SCHAERFE: AtomicUsize = AtomicUsize::new(100);

/// Jedes Fenster sagt vor dem Zeichnen, wie fein sein Bildschirm ist.
pub fn schaerfe(je_punkt: f32) {
    SCHAERFE.store((je_punkt * 100.).round() as usize, Ordering::Relaxed);
}

/// Dasselbe Zeichen wie im Explorer, je Endung und Größe einmal geholt. Es passt Punkt auf Punkt: Verkleinert erst die
/// Grafikkarte, werden die Kanten pixelig.
pub fn bild(name: &str) -> Option<Img> {
    let endung = datei::endung(name);
    let punkte = (BILD * massstab() * SCHAERFE.load(Ordering::Relaxed) as f32 / 100.).round().clamp(16., 256.) as u32;
    let b = BILDER.with_borrow_mut(|b| b.entry((endung.clone(), punkte)).or_insert_with(|| holen(&endung, punkte)).clone());
    b.map(|b| img(ImageSource::Render(b)).size(px(BILD)).flex_none())
}

fn holen(endung: &str, ziel: u32) -> Option<Arc<RenderImage>> {
    let name = HSTRING::from(format!("x.{endung}"));
    let mut i = SHFILEINFOW::default();
    // SAFETY: Windows füllt nur die Struktur, die Datei muss es wegen USEFILEATTRIBUTES nicht geben.
    let ok = unsafe {
        SHGetFileInfoW(
            &name,
            FILE_ATTRIBUTE_NORMAL,
            Some(&mut i),
            size_of::<SHFILEINFOW>() as u32,
            SHGFI_SYSICONINDEX | SHGFI_USEFILEATTRIBUTES,
        )
    };
    if ok == 0 {
        return None;
    }
    // Die mit 256 Punkten hat nicht jedes Programm, dort steht das Zeichen dann klein in der Ecke.
    // SAFETY: Die Liste gehört Windows, das Zeichen daraus uns, und es wird nach dem Lesen freigegeben.
    let b = unsafe {
        let liste: IImageList = SHGetImageList(SHIL_EXTRALARGE as i32).ok()?;
        let zeichen = liste.GetIcon(i.iIcon, ILD_TRANSPARENT.0).ok()?;
        let b = punkte(zeichen);
        let _ = DestroyIcon(zeichen);
        b
    };
    let (breite, hoehe, daten) = b?;
    let b = verkleinern(image::RgbaImage::from_raw(breite, hoehe, daten)?, ziel);
    Some(Arc::new(RenderImage::new(vec![image::Frame::new(b)])))
}

/// Vergrößert wird nicht, das kann die Grafikkarte genauso gut.
fn verkleinern(mut b: image::RgbaImage, ziel: u32) -> image::RgbaImage {
    if b.width() <= ziel {
        return b;
    }
    // Durchsichtige Punkte sind schwarz. Zählten sie voll mit, bekäme das Zeichen einen dunklen Rand.
    for p in b.pixels_mut() {
        let a = u32::from(p.0[3]);
        p.0[..3].iter_mut().for_each(|f| *f = (u32::from(*f) * a / 255) as u8);
    }
    let mut b = image::imageops::resize(&b, ziel, ziel, image::imageops::FilterType::CatmullRom);
    for p in b.pixels_mut().filter(|p| p.0[3] > 0) {
        let a = u32::from(p.0[3]);
        p.0[..3].iter_mut().for_each(|f| *f = (u32::from(*f) * 255 / a).min(255) as u8);
    }
    b
}

/// Breite, Höhe und Punkte in der Reihenfolge Blau, Grün, Rot, Deckkraft. So will sie GPUI auch haben.
fn punkte(zeichen: HICON) -> Option<(u32, u32, Vec<u8>)> {
    let mut info = ICONINFO::default();
    // SAFETY: Beide Bilder aus `info` gehören danach uns und werden unten freigegeben. Der Puffer für
    // GetDIBits ist genau so groß, wie Kopf und Zeilenzahl es verlangen.
    unsafe {
        GetIconInfo(zeichen, &mut info).ok()?;
        let mut m = BITMAP::default();
        let gross = GetObjectW(info.hbmColor.into(), size_of::<BITMAP>() as i32, Some((&raw mut m).cast()));
        let mut daten = vec![];
        if gross > 0 && (1..=256).contains(&m.bmWidth) && (1..=256).contains(&m.bmHeight) {
            daten = vec![0u8; (m.bmWidth * m.bmHeight * 4) as usize];
            let mut kopf = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: m.bmWidth,
                    // Negativ heißt: die oberste Zeile zuerst.
                    biHeight: -m.bmHeight,
                    biPlanes: 1,
                    biBitCount: 32,
                    ..Default::default()
                },
                ..Default::default()
            };
            let dc = GetDC(None);
            let n =
                GetDIBits(dc, info.hbmColor, 0, m.bmHeight as u32, Some(daten.as_mut_ptr().cast()), &mut kopf, DIB_RGB_COLORS);
            ReleaseDC(None, dc);
            // Sehr alte Zeichen haben keine Deckkraft, die wären sonst unsichtbar.
            if n == 0 || daten.chunks_exact(4).all(|p| p[3] == 0) {
                daten.clear();
            }
        }
        let _ = DeleteObject(info.hbmColor.into());
        let _ = DeleteObject(info.hbmMask.into());
        (!daten.is_empty()).then_some((m.bmWidth as u32, m.bmHeight as u32, daten))
    }
}

/// Ordner früherer Testläufe, siehe `system::ordner`. Jünger als eine Stunde läuft vielleicht noch einer.
pub fn proben_aufraeumen() {
    for d in std::fs::read_dir(std::env::temp_dir()).into_iter().flatten().flatten() {
        let name = d.file_name().to_string_lossy().into_owned();
        let nummer = name.strip_prefix("deskpulse-nutzer-").is_some_and(|n| n.parse::<u32>().is_ok());
        let alt = || d.metadata().and_then(|m| m.modified()).is_ok_and(|z| z.elapsed().is_ok_and(|e| e.as_secs() > 3600));
        if nummer && alt() {
            let _ = std::fs::remove_dir_all(d.path());
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn zeichen_werden_sauber_kleiner() {
        // Links rot, rechts durchsichtig.
        let voll = |x| image::Rgba(if x < 24 { [0, 0, 200, 255] } else { [0, 0, 0, 0] });
        let b = super::verkleinern(image::RgbaImage::from_fn(48, 48, |x, _| voll(x)), 20);
        assert_eq!((b.width(), b.height()), (20, 20));
        assert_eq!((b.get_pixel(2, 10).0, b.get_pixel(18, 10).0[3]), ([0, 0, 200, 255], 0));
        // Am Rand wird es durchsichtiger, aber nicht dunkler.
        assert!(b.pixels().filter(|p| p.0[3] > 40).all(|p| p.0[2] > 180), "dunkler Rand");
        assert_eq!(super::verkleinern(image::RgbaImage::new(48, 48), 60).width(), 48);
    }

    #[test]
    fn angehaengt_bleibt_wie_es_war() {
        let quelle = std::env::temp_dir().join(format!("deskpulse-{}.xlsx", std::process::id()));
        std::fs::write(&quelle, "alt").unwrap();
        // Excel hält die Datei offen, lesen dürfen andere trotzdem.
        let offen = std::fs::File::open(&quelle).unwrap();
        let kopie = super::mitnehmen(&quelle).unwrap();
        drop(offen);
        assert_eq!(kopie.file_name(), quelle.file_name());
        std::fs::write(&quelle, "neu").unwrap();
        assert_eq!(std::fs::read(&kopie).unwrap(), b"alt");
        super::kopie_weg(&quelle);
        assert!(quelle.exists(), "was nicht uns gehört, bleibt");
        super::kopie_weg(&kopie);
        assert!(!kopie.exists() && super::mitnehmen(&quelle.with_extension("fehlt")).is_err());
        std::fs::remove_file(quelle).unwrap();
    }

    #[test]
    fn kopiertes_bild_ist_zu_sehen() {
        let mut daten = std::io::Cursor::new(vec![]);
        image::RgbaImage::from_pixel(3, 2, image::Rgba([9, 8, 7, 0])).write_to(&mut daten, image::ImageFormat::Bmp).unwrap();
        let p = super::bild_ablegen(daten.get_ref(), "Bild 1.png").unwrap();
        let b = image::open(&p).unwrap().to_rgba8();
        assert_eq!((b.dimensions(), b.get_pixel(0, 0).0), ((3, 2), [9, 8, 7, 255]));
        super::kopie_weg(&p);
        assert!(super::bild_ablegen(b"kein Bild", "Bild 1.png").is_err());
    }

    #[test]
    fn zeichen_von_windows() {
        let (b, h, d) = {
            let z = super::holen("txt", 30).expect("Windows hat ein Zeichen für Textdateien");
            let g = z.size(0);
            (g.width.0, g.height.0, z.as_bytes(0).map_or(0, <[u8]>::len))
        };
        assert!(b >= 16 && h >= 16 && d == (b * h * 4) as usize);
    }
}
