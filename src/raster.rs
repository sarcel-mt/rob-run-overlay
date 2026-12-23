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

/// Wie deutlich ein Pixel heller oder dunkler ist als beide Nachbarn im Abstand `schritt`.
fn grat(g: &Grau, i: usize, schritt: usize) -> i32 {
    let v = g.px[i];
    let (l, r) = (v - g.px[i - schritt], v - g.px[i + schritt]);
    let staerke = l.min(r).max((-l).min(-r)) as i32;
    if staerke < 3 {
        0
    } else {
        staerke.min(12)
    }
}

/// Summe der Grate je Bildspalte innerhalb der Zeilen y0..y1.
fn spaltenprofil(g: &Grau, d: usize, y0: usize, y1: usize) -> Vec<f32> {
    let mut v = vec![0i32; g.b];
    for y in y0..y1 {
        let zeile = y * g.b;
        for x in d..g.b - d {
            v[x] += grat(g, zeile + x, d);
        }
    }
    glaette(&v)
}

/// Waagrechte Striche je Bildzeile, gezählt in Feldern. Nur Striche über fast die ganze
/// Feldbreite zählen, sonst sehen Preise wie Striche aus: auch sie stehen in jeder Reihe
/// an derselben Stelle.
fn zeilenprofil(g: &Grau, d: usize, x: f32, abstand: f32, spalten: usize) -> Vec<f32> {
    let mut v = vec![0.0f32; g.h];
    for y in d..g.h - d {
        for s in 0..spalten {
            let von = (x + (s as f32 + 0.1) * abstand).max(0.0) as usize;
            let bis = ((x + (s as f32 + 0.9) * abstand).max(0.0) as usize).min(g.b);
            let mut summe = 0.0;
            for i in y * g.b + von..y * g.b + bis {
                if grat(g, i, d * g.b) > 0 {
                    summe += 1.0;
                } else if (g.px[i - d * g.b] - g.px[i + d * g.b]).abs() >= 12 {
                    summe += 0.7;
                }
            }
            v[y] += (summe / (bis.saturating_sub(von)).max(1) as f32 - 0.5).max(0.0) * 2.0;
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

fn wert(profil: &[f32], pos: f32) -> f32 {
    profil.get(pos.round().max(0.0) as usize).copied().unwrap_or(0.0)
}

/// Güte eines Kamms aus `n` Strichen: alle Striche müssen da sein, nicht nur einzelne.
fn kamm(profil: &[f32], start: f32, abstand: f32, n: usize) -> f32 {
    let mut summe = 0.0;
    let mut kleinster = f32::MAX;
    for k in 0..n {
        let w = wert(profil, start + k as f32 * abstand).sqrt();
        summe += w;
        kleinster = kleinster.min(w);
    }
    summe / n as f32 + 2.0 * kleinster
}

/// Bester Kamm mit Abstand zwischen `von` und `bis`: (Güte, Start, Abstand).
fn bester_kamm(profil: &[f32], von: f32, bis: f32, n: usize) -> (f32, f32, f32) {
    let mut best = (0.0, 0.0, von);
    let mut a = von;
    while a <= bis {
        let ende = profil.len() as f32 - (n - 1) as f32 * a - 1.0;
        let mut s = 0.0;
        while s < ende {
            let k = kamm(profil, s, a, n);
            if k > best.0 {
                best = (k, s, a);
            }
            s += 1.0;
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
        if gefunden.iter().any(|r| deutlichkeit(g, r) > 0.5) {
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
        let (guete, x, abstand) = bester_kamm(&spalten, grenzen.0, grenzen.1, 4);
        if guete < schwelle {
            break;
        }
        let (x, abstand, anzahl) = verlaengere(&spalten, x, abstand, 4, 0.35);
        for r in mit_zeilen(g, d, &alle, x, abstand, anzahl) {
            let deutlich = deutlichkeit(g, &r);
            if deutlich > 0.5 {
                // Weitere Fenster im selben Bild haben denselben Abstand.
                grenzen = (r.abstand - 0.3, r.abstand + 0.3);
            }
            if deutlich > 0.75 {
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
    // Raster liegen nie übereinander. Überschneiden sich zwei, gilt das deutlichere.
    kandidaten.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut aus: Vec<Raster> = Vec::new();
    for (deutlich, r) in kandidaten {
        if deutlich >= DEUTLICH && aus.iter().all(|o| !schneidet(o, &r)) {
            aus.push(r);
        }
    }
    aus
}

/// So deutlich müssen die Striche eines Rasters mindestens sein.
const DEUTLICH: f32 = 0.35;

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
    let mut aus = Vec::new();
    for _ in 0..3 {
        // Welche Verschiebung trifft die meisten Striche?
        let striche = (g.h as f32 / abstand) as usize;
        let guete = |s: f32| (0..=striche).map(|k| zwischenwert(&profil, s + k as f32 * abstand)).sum::<f32>();
        let versuche = (0..(2.0 * abstand) as usize).map(|i| i as f32 / 2.0).map(|s| (guete(s), s));
        let (bester, versatz) = versuche.fold((0.0, 0.0), |a, b| if b.0 > a.0 { b } else { a });
        if bester < 2.0 {
            break;
        }
        let paar = |k: usize| {
            let y = versatz + k as f32 * abstand;
            zwischenwert(&profil, y) + zwischenwert(&profil, y + abstand)
        };
        let k = (0..=striche).max_by(|a, b| paar(*a).total_cmp(&paar(*b))).unwrap_or(0);
        let start = Raster { x, y: versatz + k as f32 * abstand, abstand, spalten, zeilen: 1 };
        let r = wachse(g, spaltenprofil, &profil, start);
        let (a, e) = match &r {
            Some(r) => (r.y - 3.0, r.y + r.zeilen as f32 * r.abstand + 4.0),
            None => (start.y - 3.0, start.y + abstand + 4.0),
        };
        profil[(a.max(0.0) as usize).min(g.h)..(e.max(0.0) as usize).min(g.h)].fill(0.0);
        aus.extend(r);
    }
    aus
}

/// Nimmt nach oben und unten alle Zeilen dazu, die zum Raster gehören. Am Rand hat das Raster
/// keinen Strich, deshalb kommt links und rechts je eine Spalte dazu.
fn wachse(g: &Grau, spaltenprofil: &[f32], zeilenprofil: &[f32], start: Raster) -> Option<Raster> {
    let (mut r, spalten) = (start, start.spalten);
    // Große Items unterbrechen die waagrechten Striche. Ob eine Zeile zum Raster gehört,
    // zeigen die senkrechten Striche zwischen ihren Feldern.
    let gehoert_dazu = |r: &Raster, z: i32| {
        let oben = r.y + z as f32 * r.abstand;
        oben > -0.5 * r.abstand
            && oben + 0.5 * r.abstand < g.h as f32
            && {
                let da: Vec<f32> = (0..=spalten as i32).map(|s| kante(g, r, s, z)).collect();
                // Ein ganzer Strich oder mehrere, die von Items halb verdeckt sind
                da.iter().any(|&k| k > 0.6) || da.iter().sum::<f32>() > 1.1
            }
    };
    // Beim zweiten Mal liegt das Raster genauer, dann sind auch blasse Zeilen zu sehen.
    for _ in 0..2 {
        // Eine lange Waffe füllt ganze Zeilen und verdeckt dort alle Striche, daher auch dahinter suchen.
        while let Some(k) = (1..=3).find(|&k| gehoert_dazu(&r, -k)) {
            r.y -= k as f32 * r.abstand;
            r.zeilen += k as usize;
        }
        while let Some(k) = (0..3).find(|&k| gehoert_dazu(&r, r.zeilen as i32 + k)) {
            r.zeilen += k as usize + 1;
        }
        verfeinere(&mut r, spaltenprofil, zeilenprofil);
    }
    // Gegenprobe: Von den Feldrändern muss ein guter Teil wirklich als Strich zu sehen sein.
    let mut da = 0;
    for z in 0..r.zeilen as i32 {
        da += (0..=spalten as i32).filter(|&s| kante(g, &r, s, z) > 0.6).count();
    }
    if r.zeilen < 2 || da * 100 < r.zeilen * (spalten + 1) * 30 {
        return None;
    }
    // Wo die Tasche anfängt und aufhört, zeigen die Striche allein nicht: Am Rand fehlen sie, und
    // große Items verdecken welche. Deshalb auf beiden Seiten zugeben und die sechs besten nehmen.
    for _ in 0..3 {
        if r.x - r.abstand > -0.3 * r.abstand {
            r.x -= r.abstand;
            r.spalten += 1;
        }
        if r.x + (r.spalten as f32 + 0.7) * r.abstand < g.b as f32 {
            r.spalten += 1;
        }
    }
    stutze(g, &mut r);
    let vorher = r.zeilen;
    stutze_zeilen(g, &mut r);
    if r.zeilen < 2 {
        return None;
    }
    if r.zeilen < vorher {
        // Zeilen außerhalb haben die Lage womöglich verfälscht.
        verfeinere(&mut r, spaltenprofil, zeilenprofil);
    }
    Some(r)
}

/// Nimmt oben und unten Zeilen weg, in denen nur die Spielwelt zu sehen ist.
fn stutze_zeilen(g: &Grau, r: &mut Raster) {
    let mittel = |w: &mut dyn Iterator<Item = f32>, n: usize| w.sum::<f32>() / n.max(1) as f32;
    // Wie deutlich ist eine Zeile, und wie deutlich der waagrechte Strich an ihrem äußeren Rand?
    let gehoert = |r: &Raster, z: i32, rand: i32| {
        let innen = mittel(&mut (1..r.spalten as i32).map(|s| kante(g, r, s, z)), r.spalten - 1);
        let aussen = mittel(&mut (0..r.spalten as i32).map(|s| kante_oben(g, r, s, rand)), r.spalten);
        // Im Zweifel behalten: Eine Zeile zu viel kostet nur etwas Zeit, bei einer zu wenig fehlen Items.
        innen > 0.35 || innen + aussen > 0.45
    };
    while r.zeilen > 1 && !gehoert(r, 0, 0) {
        r.y += r.abstand;
        r.zeilen -= 1;
    }
    while r.zeilen > 1 && !gehoert(r, r.zeilen as i32 - 1, r.zeilen as i32) {
        r.zeilen -= 1;
    }
}

/// Nimmt Spalten wieder weg, die nicht zum Raster gehören. Neben der Tasche liegt nur durch einen
/// schmalen Spalt getrennt der Tresor oder der Hehler, dessen Striche sonst mitgezählt werden.
fn stutze(g: &Grau, r: &mut Raster) {
    if r.spalten <= SPALTEN {
        return;
    }
    let mittel = |werte: &mut dyn Iterator<Item = f32>| {
        let w: Vec<f32> = werte.collect();
        w.iter().sum::<f32>() / w.len().max(1) as f32
    };
    // Wie gut sind in jeder Spalte die waagrechten Striche zu sehen, und wie gut die senkrechten?
    // Im Spalt zwischen zwei Inventaren und außerhalb gibt es keine waagrechten.
    let quer: Vec<f32> = (0..r.spalten as i32).map(|s| mittel(&mut (1..r.zeilen as i32).map(|z| kante_oben(g, r, s, z)))).collect();
    let laengs: Vec<f32> = (0..=r.spalten as i32).map(|s| mittel(&mut (0..r.zeilen as i32).map(|z| kante(g, r, s, z)))).collect();
    let wert = |k: usize| quer[k..k + SPALTEN].iter().sum::<f32>() + laengs[k + 1..k + SPALTEN].iter().sum::<f32>();
    let mut von = (0..=r.spalten - SPALTEN).max_by(|a, b| wert(*a).total_cmp(&wert(*b))).unwrap_or(0);
    let mut bis = von + SPALTEN;
    // Mehr Spalten nur, wenn sie genauso deutlich sind wie die anderen
    let genug_quer = 0.75 * quer[von..bis].iter().sum::<f32>() / SPALTEN as f32;
    let genug_laengs = 0.75 * laengs[von + 1..bis].iter().sum::<f32>() / (SPALTEN - 1) as f32;
    while von > 0 && quer[von - 1] > genug_quer && laengs[von] > genug_laengs {
        von -= 1;
    }
    while bis < r.spalten && quer[bis] > genug_quer && laengs[bis] > genug_laengs {
        bis += 1;
    }
    r.x += von as f32 * r.abstand;
    r.spalten = bis - von;
}

/// Anteil der Zellenhöhe, auf der links von Zelle (s, z) ein Strich oder Farbsprung zu sehen ist.
fn kante(g: &Grau, r: &Raster, s: i32, z: i32) -> f32 {
    let (x, y) = ((r.x + s as f32 * r.abstand).round() as i32, (r.y + z as f32 * r.abstand).round() as i32);
    anteil(r.abstand, |quer, laengs| g.an(x + quer, y + laengs))
}

/// Wie `kante`, aber für den Strich über Zelle (s, z).
fn kante_oben(g: &Grau, r: &Raster, s: i32, z: i32) -> f32 {
    let (x, y) = ((r.x + s as f32 * r.abstand).round() as i32, (r.y + z as f32 * r.abstand).round() as i32);
    anteil(r.abstand, |quer, laengs| g.an(x + laengs, y + quer))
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