//! Tek ornek kilidi: ayni anda yalniz bir Ajan masaustu orneginin calismasini saglar.
//! Windows'ta adli mutex (`CreateMutexW`), macOS/Unix'te PID kontrollu kilit dosyasi kullanir.

/// Acik ornege kapanma istegi gonderir, kapanmasini bekler.
pub fn kapat_iste() -> Result<String, String> {
    if !sahipli_mi(VARSAYILAN_AD) {
        return Ok("Ajan zaten kapalı.".into());
    }
    if !imp::kapat_isaretle() {
        return Err("Açık Ajan bu komutu tanımıyor (eski sürüm); tepsi simgesinden kapat.".into());
    }
    let bas = std::time::Instant::now();
    while bas.elapsed() < std::time::Duration::from_secs(15) {
        if !sahipli_mi(VARSAYILAN_AD) {
            return Ok("Ajan kapatıldı.".into());
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    Err("Ajan 15 saniyede kapanmadı.".into())
}

/// Varsayilan Ajan tek-ornek kilidi adi.
#[cfg(windows)]
pub const VARSAYILAN_AD: &str = r"Local\AjanTekOrnek";
#[cfg(not(windows))]
pub const VARSAYILAN_AD: &str = "ajan_tek_ornek";

#[cfg(windows)]
mod imp {
    use std::ffi::c_void;
    use std::ptr;

    const ERROR_ALREADY_EXISTS: u32 = 183;

    #[link(name = "kernel32")]
    extern "system" {
        fn CreateMutexW(
            lp_mutex_attributes: *const c_void,
            b_initial_owner: i32,
            lp_name: *const u16,
        ) -> *mut c_void;
        fn OpenMutexW(erisim: u32, devral: i32, ad: *const u16) -> *mut c_void;
        fn CreateEventW(oznitelik: *mut c_void, elle: i32, ilk: i32, ad: *const u16) -> *mut c_void;
        fn OpenEventW(erisim: u32, devral: i32, ad: *const u16) -> *mut c_void;
        fn SetEvent(h: *mut c_void) -> i32;
        fn WaitForSingleObject(h: *mut c_void, ms: u32) -> u32;
        fn GetLastError() -> u32;
        fn CloseHandle(h_object: *mut c_void) -> i32;
    }

    /// Bu adla acik bir ornek var mi.
    pub fn sahipli_mi(ad: &str) -> bool {
        const SYNCHRONIZE: u32 = 0x0010_0000;
        let genis: Vec<u16> = ad.encode_utf16().chain(std::iter::once(0)).collect();
        unsafe {
            let h = OpenMutexW(SYNCHRONIZE, 0, genis.as_ptr());
            if h.is_null() {
                return false;
            }
            let _ = CloseHandle(h);
            true
        }
    }

    /// Ayni oturumdaki `ajan kapat` bu olayi kurar.
    const KAPAT: &str = r"Local\AjanKapat";

    fn genis(ad: &str) -> Vec<u16> {
        ad.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// Kapanma istegini dinler. Olay acilamadiysa istek hic gelmez.
    pub struct KapatDinle(*mut c_void);

    impl KapatDinle {
        pub fn yeni() -> Self {
            Self(unsafe { CreateEventW(ptr::null_mut(), 0, 0, genis(KAPAT).as_ptr()) })
        }

        pub fn geldi(&self) -> bool {
            !self.0.is_null() && unsafe { WaitForSingleObject(self.0, 0) } == 0
        }
    }

    impl Drop for KapatDinle {
        fn drop(&mut self) {
            if !self.0.is_null() {
                let _ = unsafe { CloseHandle(self.0) };
            }
        }
    }

    pub fn kapat_isaretle() -> bool {
        const EVENT_MODIFY_STATE: u32 = 2;
        unsafe {
            let h = OpenEventW(EVENT_MODIFY_STATE, 0, genis(KAPAT).as_ptr());
            if h.is_null() {
                return false;
            }
            let oldu = SetEvent(h) != 0;
            let _ = CloseHandle(h);
            oldu
        }
    }

    pub struct TekOrnek {
        tutamac: *mut c_void,
    }

    unsafe impl Send for TekOrnek {}

    impl TekOrnek {
        pub fn al(ad: &str) -> Option<Self> {
            if ad.trim().is_empty() || ad.contains('\0') {
                return None;
            }
            let genis: Vec<u16> = ad.encode_utf16().chain(std::iter::once(0)).collect();
            unsafe {
                let tutamac = CreateMutexW(ptr::null(), 0, genis.as_ptr());
                if tutamac.is_null() {
                    return None;
                }
                if GetLastError() == ERROR_ALREADY_EXISTS {
                    let _ = CloseHandle(tutamac);
                    return None;
                }
                Some(Self { tutamac })
            }
        }
    }

    impl Drop for TekOrnek {
        fn drop(&mut self) {
            if !self.tutamac.is_null() {
                unsafe {
                    let _ = CloseHandle(self.tutamac);
                }
                self.tutamac = ptr::null_mut();
            }
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use std::fs::{self, OpenOptions};
    use std::io::Write;
    use std::path::PathBuf;

    pub struct TekOrnek {
        yol: PathBuf,
    }

    fn kapat_yolu() -> PathBuf {
        std::env::temp_dir().join("ajan_kapat")
    }

    pub struct KapatDinle;

    impl KapatDinle {
        pub fn yeni() -> Self {
            let _ = fs::remove_file(kapat_yolu());
            Self
        }

        pub fn geldi(&self) -> bool {
            fs::remove_file(kapat_yolu()).is_ok()
        }
    }

    pub fn kapat_isaretle() -> bool {
        fs::write(kapat_yolu(), "").is_ok()
    }

    fn kilit_yolu(ad: &str) -> PathBuf {
        let temiz: String =
            ad.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' }).collect();
        std::env::temp_dir().join(format!("{temiz}.lock"))
    }

    fn sahibi_canli(yol: &std::path::Path) -> bool {
        let Some(pid) = fs::read_to_string(yol).ok().and_then(|s| s.trim().parse::<u32>().ok()) else { return false };
        std::process::Command::new("kill")
            .args(["-0", &pid.to_string()])
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    }

    /// Bu adla acik bir ornek var mi.
    pub fn sahipli_mi(ad: &str) -> bool {
        sahibi_canli(&kilit_yolu(ad))
    }

    impl TekOrnek {
        pub fn al(ad: &str) -> Option<Self> {
            if ad.trim().is_empty() || ad.contains('\0') {
                return None;
            }
            let yol = kilit_yolu(ad);
            for _ in 0..2 {
                match OpenOptions::new().write(true).create_new(true).open(&yol) {
                    Ok(mut f) => {
                        let _ = writeln!(f, "{}", std::process::id());
                        return Some(Self { yol });
                    }
                    Err(_) => {
                        if sahibi_canli(&yol) {
                            return None;
                        }
                        let _ = fs::remove_file(&yol);
                    }
                }
            }
            None
        }
    }

    impl Drop for TekOrnek {
        fn drop(&mut self) {
            let _ = fs::remove_file(&self.yol);
        }
    }
}

pub use imp::{kapat_isaretle, sahipli_mi, KapatDinle, TekOrnek};

static ANA: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Masaustu ornegi bu surec mi; `TekOrnek` alininca `ana_ol` ile isaretlenir.
pub fn ana_ol() {
    ANA.store(true, std::sync::atomic::Ordering::SeqCst);
    // Acilis surerken gelen `ajan kapat` da olayi bulsun; olay surecle birlikte kapanir.
    #[cfg(windows)]
    std::mem::forget(KapatDinle::yeni());
}

/// Hatirlatma, pano gecmisi ve dosya izleme tek surecte yurur: masaustu ornegi aciksa onda,
/// degilse calisan surecte.
pub fn arka_plan_gorevlisi() -> bool {
    // `ajan oku` gibi hemen kapanan komut, vadesi gelen hatirlatmayi alip gostermeden giderdi.
    let kisa = std::env::args().nth(1).is_some_and(|a| matches!(a.as_str(), "gorev" | "oku" | "gor" | "sekmeler" | "tani" | "tekrar"));
    ANA.load(std::sync::atomic::Ordering::SeqCst) || !kisa && !imp::sahipli_mi(VARSAYILAN_AD)
}

/// Acik duran masaustu ornegi bu surec mi?
pub fn masaustu_mu() -> bool {
    ANA.load(std::sync::atomic::Ordering::SeqCst)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tek_ornek_kilit_ve_drop_dongusu() {
        let ad = format!(r"Local\AjanTekOrnekTest_{}", std::process::id());
        let ilk = TekOrnek::al(&ad);
        assert!(ilk.is_some(), "ilk kilit alimi basarili olmali");
        assert!(imp::sahipli_mi(&ad));
        let ikinci = TekOrnek::al(&ad);
        assert!(ikinci.is_none(), "ikinci eszamanli alim None donmeli");
        drop(ilk);
        assert!(!imp::sahipli_mi(&ad));
        let ucuncu = TekOrnek::al(&ad);
        assert!(ucuncu.is_some(), "Drop sonrasi kilit tekrar alinabilmeli");
    }

    #[test]
    fn gecersiz_adlar_reddedilir() {
        assert!(TekOrnek::al("").is_none());
        assert!(TekOrnek::al("   ").is_none());
        assert!(TekOrnek::al("Local\\Ajan\0Bozuk").is_none());
    }
}
