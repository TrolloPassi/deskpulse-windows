//! Ein abgeschottetes WebView2, nur für den Text einer HTML-Mail.
//!
//! Skripte sind aus, jede Anfrage ins Netz wird abgelehnt, ein Klick auf einen Link meldet nur, wohin er ginge.
//! Es startet mit der ersten gestalteten Mail und bleibt dann bereit, damit die nächste sofort da ist.

use crate::{druck::Wie, system};
use anyhow::{Context as _, Result};
use deskpulse_kern::t;
use deskpulse_kern::{farbe::Farbe, html};
use futures::channel::mpsc::UnboundedSender;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};
use webview2_com::{Microsoft::Web::WebView2::Win32::*, *};
use windows::{
    Win32::Foundation::{HWND, RECT},
    Win32::System::Com::IStream,
    Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook},
    Win32::UI::Input::KeyboardAndMouse::EnableWindow,
    Win32::UI::Shell::SHCreateMemStream,
    Win32::UI::WindowsAndMessaging::{
        EVENT_SYSTEM_CAPTUREEND, EVENT_SYSTEM_CAPTURESTART, FindWindowExW, GetClassNameW, IsWindow, WINEVENT_OUTOFCONTEXT,
    },
    core::{HSTRING, Interface as _, PCWSTR, PWSTR, w},
};

/// Was das WebView2 der App meldet.
pub enum Meldung {
    Fertig,
    Fehler(String),
    /// Ein Prozess von Edge ist weg. Ohne Neustart bliebe die Mail leer.
    Weg,
    /// Tab läuft hinten oder vorne aus der Mail hinaus.
    Hinaus {
        vor: bool,
    },
    /// Strg mit einer Ziffer, damit der Wechsel auch in der Mail geht.
    Bereich(usize),
    /// Ein Kürzel der App, gedrückt mitten in der Mail.
    Taste(&'static str),
    Zurueck,
    /// Jemand hat auf einen Link geklickt. Geöffnet wird er hier nicht.
    Link(String),
    /// Die Seite als PDF, für die Vorschau. Leer, wenn es nicht ging.
    Pdf(Vec<u8>),
    /// Der Drucker hat die Seiten, oder er nimmt sie gerade nicht.
    Gedruckt(bool),
}

/// Was die App auch dann kennt, wenn die Tastatur in der Mail ist. Kopieren und Alles markieren bleiben dort.
fn kuerzel(taste: u32, strg: bool, umschalt: bool) -> Option<&'static str> {
    Some(match (strg, umschalt, taste) {
        (false, false, 0x70) => "f1",
        (false, false, 0x72) => "f3",
        (false, false, 0x2E) => "delete",
        (false, false, 0x08) => "backspace",
        (false, false, 0x2D) => "insert",
        (true, false, 0x4E) => "ctrl-n",
        (true, false, 0x52) => "ctrl-r",
        (true, true, 0x52) => "ctrl-shift-r",
        (true, false, 0x46) => "ctrl-f",
        (true, false, 0x50) => "ctrl-p",
        (true, false, 0x55) => "ctrl-u",
        (true, false, 0x51) => "ctrl-q",
        (true, false, 0x45) => "ctrl-e",
        (true, false, 0x5A) => "ctrl-z",
        (true, true, 0x56) => "ctrl-shift-v",
        (true, true, 0x49) => "ctrl-shift-i",
        (true, true, 0x42) => "ctrl-shift-b",
        (true, _, 0xBB | 0x6B) => "ctrl-+",
        (true, _, 0xBD | 0x6D) => "ctrl--",
        (true, false, 0x30 | 0x60) => "ctrl-0",
        _ => return None,
    })
}

/// Was vom Menü des Browsers bleibt. Speichern, Suchen im Netz und Öffnen gehören nicht in eine Mail.
const MENUE_BLEIBT: [&str; 3] = ["copy", "copyLinkLocation", "selectAll"];
/// Was dazukommt, mit dem Kürzel, das es auslöst.
const MENUE_DAZU: [(&str, &str); 4] =
    [("Antworten", "ctrl-r"), ("Allen antworten", "ctrl-shift-r"), ("Weiterleiten", "ctrl-f"), ("Drucken …", "ctrl-p")];

