//! Findet die Inventar-Raster (Tasche, Kisten, Hehler) im Bild.
//!
//! Zwischen den Feldern liegt immer ein dünner Strich: heller als dunkle Felder, dunkler als
//! leuchtende. Diese Striche haben überall denselben Abstand, daran erkennt man ein Raster
//! unabhängig vom Hintergrund.

use crate::bild::Bild;

/// Feldabstand bei 1920x1080.
const ABSTAND: f32 = 76.0;
const SPALTEN: usize = 6;

#[derive(Clone, Copy, Debug)]
pub struct Raster {
    pub x: f32,
    pub y: f32,
    pub abstand: f32,
    pub spalten: usize,
    pub zeilen: usize,
}

impl Raster {
    pub fn zellen(&self) -> usize {
        self.spalten * self.zeilen
    }

    pub fn nummer(&self, spalte: i32, zeile: i32) -> Option<usize> {
        let (s, z) = (usize::try_from(spalte).ok()?, usize::try_from(zeile).ok()?);
        (s < self.spalten && z < self.zeilen).then_some(z * self.spalten + s)
    }

    /// Um wie viele Zellen ist `anderes` verschoben? None, wenn es nicht auf denselben Linien liegt.
    pub fn verschiebung(&self, anderes: &Raster) -> Option<(i32, i32)> {
        if (self.abstand - anderes.abstand).abs() > 0.3 {
            return None;
        }
        let (s, z) = ((anderes.x - self.x) / self.abstand, (anderes.y - self.y) / self.abstand);
        let nah = |v: f32| (v - v.round()).abs() * self.abstand < 2.5;
        (nah(s) && nah(z)).then_some((s.round() as i32, z.round() as i32))
    }
}

/// Graustufenbild.
pub struct Grau {
    b: usize,
    h: usize,
    px: Vec<i16>,
}

impl Grau {
    pub fn aus(bild: &Bild) -> Grau {
        let px = bild.px.chunks_exact(4).map(|p| ((p[0] as i16) + 2 * (p[1] as i16) + (p[2] as i16)) / 4).collect();
        Grau { b: bild.b, h: bild.h, px }
    }
    fn an(&self, x: i32, y: i32) -> i16 {
        let x = x.clamp(0, self.b as i32 - 1) as usize;
        let y = y.clamp(0, self.h as i32 - 1) as usize;
        self.px[y * self.b + x]
    }
}

/// Wie deutlich ein Pixel heller oder dunkler ist als seine beiden Nachbarn. Ohne Verzweigung, damit
/// der Prozessor viele Punkte auf einmal rechnen kann.
#[inline(always)]
fn grat(v: i16, l: i16, r: i16) -> i16 {
    let (dl, dr) = (v - l, v - r);
    let staerke = dl.min(dr).max((-dl).min(-dr)).min(12);
    if staerke < 3 {
        0
    } else {
        staerke
    }
}

/// Summe der Grate je Bildspalte innerhalb der Zeilen y0..y1.
fn spaltenprofil(g: &Grau, d: usize, y0: usize, y1: usize) -> Vec<f32> {
    let mut v = vec![0i32; g.b];
    let innen = g.b - 2 * d;
    let mut teil = vec![0i16; innen];
    // In i16 passen gut 2700 Zeilen, deshalb zwischendurch umladen.
    for block in (y0..y1).step_by(1024) {
        teil.fill(0);
        for y in block..(block + 1024).min(y1) {
            let zeile = &g.px[y * g.b..(y + 1) * g.b];
            for (((s, &m), &l), &r) in teil.iter_mut().zip(&zeile[d..d + innen]).zip(&zeile[..innen]).zip(&zeile[2 * d..]) {
                *s += grat(m, l, r);
            }
        }
        for (s, &w) in v[d..].iter_mut().zip(&teil) {
            *s += w as i32;
        }
    }
    glaette(&v)
}

