//! IDispatch gec baglama: adla cagir, sonucu duz bir `Deger` olarak al. Tip kitapligi yok.

use std::ffi::c_void;
use std::mem::ManuallyDrop;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::core::{Interface, IUnknown, BSTR, GUID, HRESULT, HSTRING, PCWSTR, VARIANT};
use windows::Win32::System::Com::{
    CLSIDFromProgID, CoCreateInstance, CoInitializeEx, CoUninitialize, IDispatch, CLSCTX_LOCAL_SERVER, COINIT_MULTITHREADED,
    DISPATCH_FLAGS, DISPATCH_METHOD, DISPATCH_PROPERTYGET, DISPATCH_PROPERTYPUT, DISPPARAMS, EXCEPINFO, SAFEARRAY,
};
use windows::Win32::System::Ole::{
    GetActiveObject, SafeArrayAccessData, SafeArrayGetDim, SafeArrayGetLBound, SafeArrayGetUBound, SafeArrayGetVartype, SafeArrayUnaccessData,
};

const MESGUL: [HRESULT; 2] = [HRESULT(0x8001_0001_u32 as i32), HRESULT(0x8001_010A_u32 as i32)];
/// RPC sunucusu yok, cagri basarisiz, baglanti koptu.
const KOPTU: [HRESULT; 4] = [
    HRESULT(0x8007_06BA_u32 as i32),
    HRESULT(0x8007_06BE_u32 as i32),
    HRESULT(0x8001_0108_u32 as i32),
    HRESULT(0x8001_0007_u32 as i32),
];
const MESGUL_SURE: Duration = Duration::from_secs(30);
const MESGUL_ARA: Duration = Duration::from_millis(200);

const VT_I2: u16 = 2;
const VT_I4: u16 = 3;
const VT_R4: u16 = 4;
const VT_R8: u16 = 5;
const VT_BSTR: u16 = 8;
const VT_DISPATCH: u16 = 9;
const VT_BOOL: u16 = 11;
const VT_VARIANT: u16 = 12;
const VT_UNKNOWN: u16 = 13;
const VT_ARRAY: u16 = 0x2000;
const VT_BYREF: u16 = 0x4000;

/// VARIANT'in bellek duzeni; `windows` paketi ham alanlari disari acmiyor.
#[repr(C)]
#[derive(Clone, Copy)]
struct Ham {
    vt: u16,
    bos: [u16; 3],
    veri: [u64; 2],
}
const _: () = assert!(std::mem::size_of::<Ham>() == std::mem::size_of::<VARIANT>());

/// Sahipligi VARIANT'a gecer; Drop'taki VariantClear birakir.
fn ham(vt: u16, veri: u64) -> VARIANT {
    // Guvenli: Ham ile VARIANT ayni duzende, vt/veri cifti gecerli.
    unsafe { std::mem::transmute(Ham { vt, bos: [0; 3], veri: [veri, 0] }) }
}

/// MTA'da acilan COM; is parcacigi bitince kapanir.
pub(super) struct Com;

impl Com {
    pub(super) fn ac() -> Result<Self, String> {
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.ok().map_err(|e| format!("COM açılamadı: {e}"))?;
        Ok(Self)
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        unsafe { CoUninitialize() };
    }
}

#[derive(Clone)]
pub(super) struct Nesne(IDispatch);

