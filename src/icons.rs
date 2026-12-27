//! Erkennt Items an ihrem Icon. Verglichen wird mit stark verkleinerten Vorlagen
//! (`icons.bin`, erzeugt mit `examples/icons_packen.rs`).
//!
//! Jede Vorlage kennt ihre Größe im Raster (1x1 bis 2x2 Felder). Das Spiel zeichnet Icons immer
//! gleich groß und genau in die Mitte, deshalb wird nur dort gesucht: erst grob mit allen
//! Vorlagen, dann fein mit den besten.

use crate::bild::{Bild, Kasten};
use crate::daten::fuer_tisch;
use crate::raster::{self, Grau, Raster};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::OnceLock;

/// Vorlagenpixel je Rasterzelle, fein und grob.
const FEIN: f32 = 24.0;
const GROB: f32 = 12.0;
/// So groß zeichnet das Spiel die Icons, verglichen mit der Vorlage (an echten Bildern gemessen).
/// Die erste Größe gilt für fast alles, die anderen für einzelne Items über mehrere Felder.
const GROESSEN: [f32; 3] = [0.845, 0.925, 1.03];
/// So viel Abweichung zählt pro Pixel höchstens (Summe der Farbquadrate).
const DECKEL: f32 = 8000.0;
/// Kleinere Abweichungen sind Rauschen: Bildkompression, Kantenglättung, durchscheinendes Spiel.
const RAUSCHEN: f32 = 130.0;
/// So viele Vorlagen kommen je Stelle in den genauen Vergleich.
const AUSWAHL: usize = 8;
/// Fehler im groben Vergleich, ab dem eine Vorlage sicher nicht passt.
const GROB_PASST: f32 = 0.88;
/// So viele kommen überhaupt in die Suche nach Größe und Lage.
const VORAUSWAHL: usize = 36;
/// Mögliche Größen in Zellen. Größer sind nur Waffen, die nie markiert werden.
const FORMEN: [(usize, usize); 4] = [(1, 1), (2, 1), (1, 2), (2, 2)];
/// So viele Werte rechnet der Prozessor auf einmal.
const BREIT: usize = 8;
/// Rand ohne Gewicht links und rechts um jeden Ausschnitt. So dürfen Vorlagen überstehen, ohne dass
/// jeder Punkt einzeln geprüft werden muss.
const RAND: usize = 24;
/// So breit ist ein Ausschnitt samt Rand höchstens (zwei Felder).
const ZEILE_MAX: usize = 128;

/// Gesucht wird nur kurz, wenn sich etwas geändert hat, dafür auf der Hälfte der Kerne.
fn threads() -> usize {
    static ANZAHL: OnceLock<usize> = OnceLock::new();
    *ANZAHL.get_or_init(|| std::thread::available_parallelism().map_or(2, |n| n.get() / 2).clamp(2, 6))
}

/// Kann der Prozessor AVX2? Fast jeder seit 2013. Ohne geht es genauso, nur langsamer.
#[inline(always)]
fn avx2() -> bool {
    #[cfg(target_arch = "x86_64")]
    return is_x86_feature_detected!("avx2");
    #[cfg(not(target_arch = "x86_64"))]
    false
}

