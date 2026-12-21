//! Secili metin hizli islemleri (Aninda Cevir / Ozetle / Acikla).
//!
//! Odaktaki pencerede secili metni `motor::Engine` uzerinden guvenle `Ctrl+C` ile alir,
//! pano degisimini kisa sure bekler ve kullanicinin onceki pano metnini temizce geri yukler.
//! Yeni kopyalama olmadiysa (veya salt-gozlem kipindeyse) panoda hazir bulunan metni kullanir.
use motor::{ActOptions, Engine, ObserveOptions};
use ortak::{Action, Mode};
use std::time::{Duration, Instant};

/// Modele gonderilecek secili metin icin ust karakter siniri.
pub const MAX_METIN: usize = 2_000;

/// `Ctrl+C` sonrasinda pano sira numarasinin degismesi icin beklenecek azami sure.
const KOPYA_BEKLEME: Duration = Duration::from_millis(120);
const KOPYA_ARALIK: Duration = Duration::from_millis(15);

/// Odaktaki pencerede secili metni guvenle alir; yeni kopyalama gerceklesmezse panoda
/// zaten kopyalanmis olan metni okur. Onceki pano metni varsa islem sonunda geri yukler.
pub fn secili_metni_al(engine: &Engine) -> Result<String, String> {
    let onceki_sira = pano_sira_no();
    let onceki_metin = pano_metin_oku();

    let mut kopyalandi = false;
    if matches!(engine.mode(), Mode::Drive | Mode::Background) {
        if let Ok(obs) = engine.observe(&ObserveOptions { image: false, ..Default::default() }) {
            let sonuc = engine.act_with(
                Some(obs.id),
                vec![Action::Key { combo: "ctrl+c".into() }],
                &ActOptions { image: false, ..Default::default() },
            );
            if sonuc.ok() {
                kopyalandi = pano_degisimini_bekle(onceki_sira, KOPYA_BEKLEME);
            }
        }
    }

    if kopyalandi {
        let yeni = pano_metin_oku().unwrap_or_default();
        if let Some(ref eski) = onceki_metin {
            if *eski != yeni {
                let _ = pano_metin_yaz(eski);
            }
        }
        let temiz = yeni.trim().to_string();
        if !temiz.is_empty() {
            return Ok(temiz);
        }
    }

    if let Some(eski) = onceki_metin {
        let temiz = eski.trim().to_string();
        if !temiz.is_empty() {
            return Ok(temiz);
        }
    }

    Err("Seçili veya panoda okunabilir metin bulunamadı.".into())
}

/// Secili metin icin hizli islem istemi olusturur (`"cevir"`, `"ozetle"`, `"acikla"`).
/// Metni UTF-8 karakter sinirina saygili bicimde en cok `MAX_METIN` (2.000) karakterle sinirlar.
pub fn istem_hazirla(islem: &str, metin: &str) -> String {
    let govde = metni_kirp(metin, MAX_METIN);
    let norm = islem_normalle(islem);
    let yonerge = match norm.as_str() {
        "cevir" | "translate" => {
            "Aşağıdaki metni dilini otomatik algılayarak Türkçe ise akıcı İngilizceye, \
             İngilizce (veya başka bir dil) ise doğal Türkçeye çevir. Yalnızca çeviriyi ver:"
        }
        "ozetle" | "summarize" => {
            "Aşağıdaki metni en önemli noktaları koruyarak Türkçe ve tam 3 kısa madde halinde özetle:"
        }
        "acikla" | "explain" => {
            "Aşağıdaki metni herkesin kolayca anlayabileceği sade bir Türkçeyle, \
             gereksiz jargon kullanmadan basitçe açıkla:"
        }
        _ => "Aşağıdaki metni kısaca Türkçe olarak açıkla:",
    };
    format!("{yonerge}\n\n{govde}")
}

