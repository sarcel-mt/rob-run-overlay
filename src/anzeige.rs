//! Zeichnet mit Direct2D: die Markierungen im Spiel und das Einstellungsfenster.

use crate::bild::{Bild, Kasten};
use crate::inventar::Marke;
use crate::sprache::Sprache;
use crate::status::Status;
use windows::core::{w, Result};
use windows::Win32::Foundation::{COLORREF, HWND, POINT, RECT, SIZE};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT, D2D_POINT_2F, D2D_RECT_F,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1DCRenderTarget, ID2D1Factory, D2D1_DRAW_TEXT_OPTIONS_NONE,
    D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_RENDER_TARGET_PROPERTIES, D2D1_ROUNDED_RECT,
    D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteTextLayout, DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL,
    DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_METRICS,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{
    BitBlt, CreateBitmap, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GdiFlush, SelectObject,
    AC_SRC_ALPHA, AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, DIB_RGB_COLORS, HBITMAP, HDC,
    HGDIOBJ, SRCCOPY,
};
use windows::Win32::UI::WindowsAndMessaging::{CreateIconIndirect, UpdateLayeredWindow, HICON, ICONINFO, ULW_ALPHA};

#[derive(Default)]
pub struct Szene {
    /// Grüne Felder über den Tisch-Items im Inventar
    pub marken: Vec<Marke>,
    pub hinweis: Option<String>,
    /// Was die Suche gerade macht. Steht an derselben Stelle wie der Hinweis, der geht vor.
    pub status: Option<Status>,
    /// Nummer der F-Taste für einen neuen Scan
    pub taste_neu: u8,
    pub sprache: Sprache,
}

/// Fertig gezeichnetes Bild mit Alphakanal.
pub struct Flaeche {
    dc: HDC,
    bmp: HBITMAP,
    alt: HGDIOBJ,
    bits: *mut u8,
    pub b: i32,
    pub h: i32,
}

impl Flaeche {
    fn neu(b: i32, h: i32) -> Result<Flaeche> {
        unsafe {
            let dc = CreateCompatibleDC(None);
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: b,
                    biHeight: -h,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits = std::ptr::null_mut();
            match CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, None, 0) {
                Ok(bmp) => {
                    let alt = SelectObject(dc, bmp);
                    Ok(Flaeche { dc, bmp, alt, bits: bits as *mut u8, b, h })
                }
                Err(e) => {
                    let _ = DeleteDC(dc);
                    Err(e)
                }
            }
        }
    }

    /// Pixel als BGRA mit vormultipliziertem Alpha.
    pub fn pixel(&self) -> &[u8] {
        unsafe {
            let _ = GdiFlush();
            std::slice::from_raw_parts(self.bits, self.b as usize * self.h as usize * 4)
        }
    }

    /// Rechnet das eigene Overlay aus einem Foto des Spielfensters heraus, damit es sich nicht
    /// selbst liest. Undurchsichtige Stellen werden schwarz.
    pub fn herausrechnen(&self, foto: &mut Bild) {
        let o = self.pixel();
        let (b, h) = (foto.b.min(self.b as usize), foto.h.min(self.h as usize));
        let paare = |zeile: usize| {
            let (foto, ueber) = (zeile * foto.b * 4, zeile * self.b as usize * 4);
            (0..b).map(move |i| (foto + i * 4, ueber + i * 4)).filter(|&(_, u)| o[u + 3] > 0)
        };
        // Ist das Overlay auf dem Foto überhaupt drauf? Sonst wäre das Herausrechnen falsch.
        let (mut alle, mut unmoeglich) = (0, 0);
        for (f, u) in (0..h).step_by(3).flat_map(&paare) {
            let rest = 255 - o[u + 3] as i32;
            alle += 1;
            unmoeglich += usize::from((0..3).any(|k| {
                let mehr = foto.px[f + k] as i32 - o[u + k] as i32;
                mehr < -4 || mehr > rest + 4
            }));
        }
        if unmoeglich * 10 > alle {
            return;
        }
        for (f, u) in (0..h).flat_map(paare).collect::<Vec<_>>() {
            let rest = 255 - o[u + 3] as i32;
            for k in 0..3 {
                let mehr = (foto.px[f + k] as i32 - o[u + k] as i32).max(0);
                foto.px[f + k] = if rest < 25 { 0 } else { ((mehr * 255 + rest / 2) / rest).min(255) as u8 };
            }
        }
    }

    /// Kopiert das Bild in ein normales Fenster.
    pub fn in_fenster(&self, dc: HDC) -> Result<()> {
        unsafe { BitBlt(dc, 0, 0, self.b, self.h, self.dc, 0, 0, SRCCOPY) }
    }

    /// Macht daraus ein Symbol für Fenster und Taskleiste.
    pub fn als_symbol(&self) -> Result<HICON> {
        unsafe {
            let _ = GdiFlush();
            // Windows will die Bitmap für sich allein haben.
            SelectObject(self.dc, self.alt);
            let maske = CreateBitmap(self.b, self.h, 1, 1, None);
            let symbol = CreateIconIndirect(&ICONINFO { fIcon: true.into(), hbmMask: maske, hbmColor: self.bmp, ..Default::default() });
            let _ = DeleteObject(maske);
            SelectObject(self.dc, self.bmp);
            symbol
        }
    }

    /// Legt das Bild durchsichtig über den Bildschirm.
    pub fn auf_fenster(&self, hwnd: HWND, links: i32, oben: i32) -> Result<()> {
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        unsafe {
            UpdateLayeredWindow(
                hwnd,
                None,
                Some(&POINT { x: links, y: oben }),
                Some(&SIZE { cx: self.b, cy: self.h }),
                self.dc,
                Some(&POINT::default()),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            )
        }
    }
}