/// Das Menü auf Rechtsklick. Es kommt vom WebView2 selbst, denn unseres läge darunter.
fn menue(
    umgebung: &ICoreWebView2Environment,
    web: &ICoreWebView2,
    hwnd: HWND,
    melden: &UnboundedSender<Meldung>,
) -> windows::core::Result<()> {
    let (umgebung, web): (ICoreWebView2Environment9, ICoreWebView2_11) = (umgebung.cast()?, web.cast()?);
    let mut marke = 0;
    unsafe {
        let mut dazu = vec![umgebung.CreateContextMenuItem(w!(""), None, COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_SEPARATOR)?];
        for (text, taste) in MENUE_DAZU {
            let text = t!(text);
            let punkt =
                umgebung.CreateContextMenuItem(&HSTRING::from(text), None, COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_COMMAND)?;
            let m = melden.clone();
            punkt.add_CustomItemSelected(
                &CustomItemSelectedEventHandler::create(Box::new(move |_, _| {
                    system::tastatur_zurueck(hwnd);
                    let _ = m.unbounded_send(Meldung::Taste(taste));
                    Ok(())
                })),
                &mut marke,
            )?;
            dazu.push(punkt);
        }
        web.add_ContextMenuRequested(
            &ContextMenuRequestedEventHandler::create(Box::new(move |_, a| {
                let Some(a) = a else { return Ok(()) };
                // Geht hier etwas schief, kommt lieber gar kein Menü als das ganze vom Browser.
                a.SetHandled(true)?;
                let alle = a.MenuItems()?;
                let mut n = 0;
                alle.Count(&mut n)?;
                for i in (0..n).rev() {
                    let mut name = PWSTR::null();
                    alle.GetValueAtIndex(i)?.Name(&mut name)?;
                    if !MENUE_BLEIBT.contains(&take_pwstr(name).as_str()) {
                        alle.RemoveValueAtIndex(i)?;
                        n -= 1;
                    }
                }
                for p in dazu.iter().skip(usize::from(n == 0)) {
                    alle.InsertValueAtIndex(n, p)?;
                    n += 1;
                }
                a.SetHandled(false)
            })),
            &mut marke,
        )?;
        web.Settings()?.SetAreDefaultContextMenusEnabled(true)
    }
}

/// Eine fertige Seite und wie sie aussehen soll.
pub struct Seite {
    pub html: String,
    pub grund: Farbe,
    /// Die Mail bringt eigene Farben fürs Dunkle mit und soll sie benutzen.
    pub eigenes_dunkel: bool,
    pub bilder: bool,
    /// Feste Breite der Mail. Passt sie nicht, wird sie kleiner gezeigt.
    pub breite: Option<f32>,
}

/// Diesen Server gibt es nicht und kann es nicht geben. Die Seite kommt aus dem Speicher, so darf
/// sie auch größer sein als 2 MB, mehr nähme `NavigateToString` nicht.
const ORT: &str = "https://mail.deskpulse.invalid/";

#[derive(Clone)]
pub struct Browser(Rc<Innen>);

struct Innen {
    steuerung: RefCell<Option<ICoreWebView2Controller>>,
    platz: Cell<RECT>,
    /// Bildpunkte je Pixel, zum Beispiel 1,5.
    massstab: Cell<f32>,
    sichtbar: Cell<bool>,
    seite: RefCell<Seite>,
    /// Jede Seite hat ihre Nummer. Nur die neueste darf laden.
    nummer: Cell<u32>,
}

impl Drop for Innen {
    fn drop(&mut self) {
        if let Some(s) = self.steuerung.borrow_mut().take() {
            let _ = unsafe { s.Close() };
        }
    }
}

impl Browser {
    /// Kehrt sofort zurück. Das WebView2 meldet sich, wenn die Seite steht.
    pub fn neu(hwnd: HWND, seite: Seite, melden: UnboundedSender<Meldung>) -> Self {
        let innen = Rc::new(Innen {
            steuerung: RefCell::default(),
            platz: Cell::default(),
            massstab: Cell::new(1.),
            sichtbar: Cell::new(false),
            seite: RefCell::new(seite),
            nummer: Cell::new(1),
        });
        if let Err(fehler) = starten(&innen, hwnd, melden.clone()) {
            let _ = melden.unbounded_send(Meldung::Fehler(fehler.to_string()));
        }
        Self(innen)
    }

