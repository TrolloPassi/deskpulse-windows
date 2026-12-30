//! Die Seiten der Druckvorschau. Edge macht aus der Mail ein PDF, Windows malt daraus Bilder.

use anyhow::{Context as _, Result};
use deskpulse_kern::t;
use gpui_kit::RenderImage;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use windows::{
    Data::Pdf::{PdfDocument, PdfPageRenderOptions},
    Storage::Streams::{DataReader, DataWriter, InMemoryRandomAccessStream},
    Win32::Graphics::Printing::{
        EnumPrintersW, GetDefaultPrinterW, PRINTER_ENUM_CONNECTIONS, PRINTER_ENUM_LOCAL, PRINTER_INFO_4W,
    },
    Win32::System::Threading::{GetCurrentProcess, TerminateProcess},
    core::{PCWSTR, PWSTR},
};

/// So breit malt Windows die Seite höchstens, sonst braucht sie zu viel Speicher.
const FEIN: u32 = 3600;

/// Mehr nimmt die Vorschau nicht an. Drucken geht dann trotzdem.
pub const GRENZE: usize = 200 << 20;

/// Was neben der Vorschau eingestellt ist.
#[derive(Clone, PartialEq, Debug)]
pub struct Wie {
    /// Ohne gilt der Standarddrucker von Windows.
    pub drucker: Option<String>,
    pub kopien: i32,
    /// So, wie Edge es will: „1-3,5“. Leer heißt alle.
    pub seiten: String,
    pub quer: bool,
}

/// Mehr Kopien am Stück will niemand aus Versehen.
pub const KOPIEN: i32 = 99;

/// Alle Drucker, die Windows kennt, und welcher davon der Standard ist. Fragt keinen Drucker im Netz.
pub fn drucker() -> (Vec<String>, Option<String>) {
    let art = PRINTER_ENUM_LOCAL | PRINTER_ENUM_CONNECTIONS;
    let (mut noetig, mut zahl) = (0, 0);
    // SAFETY: Der erste Aufruf fragt nur, wie viel Platz es braucht.
    let _ = unsafe { EnumPrintersW(art, PCWSTR::null(), 4, None, &mut noetig, &mut zahl) };
    // In Achterblöcken, damit die Zeiger darin richtig liegen.
    let mut platz = vec![0u64; (noetig as usize).div_ceil(8)];
    let mut namen = vec![];
    if !platz.is_empty() {
        // SAFETY: Derselbe Speicher als Bytes. Windows schreibt höchstens so viel und sagt, wie viele Einträge es sind.
        unsafe {
            let bytes = std::slice::from_raw_parts_mut(platz.as_mut_ptr().cast::<u8>(), platz.len() * 8);
            if EnumPrintersW(art, PCWSTR::null(), 4, Some(bytes), &mut noetig, &mut zahl).is_ok() {
                let alle = std::slice::from_raw_parts(platz.as_ptr().cast::<PRINTER_INFO_4W>(), zahl as usize);
                namen = alle.iter().filter_map(|p| p.pPrinterName.to_string().ok()).collect();
            }
        }
    }
    namen.sort_by_key(|n| n.to_lowercase());
    let mut puffer = [0u16; 512];
    let mut lang = puffer.len() as u32;
    // SAFETY: Der Puffer ist so lang wie angegeben.
    let da = unsafe { GetDefaultPrinterW(Some(PWSTR(puffer.as_mut_ptr())), &mut lang) }.as_bool();
    let standard = da.then(|| String::from_utf16_lossy(&puffer[..(lang as usize).saturating_sub(1)]));
    (namen, standard)
}

/// Liest „1-3, 5“. Leer heißt alle, nichts heißt, dass es so nicht geht.
pub fn seiten_lesen(text: &str, seiten: u32) -> Option<String> {
    if text.trim().is_empty() {
        return Some(String::new());
    }
    let teile = text.split([',', ';']).map(|teil| {
        let (von, bis) = teil.split_once(['-', '–']).unwrap_or((teil, teil));
        let (von, bis) = (von.trim().parse::<u32>().ok()?, bis.trim().parse::<u32>().ok()?);
        (1 <= von && von <= bis && bis <= seiten).then(|| if von == bis { von.to_string() } else { format!("{von}-{bis}") })
    });
    Some(teile.collect::<Option<Vec<_>>>()?.join(","))
}

pub struct Heft {
    pdf: PdfDocument,
    pub seiten: u32,
}

/// Ob Windows seinen Baustein für PDF schon geladen hat.
static PDF_DA: AtomicBool = AtomicBool::new(false);

