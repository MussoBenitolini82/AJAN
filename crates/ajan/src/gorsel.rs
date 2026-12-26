//! Gorsel donusturme ve olcekleme: WIC (`IWICImagingFactory`), ek surec acmadan.
//! Girisler: BMP, GIF, ICO, JPEG, PNG, TIFF; EMF/WMF cizimlerini WIC okumadigi icin GDI+ boyar.
//! EXIF yonu uygulanmaz. Cikti bellekte uretilir; dosyayi cagiran yazar.
#![cfg(windows)]

use crate::kisayol::{genis, hata, Com};
use std::io::Read;
use std::path::Path;
use windows::core::{w, Interface, GUID, PWSTR, VARIANT};
use windows::Win32::Foundation::GENERIC_READ;
use windows::Win32::Graphics::GdiPlus::{
    GdipCreateBitmapFromScan0, GdipDeleteGraphics, GdipDisposeImage, GdipDrawImageRectI, GdipGetImageGraphicsContext,
    GdipGetImageHeight, GdipGetImageWidth, GdipLoadImageFromFile, GdipSetPixelOffsetMode, GdipSetSmoothingMode, GdiplusShutdown,
    GdiplusStartup, GdiplusStartupInput, GpBitmap, GpGraphics, GpImage, PixelOffsetModeHighQuality,
    SmoothingModeHighQuality, Status,
};
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::StructuredStorage::{IPropertyBag2, PROPBAG2};
use windows::Win32::System::Com::{
    CoCreateInstance, IStream, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, STATFLAG_NONAME, STATSTG, STREAM_SEEK_SET,
};
use windows::Win32::UI::Shell::SHCreateMemStream;

/// GDI+'nin 90 kalitesi WIC'te 0.89 ile ayni niceleme tablolarini uretir (olculdu).
const JPEG_KALITE: f32 = 0.89;
/// GDI+ on carpimli 32 bit bicimi (`PixelFormat32bppPARGB`).
const PARGB: i32 = 0x000E_200B;
/// GIF ve ICO basliklari icin okunan en fazla bayt.
const BAS_SINIRI: u64 = 64 * 1024;

pub struct Sonuc {
    /// Küçültme istenmiş ama görsel zaten o genişlikte ya da daha darsa boş: büyütülmez.
    pub bayt: Vec<u8>,
    pub eski: (u32, u32),
    pub yeni: (u32, u32),
}

/// On carpimli BGRA piksel tamponu.
struct Tuval {
    en: u32,
    boy: u32,
    px: Vec<u8>,
}

impl Tuval {
    fn yeni(en: u32, boy: u32) -> Result<Self, String> {
        let boyut = u64::from(en) * u64::from(boy) * 4;
        if en == 0 || boy == 0 || boyut > i32::MAX as u64 {
            return Err(format!("Görsel boyutu desteklenmiyor: {en}x{boy}"));
        }
        let mut px = Vec::new();
        px.try_reserve_exact(boyut as usize).map_err(|_| "Görsel için bellek yetmedi.".to_string())?;
        px.resize(boyut as usize, 0);
        Ok(Self { en, boy, px })
    }
}

fn wic(ne: &'static str) -> impl Fn(windows::core::Error) -> String {
    move |e| format!("{ne}: {}", hata(&e))
}

/// Orani koruyan yeni yukseklik; yarim degerler cift sayiya yuvarlanir (`Math.Round`).
fn yeni_boyut(en: u32, boy: u32, genislik: Option<u32>) -> (u32, u32) {
    match genislik {
        None => (en, boy),
        Some(g) => {
            let y = (f64::from(boy) * (f64::from(g) / f64::from(en))).round_ties_even();
            (g, (y as u32).max(1))
        }
    }
}

fn zaten_kucuk(en: u32, genislik: Option<u32>) -> bool {
    genislik.is_some_and(|g| en <= g)
}

