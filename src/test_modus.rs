//! Testmodus: prüft Erkennung und Fenster ohne das Spiel.

use crate::anzeige::{Flaeche, Szene, Zeichner};
use crate::app;
use crate::bild::Bild;
use crate::daten::ITEMS;
use crate::einstellungen::Einstellungen;
use crate::fenster;
use crate::icons;
use crate::inventar::Sucher;
use crate::sprache::Sprache;
use crate::status::Status;
use std::path::Path;
use std::time::Instant;
use windows::core::Result;
use windows::Win32::Foundation::RECT;
use windows::Win32::System::Console::{AttachConsole, ATTACH_PARENT_PROCESS};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::WinRT::{RoInitialize, RO_INIT_MULTITHREADED};
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyWindow, GetClientRect, SetWindowPos, ShowWindow, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, SW_SHOWNOACTIVATE,
};

fn mit_overlay(bild: &Bild, f: &Flaeche) -> Bild {
    let mut px = bild.px.clone();
    for (z, o) in px.chunks_exact_mut(4).zip(f.pixel().chunks_exact(4)) {
        for i in 0..3 {
            z[i] = (o[i] as u32 + z[i] as u32 * (255 - o[3] as u32) / 255).min(255) as u8;
        }
    }
    Bild { px, ..*bild }
}

/// `--inventar screenshot.png [--spiel 1920x1080] [--aus ergebnis.bmp] [--sprache en]` markiert die
/// Items. Die Spielgröße ist nur nötig, wenn das Bild ein Ausschnitt ist.
pub fn inventar(pfad: &str, spiel: Option<&str>, aus: Option<&str>, sprache: Sprache) -> Result<()> {
    unsafe {
        let _ = AttachConsole(ATTACH_PARENT_PROCESS);
        let _ = RoInitialize(RO_INIT_MULTITHREADED);
    }
    let voll = std::path::absolute(pfad).map(|p| p.display().to_string()).unwrap_or(pfad.into());
    let bild = Bild::aus_datei(&voll)?;
    let groesse = spiel.and_then(|s| s.split_once('x')).and_then(|(b, h)| Some((b.parse().ok()?, h.parse().ok()?)));
    let groesse = groesse.unwrap_or((bild.b as f32, bild.h as f32));
    icons::vorbereiten();
    let start = Instant::now();
    let mut sucher = Sucher::default();
    let mut marken = sucher.suche(&bild, groesse);
    let dauer = start.elapsed().as_millis();
    // Unklare Felder werden wie im Spiel noch ein paarmal geprüft.
    for _ in 0..12 {
        if sucher.lage().prueft {
            marken = sucher.suche(&bild, groesse);
        }
    }
    let status = Status::Fertig { items: marken.len(), unklar: sucher.lage().unklar };
    println!("{}x{} · {} · {dauer} ms", bild.b, bild.h, status.text(sprache));
    for m in &marken {
        println!("  x={:.0} y={:.0} {:.0}x{:.0}: {}", m.ort.x, m.ort.y, m.ort.b, m.ort.h, ITEMS[m.item]);
    }
    // Gegenprobe: Auch mit den eigenen Farben auf dem Foto muss dasselbe herauskommen.
    let szene = Szene { marken, status: Some(status), taste_neu: Einstellungen::default().taste_neu, sprache, ..Default::default() };
    let f = Zeichner::neu()?.zeichne(bild.b as i32, bild.h as i32, &szene)?;
    let mut foto = mit_overlay(&bild, &f);
    if let Some(aus) = aus {
        speichere_bmp(aus.as_ref(), &foto);
    }
    f.herausrechnen(&mut foto);
    let nochmal = Sucher::default().suche(&foto, groesse);
    let gleich = szene.marken.iter().filter(|m| nochmal.iter().any(|n| n.item == m.item && (n.ort.x - m.ort.x).abs() + (n.ort.y - m.ort.y).abs() < 3.0)).count();
    let (titel, wieder, neu) = sprache.von((
        ("Mit eigenen Farben auf dem Foto", "wiedergefunden", "neu"),
        ("With its own marks in the picture", "found again", "new"),
    ));
    println!("{titel}: {gleich}/{} {wieder}, {} {neu}", szene.marken.len(), nochmal.len() - gleich.min(nochmal.len()));
    Ok(())
}

fn speichere_bmp(pfad: &Path, bild: &Bild) {
    let mut datei = Vec::with_capacity(54 + bild.px.len());
    datei.extend(b"BM");
    for w in [54 + bild.px.len() as u32, 0, 54, 40, bild.b as u32, (-(bild.h as i32)) as u32, 1 | 32 << 16, 0, 0, 0, 0, 0, 0] {
        datei.extend(w.to_le_bytes());
    }
    datei.extend(&bild.px);
    if let Err(f) = std::fs::write(pfad, datei) {
        println!("{}: {f}", pfad.display());
    }
}

/// `--fenster-bild bild.bmp [--sprache en]` öffnet das Einstellungsfenster außerhalb des Bildschirms,
/// bedient es und speichert Bilder davon: vorher (auch doppelt so groß, `-200`), danach (`-bedient`)
/// und danach bei 150 % Vergrößerung (`-150`). Beim Bedienen wechselt auch die Sprache.
pub fn fenster_bild(aus: &str, sprache: Sprache) -> Result<()> {
    unsafe {
        let _ = AttachConsole(ATTACH_PARENT_PROCESS);
        let e = Einstellungen { sprache, ..Default::default() };
        fenster::setze_einstellungen(e.clone());
        let f = fenster::erstellen(GetModuleHandleW(None)?, |e| {
            println!(
                "Ereignis: {}",
                match e {
                    fenster::Ereignis::Geaendert => "geändert",
                    fenster::Ereignis::TastenGeaendert => "Tasten geändert",
                    fenster::Ereignis::TastenPause => "Tasten Pause",
                    fenster::Ereignis::NeuScannen => "neu scannen",
                    fenster::Ereignis::Beenden => "beenden",
                }
            )
        })?;
        fenster::setze_meldung(app::meldung(&e, Some(Status::Fertig { items: 26, unklar: 0 }), true, false));
        SetWindowPos(f, None, -20000, 0, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE)?;
        let _ = ShowWindow(f, SW_SHOWNOACTIVATE);
        let mut r = RECT::default();
        GetClientRect(f, &mut r)?;
        speichere_bmp(aus.as_ref(), &Bild::von_fenster(f, r.right, r.bottom)?);
        let gross = |skala: f32, tab: bool| {
            fenster::bild_zum_test(f, skala, tab).map(|g| Bild { b: g.b as usize, h: g.h as usize, px: g.pixel().to_vec() })
        };
        speichere_bmp(aus.replace(".bmp", "-200.bmp").as_ref(), &gross(2.0, false)?);
        fenster::setze_belegt(vec![Einstellungen::default().taste_neu]);
        fenster::bediene_zum_test(f);
        speichere_bmp(aus.replace(".bmp", "-bedient.bmp").as_ref(), &Bild::von_fenster(f, r.right, r.bottom)?);
        speichere_bmp(aus.replace(".bmp", "-150.bmp").as_ref(), &gross(1.5, true)?);
        println!("{}", fenster::einstellungen().als_text());
        DestroyWindow(f)?;
    }
    fenster::aufraeumen();
    Ok(())
}