/// Übersetzt eine Rechnung zweimal, für AVX2 und für alle anderen, und nimmt die passende.
macro_rules! schnell {
    ($(#[$doku:meta])* fn $name:ident / $mit_avx2:ident / $kern:ident(&$ich:ident, $($arg:ident: $typ:ty),*) -> $aus:ty $rumpf:block) => {
        $(#[$doku])*
        fn $name(&$ich, $($arg: $typ),*) -> $aus {
            if avx2() {
                // Sicher, weil gerade geprüft wurde, dass der Prozessor es kann.
                return unsafe { $ich.$mit_avx2($($arg),*) };
            }
            $ich.$kern($($arg),*)
        }
        #[cfg_attr(target_arch = "x86_64", target_feature(enable = "avx2"))]
        unsafe fn $mit_avx2(&$ich, $($arg: $typ),*) -> $aus {
            $ich.$kern($($arg),*)
        }
        #[inline(always)]
        fn $kern(&$ich, $($arg: $typ),*) -> $aus $rumpf
    };
}

/// Acht Punkte einer Vorlage nebeneinander.
#[derive(Clone, Copy)]
struct Block {
    /// R, G, B, schon mit der Deckkraft malgenommen
    farbe: [[f32; BREIT]; 3],
    /// Durchlässigkeit 0..1
    durch: [f32; BREIT],
}

struct Muster {
    b: usize,
    h: usize,
    /// Blöcke je Zeile. Was rechts übersteht, ist durchsichtig.
    bloecke: usize,
    px: Vec<Block>,
}

impl Muster {
    /// `px`: R, G, B (vormultipliziert) und Durchlässigkeit 0..1
    fn neu(b: usize, h: usize, px: &[[f32; 4]]) -> Muster {
        let bloecke = b.div_ceil(BREIT);
        let mut aus = vec![Block { farbe: [[0.0; BREIT]; 3], durch: [1.0; BREIT] }; bloecke * h];
        for (i, p) in px.iter().enumerate() {
            let (x, y) = (i % b, i / b);
            let block = &mut aus[y * bloecke + x / BREIT];
            for k in 0..3 {
                block.farbe[k][x % BREIT] = p[k];
            }
            block.durch[x % BREIT] = p[3];
        }
        Muster { b, h, bloecke, px: aus }
    }

    #[inline(always)]
    fn zeile(&self, y: usize) -> &[Block] {
        &self.px[y * self.bloecke..(y + 1) * self.bloecke]
    }
}

/// Halb so fein. Die Seiten werden ungerade, die Mitte bleibt genau in der Mitte.
fn halbiert(qb: usize, qh: usize, quelle: &[[f32; 4]]) -> Muster {
    let (b, h) = (qb / 2 + 1, qh / 2 + 1);
    let mut px = Vec::with_capacity(b * h);
    for y in 0..h {
        for x in 0..b {
            let mut s = [0.0, 0.0, 0.0, 0.0f32];
            for (qx, qy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                // Am Rand liegt der erste Pixel halb außerhalb, dort ist alles durchsichtig.
                let (qx, qy) = ((2 * x + qx).wrapping_sub(1), (2 * y + qy).wrapping_sub(1));
                let p = if qx < qb && qy < qh { quelle[qy * qb + qx] } else { [0.0, 0.0, 0.0, 1.0] };
                for k in 0..4 {
                    s[k] += p[k] / 4.0;
                }
            }
            px.push(s);
        }
    }
    Muster::neu(b, h, &px)
}

struct Vorlage {
    /// Index in ITEMS oder None für Dinge ohne Eintrag (Schlüssel, Waffen ...)
    item: Option<usize>,
    /// Gehört in ein Set für den Collection Table
    tisch: bool,
    seltenheit: u8,
    /// Größe in Rasterzellen
    breit: usize,
    hoch: usize,
    fein: Muster,
    grob: Muster,
}

fn vorlagen() -> &'static [Vorlage] {
    static ALLE: OnceLock<Vec<Vorlage>> = OnceLock::new();
    ALLE.get_or_init(|| {
        let d: &[u8] = include_bytes!("icons.bin");
        let anzahl = u16::from_le_bytes([d[0], d[1]]) as usize;
        let mut i = 2;
        let mut aus = Vec::with_capacity(anzahl);
        for _ in 0..anzahl {
            let item = u16::from_le_bytes([d[i], d[i + 1]]);
            let (seltenheit, form, b, h) = (d[i + 2], d[i + 3], d[i + 4] as usize, d[i + 5] as usize);
            i += 6;
            let px: Vec<[f32; 4]> = d[i..i + 3 * b * h]
                .chunks_exact(3)
                .map(|p| {
                    let f = u16::from_le_bytes([p[0], p[1]]);
                    let teil = |v: u16, max: f32| v as f32 / max * 255.0;
                    [teil(f >> 11, 31.0), teil(f >> 5 & 63, 63.0), teil(f & 31, 31.0), 1.0 - p[2] as f32 / 255.0]
                })
                .collect();
            i += 3 * b * h;
            let item = (item != u16::MAX).then_some(item as usize);
            aus.push(Vorlage {
                item,
                tisch: item.is_some_and(fuer_tisch),
                seltenheit,
                breit: (form >> 4) as usize,
                hoch: (form & 15) as usize,
                grob: halbiert(b, h, &px),
                fein: Muster::neu(b, h, &px),
            });
        }
        aus
    })
}

pub fn vorbereiten() {
    vorlagen();
}

/// Ein erkanntes Item im Raster.
#[derive(Clone, Copy, Debug)]
pub struct Fund {
    /// Nummer der Vorlage
    vorlage: usize,
    /// None: erkannt, steht aber nicht in der Item-Liste
    pub item: Option<usize>,
    /// Gehört in ein Set für den Collection Table
    pub tisch: bool,
    pub spalte: usize,
    pub zeile: usize,
    pub breit: usize,
    pub hoch: usize,
    /// Anteil des Bilds, den die Vorlage nicht erklärt. 0 = perfekt, 1 = passt gar nicht.
    pub fehler: f32,
    /// Fehler des besten Items der anderen Sorte (Tisch oder nicht) an dieser Stelle
    pub zweiter: f32,
    /// So weit liegt das Icon neben der Mitte des Felds, in Bildpixeln
    daneben: (f32, f32),
    /// War hier gerade noch sicher und ist weiter das beste, nur nicht mehr so deutlich
    gehalten: bool,
}

impl Fund {
    pub fn ort(&self, r: &Raster) -> Kasten {
        Kasten {
            x: r.x + self.spalte as f32 * r.abstand,
            y: r.y + self.zeile as f32 * r.abstand,
            b: self.breit as f32 * r.abstand,
            h: self.hoch as f32 * r.abstand,
        }
    }

    /// Sicher genug, um das Item im Spiel zu markieren?
    pub fn sicher(&self) -> bool {
        let vorsprung = self.zweiter - self.fehler;
        self.gehalten
            || self.fehler < 0.30 && vorsprung > 0.04
            || self.fehler < 0.42 && vorsprung > 0.08
            || self.fehler < 0.52 && vorsprung > 0.15
            || self.fehler < 0.62 && vorsprung > 0.25
    }
}

/// Seltenheit aus der Hintergrundfarbe: 1 grau, 2 grün, 4 lila, 5 gelb, 6 rot. None = unklar.
fn seltenheit(farbe: [f32; 3]) -> Option<u8> {
    let [r, g, b] = farbe;
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    if max - min < 8.0 {
        return Some(1);
    }
    if max - min < 14.0 {
        return None;
    }
    if g >= r && g >= b {
        return Some(if r > b + 0.6 * (g - b) { 5 } else { 2 });
    }
    if b > g + 0.4 * (max - min) {
        return Some(4);
    }
    Some(if g > b + 0.5 * (r - b) { 5 } else { 6 })
}

/// Bildausschnitt über eine oder mehrere Zellen, umgerechnet auf Vorlagenpixel.
struct Ausschnitt {
    b: usize,
    h: usize,
    /// Werte je Zeile im Speicher, samt `RAND` auf beiden Seiten
    zeile: usize,
    /// R, G und B getrennt
    px: [Vec<f32>; 3],
    /// Hintergrundfarbe je Zeile
    grund: Vec<[f32; 3]>,
    /// 0 für Pixel mit Preis, Stückzahl oder Zeichen und im Rand
    gewicht: Vec<f32>,
    /// Abweichung vom leeren Hintergrund je Pixel und als Summe
    leer: Vec<f32>,
    summe: f32,
    /// Summe von `leer` ab dieser Zeile
    leer_ab: Vec<f32>,
    /// Summe von `leer` in den vier Ecken und im Rest
    leer_bereich: [f32; 5],
    /// Seitenlänge der Ecken, in denen das Spiel eigene Zeichen (zum Beispiel die Lupe) anbringt
    ecke: usize,
}

/// Wie viel jeder Bildpunkt zu jedem Punkt des Ausschnitts beiträgt, in einer Richtung:
/// (erster Bildpunkt, Anteile). Zusammen ergeben die Anteile 1.
struct Anteile {
    laenge: usize,
    ab: Vec<usize>,
    anteil: Vec<f32>,
}

impl Anteile {
    fn neu(start: f32, schritt: f32, anzahl: usize, bild: usize) -> Anteile {
        let laenge = (schritt.ceil() as usize + 1).min(bild);
        let mut ab = Vec::with_capacity(anzahl);
        let mut anteil = vec![0.0f32; anzahl * laenge];
        for (i, teile) in anteil.chunks_exact_mut(laenge).enumerate() {
            let (von, bis) = (start + i as f32 * schritt, start + (i + 1) as f32 * schritt);
            let erster = (von.max(0.0) as usize).min(bild - laenge);
            let mut summe = 0.0;
            for (k, t) in teile.iter_mut().enumerate() {
                let p = (erster + k) as f32;
                *t = (bis.min(p + 1.0) - von.max(p)).max(0.0);
                summe += *t;
            }
            if summe > 0.001 {
                teile.iter_mut().for_each(|t| *t /= summe);
            } else {
                // Außerhalb des Bilds zählt der nächste Punkt am Rand.
                teile[if von < 0.0 { 0 } else { laenge - 1 }] = 1.0;
            }
            ab.push(erster);
        }
        Anteile { laenge, ab, anteil }
    }

    #[inline(always)]
    fn von(&self, i: usize) -> (usize, &[f32]) {
        (self.ab[i], &self.anteil[i * self.laenge..(i + 1) * self.laenge])
    }
}

fn mittel(bild: &Bild, x0: f32, y0: f32, x1: f32, y1: f32) -> [f32; 3] {
    let (xa, xe) = ((x0.max(0.0) as usize).min(bild.b - 1), (x1.ceil().max(1.0) as usize).min(bild.b));
    let (ya, ye) = ((y0.max(0.0) as usize).min(bild.h - 1), (y1.ceil().max(1.0) as usize).min(bild.h));
    let mut s = [0.0f32; 3];
    let mut flaeche = 0.0;
    for y in ya..ye.max(ya + 1) {
        let fy = (y1.min(y as f32 + 1.0) - y0.max(y as f32)).max(0.001);
        for x in xa..xe.max(xa + 1) {
            let f = fy * (x1.min(x as f32 + 1.0) - x0.max(x as f32)).max(0.001);
            let p = &bild.px[(y * bild.b + x) * 4..][..3];
            s[0] += f * p[2] as f32;
            s[1] += f * p[1] as f32;
            s[2] += f * p[0] as f32;
            flaeche += f;
        }
    }
    s.map(|w| w / flaeche)
}

/// Wie stark weicht eine Farbe ab? Große Abweichungen zählen begrenzt, ganz kleine gar nicht.
#[inline(always)]
fn abweichung(d: [f32; 3]) -> f32 {
    let q = d[0] * d[0] + d[1] * d[1] + d[2] * d[2];
    let q = if q < DECKEL { q } else { DECKEL };
    if q > RAUSCHEN {
        q - RAUSCHEN
    } else {
        0.0
    }
}

#[inline(always)]
fn acht(werte: &[f32], ab: usize) -> &[f32; BREIT] {
    werte[ab..ab + BREIT].try_into().expect("acht Werte")
}

#[inline(always)]
fn zusammen(s: &[f32; BREIT]) -> f32 {
    (s[0] + s[4]) + (s[1] + s[5]) + ((s[2] + s[6]) + (s[3] + s[7]))
}

/// Zählt Werte getrennt nach den vier Ecken und dem Rest zusammen.
struct Bereiche([[f32; ZEILE_MAX]; 3]);

impl Default for Bereiche {
    fn default() -> Self {
        Bereiche([[0.0; ZEILE_MAX]; 3])
    }
}

impl Bereiche {
    #[inline(always)]
    fn dazu(&mut self, y: usize, h: usize, ecke: usize, werte: &[f32]) {
        let ziel = &mut self.0[if y < ecke { 0 } else if y >= h - ecke { 1 } else { 2 }];
        for (z, w) in ziel.iter_mut().zip(werte) {
            *z += w;
        }
    }

    /// Links oben, rechts oben, links unten, rechts unten, Rest
    #[inline(always)]
    fn summen(&self, b: usize, ecke: usize) -> [f32; 5] {
        let summe = |zeile: usize, von: usize, bis: usize| self.0[zeile][RAND + von..RAND + bis].iter().sum::<f32>();
        let rest = summe(0, ecke, b - ecke) + summe(1, ecke, b - ecke) + summe(2, 0, b);
        [summe(0, 0, ecke), summe(0, b - ecke, b), summe(1, 0, ecke), summe(1, b - ecke, b), rest]
    }
}

impl Ausschnitt {
    /// `einheit`: Pixel je Zelle im Ergebnis. Die Mitte des Felds liegt genau in der Mitte des
    /// Ausschnitts. Die Seiten sind gerade oder `ungerade`, passend zu den Vorlagen.
    fn neu(bild: &Bild, ort: &Kasten, zelle: f32, hintergrund: &Hintergrund, einheit: f32, ungerade: bool) -> Ausschnitt {
        let schritt = zelle / einheit;
        // Rand mit Strich und runden Ecken weglassen
        let rest = usize::from(ungerade);
        let seite = |laenge: f32| 2 * (((laenge - 0.09 * zelle) / schritt - rest as f32) / 2.0 + 0.45).max(2.0) as usize + rest;
        let (b, h) = (seite(ort.b).min(ZEILE_MAX - 2 * RAND), seite(ort.h));
        let (x0, y0) = (ort.x + (ort.b - b as f32 * schritt) / 2.0, ort.y + (ort.h - h as f32 * schritt) / 2.0);
        let zeile = b + 2 * RAND;
        let grund = (0..h).map(|y| hintergrund.farbe((y as f32 + 0.5) / h as f32 * (h as f32 * schritt / ort.h) - 0.5 * h as f32 * schritt / ort.h)).collect();
        let leer = || vec![0.0f32; zeile * h];
        let mut a = Ausschnitt {
            b,
            h,
            zeile,
            px: [leer(), leer(), leer()],
            grund,
            gewicht: leer(),
            leer: leer(),
            summe: 0.0,
            leer_ab: vec![0.0; h + 1],
            leer_bereich: [0.0; 5],
            ecke: (0.34 * einheit) as usize,
        };
        let (quer, hoch) = (Anteile::neu(x0, schritt, b, bild.b), Anteile::neu(y0, schritt, h, bild.h));
        a.fuelle(bild, &quer, &hoch, einheit);
        a
    }

    fn fuelle(&mut self, bild: &Bild, quer: &Anteile, hoch: &Anteile, einheit: f32) {
        if avx2() {
            // Sicher, weil gerade geprüft wurde, dass der Prozessor es kann.
            return unsafe { self.fuelle_avx2(bild, quer, hoch, einheit) };
        }
        self.fuelle_kern(bild, quer, hoch, einheit)
    }

    #[cfg_attr(target_arch = "x86_64", target_feature(enable = "avx2"))]
    unsafe fn fuelle_avx2(&mut self, bild: &Bild, quer: &Anteile, hoch: &Anteile, einheit: f32) {
        self.fuelle_kern(bild, quer, hoch, einheit)
    }

    #[inline(always)]
    fn fuelle_kern(&mut self, bild: &Bild, quer: &Anteile, hoch: &Anteile, einheit: f32) {
        let (b, h) = (self.b, self.h);
        // Erst je Ergebniszeile die Bildzeilen mischen, dann waagrecht zusammenfassen.
        let links = quer.ab[0];
        let breite = quer.ab[b - 1] + quer.laenge - links;
        let mut summen = vec![0.0f32; 3 * breite];
        let (sr, rest) = summen.split_at_mut(breite);
        let (sg, sb) = rest.split_at_mut(breite);
        for y in 0..h {
            sr.fill(0.0);
            sg.fill(0.0);
            sb.fill(0.0);
            let (oben, anteile) = hoch.von(y);
            for (k, &f) in anteile.iter().enumerate().filter(|(_, f)| **f > 0.0) {
                let ab = ((oben + k) * bild.b + links) * 4;
                let quelle = &bild.px[ab..ab + 4 * breite];
                for (((p, r), g), b) in quelle.chunks_exact(4).zip(sr.iter_mut()).zip(sg.iter_mut()).zip(sb.iter_mut()) {
                    *r += f * p[2] as f32;
                    *g += f * p[1] as f32;
                    *b += f * p[0] as f32;
                }
            }
            for x in 0..b {
                let (ab, anteile) = quer.von(x);
                let ab = ab - links;
                let mut p = [0.0f32; 3];
                for (k, &f) in anteile.iter().enumerate() {
                    p[0] += f * sr[ab + k];
                    p[1] += f * sg[ab + k];
                    p[2] += f * sb[ab + k];
                }
                let i = y * self.zeile + RAND + x;
                for k in 0..3 {
                    self.px[k][i] = p[k];
                }
                // Preis, Stückzahl und Zeichen am oberen und unteren Rand sind hell und farblos.
                let zone = (y as f32) < 0.28 * einheit || y as f32 > h as f32 - 0.32 * einheit;
                let (max, min) = (p[0].max(p[1]).max(p[2]), p[0].min(p[1]).min(p[2]));
                self.gewicht[i] = if zone && min > 105.0 && max - min < 30.0 { 0.0 } else { 1.0 };
            }
        }
        self.ohne_haken(einheit);
        let mut bereiche = Bereiche::default();
        for y in 0..h {
            let g = self.grund[y];
            let i = y * self.zeile;
            let innen = i + RAND..i + RAND + b;
            let quelle = self.px[0][innen.clone()].iter().zip(&self.px[1][innen.clone()]).zip(&self.px[2][innen.clone()]);
            for (((&r, &gr), &bl), (l, w)) in quelle.zip(self.leer[innen.clone()].iter_mut().zip(&self.gewicht[innen])) {
                *l = w * abweichung([r - g[0], gr - g[1], bl - g[2]]);
            }
            bereiche.dazu(y, h, self.ecke, &self.leer[i..i + self.zeile]);
        }
        self.leer_bereich = bereiche.summen(b, self.ecke);
        for y in (0..h).rev() {
            let i = y * self.zeile + RAND;
            self.leer_ab[y] = self.leer_ab[y + 1] + self.leer[i..i + b].iter().sum::<f32>();
        }
        self.summe = self.leer_ab[0];
    }

    /// Am Collection Table malt das Spiel einen grellen gelbgrünen Haken mitten auf Items, die schon
    /// drinliegen. Er zählt samt seinem Rand nicht mit.
    fn ohne_haken(&mut self, einheit: f32) {
        let mitte = |seite: usize| {
            let (m, weite) = (seite as f32 / 2.0 - 0.5, 0.25 * einheit);
            ((m - weite).ceil().max(0.0) as usize)..((m + weite).ceil() as usize).min(seite)
        };
        let mut haken = Vec::new();
        for y in mitte(self.h) {
            for x in mitte(self.b) {
                let i = y * self.zeile + RAND + x;
                let (r, g, b) = (self.px[0][i], self.px[1][i], self.px[2][i]);
                if g > 140.0 && b < 0.5 * g && r > 0.55 * g && r < 0.92 * g {
                    haken.push((x, y));
                }
            }
        }
        if (haken.len() as f32) < 0.015 * einheit * einheit {
            return;
        }
        for (x, y) in haken {
            for ny in y.saturating_sub(1)..(y + 2).min(self.h) {
                let i = ny * self.zeile + RAND;
                self.gewicht[i + x.saturating_sub(1)..i + (x + 2).min(self.b)].fill(0.0);
            }
        }
    }

    /// Welche Zeilen des Musters liegen im Ausschnitt, wenn seine linke obere Ecke bei `lage` liegt?
    /// Breite Icons reichen bis unter den Rand des Felds. Leer, wenn es viel zu weit daneben liegt.
    #[inline(always)]
    fn teil(&self, v: &Muster, lage: (i32, i32)) -> std::ops::Range<usize> {
        let ende = lage.0 + (v.bloecke * BREIT) as i32;
        if lage.0 < -(RAND as i32) || ende > (self.b + RAND) as i32 {
            return 0..0;
        }
        let bis = (self.h as i32 - lage.1).clamp(0, v.h as i32) as usize;
        ((-lage.1).max(0) as usize).min(bis)..bis
    }

    schnell! {
        /// Unerklärter Anteil, wenn das Muster mit der linken oberen Ecke bei `lage` liegt. Bricht ab,
        /// sobald feststeht, dass es nicht besser als `grenze` wird.
        fn fehler / fehler_avx2 / fehler_kern(&self, v: &Muster, lage: (i32, i32), grenze: f32) -> f32 {
            let summe = self.summe.max(1.0);
            let mut gewinn = [0.0f32; BREIT];
            for vy in self.teil(v, lage) {
                let y = (lage.1 + vy as i32) as usize;
                let von = (y * self.zeile + RAND) as i32 + lage.0;
                let g = self.grund[y];
                for (n, m) in v.zeile(vy).iter().enumerate() {
                    let ab = von as usize + n * BREIT;
                    let (zr, zg, zb) = (acht(&self.px[0], ab), acht(&self.px[1], ab), acht(&self.px[2], ab));
                    let (leer, gewicht) = (acht(&self.leer, ab), acht(&self.gewicht, ab));
                    for i in 0..BREIT {
                        let t = m.durch[i];
                        let d = [zr[i] - m.farbe[0][i] - t * g[0], zg[i] - m.farbe[1][i] - t * g[1], zb[i] - m.farbe[2][i] - t * g[2]];
                        gewinn[i] += leer[i] - gewicht[i] * abweichung(d);
                    }
                }
                if vy % 4 == 3 {
                    // Selbst wenn alles Weitere genau passt
                    let bestenfalls = 1.0 - (zusammen(&gewinn) + self.leer_ab[y + 1]) / summe;
                    if bestenfalls >= grenze {
                        return bestenfalls;
                    }
                }
            }
            1.0 - zusammen(&gewinn) / summe
        }
    }

    /// Kleinster Fehler für alle Lagen bis `weite` Pixel um die Mitte: (Fehler, Lage).
    fn beste_lage(&self, v: &Muster, weite: i32) -> (f32, (i32, i32)) {
        let mitte = self.mitte(v);
        // Die Mitte zuerst, dort passt es meistens am besten. Dann brechen die anderen früh ab.
        let mut best = (self.fehler(v, mitte, f32::MAX), mitte);
        for y in mitte.1 - weite..=mitte.1 + weite {
            for x in mitte.0 - weite..=mitte.0 + weite {
                if (x, y) != mitte {
                    let f = self.fehler(v, (x, y), best.0);
                    if f < best.0 {
                        best = (f, (x, y));
                    }
                }
            }
        }
        best
    }

    schnell! {
        /// Ausgleichsrechnung: Bild = p * Icon + Aufhellung * Deckung + Hintergrund. So passt ein Icon
        /// auch, wenn das Spiel heller oder dunkler eingestellt ist oder die Maus auf dem Feld steht.
        /// Liefert p, die Aufhellung und den Fehler (ungefähr, zum schnellen Aussortieren).
        fn ausgleich / ausgleich_avx2 / ausgleich_kern(&self, v: &Muster, lage: (i32, i32)) -> (f32, f32, f32) {
            const NULL: [f32; BREIT] = [0.0; BREIT];
            let (mut tt, mut aa, mut rt, mut rr, mut innen, mut ta, mut ra) = (NULL, NULL, NULL, NULL, NULL, NULL, NULL);
            for vy in self.teil(v, lage) {
                let y = (lage.1 + vy as i32) as usize;
                let von = (y * self.zeile + RAND) as i32 + lage.0;
                let g = self.grund[y];
                for (n, m) in v.zeile(vy).iter().enumerate() {
                    let ab = von as usize + n * BREIT;
                    let (zr, zg, zb) = (acht(&self.px[0], ab), acht(&self.px[1], ab), acht(&self.px[2], ab));
                    let (leer, gewicht) = (acht(&self.leer, ab), acht(&self.gewicht, ab));
                    for i in 0..BREIT {
                        let d = m.durch[i];
                        let a = 1.0 - d;
                        // Ganz durchsichtige Punkte gehören nicht zum Icon.
                        let da = if a > 0.001 { 1.0 } else { 0.0 };
                        let w = gewicht[i] * da;
                        let (t0, t1, t2) = (m.farbe[0][i], m.farbe[1][i], m.farbe[2][i]);
                        let (r0, r1, r2) = (zr[i] - d * g[0], zg[i] - d * g[1], zb[i] - d * g[2]);
                        innen[i] += da * leer[i];
                        aa[i] += w * a * a;
                        tt[i] += w * (t0 * t0 + t1 * t1 + t2 * t2);
                        rt[i] += w * (r0 * t0 + r1 * t1 + r2 * t2);
                        rr[i] += w * (r0 * r0 + r1 * r1 + r2 * r2);
                        ta[i] += w * a * (t0 + t1 + t2);
                        ra[i] += w * a * (r0 + r1 + r2);
                    }
                }
            }
            let (tt, aa, rt) = (1.0 + zusammen(&tt), 1.0 + 3.0 * zusammen(&aa), 1.0 + zusammen(&rt));
            let (rr, ta, ra, aussen) = (zusammen(&rr), zusammen(&ta), zusammen(&ra), self.summe - zusammen(&innen));
            // Kleine Bremse, damit bei wenig Kontrast nichts Wildes herauskommt
            let (lt, la) = (0.05 * tt, 0.10 * aa);
            let oben = rt + lt - ra * ta / (aa + la);
            let unten = tt + lt - ta * ta / (aa + la);
            let p = (oben / unten.max(1.0)).clamp(0.6, 1.4);
            let ton = ((ra - p * ta) / (aa + la)).clamp(-30.0, 80.0);
            let paare = ton * ton * aa + 2.0 * p * ton * ta - 2.0 * ton * ra;
            let rest = (rr + p * p * tt - 2.0 * p * rt + paare).max(0.0);
            (p, ton, (rest + aussen.max(0.0)) / self.summe.max(1.0))
        }
    }

    schnell! {
        /// Wie `fehler`, verträgt aber eine andere Helligkeit und ein fremdes Zeichen in einer der Ecken.
        fn fehler_tolerant / fehler_tolerant_avx2 / fehler_tolerant_kern(&self, v: &Muster, lage: (i32, i32)) -> f32 {
            let (p, ton, _) = self.ausgleich_kern(v, lage);
            let zeilen = self.teil(v, lage);
            // Rest je Bereich: vier Ecken und die Mitte
            let mut bereiche = Bereiche::default();
            let mut rest = [0.0f32; ZEILE_MAX];
            for y in 0..self.h {
                let ab_zeile = y * self.zeile;
                rest[..self.zeile].copy_from_slice(&self.leer[ab_zeile..ab_zeile + self.zeile]);
                let vy = y as i32 - lage.1;
                if vy >= 0 && zeilen.contains(&(vy as usize)) {
                    let g = self.grund[y];
                    let links = (RAND as i32 + lage.0) as usize;
                    for (n, m) in v.zeile(vy as usize).iter().enumerate() {
                        let x = links + n * BREIT;
                        let ab = ab_zeile + x;
                        let (zr, zg, zb) = (acht(&self.px[0], ab), acht(&self.px[1], ab), acht(&self.px[2], ab));
                        let gewicht = acht(&self.gewicht, ab);
                        let ziel = &mut rest[x..x + BREIT];
                        for i in 0..BREIT {
                            let t = m.durch[i];
                            let hell = (1.0 - t) * ton;
                            let d = [
                                zr[i] - p * m.farbe[0][i] - hell - t * g[0],
                                zg[i] - p * m.farbe[1][i] - hell - t * g[1],
                                zb[i] - p * m.farbe[2][i] - hell - t * g[2],
                            ];
                            ziel[i] = gewicht[i] * abweichung(d);
                        }
                    }
                }
                bereiche.dazu(y, self.h, self.ecke, &rest[..self.zeile]);
            }
            let (rest, leer) = (bereiche.summen(self.b, self.ecke), self.leer_bereich);
            let (alles_r, alles_l) = (rest.iter().sum::<f32>(), leer.iter().sum::<f32>().max(1.0));
            let mut fehler = alles_r / alles_l;
            for e in 0..4 {
                // Nur wenn genug übrig bleibt, an dem man das Item noch erkennt
                if alles_l - leer[e] > 0.45 * alles_l {
                    fehler = fehler.min((alles_r - rest[e]) / (alles_l - leer[e]) + 0.03);
                }
            }
            fehler + 0.10 * (p - 1.0).abs() + 0.001 * ton.abs()
        }
    }

    fn mitte(&self, v: &Muster) -> (i32, i32) {
        ((self.b as i32 - v.b as i32) / 2, (self.h as i32 - v.h as i32) / 2)
    }

    /// Schneller Vergleich genau in der Mitte, für die Vorauswahl.
    fn vorab(&self, v: &Muster) -> f32 {
        let mitte = self.mitte(v);
        self.fehler(v, mitte, f32::MAX).min(self.ausgleich(v, mitte).2 + 0.05)
    }
}

/// Hintergrund eines Felds: ein weicher senkrechter Verlauf, abgelesen am Rand des Felds.
/// Was dort nicht dazu passt (breite Icons, Preis, Zeichen), wird Schritt für Schritt weggelassen.
struct Hintergrund {
    /// Je Farbe die Faktoren für 1, u und u², u = Höhe von -0,5 (oben) bis 0,5 (unten)
    k: [[f32; 3]; 3],
}

impl Hintergrund {
    fn neu(bild: &Bild, ort: &Kasten, zelle: f32) -> Hintergrund {
        let (innen, dick) = (0.045 * zelle, 0.035 * zelle);
        let schritt = zelle / 20.0;
        let mut punkte: Vec<(f32, [f32; 3])> = Vec::new();
        let mut lies = |x: f32, y: f32, b: f32, h: f32| {
            punkte.push(((y + h / 2.0 - ort.y) / ort.h - 0.5, mittel(bild, x, y, x + b, y + h)));
        };
        for i in 1..(ort.h / schritt).round() as usize - 1 {
            for x in [ort.x + innen, ort.x + ort.b - innen - dick] {
                lies(x, ort.y + i as f32 * schritt, dick, schritt);
            }
        }
        for i in 2..(ort.b / schritt).round() as usize - 2 {
            for y in [ort.y + innen, ort.y + ort.h - innen - dick] {
                lies(ort.x + i as f32 * schritt, y, schritt, dick);
            }
        }
        let mut gewichte = vec![1.0f32; punkte.len()];
        let mut k = [[0.0f32; 3]; 3];
        for sigma in [50.0f32, 28.0, 16.0, 11.0, 11.0] {
            // Ausgleich: Summen der Potenzen und rechte Seiten je Farbe
            let mut s = [0.0f32; 5];
            let mut r = [[0.0f32; 3]; 3];
            for (&(u, f), &w) in punkte.iter().zip(&gewichte) {
                let potenz = [w, w * u, w * u * u, w * u * u * u, w * u * u * u * u];
                for i in 0..5 {
                    s[i] += potenz[i];
                }
                for c in 0..3 {
                    for i in 0..3 {
                        r[c][i] += potenz[i] * f[c];
                    }
                }
            }
            for c in 0..3 {
                k[c] = loese([[s[0] + 0.01, s[1], s[2]], [s[1], s[2] + 0.01, s[3]], [s[2], s[3], s[4] + 0.05]], r[c]);
            }
            for (&(u, f), w) in punkte.iter().zip(gewichte.iter_mut()) {
                let rest: f32 = (0..3).map(|c| (f[c] - k[c][0] - k[c][1] * u - k[c][2] * u * u).powi(2)).sum();
                *w = 1.0 / (1.0 + (rest / (3.0 * sigma * sigma)).powi(2));
            }
        }
        Hintergrund { k }
    }

    fn farbe(&self, u: f32) -> [f32; 3] {
        self.k.map(|k| (k[0] + k[1] * u + k[2] * u * u).clamp(0.0, 255.0))
    }
}

/// Löst ein Gleichungssystem mit drei Unbekannten.
fn loese(m: [[f32; 3]; 3], r: [f32; 3]) -> [f32; 3] {
    let det = |m: &[[f32; 3]; 3]| {
        m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1]) - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
            + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0])
    };
    let d = det(&m);
    std::array::from_fn(|i| {
        let mut n = m;
        (0..3).for_each(|z| n[z][i] = r[z]);
        det(&n) / d
    })
}