/// `kaynak` gorselini `uzanti` (png, jpg, bmp, gif) bicimine cevirir; `genislik` verilirse oranli olcekler.
pub fn donustur(kaynak: &Path, uzanti: &str, genislik: Option<u32>) -> Result<Sonuc, String> {
    let mut bas = Vec::new();
    std::fs::File::open(kaynak)
        .and_then(|d| d.take(BAS_SINIRI).read_to_end(&mut bas))
        .map_err(|e| format!("Görsel dosyası okunamadı: {e}"))?;

    let _com = Com::baslat(COINIT_MULTITHREADED)?;
    let fabrika: IWICImagingFactory =
        unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) }
            .map_err(wic("Windows görsel bileşeni açılamadı"))?;

    if cizim_mi(&bas) {
        let (eski, t) = cizim_boya(kaynak, genislik)?;
        let Some(t) = t else { return Ok(Sonuc { bayt: vec![], eski, yeni: eski }) };
        let yeni = (t.en, t.boy);
        return Ok(Sonuc { bayt: tuvali_kodla(&fabrika, t, uzanti)?, eski, yeni });
    }

    let bozuk = "Görsel açılamadı (bozuk veya desteklenmeyen biçim)";
    unsafe {
        let cozucu = fabrika
            .CreateDecoderFromFilename(&genis(kaynak), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)
            .map_err(wic(bozuk))?;
        let bicim = cozucu.GetContainerFormat().map_err(wic(bozuk))?;
        if ![
            GUID_ContainerFormatBmp,
            GUID_ContainerFormatGif,
            GUID_ContainerFormatIco,
            GUID_ContainerFormatJpeg,
            GUID_ContainerFormatPng,
            GUID_ContainerFormatTiff,
        ]
        .contains(&bicim)
        {
            return Err("Bu görsel biçimi desteklenmiyor (BMP, GIF, ICO, JPEG, PNG, TIFF, EMF, WMF).".into());
        }

        let mut kare = cozucu.GetFrame(0).map_err(wic(bozuk))?;
        let mut eski = boyut(&kare)?;
        let mut secilen_boy = eski;
        if bicim == GUID_ContainerFormatIco {
            (kare, eski, secilen_boy) = simge_karesi(&cozucu, &bas, genislik)?;
        }
        if bicim != GUID_ContainerFormatGif && zaten_kucuk(eski.0, genislik) {
            return Ok(Sonuc { bayt: vec![], eski, yeni: eski });
        }
        let mut kaynak_kare: IWICBitmapSource = kare.cast().map_err(wic(bozuk))?;
        let mut dogrudan = uzanti == "png" && genislik.is_none();
        if bicim == GUID_ContainerFormatGif {
            if let Some((ekran, zemin, konum)) = gif_ekrani(&bas).filter(|g| g.0 != eski) {
                let t = gif_yerlestir(&kaynak_kare, eski, ekran, zemin, konum)?;
                kaynak_kare = tuval_kaynagi(&fabrika, &t, &GUID_WICPixelFormat32bppPBGRA)?;
                eski = ekran;
                secilen_boy = ekran;
                dogrudan = false;
            }
        }

        // GIF'in asıl boyutu ekranınki olabilir; o yüzden burada da bakılır.
        if zaten_kucuk(eski.0, genislik) {
            return Ok(Sonuc { bayt: vec![], eski, yeni: eski });
        }
        let yeni = yeni_boyut(eski.0, eski.1, genislik);
        if dogrudan {
            // Renk derinligi, palet, DPI ve renk profili korunur.
            return Ok(Sonuc { bayt: png_dogrudan(&fabrika, &kare, secilen_boy)?, eski, yeni });
        }

        let mut t = Tuval::yeni(yeni.0, yeni.1)?;
        let mut src = WICConvertBitmapSource(&GUID_WICPixelFormat32bppPBGRA, &kaynak_kare)
            .map_err(wic("Görsel pikselleri çevrilemedi"))?;
        if yeni != secilen_boy {
            let olcek = fabrika.CreateBitmapScaler().map_err(wic("Görsel ölçeklenemedi"))?;
            olcek
                .Initialize(&src, yeni.0, yeni.1, WICBitmapInterpolationModeHighQualityCubic)
                .map_err(wic("Görsel ölçeklenemedi"))?;
            src = olcek.cast().map_err(wic("Görsel ölçeklenemedi"))?;
        }
        src.CopyPixels(std::ptr::null(), t.en * 4, &mut t.px).map_err(wic("Görsel verisi okunamadı (dosya bozuk olabilir)"))?;
        Ok(Sonuc { bayt: tuvali_kodla(&fabrika, t, uzanti)?, eski, yeni })
    }
}

