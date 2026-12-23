//! Prüft die Inventar-Erkennung an echten Spielbildern unter erschwerten Bedingungen: andere
//! Feldgrößen, andere Helligkeit, ein Zeichen in einer Ecke, Aufhellung unter der Maus.
//!
//! Aufruf: echte_bilder <Ordner> <soll.tsv> [nur dieses Bild]
//! soll.tsv je Zeile: Bild, Spielbreite, Spielhöhe, Raster als "x,y,Abstand" und die Tisch-Items als
//! "Name@Spalte,Zeile,Breite,Höhe", mit "; " getrennt. Mit ! davor: gehört nicht an den Tisch, muss
//! erkannt werden und darf keine Farbe bekommen. Mit ? davor: von anderen Programmen übermalt, zählt nicht.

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

use bild::Kasten;
use inventar::{Marke, Sucher};
use bild::Bild;
use std::time::Instant;
use windows::Win32::System::WinRT::{RoInitialize, RO_INIT_MULTITHREADED};

fn skaliert(q: &Bild, f: f32) -> Bild {
    let (b, h) = ((q.b as f32 * f) as usize, (q.h as f32 * f) as usize);
    let mut px = vec![255u8; b * h * 4];
    for y in 0..h {
        for x in 0..b {
            // Flächenmittel beim Verkleinern, lineare Mischung beim Vergrößern
            let (x0, y0) = (x as f32 / f, y as f32 / f);
            let w = (1.0 / f).max(1.0);
            let mut s = [0.0f32; 3];
            let mut n = 0.0;
            for qy in y0.floor() as usize..((y0 + w).ceil() as usize).min(q.h) {
                for qx in x0.floor() as usize..((x0 + w).ceil() as usize).min(q.b) {
                    let g = ((x0 + w).min(qx as f32 + 1.0) - x0.max(qx as f32)).max(0.0) * ((y0 + w).min(qy as f32 + 1.0) - y0.max(qy as f32)).max(0.0);
                    for k in 0..3 {
                        s[k] += g * q.px[(qy * q.b + qx) * 4 + k] as f32;
                    }
                    n += g;
                }
            }
            for k in 0..3 {
                px[(y * b + x) * 4 + k] = (s[k] / n.max(0.001)).round() as u8;
            }
        }
    }
    Bild { b, h, px }
}

fn helligkeit(q: &Bild, gamma: f32) -> Bild {
    let tabelle: Vec<u8> = (0..256).map(|v| ((v as f32 / 255.0).powf(gamma) * 255.0).round() as u8).collect();
    Bild { px: q.px.iter().enumerate().map(|(i, &v)| if i % 4 == 3 { v } else { tabelle[v as usize] }).collect(), ..*q }
}

/// Malt auf jedes Item eine kleine Lupe in die Ecke `ecke` (0 bis 3) seines Felds.
fn mit_lupe(q: &Bild, marken: &[Marke], ecke: usize, farbe: [u8; 3]) -> Bild {
    let mut px = q.px.clone();
    for m in marken {
        let feld = m.ort.b.min(m.ort.h);
        let r = 0.105 * feld;
        let cx = if ecke % 2 == 0 { m.ort.x + 0.15 * feld } else { m.ort.x + m.ort.b - 0.19 * feld };
        let cy = if ecke < 2 { m.ort.y + 0.15 * feld } else { m.ort.y + m.ort.h - 0.19 * feld };
        for y in (cy - 2.0 * r) as usize..(cy + 2.6 * r) as usize {
            for x in (cx - 2.0 * r) as usize..(cx + 2.6 * r) as usize {
                let (dx, dy) = (x as f32 - cx, y as f32 - cy);
                let ring = ((dx * dx + dy * dy).sqrt() - r).abs() < 0.035 * feld;
                let griff = dx > 0.5 * r && dx < 2.0 * r && (dx - dy).abs() < 0.04 * feld;
                if (ring || griff) && x < q.b && y < q.h {
                    px[(y * q.b + x) * 4..][..3].copy_from_slice(&farbe);
                }
            }
        }
    }
    Bild { px, ..*q }
}

/// Hellt jedes Feld auf, wie wenn die Maus darüber steht.
fn aufgehellt(q: &Bild, marken: &[Marke]) -> Bild {
    let mut px = q.px.clone();
    for m in marken {
        for y in m.ort.y as usize + 2..((m.ort.y + m.ort.h) as usize - 2).min(q.h) {
            for x in m.ort.x as usize + 2..((m.ort.x + m.ort.b) as usize - 2).min(q.b) {
                for k in 0..3 {
                    let v = &mut px[(y * q.b + x) * 4 + k];
                    *v = (*v as f32 * 0.82 + 45.0).min(255.0) as u8;
                }
            }
        }
    }
    Bild { px, ..*q }
}