/// Waagrechte Striche je Bildzeile, gezählt in Feldern. Nur Striche über fast die ganze
/// Feldbreite zählen, sonst sehen Preise wie Striche aus: auch sie stehen in jeder Reihe
/// an derselben Stelle.
fn zeilenprofil(g: &Grau, d: usize, x: f32, abstand: f32, spalten: usize) -> Vec<f32> {
    let mut v = vec![0.0f32; g.h];
    let felder: Vec<(usize, usize)> = (0..spalten)
        .map(|s| {
            let von = (x + (s as f32 + 0.1) * abstand).max(0.0) as usize;
            (von, ((x + (s as f32 + 0.9) * abstand).max(0.0) as usize).min(g.b))
        })
        .filter(|(von, bis)| von < bis)
        .collect();
    for y in d..g.h - d {
        for &(von, bis) in &felder {
            let teil = |y: usize| &g.px[y * g.b + von..y * g.b + bis];
            let (mut strich, mut sprung) = (0i16, 0i16);
            for ((&m, &o), &u) in teil(y).iter().zip(teil(y - d)).zip(teil(y + d)) {
                let da = grat(m, o, u) > 0;
                strich += da as i16;
                sprung += (!da & ((o - u).abs() >= 12)) as i16;
            }
            let summe = strich as f32 + 0.7 * sprung as f32;
            v[y] += (summe / (bis - von) as f32 - 0.5).max(0.0) * 2.0;
        }
    }
    (0..g.h).map(|i| (v[i.saturating_sub(1)] + v[i] + v[(i + 1).min(g.h - 1)]) / 3.0).collect()
}

/// Fasst Nachbarn zusammen und zieht das Grundrauschen ab.
fn glaette(v: &[i32]) -> Vec<f32> {
    let n = v.len();
    let summe: Vec<i32> = (0..n).map(|i| v[i.saturating_sub(1)] + v[i] + v[(i + 1).min(n - 1)]).collect();
    let mut sortiert = summe.clone();
    sortiert.sort_unstable();
    let mitte = sortiert[n / 2];
    summe.iter().map(|&s| (s - mitte).max(0) as f32).collect()
}

/// Sucht den besten Kamm aus vier Strichen mit einem Abstand zwischen `von` und `bis`. Alle Striche
/// müssen da sein, nicht nur einzelne. Liefert (Güte, Start, Abstand).
fn bester_kamm(profil: &[f32], von: f32, bis: f32) -> (f32, f32, f32) {
    let wurzel: Vec<f32> = profil.iter().map(|w| w.sqrt()).collect();
    let mut guete = vec![0.0f32; profil.len()];
    let mut best = (0.0, 0.0, von);
    let mut a = von;
    while a <= bis {
        let k = [1.0, 2.0, 3.0].map(|k: f32| (k * a).round() as usize);
        let n = profil.len().saturating_sub(k[2] + 1);
        if n == 0 {
            break;
        }
        let (w0, w1, w2, w3) = (&wurzel[..n], &wurzel[k[0]..][..n], &wurzel[k[1]..][..n], &wurzel[k[2]..][..n]);
        let klein = |a: f32, b: f32| if a < b { a } else { b };
        for i in 0..n {
            let (a, b, c, d) = (w0[i], w1[i], w2[i], w3[i]);
            guete[i] = (a + b + c + d) / 4.0 + 2.0 * klein(klein(a, b), klein(c, d));
        }
        for (s, &g) in guete[..n].iter().enumerate() {
            if g > best.0 {
                best = (g, s as f32, a);
            }
        }
        a += 0.1;
    }
    best
}

/// Stärkster Strich in der Nähe von `pos`: (Lage, Stärke).
fn naechster_strich(profil: &[f32], pos: f32) -> (f32, f32) {
    let m = pos.round() as i32;
    let mut best = (pos, 0.0);
    for i in m - 2..=m + 2 {
        let w = usize::try_from(i).ok().and_then(|i| profil.get(i)).copied().unwrap_or(0.0);
        if w > best.1 {
            best = (i as f32, w);
        }
    }
    best
}

/// Ausgleichsgerade durch die Striche (Nummer, Lage, Gewicht): (Lage von Strich 0, Abstand).
fn ausgleich(striche: &[(i32, f32, f32)]) -> (f32, f32) {
    let w: f32 = striche.iter().map(|s| s.2).sum();
    let mk = striche.iter().map(|s| s.0 as f32 * s.2).sum::<f32>() / w;
    let mp = striche.iter().map(|s| s.1 * s.2).sum::<f32>() / w;
    let oben: f32 = striche.iter().map(|s| s.2 * (s.0 as f32 - mk) * (s.1 - mp)).sum();
    let unten: f32 = striche.iter().map(|s| s.2 * (s.0 as f32 - mk).powi(2)).sum();
    let abstand = oben / unten;
    (mp - mk * abstand, abstand)
}

