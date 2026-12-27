//! Misst, wie lange jeder Schritt der Suche dauert, und zeigt, was dabei erkannt wurde.
//!
//! Aufruf: cargo run --release --example tempo -- <Durchläufe> <Bild>:<Spielbreite>:<Spielhöhe> ...

#![allow(dead_code)]

#[path = "../src/bild.rs"]
mod bild;
#[path = "../src/daten.rs"]
mod daten;
#[path = "../src/icons.rs"]
mod icons;
#[path = "../src/inventar.rs"]
mod inventar;
#[path = "../src/raster.rs"]
mod raster;

use std::time::Instant;
use windows::Win32::System::WinRT::{RoInitialize, RO_INIT_MULTITHREADED};

/// Mittlerer Wert in Millisekunden. Einzelne Ausreißer durch andere Programme zählen so nicht.
fn mitte(mut werte: Vec<f32>) -> f32 {
    werte.sort_by(f32::total_cmp);
    werte[werte.len() / 2]
}

fn main() -> windows::core::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    unsafe {
        RoInitialize(RO_INIT_MULTITHREADED)?;
    }
    let runden: usize = args[0].parse().expect("Durchläufe");
    icons::vorbereiten();
    println!("{:<26} {:>7} {:>7} {:>7} {:>7} {:>7} {:>7}  Tisch-Items", "Bild", "Grau", "Raster", "bekannt", "Icons", "ERSTES", "WEITER");
    for a in &args[1..] {
        let teile: Vec<&str> = a.rsplitn(3, ':').collect();
        let [h, b, pfad] = teile[..] else { panic!("Bild:Breite:Höhe") };
        let spiel = (b.parse().expect("Breite"), h.parse().expect("Höhe"));
        let voll = std::path::absolute(pfad).expect("Pfad").display().to_string();
        let bild = bild::Bild::aus_datei(&voll)?;
        let mut zeiten: [Vec<f32>; 6] = Default::default();
        let mut namen = Vec::new();
        for _ in 0..runden {
            let ms = |s: Instant| s.elapsed().as_secs_f32() * 1000.0;
            let s = Instant::now();
            let g = raster::Grau::aus(&bild);
            zeiten[0].push(ms(s));
            let s = Instant::now();
            let r = raster::finde(&g, spiel, None);
            zeiten[1].push(ms(s));
            let s = Instant::now();
            raster::finde(&g, spiel, r.first().map(|r| r.abstand));
            zeiten[2].push(ms(s));
            let s = Instant::now();
            for r in &r {
                icons::Stand::neu(&bild, &g, *r, None);
            }
            zeiten[3].push(ms(s));
            // So wie im Programm: ein neues Inventar, danach dasselbe Bild noch einmal
            let mut sucher = inventar::Sucher::default();
            let s = Instant::now();
            let marken = sucher.suche(&bild, spiel);
            zeiten[4].push(ms(s));
            let s = Instant::now();
            sucher.suche(&bild, spiel);
            zeiten[5].push(ms(s));
            namen = marken.iter().map(|m| daten::ITEMS[m.item]).collect();
        }
        let z = zeiten.map(mitte);
        let kurz = pfad.rsplit(['\\', '/']).next().unwrap_or(pfad);
        println!("{kurz:<26} {:>7.1} {:>7.1} {:>7.1} {:>7.1} {:>7.1} {:>7.1}  {}", z[0], z[1], z[2], z[3], z[4], z[5], namen.len());
        println!("  {}", namen.join(", "));
    }
    Ok(())
}
