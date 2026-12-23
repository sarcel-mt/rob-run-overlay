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
/// Gesucht wird nur kurz, wenn sich etwas geändert hat, dafür auf mehreren Kernen.
const THREADS: usize = 3;

#[derive(Default)]
struct Muster {
    b: usize,
    h: usize,
    /// R, G, B (vormultipliziert) und Durchlässigkeit 0..1
    px: Vec<[f32; 4]>,
}

impl Muster {
    /// Halb so fein. Die Seiten werden ungerade, die Mitte bleibt genau in der Mitte.
    fn halbiert(&self) -> Muster {
        let (b, h) = (self.b / 2 + 1, self.h / 2 + 1);
        let mut px = Vec::with_capacity(b * h);
        for y in 0..h {
            for x in 0..b {
                let mut s = [0.0, 0.0, 0.0, 0.0f32];
                for (qx, qy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    // Am Rand liegt der erste Pixel halb außerhalb, dort ist alles durchsichtig.
                    let (qx, qy) = ((2 * x + qx).wrapping_sub(1), (2 * y + qy).wrapping_sub(1));
                    let p = if qx < self.b && qy < self.h { self.px[qy * self.b + qx] } else { [0.0, 0.0, 0.0, 1.0] };
                    for k in 0..4 {
                        s[k] += p[k] / 4.0;
                    }
                }
                px.push(s);
            }
        }
        Muster { b, h, px }
    }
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
            let px = d[i..i + 3 * b * h]
                .chunks_exact(3)
                .map(|p| {
                    let f = u16::from_le_bytes([p[0], p[1]]);
                    let teil = |v: u16, max: f32| v as f32 / max * 255.0;
                    [teil(f >> 11, 31.0), teil(f >> 5 & 63, 63.0), teil(f & 31, 31.0), 1.0 - p[2] as f32 / 255.0]
                })
                .collect();
            i += 3 * b * h;
            let fein = Muster { b, h, px };
            let item = (item != u16::MAX).then_some(item as usize);
            aus.push(Vorlage {
                item,
                tisch: item.is_some_and(fuer_tisch),
                seltenheit,
                breit: (form >> 4) as usize,
                hoch: (form & 15) as usize,
                grob: fein.halbiert(),
                fein,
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
    px: Vec<[f32; 3]>,
    /// Hintergrundfarbe je Zeile
    grund: Vec<[f32; 3]>,
    /// 0 für Pixel mit Preis, Stückzahl oder Zeichen
    gewicht: Vec<f32>,
    /// Abweichung vom leeren Hintergrund je Pixel und als Summe
    leer: Vec<f32>,
    summe: f32,
    /// Seitenlänge der Ecken, in denen das Spiel eigene Zeichen (zum Beispiel die Lupe) anbringt
    ecke: usize,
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

#[inline(always)]
fn abweichung(a: &[f32; 3], b: &[f32; 3]) -> f32 {
    let d = [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    ((d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).min(DECKEL) - RAUSCHEN).max(0.0)
}

impl Ausschnitt {
    /// `einheit`: Pixel je Zelle im Ergebnis. Die Mitte des Felds liegt genau in der Mitte des
    /// Ausschnitts. Die Seiten sind gerade oder `ungerade`, passend zu den Vorlagen.
    fn neu(bild: &Bild, ort: &Kasten, zelle: f32, hintergrund: &Hintergrund, einheit: f32, ungerade: bool) -> Ausschnitt {
        let schritt = zelle / einheit;
        // Rand mit Strich und runden Ecken weglassen
        let rest = usize::from(ungerade);
        let seite = |laenge: f32| 2 * (((laenge - 0.09 * zelle) / schritt - rest as f32) / 2.0 + 0.45).max(2.0) as usize + rest;
        let (b, h) = (seite(ort.b), seite(ort.h));
        let (x0, y0) = (ort.x + (ort.b - b as f32 * schritt) / 2.0, ort.y + (ort.h - h as f32 * schritt) / 2.0);
        let mut px = Vec::with_capacity(b * h);
        for y in 0..h {
            for x in 0..b {
                let (px0, py0) = (x0 + x as f32 * schritt, y0 + y as f32 * schritt);
                px.push(mittel(bild, px0, py0, px0 + schritt, py0 + schritt));
            }
        }
        let grund: Vec<[f32; 3]> = (0..h).map(|y| hintergrund.farbe((y as f32 + 0.5) / h as f32 * (h as f32 * schritt / ort.h) - 0.5 * h as f32 * schritt / ort.h)).collect();
        // Preis, Stückzahl und Zeichen am oberen und unteren Rand sind hell und farblos.
        let gewicht: Vec<f32> = (0..b * h)
            .map(|i| {
                let y = (i / b) as f32;
                let zone = y < 0.28 * einheit || y > h as f32 - 0.32 * einheit;
                let p = px[i];
                let (max, min) = (p[0].max(p[1]).max(p[2]), p[0].min(p[1]).min(p[2]));
                if zone && min > 105.0 && max - min < 30.0 {
                    0.0
                } else {
                    1.0
                }
            })
            .collect();
        let leer: Vec<f32> = px.iter().enumerate().map(|(i, p)| gewicht[i] * abweichung(p, &grund[i / b])).collect();
        let summe = leer.iter().sum();
        Ausschnitt { b, h, px, grund, gewicht, leer, summe, ecke: (0.34 * einheit) as usize }
    }

    /// Welcher Teil des Musters liegt im Ausschnitt, wenn seine linke obere Ecke bei (x, y) liegt?
    /// Breite Icons reichen bis unter den Rand des Felds.
    fn teil(&self, v: &Muster, (x, y): (i32, i32)) -> (std::ops::Range<usize>, std::ops::Range<usize>) {
        let bereich = |lage: i32, laenge: usize, platz: usize| {
            let ende = (platz as i32 - lage).clamp(0, laenge as i32) as usize;
            ((-lage).max(0) as usize).min(ende)..ende
        };
        (bereich(x, v.b, self.b), bereich(y, v.h, self.h))
    }

    /// Unerklärter Anteil, wenn das Muster mit der linken oberen Ecke bei `lage` liegt.
    fn fehler(&self, v: &Muster, lage: (i32, i32)) -> f32 {
        let (spalten, zeilen) = self.teil(v, lage);
        let n = spalten.len();
        let mut gewinn = 0.0;
        for vy in zeilen {
            let y = (lage.1 + vy as i32) as usize;
            let von = y * self.b + (lage.0 + spalten.start as i32) as usize;
            let g = self.grund[y];
            let ziel = &self.px[von..von + n];
            let leer = &self.leer[von..von + n];
            let gewicht = &self.gewicht[von..von + n];
            let muster = &v.px[vy * v.b + spalten.start..vy * v.b + spalten.end];
            for i in 0..n {
                let t = &muster[i];
                let modell = [t[0] + t[3] * g[0], t[1] + t[3] * g[1], t[2] + t[3] * g[2]];
                gewinn += leer[i] - gewicht[i] * abweichung(&ziel[i], &modell);
            }
        }
        1.0 - gewinn / self.summe.max(1.0)
    }

    /// Kleinster Fehler für alle Lagen bis `weite` Pixel um die Mitte: (Fehler, Lage).
    fn beste_lage(&self, v: &Muster, weite: i32) -> (f32, (i32, i32)) {
        let mitte = self.mitte(v);
        let mut best = (f32::MAX, mitte);
        for y in mitte.1 - weite..=mitte.1 + weite {
            for x in mitte.0 - weite..=mitte.0 + weite {
                let f = self.fehler(v, (x, y));
                if f < best.0 {
                    best = (f, (x, y));
                }
            }
        }
        best
    }

    /// Ausgleichsrechnung: Bild = p * Icon + Aufhellung * Deckung + Hintergrund. So passt ein Icon
    /// auch, wenn das Spiel heller oder dunkler eingestellt ist oder die Maus auf dem Feld steht.
    /// Liefert p, die Aufhellung und den Fehler (ungefähr, zum schnellen Aussortieren).
    fn ausgleich(&self, v: &Muster, lage: (i32, i32)) -> (f32, f32, f32) {
        let (spalten, zeilen) = self.teil(v, lage);
        let n = spalten.len();
        let (mut tt, mut aa, mut rt, mut rr, mut aussen) = (1.0f32, 1.0f32, 1.0f32, 0.0f32, self.summe);
        let (mut ta, mut ra) = (0.0f32, 0.0f32);
        for vy in zeilen {
            let y = (lage.1 + vy as i32) as usize;
            let von = y * self.b + (lage.0 + spalten.start as i32) as usize;
            let g = self.grund[y];
            let ziel = &self.px[von..von + n];
            let leer = &self.leer[von..von + n];
            let gewicht = &self.gewicht[von..von + n];
            let muster = &v.px[vy * v.b + spalten.start..vy * v.b + spalten.end];
            for i in 0..n {
                let (t, w, z) = (&muster[i], gewicht[i], &ziel[i]);
                let a = 1.0 - t[3];
                aussen -= leer[i];
                aa += 3.0 * w * a * a;
                let r = [z[0] - t[3] * g[0], z[1] - t[3] * g[1], z[2] - t[3] * g[2]];
                tt += w * (t[0] * t[0] + t[1] * t[1] + t[2] * t[2]);
                rt += w * (r[0] * t[0] + r[1] * t[1] + r[2] * t[2]);
                rr += w * (r[0] * r[0] + r[1] * r[1] + r[2] * r[2]);
                ta += w * (t[0] + t[1] + t[2]) * a;
                ra += w * (r[0] + r[1] + r[2]) * a;
            }
        }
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

    /// Wie `fehler`, verträgt aber eine andere Helligkeit und ein fremdes Zeichen in einer der Ecken.
    fn fehler_tolerant(&self, v: &Muster, lage: (i32, i32)) -> f32 {
        let (spalten, zeilen) = self.teil(v, lage);
        let (p, ton, _) = self.ausgleich(v, lage);
        // Rest je Bereich: vier Ecken und die Mitte
        let (mut rest, mut leer) = ([0.0f32; 5], [0.0f32; 5]);
        for py in 0..self.h {
            let g = self.grund[py];
            let ecke_y = if py < self.ecke { 0 } else if py >= self.h - self.ecke { 2 } else { 4 };
            for px in 0..self.b {
                let ecke_x = if px < self.ecke { 0 } else if px >= self.b - self.ecke { 1 } else { 4 };
                let bereich = if ecke_x == 4 || ecke_y == 4 { 4 } else { ecke_x + ecke_y };
                let i = py * self.b + px;
                leer[bereich] += self.leer[i];
                let (vx, vy) = ((px as i32 - lage.0) as usize, (py as i32 - lage.1) as usize);
                rest[bereich] += if spalten.contains(&vx) && zeilen.contains(&vy) {
                    let t = &v.px[vy * v.b + vx];
                    let a = 1.0 - t[3];
                    let modell: [f32; 3] = std::array::from_fn(|k| p * t[k] + a * ton + t[3] * g[k]);
                    self.gewicht[i] * abweichung(&self.px[i], &modell)
                } else {
                    self.leer[i]
                };
            }
        }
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

    fn mitte(&self, v: &Muster) -> (i32, i32) {
        ((self.b as i32 - v.b as i32) / 2, (self.h as i32 - v.h as i32) / 2)
    }

    /// Schneller Vergleich genau in der Mitte, für die Vorauswahl.
    fn vorab(&self, v: &Muster) -> f32 {
        let mitte = self.mitte(v);
        self.fehler(v, mitte).min(self.ausgleich(v, mitte).2 + 0.05)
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
                    let f = self.ausschnitt(g, 0, halb).fehler(&v.fein, (x, y));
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
            let (f, lage) = if best.0 < 0.5 { a.beste_lage(&v.fein, 1) } else { (a.fehler(&v.fein, lage), lage) };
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
    let auffaellig = a
        .px
        .iter()
        .zip(&a.leer)
        .filter(|(p, leer)| {
            let (max, min) = (p[0].max(p[1]).max(p[2]), p[0].min(p[1]).min(p[2]));
            **leer > 0.0 && (max > 100.0 || max - min > 16.0) || **leer > 900.0
        })
        .count();
    auffaellig >= 4 && a.summe / a.px.len() as f32 > 30.0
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
        let belegt: Vec<bool> = zellen.iter().map(|&(s, z)| ist_belegt(bild, &r, s, z)).collect();
        let geklaert = alt.map(Stand::geklaert).unwrap_or_default();
        let mut takt = vec![Takt::default(); zellen.len()];
        let mut dran = vec![true; zellen.len()];
        for i in 0..zellen.len() {
            if let (Some(n), Some(a)) = (alte[i], alt) {
                let stark = unterschied(&a.abdruecke[n], &abdruecke[i]) >= NEUES;
                if geklaert[n] {
                    // Unter einem sicher erkannten Item ist nichts anderes zu suchen.
                    dran[i] = stark;
                } else {
                    takt[i] = a.takt[n];
                    dran[i] = takt[i].weiter(stark);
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
        let mut stand = Stand { raster: r, abdruecke, funde, takt, unklar: 0, prueft: false };
        stand.zaehle_unklare(grau, &belegt);
        stand
    }

    /// Zählt, wo etwas liegt, das nicht sicher erkannt ist. Felder ohne Strich dazwischen gehören zum
    /// selben Item. Was über mehr als 2x2 Felder geht, zählt nicht: Waffen braucht der Tisch nie, und
    /// ein Tooltip ist kein Item.
    fn zaehle_unklare(&mut self, grau: &Grau, belegt: &[bool]) {
        let r = self.raster;
        let geklaert = self.geklaert();
        // Ändert sich ein Feld in jedem Bild, ist dort die Spielwelt zu sehen und kein Item.
        let mut offen: Vec<bool> = (0..r.zellen()).map(|i| belegt[i] && !geklaert[i] && self.takt[i].unruhe <= 2).collect();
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
        let laufend: Vec<_> = (0..THREADS).map(|_| t.spawn(&arbeite)).collect();
        laufend.into_iter().flat_map(|l| l.join().unwrap_or_default()).collect()
    })
}
