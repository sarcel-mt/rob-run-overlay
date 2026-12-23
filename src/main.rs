//! Overlay für ROB RUN.
//!
//! Erkennt im offenen Inventar die Items für den Collection Table an ihren Icons und färbt sie grün.
//! Kein Zugriff auf Speicher oder Dateien des Spiels, keine Eingaben an das Spiel.

#![windows_subsystem = "windows"]

mod anzeige;
mod app;
mod bild;
mod daten;
mod einstellungen;
mod fenster;
mod icons;
mod inventar;
mod raster;
mod sprache;
mod status;
mod test_modus;

use windows::core::HSTRING;
use windows::Win32::UI::HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR};

fn main() {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    let wert = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).map(String::as_str);
    let gewuenscht = || wert("--sprache").and_then(sprache::Sprache::aus_kuerzel).unwrap_or_default();
    let ergebnis = if let Some(bild) = wert("--inventar") {
        test_modus::inventar(bild, wert("--spiel"), wert("--aus"), gewuenscht())
    } else if let Some(aus) = wert("--fenster-bild") {
        test_modus::fenster_bild(aus, gewuenscht())
    } else {
        app::starten(wert("--probe"))
    };
    if let Err(e) = ergebnis {
        let sprache = einstellungen::Einstellungen::laden().sprache;
        let text = format!("{}\n\n{e}", sprache.von(("Das Overlay konnte nicht starten.", "The overlay could not start.")));
        if wert("--inventar").is_some() {
            println!("{text}");
        } else {
            unsafe {
                MessageBoxW(None, &HSTRING::from(text), fenster::titel(sprache), MB_ICONERROR);
            }
        }
        std::process::exit(1);
    }
}
