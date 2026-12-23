//! Was die Suche gerade macht, als kurzer Text für die Anzeige im Spiel.

use crate::inventar::Lage;
use crate::sprache::Sprache;
use std::time::{Duration, Instant};

/// So lange muss etwas anhalten, bevor es angezeigt wird. Sonst zappelt der Text bei jedem Tooltip.
const GEDULD: Duration = Duration::from_millis(400);

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Status {
    /// Sucht noch, so viele Tisch-Items sind schon gefunden
    Scannt(usize),
    KeinInventar,
    /// `unklar`: Items, die zu keinem Icon sicher passen
    Fertig { items: usize, unklar: usize },
}

impl Status {
    pub fn text(&self, s: Sprache) -> String {
        let anzahl = |n: usize| match n {
            0 => s.von(("keine Tisch-Items", "no table items")).to_string(),
            1 => s.von(("1 Tisch-Item", "1 table item")).to_string(),
            _ => format!("{n} {}", s.von(("Tisch-Items", "table items"))),
        };
        let (scannt, fertig) = s.von((("Scannt …", "Fertig"), ("Scanning …", "Done")));
        match *self {
            Status::Scannt(0) => scannt.to_string(),
            Status::Scannt(n) => format!("{scannt} {}", anzahl(n)),
            Status::KeinInventar => s.von(("Kein Inventar erkannt", "No inventory found")).to_string(),
            Status::Fertig { items, unklar: 0 } => format!("{fertig}: {}", anzahl(items)),
            Status::Fertig { items, unklar } => format!("{fertig}: {}, {unklar} {}", anzahl(items), s.von(("unklar", "unclear"))),
        }
    }

    pub fn farbe(&self) -> (f32, f32, f32) {
        match self {
            Status::Scannt(_) => (1.0, 0.78, 0.20),
            Status::KeinInventar => (0.95, 0.36, 0.30),
            Status::Fertig { .. } => (0.10, 1.0, 0.30), // wie die Markierungen
        }
    }
}

/// Macht aus den Ergebnissen der Suche eine ruhige Anzeige.
#[derive(Default)]
pub struct Verlauf {
    gezeigt: Option<Status>,
    /// Seit wann das neue Ergebnis anders aussieht als die Anzeige
    seit: Option<Instant>,
}

impl Verlauf {
    /// Ein neuer Scan beginnt.
    pub fn von_vorn(&mut self) -> Status {
        *self = Verlauf { gezeigt: Some(Status::Scannt(0)), seit: None };
        Status::Scannt(0)
    }

    /// Nächstes Ergebnis der Suche mit so vielen grünen Items.
    pub fn weiter(&mut self, jetzt: Instant, lage: Lage, items: usize) -> Status {
        let ziel = if lage.inventare == 0 {
            Status::KeinInventar
        } else if lage.prueft {
            Status::Scannt(items)
        } else {
            Status::Fertig { items, unklar: lage.unklar }
        };
        // Was solange zu sehen ist, bis klar ist, dass es dabei bleibt. Die Anzahl stimmt immer sofort.
        let solange = match (self.gezeigt, ziel) {
            (Some(Status::KeinInventar), Status::KeinInventar) => None,
            (_, Status::KeinInventar) => Some(Status::Scannt(0)),
            (Some(Status::Fertig { unklar, .. }), Status::Scannt(_)) if !lage.neu => Some(Status::Fertig { items, unklar }),
            (Some(Status::Fertig { unklar, .. }), Status::Fertig { unklar: mehr, .. }) if mehr > unklar => Some(Status::Fertig { items, unklar }),
            _ => None,
        };
        let warten = solange.filter(|_| jetzt - *self.seit.get_or_insert(jetzt) < GEDULD);
        if warten.is_none() {
            self.seit = None;
        }
        let status = warten.unwrap_or(ziel);
        self.gezeigt = Some(status);
        status
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const OFFEN: Lage = Lage { inventare: 2, unklar: 0, prueft: false, neu: false };

    fn ablauf(schritte: &[(u64, Lage, usize)]) -> Vec<Status> {
        let start = Instant::now();
        let mut v = Verlauf::default();
        v.von_vorn();
        schritte.iter().map(|&(ms, lage, items)| v.weiter(start + Duration::from_millis(ms), lage, items)).collect()
    }

    #[test]
    fn inventar_geht_auf_und_zu() {
        let prueft = Lage { prueft: true, unklar: 3, neu: true, ..OFFEN };
        let zu = Lage::default();
        let ist = ablauf(&[(0, prueft, 9), (150, OFFEN, 12), (300, zu, 0), (500, zu, 0), (750, zu, 0), (900, prueft, 4)]);
        let fertig = Status::Fertig { items: 12, unklar: 0 };
        let soll = [Status::Scannt(9), fertig, Status::Scannt(0), Status::Scannt(0), Status::KeinInventar, Status::Scannt(4)];
        assert_eq!(ist, soll);
    }

    #[test]
    fn kurzer_tooltip_laesst_den_text_nicht_zappeln() {
        let verdeckt = Lage { prueft: true, unklar: 2, ..OFFEN };
        let ist = ablauf(&[(0, OFFEN, 12), (100, verdeckt, 10), (300, verdeckt, 10), (400, OFFEN, 12)]);
        let fertig = |items| Status::Fertig { items, unklar: 0 };
        assert_eq!(ist, [fertig(12), fertig(10), fertig(10), fertig(12)]);
    }

    #[test]
    fn unklares_erscheint_wenn_es_bleibt() {
        let unklar = Lage { unklar: 2, ..OFFEN };
        let ist = ablauf(&[(0, OFFEN, 5), (100, unklar, 5), (600, unklar, 5), (700, OFFEN, 5)]);
        let fertig = |unklar| Status::Fertig { items: 5, unklar };
        assert_eq!(ist, [fertig(0), fertig(0), fertig(2), fertig(0)]);
    }

    #[test]
    fn neues_inventar_zeigt_sofort_dass_gescannt_wird() {
        let anderes = Lage { prueft: true, unklar: 8, neu: true, ..OFFEN };
        assert_eq!(ablauf(&[(0, OFFEN, 5), (100, anderes, 3)])[1], Status::Scannt(3));
    }

    #[test]
    fn texte() {
        let texte = |s: Status| Sprache::ALLE.map(|sprache| s.text(sprache));
        assert_eq!(texte(Status::Scannt(0)), ["Scannt …", "Scanning …"]);
        assert_eq!(texte(Status::Scannt(7)), ["Scannt … 7 Tisch-Items", "Scanning … 7 table items"]);
        assert_eq!(texte(Status::Fertig { items: 1, unklar: 0 }), ["Fertig: 1 Tisch-Item", "Done: 1 table item"]);
        assert_eq!(texte(Status::Fertig { items: 0, unklar: 2 }), ["Fertig: keine Tisch-Items, 2 unklar", "Done: no table items, 2 unclear"]);
    }
}