fn boyut(k: &IWICBitmapFrameDecode) -> Result<(u32, u32), String> {
    let (mut en, mut boy) = (0, 0);
    unsafe { k.GetSize(&mut en, &mut boy) }.map_err(wic("Görsel boyutu okunamadı"))?;
    if en == 0 || boy == 0 {
        return Err("Görsel boyutu geçersiz.".into());
    }
    Ok((en, boy))
}

/// Simgenin bildirilen boyutu en buyuk karedir; olceklemede hedefe yeten en kucuk kare kullanilir.
/// Esit boyutta renk derinligi yuksek olan secilir.
fn simge_karesi(
    cozucu: &IWICBitmapDecoder,
    bas: &[u8],
    genislik: Option<u32>,
) -> Result<(IWICBitmapFrameDecode, (u32, u32), (u32, u32)), String> {
    let mut kareler = Vec::new();
    for i in 0..unsafe { cozucu.GetFrameCount() }.unwrap_or(0) {
        let Ok(k) = (unsafe { cozucu.GetFrame(i) }) else { continue };
        let Ok(b) = boyut(&k) else { continue };
        let derinlik = u16_oku(bas, 6 + 16 * i as usize + 6).unwrap_or(0);
        kareler.push((b, derinlik, k));
    }
    let buyuk = kareler.iter().map(|k| (k.0, k.1)).max().ok_or("Simgede okunur kare yok.")?;
    let secilen = genislik
        .and_then(|g| kareler.iter().filter(|k| k.0 .0 >= g).map(|k| k.0).min())
        .unwrap_or(buyuk.0);
    let k = kareler
        .into_iter()
        .filter(|k| k.0 == secilen)
        .max_by_key(|k| k.1)
        .ok_or("Simgede okunur kare yok.")?;
    Ok((k.2, buyuk.0, secilen))
}

fn u16_oku(b: &[u8], i: usize) -> Option<u16> {
    Some(u16::from_le_bytes([*b.get(i)?, *b.get(i + 1)?]))
}

/// GIF basligindan (ekran boyutu, on carpimli zemin rengi, ilk karenin konumu).
#[allow(clippy::type_complexity)]
fn gif_ekrani(b: &[u8]) -> Option<((u32, u32), [u8; 4], (u32, u32))> {
    let (en, boy) = (u16_oku(b, 6)?, u16_oku(b, 8)?);
    if en == 0 || boy == 0 {
        return None;
    }
    let bayrak = *b.get(10)?;
    let mut i = 13;
    let mut zemin = [0; 4];
    if bayrak & 0x80 != 0 {
        let p = 13 + 3 * usize::from(*b.get(11)?);
        let son = 13 + 3 * (2usize << (bayrak & 7));
        if p < son {
            zemin = [*b.get(p + 2)?, *b.get(p + 1)?, *b.get(p)?, 255];
        }
        i = son;
    }
    // Ilk goruntu blogundan onceki uzantilar atlanir.
    while *b.get(i)? == 0x21 {
        // Zemin rengi saydam renkse kenar da saydamdir.
        if *b.get(i + 1)? == 0xf9 && b.get(i + 3)? & 1 != 0 && b.get(i + 6)? == b.get(11)? {
            zemin = [0; 4];
        }
        i += 2;
        loop {
            let n = usize::from(*b.get(i)?);
            i += n + 1;
            if n == 0 {
                break;
            }
        }
    }
    if *b.get(i)? != 0x2c {
        return None;
    }
    let konum = (u16_oku(b, i + 1)?, u16_oku(b, i + 3)?);
    Some(((en.into(), boy.into()), zemin, (konum.0.into(), konum.1.into())))
}

