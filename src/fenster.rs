//! Einstellungsfenster, selbst gezeichnet und passend zur Anzeige im Spiel.

use crate::anzeige::{farbe, Flaeche, Rgb, Zeichner, GRUEN, HELL};
use crate::bild::Kasten;
use crate::einstellungen::Einstellungen;
use crate::sprache::Sprache;
use std::cell::RefCell;
use windows::core::{w, Result, PCWSTR};
use windows::Win32::Foundation::{BOOL, COLORREF, HMODULE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::ID2D1DCRenderTarget;
use windows::Win32::Graphics::DirectWrite::{DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD};
use windows::Win32::Graphics::Dwm::{
    DwmSetWindowAttribute, DWMWA_CAPTION_COLOR, DWMWA_TEXT_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWINDOWATTRIBUTE,
};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, EndPaint, EnumDisplayMonitors, GetMonitorInfoW, InvalidateRect, ScreenToClient, HDC, HMONITOR,
    MONITORINFO, PAINTSTRUCT,
};
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VIRTUAL_KEY, VK_ESCAPE, VK_F1,
    VK_F12, VK_RETURN, VK_SHIFT, VK_SPACE, VK_TAB,
};
use windows::Win32::UI::WindowsAndMessaging::*;

pub const KLASSE: PCWSTR = w!("RobRunOverlayMenue");
/// Bleibt fest: neue Versionen beenden darüber eine noch laufende ältere.
pub const ID_BEENDEN: i32 = 191;

pub enum Ereignis {
    Geaendert,
    TastenGeaendert,
    /// Das Fenster wartet auf einen Tastendruck, solange dürfen die Tasten nichts auslösen.
    TastenPause,
    NeuScannen,
    Beenden,
}

pub type Rueckruf = fn(Ereignis);

/// Was oben im Fenster steht.
#[derive(Clone, Debug, PartialEq)]
pub struct Meldung {
    pub text: String,
    pub unten: String,
    pub farbe: Rgb,
}

const STIL: WINDOW_STYLE = WINDOW_STYLE(WS_CAPTION.0 | WS_SYSMENU.0 | WS_MINIMIZEBOX.0);

const GRUND: Rgb = (0.082, 0.090, 0.102);
const KARTE: Rgb = (0.122, 0.133, 0.149);
const HEBEN: Rgb = (0.157, 0.171, 0.192);
const LINIE: Rgb = (0.196, 0.212, 0.235);
const GEDIMMT: Rgb = (0.604, 0.635, 0.671);
const ORANGE: Rgb = (1.0, 0.62, 0.25);
/// Ruhiger als das Grün im Spiel, für Flächen
const SATT: Rgb = (0.133, 0.773, 0.337);

// Alle Maße gelten bei 100 % Skalierung.
const BREITE: f32 = 440.0;
const HOEHE: f32 = 526.0;
const RAND: f32 = 20.0;
const ZEILE: f32 = 42.0;
const OBEN: Kasten = Kasten { x: RAND, y: 16.0, b: BREITE - 2.0 * RAND, h: 68.0 };
const TASTEN_Y: f32 = 124.0;
const SCHALTER_Y: f32 = 288.0;
/// Zeile unter den Schaltern: der Umschalter für die Sprache
const SPRACHE_Y: f32 = SCHALTER_Y + 3.0 * ZEILE;
const SPRACHE: Kasten = Kasten { x: BREITE - RAND - 14.0 - 160.0, y: SPRACHE_Y + 7.0, b: 160.0, h: 28.0 };
const UNTEN_Y: f32 = 472.0;

/// Anfang der Meldung und der Platz bis zum Knopf daneben
const MELDUNG_X: f32 = OBEN.x + 36.0;
const NEU_B: f32 = 116.0;
const NEU_X: f32 = BREITE - RAND - 14.0 - NEU_B;
#[cfg(test)]
pub const MELDUNG_PLATZ: f32 = NEU_X - 10.0 - MELDUNG_X;

const TASTEN: [(&str, &str); 3] = [
    ("Grüne Tisch-Items an/aus", "Green table items on/off"),
    ("Scan neu starten", "Start a new scan"),
    ("Dieses Fenster zeigen/ausblenden", "Show/hide this window"),
];
const SCHALTER: [(&str, &str); 3] = [
    ("Tisch-Items grün markieren", "Mark table items green"),
    ("Scan-Status oben im Spiel zeigen", "Show scan status at the top of the game"),
    ("Nur suchen, wenn der Mauszeiger zu sehen ist", "Only scan while the mouse cursor is visible"),
];
const TASTE_WARTET: (&str, &str) = ("F-Taste drücken …", "Press an F key …");