/// Verlängert eine Strichfolge in beide Richtungen, solange weitere Striche deutlich sind, und
/// bestimmt den Abstand dabei immer genauer. Einzelne schwache Striche (von großen Items
/// verdeckt) werden übersprungen. Liefert (Start, Abstand, Anzahl Felder).
fn verlaengere(profil: &[f32], start: f32, abstand: f32, n: usize, anteil: f32) -> (f32, f32, usize) {
    let mut striche: Vec<(i32, f32, f32)> = (0..n as i32)
        .map(|k| {
            let (p, w) = naechster_strich(profil, start + k as f32 * abstand);
            (k, p, w.sqrt().max(0.1))
        })
        .collect();
    let mut sortiert: Vec<f32> = striche.iter().map(|s| s.2 * s.2).collect();
    sortiert.sort_by(f32::total_cmp);
    let schwelle = sortiert[n / 2] * anteil;
    for richtung in [1i32, -1] {
        let mut k = if richtung > 0 { n as i32 - 1 } else { 0 };
        let mut fehlend = 0;
        while fehlend < 2 {
            k += richtung;
            let (null, a) = ausgleich(&striche);
            let pos = null + k as f32 * a;
            if pos < 0.0 || pos >= profil.len() as f32 {
                break;
            }
            let (p, w) = naechster_strich(profil, pos);
            if w >= schwelle {
                striche.push((k, p, w.sqrt()));
                fehlend = 0;
            } else {
                fehlend += 1;
            }
        }
    }
    let (null, a) = ausgleich(&striche);
    let erster = striche.iter().map(|s| s.0).min().unwrap_or(0);
    let letzter = striche.iter().map(|s| s.0).max().unwrap_or(0);
    (null + erster as f32 * a, a, (letzter - erster) as usize)
}

/// Sucht alle Raster im Bild. `spiel` ist die Größe des ganzen Spielfensters. Ist der Feldabstand
/// schon `bekannt`, wird zuerst genau danach gesucht: das geht schneller und findet auch blasse Raster.
pub fn finde(g: &Grau, spiel: (f32, f32), bekannt: Option<f32>) -> Vec<Raster> {
    if let Some(a) = bekannt {
        let gefunden = finde_mit(g, (a - 0.3, a + 0.3), 12.0);
        if !gefunden.is_empty() {
            return gefunden;
        }
    }
    let (sb, sh) = (spiel.0 / 1920.0, spiel.1 / 1080.0);
    // Bei 4:3 ist nicht sicher, ob das Spiel nach Breite oder Höhe skaliert, daher der Bereich.
    finde_mit(g, (sb.min(sh) * ABSTAND * 0.97, sb.max(sh) * ABSTAND * 1.03), 20.0)
}

/// Sucht Raster mit einem Feldabstand in `grenzen`, deren Kamm mindestens die Güte `schwelle` hat.
fn finde_mit(g: &Grau, mut grenzen: (f32, f32), schwelle: f32) -> Vec<Raster> {
    let d = ((grenzen.0 / 25.0).round() as usize).max(2);
    if g.b < 8 * d || g.h < 8 * d {
        return Vec::new();
    }
    let alle = spaltenprofil(g, d, 0, g.h);
    let mut spalten = alle.clone();
    let mut kandidaten: Vec<(f32, Raster)> = Vec::new();
    for _ in 0..8 {
        let (guete, x, abstand) = bester_kamm(&spalten, grenzen.0, grenzen.1);
        if guete < schwelle {
            break;
        }
        let (x, abstand, anzahl) = verlaengere(&spalten, x, abstand, 4, 0.35);
        for r in mit_zeilen(g, d, &alle, x, abstand, anzahl) {
            let deutlich = deutlichkeit(g, &r);
            // Ein kleines Raster ist schneller nur Zufall, das darf die Suche nicht festlegen.
            if deutlich > if r.zeilen < 4 { 0.9 } else { 0.6 } {
                // Weitere Fenster im selben Bild haben denselben Abstand.
                grenzen = (r.abstand - 0.3, r.abstand + 0.3);
            }
            if deutlich > if r.zeilen < 4 { 0.9 } else { 0.75 } {
                // Hier ist alles klar, in diesem Bereich muss nicht weiter gesucht werden.
                let rechts = r.x + r.spalten as f32 * r.abstand;
                spalten[(r.x - 3.0).max(0.0) as usize..((rechts + 4.0) as usize).min(g.b)].fill(0.0);
            }
            kandidaten.push((deutlich, r));
        }
        // Nur diese Striche abhaken. Lag das Raster daneben, wird das richtige so auch noch gefunden.
        for k in 0..=anzahl {
            let m = x + k as f32 * abstand;
            spalten[(m - 3.0).max(0.0) as usize..((m + 4.0).max(0.0) as usize).min(g.b)].fill(0.0);
        }
    }
    // Raster liegen nie übereinander. Überschneiden sich zwei, gilt das deutlichere. Je mehr Reihen
    // passen, desto weniger ist es Zufall.
    let rang = |(deutlich, r): &(f32, Raster)| (deutlich - 0.35) * (r.zeilen as f32).sqrt();
    kandidaten.sort_by(|a, b| rang(b).total_cmp(&rang(a)));
    let mut aus: Vec<Raster> = Vec::new();
    for (deutlich, r) in kandidaten {
        // Alle Fenster im Spiel haben denselben Feldabstand.
        let passt = aus.iter().all(|o| !schneidet(o, &r) && (o.abstand - r.abstand).abs() < 0.01 * r.abstand);
        if deutlich >= noetig(&r) && passt {
            aus.push(r);
        }
    }
    aus
}

