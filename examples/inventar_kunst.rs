//! Prüft die Inventar-Erkennung mit allen Items an nachgebauten Taschen. Links daneben liegt meistens
//! wie im Spiel ein Tresor mit eigener Scrollleiste, rechts die Ausrüstung.
//!
//! Aufruf: inventar_kunst <Icon-Ordner> <items.tsv> <Breite> <Höhe> <Feldabstand> [beispiel.bmp] [Startwert]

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

use bild::Bild;
use std::time::Instant;
use windows::Win32::System::WinRT::{RoInitialize, RO_INIT_MULTITHREADED};

struct Icon {
    name: String,
    item: Option<usize>,
    seltenheit: u8,
    breit: usize,
    hoch: usize,
    bild: Bild,
}

/// Einfacher Zufall, damit jeder Lauf dieselben Bilder erzeugt.
struct Zufall(u64);

impl Zufall {
    fn zahl(&mut self, von: f32, bis: f32) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        von + (self.0 % 10_000) as f32 / 10_000.0 * (bis - von)
    }
}

const ZIFFERN: [[u8; 7]; 12] = [
    [14, 17, 19, 21, 25, 17, 14],
    [4, 12, 4, 4, 4, 4, 14],
    [14, 17, 1, 2, 4, 8, 31],
    [31, 2, 4, 2, 1, 17, 14],
    [2, 6, 10, 18, 31, 2, 2],
    [31, 16, 30, 1, 1, 17, 14],
    [6, 8, 16, 30, 17, 17, 14],
    [31, 1, 2, 4, 8, 8, 8],
    [14, 17, 17, 14, 17, 17, 14],
    [14, 17, 17, 15, 1, 2, 12],
    [4, 15, 20, 14, 5, 30, 4],
    [0, 0, 0, 0, 0, 12, 12],
];

fn setze(b: &mut Bild, x: i32, y: i32, farbe: [f32; 3], a: f32) {
    if x < 0 || y < 0 || x >= b.b as i32 || y >= b.h as i32 {
        return;
    }
    let i = (y as usize * b.b + x as usize) * 4;
    for k in 0..3 {
        let alt = b.px[i + k] as f32;
        b.px[i + k] = (alt + (farbe[2 - k] - alt) * a).round().clamp(0.0, 255.0) as u8;
    }
}

fn flaeche(b: &mut Bild, x: f32, y: f32, br: f32, h: f32, farbe: impl Fn(f32) -> [f32; 3], a: f32) {
    let (x0, x1) = (x.round() as i32, (x + br).round() as i32);
    let (y0, y1) = (y.round() as i32, (y + h).round() as i32);
    for py in y0..y1 {
        let f = farbe((py - y0) as f32 / (y1 - y0).max(1) as f32);
        for px in x0..x1 {
            setze(b, px, py, f, a);
        }
    }
}

/// Weißer Text, rechtsbündig bis `rechts`.
fn text(b: &mut Bild, t: &str, rechts: f32, oben: f32, hoehe: f32) {
    let p = hoehe / 7.0;
    let start = rechts - t.chars().count() as f32 * 6.0 * p;
    for (n, c) in t.chars().enumerate() {
        let muster = ZIFFERN[c.to_digit(10).map_or(if c == '$' { 10 } else { 11 }, |d| d as usize)];
        for py in 0..hoehe.round() as i32 {
            for px in 0..(5.0 * p).round() as i32 {
                let (zx, zy) = ((px as f32 / p) as usize, (py as f32 / p) as usize);
                if zy < 7 && zx < 5 && muster[zy] >> (4 - zx) & 1 == 1 {
                    let (x, y) = ((start + n as f32 * 6.0 * p).round() as i32 + px, oben.round() as i32 + py);
                    setze(b, x + 1, y + 1, [0.0; 3], 0.6);
                    setze(b, x, y, [245.0; 3], 1.0);
                }
            }
        }
    }
}