pub fn titel(s: Sprache) -> PCWSTR {
    s.von((w!("Overlay für ROB RUN"), w!("Overlay for ROB RUN")))
}

fn belegt_text(s: Sprache, taste: u8) -> String {
    format!("F{taste} {}", s.von(("ist belegt", "is taken")))
}

fn taste(e: &mut Einstellungen, nr: usize) -> &mut u8 {
    match nr {
        0 => &mut e.taste_inventar,
        1 => &mut e.taste_neu,
        _ => &mut e.taste_menue,
    }
}

fn schalter(e: &mut Einstellungen, nr: usize) -> &mut bool {
    match nr {
        0 => &mut e.inventar,
        1 => &mut e.status,
        _ => &mut e.nur_mit_zeiger,
    }
}

/// Legt eine Funktion auf eine andere Taste. Ist die schon vergeben, tauschen die beiden.
fn belege(e: &mut Einstellungen, nr: usize, neu: u8) {
    let alt = *taste(e, nr);
    if let Some(andere) = (0..TASTEN.len()).find(|&i| i != nr && *taste(&mut e.clone(), i) == neu) {
        *taste(e, andere) = alt;
    }
    *taste(e, nr) = neu;
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Knopf {
    NeuScannen,
    Taste(usize),
    Schalter(usize),
    Sprache(Sprache),
    Beenden,
    Ausblenden,
}

/// Alles zum Anklicken, in der Reihenfolge der Tabulatortaste.
fn knoepfe() -> Vec<(Knopf, Kasten)> {
    let zeile = |oben: f32, i: usize| Kasten { x: RAND, y: oben + i as f32 * ZEILE, b: BREITE - 2.0 * RAND, h: ZEILE };
    let mut aus = vec![(Knopf::NeuScannen, Kasten { x: NEU_X, y: OBEN.y + 17.0, b: NEU_B, h: 34.0 })];
    aus.extend((0..TASTEN.len()).map(|i| (Knopf::Taste(i), zeile(TASTEN_Y, i))));
    aus.extend((0..SCHALTER.len()).map(|i| (Knopf::Schalter(i), zeile(SCHALTER_Y, i))));
    let halb = SPRACHE.b / 2.0;
    aus.extend(Sprache::ALLE.into_iter().enumerate().map(|(i, s)| (Knopf::Sprache(s), Kasten { x: SPRACHE.x + i as f32 * halb, b: halb, ..SPRACHE })));
    aus.push((Knopf::Beenden, Kasten { x: RAND, y: UNTEN_Y, b: 146.0, h: 36.0 }));
    aus.push((Knopf::Ausblenden, Kasten { x: BREITE - RAND - 130.0, y: UNTEN_Y, b: 130.0, h: 36.0 }));
    aus
}

fn knopf_bei(x: f32, y: f32) -> Option<Knopf> {
    knoepfe().into_iter().find(|(_, k)| x >= k.x && x < k.x + k.b && y >= k.y && y < k.y + k.h).map(|(n, _)| n)
}

#[derive(Default)]
struct Zustand {
    fenster: HWND,
    rueckruf: Option<Rueckruf>,
    zeichner: Option<Zeichner>,
    einstellungen: Einstellungen,
    meldung: Option<Meldung>,
    /// Tasten, die ein anderes Programm schon benutzt
    belegt: Vec<u8>,
    unter_der_maus: Option<Knopf>,
    gedrueckt: Option<Knopf>,
    /// Mit der Tabulatortaste gewählt
    fokus: Option<Knopf>,
    /// Für diese Funktion wird gerade eine neue Taste gesucht.
    wartet: Option<usize>,
}

thread_local! {
    static ZUSTAND: RefCell<Zustand> = RefCell::new(Zustand::default());
}

/// Ändert den Zustand und zeichnet neu, wenn die Änderung zu sehen ist.
fn aendere(f: impl FnOnce(&mut Zustand) -> bool) {
    let (neu, fenster) = ZUSTAND.with_borrow_mut(|z| (f(z), z.fenster));
    if neu && !fenster.is_invalid() {
        unsafe {
            let _ = InvalidateRect(fenster, None, false);
        }
    }
}

fn setze<T: PartialEq>(platz: &mut T, wert: T) -> bool {
    let neu = *platz != wert;
    *platz = wert;
    neu
}

pub fn einstellungen() -> Einstellungen {
    ZUSTAND.with_borrow(|z| z.einstellungen.clone())
}

pub fn setze_einstellungen(e: Einstellungen) {
    aendere(|z| setze(&mut z.einstellungen, e));
}

pub fn setze_meldung(m: Meldung) {
    aendere(|z| setze(&mut z.meldung, Some(m)));
}

pub fn setze_belegt(tasten: Vec<u8>) {
    aendere(|z| setze(&mut z.belegt, tasten));
}

pub fn wartet_auf_taste() -> bool {
    ZUSTAND.with_borrow(|z| z.wartet.is_some())
}

/// Gibt alles frei, solange die Grafik von Windows noch da ist.
pub fn aufraeumen() {
    ZUSTAND.take();
}

#[cfg(test)]
pub fn meldung_breite(z: &Zeichner, m: &Meldung) -> Result<f32> {
    let (_, oben, _) = z.text(&m.text, 15.0, DWRITE_FONT_WEIGHT_SEMI_BOLD, BREITE)?;
    let (_, unten, _) = z.text(&m.unten, 12.5, DWRITE_FONT_WEIGHT_NORMAL, BREITE)?;
    Ok(oben.max(unten))
}

fn melde(e: Ereignis) {
    if let Some(r) = ZUSTAND.with_borrow(|z| z.rueckruf) {
        r(e);
    }
}

impl Zustand {
    fn zeichne(&self, b: i32, h: i32, skala: f32) -> Result<Flaeche> {
        let Some(z) = &self.zeichner else {
            return Zeichner::neu()?.male(b, h, skala, |_| Ok(()));
        };
        let sprache = self.einstellungen.sprache;
        z.male(b, h, skala, |ziel| {
            let links = |t: &str, groesse: f32, fett: bool, x: f32, mitte: f32, f: Rgb| -> Result<f32> {
                let dicke = if fett { DWRITE_FONT_WEIGHT_SEMI_BOLD } else { DWRITE_FONT_WEIGHT_NORMAL };
                let (l, tb, th) = z.text(t, groesse, dicke, BREITE)?;
                z.schreibe(ziel, &l, x, mitte - th / 2.0, farbe(f, 1.0))?;
                Ok(tb)
            };
            z.kasten(ziel, &Kasten { x: 0.0, y: 0.0, b: BREITE + 1.0, h: HOEHE + 1.0 }, 0.0, farbe(GRUND, 1.0))?;

            // Oben: was das Overlay gerade macht
            z.kasten(ziel, &OBEN, 10.0, farbe(KARTE, 1.0))?;
            if let Some(m) = &self.meldung {
                z.kasten(ziel, &Kasten { x: OBEN.x + 16.0, y: OBEN.y + 20.0, b: 10.0, h: 10.0 }, 5.0, farbe(m.farbe, 1.0))?;
                links(&m.text, 15.0, true, MELDUNG_X, OBEN.y + 25.0, HELL)?;
                links(&m.unten, 12.5, false, MELDUNG_X, OBEN.y + 46.0, GEDIMMT)?;
            }

            let gruppen = [
                (("Tasten", "Hotkeys"), TASTEN_Y, 3.0, ("Zum Ändern anklicken", "Click to change")),
                (("Anzeige", "Display"), SCHALTER_Y, 4.0, ("", "")),
            ];
            for (titel, y, zeilen, hilfe) in gruppen {
                links(sprache.von(titel), 13.0, true, RAND + 2.0, y - 14.0, HELL)?;
                let (l, tb, th) = z.text(sprache.von(hilfe), 12.0, DWRITE_FONT_WEIGHT_NORMAL, BREITE)?;
                z.schreibe(ziel, &l, BREITE - RAND - 2.0 - tb, y - 14.0 - th / 2.0, farbe(GEDIMMT, 1.0))?;
                z.kasten(ziel, &Kasten { x: RAND, y, b: BREITE - 2.0 * RAND, h: zeilen * ZEILE }, 10.0, farbe(KARTE, 1.0))?;
            }
            links(sprache.von(("Sprache", "Language")), 14.0, false, RAND + 14.0, SPRACHE_Y + ZEILE / 2.0, HELL)?;
            z.kasten(ziel, &SPRACHE, 7.0, farbe(GRUND, 1.0))?;
            for (knopf, k) in knoepfe() {
                self.knopf(z, ziel, knopf, &k)?;
            }
            for (_, y, zeilen, _) in gruppen {
                for i in 1..zeilen as usize {
                    let linie = Kasten { x: RAND + 14.0, y: y + i as f32 * ZEILE - 0.5, b: BREITE - 2.0 * RAND - 28.0, h: 1.0 };
                    z.kasten(ziel, &linie, 0.0, farbe(LINIE, 1.0))?;
                }
            }
            if let Some((_, k)) = knoepfe().into_iter().find(|(n, _)| Some(*n) == self.fokus) {
                let k = Kasten { x: k.x + 1.0, y: k.y + 1.0, b: k.b - 2.0, h: k.h - 2.0 };
                z.rahmen(ziel, &k, 8.0, 2.0, farbe(HELL, 0.9))?;
            }
            Ok(())
        })
    }

    fn knopf(&self, z: &Zeichner, ziel: &ID2D1DCRenderTarget, knopf: Knopf, k: &Kasten) -> Result<()> {
        let mitte = k.y + k.h / 2.0;
        let hebt = self.unter_der_maus == Some(knopf);
        let drueckt = hebt && self.gedrueckt == Some(knopf);
        let mittig = |t: &str, k: &Kasten, groesse: f32, f: Rgb| -> Result<()> {
            let (l, tb, th) = z.text(t, groesse, DWRITE_FONT_WEIGHT_SEMI_BOLD, BREITE)?;
            z.schreibe(ziel, &l, k.x + (k.b - tb) / 2.0, k.y + (k.h - th) / 2.0, farbe(f, 1.0))
        };
        let zeile = |t: &str| -> Result<()> {
            if hebt {
                z.kasten(ziel, &Kasten { x: k.x + 4.0, y: k.y + 4.0, b: k.b - 8.0, h: k.h - 8.0 }, 7.0, farbe(HEBEN, 1.0))?;
            }
            let (l, _, th) = z.text(t, 14.0, DWRITE_FONT_WEIGHT_NORMAL, BREITE)?;
            z.schreibe(ziel, &l, k.x + 14.0, mitte - th / 2.0, farbe(HELL, 1.0))
        };
        let mut e = self.einstellungen.clone();
        let sprache = e.sprache;
        match knopf {
            Knopf::NeuScannen | Knopf::Beenden | Knopf::Ausblenden => {
                let (text, grund, schrift) = match knopf {
                    Knopf::NeuScannen => (("Neu scannen", "Scan again"), SATT, GRUND),
                    Knopf::Beenden => (("Overlay beenden", "Quit overlay"), KARTE, HELL),
                    _ => (("Ausblenden", "Hide"), KARTE, HELL),
                };
                // Unter der Maus etwas heller, beim Drücken etwas dunkler
                let hell = if drueckt { 0.88 } else if hebt { 1.18 } else { 1.0 };
                let grund = (grund.0 * hell, grund.1 * hell, grund.2 * hell);
                z.kasten(ziel, k, 8.0, farbe(grund, 1.0))?;
                if knopf != Knopf::NeuScannen {
                    let innen = Kasten { x: k.x + 0.5, y: k.y + 0.5, b: k.b - 1.0, h: k.h - 1.0 };
                    z.rahmen(ziel, &innen, 7.5, 1.0, farbe(LINIE, 1.0))?;
                }
                mittig(sprache.von(text), k, 13.5, schrift)
            }
            Knopf::Taste(nr) => {
                zeile(sprache.von(TASTEN[nr]))?;
                let wert = *taste(&mut e, nr);
                let (text, breit, f) = if self.wartet == Some(nr) {
                    (sprache.von(TASTE_WARTET).to_string(), 132.0, GRUEN)
                } else if self.belegt.contains(&wert) {
                    (belegt_text(sprache, wert), 104.0, ORANGE)
                } else {
                    (format!("F{wert}"), 48.0, HELL)
                };
                let feld = Kasten { x: k.x + k.b - 14.0 - breit, y: mitte - 13.0, b: breit, h: 26.0 };
                z.kasten(ziel, &feld, 6.0, farbe(GRUND, 1.0))?;
                let innen = Kasten { x: feld.x + 0.5, y: feld.y + 0.5, b: feld.b - 1.0, h: feld.h - 1.0 };
                z.rahmen(ziel, &innen, 5.5, 1.0, farbe(if f == HELL { LINIE } else { f }, 1.0))?;
                mittig(&text, &feld, 13.0, f)
            }
            Knopf::Schalter(nr) => {
                zeile(sprache.von(SCHALTER[nr]))?;
                let an = *schalter(&mut e, nr);
                let bahn = Kasten { x: k.x + k.b - 14.0 - 40.0, y: mitte - 11.0, b: 40.0, h: 22.0 };
                z.kasten(ziel, &bahn, 11.0, farbe(if an { SATT } else { LINIE }, 1.0))?;
                let punkt = Kasten { x: if an { bahn.x + 21.0 } else { bahn.x + 3.0 }, y: bahn.y + 3.0, b: 16.0, h: 16.0 };
                z.kasten(ziel, &punkt, 8.0, farbe(if an { (1.0, 1.0, 1.0) } else { GEDIMMT }, 1.0))
            }
            Knopf::Sprache(s) => {
                let gewaehlt = s == sprache;
                if gewaehlt || hebt {
                    let innen = Kasten { x: k.x + 3.0, y: k.y + 3.0, b: k.b - 6.0, h: k.h - 6.0 };
                    z.kasten(ziel, &innen, 5.0, farbe(if gewaehlt { SATT } else { HEBEN }, 1.0))?;
                }
                mittig(s.name(), k, 12.5, if gewaehlt { GRUND } else { GEDIMMT })
            }
        }
    }
}

/// Symbol: ein grün markiertes Feld wie im Spiel.
fn symbol(z: &Zeichner, groesse: i32) -> Result<HICON> {
    let a = groesse as f32 / 32.0;
    let k = |rand: f32| Kasten { x: rand * a, y: rand * a, b: (32.0 - 2.0 * rand) * a, h: (32.0 - 2.0 * rand) * a };
    z.male(groesse, groesse, 1.0, |ziel| {
        z.kasten(ziel, &k(0.0), 7.0 * a, farbe(GRUND, 1.0))?;
        z.kasten(ziel, &k(7.0), 3.0 * a, farbe(GRUEN, 0.35))?;
        z.rahmen(ziel, &k(7.0), 3.0 * a, 3.0 * a, farbe(GRUEN, 1.0))
    })?
    .als_symbol()
}

unsafe extern "system" fn sammle(m: HMONITOR, _: HDC, _: *mut RECT, daten: LPARAM) -> BOOL {
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    if GetMonitorInfoW(m, &mut info).as_bool() {
        let liste = &mut *(daten.0 as *mut Vec<(bool, RECT)>);
        liste.push((info.dwFlags & 1 != 0, info.rcWork));
    }
    true.into()
}

/// Arbeitsbereich des Zweitmonitors, sonst des Hauptmonitors.
fn bevorzugter_monitor() -> RECT {
    let mut liste: Vec<(bool, RECT)> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(sammle), LPARAM(&mut liste as *mut _ as isize));
    }
    liste
        .iter()
        .find(|(haupt, _)| !haupt)
        .or(liste.first())
        .map_or(RECT { left: 0, top: 0, right: 1280, bottom: 720 }, |(_, r)| *r)
}

