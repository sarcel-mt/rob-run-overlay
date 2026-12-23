//! Prüft die Inventar-Erkennung an einem Bild und gibt jedes Feld aus.
//!
//! Aufruf: cargo run --release --example inventar_test -- <bild> <Spielbreite> <Spielhöhe>

#![allow(dead_code)]

#[path = "../src/daten.rs"]
mod daten;
#[path = "../src/icons.rs"]
mod icons;
#[path = "../src/bild.rs"]
mod bild;
#[path = "../src/raster.rs"]
mod raster;

use std::time::Instant;
use windows::Win32::System::WinRT::{RoInitialize, RO_INIT_MULTITHREADED};

fn main() -> windows::core::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    unsafe {
        RoInitialize(RO_INIT_MULTITHREADED)?;
    }
    let voll = std::path::absolute(&args[0]).expect("Pfad").display().to_string();
    let bild = bild::Bild::aus_datei(&voll)?;
    let spiel = (args[1].parse().expect("Breite"), args[2].parse().expect("Höhe"));
    icons::vorbereiten();
    let start = Instant::now();
    let raster = raster::finde(&raster::Grau::aus(&bild), spiel, None);
    println!("{}x{}: {} Raster in {} ms", bild.b, bild.h, raster.len(), start.elapsed().as_millis());
    for r in &raster {
        println!("Raster x={:.0} y={:.0} Abstand={:.1} {}x{}", r.x, r.y, r.abstand, r.spalten, r.zeilen);
        let start = Instant::now();
        let mut funde = icons::Stand::neu(&bild, &raster::Grau::aus(&bild), *r, None).items();
        funde.sort_by_key(|f| (f.zeile, f.spalte));
        let ms = start.elapsed().as_millis();
        for f in &funde {
            println!(
                "  {} {} Spalte {} Zeile {} {}x{}: {} | Fehler {:.2}, naechster {:.2}",
                if f.sicher() { "OK" } else { "--" },
                if f.tisch { "TISCH" } else { "     " },
                f.spalte,
                f.zeile,
                f.breit,
                f.hoch,
                f.item.map_or("(nicht bewertet)", |i| daten::ITEMS[i]),
                f.fehler,
                f.zweiter
            );
        }
        println!("  {ms} ms");
    }
    Ok(())
}