impl Drop for Flaeche {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.alt);
            let _ = DeleteObject(self.bmp);
            let _ = DeleteDC(self.dc);
        }
    }
}

pub struct Zeichner {
    d2d: ID2D1Factory,
    schrift: IDWriteFactory,
}

/// Rot, Grün, Blau von 0 bis 1
pub type Rgb = (f32, f32, f32);

pub fn farbe(rgb: Rgb, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F { r: rgb.0, g: rgb.1, b: rgb.2, a }
}

pub const GRUEN: Rgb = (0.10, 1.0, 0.30);
pub const HELL: Rgb = (0.93, 0.94, 0.95);
const GRUND: Rgb = (0.055, 0.06, 0.07);

fn abgerundet(k: &Kasten, radius: f32) -> D2D1_ROUNDED_RECT {
    let rect = D2D_RECT_F { left: k.x, top: k.y, right: k.x + k.b, bottom: k.y + k.h };
    D2D1_ROUNDED_RECT { rect, radiusX: radius, radiusY: radius }
}

impl Zeichner {
    pub fn neu() -> Result<Zeichner> {
        unsafe {
            Ok(Zeichner {
                d2d: D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?,
                schrift: DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?,
            })
        }
    }

    /// Legt ein durchsichtiges Bild mit b x h Pixeln an und lässt `malen` darauf zeichnen. Mit
    /// `skala` 1,5 ist alles anderthalbmal so groß.
    pub fn male(&self, b: i32, h: i32, skala: f32, malen: impl FnOnce(&ID2D1DCRenderTarget) -> Result<()>) -> Result<Flaeche> {
        let flaeche = Flaeche::neu(b, h)?;
        let eig = D2D1_RENDER_TARGET_PROPERTIES {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0 * skala,
            dpiY: 96.0 * skala,
            ..Default::default()
        };
        unsafe {
            let ziel = self.d2d.CreateDCRenderTarget(&eig)?;
            ziel.BindDC(flaeche.dc, &RECT { left: 0, top: 0, right: b, bottom: h })?;
            ziel.BeginDraw();
            ziel.Clear(Some(&D2D1_COLOR_F::default()));
            ziel.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            let gemalt = malen(&ziel);
            ziel.EndDraw(None, None)?;
            gemalt?;
        }
        Ok(flaeche)
    }