fn verlauf(seltenheit: u8) -> ([f32; 3], [f32; 3]) {
    match seltenheit {
        1 => ([38.0, 38.0, 37.0], [50.0, 50.0, 49.0]),
        2 => ([38.0, 48.0, 35.0], [46.0, 88.0, 46.0]),
        4 => ([66.0, 48.0, 70.0], [122.0, 74.0, 132.0]),
        5 => ([46.0, 46.0, 28.0], [158.0, 136.0, 30.0]),
        _ => ([60.0, 34.0, 34.0], [146.0, 50.0, 46.0]),
    }
}

/// Spielwelt hinter dem Inventar, bewegt sich mit der Zeit.
struct Welt {
    /// Welle und harte Kanten je Bildspalte und Bildzeile
    x: Vec<(f32, f32)>,
    y: Vec<(f32, f32)>,
}

impl Welt {
    fn neu(b: usize, h: usize, zeit: f32) -> Welt {
        let kante = |v: f32, breit: f32, hoch: f32| if v.fract() < breit { hoch } else { 0.0 };
        Welt {
            x: (0..b).map(|x| x as f32).map(|x| ((x / 61.0 + zeit).sin(), kante((x + 25.0 * zeit) / 140.0, 0.35, 60.0))).collect(),
            y: (0..h).map(|y| y as f32).map(|y| ((y / 47.0 - 0.6 * zeit).cos(), kante((y + 900.0 - 12.0 * zeit) / 210.0, 0.12, 70.0))).collect(),
        }
    }

    fn farbe(&self, x: usize, y: usize) -> [f32; 3] {
        let ((wx, kante), (wy, balken)) = (self.x[x.min(self.x.len() - 1)], self.y[y.min(self.y.len() - 1)]);
        let a = wx * wy;
        [105.0 + 70.0 * a + kante, 100.0 + 55.0 * a + balken, 92.0 - 40.0 * a + 0.5 * kante]
    }
}

/// So viele Felder liegt der Tresor links von der Tasche (gemessen an einem echten Bild).
const TRESOR: f32 = 6.682;

/// Einfarbige oder verlaufende Fläche, durch die zum Teil `durch` die Spielwelt scheint.
#[allow(clippy::too_many_arguments)]
fn durchsichtig(b: &mut Bild, x: f32, y: f32, br: f32, h: f32, oben: [f32; 3], unten: [f32; 3], durch: f32, welt: &Welt) {
    let (x0, x1, y0, y1) = (x.round() as i32, (x + br).round() as i32, y.round() as i32, (y + h).round() as i32);
    for py in y0..y1 {
        let t = (py - y0) as f32 / (y1 - y0).max(1) as f32;
        for px in x0..x1 {
            let w = welt.farbe(px.max(0) as usize, py.max(0) as usize);
            setze(b, px, py, std::array::from_fn(|k| (oben[k] + (unten[k] - oben[k]) * t) * (1.0 - durch) + durch * w[k]), 1.0);
        }
    }
}

/// Was das Spiel zusätzlich mit einem Feld macht.
#[derive(Clone, Copy, Default)]
struct Besonderes {
    /// Lupe in einer Ecke (0 bis 3), 4: unten links, genau wie im Spiel
    lupe: Option<usize>,
    /// Maus steht darauf
    maus: bool,
    /// Liegt schon im Collection Table: greller Haken in der Mitte
    haken: bool,
}