/// So deutlich müssen die Striche eines Rasters mindestens sein. In einem großen Inventar können viele
/// Items Striche verdecken, bei wenigen Reihen ist es sonst schnell nur ein Zaun in der Spielwelt.
fn noetig(r: &Raster) -> f32 {
    match r.zeilen {
        0..=2 => 0.9,
        3 => 0.8,
        _ => 0.45,
    }
}

/// Wie deutlich sind die Striche zwischen den Feldern zu sehen, waagrecht und senkrecht?
/// 1 = alle ganz, bei großen Items weniger. An echten Bildern kommt ein richtiges Raster auf 0,84 bis
/// 0,99 und eins, das daneben liegt, höchstens auf 0,67.
pub fn deutlichkeit(g: &Grau, r: &Raster) -> f32 {
    let (b, h) = (r.spalten as i32, r.zeilen as i32);
    let ganz = |anteil: f32| ((anteil - 0.4) / 0.5).clamp(0.0, 1.0);
    let senkrecht = (0..h).flat_map(|z| (1..b).map(move |s| (s, z))).map(|(s, z)| ganz(kante(g, r, s, z)));
    let waagrecht = (1..h).flat_map(|z| (0..b).map(move |s| (s, z))).map(|(s, z)| ganz(kante_oben(g, r, s, z)));
    senkrecht.chain(waagrecht).sum::<f32>() / (h * (b - 1) + (h - 1) * b).max(1) as f32
}

/// Überdecken sich zwei Raster?
pub fn schneidet(a: &Raster, b: &Raster) -> bool {
    let luft = 0.3 * a.abstand;
    let innen = |a0: f32, a1: f32, b0: f32, b1: f32| a0 + luft < b1 && b0 + luft < a1;
    innen(a.x, a.x + a.spalten as f32 * a.abstand, b.x, b.x + b.spalten as f32 * b.abstand)
        && innen(a.y, a.y + a.zeilen as f32 * a.abstand, b.y, b.y + b.zeilen as f32 * b.abstand)
}

/// Schiebt einen Kamm um wenige Pixel, bis möglichst viele Striche genau getroffen sind.
/// Liefert (Güte, Lage).
fn beste_lage(profil: &[f32], start: f32, abstand: f32, felder: usize) -> (f32, f32) {
    let guete = |s: f32| (0..=felder).map(|k| zwischenwert(profil, s + k as f32 * abstand).sqrt()).sum::<f32>();
    let versuche: Vec<(f32, f32)> = (-20..=20).map(|i| start + i as f32 * 0.25).map(|s| (s, guete(s))).collect();
    let best = versuche.iter().map(|v| v.1).fold(0.0, f32::max);
    // Mitte aller fast gleich guten Lagen
    let gute: Vec<f32> = versuche.iter().filter(|v| v.1 > 0.98 * best).map(|v| v.0).collect();
    (best, gute.iter().sum::<f32>() / gute.len().max(1) as f32)
}

fn zwischenwert(profil: &[f32], pos: f32) -> f32 {
    if pos < 0.0 {
        return 0.0;
    }
    let (i, f) = (pos as usize, pos.fract());
    let an = |i: usize| profil.get(i).copied().unwrap_or(0.0);
    an(i) * (1.0 - f) + an(i + 1) * f
}

