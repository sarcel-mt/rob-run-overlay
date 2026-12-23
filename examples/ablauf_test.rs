//! Spielt mehrere Bilder nacheinander durch wie im Spiel und zeigt, was dabei im Status stehen würde.
//! Zwischen zwei Bildern ist kurz kein Inventar offen, mit `--direkt` folgen sie sofort aufeinander.
//!
//! Aufruf: ablauf_test <Spielbreite> <Spielhöhe> [--direkt] <bild> <bild> ...

#![allow(dead_code)]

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

use bild::Bild;
use std::time::{Duration, Instant};
use windows::Win32::System::WinRT::{RoInitialize, RO_INIT_MULTITHREADED};

fn main() -> windows::core::Result<()> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    unsafe {
        RoInitialize(RO_INIT_MULTITHREADED)?;
    }
    let direkt = args.iter().any(|a| a == "--direkt");
    args.retain(|a| a != "--direkt");
    let spiel: (f32, f32) = (args[0].parse().expect("Breite"), args[1].parse().expect("Höhe"));
    icons::vorbereiten();
    let mut sucher = inventar::Sucher::default();
    let mut verlauf = status::Verlauf::default();
    verlauf.von_vorn();
    let start = Instant::now();
    let mut zeige = |name: &str, bild: &Bild, bilder: usize| {
        println!("== {name}");
        let beginn = Instant::now();
        let mut vorher = None;
        for nr in 1..=bilder {
            let marken = sucher.suche(bild, spiel);
            let status = verlauf.weiter(Instant::now(), sucher.lage(), marken.len());
            if vorher != Some(status) {
                println!("  Bild {nr:2} nach {:4} ms: {}   {:?}", beginn.elapsed().as_millis(), status.text(sprache::Sprache::Deutsch), sucher.lage());
                vorher = Some(status);
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    };
    for pfad in &args[2..] {
        let voll = std::path::absolute(pfad).expect("Pfad").display().to_string();
        let bild = Bild::aus_datei(&voll)?;
        zeige(pfad.rsplit(['\\', '/']).next().unwrap_or_default(), &bild, 14);
        if !direkt {
            zeige("kein Inventar", &Bild { b: bild.b, h: bild.h, px: vec![60; bild.px.len()] }, 7);
        }
    }
    println!("Gesamt {} ms", start.elapsed().as_millis());
    Ok(())
}