fn male_icon(b: &mut Bild, icon: &Icon, x: f32, y: f32, a: f32, art: Besonderes, welt: &Welt, z: &mut Zufall) {
    let (fb, fh) = (icon.breit as f32 * a, icon.hoch as f32 * a);
    let (oben, unten) = verlauf(icon.seltenheit);
    durchsichtig(b, x + 1.0, y + 1.0, fb - 2.0, fh - 2.0, oben, unten, 0.10, welt);
    // Größe und Lage wie im Spiel gemessen
    let groesse = z.zahl(0.835, 0.855) * a / 128.0;
    let (ib, ih) = (icon.bild.b as f32 * groesse, icon.bild.h as f32 * groesse);
    let ix = x + (fb - ib) / 2.0 + z.zahl(-0.015, 0.015) * a;
    let iy = y + (fh - ih) / 2.0 + z.zahl(-0.015, 0.015) * a;
    for py in iy.floor() as i32..=(iy + ih).ceil() as i32 {
        for px in ix.floor() as i32..=(ix + ib).ceil() as i32 {
            // Flächenmittel über das Vorlagenbild
            let (q0, q1) = ((px as f32 - ix) / groesse, (px as f32 + 1.0 - ix) / groesse);
            let (r0, r1) = ((py as f32 - iy) / groesse, (py as f32 + 1.0 - iy) / groesse);
            let mut s = [0.0f32; 4];
            let mut n = 0.0;
            for qy in r0.floor() as i32..r1.ceil() as i32 {
                for qx in q0.floor() as i32..q1.ceil() as i32 {
                    n += 1.0;
                    if qx >= 0 && qy >= 0 && (qx as usize) < icon.bild.b && (qy as usize) < icon.bild.h {
                        let p = &icon.bild.px[(qy as usize * icon.bild.b + qx as usize) * 4..][..4];
                        for k in 0..4 {
                            s[k] += p[k] as f32;
                        }
                    }
                }
            }
            if n > 0.0 && s[3] > 0.0 && px >= 0 && py >= 0 && (px as usize) < b.b && (py as usize) < b.h {
                let i = (py as usize * b.b + px as usize) * 4;
                let deckung = s[3] / n / 255.0;
                for k in 0..3 {
                    b.px[i + k] = (s[k] / n + b.px[i + k] as f32 * (1.0 - deckung)).min(255.0) as u8;
                }
            }
        }
    }
    if z.zahl(0.0, 1.0) < 0.5 {
        let preis = format!("${}", [156.0, 2.696, 380.0, 27.784, 590.0][z.zahl(0.0, 4.99) as usize]);
        text(b, &preis, x + fb - 0.03 * a, y + 0.05 * a, 0.17 * a);
    }
    if z.zahl(0.0, 1.0) < 0.3 {
        text(b, &format!("{}", z.zahl(2.0, 60.0) as u32), x + fb - 0.05 * a, y + fh - 0.23 * a, 0.17 * a);
    }
    if art.lupe == Some(4) {
        // Kleiner weißer Ring, der Griff zeigt nach links unten
        let (cx, cy, r) = (x + 0.17 * a, y + fh - 0.21 * a, 0.062 * a);
        for py in (cy - 0.1 * a) as i32..(cy + 0.17 * a) as i32 {
            for px in (cx - 0.17 * a) as i32..(cx + 0.1 * a) as i32 {
                let (dx, dy) = (px as f32 + 0.5 - cx, py as f32 + 0.5 - cy);
                let ring = ((dx * dx + dy * dy).sqrt() - r).abs() < 0.018 * a;
                if ring || dx < -0.6 * r && dx > -1.7 * r && (dx + dy).abs() < 0.026 * a {
                    setze(b, px, py, [245.0; 3], 1.0);
                }
            }
        }
    } else if let Some(ecke) = art.lupe {
        let r = 0.10 * a;
        let cx = if ecke % 2 == 0 { x + 0.15 * a } else { x + fb - 0.2 * a };
        let cy = if ecke < 2 { y + 0.15 * a } else { y + fh - 0.2 * a };
        for py in (cy - 2.0 * r) as i32..(cy + 2.4 * r) as i32 {
            for px in (cx - 2.0 * r) as i32..(cx + 2.4 * r) as i32 {
                let (dx, dy) = (px as f32 - cx, py as f32 - cy);
                let ring = ((dx * dx + dy * dy).sqrt() - r).abs() < 0.03 * a;
                if ring || dx > 0.6 * r && dx < 1.9 * r && (dx - dy).abs() < 0.035 * a {
                    setze(b, px, py, if ecke == 1 { [190.0, 255.0, 60.0] } else { [240.0; 3] }, 1.0);
                }
            }
        }
    }
    if art.haken {
        // Form und Farbe an einem echten Bild gemessen
        let (cx, cy) = (x + fb / 2.0, y + fh / 2.0 + 0.04 * a);
        for px in (cx - 0.17 * a) as i32..(cx + 0.17 * a) as i32 {
            let dx = px as f32 + 0.5 - cx;
            let oben = cy + 0.03 * a - dx.abs() * if dx < 0.0 { 0.75 } else { 1.0 };
            for py in oben as i32..(oben + 0.11 * a) as i32 {
                setze(b, px, py, [200.0, 245.0, 48.0], 1.0);
            }
        }
    }
    if art.maus {
        flaeche(b, x + 1.0, y + 1.0, fb - 2.0, fh - 2.0, |_| [255.0; 3], 0.12);
    }
}

