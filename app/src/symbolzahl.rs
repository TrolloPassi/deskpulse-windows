//! Die Zahl der ungelesenen Mails am Symbol in der Taskleiste.

use crate::stil::{Aussehen, Stil, in_farbe};
use deskpulse_kern::{t, tf};
use std::ptr::null_mut;
use windows::{
    Win32::{
        Foundation::{COLORREF, HWND, RECT},
        Graphics::Gdi::{
            ANTIALIASED_QUALITY, BITMAPINFO, BITMAPINFOHEADER, CreateBitmap, CreateCompatibleDC, CreateDIBSection,
            CreateFontIndirectW, DIB_RGB_COLORS, DT_CENTER, DT_NOCLIP, DT_SINGLELINE, DT_VCENTER, DeleteDC, DeleteObject,
            DrawTextW, FW_BOLD, GdiFlush, LOGFONTW, SelectObject, SetBkMode, SetTextColor, TRANSPARENT,
        },
        System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
        UI::{
            Shell::{ITaskbarList3, TaskbarList},
            WindowsAndMessaging::{CreateIconIndirect, DestroyIcon, GetSystemMetrics, HICON, ICONINFO, SM_CXSMICON},
        },
    },
    core::HSTRING,
};

pub struct Symbolzahl {
    hwnd: HWND,
    leiste: ITaskbarList3,
    zuletzt: Option<usize>,
}

impl Symbolzahl {
    pub fn neu(hwnd: HWND) -> Option<Self> {
        // SAFETY: GPUI hat COM in diesem Faden schon gestartet. Ohne das kommt nur ein Fehler zurück.
        let leiste: ITaskbarList3 = unsafe { CoCreateInstance(&TaskbarList, None, CLSCTX_INPROC_SERVER) }.ok()?;
        // SAFETY: Muss vor allem anderen einmal laufen.
        unsafe { leiste.HrInit() }.ok()?;
        Some(Self { hwnd, leiste, zuletzt: None })
    }

    /// Die Taskleiste ist neu da oder die Größe anders. Beim nächsten Mal gilt alles als geändert.
    pub fn vergessen(&mut self) {
        self.zuletzt = None;
    }

    pub fn zeigen(&mut self, n: usize) {
        if self.zuletzt == Some(n) {
            return;
        }
        // SAFETY: Fragt nur ein Maß ab.
        let b = unsafe { GetSystemMetrics(SM_CXSMICON) }.clamp(16, 64) as usize;
        let bild = if n == 0 { None } else { zeichen(&malen(&text(n), b), b) };
        if n > 0 && bild.is_none() {
            return;
        }
        let satz = HSTRING::from(match n {
            0 => String::new(),
            1 => t!("1 ungelesene Mail").into(),
            n => tf!("{n} ungelesene Mails"; n),
        });
        // SAFETY: Fenster und Bild leben, Windows macht sich eine Kopie. Danach gehört das Bild wieder uns.
        unsafe {
            if self.leiste.SetOverlayIcon(self.hwnd, bild.unwrap_or_default(), &satz).is_ok() {
                self.zuletzt = Some(n);
            }
            if let Some(b) = bild {
                let _ = DestroyIcon(b);
            }
        }
    }
}

/// Mehr als zwei Ziffern kann dort niemand lesen.
fn text(n: usize) -> String {
    if n > 99 { "99+".into() } else { n.to_string() }
}

/// So viel feiner wird gemalt und danach verkleinert, sonst hätte der Kreis Treppen.
const FEIN: usize = 4;

/// Ein Kreis mit dem Text darin, `b` breit und hoch, je Punkt Blau, Grün, Rot und Deckkraft.
fn malen(text: &str, b: usize) -> Vec<u8> {
    let g = b * FEIN;
    let schrift = schriftbild(text, g).unwrap_or_else(|| vec![0; g * g]);
    let s = Stil::neu(Aussehen::Hell);
    let (grund, vorn) = (in_farbe(s.pulse), in_farbe(s.on_pulse));
    let mitte = g as f32 / 2.;
    let mut aus = Vec::with_capacity(b * b * 4);
    for i in 0..b * b {
        let (mut kreis, mut deckt) = (0., 0.);
        for j in 0..FEIN * FEIN {
            let (x, y) = (i % b * FEIN + j % FEIN, i / b * FEIN + j / FEIN);
            let (dx, dy) = (x as f32 + 0.5 - mitte, y as f32 + 0.5 - mitte);
            if dx * dx + dy * dy <= mitte * mitte {
                kreis += 1.;
                deckt += f32::from(schrift[y * g + x]) / 255.;
            }
        }
        let anteil = if kreis > 0. { deckt / kreis } else { 0. };
        let ton = |a: f32, z: f32| ((a + (z - a) * anteil) * 255.).round() as u8;
        let punkt = [ton(grund.b, vorn.b), ton(grund.g, vorn.g), ton(grund.r, vorn.r)];
        aus.extend(punkt);
        aus.push((kreis / (FEIN * FEIN) as f32 * 255.).round() as u8);
    }
    aus
}