/// Ganz zum Schluss, wenn alles gesichert ist. `Windows.Data.Pdf` räumt beim Beenden zu spät auf und stürzt dabei
/// in der Grafik ab. Nach einer Vorschau endet die App darum, ohne dass die Bausteine noch einmal drankommen.
pub fn ende() {
    if PDF_DA.load(Ordering::Relaxed) {
        // SAFETY: Beendet nur die App selbst.
        let _ = unsafe { TerminateProcess(GetCurrentProcess(), 0) };
    }
}

impl Heft {
    /// Wartet auf Windows, darum nie im Faden des Fensters.
    pub fn neu(daten: &[u8]) -> Result<Self> {
        PDF_DA.store(true, Ordering::Relaxed);
        let strom = InMemoryRandomAccessStream::new()?;
        let hinein = DataWriter::CreateDataWriter(&strom)?;
        hinein.WriteBytes(daten)?;
        hinein.StoreAsync()?.join()?;
        hinein.DetachStream()?;
        strom.Seek(0)?;
        let pdf = PdfDocument::LoadFromStreamAsync(&strom)?.join()?;
        let seiten = pdf.PageCount()?;
        anyhow::ensure!(seiten > 0, t!("keine Seiten"));
        Ok(Self { pdf, seiten })
    }

    /// Seite `n`, gezählt ab 0, so breit wie verlangt.
    pub fn bild(&self, n: u32, breite: u32) -> Result<Arc<RenderImage>> {
        let seite = self.pdf.GetPage(n)?;
        let wie = PdfPageRenderOptions::new()?;
        // Windows malt kleine Schrift grob. Feiner gemalt und dann verkleinert wird sie glatt.
        let feiner = (FEIN / breite.max(1)).clamp(1, 3);
        wie.SetDestinationWidth(breite * feiner)?;
        // Papier bleibt weiß, auch wenn Windows auf hohem Kontrast steht.
        wie.SetIsIgnoringHighContrast(true)?;
        let strom = InMemoryRandomAccessStream::new()?;
        seite.RenderWithOptionsToStreamAsync(&strom, &wie)?.join()?;
        let heraus = DataReader::CreateDataReader(&strom.GetInputStreamAt(0)?)?;
        let mut png = vec![0; heraus.LoadAsync(u32::try_from(strom.Size()?)?)?.join()? as usize];
        heraus.ReadBytes(&mut png)?;
        let mut bild =
            image::load_from_memory_with_format(&png, image::ImageFormat::Png).context(t!("Bild der Seite"))?.to_rgba8();
        let hoch = (bild.height() / feiner).max(1);
        bild = image::imageops::resize(&bild, breite, hoch, image::imageops::FilterType::CatmullRom);
        // GPUI will Blau, Grün, Rot.
        bild.pixels_mut().for_each(|p| p.0.swap(0, 2));
        Ok(Arc::new(RenderImage::new(vec![image::Frame::new(bild)])))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seiten_wie_getippt() {
        let l = |t| seiten_lesen(t, 6);
        assert_eq!(l("  ").as_deref(), Some(""));
        assert_eq!(l("1-3, 5").as_deref(), Some("1-3,5"));
        assert_eq!(l("2 – 4;6").as_deref(), Some("2-4,6"));
        for falsch in ["0", "7", "3-1", "2-", "a", "1,,2", "1-2-3", "99999999999"] {
            assert_eq!(l(falsch), None, "{falsch}");
        }
    }

    #[test]
    fn drucker_ohne_absturz() {
        // Welche es gibt, hängt vom PC ab. Leere Namen gibt es nie.
        let (alle, standard) = drucker();
        assert!(alle.iter().all(|n| !n.is_empty()) && standard.is_none_or(|n| !n.is_empty()));
    }

    #[test]
    fn seiten_werden_bilder() {
        // Zwei leere Seiten, 200 mal 100 Punkte. Die Tabelle am Ende baut sich jeder Leser selbst.
        let pdf = b"%PDF-1.4\n1 0 obj<</Type/Catalog/Pages 2 0 R>>endobj\n\
            2 0 obj<</Type/Pages/Kids[3 0 R 4 0 R]/Count 2>>endobj\n\
            3 0 obj<</Type/Page/Parent 2 0 R/MediaBox[0 0 200 100]>>endobj\n\
            4 0 obj<</Type/Page/Parent 2 0 R/MediaBox[0 0 200 100]>>endobj\ntrailer<</Root 1 0 R/Size 5>>\n%%EOF";
        let h = Heft::neu(pdf).unwrap();
        assert_eq!(h.seiten, 2);
        let g = h.bild(1, 400).unwrap().size(0);
        assert_eq!((g.width.0, g.height.0), (400, 200));
        assert!(h.bild(2, 400).is_err() && Heft::neu(b"kein PDF").is_err());
    }
}