    /// Zeigt eine andere Mail. Startet das WebView2 noch, nimmt es gleich diese.
    pub fn laden(&self, seite: Seite) -> windows::core::Result<()> {
        *self.0.seite.borrow_mut() = seite;
        self.0.nummer.set(self.0.nummer.get() + 1);
        self.0.einpassen();
        self.0.los()
    }

    pub fn platzieren(&self, platz: RECT, massstab: f32) {
        self.0.massstab.set(massstab);
        if self.0.platz.replace(platz) != platz {
            self.0.einpassen();
        }
    }

    /// Das WebView2 liegt über allem, was wir zeichnen. Für ein Menü muss es kurz weg.
    pub fn zeigen(&self, an: bool) {
        if self.0.sichtbar.replace(an) == an {
            return;
        }
        if let Some(s) = &*self.0.steuerung.borrow() {
            let _ = unsafe { s.SetIsVisible(an) };
        }
    }

    /// Öffnet das Druckfenster von Windows. Gedruckt wird erst, wenn dort jemand auf „Drucken" geht.
    pub fn drucken(&self) -> windows::core::Result<()> {
        let s = self.0.steuerung.borrow().clone().ok_or_else(windows::core::Error::empty)?;
        unsafe { s.CoreWebView2()?.cast::<ICoreWebView2_16>()?.ShowPrintUI(COREWEBVIEW2_PRINT_DIALOG_KIND_SYSTEM) }
    }

    /// A4, so wie es auch das Druckfenster vorgibt.
    fn papier(&self, quer: bool) -> windows::core::Result<(ICoreWebView2_16, ICoreWebView2PrintSettings)> {
        let s = self.0.steuerung.borrow().clone().ok_or_else(windows::core::Error::empty)?;
        unsafe {
            let web = s.CoreWebView2()?.cast::<ICoreWebView2_16>()?;
            let wie = web.Environment()?.cast::<ICoreWebView2Environment6>()?.CreatePrintSettings()?;
            // In Zoll. Quer dreht Edge das Blatt selbst.
            wie.SetPageWidth(8.27)?;
            wie.SetPageHeight(11.69)?;
            wie.SetOrientation(if quer {
                COREWEBVIEW2_PRINT_ORIENTATION_LANDSCAPE
            } else {
                COREWEBVIEW2_PRINT_ORIENTATION_PORTRAIT
            })?;
            Ok((web, wie))
        }
    }

    /// Druckt sofort, ohne Fenster dazwischen.
    pub fn gleich_drucken(&self, was: &Wie, melden: UnboundedSender<Meldung>) -> windows::core::Result<()> {
        let (web, wie) = self.papier(was.quer)?;
        unsafe {
            let mehr = wie.cast::<ICoreWebView2PrintSettings2>()?;
            if let Some(d) = &was.drucker {
                mehr.SetPrinterName(&HSTRING::from(d.as_str()))?;
            }
            mehr.SetCopies(was.kopien)?;
            mehr.SetPageRanges(&HSTRING::from(was.seiten.as_str()))?;
            let fertig = PrintCompletedHandler::create(Box::new(move |ergebnis, stand| {
                let gut = ergebnis.is_ok() && stand == COREWEBVIEW2_PRINT_STATUS_SUCCEEDED;
                let _ = melden.unbounded_send(Meldung::Gedruckt(gut));
                Ok(())
            }));
            web.Print(&wie, &fertig)
        }
    }

    /// Macht aus der Seite ein PDF, mit demselben Papier wie beim Drucken.
    pub fn als_pdf(&self, quer: bool, melden: UnboundedSender<Meldung>) -> windows::core::Result<()> {
        let (web, wie) = self.papier(quer)?;
        unsafe {
            let fertig = PrintToPdfStreamCompletedHandler::create(Box::new(move |ergebnis, strom| {
                let pdf = ergebnis.ok().and(strom).and_then(|s| lesen(&s)).unwrap_or_default();
                let _ = melden.unbounded_send(Meldung::Pdf(pdf));
                Ok(())
            }));
            web.PrintToPdfStream(&wie, &fertig)
        }
    }