/// Passende Vorlage für eine Stelle: Fehler plus kleiner Aufschlag bei anderer Hintergrundfarbe.
/// Die Farbe entscheidet nicht allein, weil das Spiel Seltenheiten mit Updates ändert.
fn aufschlag(v: &Vorlage, farbe: Option<u8>) -> f32 {
    if farbe.is_some_and(|f| f != v.seltenheit) {
        0.12
    } else {
        0.0
    }
}

/// Feine Ausschnitte einer Stelle, nur bei Bedarf berechnet.
struct Fein<'a> {
    bild: &'a Bild,
    ort: Kasten,
    zelle: f32,
    grund: &'a Hintergrund,
    /// Je Größe: um halbe Vorlagenpixel verschoben und in drei Größen
    stufen: Vec<Option<Ausschnitt>>,
}

impl<'a> Fein<'a> {
    fn neu(bild: &'a Bild, ort: Kasten, zelle: f32, grund: &'a Hintergrund) -> Fein<'a> {
        Fein { bild, ort, zelle, grund, stufen: (0..GROESSEN.len() * 12).map(|_| None).collect() }
    }

    fn ausschnitt(&mut self, g: usize, stufe: usize, halb: (usize, usize)) -> &Ausschnitt {
        let einheit = FEIN / (GROESSEN[g] + [0.0, -0.025, 0.025][stufe]);
        let versatz = 0.5 * self.zelle / einheit;
        let ort = Kasten { x: self.ort.x + halb.0 as f32 * versatz, y: self.ort.y + halb.1 as f32 * versatz, ..self.ort };
        self.stufen[(g * 3 + stufe) * 4 + 2 * halb.1 + halb.0]
            .get_or_insert_with(|| Ausschnitt::neu(self.bild, &ort, self.zelle, self.grund, einheit, false))
    }

    /// Genauer Fehler einer Vorlage in der Größe `g` und wie weit sie neben der Mitte liegt.
    fn fehler(&mut self, v: &Vorlage, g: usize) -> (f32, (f32, f32)) {
        // Erst die Lage auf ganze Pixel, dann auf halbe, zuletzt die Größe
        let (f, grob) = self.ausschnitt(g, 0, (0, 0)).beste_lage(&v.fein, 1);
        let mut best = (f, grob, 0, (0, 0));
        for halb in [(1, 0), (0, 1), (1, 1)] {
            // Um einen halben Pixel verschoben liegt die beste Lage gleich daneben.
            for y in grob.1 - halb.1 as i32..=grob.1 {
                for x in grob.0 - halb.0 as i32..=grob.0 {
                    let f = self.ausschnitt(g, 0, halb).fehler(&v.fein, (x, y), best.0);
                    if f < best.0 {
                        best = (f, (x, y), 0, halb);
                    }
                }
            }
        }
        let mitte = self.ausschnitt(g, 0, best.3).mitte(&v.fein);
        let ab = (best.1 .0 - mitte.0, best.1 .1 - mitte.1);
        for stufe in [1, 2] {
            let a = self.ausschnitt(g, stufe, best.3);
            let m = a.mitte(&v.fein);
            let lage = (m.0 + ab.0, m.1 + ab.1);
            // Wo es schon gut passt, noch einmal genau nachsehen.
            let (f, lage) = if best.0 < 0.5 { a.beste_lage(&v.fein, 1) } else { (a.fehler(&v.fein, lage, best.0), lage) };
            if f < best.0 {
                best = (f, lage, stufe, best.3);
            }
        }
        let (f, lage, stufe, halb) = best;
        let tolerant = self.ausschnitt(g, stufe, halb).fehler_tolerant(&v.fein, lage);
        (f.min(tolerant), self.daneben(v, g, stufe, halb, lage))
    }

    /// Wie `fehler`, vergleicht aber jede Lage auch mit angepasster Helligkeit. Das dauert länger und
    /// findet die Lage auch, wenn das Spiel heller eingestellt ist oder die Maus auf dem Item steht.
    fn fehler_gruendlich(&mut self, v: &Vorlage, g: usize) -> (f32, (f32, f32)) {
        let mut best = (f32::MAX, (0, 0), 0, (0, 0));
        for (stufe, halb) in [(0, (0, 0)), (0, (1, 0)), (0, (0, 1)), (0, (1, 1)), (1, (0, 0)), (2, (0, 0))] {
            // Die anderen Größen dort, wo es mit der üblichen am besten passt
            let halb = if stufe > 0 { best.3 } else { halb };
            let a = self.ausschnitt(g, stufe, halb);
            let (f, lage) = a.beste_lage(&v.fein, 1);
            let f = f.min(a.fehler_tolerant(&v.fein, lage));
            if f < best.0 {
                best = (f, lage, stufe, halb);
            }
        }
        (best.0, self.daneben(v, g, best.2, best.3, best.1))
    }

    /// So viele Bildpixel liegt die Vorlage in dieser Lage neben der Mitte.
    fn daneben(&mut self, v: &Vorlage, g: usize, stufe: usize, halb: (usize, usize), lage: (i32, i32)) -> (f32, f32) {
        let schritt = self.zelle / FEIN * GROESSEN[g];
        let mitte = self.ausschnitt(g, stufe, halb).mitte(&v.fein);
        (((lage.0 - mitte.0) as f32 + 0.5 * halb.0 as f32) * schritt, ((lage.1 - mitte.1) as f32 + 0.5 * halb.1 as f32) * schritt)
    }
}

