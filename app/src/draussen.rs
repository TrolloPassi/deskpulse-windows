//! Alles, was DeskPulse verlässt: Programme, Browser, Zwischenablage, Dateifenster. Es geht nur hier durch,
//! damit ein virtueller Nutzer (`nutzer.rs`) nichts davon wirklich auslöst.

use futures::{FutureExt as _, channel::oneshot, future::LocalBoxFuture};
use gpui_kit::*;
use std::{
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering::Relaxed},
};

static ZU: AtomicBool = AtomicBool::new(false);

/// Ab jetzt geht nichts mehr hinaus. Zurück lässt es sich nicht stellen.
pub fn sperren() {
    ZU.store(true, Relaxed);
}

pub fn gesperrt() -> bool {
    ZU.load(Relaxed)
}

pub fn kopieren(text: String, cx: &mut App) {
    if !gesperrt() {
        cx.write_to_clipboard(ClipboardItem::new_string(text));
    }
}

/// Nur Webadressen. Windows würde sonst auch Programme und Dateien starten.
pub fn im_browser(adresse: &str, cx: &mut App) {
    if !gesperrt() && deskpulse_kern::text::host(adresse).is_some() {
        cx.open_url(adresse);
    }
}

/// Eine Seite des Projekts auf GitHub. `seite` steht immer fest im Programm.
pub fn projekt(seite: &'static str, cx: &mut App) {
    im_browser(&format!("{}{seite}", deskpulse_konto::neues::PROJEKT), cx);
}

pub fn oeffnen(pfad: &Path, cx: &mut App) {
    let name = pfad.file_name().map_or(String::new(), |n| n.to_string_lossy().into_owned());
    // Ordner haben keine Endung. Alles andere prüft schon, wer hier ruft, doppelt schadet nicht.
    if !gesperrt() && (pfad.is_dir() || !deskpulse_kern::datei::ausfuehrbar(&name)) {
        cx.open_with_system(pfad);
    }
}

type Wahl<T> = LocalBoxFuture<'static, Option<T>>;

/// Fragt nach Dateien oder einem Ordner. Nichts, wenn jemand abbricht.
pub fn waehlen(was: PathPromptOptions, cx: &mut App) -> Wahl<Vec<PathBuf>> {
    if gesperrt() {
        let da = probeordner().and_then(|o| {
            let datei = o.join("Gewählt.txt");
            std::fs::write(&datei, "Probe").ok()?;
            Some(vec![if was.files { datei } else { o }])
        });
        return async { da }.boxed_local();
    }
    flach(cx.prompt_for_paths(was))
}

/// Fragt, wohin etwas gespeichert werden soll.
pub fn speicherort(ordner: &Path, name: &str, cx: &mut App) -> Wahl<PathBuf> {
    if gesperrt() {
        let da = probeordner().map(|o| o.join(name));
        return async { da }.boxed_local();
    }
    flach(cx.prompt_for_new_path(ordner, Some(name)))
}

/// Der virtuelle Nutzer wählt immer hier. Sein Ordner verschwindet nach dem Lauf. Wer nur zuschaut, bricht ab.
fn probeordner() -> Option<PathBuf> {
    let o = crate::system::ordner().filter(|_| crate::nutzer::laeuft())?.join("gespeichert");
    std::fs::create_dir_all(&o).ok()?;
    Some(o)
}

fn flach<T: 'static>(frage: oneshot::Receiver<Result<Option<T>>>) -> Wahl<T> {
    async move { frage.await.ok()?.ok()? }.boxed_local()
}

#[cfg(test)]
mod tests {
    /// Die Bibliothek öffnet Links in Texten von sich aus, auch `file:`. Jeder Text braucht unsere Rückfrage.
    #[test]
    fn jeder_text_fragt_vor_links() {
        let mut offen = vec![std::path::PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/src"))];
        let mut texte_da = 0;
        while let Some(pfad) = offen.pop() {
            if pfad.is_dir() {
                offen.extend(std::fs::read_dir(&pfad).unwrap().map(|e| e.unwrap().path()));
                continue;
            }
            let Ok(t) = std::fs::read_to_string(&pfad) else { continue };
            let zaehle = |teile: [&str; 2]| t.matches(&teile.concat()).count();
            let texte = zaehle(["TextView::", "html("]) + zaehle(["TextView::", "markdown("]) + zaehle(["TextView::", "new("]);
            texte_da += texte;
            assert_eq!(texte, zaehle([".on_link", "_click("]), "{}", pfad.display());
            if !pfad.ends_with("draussen.rs") {
                assert_eq!(zaehle(["cx.open", "_url("]) + zaehle(["cx.open_with", "_system("]), 0, "{}", pfad.display());
            }
        }
        assert!(texte_da > 1);
    }
}
