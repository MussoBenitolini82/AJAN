//! Pano Geçmişi Yöneticisi (`/panolar`).
//!
//! Son 20 benzersiz ve boş olmayan metin kopyasını bellekte (ve isteğe bağlı olarak
//! `%LOCALAPPDATA%\Ajan\panolar.json` dosyasında) en yeniden eskiye doğru tutar.
//! Arka plan izleyicisi `GetClipboardSequenceNumber()` ile panoyu her 1200 ms'de bir
//! denetler; yalnızca sıra numarası değiştiğinde `CF_UNICODETEXT` okur ve parola
//! benzeri dizgeleri geçmişe almaz.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::JoinHandle;
use std::time::Duration;

/// Bellekte ve diskte saklanacak azami benzersiz pano kaydı sayısı.
pub const MAX_KAYIT: usize = 20;
/// Tek bir pano kaydı için azami karakter (Unicode skaler değer) uzunluğu.
pub const MAX_KARAKTER: usize = 4_000;
/// `/panolar` listeleme çıktısında gösterilecek azami kayıt sayısı.
const LISTE_GORUNEN: usize = 10;
/// Liste önizlemelerinde gösterilecek azami karakter sayısı.
const ONIZLEME_KARAKTER: usize = 80;
/// Arka plan pano kontrol aralığı (milisaniye).
const KONTROL_ARALIGI_MS: u64 = 1_200;
/// Temiz durdurma için uyku dilimi (milisaniye).
const UYKU_DILIMI_MS: u64 = 100;

static DEPO: OnceLock<Mutex<PanoDeposu>> = OnceLock::new();

/// Bellekteki pano geçmişi halkası (en yeni kayıt `0` dizinindedir).
#[derive(Debug, Default, Clone)]
struct PanoDeposu {
    kayitlar: Vec<String>,
    dosya: Option<PathBuf>,
}

impl PanoDeposu {
    fn yeni(dosya: Option<PathBuf>) -> Self {
        let mut depo = Self { kayitlar: Vec::new(), dosya };
        depo.diskten_yukle();
        depo
    }

    #[cfg(test)]
    fn bellek_ici() -> Self {
        Self { kayitlar: Vec::new(), dosya: None }
    }

    fn ekle(&mut self, ham: &str) -> bool {
        if ham.trim().is_empty() || sifre_benzeri_mi(ham) {
            return false;
        }
        let metin = karakter_sinirla(ham, MAX_KARAKTER);
        if self.kayitlar.first().map(|s| s.as_str()) == Some(metin.as_str()) {
            return false;
        }
        if let Some(pos) = self.kayitlar.iter().position(|s| s == &metin) {
            self.kayitlar.remove(pos);
        }
        self.kayitlar.insert(0, metin);
        if self.kayitlar.len() > MAX_KAYIT {
            self.kayitlar.truncate(MAX_KAYIT);
        }
        self.diske_kaydet();
        true
    }

    fn temizle(&mut self) {
        self.kayitlar.clear();
        self.diske_kaydet();
    }

    #[allow(dead_code)]
    fn liste(&self) -> Vec<String> {
        self.kayitlar.clone()
    }

    fn al(&self, no: usize) -> Option<&str> {
        if no == 0 {
            return None;
        }
        self.kayitlar.get(no - 1).map(|s| s.as_str())
    }

    fn diskten_yukle(&mut self) {
        let Some(ref yol) = self.dosya else {
            return;
        };
        let Ok(icerik) = std::fs::read_to_string(yol) else {
            return;
        };
        let Ok(ham_liste) = serde_json::from_str::<Vec<String>>(&icerik) else {
            return;
        };
        // En eski öğeden en yeniye doğru ekleyerek sırayı, tekilliği ve sınırları koru.
        for oge in ham_liste.into_iter().rev() {
            if oge.trim().is_empty() || sifre_benzeri_mi(&oge) {
                continue;
            }
            let metin = karakter_sinirla(&oge, MAX_KARAKTER);
            if let Some(pos) = self.kayitlar.iter().position(|s| s == &metin) {
                self.kayitlar.remove(pos);
            }
            self.kayitlar.insert(0, metin);
            if self.kayitlar.len() > MAX_KAYIT {
                self.kayitlar.truncate(MAX_KAYIT);
            }
        }
    }

    fn diske_kaydet(&self) {
        let Some(ref yol) = self.dosya else {
            return;
        };
        if let Some(ust) = yol.parent() {
            let _ = std::fs::create_dir_all(ust);
        }
        if let Ok(json) = serde_json::to_string_pretty(&self.kayitlar) {
            let _ = guvenli_yaz(yol, &json);
        }
    }
}