/// Beste Vorlage für die Zellen ab (spalte, zeile) mit der angegebenen Größe.
fn pruefe(bild: &Bild, r: &Raster, spalte: usize, zeile: usize, breit: usize, hoch: usize) -> Option<Fund> {
    let mut fund = Fund {
        vorlage: 0,
        item: None,
        tisch: false,
        spalte,
        zeile,
        breit,
        hoch,
        fehler: f32::MAX,
        zweiter: f32::MAX,
        daneben: (0.0, 0.0),
        gehalten: false,
    };
    let ort = fund.ort(r);
    let groessen = if breit * hoch == 1 { 1 } else { GROESSEN.len() };
    let grund = Hintergrund::neu(bild, &ort, r.abstand);
    let grob: Vec<Ausschnitt> = GROESSEN[..groessen].iter().map(|g| Ausschnitt::neu(bild, &ort, r.abstand, &grund, GROB / g, true)).collect();
    let farbe = seltenheit(grund.farbe(0.35));
    // Vorauswahl: jede Vorlage nur genau in der Mitte
    let mut vorauswahl: Vec<(f32, usize, [f32; 3])> = vorlagen()
        .iter()
        .enumerate()
        .filter(|(_, v)| v.breit == breit && v.hoch == hoch)
        .map(|(i, v)| {
            let mut je_groesse = [f32::MAX; 3];
            for (f, a) in je_groesse.iter_mut().zip(&grob) {
                *f = a.vorab(&v.grob);
            }
            let f = je_groesse.into_iter().fold(f32::MAX, f32::min);
            (f + aufschlag(v, farbe), i, je_groesse)
        })
        .collect();
    vorauswahl.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut liste: Vec<(f32, usize, usize)> = Vec::new();
    let grenze = vorauswahl.first().map_or(0.0, |v| v.0) + 0.35;
    for (nr, &(vorab, i, je_groesse)) in vorauswahl.iter().take(VORAUSWAHL).enumerate() {
        // Weit abgeschlagene lohnen sich nicht, solange es genug andere gibt.
        if nr >= 12 && vorab > grenze {
            break;
        }
        let v = &vorlagen()[i];
        let mut best = (f32::MAX, i, 0);
        let beste_groesse = je_groesse.into_iter().fold(f32::MAX, f32::min);
        for (g, a) in grob.iter().enumerate().filter(|(g, _)| je_groesse[*g] < beste_groesse + 0.05) {
            let (f, lage) = a.beste_lage(&v.grob, 1);
            let f = f.min(a.fehler_tolerant(&v.grob, lage)) + aufschlag(v, farbe);
            if f < best.0 {
                best = (f, i, g);
            }
        }
        liste.push(best);
    }
    liste.sort_by(|a, b| a.0.total_cmp(&b.0));
    // Passt schon grob nichts, lohnt sich der genaue Vergleich nicht.
    let bestes = liste.first().filter(|b| b.0 < GROB_PASST)?.0;
    // Neben den besten auch die besten der anderen Sorte: sie zeigen, wie sicher die Antwort ist.
    let erstes = vorlagen()[liste[0].1].tisch;
    // Je schlechter das beste passt, desto weniger lohnt sich.
    let anzahl = if bestes < 0.5 { AUSWAHL } else { AUSWAHL / 2 };
    let mut auswahl: Vec<(f32, usize, usize)> = liste.iter().take(anzahl).filter(|l| l.0 < bestes + 0.3).copied().collect();
    auswahl.extend(liste.iter().skip(auswahl.len()).filter(|l| vorlagen()[l.1].tisch != erstes).take(2));
    let mut fein = Fein::neu(bild, ort, r.abstand, &grund);
    let mut miss = |i: usize, g: usize, gruendlich: bool| {
        let v = &vorlagen()[i];
        // Die übliche Größe immer mit prüfen, die grobe Stufe irrt sich da manchmal.
        let mut best = (f32::MAX, (0.0, 0.0));
        for g in if g > 0 { vec![0, g] } else { vec![0] } {
            let e = if gruendlich { fein.fehler_gruendlich(v, g) } else { fein.fehler(v, g) };
            if e.0 < best.0 {
                best = e;
            }
        }
        (best.0 + aufschlag(v, farbe), best.1)
    };
    // (Fehler, Vorlage, Lage neben der Mitte, Größe)
    let mut genau: Vec<(f32, usize, (f32, f32), usize)> = auswahl
        .iter()
        .map(|&(_, i, g)| {
            let (f, daneben) = miss(i, g, false);
            (f, i, daneben, g)
        })
        .collect();
    genau.sort_by(|a, b| a.0.total_cmp(&b.0));
    // Von beiden Sorten die besten noch einmal gründlich, sofern sie überhaupt passen
    for sorte in [true, false] {
        for g in genau.iter_mut().filter(|g| g.0 < 0.65 && vorlagen()[g.1].tisch == sorte).take(2) {
            let (f, daneben) = miss(g.1, g.3, true);
            if f < g.0 {
                (g.0, g.2) = (f, daneben);
            }
        }
    }
    let (fehler, sieger, daneben, _) = *genau.iter().min_by(|a, b| a.0.total_cmp(&b.0))?;
    let v = &vorlagen()[sieger];
    fund.vorlage = sieger;
    fund.fehler = fehler;
    fund.daneben = daneben;
    fund.item = v.item;
    fund.tisch = v.tisch;
    fund.zweiter = genau.iter().filter(|g| vorlagen()[g.1].tisch != v.tisch).map(|g| g.0).fold(f32::MAX, f32::min);
    Some(fund)
}