/// Ekrandan kucuk ilk kareyi zemin rengiyle dolu tam ekrana yerlestirir.
fn gif_yerlestir(
    kare: &IWICBitmapSource,
    kb: (u32, u32),
    ekran: (u32, u32),
    zemin: [u8; 4],
    konum: (u32, u32),
) -> Result<Tuval, String> {
    let mut t = Tuval::yeni(ekran.0, ekran.1)?;
    let mut k = Tuval::yeni(kb.0, kb.1)?;
    unsafe {
        WICConvertBitmapSource(&GUID_WICPixelFormat32bppPBGRA, kare)
            .and_then(|s| s.CopyPixels(std::ptr::null(), k.en * 4, &mut k.px))
    }
    .map_err(wic("Görsel verisi okunamadı (dosya bozuk olabilir)"))?;
    t.px.chunks_exact_mut(4).for_each(|p| p.copy_from_slice(&zemin));
    for y in 0..k.boy.min(t.boy.saturating_sub(konum.1)) {
        for x in 0..k.en.min(t.en.saturating_sub(konum.0)) {
            let s = (y as usize * k.en as usize + x as usize) * 4;
            // GIF saydamligi ya tam ya hic.
            if k.px[s + 3] != 0 {
                let d = ((y + konum.1) as usize * t.en as usize + (x + konum.0) as usize) * 4;
                t.px[d..d + 4].copy_from_slice(&k.px[s..s + 4]);
            }
        }
    }
    Ok(t)
}

fn tuval_kaynagi(f: &IWICImagingFactory, t: &Tuval, bicim: &GUID) -> Result<IWICBitmapSource, String> {
    unsafe { f.CreateBitmapFromMemory(t.en, t.boy, bicim, t.en * 4, &t.px) }
        .and_then(|b| b.cast())
        .map_err(wic("Görsel belleğe alınamadı"))
}

/// BMP ve GIF ciktisi saydamlik tasimaz: rengin kendisi kalir, tam saydam piksel siyah olur.
fn saydamligi_at(t: &mut Tuval) {
    for p in t.px.chunks_exact_mut(4).filter(|p| !matches!(p[3], 0 | 255)) {
        let a = u32::from(p[3]);
        p[..3].iter_mut().for_each(|c| *c = ((u32::from(*c) * 255 + a / 2) / a).min(255) as u8);
    }
}

fn tuvali_kodla(f: &IWICImagingFactory, mut t: Tuval, uzanti: &str) -> Result<Vec<u8>, String> {
    let boy = (t.en, t.boy);
    let ne = "Görsel kaydedilemedi";
    match uzanti {
        "jpg" => {
            // Beyaz zemin: on carpimli renge kalan saydamlik kadar beyaz eklenir.
            for p in t.px.chunks_exact_mut(4) {
                let k = 255 - p[3];
                p[..3].iter_mut().for_each(|c| *c = c.saturating_add(k));
            }
            let s = tuval_kaynagi(f, &t, &GUID_WICPixelFormat32bppBGR)?;
            drop(t);
            kodla(f, &GUID_ContainerFormatJpeg, &s, boy, (96.0, 96.0), None, &[])
        }
        "bmp" => {
            saydamligi_at(&mut t);
            let s = tuval_kaynagi(f, &t, &GUID_WICPixelFormat32bppBGR)?;
            drop(t);
            kodla(f, &GUID_ContainerFormatBmp, &s, boy, (96.0, 96.0), None, &[])
        }
        "gif" => {
            saydamligi_at(&mut t);
            let s = tuval_kaynagi(f, &t, &GUID_WICPixelFormat32bppBGR)?;
            drop(t);
            let (s, palet) = unsafe {
                let palet = f.CreatePalette().map_err(wic(ne))?;
                palet.InitializeFromBitmap(&s, 256, false).map_err(wic(ne))?;
                let c = f.CreateFormatConverter().map_err(wic(ne))?;
                c.Initialize(
                    &s,
                    &GUID_WICPixelFormat8bppIndexed,
                    WICBitmapDitherTypeErrorDiffusion,
                    &palet,
                    0.0,
                    WICBitmapPaletteTypeCustom,
                )
                .map_err(wic(ne))?;
                (c.cast::<IWICBitmapSource>().map_err(wic(ne))?, palet)
            };
            kodla(f, &GUID_ContainerFormatGif, &s, boy, (96.0, 96.0), Some(&palet), &[])
        }
        _ => {
            let s = tuval_kaynagi(f, &t, &GUID_WICPixelFormat32bppPBGRA)?;
            drop(t);
            let s = unsafe { WICConvertBitmapSource(&GUID_WICPixelFormat32bppBGRA, &s) }.map_err(wic(ne))?;
            kodla(f, &GUID_ContainerFormatPng, &s, boy, (96.0, 96.0), None, &[])
        }
    }
}