/// Bestimmt Lage und Abstand gemeinsam aus Spalten und Zeilen.
fn verfeinere(r: &mut Raster, spalten: &[f32], zeilen: &[f32]) {
    let mut best = (0.0, *r);
    let gx0 = beste_lage(spalten, r.x, r.abstand, r.spalten).0;
    let gy0 = beste_lage(zeilen, r.y, r.abstand, r.zeilen).0;
    for i in -14..=14 {
        let abstand = r.abstand + i as f32 * 0.05;
        // Die Mitte des Rasters bleibt beim Ändern des Abstands stehen.
        let x = r.x + r.spalten as f32 * (r.abstand - abstand) / 2.0;
        let y = r.y + r.zeilen as f32 * (r.abstand - abstand) / 2.0;
        let (gx, x) = beste_lage(spalten, x, abstand, r.spalten);
        let (gy, y) = beste_lage(zeilen, y, abstand, r.zeilen);
        let guete = gx / gx0.max(1.0) + gy / gy0.max(0.1);
        if guete > best.0 {
            best = (guete, Raster { x, y, abstand, ..*r });
        }
    }
    *r = best.1;
}

/// Bestimmt zu den gefundenen Spalten die Zeilen. Untereinander können mehrere Raster liegen.
fn mit_zeilen(g: &Grau, d: usize, spaltenprofil: &[f32], x: f32, abstand: f32, spalten: usize) -> Vec<Raster> {
    let mut profil = zeilenprofil(g, d, x, abstand, spalten);
    let mut aus: Vec<Raster> = Vec::new();
    for _ in 0..4 {
        // Welche Verschiebung trifft die meisten Striche?
        let striche = (g.h as f32 / abstand) as usize;
        let guete = |s: f32| (0..=striche).map(|k| zwischenwert(&profil, s + k as f32 * abstand)).sum::<f32>();
        let versuche = (0..(2.0 * abstand) as usize).map(|i| i as f32 / 2.0).map(|s| (guete(s), s));
        let (bester, versatz) = versuche.fold((0.0, 0.0), |a, b| if b.0 > a.0 { b } else { a });
        if bester < 2.0 {
            break;
        }
        let start = Raster { x, y: versatz, abstand, spalten, zeilen: striche + 1 };
        match block(g, spaltenprofil, &profil, start) {
            Some(r) => {
                let (a, e) = (r.y - 3.0, r.y + r.zeilen as f32 * r.abstand + 4.0);
                profil[(a.max(0.0) as usize).min(g.h)..(e.max(0.0) as usize).min(g.h)].fill(0.0);
                if aus.iter().all(|o| !schneidet(o, &r)) {
                    aus.push(r);
                }
            }
            // Auf diesen Linien liegt kein Raster. Nur sie abhaken, dann kommt die nächste Lage dran.
            None => {
                for k in 0..=striche {
                    let m = versatz + k as f32 * abstand;
                    profil[((m - 2.0).max(0.0) as usize).min(g.h)..((m + 3.0) as usize).min(g.h)].fill(0.0);
                }
            }
        }
    }
    aus
}

/// Alle Feldränder eines Rasters auf einmal gemessen.
struct Raender {
    spalten: usize,
    zeilen: usize,
    /// Strich links von Zelle (s, z), auch rechts von der letzten Spalte
    laengs: Vec<f32>,
    /// Strich über Zelle (s, z), auch unter der letzten Zeile
    quer: Vec<f32>,
}

impl Raender {
    fn neu(g: &Grau, r: &Raster) -> Raender {
        let (b, h) = (r.spalten as i32, r.zeilen as i32);
        Raender {
            spalten: r.spalten,
            zeilen: r.zeilen,
            laengs: (0..h).flat_map(|z| (0..=b).map(move |s| (s, z))).map(|(s, z)| kante(g, r, s, z)).collect(),
            quer: (0..=h).flat_map(|z| (0..b).map(move |s| (s, z))).map(|(s, z)| kante_oben(g, r, s, z)).collect(),
        }
    }

    fn laengs(&self, s: usize, z: usize) -> f32 {
        self.laengs[z * (self.spalten + 1) + s]
    }

    fn quer(&self, s: usize, z: usize) -> f32 {
        self.quer[z * self.spalten + s]
    }

