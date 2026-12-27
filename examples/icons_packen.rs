//! Erzeugt `src/icons.bin`: stark verkleinerte Vergleichsbilder aller Item-Icons.
//!
//! Aufruf: cargo run --release --example icons_packen -- <Ordner mit .webp> <items.tsv> <ziel.bin> [Ordner]
//! Im letzten Ordner liegen Bilder direkt aus dem Spiel (`vorlagen/<Kennung>.png`), für Items, die dort
//! anders gezeichnet sind. Sie kommen zusätzlich dazu.
//! Spalten der Liste: Kennung, Gruppe, Seltenheit, Name, Art, Bildpfad, Rastergröße ("2x1" oder leer)

#[path = "../src/daten.rs"]
#[allow(dead_code)]
mod daten;

use windows::core::{Result, HSTRING};
use windows::Graphics::Imaging::{
    BitmapAlphaMode, BitmapDecoder, BitmapPixelFormat, BitmapTransform, ColorManagementMode, ExifOrientationMode,
};
use windows::Storage::{FileAccessMode, StorageFile};
use windows::Win32::System::WinRT::{RoInitialize, RO_INIT_MULTITHREADED};

/// Ein Inventarfeld entspricht in den Vorlagen 128 Pixeln, hier bleiben davon 24 übrig.
const KLEIN: f32 = 24.0 / 128.0;

fn lade(pfad: &str) -> Result<(usize, usize, Vec<u8>)> {
    let datei = StorageFile::GetFileFromPathAsync(&HSTRING::from(pfad))?.get()?;
    let strom = datei.OpenAsync(FileAccessMode::Read)?.get()?;
    let dec = BitmapDecoder::CreateAsync(&strom)?.get()?;
    let daten = dec
        .GetPixelDataTransformedAsync(
            BitmapPixelFormat::Bgra8,
            BitmapAlphaMode::Straight,
            &BitmapTransform::new()?,
            ExifOrientationMode::IgnoreExifOrientation,
            ColorManagementMode::DoNotColorManage,
        )?
        .get()?;
    Ok((dec.PixelWidth()? as usize, dec.PixelHeight()? as usize, daten.DetachPixelData()?.to_vec()))
}

