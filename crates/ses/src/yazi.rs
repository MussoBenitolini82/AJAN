//! Konusmayi yaziya cevirir: whisper.cpp (`ajan_ses.dll` / `libajan_ses.dylib` / `libajan_ses.so`).
//! Kutuphane yalniz duz C islevleri sunar (bkz. ses-dll/ajan_ses.c).
use crate::kayit::{gurultu_temizle, normalize_et};
use std::cell::RefCell;
use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
#[cfg(windows)]
use windows::core::{s, HSTRING};
#[cfg(windows)]
use windows::Win32::Foundation::{FreeLibrary, HMODULE};
#[cfg(windows)]
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_DEFAULT_DIRS, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR};

pub const MODEL: &str = "ggml-large-v3-turbo.bin";
const MODEL_YEDEK: &str = "ggml-large-v3-turbo-q5_0.bin";
#[cfg(windows)]
const DLL: &str = "ajan_ses.dll";
#[cfg(target_os = "macos")]
const DLL: &str = "libajan_ses.dylib";
#[cfg(all(not(windows), not(target_os = "macos")))]
const DLL: &str = "libajan_ses.so";
/// Bir parcanin metni en cok ~220 belirtectir; bu tampon ona boldur.
const CIKTI: usize = 8192;
const JETON: usize = 1024;
const HZ: usize = 16_000;
const CERCEVE: usize = HZ / 50;
/// Whisper sesi 30 sn'lik pencerelerle okur, pencereyi sozcuk ortasindan keser ve pencere basina en cok
/// ~220 belirtec yazar. Uzun ses bu yuzden once sessiz yerlerinden bu boyda parcalara bolunur.
const EN_UZUN_PARCA: usize = 24 * HZ;
/// Parca en erken buradan bolunur.
const EN_KISA_PARCA: usize = 12 * HZ;
/// Bolme noktasinda aranan sessizligin boyu (cerceve): 200 ms.
const BOLME_SESSIZ: usize = 10;

type Yukle = unsafe extern "C" fn(*const c_char, c_int) -> *mut c_void;
type Yaziya = unsafe extern "C" fn(*mut c_void, *const f32, c_int, c_int, *mut c_char, c_int) -> c_int;
type YaziyaIpucu = unsafe extern "C" fn(*mut c_void, *const f32, c_int, c_int, *const c_char, *mut c_char, c_int) -> c_int;
type YaziyaIptalli =
    unsafe extern "C" fn(*mut c_void, *const f32, c_int, c_int, *const c_char, *const u8, *mut c_char, c_int) -> c_int;
#[allow(clippy::type_complexity)]
type YaziyaOlculu = unsafe extern "C" fn(
    *mut c_void, *const f32, c_int, c_int, c_int, *const c_char, *const c_char, *const u8, *mut c_char, c_int, *mut Jeton, c_int, *mut c_int,
) -> c_int;
type Birak = unsafe extern "C" fn(*mut c_void);
/// GetProcAddress donusu.
#[cfg(windows)]
type Ham = unsafe extern "system" fn() -> isize;

/// `ajan_ses.c`deki `ajan_jeton`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
struct Jeton {
    son: c_int,
    p: f32,
}

