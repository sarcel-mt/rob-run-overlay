//! Durchsucht das ganze Bild nach Inventaren und liefert die Items für den Collection Table.

use crate::bild::{Bild, Kasten};
use crate::icons::Stand;
use crate::raster::{self, Grau, Raster};
use std::time::{Duration, Instant};

/// So oft wird nach neuen Fenstern gesucht, solange sich in den bekannten nichts ändert.
const NEUE_FENSTER: Duration = Duration::from_millis(350);

/// Ein markiertes Item (Koordinaten im Spielfenster).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Marke {
    pub ort: Kasten,
    /// Index in ITEMS
    pub item: usize,
}

/// Wie weit die Suche ist, für die Anzeige im Spiel.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Lage {
    pub inventare: usize,
    /// Kleine Items, die zu keinem Icon sicher passen
    pub unklar: usize,
    /// Einige davon werden gerade noch geprüft
    pub prueft: bool,
    /// In diesem Bild ist ein Inventar dazugekommen
    pub neu: bool,
}

#[derive(Default)]
pub struct Sucher {
    staende: Vec<Stand>,
    neu: bool,
    /// Feldabstand, bei dem schon einmal sicher Items erkannt wurden
    abstand: Option<f32>,
    gesucht: Option<Instant>,
}

impl Sucher {
    /// Alle sicher erkannten Items für den Tisch. Anderes und Unklares fehlt in der Liste.
    /// `spiel` ist die Größe des ganzen Spielfensters.
    pub fn suche(&mut self, bild: &Bild, spiel: (f32, f32)) -> Vec<Marke> {
        let mut alte = std::mem::take(&mut self.staende);
        self.neu = false;
        let g = Grau::aus(bild);
        let gleich: Vec<f32> = alte.iter().map(|a| a.gleich_geblieben(bild)).collect();
        // Nichts passiert? Dann ist auch nichts zu suchen.
        let frisch = self.gesucht.is_some_and(|g| g.elapsed() < NEUE_FENSTER);
        if frisch && !alte.is_empty() && gleich.iter().all(|&anteil| anteil > 0.97) {
            self.staende = alte.iter().map(|a| Stand::neu(bild, &g, a.raster, Some(a))).collect();
            return self.marken();
        }
        self.gesucht = Some(Instant::now());
        // Hinter durchsichtigen Feldern bewegt sich das Spiel, dann zählt, ob die Striche noch da sind.
        // Ganz ohne Striche ist das Inventar zu, auch wenn es dort noch genauso dunkel ist.
        let noch_da = |a: &Stand, gleich: f32| raster::deutlichkeit(&g, &a.raster) >= if gleich >= 0.6 { 0.2 } else { 0.35 };
        let mut da = alte.iter().zip(&gleich).map(|(a, &gleich)| noch_da(a, gleich)).collect::<Vec<_>>().into_iter();
        alte.retain(|_| da.next().unwrap_or(false));
        let mut ziele: Vec<(Raster, Option<Stand>)> = Vec::new();
        for neu in raster::finde(&g, spiel, self.abstand) {
            if ziele.iter().any(|(r, _)| raster::schneidet(r, &neu)) {
                continue;
            }
            let Some(i) = alte.iter().position(|a| raster::schneidet(&a.raster, &neu)) else {
                ziele.push((neu, None));
                continue;
            };
            let a = alte.swap_remove(i);
            let gleiche_spalten = a.raster.spalten == neu.spalten && a.raster.verschiebung(&neu).is_some_and(|(s, _)| s == 0);
            let nimm_neu = if gleiche_spalten {
                // Verdeckt ein Tooltip einen Teil, bleibt das größere Raster gültig.
                neu.zeilen > a.raster.zeilen
            } else {
                // Die beiden widersprechen sich. Recht hat, wo mehr Items sicher zu erkennen sind.
                raster::deutlichkeit(&g, &neu) > raster::deutlichkeit(&g, &a.raster) + 0.05
                    && Stand::neu(bild, &g, neu, None).sichere_felder() >= Stand::neu(bild, &g, a.raster, Some(&a)).sichere_felder()
            };
            ziele.push((if nimm_neu { neu } else { a.raster }, Some(a)));
        }
        for a in alte {
            if !ziele.iter().any(|(r, _)| raster::schneidet(r, &a.raster)) {
                ziele.push((a.raster, Some(a)));
            }
        }
        self.neu = ziele.iter().any(|(_, alt)| alt.is_none());
        self.staende = ziele.into_iter().map(|(r, alt)| Stand::neu(bild, &g, r, alt.as_ref())).collect();
        self.marken()
    }

    pub fn lage(&self) -> Lage {
        Lage {
            inventare: self.staende.len(),
            unklar: self.staende.iter().map(|s| s.unklar).sum(),
            prueft: self.staende.iter().any(|s| s.prueft),
            neu: self.neu,
        }
    }

    fn marken(&mut self) -> Vec<Marke> {
        let mut marken = Vec::new();
        for s in &self.staende {
            for f in s.items().iter().filter(|f| f.sicher()) {
                self.abstand = Some(s.raster.abstand);
                marken.extend(f.item.filter(|_| f.tisch).map(|item| Marke { ort: f.ort(&s.raster), item }));
            }
        }
        // Feste Reihenfolge, damit gleiche Ergebnisse auch gleich aussehen
        marken.sort_by(|a, b| a.ort.y.total_cmp(&b.ort.y).then(a.ort.x.total_cmp(&b.ort.x)));
        marken
    }
}