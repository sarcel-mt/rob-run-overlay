//! Bilder vom Bildschirm oder aus einer Datei.
//! Es wird nur das fertige Bild gelesen, nie der Speicher oder die Dateien des Spiels.

use windows::core::{Error, Result, HSTRING};
use windows::Graphics::Imaging::{
    BitmapAlphaMode, BitmapDecoder, BitmapPixelFormat, BitmapTransform, ColorManagementMode, ExifOrientationMode,
};
use windows::Storage::{FileAccessMode, StorageFile};
use windows::Win32::Foundation::{E_FAIL, HWND, RECT};
use windows::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GdiFlush, GetDC, ReleaseDC, SelectObject,
    BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HDC, SRCCOPY,
};
use windows::Win32::Storage::Xps::{PrintWindow, PW_CLIENTONLY};

/// Rechteck: linke obere Ecke, Breite und Höhe.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Kasten {
    pub x: f32,
    pub y: f32,
    pub b: f32,
    pub h: f32,
}

/// Bild als BGRA, oberste Zeile zuerst.
pub struct Bild {
    pub b: usize,
    pub h: usize,
    pub px: Vec<u8>,
}

impl Bild {
    /// Nimmt ein Rechteck des Bildschirms auf (Bildschirmkoordinaten).
    pub fn aufnehmen(r: &RECT) -> Result<Bild> {
        Self::kopiere(r.right - r.left, r.bottom - r.top, |ziel, schirm| unsafe {
            BitBlt(ziel, 0, 0, r.right - r.left, r.bottom - r.top, schirm, r.left, r.top, SRCCOPY)
        })
    }

    /// Bild eines eigenen Fensters (nur für den Testmodus).
    pub fn von_fenster(fenster: HWND, b: i32, h: i32) -> Result<Bild> {
        Self::kopiere(b, h, |ziel, _| unsafe { PrintWindow(fenster, ziel, PW_CLIENTONLY).ok() })
    }

    fn kopiere(b: i32, h: i32, male: impl Fn(HDC, HDC) -> Result<()>) -> Result<Bild> {
        if b <= 0 || h <= 0 {
            return Err(Error::new(E_FAIL, "leerer Ausschnitt"));
        }
        unsafe {
            let schirm = GetDC(None);
            let dc = CreateCompatibleDC(schirm);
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
            let ergebnis = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, None, 0).and_then(|dib| {
                let alt = SelectObject(dc, dib);
                let kopiert = male(dc, schirm);
                let _ = GdiFlush();
                let laenge = b as usize * h as usize * 4;
                let px = std::slice::from_raw_parts(bits as *const u8, laenge).to_vec();
                SelectObject(dc, alt);
                let _ = DeleteObject(dib);
                kopiert.map(|_| Bild { b: b as usize, h: h as usize, px })
            });
            let _ = DeleteDC(dc);
            ReleaseDC(None, schirm);
            ergebnis
        }
    }

    pub fn aus_datei(pfad: &str) -> Result<Bild> {
        let datei = StorageFile::GetFileFromPathAsync(&HSTRING::from(pfad))?.get()?;
        let strom = datei.OpenAsync(FileAccessMode::Read)?.get()?;
        let dec = BitmapDecoder::CreateAsync(&strom)?.get()?;
        let daten = dec
            .GetPixelDataTransformedAsync(
                BitmapPixelFormat::Bgra8,
                BitmapAlphaMode::Premultiplied,
                &BitmapTransform::new()?,
                ExifOrientationMode::IgnoreExifOrientation,
                ColorManagementMode::DoNotColorManage,
            )?
            .get()?;
        Ok(Bild {
            b: dec.PixelWidth()? as usize,
            h: dec.PixelHeight()? as usize,
            px: daten.DetachPixelData()?.to_vec(),
        })
    }
}