    /// Bereitet Text vor: (Text, Breite, Höhe).
    pub fn text(&self, t: &str, groesse: f32, dicke: DWRITE_FONT_WEIGHT, max_b: f32) -> Result<(IDWriteTextLayout, f32, f32)> {
        let zeichen: Vec<u16> = t.encode_utf16().collect();
        unsafe {
            let format = self.schrift.CreateTextFormat(
                w!("Segoe UI"),
                None,
                dicke,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                groesse,
                w!("de-DE"),
            )?;
            let layout = self.schrift.CreateTextLayout(&zeichen, &format, max_b, 1000.0)?;
            let mut m = DWRITE_TEXT_METRICS::default();
            layout.GetMetrics(&mut m)?;
            Ok((layout, m.width.ceil(), m.height.ceil()))
        }
    }

    pub fn kasten(&self, ziel: &ID2D1DCRenderTarget, k: &Kasten, radius: f32, f: D2D1_COLOR_F) -> Result<()> {
        unsafe {
            let pinsel = ziel.CreateSolidColorBrush(&f, None)?;
            ziel.FillRoundedRectangle(&abgerundet(k, radius), &pinsel);
        }
        Ok(())
    }

    /// Rahmen, die Mitte der Linie liegt auf dem Rand des Kastens.
    pub fn rahmen(&self, ziel: &ID2D1DCRenderTarget, k: &Kasten, radius: f32, dicke: f32, f: D2D1_COLOR_F) -> Result<()> {
        unsafe {
            let pinsel = ziel.CreateSolidColorBrush(&f, None)?;
            ziel.DrawRoundedRectangle(&abgerundet(k, radius), &pinsel, dicke, None);
        }
        Ok(())
    }

    pub fn schreibe(&self, ziel: &ID2D1DCRenderTarget, l: &IDWriteTextLayout, x: f32, y: f32, f: D2D1_COLOR_F) -> Result<()> {
        unsafe {
            let pinsel = ziel.CreateSolidColorBrush(&f, None)?;
            ziel.DrawTextLayout(D2D_POINT_2F { x, y }, l, &pinsel, D2D1_DRAW_TEXT_OPTIONS_NONE);
        }
        Ok(())
    }

    /// Durchsichtig gefülltes Feld mit kräftigem Rahmen. Der Rand des Felds bleibt frei, daran
    /// erkennt die Suche beim nächsten Bild das Raster wieder.
    fn marke(&self, ziel: &ID2D1DCRenderTarget, m: &Marke, dicke: f32) -> Result<()> {
        let rand = 1.0 + dicke / 2.0;
        let (x, y) = (m.ort.x.round() + rand, m.ort.y.round() + rand);
        let k = Kasten { x, y, b: m.ort.b.round() - 2.0 * rand, h: m.ort.h.round() - 2.0 * rand };
        self.kasten(ziel, &k, 2.0, farbe(GRUEN, 0.24))?;
        self.rahmen(ziel, &k, 2.0, dicke, farbe(GRUEN, 0.85))
    }

    /// Alles, was über dem Spiel liegt.
    pub fn zeichne(&self, b: i32, h: i32, szene: &Szene) -> Result<Flaeche> {
        self.male(b, h, 1.0, |ziel| {
            let (b, h) = (b as f32, h as f32);
            for m in &szene.marken {
                // Dünn genug, dass der Preis am Rand lesbar bleibt
                self.marke(ziel, m, (h / 480.0).round().max(2.0))?;
            }
            let s = (h / 1000.0).clamp(0.85, 2.2);
            // Zwischen Kompass und Inventar ist immer Platz.
            let oben = (h * 0.075).round();
            if let Some(t) = &szene.hinweis {
                let (l, tb, th) = self.text(t, 15.0 * s, DWRITE_FONT_WEIGHT_NORMAL, b * 0.7)?;
                let k = Kasten { x: ((b - tb) / 2.0 - 14.0 * s).round(), y: oben, b: tb + 28.0 * s, h: th + 14.0 * s };
                self.kasten(ziel, &k, 6.0 * s, farbe(GRUND, 0.92))?;
                self.schreibe(ziel, &l, k.x + 14.0 * s, k.y + 7.0 * s, farbe(HELL, 1.0))?;
            } else if let Some(status) = &szene.status {
                self.status(ziel, status, szene, s, b, oben)?;
            }
            Ok(())
        })
    }

