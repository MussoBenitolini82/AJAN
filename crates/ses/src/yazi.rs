//! Konusmayi yaziya cevirir: whisper.cpp (`ajan_ses.dll` / `libajan_ses.dylib` / `libajan_ses.so`).
//! Kutuphane yalniz duz C islevleri sunar (bkz. ses-dll/ajan_ses.c).
use std::ffi::{c_char, c_int, c_void, CString};
use std::path::{Path, PathBuf};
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
const CIKTI: usize = 8192;

type Yukle = unsafe extern "C" fn(*const c_char, c_int) -> *mut c_void;
type Yaziya = unsafe extern "C" fn(*mut c_void, *const f32, c_int, c_int, *mut c_char, c_int) -> c_int;
type Birak = unsafe extern "C" fn(*mut c_void);
/// GetProcAddress donusu.
#[cfg(windows)]
type Ham = unsafe extern "system" fn() -> isize;

pub struct Yazici {
    #[cfg(windows)]
    dll: HMODULE,
    #[cfg(not(windows))]
    dll: *mut c_void,
    ctx: *mut c_void,
    yaziya: Yaziya,
    birak: Birak,
    is: c_int,
}
// whisper baglami ayni anda tek is parcacigindan kullanilir; &mut self bunu saglar.
unsafe impl Send for Yazici {}

/// DLL programin yaninda, model `modeller` klasorunde (ya da AJAN_WHISPER_MODEL).
pub fn bul() -> Option<(PathBuf, PathBuf)> {
    let exe = std::env::current_exe().ok()?;
    let yer = exe.parent()?;
    let dll = [yer.join(DLL), yer.join("../../../kurulu").join(DLL)].into_iter().find(|p| p.exists())?;
    let model = std::env::var_os("AJAN_WHISPER_MODEL").map(PathBuf::from).into_iter().chain([
        yer.join("modeller").join(MODEL),
        yer.join("../modeller").join(MODEL),
        yer.join("../../../modeller").join(MODEL),
        yer.join("modeller").join(MODEL_YEDEK),
        yer.join("../modeller").join(MODEL_YEDEK),
        yer.join("../../../modeller").join(MODEL_YEDEK),
    ]);
    let model = model.into_iter().find(|p| p.exists())?;
    Some((dll, model))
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
        Ok(Yazici { dll: h, ctx, yaziya, birak, is })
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
        Ok(Yazici { dll: h, ctx, yaziya, birak, is })
    }

    /// 16 kHz tek kanal ses. Bos metin: anlasilir konusma yok.
    pub fn yaziya(&mut self, ses: &[f32]) -> Result<String, String> {
        // 450 ms'den kisa tikirti/nefes klipleri Whisper'a gonderilmez (uydurma onlenir).
        if ses.len() < 16_000 * 45 / 100 {
            return Ok(String::new());
        }
        // Sondaki kisa sessizlik modele cumlenin bittigini gosterir.
        let mut ses = ses.to_vec();
        ses.resize(ses.len() + 16_000 / 2, 0.0);
        let n = c_int::try_from(ses.len()).map_err(|_| "ses çok uzun")?;
        let mut cikti = vec![0u8; CIKTI];
        let r = unsafe { (self.yaziya)(self.ctx, ses.as_ptr(), n, self.is, cikti.as_mut_ptr().cast(), CIKTI as c_int) };
        if r < 0 {
            return Err("konuşma yazıya çevrilemedi".into());
        }
        cikti.truncate(r as usize);
        Ok(temizle(&String::from_utf8_lossy(&cikti)))
    }
}
impl Drop for Yazici {
    fn drop(&mut self) {
        // Kutuphane bellekten atilmaz: OpenMP / Metal is parcaciklari kapanista hala onda calisir.
        unsafe { (self.birak)(self.ctx) };
        let _ = self.dll;
    }
}

/// Sessizlikte modelin uydurdugu bilinen kaliplar atilir.
fn temizle(s: &str) -> String {
    let t = s.trim().trim_matches(|c: char| c == '"' || c.is_whitespace()).to_string();
    let k = kucuk(&t);
    const UYDURMA: [&str; 18] = [
        "altyazı", "abone ol", "izlediğiniz için", "teşekkür ederim.", "teşekkürler.",
        "[müzik]", "(müzik)", "[sessizlik]", "♪", "www.", "http", ".tv", ".com",
        "iyi seyirler", "görüşmek üzere", "hoşça kalın", "kanalıma", "mm-hmm",
    ];
    if t.chars().filter(|c| c.is_alphanumeric()).count() < 3 || UYDURMA.iter().any(|u| k.contains(u) && k.len() < 70) {
        return String::new();
    }
    tekrarsiz(&t)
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
    use super::temizle;

    #[test]
    fn uydurmalar_atilir() {
        assert_eq!(temizle("  Not defterini aç. "), "Not defterini aç.");
        assert_eq!(temizle("Dosya menüsüne tıkla. Dosya menüsüne tıkla. dosya menüsüne tıkla."), "Dosya menüsüne tıkla.");
        assert_eq!(temizle("Aç. Kapat. Aç"), "Aç. Kapat. Aç");
        assert_eq!(temizle("Saat 3.5'te ara. Saat 3.5'te ara."), "Saat 3.5'te ara.");
        assert_eq!(temizle("İZMİR'i aç. izmir'i aç."), "İZMİR'i aç.");
        for u in ["Altyazı M.K.", " [Müzik] ", "İzlediğiniz için teşekkürler.", "", " . ", "♪♪"] {
            assert_eq!(temizle(u), "", "{u}");
        }
    }
}