    /// Mittel der inneren senkrechten Striche in Zeile `z`, wenn das Inventar bei Spalte `c` anfängt
    fn innen(&self, c: usize, z: usize) -> f32 {
        (c + 1..c + SPALTEN).map(|s| self.laengs(s, z)).sum::<f32>() / (SPALTEN - 1) as f32
    }

    /// Mittel der waagrechten Striche über Zeile `z`
    fn oben(&self, c: usize, z: usize) -> f32 {
        (c..c + SPALTEN).map(|s| self.quer(s, z)).sum::<f32>() / SPALTEN as f32
    }

    /// Der zusammenhängende Block aus sechs Spalten, der am ehesten nach Feldern aussieht:
    /// (erste Spalte, erste Zeile, Zeile dahinter).
    ///
    /// An echten Bildern kommt eine Reihe eines Inventars auf 1,4 bis 2,0 (senkrechte plus waagrechte
    /// Striche), auch wenn große Items welche verdecken. Knöpfe und Spielwelt liegen meistens unter 1,4.
    fn bester_block(&self) -> Option<(usize, usize, usize)> {
        let mut best = (0.0f32, 0, 0, 0);
        for c in 0..=self.spalten.checked_sub(SPALTEN)? {
            let (mut summe, mut start) = (0.0f32, 0);
            for z in 0..self.zeilen {
                // Der äußere Rand ist blasser und zählt nur wenig. Er entscheidet, wenn daneben
                // Spielwelt mit waagrechten Linien liegt.
                let rand = 0.1 * (self.laengs(c, z) + self.laengs(c + SPALTEN, z));
                summe += self.innen(c, z) + self.oben(c, z).max(self.oben(c, z + 1)) + rand - 1.55;
                if summe <= 0.0 {
                    (summe, start) = (0.0, z + 1);
                } else if summe > best.0 {
                    best = (summe, c, start, z + 1);
                }
            }
        }
        let (summe, c, mut von, mut bis) = best;
        if summe < 0.4 {
            return None;
        }
        // In der Randreihe können große Items fast alle senkrechten Striche verdecken. Oben und unten
        // hat sie trotzdem einen Strich, und wo keins liegt, ist auch der senkrechte ganz da.
        let beide = |z: usize| self.oben(c, z).min(self.oben(c, z + 1));
        let randreihe = |z: usize| {
            let (innen, beide) = (self.innen(c, z), beide(z));
            innen > 0.4 && beide > 0.72 || beide > 0.85 && (innen > 0.33 || (c + 1..c + SPALTEN).any(|s| self.laengs(s, z) > 0.75))
        };
        // Große Items verdecken viele Striche. Was frei liegt, ist im Inventar aber ganz durchgehend, in
        // der Spielwelt fast nie. Gibt es davon genug, gehören die Reihen auch noch dazu.
        let ganz = |werte: &mut dyn Iterator<Item = f32>| werte.filter(|&w| w > 0.85).count() as f32;
        let laengs = |z: usize| ganz(&mut (c + 1..c + SPALTEN).map(|s| self.laengs(s, z)));
        let quer = |z: usize| ganz(&mut (c..c + SPALTEN).map(|s| self.quer(s, z)));
        // Der Rand der ersten Reihe ist auch der untere Rand von dem, was darüber steht. Ohne Strich
        // zwischen den Feldern ist das nur eine Überschrift.
        while von + 1 < bis && laengs(von) == 0.0 && !randreihe(von) {
            von += 1;
        }
        while von + 1 < bis && laengs(bis - 1) == 0.0 && !randreihe(bis - 1) {
            bis -= 1;
        }
        // Eine lange Waffe verdeckt mehrere Reihen. Dahinter geht es weiter, wenn genug Striche da sind.
        let klar = |z: usize| self.innen(c, z) > 0.5 && beide(z) > 0.9;
        while let Some(k) = (1..=3usize).find(|&k| von >= k && (klar(von - k) || k == 1 && randreihe(von - 1))) {
            von -= k;
        }
        while let Some(k) = (0..3usize).find(|&k| bis + k < self.zeilen && (klar(bis + k) || k == 0 && randreihe(bis))) {
            bis += k + 1;
        }
        let weiter = |reihen: &mut dyn Iterator<Item = usize>| {
            let (mut summe, mut best) = (0.0, (0.0, None));
            for z in reihen {
                summe += 1.5 * laengs(z) + 0.25 * (quer(z) + quer(z + 1)) - 3.3;
                if summe > best.0 && laengs(z) > 0.0 {
                    best = (summe, Some(z));
                } else if summe < -4.0 {
                    break;
                }
            }
            best.1
        };
        von = weiter(&mut (0..von).rev()).unwrap_or(von);
        bis = weiter(&mut (bis..self.zeilen)).map_or(bis, |z| z + 1);
        Some((c, von, bis))
    }
}