    /// Kleine Leiste: farbiger Punkt, Status und die Taste für einen neuen Scan.
    fn status(&self, ziel: &ID2D1DCRenderTarget, status: &Status, szene: &Szene, s: f32, b: f32, y: f32) -> Result<()> {
        let (l, tb, th) = self.text(&status.text(szene.sprache), 13.0 * s, DWRITE_FONT_WEIGHT_NORMAL, b * 0.7)?;
        let (neu, nb, _) = self.text(&format!("F{}: {}", szene.taste_neu, szene.sprache.von(("neu scannen", "scan again"))), 13.0 * s, DWRITE_FONT_WEIGHT_NORMAL, b * 0.7)?;
        let (rand, punkt, luft) = (10.0 * s, 8.0 * s, 7.0 * s);
        let breite = (2.0 * rand + punkt + luft + tb + 2.0 * luft + nb).ceil();
        let k = Kasten { x: ((b - breite) / 2.0).round(), y, b: breite, h: (th + 8.0 * s).ceil() };
        self.kasten(ziel, &k, 5.0 * s, farbe(GRUND, 0.92))?;
        let kreis = Kasten { x: k.x + rand, y: k.y + (k.h - punkt) / 2.0, b: punkt, h: punkt };
        self.kasten(ziel, &kreis, punkt / 2.0, farbe(status.farbe(), 1.0))?;
        let x = kreis.x + punkt + luft;
        self.schreibe(ziel, &l, x, k.y + 4.0 * s, farbe(HELL, 1.0))?;
        self.schreibe(ziel, &neu, x + tb + 2.0 * luft, k.y + 4.0 * s, farbe(HELL, 0.55))
    }

}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eigenes_overlay_verschwindet_aus_dem_foto() {
        let ort = Kasten { x: 20.0, y: 10.0, b: 60.0, h: 60.0 };
        let marken = vec![Marke { ort, item: 0 }, Marke { ort: Kasten { x: 80.0, ..ort }, item: 0 }];
        let f = Zeichner::neu().unwrap().zeichne(160, 90, &Szene { marken, ..Default::default() }).unwrap();
        let vorher: Vec<u8> = (0..160 * 90 * 4).map(|i| if i % 4 == 3 { 255 } else { (i * 7 % 251) as u8 }).collect();
        // So setzt Windows das Overlay über das Spiel
        let mut foto = Bild { b: 160, h: 90, px: vorher.clone() };
        for (z, o) in foto.px.chunks_exact_mut(4).zip(f.pixel().chunks_exact(4)) {
            for k in 0..3 {
                z[k] = (o[k] as u32 + (z[k] as u32 * (255 - o[3] as u32) + 127) / 255).min(255) as u8;
            }
        }
        assert_ne!(foto.px, vorher);
        f.herausrechnen(&mut foto);
        let abweichung = foto.px.iter().zip(&vorher).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
        assert!(abweichung <= 5, "Abweichung {abweichung}");
    }

    #[test]
    fn foto_ohne_overlay_bleibt_unveraendert() {
        let ort = Kasten { x: 10.0, y: 10.0, b: 60.0, h: 60.0 };
        let marken = vec![Marke { ort, item: 0 }];
        let f = Zeichner::neu().unwrap().zeichne(90, 90, &Szene { marken, ..Default::default() }).unwrap();
        let mut dunkel = Bild { b: 90, h: 90, px: vec![30; 90 * 90 * 4] };
        f.herausrechnen(&mut dunkel);
        assert!(dunkel.px.iter().all(|&p| p == 30));
    }
}