fn guvenli_yaz(yol: &Path, icerik: &str) -> std::io::Result<()> {
    let gecici = yol.with_extension("json.tmp");
    std::fs::write(&gecici, icerik)?;
    if std::fs::rename(&gecici, yol).is_err() {
        std::fs::write(yol, icerik)?;
        let _ = std::fs::remove_file(&gecici);
    }
    Ok(())
}

fn varsayilan_dosya_yolu() -> Option<PathBuf> {
    crate::veri_klasoru_yolu().map(|d| d.join("Ajan").join("panolar.json"))
}

fn depo() -> &'static Mutex<PanoDeposu> {
    DEPO.get_or_init(|| Mutex::new(PanoDeposu::yeni(varsayilan_dosya_yolu())))
}

/// Arka planda Windows pano değişikliklerini izleyen servis.
/// `Drop` edildiğinde iş parçacığını temiz biçimde durdurur.
pub struct PanoIzleyici {
    dur: Arc<AtomicBool>,
    is: Option<JoinHandle<()>>,
}

impl PanoIzleyici {
    /// Arka plan pano izleyicisini başlatır (her 1200 ms'de bir `GetClipboardSequenceNumber`).
    pub fn baslat() -> Self {
        let dur = Arc::new(AtomicBool::new(false));
        let dur_is = dur.clone();
        let is = std::thread::Builder::new()
            .name("pano-izleyici".into())
            .spawn(move || {
                let mut son_sira = pano_sira_no();
                let dilim_sayisi = (KONTROL_ARALIGI_MS / UYKU_DILIMI_MS).max(1);
                while !dur_is.load(Ordering::Relaxed) {
                    for _ in 0..dilim_sayisi {
                        if dur_is.load(Ordering::Relaxed) {
                            return;
                        }
                        std::thread::sleep(Duration::from_millis(UYKU_DILIMI_MS));
                    }
                    let yeni_sira = pano_sira_no();
                    if yeni_sira != son_sira {
                        son_sira = yeni_sira;
                        if let Some(metin) = pano_metin_oku() {
                            if let Ok(mut d) = depo().lock() {
                                d.ekle(&metin);
                            }
                        }
                    }
                }
            })
            .ok();
        Self { dur, is }
    }
}

impl Drop for PanoIzleyici {
    fn drop(&mut self) {
        self.dur.store(true, Ordering::SeqCst);
        if let Some(handle) = self.is.take() {
            let _ = handle.join();
        }
    }
}

/// Bellekteki tüm pano kayıtlarını en yeniden eskiye doğru döndürür (en fazla 20 kayıt).
#[allow(dead_code)]
pub fn liste() -> Vec<String> {
    depo().lock().map(|d| d.liste()).unwrap_or_default()
}

/// 1 tabanlı dizinle geçmişteki bir kaydı Windows panosuna (`CF_UNICODETEXT`) geri yazar
/// ve kısa bir onay özeti döndürür.
#[allow(dead_code)]
pub fn geri_kopyala(no: usize) -> Result<String, String> {
    let mut d = depo().lock().map_err(|_| "Pano geçmişine erişilemedi.".to_string())?;
    geri_kopyala_ile(&mut d, no, pano_metin_yaz)
}

/// `/panolar`, `/panolar listele`, `/panolar <no>` ve `/panolar temizle` komutlarını işler.
pub fn komut_isle(arg: &str) -> String {
    let Ok(mut d) = depo().lock() else {
        return "Pano geçmişine erişilemedi.".into();
    };
    komut_isle_ile(&mut d, arg, pano_metin_yaz)
}

fn geri_kopyala_ile<F>(depo: &mut PanoDeposu, no: usize, yazici: F) -> Result<String, String>
where
    F: Fn(&str) -> bool,
{
    let adet = depo.kayitlar.len();
    if adet == 0 {
        return Err("Pano geçmişi boş.".into());
    }
    let Some(metin) = depo.al(no).map(|s| s.to_string()) else {
        return Err(format!("Geçersiz pano numarası: {no}. 1 ile {adet} arasında bir numara girin."));
    };
    if !yazici(&metin) {
        return Err("Panoya yazılamadı. Başka bir uygulama panoyu kilitliyor olabilir.".into());
    }
    Ok(format!("Panoya kopyalandı (#{no}): {}", onizleme(&metin, ONIZLEME_KARAKTER)))
}