fn islem_normalle(islem: &str) -> String {
    islem
        .trim()
        .to_lowercase()
        .chars()
        .filter(|&c| c != '\u{0307}')
        .map(|c| match c {
            'ç' => 'c',
            'ğ' => 'g',
            'ı' => 'i',
            'ö' => 'o',
            'ş' => 's',
            'ü' => 'u',
            other => other,
        })
        .collect()
}

fn metni_kirp(metin: &str, limit: usize) -> String {
    metin.trim().chars().take(limit).collect()
}

fn pano_degisimini_bekle(onceki_sira: u32, max_sure: Duration) -> bool {
    let bas = Instant::now();
    while bas.elapsed() < max_sure {
        if pano_sira_no() != onceki_sira {
            return true;
        }
        std::thread::sleep(KOPYA_ARALIK);
    }
    pano_sira_no() != onceki_sira
}

#[cfg(windows)]
mod win_pano {
    use std::ffi::c_void;
    use std::time::Duration;

    const CF_UNICODETEXT: u32 = 13;
    const GMEM_MOVEABLE: u32 = 0x0002;

    #[link(name = "user32")]
    extern "system" {
        fn GetClipboardSequenceNumber() -> u32;
        fn OpenClipboard(hwnd_new_owner: *mut c_void) -> i32;
        fn CloseClipboard() -> i32;
        fn EmptyClipboard() -> i32;
        fn IsClipboardFormatAvailable(format: u32) -> i32;
        fn GetClipboardData(format: u32) -> *mut c_void;
        fn SetClipboardData(format: u32, hmem: *mut c_void) -> *mut c_void;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GlobalAlloc(flags: u32, bytes: usize) -> *mut c_void;
        fn GlobalFree(hmem: *mut c_void) -> *mut c_void;
        fn GlobalLock(hmem: *mut c_void) -> *mut c_void;
        fn GlobalUnlock(hmem: *mut c_void) -> i32;
        fn GlobalSize(hmem: *mut c_void) -> usize;
    }

    struct PanoKilidi;
    impl PanoKilidi {
        fn ac() -> Option<Self> {
            for i in 0..8 {
                if i > 0 {
                    std::thread::sleep(Duration::from_millis(5));
                }
                if unsafe { OpenClipboard(std::ptr::null_mut()) } != 0 {
                    return Some(PanoKilidi);
                }
            }
            None
        }
    }
    impl Drop for PanoKilidi {
        fn drop(&mut self) {
            unsafe {
                let _ = CloseClipboard();
            }
        }
    }

    pub fn sira_no() -> u32 {
        unsafe { GetClipboardSequenceNumber() }
    }

    pub fn metin_oku() -> Option<String> {
        let _kilit = PanoKilidi::ac()?;
        unsafe {
            if IsClipboardFormatAvailable(CF_UNICODETEXT) == 0 {
                return None;
            }
            let handle = GetClipboardData(CF_UNICODETEXT);
            if handle.is_null() {
                return None;
            }
            let byte_len = GlobalSize(handle);
            if byte_len < 2 {
                return None;
            }
            let ptr = GlobalLock(handle) as *const u16;
            if ptr.is_null() {
                return None;
            }
            let units = std::slice::from_raw_parts(ptr, byte_len / 2);
            let len = units.iter().position(|&c| c == 0).unwrap_or(units.len());
            let metin = String::from_utf16_lossy(&units[..len]);
            let _ = GlobalUnlock(handle);
            Some(metin)
        }
    }

