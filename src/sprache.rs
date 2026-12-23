//! Sprache der Oberfläche. Die Texte stehen dort, wo sie gebraucht werden, immer als (deutsch, englisch).

use windows::Win32::Globalization::GetUserDefaultUILanguage;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sprache {
    Deutsch,
    Englisch,
}

impl Default for Sprache {
    /// Deutsch auf einem deutschen Windows, sonst Englisch.
    fn default() -> Self {
        const DEUTSCH: u16 = 0x07;
        // Die unteren zehn Bits sind die Sprache ohne das Land.
        if unsafe { GetUserDefaultUILanguage() } & 0x3ff == DEUTSCH {
            Sprache::Deutsch
        } else {
            Sprache::Englisch
        }
    }
}

impl Sprache {
    pub const ALLE: [Sprache; 2] = [Sprache::Deutsch, Sprache::Englisch];

    /// Sucht aus (deutsch, englisch) das Passende aus.
    pub fn von<T>(self, (deutsch, englisch): (T, T)) -> T {
        match self {
            Sprache::Deutsch => deutsch,
            Sprache::Englisch => englisch,
        }
    }

    /// So nennt sich die Sprache selbst.
    pub fn name(self) -> &'static str {
        self.von(("Deutsch", "English"))
    }

    /// So steht sie in der Einstellungsdatei.
    pub fn kuerzel(self) -> &'static str {
        self.von(("de", "en"))
    }

    pub fn aus_kuerzel(k: &str) -> Option<Self> {
        Self::ALLE.into_iter().find(|s| s.kuerzel().eq_ignore_ascii_case(k.trim()))
    }
}
