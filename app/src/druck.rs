//! Die Seiten der Druckvorschau. Edge macht aus der Mail ein PDF, Windows malt daraus Bilder.

use anyhow::{Context as _, Result};
use deskpulse_kern::t;
use gpui_kit::RenderImage;
use std::sync::Arc;
use windows::{
    Data::Pdf::{PdfDocument, PdfPageRenderOptions},
    Storage::Streams::{DataReader, DataWriter, InMemoryRandomAccessStream},
};

/// Mehr nimmt die Vorschau nicht an. Drucken geht dann trotzdem.
pub const GRENZE: usize = 200 << 20;

pub struct Heft {
    pdf: PdfDocument,
    pub seiten: u32,
}

impl Heft {
    /// Wartet auf Windows, darum nie im Faden des Fensters.
    pub fn neu(daten: &[u8]) -> Result<Self> {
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
        wie.SetDestinationWidth(breite)?;
        // Papier bleibt weiß, auch wenn Windows auf hohem Kontrast steht.
        wie.SetIsIgnoringHighContrast(true)?;
        let strom = InMemoryRandomAccessStream::new()?;
        seite.RenderWithOptionsToStreamAsync(&strom, &wie)?.join()?;
        let heraus = DataReader::CreateDataReader(&strom.GetInputStreamAt(0)?)?;
        let mut png = vec![0; heraus.LoadAsync(u32::try_from(strom.Size()?)?)?.join()? as usize];
        heraus.ReadBytes(&mut png)?;
        let mut bild =
            image::load_from_memory_with_format(&png, image::ImageFormat::Png).context(t!("Bild der Seite"))?.to_rgba8();
        // GPUI will Blau, Grün, Rot.
        bild.pixels_mut().for_each(|p| p.0.swap(0, 2));
        Ok(Arc::new(RenderImage::new(vec![image::Frame::new(bild)])))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