    pub fn metin_yaz(metin: &str) -> bool {
        let utf16: Vec<u16> = metin.encode_utf16().chain(std::iter::once(0)).collect();
        let byte_len = utf16.len() * std::mem::size_of::<u16>();
        let Some(_kilit) = PanoKilidi::ac() else {
            return false;
        };
        unsafe {
            if EmptyClipboard() == 0 {
                return false;
            }
            let hmem = GlobalAlloc(GMEM_MOVEABLE, byte_len);
            if hmem.is_null() {
                return false;
            }
            let dst = GlobalLock(hmem) as *mut u16;
            if dst.is_null() {
                let _ = GlobalFree(hmem);
                return false;
            }
            std::ptr::copy_nonoverlapping(utf16.as_ptr(), dst, utf16.len());
            let _ = GlobalUnlock(hmem);
            if SetClipboardData(CF_UNICODETEXT, hmem).is_null() {
                let _ = GlobalFree(hmem);
                return false;
            }
            true
        }
    }
}

#[cfg(windows)]
fn pano_sira_no() -> u32 {
    win_pano::sira_no()
}

#[cfg(windows)]
fn pano_metin_oku() -> Option<String> {
    win_pano::metin_oku()
}

#[cfg(windows)]
fn pano_metin_yaz(metin: &str) -> bool {
    win_pano::metin_yaz(metin)
}

#[cfg(not(windows))]
fn pano_sira_no() -> u32 {
    0
}

#[cfg(target_os = "macos")]
fn pano_metin_oku() -> Option<String> {
    let out = std::process::Command::new("pbpaste").output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

#[cfg(all(not(windows), not(target_os = "macos")))]
fn pano_metin_oku() -> Option<String> {
    None
}

#[cfg(target_os = "macos")]
fn pano_metin_yaz(metin: &str) -> bool {
    use std::io::Write;
    let Ok(mut child) = std::process::Command::new("pbcopy")
        .stdin(std::process::Stdio::piped())
        .spawn()
    else {
        return false;
    };
    if let Some(mut s) = child.stdin.take() {
        let _ = s.write_all(metin.as_bytes());
    }
    child.wait().is_ok_and(|st| st.success())
}

#[cfg(all(not(windows), not(target_os = "macos")))]
fn pano_metin_yaz(_metin: &str) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cevir_istemi_tr_en_yonergesi_icerir() {
        let p = istem_hazirla("cevir", "  Hello world  ");
        assert!(p.contains("Türkçe"));
        assert!(p.contains("İngilizce"));
        assert!(p.ends_with("Hello world"));

        let p_tr = istem_hazirla("  ÇEVİR ", "Merhaba");
        assert!(p_tr.contains("İngilizce"));
        assert!(p_tr.ends_with("Merhaba"));
    }

    #[test]
    fn ozetle_istemi_uc_madde_ister() {
        let p = istem_hazirla("ozetle", "Uzun bir makale metni.");
        assert!(p.contains("3 kısa madde"));
        assert!(p.ends_with("Uzun bir makale metni."));

        let p_tr = istem_hazirla("özetle", "Kısa metin");
        assert!(p_tr.contains("3 kısa madde"));
    }

    #[test]
    fn acikla_istemi_basit_aciklama_ister() {
        let p = istem_hazirla("acikla", "Kuantum dolanıklık");
        assert!(p.contains("basitçe açıkla"));
        assert!(p.ends_with("Kuantum dolanıklık"));

        let p_tr = istem_hazirla("açıkla", "API");
        assert!(p_tr.contains("basitçe açıkla"));
    }

    #[test]
    fn metin_iki_bin_karakterde_kirpilir_utf8_guvenli() {
        // Cok baytli Turkce karakterle 2.500 karakterlik girdi.
        let uzun: String = "ğ".repeat(2_500);
        let p = istem_hazirla("ozetle", &uzun);
        let govde = p.split("\n\n").nth(1).expect("govde bulunamali");
        assert_eq!(govde.chars().count(), MAX_METIN);
        assert!(govde.chars().all(|c| c == 'ğ'));
    }

    #[test]
    fn bilinmeyen_islem_varsayilan_aciklamaya_duser() {
        let p = istem_hazirla("baska", "Örnek");
        assert!(p.contains("açıkla"));
        assert!(p.ends_with("Örnek"));
    }
}