/// Liegt hier noch dasselbe Item wie im letzten Bild? Prüft nur dessen Vorlage, das geht schnell.
fn bestaetige(bild: &Bild, r: &Raster, alt: &Fund) -> Option<Fund> {
    let v = &vorlagen()[alt.vorlage];
    let ort = alt.ort(r);
    let grund = Hintergrund::neu(bild, &ort, r.abstand);
    let mut fein = Fein::neu(bild, ort, r.abstand, &grund);
    let groessen = if alt.breit * alt.hoch == 1 { 1 } else { GROESSEN.len() };
    let passt = |fehler: f32| fehler < 0.35 || fehler < 0.5 && fehler < alt.fehler + 0.08;
    let mut fehler = (0..groessen).map(|g| fein.fehler(v, g).0).fold(f32::MAX, f32::min);
    if !passt(fehler) && fehler < 0.8 {
        fehler = (0..groessen).map(|g| fein.fehler_gruendlich(v, g).0).fold(f32::MAX, f32::min);
    }
    passt(fehler).then_some(Fund { fehler: fehler.min(alt.fehler), ..*alt })
}

/// Liegt in dieser Zelle etwas? Leere und gesperrte Zellen (graues X) sind dunkel und farblos.
fn ist_belegt(bild: &Bild, r: &Raster, spalte: usize, zeile: usize) -> bool {
    let ort = Kasten { x: r.x + spalte as f32 * r.abstand, y: r.y + zeile as f32 * r.abstand, b: r.abstand, h: r.abstand };
    let a = Ausschnitt::neu(bild, &ort, r.abstand, &Hintergrund::neu(bild, &ort, r.abstand), GROB, true);
    let auffaellig = (0..a.leer.len())
        .filter(|&i| {
            let (r, g, b) = (a.px[0][i], a.px[1][i], a.px[2][i]);
            let (max, min) = (r.max(g).max(b), r.min(g).min(b));
            a.leer[i] > 0.0 && (max > 100.0 || max - min > 16.0) || a.leer[i] > 900.0
        })
        .count();
    auffaellig >= 4 && a.summe / (a.b * a.h) as f32 > 30.0
}