fn skala(fenster: HWND) -> f32 {
    unsafe { GetDpiForWindow(fenster).max(96) as f32 / 96.0 }
}

pub fn erstellen(instanz: HMODULE, rueckruf: Rueckruf) -> Result<HWND> {
    let zeichner = Zeichner::neu()?;
    unsafe {
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(prozedur),
            hInstance: instanz.into(),
            lpszClassName: KLASSE,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            ..Default::default()
        });
        let m = bevorzugter_monitor();
        let titel = titel(einstellungen().sprache);
        let fenster = CreateWindowExW(WINDOW_EX_STYLE(0), KLASSE, titel, STIL, m.left, m.top, 100, 100, None, None, instanz, None)?;
        // Dunkle Titelleiste in der Farbe des Fensters. Älteres Windows ignoriert das.
        let ton = |f: Rgb| COLORREF((f.0 * 255.0) as u32 | ((f.1 * 255.0) as u32) << 8 | ((f.2 * 255.0) as u32) << 16);
        let attribut = |a: DWMWINDOWATTRIBUTE, wert: u32| {
            let _ = DwmSetWindowAttribute(fenster, a, &wert as *const u32 as *const _, 4);
        };
        attribut(DWMWA_USE_IMMERSIVE_DARK_MODE, 1);
        attribut(DWMWA_CAPTION_COLOR, ton(GRUND).0);
        attribut(DWMWA_TEXT_COLOR, ton(GEDIMMT).0);
        for (art, groesse) in [(ICON_SMALL, 16.0), (ICON_BIG, 32.0)] {
            if let Ok(s) = symbol(&zeichner, (groesse * skala(fenster)) as i32) {
                SendMessageW(fenster, WM_SETICON, WPARAM(art as usize), LPARAM(s.0 as isize));
            }
        }
        // Jetzt steht fest, auf welchem Monitor es liegt und wie stark dort vergrößert wird.
        let (b, h) = aussen(skala(fenster))?;
        let (x, y) = ((m.left + m.right - b) / 2, ((m.top + m.bottom - h) / 2).max(m.top));
        SetWindowPos(fenster, None, x, y, b, h, SWP_NOZORDER | SWP_NOACTIVATE)?;
        ZUSTAND.with_borrow_mut(|z| (z.fenster, z.rueckruf, z.zeichner) = (fenster, Some(rueckruf), Some(zeichner)));
        Ok(fenster)
    }
}