    pub fn fokus(&self, vorwaerts: bool) {
        if let Some(s) = &*self.0.steuerung.borrow() {
            let grund = if vorwaerts { COREWEBVIEW2_MOVE_FOCUS_REASON_NEXT } else { COREWEBVIEW2_MOVE_FOCUS_REASON_PREVIOUS };
            let _ = unsafe { s.MoveFocus(grund) };
        }
    }
}

/// Alles aus dem Strom, solange es nicht zu viel ist.
fn lesen(strom: &IStream) -> Option<Vec<u8>> {
    let (mut alles, mut stueck) = (vec![], vec![0u8; 1 << 16]);
    loop {
        let mut n = 0;
        // SAFETY: Der Platz gehört uns und ist so groß wie angegeben.
        unsafe { strom.Read(stueck.as_mut_ptr().cast(), stueck.len() as u32, Some(&mut n)) }.ok().ok()?;
        if n == 0 {
            return Some(alles);
        }
        alles.extend_from_slice(&stueck[..n as usize]);
        if alles.len() > crate::druck::GRENZE {
            return None;
        }
    }
}

impl Innen {
    fn adresse(&self) -> String {
        format!("{ORT}{}", self.nummer.get())
    }

    fn los(&self) -> windows::core::Result<()> {
        let Some(s) = self.steuerung.borrow().clone() else { return Ok(()) };
        let (grund, dunkel) = {
            let seite = self.seite.borrow();
            (seite.grund, seite.eigenes_dunkel)
        };
        let b = |x: f32| (x * 255.).round() as u8;
        unsafe {
            // Ohne das blitzt vor jeder Mail kurz Weiß auf.
            s.cast::<ICoreWebView2Controller2>()?.SetDefaultBackgroundColor(COREWEBVIEW2_COLOR {
                A: 255,
                R: b(grund.r),
                G: b(grund.g),
                B: b(grund.b),
            })?;
            let web = s.CoreWebView2()?;
            // Fehlt nur in sehr alten Fassungen von WebView2.
            if let Ok(w) = web.cast::<ICoreWebView2_13>() {
                w.Profile()?.SetPreferredColorScheme(if dunkel {
                    COREWEBVIEW2_PREFERRED_COLOR_SCHEME_DARK
                } else {
                    COREWEBVIEW2_PREFERRED_COLOR_SCHEME_LIGHT
                })?;
            }
            web.Navigate(&HSTRING::from(self.adresse()))
        }
    }

    fn einpassen(&self) {
        if let Some(s) = &*self.steuerung.borrow() {
            let p = self.platz.get();
            let platz = (p.right - p.left) as f32 / self.massstab.get().max(0.5);
            // Die Größe aus den Einstellungen gilt auch hier. Eine breite Mail wird höchstens so groß, dass sie noch passt.
            let gross = crate::stil::massstab();
            // Dazu kommen die Ränder in und um die Mail.
            let zoom = self.seite.borrow().breite.map_or(gross, |b| (platz / (b + 106.)).clamp(0.6_f32.min(gross), gross));
            let _ = unsafe { s.SetBounds(p).and_then(|()| s.SetZoomFactor(f64::from(zoom))) };
        }
    }
}

fn starten(innen: &Rc<Innen>, hwnd: HWND, melden: UnboundedSender<Meldung>) -> Result<()> {
    let ordner = system::ordner().context(t!("Kein Platz für die Dateien von WebView2"))?.join("webview");
    let innen = Rc::downgrade(innen);
    let fehler = melden.clone();
    let umgebung = CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(move |ergebnis, umgebung| {
        // Ist die Mail schon wieder zu, gibt es nichts mehr zu tun.
        if innen.upgrade().is_none() {
            return Ok(());
        }
        let Some(umgebung) = ergebnis.ok().and(umgebung) else {
            let _ = fehler.unbounded_send(Meldung::Fehler(t!("WebView2 startet nicht.").into()));
            return Ok(());
        };
        let fertig = CreateCoreWebView2ControllerCompletedHandler::create(Box::new({
            let umgebung = umgebung.clone();
            move |ergebnis, steuerung| {
                let Some(steuerung) = ergebnis.ok().and(steuerung) else {
                    let _ = fehler.unbounded_send(Meldung::Fehler(t!("WebView2 startet nicht.").into()));
                    return Ok(());
                };
                let Some(innen) = innen.upgrade() else {
                    return unsafe { steuerung.Close() };
                };
                if let Err(f) = einrichten(&innen, &umgebung, &steuerung, hwnd, &melden) {
                    let _ = unsafe { steuerung.Close() };
                    let _ = fehler.unbounded_send(Meldung::Fehler(f.message()));
                    return Ok(());
                }
                let _ = unsafe { steuerung.SetIsVisible(innen.sichtbar.get()) };
                *innen.steuerung.borrow_mut() = Some(steuerung);
                innen.einpassen();
                if let Err(f) = innen.los() {
                    let _ = fehler.unbounded_send(Meldung::Fehler(f.message()));
                }
                Ok(())
            }
        }));
        unsafe { umgebung.CreateCoreWebView2Controller(hwnd, &fertig) }
    }));
    unsafe {
        CreateCoreWebView2EnvironmentWithOptions(
            PCWSTR::null(),
            &HSTRING::from(ordner.as_path()),
            None::<&ICoreWebView2EnvironmentOptions>,
            &umgebung,
        )
    }
    .context(t!("WebView2 ist nicht installiert"))
}

