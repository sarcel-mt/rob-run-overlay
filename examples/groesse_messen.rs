//! Misst an echten Bildern, wie groß und wo das Spiel ein bekanntes Icon zeichnet.
//!
//! Aufruf: groesse_messen <bild> <x> <y> <feld> <icon-ordner> <spalte,zeile,breit,hoch,datei> ...

#![allow(dead_code)]

#[path = "../src/bild.rs"]
mod bild;

use bild::Bild;
use windows::Win32::System::WinRT::{RoInitialize, RO_INIT_MULTITHREADED};

/// Flächenmittel des Icons (vormultipliziert, BGRA) über ein Rechteck in Icon-Pixeln.
fn mittel(i: &Bild, x0: f32, y0: f32, x1: f32, y1: f32) -> [f32; 4] {
    let mut s = [0.0; 4];
    for y in y0.floor() as i32..y1.ceil() as i32 {
        let fy = y1.min(y as f32 + 1.0) - y0.max(y as f32);
        for x in x0.floor() as i32..x1.ceil() as i32 {
            if x < 0 || y < 0 || x >= i.b as i32 || y >= i.h as i32 {
                continue;
            }
            let f = fy * (x1.min(x as f32 + 1.0) - x0.max(x as f32));
            let p = &i.px[(y as usize * i.b + x as usize) * 4..][..4];
            for k in 0..4 {
                s[k] += f * p[k] as f32;
            }
        }
    }
    let a = (x1 - x0) * (y1 - y0);
    s.map(|v| v / a)
}

fn main() -> windows::core::Result<()> {
    let a: Vec<String> = std::env::args().skip(1).collect();
    unsafe {
        RoInitialize(RO_INIT_MULTITHREADED)?;
    }
    let bild = Bild::aus_datei(&a[0])?;
    let zahl = |s: &str| s.parse::<f32>().expect("Zahl");
    let (rx, ry, feld) = (zahl(&a[1]), zahl(&a[2]), zahl(&a[3]));
    for e in &a[5..] {
        let t: Vec<&str> = e.split(',').collect();
        let (s, z, br, ho) = (zahl(t[0]), zahl(t[1]), zahl(t[2]), zahl(t[3]));
        let icon = Bild::aus_datei(&format!("{}\\{}.webp", a[4], t[4]))?;
        let (x0, y0) = ((rx + s * feld).round() as i32 + 3, (ry + z * feld).round() as i32 + 3);
        let (b, h) = ((br * feld) as i32 - 6, (ho * feld) as i32 - 6);
        let punkt = |x: i32, y: i32| {
            let i = ((y0 + y) as usize * bild.b + (x0 + x) as usize) * 4;
            [bild.px[i] as f32, bild.px[i + 1] as f32, bild.px[i + 2] as f32]
        };
        // Hintergrund: senkrechter Verlauf, abgelesen am linken und rechten Rand
        let grund: Vec<[f32; 3]> = (0..h)
            .map(|y| {
                let mut r: Vec<[f32; 3]> = [0, 1, b - 2, b - 1].iter().map(|&x| punkt(x, y)).collect();
                r.sort_by(|p, q| (p[0] + p[1] + p[2]).total_cmp(&(q[0] + q[1] + q[2])));
                std::array::from_fn(|k| (r[1][k] + r[2][k]) / 2.0)
            })
            .collect();
        let fehler = |gr: f32, dx: f32, dy: f32, sprung: i32| {
            let (ib, ih) = (icon.b as f32 * gr, icon.h as f32 * gr);
            let (ix, iy) = ((b as f32 - ib) / 2.0 + dx, (h as f32 - ih) / 2.0 + dy);
            let (mut summe, mut leer) = (0.0, 0.0);
            for y in (0..h).step_by(sprung as usize) {
                for x in (0..b).step_by(sprung as usize) {
                    // Preis und Stückzahl nicht mitzählen
                    if (y as f32) < 0.22 * feld && x as f32 > b as f32 - 0.7 * feld || y as f32 > h as f32 - 0.25 * feld {
                        continue;
                    }
                    let q = mittel(&icon, (x as f32 - ix) / gr, (y as f32 - iy) / gr, (x as f32 + 1.0 - ix) / gr, (y as f32 + 1.0 - iy) / gr);
                    let p = punkt(x, y);
                    let g = grund[y as usize];
                    for k in 0..3 {
                        summe += (p[k] - q[k] - g[k] * (1.0 - q[3] / 255.0)).powi(2).min(6000.0);
                        leer += (p[k] - g[k]).powi(2).min(6000.0);
                    }
                }
            }
            summe / leer.max(1.0)
        };
        let mut best = (f32::MAX, 0.0, 0.0, 0.0);
        let k = feld / 128.0;
        for g in 0..36 {
            let gr = (0.55 + g as f32 * 0.02) * k;
            for dy in -5..=5 {
                for dx in -5..=5 {
                    let (dx, dy) = (dx as f32 * 1.5, dy as f32 * 1.5);
                    let f = fehler(gr, dx, dy, 3);
                    if f < best.0 {
                        best = (f, gr, dx, dy);
                    }
                }
            }
        }
        let grob = best;
        best.0 = f32::MAX;
        for g in -4..=4 {
            for dy in -4..=4 {
                for dx in -4..=4 {
                    let (gr, dx, dy) = (grob.1 + g as f32 * 0.005 * k, grob.2 + dx as f32 * 0.4, grob.3 + dy as f32 * 0.4);
                    let f = fehler(gr, dx, dy, 2);
                    if f < best.0 {
                        best = (f, gr, dx, dy);
                    }
                }
            }
        }
        let gr = best.1 / k;
        let fuell = (br * 128.0 / icon.b as f32).min(ho * 128.0 / icon.h as f32);
        println!(
            "{:<20} Icon {:>3}x{:<3} Feld {br}x{ho}  Fehler {:.2}  Groesse {gr:.3}  Lage {:+.3} {:+.3}  passend {fuell:.3}  Verhaeltnis {:.3}  belegt {:.2} x {:.2}",
            t[4], icon.b, icon.h, best.0, best.2 / feld, best.3 / feld, gr / fuell,
            icon.b as f32 * gr / 128.0 / br, icon.h as f32 * gr / 128.0 / ho
        );
    }
    Ok(())
}