/// Grobes Farbbild einer Zelle, um Änderungen zu bemerken.
type Abdruck = [[f32; 3]; 64];

fn abdruck(bild: &Bild, r: &Raster, spalte: usize, zeile: usize) -> Abdruck {
    let rand = 0.06 * r.abstand;
    let (x, y) = (r.x + spalte as f32 * r.abstand + rand, r.y + zeile as f32 * r.abstand + rand);
    let s = (r.abstand - 2.0 * rand) / 8.0;
    std::array::from_fn(|i| {
        let (px, py) = (x + (i % 8) as f32 * s, y + (i / 8) as f32 * s);
        mittel(bild, px, py, px + s, py + s)
    })
}

/// Wie viele der 64 Stellen eines Felds sehen anders aus?
fn unterschied(a: &Abdruck, b: &Abdruck) -> usize {
    a.iter().zip(b).filter(|(a, b)| (0..3).any(|k| (a[k] - b[k]).abs() > 24.0)).count()
}

/// Sieht das Feld noch gleich aus? Was hinter durchsichtigen Feldern durchscheint, zählt nicht.
fn unveraendert(a: &Abdruck, b: &Abdruck) -> bool {
    unterschied(a, b) < 2
}

/// Ist in dem Feld gar nichts passiert? Dann käme eine neue Prüfung zum selben Ergebnis.
fn stillstand(a: &Abdruck, b: &Abdruck) -> bool {
    a.iter().flatten().zip(b.iter().flatten()).all(|(a, b)| (a - b).abs() < 1.0)
}

/// Ab so vielen anderen Stellen liegt in einem Feld wohl etwas Neues.
const NEUES: usize = 10;
/// So viele Bilder wird ein unklares Feld nach dem ersten, zweiten, ... Versuch ausgelassen.
const PAUSEN: [u8; 5] = [0, 1, 3, 6, 9];
/// Nach so vielen Versuchen gilt ein Feld als unklar und nicht mehr als noch in Arbeit.
const GENUG_VERSUCHT: u8 = 3;

/// Wann ein unklares Feld wieder geprüft wird. Vieles bleibt für immer unklar, zum Beispiel Waffen
/// und die Spielwelt neben dem Inventar. Das in jedem Bild zu durchsuchen, wäre Verschwendung.
#[derive(Clone, Copy, Default)]
struct Takt {
    /// Prüfungen ohne sicheres Ergebnis
    versuche: u8,
    /// So viele Bilder noch auslassen
    pause: u8,
    /// Steigt, solange sich das Feld in jedem Bild stark ändert
    unruhe: u8,
    /// Hat sich im letzten Bild stark geändert
    bewegt: bool,
}