fn komut_isle_ile<F>(depo: &mut PanoDeposu, arg: &str, yazici: F) -> String
where
    F: Fn(&str) -> bool,
{
    let mut temiz = arg.trim();
    if let Some(rest) = onek_ayir(temiz, "/panolar").or_else(|| onek_ayir(temiz, "panolar")) {
        temiz = rest.trim();
    }

    if temiz.is_empty()
        || temiz.eq_ignore_ascii_case("listele")
        || temiz.eq_ignore_ascii_case("liste")
    {
        return listeyi_bicimle(&depo.kayitlar);
    }

    if temiz.eq_ignore_ascii_case("temizle") || temiz.eq_ignore_ascii_case("sil") {
        depo.temizle();
        return "Pano geçmişi temizlendi.".into();
    }

    if let Ok(no) = temiz.parse::<usize>() {
        return match geri_kopyala_ile(depo, no, yazici) {
            Ok(msj) | Err(msj) => msj,
        };
    }

    "Kullanım: /panolar | /panolar listele | /panolar <no> | /panolar temizle".into()
}

fn onek_ayir<'a>(metin: &'a str, onek: &str) -> Option<&'a str> {
    if metin.len() < onek.len() || !metin.is_char_boundary(onek.len()) {
        return None;
    }
    let (bas, son) = metin.split_at(onek.len());
    if bas.eq_ignore_ascii_case(onek) && (son.is_empty() || son.starts_with(char::is_whitespace)) {
        Some(son)
    } else {
        None
    }
}

fn listeyi_bicimle(kayitlar: &[String]) -> String {
    if kayitlar.is_empty() {
        return "Pano geçmişi henüz boş. Bir metin kopyaladığında burada görünür.".into();
    }
    let mut satirlar = Vec::with_capacity(LISTE_GORUNEN + 2);
    satirlar.push(format!("Pano geçmişi (son {} / {} kayıt):", kayitlar.len().min(LISTE_GORUNEN), kayitlar.len()));
    for (i, metin) in kayitlar.iter().take(LISTE_GORUNEN).enumerate() {
        satirlar.push(format!("{}. {}", i + 1, onizleme(metin, ONIZLEME_KARAKTER)));
    }
    satirlar.push("Geri almak için: /panolar 1".into());
    satirlar.join("\n")
}

fn karakter_sinirla(metin: &str, azami: usize) -> String {
    if metin.chars().count() <= azami {
        metin.to_string()
    } else {
        metin.chars().take(azami).collect()
    }
}

fn onizleme(metin: &str, azami: usize) -> String {
    let tek_satir: String = metin
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let toplam = tek_satir.chars().count();
    if toplam <= azami {
        tek_satir
    } else if azami > 1 {
        let kirpilmis: String = tek_satir.chars().take(azami - 1).collect();
        format!("{kirpilmis}…")
    } else {
        "…".into()
    }
}

