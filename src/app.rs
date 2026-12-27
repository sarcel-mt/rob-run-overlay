//! Steuerung: beobachtet das Spielfenster, lässt suchen und zeigt das Ergebnis an.

use crate::anzeige::{Flaeche, Rgb, Szene, Zeichner};
use crate::bild::Bild;
use crate::einstellungen::Einstellungen;
use crate::fenster::{self, Ereignis, Meldung};
use crate::icons;
use crate::inventar::{Lage, Marke, Sucher};
use crate::status::{Status, Verlauf};
use std::cell::RefCell;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::mpsc::{channel, Sender};
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use windows::core::{w, Result, HSTRING, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, UnregisterHotKey, MOD_NOREPEAT, VK_F1};
use windows::Win32::UI::WindowsAndMessaging::*;

const KLASSE: PCWSTR = w!("RobRunOverlay");
const SPIEL_TITEL: &str = "ROB RUN";

const WM_MARKEN: u32 = WM_APP + 2;
/// Tasten neu anmelden
const WM_TASTEN: u32 = WM_APP + 3;
const TIMER_HINWEIS: usize = 2;
const TIMER_INVENTAR: usize = 4;
const HK_MENUE: i32 = 3;
const HK_INVENTAR: i32 = 4;
const HK_NEU: i32 = 5;

/// So lange braucht Windows höchstens, bis ein neu gezeichnetes Overlay zu sehen ist.
const ANZEIGEDAUER: Duration = Duration::from_millis(70);
/// Pause zwischen zwei Blicken ins Inventar, solange sich dort etwas tut
const SUCHPAUSE: Duration = Duration::from_millis(25);
/// Pause, wenn alles erkannt ist und gleich bleibt
const RUHEPAUSE: Duration = Duration::from_millis(75);
/// So lange darf der Mauszeiger kurz verschwinden, ohne dass die Farben weggehen.
const ZEIGERLUECKE: Duration = Duration::from_millis(180);

/// Auftrag für die Inventar-Suche
struct Suchbild {
    nummer: u64,
    bild: Bild,
    /// Alles vergessen, was schon erkannt war
    von_vorn: bool,
}

/// Markierungen der letzten Inventar-Suche mit ihrer Nummer
static MARKEN: Mutex<Option<(u64, Vec<Marke>, Lage)>> = Mutex::new(None);

/// Fenster über dem Spiel, auch für Nachrichten aus anderen Threads
static OVERLAY: AtomicIsize = AtomicIsize::new(0);

fn sende(nachricht: u32) {
    unsafe {
        let _ = PostMessageW(HWND(OVERLAY.load(Ordering::Relaxed) as *mut _), nachricht, WPARAM(0), LPARAM(0));
    }
}