thread_local! {
    /// Die Fenster, in denen Edge zeichnet.
    static KACHELN: RefCell<Vec<HWND>> = const { RefCell::new(Vec::new()) };
}

/// Über der Mail sucht Windows beim Ziehen nur in Edge nach einer Ablage, und das nimmt nichts an. Solange irgendwo etwas
/// gezogen wird, ist das Fenster von Edge darum für die Maus nicht da, und die Datei landet bei uns. Zu sehen ist davon nichts.
fn beim_ziehen_weg(hwnd: HWND) {
    KACHELN.with_borrow_mut(|k| unsafe {
        if k.is_empty() {
            SetWinEventHook(
                EVENT_SYSTEM_CAPTURESTART,
                EVENT_SYSTEM_CAPTUREEND,
                None,
                Some(maus_gefangen),
                0,
                0,
                WINEVENT_OUTOFCONTEXT,
            );
        } else {
            // Einer bleibt stehen, damit nicht noch einmal gehorcht wird.
            let erste = k[0];
            k.retain(|&f| f == erste || IsWindow(Some(f)).as_bool());
        }
        let mut vorige = None;
        while let Ok(f) = FindWindowExW(Some(hwnd), vorige, w!("Chrome_WidgetWin_0"), PCWSTR::null()) {
            if !k.contains(&f) {
                k.push(f);
            }
            vorige = Some(f);
        }
    });
}

/// Beim Ziehen fängt ein unsichtbares Fenster von Windows die Maus. Jedes andere Ereignis heißt: Es ist vorbei.
unsafe extern "system" fn maus_gefangen(_: HWINEVENTHOOK, was: u32, fenster: HWND, _: i32, _: i32, _: u32, _: u32) {
    let mut klasse = [0; 32];
    let lang = unsafe { GetClassNameW(fenster, &mut klasse) } as usize;
    let zieht = was == EVENT_SYSTEM_CAPTURESTART && String::from_utf16_lossy(&klasse[..lang]) == "CLIPBRDWNDCLASS";
    KACHELN.with_borrow(|k| {
        for &f in k {
            let _ = unsafe { EnableWindow(f, !zieht) };
        }
    });
}