impl Takt {
    /// Nächstes Bild: Ist das Feld jetzt an der Reihe?
    fn weiter(&mut self, stark: bool) -> bool {
        self.unruhe = if stark { (self.unruhe + 1).min(6) } else { self.unruhe.saturating_sub(1) };
        // Neuer Inhalt oder gerade zur Ruhe gekommen: sofort hinsehen.
        if stark && self.unruhe <= 2 || !stark && self.bewegt {
            (self.versuche, self.pause) = (0, 0);
        }
        self.bewegt = stark;
        let dran = self.pause == 0;
        if dran {
            self.pause = PAUSEN[(self.versuche as usize).min(PAUSEN.len() - 1)];
            self.versuche = self.versuche.saturating_add(1);
        } else {
            self.pause -= 1;
        }
        dran
    }
}

/// Alles, was über ein Raster bekannt ist. Beim nächsten Bild wird nur neu geprüft, was sich
/// geändert hat oder noch unklar ist.
pub struct Stand {
    pub raster: Raster,
    abdruecke: Vec<Abdruck>,
    /// So sah ein unklares Feld bei der letzten Prüfung aus
    geprueft: Vec<Option<Abdruck>>,
    /// Liegt in der Zelle etwas? Leer, wenn sich die Lage des Rasters geändert hat.
    belegt: Vec<bool>,
    /// Beste Vorlage je Zelle und Größe
    funde: Vec<[Option<Fund>; 4]>,
    takt: Vec<Takt>,
    /// Stellen mit einem Item, das nicht sicher erkannt ist
    pub unklar: usize,
    /// Einige davon werden gerade noch geprüft
    pub prueft: bool,
}

/// Eine Stelle, die geprüft werden soll.
struct Aufgabe {
    zelle: usize,
    form: usize,
    ort: (usize, usize),
    /// Was hier zuletzt lag, und ob das Bild seitdem gleich geblieben ist
    alt: Option<Fund>,
    gleich: bool,
}

impl Aufgabe {
    fn erledige(&self, bild: &Bild, r: &Raster) -> Option<Fund> {
        let (breit, hoch) = FORMEN[self.form];
        let (spalte, zeile) = self.ort;
        let alt = self.alt.map(|a| Fund { spalte, zeile, ..a });
        if let Some(f) = alt.filter(Fund::sicher).and_then(|a| bestaetige(bild, r, &a)) {
            return Some(f);
        }
        let neu = pruefe(bild, r, spalte, zeile, breit, hoch);
        match (alt, neu) {
            (_, Some(n)) if n.sicher() => neu,
            // Nicht mehr ganz deutlich, aber immer noch dasselbe Item: Farbe nicht flackern lassen.
            // Die alten Werte zählen weiter, sonst gewinnt dort ein Zufallsfund.
            (Some(a), Some(n)) if a.sicher() && a.item == n.item && n.fehler < 0.75 => Some(Fund { gehalten: true, ..a }),
            // Unklar geblieben: das bisher beste Ergebnis zählt.
            (Some(a), Some(n)) if self.gleich && a.fehler < n.fehler => alt,
            (Some(_), None) if self.gleich => alt,
            _ => neu,
        }
    }
}

impl Stand {
    /// Durchsucht das Raster. Aus `alt` wird übernommen, was gleich geblieben ist.
    pub fn neu(bild: &Bild, grau: &Grau, raster: Raster, alt: Option<&Stand>) -> Stand {
        let mut r = raster;
        // Liegt das alte Raster auf denselben Linien? Dann dessen Lage behalten, damit nichts zittert.
        let mut versatz = None;
        if let Some(a) = alt.map(|a| a.raster) {
            if let Some((s, z)) = a.verschiebung(&r) {
                r = Raster { x: a.x + s as f32 * a.abstand, y: a.y + z as f32 * a.abstand, abstand: a.abstand, ..r };
                versatz = Some((s, z));
            }
        }
        let mut stand = Stand::pruefen(bild, grau, r, versatz, alt);
        // Die erkannten Icons zeigen genauer als die Striche, wo die Felder liegen.
        if stand.stelle_nach(bild) {
            return Stand::pruefen(bild, grau, stand.raster, Some((0, 0)), Some(&stand));
        }
        stand
    }

    /// Stellt Lage und Abstand des Rasters so ein, dass die erkannten Icons in der Mitte ihrer
    /// Felder liegen. Falsch, wenn es schon passt oder zu wenig erkannt ist.
    fn stelle_nach(&mut self, bild: &Bild) -> bool {
        let r = self.raster;
        let gute: Vec<Fund> = self.items().into_iter().filter(|f| f.sicher() && f.fehler < 0.35).collect();
        if gute.len() < 3 {
            return false;
        }
        // Ausgleichsgerade: Abweichung = Versatz + Feldnummer * Änderung des Abstands
        let n = gute.len() as f32;
        let mitte = |f: &Fund| (f.spalte as f32 + f.breit as f32 / 2.0, f.zeile as f32 + f.hoch as f32 / 2.0);
        let schnitt = |w: &dyn Fn(&Fund) -> f32| gute.iter().map(w).sum::<f32>() / n;
        let (ms, mz) = (schnitt(&|f| mitte(f).0), schnitt(&|f| mitte(f).1));
        let (dx, dy) = (schnitt(&|f| f.daneben.0), schnitt(&|f| f.daneben.1));
        let oben: f32 = gute.iter().map(|f| (mitte(f).0 - ms) * (f.daneben.0 - dx) + (mitte(f).1 - mz) * (f.daneben.1 - dy)).sum();
        let unten: f32 = gute.iter().map(|f| (mitte(f).0 - ms).powi(2) + (mitte(f).1 - mz).powi(2)).sum();
        let mehr = oben / (unten + 4.0);
        let (vx, vy) = (dx - mehr * ms, dy - mehr * mz);
        let ecke = |v: f32, felder: usize| v.abs().max((v + mehr * felder as f32).abs());
        if ecke(vx, r.spalten).max(ecke(vy, r.zeilen)) < 0.03 * r.abstand {
            return false;
        }
        self.raster = Raster { x: r.x + vx, y: r.y + vy, abstand: r.abstand + mehr, ..r };
        for f in self.funde.iter_mut().flatten().flatten() {
            let (s, z) = mitte(f);
            f.daneben = (f.daneben.0 - vx - mehr * s, f.daneben.1 - vy - mehr * z);
        }
        for i in 0..self.abdruecke.len() {
            self.abdruecke[i] = abdruck(bild, &self.raster, i % r.spalten, i / r.spalten);
        }
        self.takt.fill(Takt::default());
        self.geprueft.fill(None);
        self.belegt.clear();
        true
    }