/// Größe des Fensters mit Rahmen und Titelleiste.
fn aussen(skala: f32) -> Result<(i32, i32)> {
    let mut r = RECT { left: 0, top: 0, right: (BREITE * skala).round() as i32, bottom: (HOEHE * skala).round() as i32 };
    unsafe { AdjustWindowRectExForDpi(&mut r, STIL, false, WINDOW_EX_STYLE(0), (96.0 * skala).round() as u32)? };
    Ok((r.right - r.left, r.bottom - r.top))
}

pub fn zeigen(fenster: HWND) {
    unsafe {
        let _ = ShowWindow(fenster, SW_SHOWNORMAL);
        let _ = SetForegroundWindow(fenster);
    }
}

fn male(fenster: HWND, dc: HDC) {
    let mut r = RECT::default();
    unsafe {
        let _ = GetClientRect(fenster, &mut r);
    }
    if r.right > 0 && r.bottom > 0 {
        if let Ok(f) = ZUSTAND.with_borrow(|z| z.zeichne(r.right, r.bottom, skala(fenster))) {
            let _ = f.in_fenster(dc);
        }
    }
}

/// Klick oder Leertaste auf einem Knopf.
fn druecke(fenster: HWND, knopf: Knopf) {
    match knopf {
        Knopf::NeuScannen => melde(Ereignis::NeuScannen),
        Knopf::Taste(nr) => {
            aendere(|z| setze(&mut z.wartet, Some(nr)));
            melde(Ereignis::TastenPause);
        }
        Knopf::Schalter(nr) => {
            aendere(|z| {
                let s = schalter(&mut z.einstellungen, nr);
                *s = !*s;
                true
            });
            melde(Ereignis::Geaendert);
        }
        Knopf::Sprache(s) => {
            aendere(|z| setze(&mut z.einstellungen.sprache, s));
            unsafe {
                let _ = SetWindowTextW(fenster, titel(s));
            }
            melde(Ereignis::Geaendert);
        }
        Knopf::Beenden => melde(Ereignis::Beenden),
        Knopf::Ausblenden => unsafe {
            let _ = ShowWindow(fenster, SW_HIDE);
        },
    }
}

