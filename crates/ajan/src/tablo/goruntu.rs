//! Resim dosyasi -> modele giden JPEG. Telefon fotografi EXIF yonune gore cevrilir, saydam zemin
//! beyaz olur (siyah yazi siyah zeminde kaybolmasin), buyuk resim kucultulur.
use std::path::Path;

/// Modelin yararlandigi en uzun kenar.
pub const KENAR: u32 = 2000;

#[cfg(windows)]
pub fn jpeg(yol: &Path) -> Result<Vec<u8>, String> {
    use crate::kisayol::{genis, hata, Com};
    use windows::core::w;
    use windows::Win32::Foundation::GENERIC_READ;
    use windows::Win32::Graphics::Imaging::*;
    use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED};
    let yol = genis(yol);
    let oku = || -> windows::core::Result<(Vec<u8>, u32, u32)> {
        unsafe {
            let f: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            let kare = f.CreateDecoderFromFilename(&yol, None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)?.GetFrame(0)?;
            let yon = kare.GetMetadataQueryReader().ok().and_then(|m| {
                [w!("/app1/ifd/{ushort=274}"), w!("/ifd/{ushort=274}")].iter().find_map(|s| {
                    let mut v = windows::core::PROPVARIANT::default();
                    m.GetMetadataByName(*s, &mut v).ok()?;
                    u16::try_from(&v).ok()
                })
            });
            let (mut en, mut boy) = (0, 0);
            kare.GetSize(&mut en, &mut boy)?;
            let oran = (f64::from(KENAR) / f64::from(en.max(boy).max(1))).min(1.0);
            let kucuk = |n: u32| ((f64::from(n) * oran).round() as u32).max(1);
            // Once bicim: olcekleyici paletli resimde calismaz.
            let c = f.CreateFormatConverter()?;
            c.Initialize(&kare, &GUID_WICPixelFormat32bppBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
            let o = f.CreateBitmapScaler()?;
            o.Initialize(&c, kucuk(en), kucuk(boy), WICBitmapInterpolationModeFant)?;
            let d = f.CreateBitmapFlipRotator()?;
            // Donusum her pikselde kaynagi yeniden okumasin.
            let bellek = f.CreateBitmapFromSource(&o, WICBitmapCacheOnLoad)?;
            d.Initialize(&bellek, match yon {
                Some(2) => WICBitmapTransformFlipHorizontal,
                Some(3) => WICBitmapTransformRotate180,
                Some(4) => WICBitmapTransformFlipVertical,
                Some(5) => WICBitmapTransformOptions(WICBitmapTransformRotate90.0 | WICBitmapTransformFlipHorizontal.0),
                Some(6) => WICBitmapTransformRotate90,
                Some(7) => WICBitmapTransformOptions(WICBitmapTransformRotate270.0 | WICBitmapTransformFlipHorizontal.0),
                Some(8) => WICBitmapTransformRotate270,
                _ => WICBitmapTransformRotate0,
            })?;
            d.GetSize(&mut en, &mut boy)?;
            let mut px = vec![0u8; en as usize * boy as usize * 4];
            d.CopyPixels(std::ptr::null(), en * 4, &mut px)?;
            Ok((px, en, boy))
        }
    };
    let _com = Com::baslat(COINIT_MULTITHREADED)?;
    let (mut px, en, boy) = oku().map_err(|e| format!("Resim açılamadı (bozuk ya da desteklenmeyen biçim): {}", hata(&e)))?;
    for p in px.chunks_exact_mut(4) {
        let a = u32::from(p[3]);
        for k in &mut p[..3] {
            *k = ((u32::from(*k) * a + 255 * (255 - a)) / 255) as u8;
        }
        p[3] = 255;
    }
    crate::kirp::bgra_to_jpeg(&px, en, boy)
}

#[cfg(not(windows))]
pub fn jpeg(yol: &Path) -> Result<Vec<u8>, String> {
    if yol.extension().is_some_and(|u| u.eq_ignore_ascii_case("jpg") || u.eq_ignore_ascii_case("jpeg")) {
        return std::fs::read(yol).map_err(|e| format!("Resim okunamadı: {e}"));
    }
    Err("Bu sistemde yalnız JPEG resim okunabiliyor.".into())
}
