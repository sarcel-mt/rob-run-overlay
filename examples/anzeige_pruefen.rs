//! Zeigt für einen Moment zwei kleine Markierungen in der Bildschirmecke und prüft, ob sie auf
//! Bildschirmfotos zu sehen sind und sich sauber herausrechnen lassen.
//!
//! Aufruf: cargo run --release --example anzeige_pruefen

#![allow(dead_code)]

#[path = "../src/anzeige.rs"]
mod anzeige;
#[path = "../src/daten.rs"]
mod daten;
#[path = "../src/icons.rs"]
mod icons;
#[path = "../src/inventar.rs"]
mod inventar;
#[path = "../src/bild.rs"]
mod bild;
#[path = "../src/raster.rs"]
mod raster;
#[path = "../src/sprache.rs"]
mod sprache;
#[path = "../src/status.rs"]
mod status;

use anzeige::{Szene, Zeichner};
use bild::Kasten;
use inventar::Marke;
use bild::Bild;
use std::time::Duration;
use windows::core::{w, Result};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{CreateSolidBrush, UpdateWindow};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
use windows::Win32::UI::WindowsAndMessaging::*;

unsafe extern "system" fn prozedur(f: HWND, n: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    DefWindowProcW(f, n, w, l)
}

fn unterschied(a: &Bild, b: &Bild) -> (f32, u8) {
    let d: Vec<u8> = a.px.chunks(4).zip(b.px.chunks(4)).flat_map(|(a, b)| (0..3).map(|k| a[k].abs_diff(b[k]))).collect();
    (d.iter().map(|&v| v as f32).sum::<f32>() / d.len() as f32, d.iter().copied().max().unwrap_or(0))
}

fn main() -> Result<()> {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let instanz = GetModuleHandleW(None)?;
        let klasse = w!("RobRunOverlayAnzeigePruefen");
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(prozedur), hInstance: instanz.into(), lpszClassName: klasse, ..Default::default() });
        let stil = WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
        // Ruhiger Hintergrund unter der Markierung, damit nur sie den Unterschied macht
        let bunt = w!("RobRunOverlayAnzeigePruefenGrund");
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(prozedur), hInstance: instanz.into(), lpszClassName: bunt, hbrBackground: CreateSolidBrush(COLORREF(0x0046_5a30)), ..Default::default() });
        let unten = WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
        let grund = CreateWindowExW(unten, bunt, w!(""), WS_POPUP, 0, 0, 100, 50, None, None, instanz, None)?;
        let _ = ShowWindow(grund, SW_SHOWNOACTIVATE);
        let _ = UpdateWindow(grund);
        std::thread::sleep(Duration::from_millis(70));
        let f = CreateWindowExW(stil, klasse, w!(""), WS_POPUP, 0, 0, 0, 0, None, None, instanz, None)?;
        let ort = Kasten { x: 0.0, y: 0.0, b: 50.0, h: 50.0 };
        let marken = vec![Marke { ort, item: 0 }, Marke { ort: Kasten { x: 50.0, ..ort }, item: 0 }];
        let flaeche = Zeichner::neu()?.zeichne(100, 50, &Szene { marken, ..Default::default() })?;
        let r = RECT { left: 0, top: 0, right: 100, bottom: 50 };
        let vorher = Bild::aufnehmen(&r)?;
        flaeche.auf_fenster(f, 0, 0)?;
        let _ = ShowWindow(f, SW_SHOWNOACTIVATE);
        std::thread::sleep(Duration::from_millis(70));
        let mut mit = Bild::aufnehmen(&r)?;
        DestroyWindow(f)?;
        std::thread::sleep(Duration::from_millis(70));
        let nachher = Bild::aufnehmen(&r)?;
        DestroyWindow(grund)?;
        println!("Hintergrund selbst verändert (Mittel, Max): {:?}", unterschied(&vorher, &nachher));
        println!("Mit Markierung auf dem Foto: {:?}", unterschied(&vorher, &mit));
        flaeche.herausrechnen(&mut mit);
        println!("Nach dem Herausrechnen: {:?}", unterschied(&vorher, &mit));
    }
    Ok(())
}
