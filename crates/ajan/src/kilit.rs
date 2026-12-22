//! Tek ornek kilidi: ayni anda yalniz bir Ajan masaustu orneginin calismasini saglar.
//! Windows'ta adli mutex (`CreateMutexW`), macOS/Unix'te PID kontrollu kilit dosyasi kullanir.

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

pub use imp::TekOrnek;

static ANA: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Masaustu ornegi bu surec mi; `TekOrnek` alininca `ana_ol` ile isaretlenir.
pub fn ana_ol() {
    ANA.store(true, std::sync::atomic::Ordering::SeqCst);
}

/// Hatirlatma, pano gecmisi ve dosya izleme tek surecte yurur: masaustu ornegi aciksa onda,
/// degilse calisan surecte.
pub fn arka_plan_gorevlisi() -> bool {
    ANA.load(std::sync::atomic::Ordering::SeqCst) || !imp::sahipli_mi(VARSAYILAN_AD)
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