fn gamma(b: &mut Bild, g: f32) {
    let tabelle: Vec<u8> = (0..256).map(|v| ((v as f32 / 255.0).powf(g) * 255.0).round() as u8).collect();
    b.px.iter_mut().enumerate().filter(|(i, _)| i % 4 != 3).for_each(|(_, v)| *v = tabelle[*v as usize]);
}

fn main() -> windows::core::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    unsafe {
        RoInitialize(RO_INIT_MULTITHREADED)?;
    }
    let (b, h): (usize, usize) = (args[2].parse().expect("Breite"), args[3].parse().expect("Höhe"));
    let a: f32 = args[4].parse().expect("Abstand");
    let mut offen: Vec<Icon> = Vec::new();
    for zeile in std::fs::read_to_string(&args[1]).expect("Liste").lines() {
        let f: Vec<&str> = zeile.split('\t').collect();
        let [id, gruppe, seltenheit, name, _, pfad, raster] = f[..] else { continue };
        let datei = format!("{}\\{}", args[0], pfad.rsplit('/').next().unwrap_or_default());
        if gruppe == "contraband" || !std::path::Path::new(&datei).exists() {
            continue;
        }
        let bild = Bild::aus_datei(&datei)?;
        // Waffen und andere große Dinge haben keine Größenangabe. Auch sie dürfen nie Farbe bekommen.
        let zellen = |n: usize| n.saturating_sub(3).div_ceil(128).max(1);
        let (br, ho) = match raster.split_once('x') {
            Some((br, ho)) => (br.parse().expect("b"), ho.parse().expect("h")),
            None => (zellen(bild.b), zellen(bild.h)),
        };
        if br > 6 || ho > 4 {
            continue;
        }
        let name = name.replace('\u{2019}', "'");
        let item = daten::ITEMS.iter().position(|n| *n == name);
        let name = format!("{name} [{id}]");
        offen.push(Icon { name, item, seltenheit: seltenheit.parse().expect("r"), breit: br, hoch: ho, bild });
    }
    // Ein anderer Startwert legt alles anders hin.
    let lauf: u64 = args.get(6).map_or(0, |l| l.parse().expect("Startwert"));
    let mut z = Zufall(0x9E37_79B9 + args[2].len() as u64 + (a * 100.0) as u64 + lauf * 7919);
    // Mischen, damit verschiedene Größen nebeneinander liegen
    for i in (1..offen.len()).rev() {
        offen.swap(i, z.zahl(0.0, i as f32 + 0.99) as usize);
    }
    icons::vorbereiten();
    let zeilen = (0.72 * h as f32 / a) as usize;
    let spiel = (b as f32, h as f32);
    let (mut seiten, mut raster_fehler, mut tisch, mut erstes_bild, mut zweites_bild, mut am_ende) = (0, 0, 0, 0, 0, 0);
    let (mut zeit_neu, mut zeit_weiter, mut zeit_tooltip, mut geflackert) = (0, 0, 0, 0);
    let (mut falsch, mut fehlt) = (Vec::new(), Vec::new());
    while !offen.is_empty() {
        seiten += 1;
        let (x0, y0) = ((b as f32 * 0.55 + z.zahl(0.0, 9.0)).floor() + z.zahl(0.0, 1.0), h as f32 * 0.2 + z.zahl(0.0, 9.0));
        // Jede vierte Seite zeigt nur die Tasche. Die Lücken schwanken: manche Tresore sind fast leer.
        let tresor = seiten % 4 != 0;
        let luecken = [0.08, 0.35, 0.08, 0.6][seiten / 2 % 4];
        let mut gelegt: Vec<(Icon, f32, usize, Besonderes)> = Vec::new();
        for (links, gesperrt) in if tresor { vec![(TRESOR, 0), (0.0, 2)] } else { vec![(0.0, 2)] } {
            let mut belegt = vec![vec![false; 6]; zeilen];
            for r in 0..zeilen - gesperrt {
                for s in 0..6 {
                    if belegt[r][s] || z.zahl(0.0, 1.0) < luecken {
                        continue;
                    }
                    let passt = offen.iter().position(|i| {
                        s + i.breit <= 6 && r + i.hoch <= zeilen - gesperrt && (0..i.hoch).all(|y| (0..i.breit).all(|x| !belegt[r + y][s + x]))
                    });
                    if let Some(p) = passt {
                        let icon = offen.remove(p);
                        for zeile in belegt.iter_mut().skip(r).take(icon.hoch) {
                            zeile[s..s + icon.breit].fill(true);
                        }
                        let fuer_tisch = icon.item.is_some_and(daten::fuer_tisch);
                        let lupe = (fuer_tisch && z.zahl(0.0, 1.0) < 0.6).then(|| (z.zahl(0.0, 11.99) as usize).min(4));
                        let haken = fuer_tisch && lupe.is_none() && z.zahl(0.0, 1.0) < 0.4;
                        gelegt.push((icon, s as f32 - links, r, Besonderes { lupe, maus: z.zahl(0.0, 1.0) < 0.12, haken }));
                    }
                }
            }
        }
        // Bei jeder Seite ist das Spiel anders hell eingestellt.
        let hell = [1.0, 0.8, 1.0, 1.2][seiten % 4];
        let keim = z.0;
        let male = |zeit: f32| {
            let welt = Welt::neu(b, h, zeit);
            let mut bild = Bild { b, h, px: vec![255; b * h * 4] };
            for y in 0..h {
                for x in 0..b {
                    let w = welt.farbe(x, y);
                    bild.px[(y * b + x) * 4..][..3].copy_from_slice(&[w[2] as u8, w[1] as u8, w[0] as u8]);
                }
            }
            // Die Tasche hat rechts daneben im selben Fenster die Ausrüstung.
            durchsichtig(&mut bild, x0 - 0.22 * a, y0 - 0.71 * a, 10.3 * a, (zeilen as f32 + 1.6) * a, [64.0; 3], [64.0; 3], 0.2, &welt);
            let (lila_oben, lila_unten) = verlauf(4);
            for (x, y, br, ho) in [(6.24, 0.0, 3.6, 1.75), (6.24, 1.87, 3.6, 1.75), (6.24, 3.74, 1.74, 1.74), (8.1, 3.74, 1.74, 1.74), (6.24, 6.0, 1.43, 2.0), (7.88, 6.0, 0.98, 0.98), (8.89, 6.0, 0.98, 0.98)] {
                durchsichtig(&mut bild, x0 + x * a, y0 + y * a, br * a, ho * a, lila_oben, lila_unten, 0.1, &welt);
            }
            if tresor {
                let xl = x0 - TRESOR * a;
                durchsichtig(&mut bild, xl - 0.2 * a, y0 - 0.71 * a, 6.45 * a, (zeilen as f32 + 1.6) * a, [64.0; 3], [64.0; 3], 0.2, &welt);
                // Scrollleiste direkt neben der letzten Spalte
                flaeche(&mut bild, xl + 6.07 * a, y0 + 0.03 * a, 0.05 * a, 4.4 * a, |_| [150.0; 3], 1.0);
                for r in 0..zeilen {
                    for s in 0..6 {
                        durchsichtig(&mut bild, xl + s as f32 * a + 1.0, y0 + r as f32 * a + 1.0, a - 2.0, a - 2.0, [40.0, 40.0, 38.0], [40.0, 40.0, 38.0], 0.14, &welt);
                    }
                }
            }
            for r in 0..zeilen {
                for s in 0..6 {
                    let (x, y) = (x0 + s as f32 * a, y0 + r as f32 * a);
                    durchsichtig(&mut bild, x + 1.0, y + 1.0, a - 2.0, a - 2.0, [40.0, 40.0, 38.0], [40.0, 40.0, 38.0], 0.14, &welt);
                    if r + 2 >= zeilen {
                        // gesperrte Felder mit grauem X
                        for t in 0..(0.4 * a) as i32 {
                            let (cx, cy) = ((x + 0.3 * a) as i32 + t, (y + 0.3 * a) as i32);
                            setze(&mut bild, cx, cy + t, [78.0; 3], 0.9);
                            setze(&mut bild, cx, cy + (0.4 * a) as i32 - t, [78.0; 3], 0.9);
                        }
                    }
                }
            }
            // Größe, Preis und Anzahl bleiben von Bild zu Bild gleich
            let mut z = Zufall(keim);
            for (icon, s, r, art) in &gelegt {
                male_icon(&mut bild, icon, x0 + s * a, y0 + *r as f32 * a, a, *art, &welt, &mut z);
            }
            gamma(&mut bild, hell);
            bild
        };
        let bild = male(0.0);
        let daneben = |v: f32| (v / a - (v / a).round()).abs() * a;
        let gut = |r: &raster::Raster, x0: f32, gesperrt: f32| {
            r.spalten == 6
                && r.x < x0 + 0.5 * a
                && r.x + r.spalten as f32 * r.abstand > x0 + 5.5 * a
                && r.y < y0 + 0.5 * a
                && r.y + r.zeilen as f32 * r.abstand > y0 + (zeilen as f32 - 0.5 - gesperrt) * a
                && daneben(r.x - x0) < 2.0
                && daneben(r.y - y0) < 2.0
                && (r.abstand - a).abs() < 0.35
        };
        let raster = raster::finde(&raster::Grau::aus(&bild), spiel, None);
        let verfehlt = !raster.iter().any(|r| gut(r, x0, 2.0)) || tresor && !raster.iter().any(|r| gut(r, x0 - TRESOR * a, 0.0));
        if verfehlt {
            raster_fehler += 1;
            println!("  RASTER soll x={x0:.1} y={y0:.1} a={a} 6x{zeilen}, Tresor {tresor}, ist {:?}", raster.iter().map(|r| (r.x.round(), r.y.round(), r.abstand, r.spalten, r.zeilen)).collect::<Vec<_>>());
        }
        // Mehrere Bilder hintereinander wie im Spiel, dahinter läuft die Welt weiter.
        let hier = |m: &inventar::Marke, s: f32, r: usize, i: &Icon| {
            let ort = (x0 + s * a, y0 + r as f32 * a, i.breit as f32 * a, i.hoch as f32 * a);
            (m.ort.x - ort.0).abs() < 4.0 && (m.ort.y - ort.1).abs() < 4.0 && (m.ort.b - ort.2).abs() < 4.0 && (m.ort.h - ort.3).abs() < 4.0
        };
        let mut sucher = inventar::Sucher::default();
        let mut war_da = vec![false; gelegt.len()];
        let mut pruefe = |marken: &[inventar::Marke], nr: usize| {
            for m in marken {
                let Some((icon, ..)) = gelegt.iter().find(|(i, s, r, _)| hier(m, *s, *r, i)) else {
                    falsch.push(format!("{} im Leeren (Bild {nr})", daten::ITEMS[m.item]));
                    continue;
                };
                if !icon.item.is_some_and(daten::fuer_tisch) {
                    falsch.push(format!("{} als {} (Bild {nr})", icon.name, daten::ITEMS[m.item]));
                }
            }
            let mut anzahl = 0;
            for (n, (icon, s, r, art)) in gelegt.iter().enumerate().filter(|(_, g)| g.0.item.is_some_and(daten::fuer_tisch)) {
                let da = marken.iter().any(|m| hier(m, *s, *r, icon));
                anzahl += usize::from(da);
                geflackert += usize::from(war_da[n] && !da);
                war_da[n] = da;
                if nr == 5 && !da {
                    let f = raster::finde(&raster::Grau::aus(&bild), spiel, None).iter().flat_map(|q| icons::Stand::neu(&bild, &raster::Grau::aus(&bild), *q, None).items().into_iter().map(|f| (f, f.ort(q)))).find(|(_, o)| {
                        let (cx, cy) = (x0 + (s + icon.breit as f32 / 2.0) * a, y0 + (*r as f32 + icon.hoch as f32 / 2.0) * a);
                        cx > o.x && cx < o.x + o.b && cy > o.y && cy < o.y + o.h
                    });
                    let als = f.map_or("nichts".into(), |(f, _)| format!("{} {:.2}/{:.2}", f.item.map_or("anderes", |i| daten::ITEMS[i]), f.fehler, f.zweiter.min(9.0)));
                    fehlt.push(format!("{} ({als}, hell {hell}, Lupe {:?}, Maus {}, Haken {})", icon.name, art.lupe, art.maus, art.haken));
                }
            }
            anzahl
        };
        tisch += gelegt.iter().filter(|g| g.0.item.is_some_and(daten::fuer_tisch)).count();
        for nr in 1..=5 {
            let bild = male((nr - 1) as f32 * 0.12);
            let start = Instant::now();
            let marken = sucher.suche(&bild, spiel);
            let dauer = start.elapsed().as_millis();
            let anzahl = pruefe(&marken, nr);
            match nr {
                1 => (zeit_neu, erstes_bild) = (zeit_neu + dauer, erstes_bild + anzahl),
                2 => (zeit_weiter, zweites_bild) = (zeit_weiter + dauer, zweites_bild + anzahl),
                _ => zeit_weiter += dauer,
            }
            if nr == 5 {
                am_ende += anzahl;
            }
        }
        // Ein Tooltip kommt und geht. Was er nicht verdeckt, behält seine Farbe.
        let vorher = sucher.suche(&bild, spiel);
        let mut verdeckt = male(0.05);
        let (tx, ty, tb, th) = (x0 + 1.4 * a, y0 + 2.3 * a, 3.1 * a, 3.4 * a);
        flaeche(&mut verdeckt, tx, ty, tb, th, |_| [22.0, 23.0, 25.0], 1.0);
        let start = Instant::now();
        let darunter = sucher.suche(&verdeckt, spiel);
        zeit_tooltip += start.elapsed().as_millis();
        let frei = |m: &inventar::Marke| m.ort.x + m.ort.b < tx || m.ort.x > tx + tb || m.ort.y + m.ort.h < ty || m.ort.y > ty + th;
        let nah = |m: &inventar::Marke, l: &[inventar::Marke]| l.iter().any(|n| (n.ort.x - m.ort.x).abs() < 3.0 && (n.ort.y - m.ort.y).abs() < 3.0);
        let verloren = vorher.iter().filter(|m| frei(m) && !nah(m, &darunter)).count();
        let danach = sucher.suche(&bild, spiel);
        let nicht_zurueck: Vec<&str> = vorher.iter().filter(|m| !nah(m, &danach)).map(|m| daten::ITEMS[m.item]).collect();
        if verloren > 0 || !nicht_zurueck.is_empty() {
            let spaeter = sucher.suche(&bild, spiel);
            let immer_noch = vorher.iter().filter(|m| !nah(m, &spaeter)).count();
            println!("  TOOLTIP: {verloren} neben dem Tooltip verloren, danach nicht sofort zurück {nicht_zurueck:?}, ein Bild später noch {immer_noch}");
        }
        if seiten == 1 || verfehlt {
            if let Some(ziel) = args.get(5).map(|z| if verfehlt { format!("{z}.raster{seiten}.bmp") } else { z.clone() }) {
                let mut datei = Vec::with_capacity(54 + bild.px.len());
                datei.extend(b"BM");
                for w in [54 + bild.px.len() as u32, 0, 54, 40, b as u32, (-(h as i32)) as u32, 1 | 32 << 16, 0, 0, 0, 0, 0, 0] {
                    datei.extend(w.to_le_bytes());
                }
                datei.extend(&bild.px);
                std::fs::write(ziel, datei).expect("Beispiel speichern");
            }
        }
    }
    println!("{b}x{h}, Feld {a}: {tisch} Tisch-Items, sofort {erstes_bild}, im 2. Bild {zweites_bild}, im 5. Bild {am_ende} | {} falsch, {geflackert}x geflackert, Raster daneben {raster_fehler}/{seiten}", falsch.len());
    println!("  Dauer: neu {} ms, weiter {} ms, mit Tooltip {} ms", zeit_neu / seiten as u128, zeit_weiter / (4 * seiten as u128), zeit_tooltip / seiten as u128);
    println!("  FALSCH: {}", falsch.join("; "));
    println!("  FEHLT: {}", fehlt.join("; "));
    Ok(())
}