fn png_dogrudan(f: &IWICImagingFactory, kare: &IWICBitmapFrameDecode, boy: (u32, u32)) -> Result<Vec<u8>, String> {
    unsafe {
        let mut dpi = (96.0, 96.0);
        let _ = kare.GetResolution(&mut dpi.0, &mut dpi.1);
        // Paletsiz bicimde CopyPalette hata doner; o zaman palet yoktur.
        let palet = f.CreatePalette().ok().filter(|p| kare.CopyPalette(p).is_ok());
        let mut adet = 0;
        let mut profiller = Vec::new();
        if kare.GetColorContexts(&mut [], &mut adet).is_ok() && (1..=8).contains(&adet) {
            if let Some(dolu) = (0..adet).map(|_| f.CreateColorContext().ok().map(Some)).collect::<Option<Vec<_>>>() {
                profiller = dolu;
                if kare.GetColorContexts(&mut profiller, &mut adet).is_err() {
                    profiller.clear();
                }
            }
        }
        // CMYK profili RGB PNG'ye uymaz; yalniz RGB/gri kaynagin profili tasinir.
        if kare.GetPixelFormat().is_ok_and(|b| {
            [
                GUID_WICPixelFormat32bppCMYK,
                GUID_WICPixelFormat64bppCMYK,
                GUID_WICPixelFormat40bppCMYKAlpha,
                GUID_WICPixelFormat80bppCMYKAlpha,
            ]
            .contains(&b)
        }) {
            profiller.clear();
        }
        let s: IWICBitmapSource = kare.cast().map_err(wic("Görsel okunamadı"))?;
        kodla(f, &GUID_ContainerFormatPng, &s, boy, dpi, palet.as_ref(), &profiller)
    }
}

fn kodla(
    f: &IWICImagingFactory,
    bicim: &GUID,
    kaynak: &IWICBitmapSource,
    boy: (u32, u32),
    dpi: (f64, f64),
    palet: Option<&IWICPalette>,
    profiller: &[Option<IWICColorContext>],
) -> Result<Vec<u8>, String> {
    let akis = unsafe { SHCreateMemStream(None) }.ok_or("Bellek akışı açılamadı.")?;
    let yaz = || -> windows::core::Result<()> {
        unsafe {
            let kod = f.CreateEncoder(bicim, std::ptr::null())?;
            kod.Initialize(&akis, WICBitmapEncoderNoCache)?;
            let (mut kare, mut ayar): (Option<IWICBitmapFrameEncode>, Option<IPropertyBag2>) = (None, None);
            kod.CreateNewFrame(&mut kare, &mut ayar)?;
            let kare = kare.ok_or_else(windows::core::Error::empty)?;
            if let (true, Some(a)) = (*bicim == GUID_ContainerFormatJpeg, &ayar) {
                let ad = PROPBAG2 { pstrName: PWSTR(w!("ImageQuality").0 as *mut _), ..Default::default() };
                a.Write(1, &ad, &VARIANT::from(JPEG_KALITE))?;
            }
            kare.Initialize(ayar.as_ref())?;
            kare.SetSize(boy.0, boy.1)?;
            kare.SetResolution(dpi.0, dpi.1)?;
            // Kodlayici destekledigi en yakin bicimi geri yazar.
            let kaynak_bicimi = kaynak.GetPixelFormat()?;
            let mut hedef_bicim = kaynak_bicimi;
            kare.SetPixelFormat(&mut hedef_bicim)?;
            if let Some(p) = palet {
                let paletli = [
                    GUID_WICPixelFormat1bppIndexed,
                    GUID_WICPixelFormat2bppIndexed,
                    GUID_WICPixelFormat4bppIndexed,
                    GUID_WICPixelFormat8bppIndexed,
                ]
                .contains(&hedef_bicim);
                if paletli {
                    kare.SetPalette(p)?;
                }
            }
            if !profiller.is_empty() {
                // Profil yazilamazsa gorsel yine kaydedilir.
                let _ = kare.SetColorContexts(profiller);
            }
            if hedef_bicim == kaynak_bicimi {
                kare.WriteSource(kaynak, std::ptr::null())?;
            } else {
                kare.WriteSource(&WICConvertBitmapSource(&hedef_bicim, kaynak)?, std::ptr::null())?;
            }
            kare.Commit()?;
            kod.Commit()
        }
    };
    yaz().map_err(wic("Görsel kaydedilemedi"))?;
    akis_oku(&akis).map_err(wic("Görsel bellekten okunamadı"))
}