/// Verkleinert mit Flächenmittelung. Ergebnis: R, G, B (mit Alpha vormultipliziert), A.
/// Die Mitte des Icons liegt genau in der Mitte des Ergebnisses, dessen Seiten durch 4 teilbar sind.
fn verkleinere(b: usize, h: usize, px: &[u8]) -> (usize, usize, Vec<[f32; 4]>) {
    let seite = |n: usize| 4 * (n as f32 * KLEIN / 4.0).ceil().max(1.0) as usize;
    let (zb, zh) = (seite(b), seite(h));
    let quelle = |z: usize, zn: usize, n: usize| (z as f32 - zn as f32 / 2.0) / KLEIN + n as f32 / 2.0;
    let mut ziel = Vec::with_capacity(zb * zh);
    for y in 0..zh {
        let (y0, y1) = (quelle(y, zh, h), quelle(y + 1, zh, h));
        for x in 0..zb {
            let (x0, x1) = (quelle(x, zb, b), quelle(x + 1, zb, b));
            let mut summe = [0.0f32; 4];
            for qy in y0.max(0.0) as usize..(y1.max(0.0).ceil() as usize).min(h) {
                let fy = (y1.min(qy as f32 + 1.0) - y0.max(qy as f32)).max(0.0);
                for qx in x0.max(0.0) as usize..(x1.max(0.0).ceil() as usize).min(b) {
                    let f = fy * (x1.min(qx as f32 + 1.0) - x0.max(qx as f32)).max(0.0);
                    let p = &px[(qy * b + qx) * 4..][..4];
                    let a = p[3] as f32 / 255.0;
                    for (s, w) in summe.iter_mut().zip([p[2] as f32 * a, p[1] as f32 * a, p[0] as f32 * a, p[3] as f32]) {
                        *s += w * f;
                    }
                }
            }
            ziel.push(summe.map(|s| s * KLEIN * KLEIN));
        }
    }
    (zb, zh, ziel)
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [ordner, liste, ziel, weitere @ ..] = &args[..] else {
        eprintln!("Aufruf: icons_packen <Ordner> <items.tsv> <ziel.bin> [Ordner mit Bildern aus dem Spiel]");
        std::process::exit(2);
    };
    unsafe {
        RoInitialize(RO_INIT_MULTITHREADED)?;
    }
    let text = std::fs::read_to_string(liste).expect("Liste lesen");
    let mut aus: Vec<u8> = Vec::new();
    let mut anzahl = 0u16;
    for zeile in text.lines() {
        let f: Vec<&str> = zeile.split('\t').collect();
        let [id, gruppe, seltenheit, name, _, bild, raster] = f[..] else { continue };
        let pfad = format!("{ordner}\\{}", bild.rsplit('/').next().unwrap_or_default());
        // Fracht passt nicht in den Rucksack und hat keine Datei.
        if gruppe == "contraband" || !std::path::Path::new(&pfad).exists() {
            continue;
        }
        let name = name.replace('\u{2019}', "'");
        let item = daten::ITEMS.iter().position(|n| *n == name).map_or(u16::MAX, |i| i as u16);
        let (b, h, px) = lade(&pfad)?;
        // Ohne Angabe zählt die Bildgröße: ein Feld ist in der Vorlage 128 Pixel groß.
        // Alles über 2x2 sind Waffen, die nie bewertet werden.
        let zellen = |n: usize| n.saturating_sub(3).div_ceil(128).max(1);
        let (breit, hoch) = match raster.split_once('x') {
            Some((b, h)) => (b.parse().expect("Breite"), h.parse().expect("Höhe")),
            None => (zellen(b), zellen(h)),
        };
        if breit > 2 || hoch > 2 {
            continue;
        }
        let (b, h, px) = verkleinere(b, h, &px);
        let mut fassungen = vec![(b, h, px)];
        // Die Sammelfiguren schauen im Spiel in die andere Richtung als auf den Vorlagen.
        if id.starts_with("toy_") {
            let (b, h, px) = &fassungen[0];
            let gespiegelt = px.chunks(*b).flat_map(|zeile| zeile.iter().rev().copied()).collect();
            fassungen.push((*b, *h, gespiegelt));
        }
        // Manche Icons zeichnet das Spiel je nach Stückzahl anders, die weiteren heißen id-2, id-3, ...
        for ordner in weitere {
            for nummer in ["", "-2", "-3", "-4"] {
                let pfad = format!("{ordner}\\{id}{nummer}.png");
                if std::path::Path::new(&pfad).exists() {
                    let (b, h, px) = lade(&pfad)?;
                    fassungen.push(verkleinere(b, h, &px));
                }
            }
        }
        for (b, h, px) in fassungen {
            aus.extend(item.to_le_bytes());
            aus.push(seltenheit.parse().expect("Seltenheit"));
            aus.push((breit << 4 | hoch) as u8);
            aus.push(b as u8);
            aus.push(h as u8);
            for p in &px {
                // Farbe mit 5/6/5 Bit, Deckkraft mit 8 Bit
                let teil = |v: f32, max: f32| (v / 255.0 * max).round() as u16;
                let farbe = teil(p[0], 31.0) << 11 | teil(p[1], 63.0) << 5 | teil(p[2], 31.0);
                aus.extend(farbe.to_le_bytes());
                aus.push(p[3].round() as u8);
            }
            anzahl += 1;
        }
    }    let mut datei = anzahl.to_le_bytes().to_vec();
    datei.extend(aus);
    std::fs::write(ziel, &datei).expect("Ziel schreiben");
    println!("{anzahl} Icons, {} KB", datei.len() / 1024);
    Ok(())
}