/// Sesin nasil cozulecegi. Varsayilan, ses ayarindan onceki davranistir.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cozme {
    /// Isin sayisi; 1: isinsiz. Eski DLL'de hep 3.
    pub isin: u8,
    /// 100 Hz alti ugultu ve sessiz bolum yumusatma.
    pub gurultu: bool,
    /// Kisik sesi yukseltme.
    pub normalize: bool,
}
impl Default for Cozme {
    fn default() -> Self {
        Cozme { isin: 3, gurultu: false, normalize: true }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cevrilen {
    pub metin: String,
    /// Sozcukler ve guvenleri (0-1), modelin yazdigi sirayla. Eski DLL'de bos.
    pub sozler: Vec<(String, f32)>,
}

pub struct Yazici {
    model: PathBuf,
    #[cfg(windows)]
    dll: HMODULE,
    #[cfg(not(windows))]
    dll: *mut c_void,
    ctx: *mut c_void,
    yaziya: Yaziya,
    /// Eski DLL'de yok; o zaman `yaziya` kullanilir.
    ipucu: Option<YaziyaIpucu>,
    /// Eski DLL'de yok; o zaman iptal yalniz parcalar arasinda denetlenir.
    iptalli: Option<YaziyaIptalli>,
    /// Eski DLL'de yok; o zaman `yaziya` kullanilir.
    ders: Option<Yaziya>,
    /// Eski DLL'de yok; o zaman isin sayisi secilemez, guven bilinmez.
    olculu: Option<YaziyaOlculu>,
    birak: Birak,
    is: c_int,
}
// whisper baglami ayni anda tek is parcacigindan kullanilir; &mut self bunu saglar.
unsafe impl Send for Yazici {}

static ACIK: AtomicUsize = AtomicUsize::new(0);

/// Bu surecte su an yuklu model sayisi.
pub fn yuklu_sayisi() -> usize {
    ACIK.load(Ordering::SeqCst)
}

/// DLL programin yaninda, model `modeller` klasorunde (ya da AJAN_WHISPER_MODEL).
pub fn bul() -> Option<(PathBuf, PathBuf)> {
    bul_tercihli(None)
}

/// `bul`; `tercih` adli model dosyasi kuruluysa o secilir.
pub fn bul_tercihli(tercih: Option<&str>) -> Option<(PathBuf, PathBuf)> {
    let exe = std::env::current_exe().ok()?;
    let yer = exe.parent()?;
    let dll = [yer.join(DLL), yer.join("../../../kurulu").join(DLL)].into_iter().find(|p| p.exists())?;
    let elle = std::env::var_os("AJAN_WHISPER_MODEL").map(PathBuf::from).filter(|p| p.exists());
    let model = elle.or_else(|| model_sec(&model_klasorleri(yer), tercih))?;
    Some((dll, model))
}

fn model_klasorleri(yer: &Path) -> [PathBuf; 3] {
    [yer.join("modeller"), yer.join("../modeller"), yer.join("../../../modeller")]
}

fn model_sec(klasorler: &[PathBuf], tercih: Option<&str>) -> Option<PathBuf> {
    // Ayar dosyasindaki ad yalniz bu klasorlerden dosya secebilir.
    let tercih = tercih.filter(|t| !t.is_empty() && !t.contains(['/', '\\', ':']));
    tercih
        .into_iter()
        .chain([MODEL, MODEL_YEDEK])
        .find_map(|ad| klasorler.iter().map(|k| k.join(ad)).find(|p| p.is_file()))
}

/// Diskte bulunan konusma modellerinin dosya adlari.
pub fn kurulu_modeller() -> Vec<String> {
    let exe = std::env::current_exe().ok();
    exe.as_deref().and_then(Path::parent).map(|yer| modeller(&model_klasorleri(yer))).unwrap_or_default()
}

fn modeller(klasorler: &[PathBuf]) -> Vec<String> {
    // Daha kucugu konusma modeli degildir (or. sessizlik algilayici) ya da yarim inmistir.
    const EN_KUCUK: u64 = 50 << 20;
    let mut v: Vec<String> = klasorler
        .iter()
        .filter_map(|k| std::fs::read_dir(k).ok())
        .flatten()
        .flatten()
        .filter(|d| d.metadata().is_ok_and(|m| m.is_file() && m.len() >= EN_KUCUK))
        .filter_map(|d| d.file_name().into_string().ok())
        // ".en" modelleri Turkce bilmez.
        .filter(|a| a.starts_with("ggml-") && a.ends_with(".bin") && !a.contains(".en"))
        .collect();
    v.sort();
    v.dedup();
    v
}

#[cfg(not(windows))]
mod posix_dl {
    use std::ffi::{c_char, c_int, c_void};
    pub const RTLD_LAZY: c_int = 1;
    extern "C" {
        pub fn dlopen(filename: *const c_char, flag: c_int) -> *mut c_void;
        pub fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
        pub fn dlclose(handle: *mut c_void) -> c_int;
    }
}

impl Yazici {
    #[cfg(windows)]
    pub fn yukle(dll: &Path, model: &Path) -> Result<Self, String> {
        let yol = model.to_str().and_then(|s| CString::new(s).ok()).ok_or("model yolu gecersiz")?;
        let h = unsafe { LoadLibraryExW(&HSTRING::from(dll.as_os_str()), None, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_DEFAULT_DIRS) }
            .map_err(|e| format!("ses DLL'i yüklenemedi: {e}"))?;
        let al = |ad| unsafe { GetProcAddress(h, ad) };
        let (Some(y), Some(z), Some(b)) = (al(s!("ajan_yukle")), al(s!("ajan_yaziya")), al(s!("ajan_birak"))) else {
            let _ = unsafe { FreeLibrary(h) };
            return Err("ses DLL'i eksik".into());
        };
        let (yukle, yaziya, birak): (Yukle, Yaziya, Birak) = unsafe {
            (
                std::mem::transmute::<Ham, Yukle>(y),
                std::mem::transmute::<Ham, Yaziya>(z),
                std::mem::transmute::<Ham, Birak>(b),
            )
        };
        let ipucu = al(s!("ajan_yaziya_ipucu")).map(|f| unsafe { std::mem::transmute::<Ham, YaziyaIpucu>(f) });
        let iptalli = al(s!("ajan_yaziya_iptalli")).map(|f| unsafe { std::mem::transmute::<Ham, YaziyaIptalli>(f) });
        let ders = al(s!("ajan_yaziya_ders")).map(|f| unsafe { std::mem::transmute::<Ham, Yaziya>(f) });
        let olculu = al(s!("ajan_yaziya_olculu")).map(|f| unsafe { std::mem::transmute::<Ham, YaziyaOlculu>(f) });
        // Once GPU (CUDA) ile yuklemeyi dener; destek yoksa otomatik CPU'ya duser.
        let mut ctx = unsafe { yukle(yol.as_ptr(), 1) };
        if ctx.is_null() {
            ctx = unsafe { yukle(yol.as_ptr(), 0) };
        }
        if ctx.is_null() {
            let _ = unsafe { FreeLibrary(h) };
            return Err("ses modeli açılamadı".into());
        }
        let is = std::thread::available_parallelism().map_or(4, |n| n.get().clamp(2, 8)) as c_int;
        ACIK.fetch_add(1, Ordering::SeqCst);
        Ok(Yazici { model: model.to_path_buf(), dll: h, ctx, yaziya, ipucu, iptalli, ders, olculu, birak, is })
    }

    #[cfg(not(windows))]
    pub fn yukle(dll: &Path, model: &Path) -> Result<Self, String> {
        let dll_c = dll.to_str().and_then(|s| CString::new(s).ok()).ok_or("kutuphane yolu gecersiz")?;
        let yol = model.to_str().and_then(|s| CString::new(s).ok()).ok_or("model yolu gecersiz")?;
        let h = unsafe { posix_dl::dlopen(dll_c.as_ptr(), posix_dl::RTLD_LAZY) };
        if h.is_null() {
            return Err(format!("ses kutuphanesi yuklenemedi: {}", dll.display()));
        }
        let al = |ad: &[u8]| unsafe { posix_dl::dlsym(h, ad.as_ptr().cast()) };
        let (y, z, b) = (al(b"ajan_yukle\0"), al(b"ajan_yaziya\0"), al(b"ajan_birak\0"));
        if y.is_null() || z.is_null() || b.is_null() {
            unsafe { posix_dl::dlclose(h) };
            return Err("ses kutuphanesi sembolleri eksik".into());
        }
        let (yukle, yaziya, birak): (Yukle, Yaziya, Birak) = unsafe {
            (
                std::mem::transmute::<*mut c_void, Yukle>(y),
                std::mem::transmute::<*mut c_void, Yaziya>(z),
                std::mem::transmute::<*mut c_void, Birak>(b),
            )
        };
        let ip = al(b"ajan_yaziya_ipucu\0");
        let ipucu = (!ip.is_null()).then(|| unsafe { std::mem::transmute::<*mut c_void, YaziyaIpucu>(ip) });
        let ia = al(b"ajan_yaziya_iptalli\0");
        let iptalli = (!ia.is_null()).then(|| unsafe { std::mem::transmute::<*mut c_void, YaziyaIptalli>(ia) });
        let d = al(b"ajan_yaziya_ders\0");
        let ders = (!d.is_null()).then(|| unsafe { std::mem::transmute::<*mut c_void, Yaziya>(d) });
        let o = al(b"ajan_yaziya_olculu\0");
        let olculu = (!o.is_null()).then(|| unsafe { std::mem::transmute::<*mut c_void, YaziyaOlculu>(o) });
        // Once GPU (Metal) ile yuklemeyi dener; destek yoksa otomatik CPU'ya duser.
        let mut ctx = unsafe { yukle(yol.as_ptr(), 1) };
        if ctx.is_null() {
            ctx = unsafe { yukle(yol.as_ptr(), 0) };
        }
        if ctx.is_null() {
            unsafe { posix_dl::dlclose(h) };
            return Err("ses modeli acilamadi".into());
        }
        let is = std::thread::available_parallelism().map_or(4, |n| n.get().clamp(2, 8)) as c_int;
        ACIK.fetch_add(1, Ordering::SeqCst);
        Ok(Yazici { model: model.to_path_buf(), dll: h, ctx, yaziya, ipucu, iptalli, ders, olculu, birak, is })
    }

    pub fn model(&self) -> &Path {
        &self.model
    }

    /// Isin sayisi secilebilir ve guven olculur mu (yeni DLL)?
    pub fn olculur(&self) -> bool {
        self.olculu.is_some()
    }

    /// Sesi secilen ayarla cevirir. `ipucu` None ise model ipucsuz calisir; eski DLL'de varsayilan ipucu kalir.
    pub fn cevir(&mut self, ses: &[f32], c: &Cozme, ipucu: Option<&str>, iptal: &AtomicBool) -> Result<Cevrilen, String> {
        let temiz;
        let ses = if c.gurultu {
            let mut v = ses.to_vec();
            gurultu_temizle(&mut v);
            temiz = v;
            &temiz[..]
        } else {
            ses
        };
        match self.olculu {
            Some(f) => self.olculu_cevir(f, ses, c, c"tr", ipucu, iptal),
            None => self.eski_cevir(ses, c.normalize, ipucu, iptal).map(|metin| Cevrilen { metin, sozler: Vec::new() }),
        }
    }

    fn olculu_cevir(
        &mut self,
        f: YaziyaOlculu,
        ses: &[f32],
        c: &Cozme,
        dil: &CStr,
        ipucu: Option<&str>,
        iptal: &AtomicBool,
    ) -> Result<Cevrilen, String> {
        let ip = ipucu.and_then(ipucu_c);
        let ip = ip.as_ref().map_or(std::ptr::null(), |c| c.as_ptr());
        let jetonlar = RefCell::new(Vec::new());
        let mut sozler = Vec::new();
        let metin = parcala(
            ses,
            c.normalize,
            &mut |p, n, cikti, boy| {
                if iptal.load(Ordering::SeqCst) {
                    return -1;
                }
                let (mut j, mut adet) = (vec![Jeton::default(); JETON], 0);
                let r = unsafe {
                    let iptal = iptal.as_ptr().cast_const().cast();
                    f(self.ctx, p, n, self.is, c.isin.into(), dil.as_ptr(), ip, iptal, cikti, boy, j.as_mut_ptr(), JETON as c_int, &mut adet)
                };
                j.truncate(adet.max(0) as usize);
                jetonlar.replace(j);
                r
            },
            &mut |ham| sozler.extend(sozlere_ayir(ham, &jetonlar.borrow())),
        )?;
        Ok(Cevrilen { metin, sozler })
    }

    /// 16 kHz tek kanal ses. Bos metin: anlasilir konusma yok.
    pub fn yaziya(&mut self, ses: &[f32]) -> Result<String, String> {
        self.yaziya_ipucu(ses, None)
    }

    /// 16 kHz tek kanal ses ve istege bagli Whisper baslangic ipucu (`initial_prompt`).
    /// Eski DLL'de `ajan_yaziya_ipucu` yoksa `yaziya`ya duser.
    pub fn yaziya_ipucu(&mut self, ses: &[f32], ipucu: Option<&str>) -> Result<String, String> {
        self.yaziya_iptalli(ses, ipucu, &AtomicBool::new(false))
    }

    /// Ceviri surerken de yarida kesilebilir mi (yeni DLL)? Degilse `iptal` ancak parca bitince gorulur.
    pub fn yarida_kesilir(&self) -> bool {
        self.iptalli.is_some()
    }

    /// `yaziya_ipucu`; `iptal` true olunca en kisa surede hata ile doner.
    pub fn yaziya_iptalli(&mut self, ses: &[f32], ipucu: Option<&str>, iptal: &AtomicBool) -> Result<String, String> {
        self.eski_cevir(ses, true, ipucu, iptal)
    }

    fn eski_cevir(&mut self, ses: &[f32], normalize: bool, ipucu: Option<&str>, iptal: &AtomicBool) -> Result<String, String> {
        let ip = ipucu.and_then(ipucu_c);
        let ip = ip.as_ref().map_or(std::ptr::null(), |c| c.as_ptr());
        let (ctx, is) = (self.ctx, self.is);
        parcala(ses, normalize, &mut |p, n, c, boy| {
            if iptal.load(Ordering::SeqCst) {
                return -1;
            }
            // AtomicBool bellekte tek bayttir (0/1); DLL onu yalniz okur.
            match (self.iptalli, self.ipucu) {
                (Some(f), _) => unsafe { f(ctx, p, n, is, ip, iptal.as_ptr().cast_const().cast(), c, boy) },
                (None, Some(f)) => unsafe { f(ctx, p, n, is, ip, c, boy) },
                (None, None) => unsafe { (self.yaziya)(ctx, p, n, is, c, boy) },
            }
        }, &mut |_| {})
    }

    /// Ders/video sesi: dili sesten bulur, komut sozlugune yatkin degildir.
    pub fn ders_yaziya(&mut self, ses: &[f32], isin: u8) -> Result<String, String> {
        if let Some(f) = self.olculu {
            let c = Cozme { isin, ..Cozme::default() };
            return self.olculu_cevir(f, ses, &c, c"auto", None, &AtomicBool::new(false)).map(|c| c.metin);
        }
        let (f, ctx, is) = (self.ders.unwrap_or(self.yaziya), self.ctx, self.is);
        parcala(ses, true, &mut |p, n, c, boy| unsafe { f(ctx, p, n, is, c, boy) }, &mut |_| {})
    }
}

fn ipucu_c(s: &str) -> Option<CString> {
    let temiz = s.replace('\0', "");
    CString::new(temiz.trim()).ok().filter(|c| !c.is_empty())
}

/// Belirtecleri boslukla ayrilan sozcuklere toplar; sozcugun guveni en zayif belirtecininkidir. Noktalama
/// belirtecleri sayilmaz: dogru cumlede de nokta mi virgul mu belli olmaz.
fn sozlere_ayir(ham: &[u8], jetonlar: &[Jeton]) -> Vec<(String, f32)> {
    let mut v = Vec::new();
    if jetonlar.is_empty() {
        return v;
    }
    let mut bas = 0;
    for soz in ham.split(|b| b.is_ascii_whitespace()) {
        let son = bas + soz.len();
        let (mut j_bas, mut p) = (0, 1.0f32);
        for j in jetonlar {
            let j_son = (j.son.max(0) as usize).min(ham.len());
            let kesisim = ham.get(j_bas.max(bas)..j_son.min(son)).unwrap_or_default();
            if kesisim.iter().any(|b| b.is_ascii_alphanumeric() || *b >= 0x80) {
                p = p.min(j.p);
            }
            j_bas = j_son;
        }
        if soz.iter().any(|b| b.is_ascii_alphanumeric() || *b >= 0x80) {
            v.push((String::from_utf8_lossy(soz).into_owned(), p.clamp(0.0, 1.0)));
        }
        bas = son + 1;
    }
    v
}

/// Tek DLL cagrisi: (ses, ornek sayisi, cikti, sigar) -> yazilan bayt ya da eksi deger.
type Cagri<'a> = &'a mut dyn FnMut(*const f32, c_int, *mut c_char, c_int) -> c_int;

/// `kabul`: metne katilan her parcanin ham ciktisi.
fn parcala(ses: &[f32], normalize: bool, cagri: Cagri, kabul: &mut dyn FnMut(&[u8])) -> Result<String, String> {
    // 450 ms'den kisa tikirti/nefes klipleri Whisper'a gonderilmez (uydurma onlenir).
    if ses.len() < HZ * 45 / 100 {
        return Ok(String::new());
    }
    let mut ses = ses.to_vec();
    if normalize {
        normalize_et(&mut ses);
        ses_dengele(&mut ses);
    }
    let bolum = bolumler(&ses);
    // Bastan sona sessiz parca (basili tutarken dusunme arasi) cevrilmez: model ona metin uydurur.
    let esik = if bolum.len() > 1 { suren_duzey(&ses) * 0.03 } else { 0.0 };
    let mut metin = String::new();
    for b in bolum {
        let parca = &ses[b];
        if esik > 0.0 && en_yuksek_duzey(parca) < esik {
            continue;
        }
        // Sondaki kisa sessizlik modele cumlenin bittigini gosterir.
        let mut tampon = Vec::with_capacity(parca.len() + HZ / 2);
        tampon.extend_from_slice(parca);
        tampon.resize(parca.len() + HZ / 2, 0.0);
        let mut cikti = vec![0u8; CIKTI];
        // Parca en cok ~24 sn: c_int'e sigar.
        let mut dene = || cagri(tampon.as_ptr(), tampon.len() as c_int, cikti.as_mut_ptr().cast(), CIKTI as c_int);
        let mut r = dene();
        if r < 0 {
            // Gecici bellek darligi olabilir; ses saklanmadigindan burada bir kez daha denenir.
            r = dene();
        }
        if r < 0 {
            // Yarim metin komut diye calistirilmasin ama kaybolmasin da.
            return Err(match metin.is_empty() {
                true => "konuşma yazıya çevrilemedi".into(),
                false => format!("konuşmanın sonu yazıya çevrilemedi. Çevrilen kısım: {metin}"),
            });
        }
        cikti.truncate(r as usize);
        let t = temizle(&utf8_metin(&cikti));
        if !t.is_empty() {
            kabul(&cikti);
            if !metin.is_empty() {
                metin.push(' ');
            }
            metin.push_str(&t);
        }
    }
    Ok(metin)
}

/// Dolan tamponun sonunda yarim kalmis karakter varsa atar.
fn utf8_metin(b: &[u8]) -> String {
    let b = match std::str::from_utf8(b) {
        Err(e) if e.error_len().is_none() => &b[..e.valid_up_to()],
        _ => b,
    };
    String::from_utf8_lossy(b).into_owned()
}

fn duzeyler(ses: &[f32]) -> Vec<f32> {
    ses.chunks(CERCEVE).map(|c| (c.iter().map(|x| x * x).sum::<f32>() / c.len() as f32).sqrt()).collect()
}

fn en_yuksek_duzey(ses: &[f32]) -> f32 {
    duzeyler(ses).into_iter().fold(0.0, f32::max)
}

/// 100 ms suren en yuksek duzey: masaya vurma gibi tek darbe kisik konusmayi sessiz gostermesin.
fn suren_duzey(ses: &[f32]) -> f32 {
    duzeyler(ses).windows(HZ / 10 / CERCEVE).map(|p| p.iter().copied().fold(f32::MAX, f32::min)).fold(0.0, f32::max)
}

/// Uzun sesi sozcuk aralarindan boler. Parcalar bitisiktir: ornek ne kaybolur ne yinelenir.
fn bolumler(ses: &[f32]) -> Vec<Range<usize>> {
    let duzey = duzeyler(ses);
    let mut v = Vec::new();
    let mut bas = 0;
    while ses.len() - bas > EN_UZUN_PARCA {
        // Son parca tek sozcukten kisa kalmasin.
        let son = (bas + EN_UZUN_PARCA).min(ses.len() - 3 * HZ);
        let (ilk_c, son_c) = ((bas + EN_KISA_PARCA) / CERCEVE, son / CERCEVE);
        let en_sessiz = (ilk_c..son_c - BOLME_SESSIZ)
            .min_by(|&a, &b| {
                let t = |i: usize| duzey[i..i + BOLME_SESSIZ].iter().sum::<f32>();
                t(a).total_cmp(&t(b))
            })
            .unwrap_or(son_c - BOLME_SESSIZ);
        let kes = (en_sessiz + BOLME_SESSIZ / 2) * CERCEVE;
        v.push(bas..kes);
        bas = kes;
    }
    v.push(bas..ses.len());
    v
}
impl Drop for Yazici {
    fn drop(&mut self) {
        // Kutuphane bellekten atilmaz: OpenMP / Metal is parcaciklari kapanista hala onda calisir.
        unsafe { (self.birak)(self.ctx) };
        ACIK.fetch_sub(1, Ordering::SeqCst);
        let _ = self.dll;
    }
}

/// DC kaymasini kaldirir ve kisik sesi Whisper icin dengeler; cok dusuk gurultu tabanini sisirmez.
fn ses_dengele(ses: &mut [f32]) {
    if ses.is_empty() {
        return;
    }
    let mean = ses.iter().map(|&v| v as f64).sum::<f64>() / ses.len() as f64;
    let mut peak = 0.0f32;
    for x in ses.iter_mut() {
        *x = (*x as f64 - mean) as f32;
        let a = x.abs();
        if a > peak {
            peak = a;
        }
    }
    if peak > 0.002 && peak < 0.70 {
        let gain = (0.85 / peak).min(12.0);
        for x in ses.iter_mut() {
            *x = (*x * gain).clamp(-0.98, 0.98);
        }
    }
}

/// Sessizlikte modelin uydurdugu metin atilir; komutun icinde gecen benzer parca komutu dusurmez.
fn temizle(s: &str) -> String {
    let t = s.trim().trim_matches(|c: char| c == '"' || c.is_whitespace());
    if uydurma_mi(t) {
        return String::new();
    }
    tekrarsiz(t)
}

/// Metnin TAMAMI bilinen uydurma kaliplarindan mi olusuyor.
fn uydurma_mi(t: &str) -> bool {
    let k = kucuk(t);
    // Bos, "♪♪", " . ", tek harf ya da uzatilmis nefes ("ııı"). Rakam ("5") gecer.
    let mut im = k.chars().filter(|c| c.is_alphanumeric());
    match im.next() {
        None => return true,
        Some(c) if c.is_alphabetic() && im.all(|d| d == c) => return true,
        _ => {}
    }
    if k.starts_with('♪') || k.ends_with('♪') || !parantezsiz(&k).chars().any(char::is_alphanumeric) {
        return true;
    }
    // "Teşekkürler. İyi seyirler!" gibi arka arkaya kaliplar da uydurmadir.
    let mut parca = String::new();
    for w in k.split_whitespace() {
        parca.push(' ');
        parca.push_str(w);
        if w.ends_with(['.', ',', '!', '?', ';', ':', '…']) {
            if !uydurma_parca_mi(&parca) {
                return false;
            }
            parca.clear();
        }
    }
    parca.is_empty() || uydurma_parca_mi(&parca)
}

/// `[Müzik]`, `(alkış)` gibi ses aciklamalari cikmis metin.
fn parantezsiz(k: &str) -> String {
    let mut derinlik = 0usize;
    k.chars()
        .filter(|c| match c {
            '[' | '(' => {
                derinlik += 1;
                false
            }
            ']' | ')' => {
                derinlik = derinlik.saturating_sub(1);
                false
            }
            _ => derinlik == 0,
        })
        .collect()
}

fn uydurma_parca_mi(parca: &str) -> bool {
    const KALIP: &[&str] = &[
        "abone ol", "abone olun", "abone olmayı unutmayın", "kanalıma abone olun", "kanalımıza abone olun",
        "kanalıma abone olmayı unutmayın", "kanalımıza abone olmayı unutmayın",
        "beğenmeyi ve abone olmayı unutmayın", "videoyu beğenmeyi ve kanalıma abone olmayı unutmayın",
        "izlediğiniz için teşekkürler", "izlediğiniz için teşekkür ederim", "izlediğiniz için teşekkür ederiz",
        "izlediğiniz için çok teşekkür ederim", "beni izlediğiniz için teşekkür ederim",
        "bizi izlediğiniz için teşekkür ederiz", "videoyu izlediğiniz için teşekkür ederim",
        "dinlediğiniz için teşekkürler", "dinlediğiniz için teşekkür ederim", "teşekkürler", "çok teşekkürler",
        "teşekkür ederim", "teşekkür ederiz", "çok teşekkür ederim", "iyi seyirler", "görüşmek üzere",
        "bir sonraki videoda görüşmek üzere", "hoşça kalın", "hoşçakalın", "altyazı mk",
        "mm-hmm", "mm hmm", "hmm", "hm", "hı", "hı hı",
    ];
    let p = parca.trim_matches(|c: char| !c.is_alphanumeric());
    if p.chars().count() < 2 || KALIP.contains(&p) {
        return !p.starts_with(|c: char| c.is_ascii_digit());
    }
    // "Altyazı M.K.", "Altyazı: x.com"; "altyazı aç" ve "altyazıyı kapat" komuttur.
    if let Some(imza) = p.strip_prefix("altyazı") {
        let imza = imza.trim_start();
        return imza.is_empty()
            || (imza.contains('.') && !imza.contains(char::is_whitespace))
            || imza.split_whitespace().all(|w| w.chars().count() == 1);
    }
    // Tek basina "www.x.tv" egitim verisindeki altyazi imzasidir. Gecseydi sessizlikte kendiliginden
    // site acilirdi; konusan kullanici "x.tv'yi aç" ya da yalin "x.tv" diyebilir, onlar gecer.
    !p.contains(char::is_whitespace) && (p.starts_with("www.") || p.starts_with("http"))
}

/// Turkce I/İ dogru kucultulur (to_lowercase "İ"yi noktali birakir).
fn kucuk(s: &str) -> String {
    s.replace('İ', "i").replace('I', "ı").to_lowercase()
}

/// Kisa seste model ayni cumleyi yineleyebilir: "Dosya menüsüne tıkla. Dosya menüsüne tıkla."
fn tekrarsiz(s: &str) -> String {
    let mut cumleler: Vec<&str> = Vec::new();
    let mut bas = 0;
    let mut it = s.char_indices().peekable();
    while let Some((i, c)) = it.next() {
        // "3.5" cumle sonu degil.
        if matches!(c, '.' | '!' | '?') && it.peek().is_none_or(|(_, n)| n.is_whitespace()) {
            cumleler.push(s[bas..=i].trim());
            bas = i + 1;
        }
    }
    if bas < s.len() && !s[bas..].trim().is_empty() {
        cumleler.push(s[bas..].trim());
    }
    let mut cikti: Vec<&str> = Vec::new();
    for c in cumleler {
        if cikti.last().is_none_or(|o| kucuk(o) != kucuk(c)) {
            cikti.push(c);
        }
    }
    cikti.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cevir(ses: &[f32], cagri: Cagri) -> Result<String, String> {
        parcala(ses, true, cagri, &mut |_| {})
    }

    /// `sn` saniye ton, ardindan `ara_ms` sessizlik.
    fn soz(sn: f32, ara_ms: usize) -> Vec<f32> {
        let mut v: Vec<f32> = (0..(sn * HZ as f32) as usize).map(|i| 0.5 * (i as f32 * 0.17).sin()).collect();
        v.resize(v.len() + ara_ms * 16, 0.0);
        v
    }

    #[test]
    fn uzun_ses_sozcuk_arasindan_kayipsiz_bolunur() {
        assert_eq!(bolumler(&soz(20.0, 0)).len(), 1);
        // 0,9 sn'lik sozcukler ve 250 ms'lik aralar: 90 sn'yi asan kayit.
        let ses: Vec<f32> = (0..80).flat_map(|_| soz(0.9, 250)).collect();
        let b = bolumler(&ses);
        assert!(b.len() >= 4, "{b:?}");
        assert_eq!((b[0].start, b.last().unwrap().end), (0, ses.len()));
        assert!(b.windows(2).all(|w| w[0].end == w[1].start), "{b:?}");
        for p in &b {
            assert!(p.len() <= EN_UZUN_PARCA && p.len() >= 2 * HZ, "{b:?}");
            if p.end < ses.len() {
                assert!(ses[p.end - 1200..p.end + 1200].iter().all(|x| *x == 0.0), "sozcuk bolundu: {}", p.end);
            }
        }
        // Hic susulmasa da pencere sinirini asmaz.
        let b = bolumler(&soz(70.0, 0));
        assert!(b.iter().all(|p| p.len() <= EN_UZUN_PARCA) && b.last().unwrap().end == 70 * HZ, "{b:?}");
        assert!(b.windows(2).all(|w| w[0].end == w[1].start));
    }

    #[test]
    fn tek_darbe_kisik_konusmayi_attirmaz() {
        let mut ses: Vec<f32> = (0..40).flat_map(|_| soz(0.9, 250)).collect();
        ses.iter_mut().for_each(|x| *x *= 0.03);
        let say = |ses: &[f32]| {
            let mut n = 0;
            cevir(ses, &mut |_, _, _, _| {
                n += 1;
                0
            })
            .unwrap();
            n
        };
        let once = say(&ses);
        assert!(once > 1);
        let son = ses.len() - 2 * HZ;
        ses[son..son + CERCEVE * 2].fill(0.95);
        ses[son + CERCEVE..son + CERCEVE * 2].fill(-0.95);
        assert_eq!(say(&ses), once);
    }

    #[test]
    fn parcalarin_metni_birlesir() {
        let mut ses: Vec<f32> = (0..40).flat_map(|_| soz(0.9, 250)).collect();
        // Ortada 40 sn dusunme.
        ses.resize(ses.len() + 40 * HZ, 0.0);
        ses.extend((0..10).flat_map(|_| soz(0.9, 250)));
        let mut no = 0;
        let metinler = ["Birinci ğ.", " Teşekkürler.", " İkinci parça", " üçüncü"];
        let m = cevir(&ses, &mut |p, n, c, boy| {
            let s = unsafe { std::slice::from_raw_parts(p, n as usize) };
            assert!(en_yuksek_duzey(s) > 0.1, "sessiz parca cevrildi");
            assert!(s[s.len() - HZ / 2..].iter().all(|x| *x == 0.0));
            let t = metinler.get(no).copied().unwrap_or(" son.").as_bytes();
            no += 1;
            assert!(t.len() < boy as usize);
            unsafe { std::ptr::copy_nonoverlapping(t.as_ptr(), c.cast(), t.len()) };
            t.len() as c_int
        })
        .unwrap();
        assert!(m.starts_with("Birinci ğ. İkinci parça"), "{m}");
        assert_eq!(cevir(&ses, &mut |_, _, _, _| -1), Err("konuşma yazıya çevrilemedi".into()));
        // Ikinci parca bir kez duserse yeniden denenir; hep duserse cevrilen kisim kaybolmaz.
        for (kalici, bekle) in [(false, "Ok"), (true, "Err")] {
            let mut n = 0;
            let r = cevir(&ses, &mut |_, _, c, _| {
                n += 1;
                if n == 2 || kalici && n > 2 {
                    return -1;
                }
                unsafe { std::ptr::copy_nonoverlapping(b"Ilk.".as_ptr(), c.cast(), 4) };
                4
            });
            assert!(format!("{r:?}").starts_with(bekle), "{r:?}");
            assert!(format!("{r:?}").contains("Ilk."), "{r:?}");
        }
        assert_eq!(cevir(&[0.1; 4000], &mut |_, _, _, _| unreachable!()), Ok(String::new()));
    }

    #[test]
    fn sozcuk_guveni_en_zayif_belirtectir() {
        // " Ş" iki belirtece bolunmus; "." ve "'" guveni dusurmez.
        let ham = " Şu yeri aç, Ali'ye.".as_bytes();
        let j: Vec<Jeton> = [(2, 0.9), (4, 0.7), (9, 0.95), (13, 0.4), (14, 0.1), (18, 0.8), (19, 0.2), (21, 0.6), (22, 0.05)]
            .map(|(son, p)| Jeton { son, p })
            .into();
        let v = sozlere_ayir(ham, &j);
        assert_eq!(v, [("Şu".into(), 0.7), ("yeri".into(), 0.95), ("aç,".into(), 0.4), ("Ali'ye.".into(), 0.6)]);
        assert!(sozlere_ayir(ham, &[]).is_empty());
        // Yarim kalan belirtec listesi sozcuk dusurmez.
        assert_eq!(sozlere_ayir(ham, &j[..3]).len(), 4);
    }

    #[test]
    fn uydurma_parcanin_sozcugu_katilmaz_ses_ham_kalabilir() {
        let ses: Vec<f32> = (0..40).flat_map(|_| soz(0.9, 250)).map(|x| x * 0.1).collect();
        let (mut no, mut gelen, mut tepeler) = (0, Vec::new(), Vec::new());
        let m = parcala(&ses, false, &mut |p, n, c, _| {
            tepeler.push(tepe(unsafe { std::slice::from_raw_parts(p, n as usize) }));
            let t: &[u8] = if no == 0 { b" Tamam." } else { "Teşekkürler.".as_bytes() };
            no += 1;
            unsafe { std::ptr::copy_nonoverlapping(t.as_ptr(), c.cast(), t.len()) };
            t.len() as c_int
        }, &mut |h| gelen.push(h.to_vec())).unwrap();
        assert_eq!((m.as_str(), gelen), ("Tamam.", vec![b" Tamam.".to_vec()]));
        assert!(no >= 2 && tepeler.iter().all(|t| *t < 0.06), "{tepeler:?}");
    }

    #[test]
    fn model_tercihi_yalniz_kurulu_dosyadan() {
        let k = std::env::temp_dir().join(format!("ajan-model-{}", std::process::id()));
        std::fs::create_dir_all(&k).unwrap();
        let buyuk = |ad: &str, mb: u64| std::fs::File::create(k.join(ad)).unwrap().set_len(mb << 20).unwrap();
        for (ad, mb) in [(MODEL, 60), (MODEL_YEDEK, 60), ("ggml-silero.bin", 1), ("ggml-small.en.bin", 60), ("not.txt", 60)] {
            buyuk(ad, mb);
        }
        let kl = [k.join("yok"), k.clone()];
        assert_eq!(modeller(&kl), [MODEL_YEDEK, MODEL]);
        assert_eq!(model_sec(&kl, None), Some(k.join(MODEL)));
        assert_eq!(model_sec(&kl, Some(MODEL_YEDEK)), Some(k.join(MODEL_YEDEK)));
        for kotu in ["", "ggml-yok.bin", "../x.bin", "C:\\x.bin", "a/b.bin"] {
            assert_eq!(model_sec(&kl, Some(kotu)), Some(k.join(MODEL)), "{kotu}");
        }
        std::fs::remove_file(k.join(MODEL)).unwrap();
        assert_eq!(model_sec(&kl, Some(MODEL)), Some(k.join(MODEL_YEDEK)));
        std::fs::remove_dir_all(&k).unwrap();
    }

    #[test]
    fn dolan_tamponda_yarim_harf_kalmaz() {
        let b = "şığ".as_bytes();
        assert_eq!(utf8_metin(b), "şığ");
        assert_eq!(utf8_metin(&b[..b.len() - 1]), "şı");
        assert_eq!(utf8_metin(b"a\xffb"), "a\u{fffd}b");
    }

    fn tepe(ses: &[f32]) -> f32 {
        ses.iter().fold(0.0f32, |m, &x| m.max(x.abs()))
    }

    #[test]
    fn ses_dengele_kisik_sesi_yukseltir_sessizligi_sisirmez() {
        // Kisik konusma (~0.05 tepe) 12x siniriyla guclendirilir (~0.60 tepe).
        let mut kisik: Vec<f32> = (0..1600)
            .map(|i| 0.01 + if i % 2 == 0 { 0.05 } else { -0.05 })
            .collect();
        ses_dengele(&mut kisik);
        let p_kisik = tepe(&kisik);
        assert!(p_kisik > 0.55 && p_kisik <= 0.98, "kisik tepe: {p_kisik}");

        // Yuksek konusma (~0.9 tepe) degistirilmez.
        let mut yuksek: Vec<f32> = (0..1600)
            .map(|i| if i % 2 == 0 { 0.9 } else { -0.9 })
            .collect();
        let once = yuksek.clone();
        ses_dengele(&mut yuksek);
        assert_eq!(yuksek, once);

        // Sessizlige yakin gurultu (~0.0005 tepe) sisirilmez.
        let mut sessiz: Vec<f32> = (0..1600)
            .map(|i| if i % 2 == 0 { 0.0005 } else { -0.0005 })
            .collect();
        let s_once = tepe(&sessiz);
        ses_dengele(&mut sessiz);
        let s_sonra = tepe(&sessiz);
        assert!((s_sonra - s_once).abs() < 1e-6, "sessiz tepe: {s_once} -> {s_sonra}");
    }

    #[test]
    fn uydurmalar_atilir() {
        assert_eq!(temizle("  Not defterini aç. "), "Not defterini aç.");
        assert_eq!(temizle("Dosya menüsüne tıkla. Dosya menüsüne tıkla. dosya menüsüne tıkla."), "Dosya menüsüne tıkla.");
        assert_eq!(temizle("Aç. Kapat. Aç"), "Aç. Kapat. Aç");
        assert_eq!(temizle("Saat 3.5'te ara. Saat 3.5'te ara."), "Saat 3.5'te ara.");
        assert_eq!(temizle("İZMİR'i aç. izmir'i aç."), "İZMİR'i aç.");
        for u in [
            "Altyazı M.K.", " [Müzik] ", "İzlediğiniz için teşekkürler.", "", " . ", "♪♪", "a", "ııı", "Mm-hmm.",
            "İzlediğiniz için teşekkür ederim.", "Teşekkür ederim.", "\"Teşekkürler.\"", "(Müzik çalıyor)", "♪ la la ♪",
            "Altyazı", "Altyazı: www.feyyaz.tv", "www.feyyaz.tv", "Abone ol!", "Hoşça kalın.",
            "İzlediğiniz için teşekkürler. Bir sonraki videoda görüşmek üzere, hoşça kalın.",
        ] {
            assert_eq!(temizle(u), "", "{u}");
        }
    }

    #[test]
    fn kalip_iceren_komutlar_atilmaz() {
        for k in [
            "youtube.com'u aç", "www.feyyaz.tv'yi aç", "github.com", "aç", "Dur.", "5", "5.", "ss al",
            "Teşekkürler, şimdi not defterini aç", "teşekkür ederim. kapat", "altyazı aç", "Altyazıyı kapat.",
            "Kanalıma gir", "http nedir", "mail.com adresini kopyala", "3", "[Müzik] sesi kıs",
            "izlediğiniz için teşekkür ederim yaz",
        ] {
            assert_eq!(temizle(k), k, "{k}");
        }
    }
}