/// Beendet das Warten auf eine Taste, mit oder ohne neue Belegung.
fn taste_gewaehlt(neu: Option<u8>) {
    let mut gewartet = false;
    aendere(|z| {
        if let Some(nr) = z.wartet.take() {
            gewartet = true;
            if let Some(n) = neu {
                belege(&mut z.einstellungen, nr, n);
            }
        }
        gewartet
    });
    if gewartet {
        melde(Ereignis::TastenGeaendert);
    }
}

/// Liefert false, wenn Windows die Taste behandeln soll.
fn taste_gedrueckt(fenster: HWND, v: VIRTUAL_KEY) -> bool {
    let wartet = wartet_auf_taste();
    match v {
        VK_ESCAPE if wartet => taste_gewaehlt(None),
        v if wartet && (VK_F1.0..=VK_F12.0).contains(&v.0) => taste_gewaehlt(Some((v.0 - VK_F1.0) as u8 + 1)),
        VK_ESCAPE => druecke(fenster, Knopf::Ausblenden),
        VK_TAB => {
            let zurueck = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
            taste_gewaehlt(None);
            aendere(|z| {
                let alle = knoepfe();
                let n = alle.len();
                let jetzt = alle.iter().position(|(k, _)| Some(*k) == z.fokus);
                let neu = jetzt.map_or(if zurueck { n - 1 } else { 0 }, |i| if zurueck { (i + n - 1) % n } else { (i + 1) % n });
                z.fokus = Some(alle[neu].0);
                true
            });
        }
        VK_SPACE | VK_RETURN if !wartet => {
            if let Some(k) = ZUSTAND.with_borrow(|z| z.fokus) {
                druecke(fenster, k);
            }
        }
        _ => return false,
    }
    true
}