pub(super) enum Arg<'a> {
    M(bool),
    T(i32),
    S(f64),
    Y(&'a str),
    #[cfg(test)]
    N(&'a Nesne),
    /// Bos nesne isaretcisi (SelectData, Callout).
    Yok,
    /// VT_EMPTY (istege bagli diziler).
    Bos,
    /// Cikis parametresi.
    Cikis(&'a mut f64),
    CikisT(&'a mut i32),
    CikisM(&'a mut i16),
    CikisY(&'a mut BSTR),
}

impl Arg<'_> {
    fn varyant(self) -> VARIANT {
        match self {
            Arg::M(b) => b.into(),
            Arg::T(t) => t.into(),
            Arg::S(d) => d.into(),
            Arg::Y(y) => y.into(),
            #[cfg(test)]
            Arg::N(n) => ham(VT_DISPATCH, n.0.clone().into_raw() as u64),
            Arg::Yok => ham(VT_DISPATCH, 0),
            Arg::Bos => VARIANT::default(),
            Arg::Cikis(d) => ham(VT_BYREF | VT_R8, d as *mut f64 as u64),
            Arg::CikisT(t) => ham(VT_BYREF | VT_I4, t as *mut i32 as u64),
            Arg::CikisM(b) => ham(VT_BYREF | VT_BOOL, b as *mut i16 as u64),
            Arg::CikisY(y) => ham(VT_BYREF | VT_BSTR, y as *mut BSTR as u64),
        }
    }
}

pub(super) enum Deger {
    Bos,
    Mantik(bool),
    Sayi(f64),
    Metin(String),
    Nesne(Nesne),
    Dizi(Vec<Deger>),
}

/// `veri` VT turundeki degeri tasiyan 8 bayt; sahiplik cagirandadir, nesne ve metin kopyalanir.
unsafe fn coz(vt: u16, veri: u64) -> Deger {
    match vt {
        VT_I2 => Deger::Sayi(f64::from(veri as i16)),
        VT_I4 => Deger::Sayi(f64::from(veri as i32)),
        VT_R4 => Deger::Sayi(f64::from(f32::from_bits(veri as u32))),
        VT_R8 => Deger::Sayi(f64::from_bits(veri)),
        VT_BOOL => Deger::Mantik(veri as u16 != 0),
        VT_BSTR => Deger::Metin(ManuallyDrop::new(BSTR::from_raw(veri as *const u16)).to_string()),
        VT_DISPATCH | VT_UNKNOWN if veri != 0 => {
            let isaretci = veri as *mut c_void;
            match IUnknown::from_raw_borrowed(&isaretci).and_then(|u| u.cast::<IDispatch>().ok()) {
                Some(d) => Deger::Nesne(Nesne(d)),
                None => Deger::Bos,
            }
        }
        vt if vt & VT_ARRAY != 0 && veri != 0 => dizi_coz(veri as *const SAFEARRAY).map_or(Deger::Bos, Deger::Dizi),
        _ => Deger::Bos,
    }
}

unsafe fn dizi_coz(d: *const SAFEARRAY) -> Option<Vec<Deger>> {
    if SafeArrayGetDim(d) != 1 {
        return None;
    }
    let (alt, ust) = (SafeArrayGetLBound(d, 1).ok()?, SafeArrayGetUBound(d, 1).ok()?);
    let adet = (i64::from(ust) - i64::from(alt) + 1).max(0) as usize;
    let vt = SafeArrayGetVartype(d).ok()?.0;
    let boy = match vt {
        VT_I2 | VT_BOOL => 2,
        VT_I4 | VT_R4 => 4,
        VT_R8 => 8,
        VT_BSTR | VT_DISPATCH | VT_UNKNOWN => std::mem::size_of::<*const c_void>(),
        VT_VARIANT => std::mem::size_of::<Ham>(),
        _ => return None,
    };
    let mut veri: *mut c_void = std::ptr::null_mut();
    SafeArrayAccessData(d, &mut veri).ok()?;
    let o = (0..adet)
        .map(|i| {
            let oge = veri.cast::<u8>().add(i * boy);
            if vt == VT_VARIANT {
                let h = oge.cast::<Ham>().read_unaligned();
                return coz(h.vt, h.veri[0]);
            }
            let mut m = 0u64;
            std::ptr::copy_nonoverlapping(oge, (&mut m as *mut u64).cast(), boy);
            coz(vt, m)
        })
        .collect();
    let _ = SafeArrayUnaccessData(d);
    Some(o)
}

impl Nesne {
    /// Calisan SolidWorks'e baglanir; yoksa None.
    pub(super) fn etkin(progid: &str) -> Result<Option<Self>, String> {
        let clsid = sinif(progid)?;
        let mut u: Option<IUnknown> = None;
        let acik = unsafe { GetActiveObject(&clsid, None, &mut u) }.is_ok();
        Ok(u.filter(|_| acik).and_then(|u| u.cast().ok()).map(Self))
    }

    pub(super) fn baslat(progid: &str) -> Result<Self, String> {
        let clsid = sinif(progid)?;
        tekrarla(|| unsafe { CoCreateInstance::<_, IDispatch>(&clsid, None, CLSCTX_LOCAL_SERVER) })
            .map(Self)
            .map_err(|e| format!("SolidWorks başlatılamadı: {}", e.message()))
    }

    fn isle(&self, ad: &str, bayrak: DISPATCH_FLAGS, args: Vec<Arg>) -> Result<Deger, String> {
        let hata = |e: windows::core::Error, ex: Option<String>| {
            if KOPTU.contains(&e.code()) {
                "SolidWorks kapandı ya da bağlantı koptu.".to_string()
            } else if MESGUL.contains(&e.code()) {
                "SolidWorks meşgul: açık bir komut ya da iletişim penceresi varsa kapatıp yeniden dene.".to_string()
            } else {
                format!("SolidWorks {ad} çağrısı başarısız: {}", ex.unwrap_or_else(|| e.message()))
            }
        };
        let genis = HSTRING::from(ad);
        let adlar = PCWSTR(genis.as_ptr());
        let mut no = 0;
        tekrarla(|| unsafe { self.0.GetIDsOfNames(&GUID::zeroed(), &adlar, 1, 0, &mut no) }).map_err(|e| hata(e, None))?;

        // COM argumanlari ters sirada ister.
        let mut v: Vec<VARIANT> = args.into_iter().rev().map(Arg::varyant).collect();
        let mut koy = -3; // DISPID_PROPERTYPUT
        let koyma = bayrak == DISPATCH_PROPERTYPUT;
        let p = DISPPARAMS {
            rgvarg: v.as_mut_ptr(),
            rgdispidNamedArgs: if koyma { &mut koy } else { std::ptr::null_mut() },
            cArgs: v.len() as u32,
            cNamedArgs: u32::from(koyma),
        };
        let mut aciklama = None;
        let sonuc = tekrarla(|| {
            let (mut r, mut ex) = (VARIANT::default(), EXCEPINFO::default());
            let s = unsafe {
                self.0.Invoke(no, &GUID::zeroed(), 0, bayrak, &p, (!koyma).then_some(&mut r as *mut _), Some(&mut ex), None)
            };
            // Metinlerin sahipligi bizde.
            let _ = (ManuallyDrop::into_inner(ex.bstrSource), ManuallyDrop::into_inner(ex.bstrHelpFile));
            let m = ManuallyDrop::into_inner(ex.bstrDescription).to_string();
            aciklama = (!m.trim().is_empty()).then(|| m.trim().to_string());
            s.map(|()| r)
        });
        let r = sonuc.map_err(|e| hata(e, aciklama))?;
        // Guvenli: r bu kapsamda yasiyor, coz kopya alir.
        let h = unsafe { *(&r as *const VARIANT).cast::<Ham>() };
        Ok(unsafe { coz(h.vt, h.veri[0]) })
    }

    pub(super) fn cagir(&self, ad: &str, args: Vec<Arg>) -> Result<Deger, String> {
        self.isle(ad, DISPATCH_METHOD | DISPATCH_PROPERTYGET, args)
    }

    pub(super) fn ata(&self, ad: &str, d: Arg) -> Result<(), String> {
        self.isle(ad, DISPATCH_PROPERTYPUT, vec![d]).map(drop)
    }

    /// Bos donen nesne None.
    pub(super) fn nesne_varsa(&self, ad: &str, args: Vec<Arg>) -> Result<Option<Nesne>, String> {
        Ok(match self.cagir(ad, args)? {
            Deger::Nesne(n) => Some(n),
            _ => None,
        })
    }

    pub(super) fn nesne(&self, ad: &str, args: Vec<Arg>) -> Result<Nesne, String> {
        self.nesne_varsa(ad, args)?.ok_or_else(|| format!("SolidWorks {ad} sonuç vermedi."))
    }

    pub(super) fn nesneler(&self, ad: &str, args: Vec<Arg>) -> Result<Vec<Nesne>, String> {
        Ok(match self.cagir(ad, args)? {
            Deger::Dizi(d) => d.into_iter().filter_map(|d| if let Deger::Nesne(n) = d { Some(n) } else { None }).collect(),
            _ => vec![],
        })
    }

    pub(super) fn sayilar(&self, ad: &str, args: Vec<Arg>) -> Result<Vec<f64>, String> {
        Ok(match self.cagir(ad, args)? {
            Deger::Dizi(d) => d.into_iter().filter_map(|d| if let Deger::Sayi(n) = d { Some(n) } else { None }).collect(),
            _ => vec![],
        })
    }

    pub(super) fn sayi(&self, ad: &str, args: Vec<Arg>) -> Result<f64, String> {
        match self.cagir(ad, args)? {
            Deger::Sayi(d) => Ok(d),
            _ => Err(format!("SolidWorks {ad} sayı vermedi.")),
        }
    }

    pub(super) fn mantik(&self, ad: &str, args: Vec<Arg>) -> Result<bool, String> {
        Ok(match self.cagir(ad, args)? {
            Deger::Mantik(b) => b,
            Deger::Sayi(d) => d != 0.0,
            _ => false,
        })
    }

    pub(super) fn metin(&self, ad: &str, args: Vec<Arg>) -> Result<String, String> {
        Ok(match self.cagir(ad, args)? {
            Deger::Metin(m) => m,
            _ => String::new(),
        })
    }
}

fn sinif(progid: &str) -> Result<GUID, String> {
    let genis = HSTRING::from(progid);
    unsafe { CLSIDFromProgID(&genis) }.map_err(|_| "Bu bilgisayarda SolidWorks kurulu görünmüyor.".to_string())
}

thread_local! {
    /// Isin birakildigini soyler; birakilan is SolidWorks'un bosalmasini bekleyip sonradan calismaz.
    static BIRAKILDI: std::cell::RefCell<Option<Arc<AtomicBool>>> = const { std::cell::RefCell::new(None) };
}

pub(super) fn birakma_bagla(dur: Arc<AtomicBool>) {
    BIRAKILDI.with(|b| *b.borrow_mut() = Some(dur));
}

fn birakildi() -> bool {
    BIRAKILDI.with(|b| b.borrow().as_ref().is_some_and(|d| d.load(Ordering::Relaxed)))
}

/// SolidWorks mesgulken cagri reddedilir; reddedilen cagri islenmemistir, yinelemek guvenli.
fn tekrarla<T>(mut f: impl FnMut() -> windows::core::Result<T>) -> windows::core::Result<T> {
    let bas = Instant::now();
    loop {
        match f() {
            Err(e) if MESGUL.contains(&e.code()) && bas.elapsed() < MESGUL_SURE && !birakildi() => std::thread::sleep(MESGUL_ARA),
            r => return r,
        }
    }
}

#[cfg(test)]
mod testler {
    use super::*;

    #[test]
    fn birakilan_is_mesgul_programi_beklemez() {
        birakma_bagla(Arc::new(AtomicBool::new(true)));
        let mut n = 0;
        let r: windows::core::Result<()> = tekrarla(|| {
            n += 1;
            Err(MESGUL[0].into())
        });
        assert!(r.is_err() && n == 1);
    }
}