/// Der Text weiß auf schwarz in einem Quadrat, je Punkt ein Byte.
fn schriftbild(text: &str, g: usize) -> Option<Vec<u8>> {
    let anteil = [0.82, 0.7, 0.52][text.chars().count().clamp(1, 3) - 1];
    let mut f = LOGFONTW {
        lfHeight: -((g as f32 * anteil) as i32),
        lfWeight: FW_BOLD.0 as i32,
        lfQuality: ANTIALIASED_QUALITY,
        ..Default::default()
    };
    for (z, c) in f.lfFaceName.iter_mut().zip("Segoe UI".encode_utf16()) {
        *z = c;
    }
    let kopf = BITMAPINFOHEADER {
        biSize: size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: g as i32,
        // Negativ heißt, die oberste Zeile kommt zuerst.
        biHeight: -(g as i32),
        biPlanes: 1,
        biBitCount: 32,
        ..Default::default()
    };
    let info = BITMAPINFO { bmiHeader: kopf, ..Default::default() };
    // SAFETY: Alles hier Angelegte räumt derselbe Block wieder ab. `daten` zeigt auf g * g Punkte zu je vier Byte
    // und gilt, bis das Bild gelöscht ist.
    unsafe {
        let dc = CreateCompatibleDC(None);
        let mut daten = null_mut();
        let Ok(bild) = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut daten, None, 0) else {
            let _ = DeleteDC(dc);
            return None;
        };
        let schrift = CreateFontIndirectW(&f);
        let (altes_bild, alte_schrift) = (SelectObject(dc, bild.into()), SelectObject(dc, schrift.into()));
        SetTextColor(dc, COLORREF(0x00FF_FFFF));
        SetBkMode(dc, TRANSPARENT);
        let mut platz = RECT { left: 0, top: 0, right: g as i32, bottom: g as i32 };
        let mut zeichen: Vec<u16> = text.encode_utf16().collect();
        DrawTextW(dc, &mut zeichen, &mut platz, DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOCLIP);
        let _ = GdiFlush();
        let aus = std::slice::from_raw_parts(daten.cast::<u8>(), g * g * 4).chunks_exact(4).map(|p| p[1]).collect();
        SelectObject(dc, altes_bild);
        SelectObject(dc, alte_schrift);
        let _ = DeleteObject(bild.into());
        let _ = DeleteObject(schrift.into());
        let _ = DeleteDC(dc);
        Some(aus)
    }
}

fn zeichen(punkte: &[u8], b: usize) -> Option<HICON> {
    let maske = vec![0u8; b.div_ceil(16) * 2 * b];
    // SAFETY: Beide Felder sind so groß, wie Breite, Höhe und Tiefe es verlangen. Windows kopiert sie.
    unsafe {
        let farbe = CreateBitmap(b as i32, b as i32, 1, 32, Some(punkte.as_ptr().cast()));
        let maske = CreateBitmap(b as i32, b as i32, 1, 1, Some(maske.as_ptr().cast()));
        let i = ICONINFO { fIcon: true.into(), xHotspot: 0, yHotspot: 0, hbmMask: maske, hbmColor: farbe };
        let aus = CreateIconIndirect(&i).ok();
        let _ = DeleteObject(farbe.into());
        let _ = DeleteObject(maske.into());
        aus
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mehr_als_zwei_ziffern_nie() {
        assert_eq!([1, 99, 100, 6047].map(text), ["1", "99", "99+", "99+"]);
    }

    #[test]
    fn zahl_steht_im_kreis() {
        for b in [16, 20, 24, 32] {
            let bilder = ["1", "8", "42", "99+"].map(|t| malen(t, b));
            for (i, bild) in bilder.iter().enumerate() {
                assert_eq!(bild.len(), b * b * 4);
                assert_eq!(bild[3], 0, "die Ecke ist frei");
                assert_eq!(bild[(b / 2 * b + b / 2) * 4 + 3], 255, "die Mitte deckt");
                assert!(bilder.iter().skip(i + 1).all(|a| a != bild), "jede Zahl sieht anders aus");
            }
        }
        assert!(zeichen(&malen("7", 16), 16).map(|i| unsafe { DestroyIcon(i) }).is_some_and(|r| r.is_ok()));
    }
}