unsafe extern "system" fn prozedur(fenster: HWND, nachricht: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let maus = || {
        let s = skala(fenster);
        knopf_bei(l.0 as i16 as f32 / s, (l.0 >> 16) as i16 as f32 / s)
    };
    match nachricht {
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(fenster, &mut ps);
            male(fenster, dc);
            let _ = EndPaint(fenster, &ps);
        }
        WM_PRINTCLIENT => male(fenster, HDC(w.0 as *mut _)),
        WM_ERASEBKGND => return LRESULT(1),
        WM_MOUSEMOVE => {
            let k = maus();
            aendere(|z| setze(&mut z.unter_der_maus, k));
            let mut t = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: fenster, dwHoverTime: 0 };
            let _ = TrackMouseEvent(&mut t);
        }
        WM_MOUSELEAVE => aendere(|z| setze(&mut z.unter_der_maus, None)),
        WM_LBUTTONDOWN => {
            let k = maus();
            taste_gewaehlt(None);
            aendere(|z| {
                (z.gedrueckt, z.unter_der_maus, z.fokus) = (k, k, None);
                true
            });
            SetCapture(fenster);
        }
        WM_LBUTTONUP => {
            let k = maus();
            let _ = ReleaseCapture();
            let mut gedrueckt = None;
            aendere(|z| {
                gedrueckt = z.gedrueckt.take();
                gedrueckt.is_some()
            });
            if let Some(k) = k.filter(|k| Some(*k) == gedrueckt) {
                druecke(fenster, k);
            }
        }
        WM_SETCURSOR if l.0 as u32 & 0xffff == HTCLIENT => {
            let mut p = POINT::default();
            let _ = GetCursorPos(&mut p);
            let _ = ScreenToClient(fenster, &mut p);
            let s = skala(fenster);
            let form = if knopf_bei(p.x as f32 / s, p.y as f32 / s).is_some() { IDC_HAND } else { IDC_ARROW };
            if let Ok(c) = LoadCursorW(None, form) {
                SetCursor(c);
            }
            return LRESULT(1);
        }
        // F10 kommt als Systemtaste an. Mit Alt zusammen gehört sie Windows, zum Beispiel Alt+F4.
        WM_KEYDOWN | WM_SYSKEYDOWN => {
            let alt = nachricht == WM_SYSKEYDOWN && l.0 >> 29 & 1 == 1;
            if alt || !taste_gedrueckt(fenster, VIRTUAL_KEY(w.0 as u16)) {
                return DefWindowProcW(fenster, nachricht, w, l);
            }
        }
        WM_KILLFOCUS => taste_gewaehlt(None),
        WM_COMMAND if (w.0 & 0xffff) as i32 == ID_BEENDEN => melde(Ereignis::Beenden),
        WM_CLOSE => {
            let _ = ShowWindow(fenster, SW_HIDE);
        }
        WM_DPICHANGED => {
            let r = &*(l.0 as *const RECT);
            if let Ok((b, h)) = aussen((w.0 & 0xffff) as f32 / 96.0) {
                let _ = SetWindowPos(fenster, None, r.left, r.top, b, h, SWP_NOZORDER | SWP_NOACTIVATE);
            }
            let _ = InvalidateRect(fenster, None, false);
        }
        _ => return DefWindowProcW(fenster, nachricht, w, l),
    }
    LRESULT(0)
}