fn akis_oku(akis: &IStream) -> windows::core::Result<Vec<u8>> {
    unsafe {
        let mut st = STATSTG::default();
        akis.Stat(&mut st, STATFLAG_NONAME)?;
        akis.Seek(0, STREAM_SEEK_SET, None)?;
        let mut v = vec![0u8; st.cbSize as usize];
        let mut dolu = 0;
        while dolu < v.len() {
            let n = (v.len() - dolu).min(1 << 30) as u32;
            let mut okunan = 0;
            akis.Read(v[dolu..].as_mut_ptr() as *mut _, n, Some(&mut okunan)).ok()?;
            if okunan == 0 {
                break;
            }
            dolu += okunan as usize;
        }
        v.truncate(dolu);
        Ok(v)
    }
}

/// EMF, yerlestirilebilir WMF ve duz WMF imzalari.
fn cizim_mi(b: &[u8]) -> bool {
    (b.starts_with(&[1, 0, 0, 0]) && b.get(40..44) == Some(b" EMF"))
        || b.starts_with(&[0xd7, 0xcd, 0xc6, 0x9a])
        || b.starts_with(&[1, 0, 9, 0])
}

struct Gdi {
    jeton: usize,
    resim: *mut GpImage,
    hedef: *mut GpBitmap,
    cizer: *mut GpGraphics,
}

impl Drop for Gdi {
    fn drop(&mut self) {
        unsafe {
            if !self.cizer.is_null() {
                GdipDeleteGraphics(self.cizer);
            }
            if !self.hedef.is_null() {
                GdipDisposeImage(self.hedef as *mut GpImage);
            }
            if !self.resim.is_null() {
                GdipDisposeImage(self.resim);
            }
            GdiplusShutdown(self.jeton);
        }
    }
}