struct App {
    overlay: HWND,
    fenster: HWND,
    zeichner: Zeichner,
    szene: Szene,
    /// Was gerade über dem Spiel liegt und seit wann
    zu_sehen: Option<Flaeche>,
    gezeichnet: Instant,
    /// Wo das Spiel beim letzten Zeichnen lag
    gezeichnet_bei: RECT,
    spiel: RECT,
    suche: Sender<Suchbild>,
    suche_nummer: u64,
    /// Ein Bild ist noch in Arbeit
    sucht: bool,
    gesucht: Instant,
    /// So lange dauert es bis zum nächsten Bild
    pause: Duration,
    /// Ein Inventar könnte offen sein, es wird gesucht
    sucht_gerade: bool,
    /// Die nächste Suche vergisst alles, was schon erkannt war
    von_vorn: bool,
    verlauf: Verlauf,
    /// Letztes Ergebnis der Suche, auch wenn es im Spiel nicht angezeigt wird
    status: Status,
    /// Wann der Mauszeiger zuletzt zu sehen war
    zeiger_da: Option<Instant>,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

fn mit_app(f: impl FnOnce(&mut App)) {
    APP.with(|a| {
        // Verschachtelte Fensternachrichten während eines Aufrufs werden übersprungen.
        if let Ok(mut a) = a.try_borrow_mut() {
            if let Some(app) = a.as_mut() {
                f(app);
            }
        }
    });
}

/// Testmodus `--probe <Fenstertitel>`: dieses Fenster gilt als Spiel, auch im Hintergrund.
static PROBE: OnceLock<HSTRING> = OnceLock::new();

/// Innenbereich des Spielfensters, aber nur wenn das Spiel gerade im Vordergrund ist.
fn spiel_im_vordergrund() -> Option<RECT> {
    unsafe {
        let f = match PROBE.get() {
            Some(titel) => FindWindowW(None, titel).ok()?,
            None => GetForegroundWindow(),
        };
        let mut titel = [0u16; 64];
        let n = GetWindowTextW(f, &mut titel) as usize;
        if PROBE.get().is_none() && String::from_utf16_lossy(&titel[..n]).trim() != SPIEL_TITEL {
            return None;
        }
        let mut r = RECT::default();
        GetClientRect(f, &mut r).ok()?;
        let mut ecke = POINT::default();
        if !ClientToScreen(f, &mut ecke).as_bool() || r.right < 320 || r.bottom < 240 {
            return None;
        }
        Some(RECT { left: ecke.x, top: ecke.y, right: ecke.x + r.right, bottom: ecke.y + r.bottom })
    }
}

/// Ist der Mauszeiger zu sehen? Im Spiel ist er nur in Menüs da.
fn zeiger_sichtbar() -> bool {
    let mut info = CURSORINFO { cbSize: size_of::<CURSORINFO>() as u32, ..Default::default() };
    unsafe { GetCursorInfo(&mut info).is_ok() && info.flags == CURSOR_SHOWING }
}

impl App {
    fn zeichnen(&mut self) {
        self.gezeichnet = Instant::now();
        self.gezeichnet_bei = self.spiel;
        if self.szene.hinweis.is_none() && self.szene.marken.is_empty() && self.szene.status.is_none() {
            self.zu_sehen = None;
            unsafe {
                let _ = ShowWindow(self.overlay, SW_HIDE);
            }
            return;
        }
        let (b, h) = (self.spiel.right - self.spiel.left, self.spiel.bottom - self.spiel.top);
        if let Ok(bild) = self.zeichner.zeichne(b, h, &self.szene) {
            unsafe {
                let _ = bild.auf_fenster(self.overlay, self.spiel.left, self.spiel.top);
                let _ = ShowWindow(self.overlay, SW_SHOWNOACTIVATE);
                let _ = SetWindowPos(self.overlay, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            }
            self.zu_sehen = Some(bild);
        }
    }

    fn hinweis(&mut self, text: &str) {
        self.szene.hinweis = Some(text.to_string());
        unsafe {
            SetTimer(self.overlay, TIMER_HINWEIS, 2500, None);
        }
        self.zeichnen();
    }

    fn inventar_umschalten(&mut self) {
        let mut e = fenster::einstellungen();
        e.inventar = !e.inventar;
        let an = e.inventar;
        let _ = e.speichern();
        fenster::setze_einstellungen(e);
        self.suche_aus();
        if let Some(r) = spiel_im_vordergrund() {
            self.spiel = r;
            let s = fenster::einstellungen().sprache;
            self.hinweis(s.von(if an { ("Grüne Tisch-Items an", "Green table items on") } else { ("Grüne Tisch-Items aus", "Green table items off") }));
        }
    }

    /// Kein Inventar offen: Farben und Status weg.
    fn suche_aus(&mut self) {
        // Ergebnisse, die noch unterwegs sind, gelten nicht mehr.
        self.suche_nummer += 1;
        self.sucht_gerade = false;
        if !self.szene.marken.is_empty() || self.szene.status.is_some() {
            self.szene.marken.clear();
            self.szene.status = None;
            self.zeichnen();
        }
    }

    /// Übernimmt Farben und Status. Gezeichnet wird nur, wenn sich etwas geändert hat.
    fn zeige(&mut self, marken: Vec<Marke>, status: Status) {
        self.status = status;
        let e = fenster::einstellungen();
        let status = Some(status).filter(|_| e.status);
        let neu = (e.taste_neu, e.sprache) != (self.szene.taste_neu, self.szene.sprache);
        if neu || marken != self.szene.marken || status != self.szene.status {
            self.szene.marken = marken;
            self.szene.status = status;
            self.szene.taste_neu = e.taste_neu;
            self.szene.sprache = e.sprache;
            self.zeichnen();
        }
    }

    /// Fenster des Spiels, wenn dort gerade ein Inventar offen sein könnte.
    fn menue_offen(&mut self) -> Option<RECT> {
        let e = fenster::einstellungen();
        if !e.nur_mit_zeiger || zeiger_sichtbar() {
            self.zeiger_da = Some(Instant::now());
        }
        let offen = e.inventar && self.zeiger_da.is_some_and(|z| z.elapsed() < ZEIGERLUECKE);
        spiel_im_vordergrund().filter(|_| offen)
    }

    /// Vergisst alles Erkannte und scannt noch einmal von vorn.
    fn neu_scannen(&mut self) {
        // Ist das Spiel gerade nicht vorne, gilt das für den nächsten Scan.
        self.von_vorn = true;
        let Some(r) = spiel_im_vordergrund() else {
            self.suche_aus();
            return;
        };
        let e = fenster::einstellungen();
        if self.menue_offen().is_some() {
            // Ein Ergebnis, das noch unterwegs ist, gilt nicht mehr.
            self.suche_nummer += 1;
            self.sucht_gerade = false;
            self.inventar_takt();
            return;
        }
        self.suche_aus();
        self.spiel = r;
        if !e.inventar {
            let text = e.sprache.von(("Grüne Tisch-Items sind aus, einschalten mit", "Green table items are off, turn them on with"));
            self.hinweis(&format!("{text} F{}", e.taste_inventar));
        } else {
            self.hinweis(e.sprache.von(("Zum Scannen erst ein Inventar öffnen", "Open an inventory first, then scan")));
        }
    }

    /// Sucht in Menüs regelmäßig nach einem Inventar.
    fn inventar_takt(&mut self) {
        let Some(r) = self.menue_offen() else {
            self.suche_aus();
            return;
        };
        if r != self.spiel || self.zu_sehen.is_some() && r != self.gezeichnet_bei {
            self.suche_aus();
            self.spiel = r;
        }
        if self.sucht_gerade {
            self.blick(&r);
            return;
        }
        // Gerade erst geöffnet: zuerst das Bild holen und danach den Status zeichnen. Umgekehrt müsste
        // das Bild warten, bis der Status zu sehen ist. Beim Neuscannen kommen dagegen erst die alten
        // Farben weg, damit das Bild sauber ist.
        self.sucht_gerade = true;
        self.pause = Duration::ZERO;
        if self.zu_sehen.is_none() {
            self.blick(&r);
        }
        let status = self.verlauf.von_vorn();
        self.zeige(Vec::new(), status);
    }

    /// Schickt das nächste Bild an die Suche, sobald es Zeit dafür ist.
    fn blick(&mut self, r: &RECT) {
        if self.sucht || self.gesucht.elapsed() < self.pause || self.gezeichnet.elapsed() < ANZEIGEDAUER {
            return;
        }
        self.gesucht = Instant::now();
        let Ok(mut bild) = Bild::aufnehmen(r) else {
            return;
        };
        if let Some(f) = &self.zu_sehen {
            f.herausrechnen(&mut bild);
        }
        self.suche_nummer += 1;
        let von_vorn = std::mem::take(&mut self.von_vorn);
        self.sucht = self.suche.send(Suchbild { nummer: self.suche_nummer, bild, von_vorn }).is_ok();
    }

    fn marken_da(&mut self, nummer: u64, marken: Vec<Marke>, lage: Lage) {
        self.sucht = false;
        if nummer == self.suche_nummer {
            let ruhig = !lage.neu && !lage.prueft && marken == self.szene.marken;
            self.pause = if ruhig { RUHEPAUSE } else { SUCHPAUSE };
            let status = self.verlauf.weiter(Instant::now(), lage, marken.len());
            self.zeige(marken, status);
        }
    }

    /// Hält die Zeile oben im Einstellungsfenster aktuell.
    fn fenster_takt(&self) {
        if !unsafe { IsWindowVisible(self.fenster) }.as_bool() {
            return;
        }
        let suche = self.sucht_gerade.then_some(self.status);
        let vorne = spiel_im_vordergrund().is_some();
        fenster::setze_meldung(meldung(&fenster::einstellungen(), suche, vorne, self.von_vorn));
    }

    fn tasten_abmelden(&self) {
        for id in [HK_MENUE, HK_INVENTAR, HK_NEU] {
            unsafe {
                let _ = UnregisterHotKey(self.overlay, id);
            }
        }
    }

    fn tasten_anmelden(&self) {
        self.tasten_abmelden();
        let e = fenster::einstellungen();
        let tasten = [(HK_MENUE, e.taste_menue), (HK_INVENTAR, e.taste_inventar), (HK_NEU, e.taste_neu)];
        let geht = |&(id, t): &(i32, u8)| unsafe {
            RegisterHotKey(self.overlay, id, MOD_NOREPEAT, VK_F1.0 as u32 + t as u32 - 1).is_ok()
        };
        fenster::setze_belegt(tasten.iter().filter(|t| !geht(t)).map(|t| t.1).collect());
    }
}

/// Die Zeile oben im Einstellungsfenster. `suche` ist da, solange im Spiel ein Menü offen ist.
pub fn meldung(e: &Einstellungen, suche: Option<Status>, spiel_vorne: bool, von_vorn: bool) -> Meldung {
    const GRAU: Rgb = (0.45, 0.48, 0.52);
    let sprache = e.sprache;
    let fest = |text: (&str, &str), unten: (&str, &str)| (sprache.von(text).to_string(), sprache.von(unten).to_string());
    let ((text, unten), farbe) = match suche {
        _ if !e.inventar => {
            let f = e.taste_inventar;
            let unten = sprache.von((format!("Mit F{f} oder unten einschalten"), format!("Turn on with F{f} or below")));
            ((sprache.von(("Ausgeschaltet", "Switched off")).to_string(), unten), GRAU)
        }
        Some(s) => {
            let unten = match s {
                Status::KeinInventar => ("Öffne eins oder scanne neu", "Open one or scan again"),
                _ => ("Grün gehört an den Collection Table", "Green goes on the Collection Table"),
            };
            ((s.text(sprache), sprache.von(unten).to_string()), s.farbe())
        }
        None if spiel_vorne => (fest(("Bereit", "Ready"), ("Öffne im Spiel ein Inventar", "Open an inventory in the game")), GRAU),
        None if von_vorn => {
            let texte = fest(("Neuer Scan kommt", "New scan is next"), ("Sobald ROB RUN wieder vorne ist", "Once ROB RUN is in front again"));
            (texte, Status::Scannt(0).farbe())
        }
        None => {
            let texte = fest(("Wartet auf ROB RUN", "Waiting for ROB RUN"), ("Das Spiel ist gerade nicht vorne", "The game is not in front right now"));
            (texte, GRAU)
        }
    };
    Meldung { text, unten, farbe }
}

fn fenster_ereignis(e: Ereignis) {
    match e {
        Ereignis::Beenden => unsafe { PostQuitMessage(0) },
        Ereignis::NeuScannen => mit_app(App::neu_scannen),
        Ereignis::TastenPause => mit_app(|a| a.tasten_abmelden()),
        Ereignis::Geaendert => {
            let _ = fenster::einstellungen().speichern();
        }
        Ereignis::TastenGeaendert => {
            let _ = fenster::einstellungen().speichern();
            // Kann mitten in einer anderen Aktion ankommen, deshalb erst danach.
            sende(WM_TASTEN);
        }
    }
}

/// Die Inventar-Suche läuft in einem eigenen Thread. Sie braucht nur in Menüs etwas Rechenzeit.
fn starte_sucher() -> Sender<Suchbild> {
    let (sender, empfaenger) = channel::<Suchbild>();
    std::thread::spawn(move || {
        icons::vorbereiten();
        let mut sucher = Sucher::default();
        for Suchbild { nummer, bild, von_vorn } in empfaenger {
            if von_vorn {
                sucher = Sucher::default();
            }
            // Geht bei einem Bild etwas schief, fängt die Suche beim nächsten von vorn an. Das Overlay
            // läuft dabei weiter.
            let suche = AssertUnwindSafe(|| {
                let marken = sucher.suche(&bild, (bild.b as f32, bild.h as f32));
                (marken, sucher.lage())
            });
            let (marken, lage) = catch_unwind(suche).unwrap_or_else(|_| {
                sucher = Sucher::default();
                Default::default()
            });
            if let Ok(mut m) = MARKEN.lock() {
                *m = Some((nummer, marken, lage));
            }
            sende(WM_MARKEN);
        }
    });
    sender
}

unsafe extern "system" fn prozedur(overlay: HWND, nachricht: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match nachricht {
        WM_HOTKEY => match w.0 as i32 {
            HK_INVENTAR => mit_app(App::inventar_umschalten),
            HK_NEU => mit_app(App::neu_scannen),
            HK_MENUE => {
                let mut f = HWND::default();
                mit_app(|a| f = a.fenster);
                if IsWindowVisible(f).as_bool() {
                    let _ = ShowWindow(f, SW_HIDE);
                } else {
                    fenster::zeigen(f);
                }
            }
            _ => {}
        },
        WM_TIMER => match w.0 {
            TIMER_INVENTAR => mit_app(|a| {
                a.inventar_takt();
                a.fenster_takt();
            }),
            TIMER_HINWEIS => {
                let _ = KillTimer(overlay, TIMER_HINWEIS);
                mit_app(|a| {
                    a.szene.hinweis = None;
                    a.zeichnen();
                });
            }
            _ => {}
        },
        WM_MARKEN => {
            let neu = MARKEN.lock().ok().and_then(|mut m| m.take());
            if let Some((nummer, marken, lage)) = neu {
                mit_app(|a| a.marken_da(nummer, marken, lage));
            }
        }
        // Wartet das Fenster schon wieder auf eine Taste, kommt danach die nächste Nachricht.
        WM_TASTEN if !fenster::wartet_auf_taste() => mit_app(|a| a.tasten_anmelden()),
        _ => return DefWindowProcW(overlay, nachricht, w, l),
    }
    LRESULT(0)
}

/// Startet das Overlay und läuft, bis es beendet wird. Mit `probe` gilt das Fenster mit diesem Titel
/// als Spiel, und ein laufendes Overlay bleibt in Ruhe.
pub fn starten(probe: Option<&str>) -> Result<()> {
    if let Some(titel) = probe {
        let _ = PROBE.set(HSTRING::from(titel));
    }
    let probe = probe.is_some();
    unsafe {
        // Läuft das Overlay schon (vielleicht eine ältere Version), wird es ersetzt.
        if let Some(alt) = FindWindowW(fenster::KLASSE, None).ok().filter(|_| !probe) {
            let _ = PostMessageW(alt, WM_COMMAND, WPARAM(fenster::ID_BEENDEN as usize), LPARAM(0));
            for _ in 0..60 {
                if FindWindowW(fenster::KLASSE, None).is_err() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        }
        fenster::setze_einstellungen(if probe { Einstellungen { nur_mit_zeiger: false, ..Default::default() } } else { Einstellungen::laden() });
        let instanz = GetModuleHandleW(None)?;
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(prozedur), hInstance: instanz.into(), lpszClassName: KLASSE, ..Default::default() });
        let overlay = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            KLASSE,
            w!("ROB RUN Overlay"),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            instanz,
            None,
        )?;
        OVERLAY.store(overlay.0 as isize, Ordering::Relaxed);
        let fenster = fenster::erstellen(instanz, fenster_ereignis)?;
        let app = App {
            overlay,
            fenster,
            zeichner: Zeichner::neu()?,
            szene: Szene::default(),
            zu_sehen: None,
            gezeichnet: Instant::now(),
            gezeichnet_bei: RECT::default(),
            spiel: RECT::default(),
            suche: starte_sucher(),
            suche_nummer: 0,
            sucht: false,
            gesucht: Instant::now(),
            pause: SUCHPAUSE,
            sucht_gerade: false,
            von_vorn: false,
            verlauf: Verlauf::default(),
            status: Status::Scannt(0),
            zeiger_da: None,
        };
        if !probe {
            app.tasten_anmelden();
        }
        app.fenster_takt();
        SetTimer(overlay, TIMER_INVENTAR, 15, None);
        APP.with(|a| *a.borrow_mut() = Some(app));
        if !probe {
            fenster::zeigen(fenster);
        }
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&m);
            DispatchMessageW(&m);
        }
    }
    APP.take();
    fenster::aufraeumen();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sprache::Sprache;

    #[test]
    fn meldungen_passen_neben_den_knopf() {
        let z = Zeichner::neu().unwrap();
        for sprache in Sprache::ALLE {
            let an = Einstellungen { inventar: true, taste_inventar: 12, sprache, ..Default::default() };
            let aus = Einstellungen { inventar: false, ..an.clone() };
            let suche = [Status::Scannt(0), Status::Scannt(88), Status::KeinInventar, Status::Fertig { items: 88, unklar: 88 }, Status::Fertig { items: 0, unklar: 0 }];
            let mut alle: Vec<Meldung> = suche.into_iter().map(|s| meldung(&an, Some(s), true, false)).collect();
            alle.extend([meldung(&aus, None, true, false), meldung(&an, None, true, false), meldung(&an, None, false, true), meldung(&an, None, false, false)]);
            for m in &alle {
                let breite = fenster::meldung_breite(&z, m).unwrap();
                assert!(breite <= fenster::MELDUNG_PLATZ, "{m:?} braucht {breite}");
            }
            // Jeder Zustand hat seinen eigenen Text.
            for (i, m) in alle.iter().enumerate() {
                assert!(alle[i + 1..].iter().all(|n| n.text != m.text), "{m:?} doppelt");
            }
        }
    }
}