/// Das Fenster bei anderer Vergrößerung, auf Wunsch ist ein Knopf mit der Tabulatortaste gewählt.
pub fn bild_zum_test(fenster: HWND, skala: f32, tab: bool) -> Result<Flaeche> {
    if tab {
        taste_gedrueckt(fenster, VK_TAB);
    }
    ZUSTAND.with_borrow(|z| z.zeichne((BREITE * skala) as i32, (HOEHE * skala) as i32, skala))
}

/// Bedient das Fenster für den Testmodus so, wie es Maus und Tastatur tun würden.
pub fn bediene_zum_test(fenster: HWND) {
    let klick = |knopf: Knopf| {
        let s = skala(fenster);
        if let Some((_, k)) = knoepfe().into_iter().find(|(n, _)| *n == knopf) {
            let (x, y) = (((k.x + k.b / 2.0) * s) as isize, ((k.y + k.h / 2.0) * s) as isize);
            for n in [WM_MOUSEMOVE, WM_LBUTTONDOWN, WM_LBUTTONUP] {
                unsafe { SendMessageW(fenster, n, WPARAM(1), LPARAM(y << 16 | x)) };
            }
        }
    };
    let taste = |v: VIRTUAL_KEY, n: u32| unsafe { SendMessageW(fenster, n, WPARAM(v.0 as usize), LPARAM(0)) };
    // Grün auf die Taste legen, die schon „neu scannen“ hat: Die beiden müssen tauschen.
    klick(Knopf::Taste(0));
    taste(VIRTUAL_KEY(VK_F1.0 + 9), WM_SYSKEYDOWN);
    // Abbrechen ändert nichts.
    klick(Knopf::Taste(2));
    taste(VK_ESCAPE, WM_KEYDOWN);
    klick(Knopf::Schalter(1));
    klick(Knopf::NeuScannen);
    klick(Knopf::Sprache(einstellungen().sprache.von((Sprache::Englisch, Sprache::Deutsch))));
    // Mit der Tastatur zum letzten Schalter (siebter Knopf) und umschalten
    for _ in 0..7 {
        taste(VK_TAB, WM_KEYDOWN);
    }
    taste(VK_SPACE, WM_KEYDOWN);
    // Zum Schluss wartet eine Zeile auf ihre neue Taste.
    klick(Knopf::Taste(2));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knoepfe_liegen_im_fenster_und_nicht_uebereinander() {
        let alle = knoepfe();
        for (i, (n, k)) in alle.iter().enumerate() {
            assert!(k.x >= RAND && k.x + k.b <= BREITE - RAND && k.y >= 0.0 && k.y + k.h <= HOEHE - 10.0, "{n:?} liegt außerhalb");
            assert_eq!(knopf_bei(k.x + k.b / 2.0, k.y + k.h / 2.0), Some(*n));
            for (m, o) in &alle[i + 1..] {
                let getrennt = k.x + k.b <= o.x || o.x + o.b <= k.x || k.y + k.h <= o.y || o.y + o.h <= k.y;
                assert!(getrennt, "{n:?} und {m:?} überlappen");
            }
        }
        assert_eq!(knopf_bei(1.0, 1.0), None);
    }

    #[test]
    fn texte_passen_in_beiden_sprachen() {
        let z = Zeichner::neu().unwrap();
        let breite = |t: &str, groesse: f32, fett: bool| {
            let dicke = if fett { DWRITE_FONT_WEIGHT_SEMI_BOLD } else { DWRITE_FONT_WEIGHT_NORMAL };
            z.text(t, groesse, dicke, 1000.0).unwrap().1
        };
        let passt = |t: &str, groesse: f32, fett: bool, platz: f32| {
            let b = breite(t, groesse, fett);
            assert!(b <= platz, "{t} braucht {b}, Platz ist {platz}");
        };
        let zeile = BREITE - 2.0 * RAND - 28.0;
        for s in Sprache::ALLE {
            // Neben der Zeile steht das Feld für die Taste oder der Schalter.
            TASTEN.iter().for_each(|t| passt(s.von(*t), 14.0, false, zeile - 132.0 - 8.0));
            SCHALTER.iter().for_each(|t| passt(s.von(*t), 14.0, false, zeile - 40.0 - 8.0));
            passt(s.von(TASTE_WARTET), 13.0, true, 132.0 - 12.0);
            passt(&belegt_text(s, 12), 13.0, true, 104.0 - 12.0);
            passt(s.name(), 12.5, true, SPRACHE.b / 2.0 - 16.0);
        }
    }

    #[test]
    fn vergebene_taste_wird_getauscht() {
        let mut e = Einstellungen { taste_inventar: 6, taste_neu: 10, taste_menue: 9, ..Default::default() };
        belege(&mut e, 0, 10);
        assert_eq!((e.taste_inventar, e.taste_neu, e.taste_menue), (10, 6, 9));
        belege(&mut e, 2, 3);
        assert_eq!((e.taste_inventar, e.taste_neu, e.taste_menue), (10, 6, 3));
        belege(&mut e, 2, 3);
        assert_eq!(e.taste_menue, 3);
    }
}