/// Parola, API anahtarı veya özel anahtar benzeri hassas metinleri tespit eder.
fn sifre_benzeri_mi(metin: &str) -> bool {
    let t = metin.trim();
    if t.is_empty() {
        return false;
    }

    // Özel anahtar blokları (PEM vb.)
    if t.contains("-----BEGIN ") && t.contains("PRIVATE KEY-----") {
        return true;
    }

    // Tek satır değilse genelde normal metin/kod parçasıdır.
    if t.contains('\n') || t.contains('\r') {
        return false;
    }

    let kucuk = t.to_ascii_lowercase();

    // Bilinen gizli anahtar / token önekleri
    const GIZLI_ONEKLER: &[&str] = &[
        "sk-",
        "sk_live_",
        "sk_test_",
        "rk_live_",
        "ghp_",
        "gho_",
        "ghu_",
        "ghs_",
        "github_pat_",
        "glpat-",
        "xoxb-",
        "xoxp-",
        "xoxa-",
        "aiza",
        "akia",
        "asia",
        "bearer ",
    ];
    if GIZLI_ONEKLER.iter().any(|p| kucuk.starts_with(p)) {
        return true;
    }

    // Açık parola / anahtar atamaları (`password=...`, `sifre:...` vb.)
    const ANAHTAR_ADLARI: &[&str] = &[
        "password=",
        "password:",
        "passwd=",
        "sifre=",
        "sifre:",
        "şifre=",
        "şifre:",
        "parola=",
        "parola:",
        "api_key=",
        "apikey=",
        "secret=",
        "access_token=",
    ];
    if ANAHTAR_ADLARI.iter().any(|k| kucuk.starts_with(k) && t.len() > k.len()) {
        return true;
    }

    // Boşluksuz, URL veya dosya yolu olmayan yüksek karmaşıklıklı parola dizgeleri
    if t.chars().any(char::is_whitespace)
        || t.contains("://")
        || t.contains('\\')
        || t.contains('/')
    {
        return false;
    }

    let uzunluk = t.chars().count();
    if !(8..=128).contains(&uzunluk) {
        return false;
    }

    let mut buyuk = false;
    let mut kucuk_harf = false;
    let mut rakam = false;
    let mut ozel = false;
    for c in t.chars() {
        if c.is_ascii_uppercase() {
            buyuk = true;
        } else if c.is_ascii_lowercase() {
            kucuk_harf = true;
        } else if c.is_ascii_digit() {
            rakam = true;
        } else if c.is_ascii_punctuation() && c != '_' && c != '-' && c != '.' {
            ozel = true;
        }
    }

    (buyuk && kucuk_harf && rakam && ozel)
        || (uzunluk >= 12 && (buyuk || kucuk_harf) && rakam && ozel)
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
    use std::cell::RefCell;

    #[test]
    fn tekillestirme_en_yeni_sirada_tutar() {
        let mut d = PanoDeposu::bellek_ici();
        assert!(d.ekle("ilk metin"));
        assert!(d.ekle("ikinci metin"));
        // Aynı en yeni öğe tekrar eklenirse değişmez.
        assert!(!d.ekle("ikinci metin"));
        assert_eq!(d.liste(), vec!["ikinci metin", "ilk metin"]);

        // Daha eski bir öğe tekrar kopyalanırsa en üste taşınır, kopya oluşmaz.
        assert!(d.ekle("ilk metin"));
        assert_eq!(d.liste(), vec!["ilk metin", "ikinci metin"]);
    }

    #[test]
    fn yirmi_kayit_halka_siniri() {
        let mut d = PanoDeposu::bellek_ici();
        for i in 1..=25 {
            assert!(d.ekle(&format!("kayıt numarası {i}")));
        }
        let kayitlar = d.liste();
        assert_eq!(kayitlar.len(), MAX_KAYIT);
        assert_eq!(kayitlar[0], "kayıt numarası 25");
        assert_eq!(kayitlar[MAX_KAYIT - 1], "kayıt numarası 6");
    }

    #[test]
    fn bos_sifre_ve_uzun_metin_kurallari() {
        let mut d = PanoDeposu::bellek_ici();
        assert!(!d.ekle("   \n\t  "));
        assert!(!d.ekle("P@ssw0rd!2026"));
        assert!(!d.ekle("sk-proj-1234567890abcdef"));
        assert!(!d.ekle("password=gizli"));

        // Normal metin ve URL kabul edilir.
        assert!(d.ekle("https://example.com/dokuman?sayfa=2"));

        // 4.000 karakter sınırı Türkçe çok baytlı karakterlerle korunur.
        let uzun = "ğ".repeat(MAX_KARAKTER + 250);
        assert!(d.ekle(&uzun));
        assert_eq!(d.liste()[0].chars().count(), MAX_KARAKTER);
    }

    #[test]
    fn komut_isle_listele_kopyala_ve_temizle() {
        let mut d = PanoDeposu::bellek_ici();
        assert!(komut_isle_ile(&mut d, "/panolar", |_| true).contains("henüz boş"));

        for i in 1..=12 {
            d.ekle(&format!("örnek satır {i} {}", "x".repeat(90)));
        }

        // `/panolar` ve `/panolar listele` en fazla 10 kayıt + 80 karakter önizleme + ipucu verir.
        let cikti = komut_isle_ile(&mut d, "/panolar listele", |_| true);
        assert!(cikti.contains("1. örnek satır 12"));
        assert!(cikti.contains("10. örnek satır 3"));
        assert!(!cikti.contains("11. "));
        assert!(cikti.contains("Geri almak için: /panolar 1"));
        for satir in cikti.lines().filter(|s| s.starts_with("1. ")) {
            let govde = satir.trim_start_matches("1. ");
            assert!(govde.chars().count() <= ONIZLEME_KARAKTER);
        }

        // `/panolar <no>` seçilen kaydı panoya yazar.
        let yazilan = RefCell::new(String::new());
        let sonuc = komut_isle_ile(&mut d, "/panolar 2", |metin| {
            *yazilan.borrow_mut() = metin.to_string();
            true
        });
        assert!(sonuc.starts_with("Panoya kopyalandı (#2): "));
        assert!(yazilan.borrow().starts_with("örnek satır 11"));

        // Geçersiz numara hatası.
        let hata = komut_isle_ile(&mut d, "/panolar 99", |_| true);
        assert!(hata.contains("Geçersiz pano numarası"));

        // `/panolar temizle` geçmişi siler.
        assert_eq!(komut_isle_ile(&mut d, "/panolar temizle", |_| true), "Pano geçmişi temizlendi.");
        assert!(d.liste().is_empty());
    }

    #[test]
    fn izleyici_temiz_durur() {
        let izleyici = PanoIzleyici::baslat();
        drop(izleyici);
    }
}
