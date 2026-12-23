//! Einstellungen, gespeichert als einfache Textdatei neben der exe.

use crate::sprache::Sprache;
use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq)]
pub struct Einstellungen {
    /// Nummern der F-Tasten (1 bis 12)
    pub taste_menue: u8,
    pub taste_inventar: u8,
    pub taste_neu: u8,
    /// Items für den Collection Table im offenen Inventar von selbst grün markieren
    pub inventar: bool,
    /// Oben im Spiel anzeigen, was die Suche gerade macht
    pub status: bool,
    /// Nur bei sichtbarem Mauszeiger suchen (also in Menüs)
    pub nur_mit_zeiger: bool,
    pub sprache: Sprache,
}

impl Default for Einstellungen {
    fn default() -> Self {
        Self {
            taste_menue: 9,
            taste_inventar: 6,
            taste_neu: 10,
            inventar: true,
            status: true,
            nur_mit_zeiger: true,
            sprache: Sprache::default(),
        }
    }
}

/// Datei oder Ordner neben der exe.
pub fn neben_der_exe(name: &str) -> Option<PathBuf> {
    Some(std::env::current_exe().ok()?.with_file_name(name))
}

fn taste(wert: &str) -> Option<u8> {
    let n: u8 = wert.trim().trim_start_matches(['F', 'f']).parse().ok()?;
    (1..=12).contains(&n).then_some(n)
}

impl Einstellungen {
    pub fn als_text(&self) -> String {
        format!(
            "taste_menue=F{}\ntaste_inventar=F{}\ntaste_neu=F{}\ntisch_gruen={}\nscan_status={}\nnur_mit_mauszeiger={}\nsprache={}\n",
            self.taste_menue,
            self.taste_inventar,
            self.taste_neu,
            u8::from(self.inventar),
            u8::from(self.status),
            u8::from(self.nur_mit_zeiger),
            self.sprache.kuerzel(),
        )
    }

    /// Unbekannte oder kaputte Zeilen werden ignoriert, dann gilt der Standardwert.
    pub fn aus_text(text: &str) -> Self {
        let mut e = Self::default();
        for zeile in text.lines() {
            let Some((name, wert)) = zeile.split_once('=') else {
                continue;
            };
            match name.trim() {
                "taste_menue" => e.taste_menue = taste(wert).unwrap_or(e.taste_menue),
                "taste_inventar" => e.taste_inventar = taste(wert).unwrap_or(e.taste_inventar),
                "taste_neu" => e.taste_neu = taste(wert).unwrap_or(e.taste_neu),
                "scan_status" => e.status = wert.trim() != "0",
                "tisch_gruen" => e.inventar = wert.trim() != "0",
                "nur_mit_mauszeiger" => e.nur_mit_zeiger = wert.trim() != "0",
                "sprache" => e.sprache = Sprache::aus_kuerzel(wert).unwrap_or(e.sprache),
                _ => {}
            }
        }
        e
    }

    pub fn laden() -> Self {
        neben_der_exe("einstellungen.ini")
            .and_then(|p| std::fs::read_to_string(p).ok())
            .map(|t| Self::aus_text(&t))
            .unwrap_or_default()
    }

    pub fn speichern(&self) -> std::io::Result<()> {
        let p = neben_der_exe("einstellungen.ini").ok_or_else(|| std::io::Error::other("Programmpfad unbekannt"))?;
        std::fs::write(p, self.als_text())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hin_und_zurueck() {
        for sprache in Sprache::ALLE {
            let e = Einstellungen {
                taste_menue: 1,
                taste_inventar: 3,
                taste_neu: 4,
                inventar: false,
                status: false,
                nur_mit_zeiger: false,
                sprache,
            };
            assert_eq!(Einstellungen::aus_text(&e.als_text()), e);
        }
    }

    #[test]
    fn alte_und_kaputte_zeilen_werden_ignoriert() {
        let e = Einstellungen::aus_text("ruf=3\naktiv=1,-,9,-\nunsinn\ntaste_scan=F8\ntaste_neu=F44\nsprache=fr\n");
        assert_eq!(e, Einstellungen::default());
    }
}