fn main() -> windows::core::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    unsafe {
        RoInitialize(RO_INIT_MULTITHREADED)?;
    }
    icons::vorbereiten();
    let (mut soll_summe, mut da_summe, mut falsch_summe) = (0, 0, 0);
    for zeile in std::fs::read_to_string(&args[1]).expect("Sollwerte").lines().filter(|z| args.get(2).map_or(!z.trim().is_empty(), |nur| z.starts_with(nur.as_str()))) {
        let f: Vec<&str> = zeile.split('\t').collect();
        let bild = Bild::aus_datei(&format!("{}\\{}", args[0], f[0]))?;
        let (sb, sh): (f32, f32) = (f[1].parse().expect("Breite"), f[2].parse().expect("Höhe"));
        let zahlen = |s: &str| s.split(',').map(|z| z.trim().parse::<f32>().expect("Zahl")).collect::<Vec<f32>>();
        let gitter = zahlen(f[3]);
        // Wo im Bild welches Item liegt
        let arten: Vec<char> = f[4].split("; ").map(|s| s.chars().next().unwrap_or(' ')).collect();
        let vorlage: Vec<Marke> = f[4]
            .split("; ")
            .map(|s| s.trim_start_matches(['!', '?']))
            .map(|s| {
                let (name, ort) = s.split_once('@').expect("Name@Ort");
                let o = zahlen(ort);
                let ort = Kasten { x: gitter[0] + o[0] * gitter[2], y: gitter[1] + o[1] * gitter[2], b: o[2] * gitter[2], h: o[3] * gitter[2] };
                Marke { ort, item: daten::ITEMS.iter().position(|n| *n == name).unwrap_or_else(|| panic!("unbekannt: {name}")) }
            })
            .collect();
        let feld = gitter[2];
        let mut faelle: Vec<(String, Bild, f32)> = vec![("original".into(), skaliert(&bild, 1.0), 1.0)];
        for ziel in [50.7f32, 55.2, 58.5, 63.3, 67.6, 76.0] {
            let k = ziel / feld;
            faelle.push((format!("Feld {ziel}"), skaliert(&bild, k), k));
            for g in [0.75, 1.3] {
                faelle.push((format!("Feld {ziel} Gamma {g}"), helligkeit(&skaliert(&bild, k), g), k));
            }
            for ecke in 0..4 {
                let farbe = if ecke % 2 == 0 { [240, 240, 240] } else { [60, 255, 190] };
                faelle.push((format!("Feld {ziel} Lupe {ecke}"), skaliert(&mit_lupe(&bild, &vorlage, ecke, farbe), k), k));
            }
            faelle.push((format!("Feld {ziel} Maus"), skaliert(&aufgehellt(&bild, &vorlage), k), k));
        }
        let (mut dauer, mut n) = (0, 0);
        for (name, b, k) in &faelle {
            let start = Instant::now();
            let marken = Sucher::default().suche(b, (sb * k, sh * k));
            dauer += start.elapsed().as_millis();
            n += 1;
            let funde: Vec<(icons::Fund, Kasten)> = raster::finde(&raster::Grau::aus(b), (sb * k, sh * k), None)
                .iter()
                .flat_map(|r| icons::Stand::neu(b, &raster::Grau::aus(b), *r, None).items().into_iter().map(|f| (f, f.ort(r))))
                .collect();
            let mut offen: Vec<Marke> = Vec::new();
            let mut falsch = Vec::new();
            for (v, art) in vorlage.iter().zip(&arten) {
                // Was der Tisch nicht braucht, steht nicht in den Marken, muss aber erkannt sein.
                let erkannt = funde.iter().any(|(f, o)| {
                    f.sicher() && f.item == Some(v.item) && (o.x - v.ort.x * k).abs() + (o.y - v.ort.y * k).abs() < 0.2 * v.ort.h * k && (o.b - v.ort.b * k).abs() < 3.0
                });
                if *art != '!' || !erkannt {
                    offen.push(*v);
                }
            }
            for m in &marken {
                let hier = |o: &Marke| {
                    let a = 0.2 * o.ort.b.min(o.ort.h) * k;
                    (o.ort.x * k - m.ort.x).abs() < a && (o.ort.y * k - m.ort.y).abs() < a && (o.ort.b * k - m.ort.b).abs() < a && (o.ort.h * k - m.ort.h).abs() < a
                };
                match offen.iter().position(hier) {
                    Some(i) => drop(offen.remove(i)),
                    None => falsch.push(daten::ITEMS[m.item]),
                }
            }
            offen.retain(|o| !vorlage.iter().zip(&arten).any(|(v, a)| *a == '?' && v == o));
            let zaehlt = arten.iter().filter(|a| **a != '?').count();
            soll_summe += zaehlt;
            da_summe += zaehlt - offen.len();
            falsch_summe += falsch.len();
            if !offen.is_empty() || !falsch.is_empty() {
                // Was wurde an der Stelle stattdessen gesehen?
                let fehlt: Vec<String> = offen
                    .iter()
                    .map(|o| {
                        let (x, y) = ((o.ort.x + o.ort.b / 2.0) * k, (o.ort.y + o.ort.h / 2.0) * k);
                        let da = funde.iter().find(|(_, r)| x > r.x && x < r.x + r.b && y > r.y && y < r.y + r.h);
                        let als = da.map_or("nichts".to_string(), |(f, _)| {
                            format!("{} {:.2}/{:.2}", f.item.map_or("anderes", |i| if i == o.item { "=" } else { daten::ITEMS[i] }), f.fehler, f.zweiter.min(9.0))
                        });
                        format!("{} ({als})", daten::ITEMS[o.item])
                    })
                    .collect();
                let r = raster::finde(&raster::Grau::aus(b), (sb * k, sh * k), None);
                let lagen: Vec<String> = r.iter().map(|r| format!("{:.1},{:.1},{:.2} {}x{}", r.x - gitter[0] * k, r.y - gitter[1] * k, r.abstand - gitter[2] * k, r.spalten, r.zeilen)).collect();
                println!("  {} | {name}: fehlt [{}] falsch [{}] Raster {}", f[0], fehlt.join(", "), falsch.join(", "), lagen.join(" / "));
            }
        }
        println!("{}: {n} Fälle, je {} ms", f[0], dauer / n);
    }
    println!("GESAMT: {da_summe} von {soll_summe} gefunden, {falsch_summe} falsch");
    Ok(())
}