fn einrichten(
    innen: &Rc<Innen>,
    umgebung: &ICoreWebView2Environment,
    steuerung: &ICoreWebView2Controller,
    hwnd: HWND,
    melden: &UnboundedSender<Meldung>,
) -> windows::core::Result<()> {
    let mut marke = 0;
    unsafe {
        let web = steuerung.CoreWebView2()?;
        let regeln = web.Settings()?;
        // Eine Datei auf der Mail ist ein Anhang für uns, nichts zum Anzeigen.
        if let Ok(s) = steuerung.cast::<ICoreWebView2Controller4>() {
            s.SetAllowExternalDrop(false)?;
        }
        beim_ziehen_weg(hwnd);
        // Sonst lädt Strg+R die Mail neu, statt zu antworten.
        if let Ok(r) = regeln.cast::<ICoreWebView2Settings3>() {
            r.SetAreBrowserAcceleratorKeysEnabled(false)?;
        }
        regeln.SetIsScriptEnabled(false)?;
        regeln.SetIsWebMessageEnabled(false)?;
        regeln.SetAreHostObjectsAllowed(false)?;
        regeln.SetAreDefaultScriptDialogsEnabled(false)?;
        regeln.SetAreDevToolsEnabled(false)?;
        regeln.SetAreDefaultContextMenusEnabled(false)?;
        regeln.SetIsStatusBarEnabled(false)?;
        // Fehlt nur in einem sehr alten Edge, dann bleibt es ohne Menü.
        let _ = menue(umgebung, &web, hwnd, melden);

        web.AddWebResourceRequestedFilter(w!("*"), COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL)?;
        let u = umgebung.clone();
        let i = Rc::downgrade(innen);
        web.add_WebResourceRequested(
            &WebResourceRequestedEventHandler::create(Box::new(move |_, a| {
                let Some(a) = a else { return Ok(()) };
                let mut art = COREWEBVIEW2_WEB_RESOURCE_CONTEXT::default();
                a.ResourceContext(&mut art)?;
                let mut ziel = PWSTR::null();
                a.Request()?.Uri(&mut ziel)?;
                let ziel = take_pwstr(ziel);
                if let Some(i) = i.upgrade() {
                    if art == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT && ziel == i.adresse() {
                        let seite = i.seite.borrow();
                        let kopf = format!(
                            "Content-Type: text/html; charset=utf-8\r\nReferrer-Policy: no-referrer\r\nCache-Control: no-store\r\n\
                             Content-Security-Policy: {}",
                            html::regeln(seite.bilder)
                        );
                        let inhalt = SHCreateMemStream(Some(seite.html.as_bytes()));
                        return a.SetResponse(&u.CreateWebResourceResponse(
                            inhalt.as_ref(),
                            200,
                            w!("OK"),
                            &HSTRING::from(kopf),
                        )?);
                    }
                    // Nur Bilder, nur verschlüsselt, und nur wenn jemand sie für diese Mail wollte.
                    let bild = art == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_IMAGE && ziel.starts_with("https://");
                    if bild && i.seite.borrow().bilder {
                        return Ok(());
                    }
                }
                a.SetResponse(&u.CreateWebResourceResponse(None, 403, w!("Gesperrt"), w!(""))?)
            })),
            &mut marke,
        )?;
        let i = Rc::downgrade(innen);
        let m = melden.clone();
        web.add_NavigationStarting(
            &NavigationStartingEventHandler::create(Box::new(move |_, a| {
                let Some(a) = a else { return Ok(()) };
                let mut ziel = PWSTR::null();
                a.Uri(&mut ziel)?;
                let ziel = take_pwstr(ziel);
                // Mit `#` dahinter geht es nur an eine andere Stelle derselben Mail.
                if i.upgrade().is_some_and(|i| ziel.split('#').next() == Some(i.adresse().as_str())) {
                    return Ok(());
                }
                // Ohne ganze Adresse zeigt ein Link nur auf unsere eigene Seite, also nirgendwohin.
                let ziel = if ziel.starts_with(ORT) { String::new() } else { ziel };
                let mut von_hand = Default::default();
                a.IsUserInitiated(&mut von_hand)?;
                if von_hand.as_bool() {
                    let _ = m.unbounded_send(Meldung::Link(ziel));
                }
                a.SetCancel(true)
            })),
            &mut marke,
        )?;
        let m = melden.clone();
        web.add_NewWindowRequested(
            &NewWindowRequestedEventHandler::create(Box::new(move |_, a| {
                let Some(a) = a else { return Ok(()) };
                a.SetHandled(true)?;
                let (mut ziel, mut von_hand) = (PWSTR::null(), Default::default());
                a.Uri(&mut ziel)?;
                let ziel = take_pwstr(ziel);
                a.IsUserInitiated(&mut von_hand)?;
                if von_hand.as_bool() {
                    let _ = m.unbounded_send(Meldung::Link(ziel));
                }
                Ok(())
            })),
            &mut marke,
        )?;
        let m = melden.clone();
        let i = Rc::downgrade(innen);
        web.add_NavigationCompleted(
            &NavigationCompletedEventHandler::create(Box::new(move |web, _| {
                let mut ziel = PWSTR::null();
                if let Some(web) = web {
                    web.Source(&mut ziel)?;
                }
                // Die vorige Mail meldet sich auch noch, wenn man schnell weiterblättert.
                let ziel = take_pwstr(ziel);
                if i.upgrade().is_some_and(|i| ziel == i.adresse()) {
                    let _ = m.unbounded_send(Meldung::Fertig);
                }
                Ok(())
            })),
            &mut marke,
        )?;

        // Ein Bild aus dem Netz darf nicht nach einem Passwort fragen, und herunterladen darf eine Mail nichts.
        // Fehlt nur in einem sehr alten Edge.
        if let Ok(web) = web.cast::<ICoreWebView2_10>() {
            web.add_BasicAuthenticationRequested(
                &BasicAuthenticationRequestedEventHandler::create(Box::new(|_, a| a.map_or(Ok(()), |a| a.SetCancel(true)))),
                &mut marke,
            )?;
            web.add_DownloadStarting(
                &DownloadStartingEventHandler::create(Box::new(|_, a| {
                    let Some(a) = a else { return Ok(()) };
                    a.SetHandled(true)?;
                    a.SetCancel(true)
                })),
                &mut marke,
            )?;
        }

        let m = melden.clone();
        web.add_ProcessFailed(
            &ProcessFailedEventHandler::create(Box::new(move |_, a| {
                let Some(a) = a else { return Ok(()) };
                let mut art = COREWEBVIEW2_PROCESS_FAILED_KIND::default();
                a.ProcessFailedKind(&mut art)?;
                // Den Rest startet Edge selbst neu, etwa den für die Grafik.
                let weg = [
                    COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED,
                    COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED,
                    COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_UNRESPONSIVE,
                ];
                if weg.contains(&art) {
                    let (mut grund, mut code) = (COREWEBVIEW2_PROCESS_FAILED_REASON::default(), 0);
                    if let Ok(a) = a.cast::<ICoreWebView2ProcessFailedEventArgs2>() {
                        let _ = a.Reason(&mut grund).and_then(|()| a.ExitCode(&mut code));
                    }
                    crate::mess::zeile(format!("WebView2 weg: Art {}, Grund {}, Code {code:#x}", art.0, grund.0));
                    crate::protokoll::anzahl("Mails", "WebView2 weg, Art", usize::try_from(art.0).unwrap_or(99));
                    crate::protokoll::anzahl("Mails", "WebView2 weg, Code", code.cast_unsigned() as usize);
                    let _ = m.unbounded_send(Meldung::Weg);
                }
                Ok(())
            })),
            &mut marke,
        )?;

        let m = melden.clone();
        steuerung.add_MoveFocusRequested(
            &MoveFocusRequestedEventHandler::create(Box::new(move |_, a| {
                let Some(a) = a else { return Ok(()) };
                let mut grund = COREWEBVIEW2_MOVE_FOCUS_REASON::default();
                a.Reason(&mut grund)?;
                a.SetHandled(true)?;
                system::tastatur_zurueck(hwnd);
                let _ = m.unbounded_send(Meldung::Hinaus { vor: grund != COREWEBVIEW2_MOVE_FOCUS_REASON_PREVIOUS });
                Ok(())
            })),
            &mut marke,
        )?;
        let m = melden.clone();
        steuerung.add_AcceleratorKeyPressed(
            &AcceleratorKeyPressedEventHandler::create(Box::new(move |_, a| {
                let Some(a) = a else { return Ok(()) };
                let (mut art, mut taste) = Default::default();
                a.KeyEventKind(&mut art)?;
                a.VirtualKey(&mut taste)?;
                if art != COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN {
                    return Ok(());
                }
                let meldung = match taste {
                    0x1B => Meldung::Zurueck,
                    0x31..=0x36 if system::strg_gedrueckt() => Meldung::Bereich((taste - 0x31) as usize),
                    t => match kuerzel(t, system::strg_gedrueckt(), system::umschalt_gedrueckt()) {
                        Some(k) => Meldung::Taste(k),
                        None => return Ok(()),
                    },
                };
                a.SetHandled(true)?;
                system::tastatur_zurueck(hwnd);
                let _ = m.unbounded_send(meldung);
                Ok(())
            })),
            &mut marke,
        )?;
    }
    Ok(())
}