/// Wie viele Reihen über und unter dem Raster könnten noch dazugehören? Dort sind einzelne Striche
/// ganz durchgehend, aber nicht genug, um sicher zu sein.
pub fn moegliche_reihen(g: &Grau, r: &Raster) -> (usize, usize) {
    let ganz = |werte: &mut dyn Iterator<Item = f32>| werte.filter(|&w| w > 0.85).count() as f32;
    let quer = |z: i32| ganz(&mut (0..r.spalten as i32).map(|s| kante_oben(g, r, s, z)));
    let moeglich = |z: i32| {
        let (oben, unten) = (r.y + z as f32 * r.abstand, r.y + (z + 1) as f32 * r.abstand);
        let laengs = ganz(&mut (1..r.spalten as i32).map(|s| kante(g, r, s, z)));
        oben > -0.3 * r.abstand && unten < g.h as f32 + 0.3 * r.abstand && laengs > 0.0 && 1.5 * laengs + 0.25 * (quer(z) + quer(z + 1)) > 1.8
    };
    let weiteste = |zeile: &dyn Fn(i32) -> i32| (1..=2).rev().find(|&k| moeglich(zeile(k))).unwrap_or(0) as usize;
    (weiteste(&|k| -k), weiteste(&|k| r.zeilen as i32 - 1 + k))
}

/// Sucht im Bereich `start` das Inventar und stellt Lage und Abstand genau ein.
fn block(g: &Grau, spaltenprofil: &[f32], zeilenprofil: &[f32], start: Raster) -> Option<Raster> {
    let mut r = start;
    // Beim zweiten Mal liegt das Raster genauer, dann sind auch blasse Reihen zu sehen.
    for luft in [r.zeilen, 2, 1] {
        // Rundherum etwas zugeben, soweit Platz ist. Am Anfang sind vielleicht erst vier Spalten bekannt.
        let breit = if luft == r.zeilen { 3 } else { 1 };
        for _ in 0..breit {
            if r.x - r.abstand > -0.3 * r.abstand {
                r.x -= r.abstand;
                r.spalten += 1;
            }
            if r.x + (r.spalten as f32 + 0.7) * r.abstand < g.b as f32 {
                r.spalten += 1;
            }
        }
        for _ in 0..luft {
            if r.y - r.abstand > -0.5 * r.abstand {
                r.y -= r.abstand;
                r.zeilen += 1;
            }
            if r.y + (r.zeilen as f32 + 0.5) * r.abstand < g.h as f32 {
                r.zeilen += 1;
            }
        }
        while r.zeilen > 1 && r.y + (r.zeilen as f32 - 0.5) * r.abstand >= g.h as f32 {
            r.zeilen -= 1;
        }
        let (c, von, bis) = Raender::neu(g, &r).bester_block()?;
        r = Raster { x: r.x + c as f32 * r.abstand, y: r.y + von as f32 * r.abstand, spalten: SPALTEN, zeilen: bis - von, ..r };
        if r.zeilen < 2 {
            return None;
        }
        verfeinere(&mut r, spaltenprofil, zeilenprofil);
    }
    Some(r)
}

/// Anteil der Zellenhöhe, auf der links von Zelle (s, z) ein Strich oder Farbsprung zu sehen ist.
fn kante(g: &Grau, r: &Raster, s: i32, z: i32) -> f32 {
    let (x, y) = ((r.x + s as f32 * r.abstand).round() as i32, (r.y + z as f32 * r.abstand).round() as i32);
    if let Some(a) = anteil_innen(g, r.abstand, (x, y), 1, g.b) {
        return a;
    }
    anteil(r.abstand, |quer, laengs| g.an(x + quer, y + laengs))
}

/// Wie `kante`, aber für den Strich über Zelle (s, z).
fn kante_oben(g: &Grau, r: &Raster, s: i32, z: i32) -> f32 {
    let (x, y) = ((r.x + s as f32 * r.abstand).round() as i32, (r.y + z as f32 * r.abstand).round() as i32);
    if let Some(a) = anteil_innen(g, r.abstand, (x, y), g.b, 1) {
        return a;
    }
    anteil(r.abstand, |quer, laengs| g.an(x + laengs, y + quer))
}