/// Vektor cizimi dogrudan hedef boyutta boyar; (asil boyut, tuval) doner.
fn cizim_boya(kaynak: &Path, genislik: Option<u32>) -> Result<((u32, u32), Option<Tuval>), String> {
    let tamam = |s: Status| if s.0 == 0 { Ok(()) } else { Err(format!("Çizim dosyası açılamadı (GDI+ {}).", s.0)) };
    unsafe {
        let mut jeton = 0;
        let giris = GdiplusStartupInput { GdiplusVersion: 1, ..Default::default() };
        tamam(GdiplusStartup(&mut jeton, &giris, std::ptr::null_mut()))?;
        // Tuval, ona isaret eden GDI+ nesnelerinden sonra dusmeli: once o tanimlanir.
        let mut t;
        let mut g =
            Gdi { jeton, resim: std::ptr::null_mut(), hedef: std::ptr::null_mut(), cizer: std::ptr::null_mut() };
        tamam(GdipLoadImageFromFile(&genis(kaynak), &mut g.resim))?;
        let (mut en, mut boy) = (0, 0);
        tamam(GdipGetImageWidth(g.resim, &mut en))?;
        tamam(GdipGetImageHeight(g.resim, &mut boy))?;
        if en == 0 || boy == 0 {
            return Err("Görsel boyutu geçersiz.".into());
        }
        if zaten_kucuk(en, genislik) {
            return Ok(((en, boy), None));
        }
        let yeni = yeni_boyut(en, boy, genislik);
        t = Tuval::yeni(yeni.0, yeni.1)?;
        let (w, h) = (yeni.0 as i32, yeni.1 as i32);
        tamam(GdipCreateBitmapFromScan0(w, h, w * 4, PARGB, Some(t.px.as_mut_ptr() as *const u8), &mut g.hedef))?;
        tamam(GdipGetImageGraphicsContext(g.hedef as *mut GpImage, &mut g.cizer))?;
        if genislik.is_some() {
            tamam(GdipSetSmoothingMode(g.cizer, SmoothingModeHighQuality))?;
            tamam(GdipSetPixelOffsetMode(g.cizer, PixelOffsetModeHighQuality))?;
        }
        tamam(GdipDrawImageRectI(g.cizer, g.resim, 0, 0, w, h))?;
        drop(g);
        Ok(((en, boy), Some(t)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn yukseklik_oranli_ve_cift_yuvarlanir() {
        assert_eq!(yeni_boyut(4000, 3000, Some(1280)), (1280, 960));
        assert_eq!(yeni_boyut(101, 61, Some(150)), (150, 91));
        // 2.5 -> 2, 3.5 -> 4 (Math.Round davranisi)
        assert_eq!(yeni_boyut(4, 5, Some(2)), (2, 2));
        assert_eq!(yeni_boyut(4, 7, Some(2)), (2, 4));
        assert_eq!(yeni_boyut(5000, 1, Some(10)), (10, 1));
        assert_eq!(yeni_boyut(7, 9, None), (7, 9));
    }

    #[test]
    fn asiri_buyuk_tuval_reddedilir() {
        assert!(Tuval::yeni(16384, u32::MAX).is_err());
        assert!(Tuval::yeni(0, 5).is_err());
    }

    #[test]
    fn gif_basligi_kesikse_panik_olmaz() {
        // 30x20 ekran, 2 renk, zemin mavi, grafik uzantisi, (5,4) konumlu kare.
        let mut b = b"GIF89a\x1e\0\x14\0\x80\0\0\0\0\xff\xff\0\0".to_vec();
        b.extend(b"\x21\xf9\x04\x01\0\0\x01\0\x2c\x05\0\x04\0\x0a\0\x08\0\0");
        assert_eq!(gif_ekrani(&b), Some(((30, 20), [255, 0, 0, 255], (5, 4))));
        let mut saydam = b.clone();
        saydam[25] = 0;
        assert_eq!(gif_ekrani(&saydam), Some(((30, 20), [0; 4], (5, 4))));
        for n in 0..32 {
            assert_eq!(gif_ekrani(&b[..n]), None, "{n}");
        }
    }

    #[test]
    fn cizim_imzalari_taninir() {
        let mut emf = vec![1, 0, 0, 0];
        emf.resize(40, 0);
        assert!(!cizim_mi(&emf));
        emf.extend(b" EMF");
        assert!(cizim_mi(&emf));
        assert!(cizim_mi(&[0xd7, 0xcd, 0xc6, 0x9a, 0]));
        assert!(!cizim_mi(b"\x89PNG\r\n"));
    }

    /// `AJAN_GORSEL=<yol> cargo test -p ajan --bin ajan gorsel_suresi -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn gorsel_suresi() {
        let yol = std::env::var_os("AJAN_GORSEL").expect("AJAN_GORSEL");
        for i in 0..3 {
            let t = std::time::Instant::now();
            let s = donustur(Path::new(&yol), "jpg", Some(1280)).unwrap();
            println!("yeni gorsel {}: {:.0} ms {:?}", i + 1, t.elapsed().as_secs_f64() * 1000.0, s.yeni);
        }
    }
}