    fn pruefen(bild: &Bild, grau: &Grau, r: Raster, versatz: Option<(i32, i32)>, alt: Option<&Stand>) -> Stand {
        let zellen: Vec<(usize, usize)> = (0..r.zeilen).flat_map(|z| (0..r.spalten).map(move |s| (s, z))).collect();
        let nummer = |s: usize, z: usize| z * r.spalten + s;
        let mut abdruecke: Vec<Abdruck> = zellen.iter().map(|&(s, z)| abdruck(bild, &r, s, z)).collect();
        // Zu jeder Zelle ihre Nummer im alten Raster und ob sie gleich geblieben ist
        let alte: Vec<Option<usize>> = zellen
            .iter()
            .map(|&(s, z)| {
                let (ds, dz) = versatz?;
                alt?.raster.nummer(s as i32 + ds, z as i32 + dz)
            })
            .collect();
        let gleich: Vec<bool> =
            (0..zellen.len()).map(|i| alt.zip(alte[i]).is_some_and(|(a, n)| unveraendert(&a.abdruecke[n], &abdruecke[i]))).collect();
        let belegt: Vec<bool> = (0..zellen.len())
            .map(|i| {
                let bekannt = alt.zip(alte[i]).filter(|_| gleich[i]).and_then(|(a, n)| a.belegt.get(n).copied());
                bekannt.unwrap_or_else(|| ist_belegt(bild, &r, zellen[i].0, zellen[i].1))
            })
            .collect();
        let mut geprueft: Vec<Option<Abdruck>> = abdruecke.iter().copied().map(Some).collect();
        let geklaert = alt.map(Stand::geklaert).unwrap_or_default();
        let mut takt = vec![Takt::default(); zellen.len()];
        let mut dran = vec![true; zellen.len()];
        for i in 0..zellen.len() {
            if let (Some(n), Some(a)) = (alte[i], alt) {
                let stark = unterschied(&a.abdruecke[n], &abdruecke[i]) >= NEUES;
                if geklaert[n] {
                    // Unter einem sicher erkannten Item ist nichts anderes zu suchen.
                    dran[i] = stark;
                    geprueft[i] = None;
                } else {
                    takt[i] = a.takt[n];
                    dran[i] = takt[i].weiter(stark);
                    if a.geprueft[n].is_some_and(|g| !dran[i] || stillstand(&g, &abdruecke[i])) {
                        if dran[i] {
                            takt[i].versuche = takt[i].versuche.max(GENUG_VERSUCHT);
                        }
                        dran[i] = false;
                        geprueft[i] = a.geprueft[n];
                    }
                }
                // Mit dem Stand der letzten Prüfung vergleichen, sonst bleiben langsame Änderungen unbemerkt.
                if gleich[i] || !geklaert[n] && !stark {
                    abdruecke[i] = a.abdruecke[n];
                }
            }
        }
        let mut funde = vec![[None; 4]; zellen.len()];
        let mut fertig = vec![false; zellen.len()];
        // Zuerst alle einzelnen Felder. Wo dort sicher etwas liegt, kann kein größeres Item liegen.
        // Dann größere Items, zuletzt auch solche, durch die scheinbar ein Trennstrich läuft.
        for (formen, mit_strich) in [(0..1, false), (1..FORMEN.len(), false), (1..FORMEN.len(), true)] {
            let mut offen: Vec<Aufgabe> = Vec::new();
            for (i, &(s, z)) in zellen.iter().enumerate() {
                for f in formen.clone() {
                    let (breit, hoch) = FORMEN[f];
                    if s + breit > r.spalten || z + hoch > r.zeilen {
                        continue;
                    }
                    let felder: Vec<usize> = (0..hoch).flat_map(|y| (0..breit).map(move |x| nummer(s + x, z + y))).collect();
                    let voll = felder.iter().filter(|&&n| belegt[n]).count();
                    if voll == 0 || 2 * voll < breit * hoch || felder.iter().any(|&n| fertig[n]) {
                        continue;
                    }
                    let strich = (0..hoch).any(|y| breit == 2 && raster::strich_links(grau, &r, s + 1, z + y)) || (0..breit).any(|x| hoch == 2 && raster::strich_oben(grau, &r, s + x, z + 1));
                    if strich != mit_strich {
                        continue;
                    }
                    let frueher = alt.zip(alte[i]).filter(|(a, n)| a.passt(*n, breit, hoch)).map(|(a, n)| a.funde[n][f]);
                    let gleich = frueher.is_some() && felder.iter().all(|&n| gleich[n]);
                    let frueher = frueher.flatten();
                    let sicher = frueher.is_some_and(|f| f.sicher());
                    if if sicher { gleich } else { !felder.iter().any(|&n| dran[n]) } {
                        funde[i][f] = frueher.map(|a| Fund { spalte: s, zeile: z, ..a });
                    } else {
                        offen.push(Aufgabe { zelle: i, form: f, ort: (s, z), alt: frueher, gleich });
                    }
                }
            }
            for (i, f, fund) in erledige_alle(bild, &r, &offen) {
                funde[i][f] = fund;
            }
            for f in funde.iter().flatten().flatten().filter(|f| f.sicher() && f.fehler < 0.3) {
                (0..f.hoch).flat_map(|y| (0..f.breit).map(move |x| nummer(f.spalte + x, f.zeile + y))).for_each(|n| fertig[n] = true);
            }
        }
        let mut stand = Stand { raster: r, abdruecke, geprueft, belegt, funde, takt, unklar: 0, prueft: false };
        stand.zaehle_unklare(grau);
        stand
    }

    /// Zählt, wo etwas liegt, das nicht sicher erkannt ist. Felder ohne Strich dazwischen gehören zum
    /// selben Item. Was über mehr als 2x2 Felder geht, zählt nicht: Waffen braucht der Tisch nie, und
    /// ein Tooltip ist kein Item.
    fn zaehle_unklare(&mut self, grau: &Grau) {
        let r = self.raster;
        let geklaert = self.geklaert();
        // Ändert sich ein Feld in jedem Bild, ist dort die Spielwelt zu sehen und kein Item.
        let mut offen: Vec<bool> = (0..r.zellen()).map(|i| self.belegt[i] && !geklaert[i] && self.takt[i].unruhe <= 2).collect();
        for start in 0..r.zellen() {
            if !std::mem::take(&mut offen[start]) {
                continue;
            }
            let mut item = vec![start];
            let mut naechstes = 0;
            while let Some(&i) = item.get(naechstes) {
                naechstes += 1;
                let (s, z) = (i % r.spalten, i / r.spalten);
                let nachbarn = [
                    (s > 0 && !raster::strich_links(grau, &r, s, z)).then(|| i - 1),
                    (s + 1 < r.spalten && !raster::strich_links(grau, &r, s + 1, z)).then(|| i + 1),
                    (z > 0 && !raster::strich_oben(grau, &r, s, z)).then(|| i - r.spalten),
                    (z + 1 < r.zeilen && !raster::strich_oben(grau, &r, s, z + 1)).then(|| i + r.spalten),
                ];
                item.extend(nachbarn.into_iter().flatten().filter(|&n| std::mem::take(&mut offen[n])));
            }
            let spanne = |werte: &dyn Fn(usize) -> usize| {
                let (von, bis) = item.iter().fold((usize::MAX, 0), |(von, bis), &i| (von.min(werte(i)), bis.max(werte(i))));
                bis - von + 1
            };
            if spanne(&|i| i % r.spalten) <= 2 && spanne(&|i| i / r.spalten) <= 2 {
                self.unklar += 1;
                self.prueft |= item.iter().any(|&i| self.takt[i].versuche < GENUG_VERSUCHT);
            }
        }
    }

    /// Lag ein Item dieser Größe ab Zelle `n` ganz im Raster?
    fn passt(&self, n: usize, breit: usize, hoch: usize) -> bool {
        n % self.raster.spalten + breit <= self.raster.spalten && n / self.raster.spalten + hoch <= self.raster.zeilen
    }

    /// Je Zelle: Liegt hier ein sicher erkanntes Item?
    fn geklaert(&self) -> Vec<bool> {
        let mut aus = vec![false; self.funde.len()];
        for f in self.items().iter().filter(|f| f.sicher()) {
            self.felder(f).for_each(|n| aus[n] = true);
        }
        aus
    }

    /// Wie viele Felder sind unter sicher erkannten Items? Das zeigt am besten, ob ein Raster stimmt.
    pub fn sichere_felder(&self) -> usize {
        self.geklaert().iter().filter(|k| **k).count()
    }

    fn felder(&self, f: &Fund) -> impl Iterator<Item = usize> {
        let (f, spalten) = (*f, self.raster.spalten);
        (0..f.hoch).flat_map(move |z| (0..f.breit).map(move |s| (f.zeile + z) * spalten + f.spalte + s))
    }

    /// Anteil der Zellen, die im neuen Bild gleich aussehen. Ein Tooltip verdeckt nur einen Teil.
    pub fn gleich_geblieben(&self, bild: &Bild) -> f32 {
        let r = &self.raster;
        let gleich = (0..r.zellen()).filter(|&i| unveraendert(&self.abdruecke[i], &abdruck(bild, r, i % r.spalten, i / r.spalten))).count();
        gleich as f32 / r.zellen().max(1) as f32
    }

    /// Die Items im Raster. Die sichersten zuerst, jede Zelle gehört nur zu einem Item.
    pub fn items(&self) -> Vec<Fund> {
        let mut alle: Vec<Fund> = self.funde.iter().flatten().flatten().copied().collect();
        alle.sort_by(|a, b| b.sicher().cmp(&a.sicher()).then(a.fehler.total_cmp(&b.fehler)));
        let mut belegt = vec![false; self.funde.len()];
        alle.retain(|f| {
            let frei = self.felder(f).all(|n| !belegt[n]);
            if frei {
                self.felder(f).for_each(|n| belegt[n] = true);
            }
            frei
        });
        alle
    }
}

/// Erledigt die Aufgaben auf mehreren Kernen.
fn erledige_alle(bild: &Bild, r: &Raster, offen: &[Aufgabe]) -> Vec<(usize, usize, Option<Fund>)> {
    let naechste = AtomicUsize::new(0);
    let arbeite = || {
        let mut aus = Vec::new();
        while let Some(a) = offen.get(naechste.fetch_add(1, Ordering::Relaxed)) {
            aus.push((a.zelle, a.form, a.erledige(bild, r)));
        }
        aus
    };
    if offen.len() < 6 {
        return arbeite();
    }
    std::thread::scope(|t| {
        let laufend: Vec<_> = (0..threads()).map(|_| t.spawn(&arbeite)).collect();
        laufend.into_iter().flat_map(|l| l.join().unwrap_or_default()).collect()
    })
}