/// Dasselbe wie `anteil`, aber schnell. `quer` und `laengs` sind die Schritte im Speicher.
/// None, wenn der Strich über den Bildrand reicht.
fn anteil_innen(g: &Grau, abstand: f32, (x, y): (i32, i32), quer: usize, laengs: usize) -> Option<f32> {
    let d = (abstand / 18.0).round().max(3.0) as i32;
    let (von, bis) = ((0.1 * abstand) as i32, (0.9 * abstand) as i32);
    if x < d || y < d || x + d.max(bis) >= g.b as i32 || y + d.max(bis) >= g.h as i32 || von >= bis {
        return None;
    }
    let (d, n) = (d as usize * quer, (bis - von) as usize);
    let mitte = y as usize * g.b + x as usize + von as usize * laengs;
    let ab = |i: usize| g.px[i..].iter().step_by(laengs).take(n);
    let mut da = 0;
    for ((((&l, &r), &a), &b), &c) in ab(mitte - d).zip(ab(mitte + d)).zip(ab(mitte - quer)).zip(ab(mitte)).zip(ab(mitte + quer)) {
        let (hoch, tief) = (a.max(b).max(c), a.min(b).min(c));
        da += ((hoch - l.max(r) >= 4) | (l.min(r) - tief >= 4) | ((l - r).abs() >= 12)) as usize;
    }
    Some(da as f32 / n as f32)
}

/// Anteil der Zellenseite, auf der ein Strich zu sehen ist. `an` liest einen Bildpunkt quer zum
/// Strich und entlang des Strichs.
fn anteil(abstand: f32, an: impl Fn(i32, i32) -> i16) -> f32 {
    let d = (abstand / 18.0).round().max(3.0) as i32;
    let (von, bis) = ((0.1 * abstand) as i32, (0.9 * abstand) as i32);
    let strich = (von..bis).filter(|&t| {
        let (l, r) = (an(-d, t), an(d, t));
        let mitte = [an(-1, t), an(0, t), an(1, t)];
        let hoch = mitte.into_iter().max().unwrap_or(0);
        let tief = mitte.into_iter().min().unwrap_or(0);
        hoch - l.max(r) >= 4 || l.min(r) - tief >= 4 || (l - r).abs() >= 12
    });
    strich.count() as f32 / (bis - von).max(1) as f32
}

/// Ist fast durchgehend ein Trennstrich zu sehen, auch an den Enden? Dort liegt nie ein Icon, das
/// man mit einem Strich verwechseln könnte.
fn trennt(abstand: f32, an: impl Fn(i32, i32) -> i16) -> bool {
    let grat = |t: i32| {
        let d = (abstand / 18.0).round().max(3.0) as i32;
        let (l, r) = (an(-d, t), an(d, t));
        let mitte = [an(-1, t), an(0, t), an(1, t)];
        mitte.into_iter().max().unwrap_or(0) - l.max(r) >= 4 || l.min(r) - mitte.into_iter().min().unwrap_or(0) >= 4 || (l - r).abs() >= 12
    };
    let enden: Vec<i32> = (2..=(0.08 * abstand) as i32).flat_map(|t| [t, abstand as i32 - t]).collect();
    let da = enden.iter().filter(|&&t| grat(t)).count();
    da * 5 >= enden.len() * 4 && anteil(abstand, an) > 0.85
}

/// Ist links von Zelle (s, z) ein Trennstrich zu sehen?
pub fn strich_links(g: &Grau, r: &Raster, s: usize, z: usize) -> bool {
    let (x, y) = ((r.x + s as f32 * r.abstand).round() as i32, (r.y + z as f32 * r.abstand).round() as i32);
    trennt(r.abstand, |quer, laengs| g.an(x + quer, y + laengs))
}

/// Ist über Zelle (s, z) ein Trennstrich zu sehen?
pub fn strich_oben(g: &Grau, r: &Raster, s: usize, z: usize) -> bool {
    let (x, y) = ((r.x + s as f32 * r.abstand).round() as i32, (r.y + z as f32 * r.abstand).round() as i32);
    trennt(r.abstand, |quer, laengs| g.an(x + laengs, y + quer))
}