//! Pano Geçmişi Yöneticisi (`/panolar`).
//!
//! Son 20 benzersiz ve boş olmayan metin kopyasını bellekte (ve isteğe bağlı olarak
//! `%LOCALAPPDATA%\Ajan\panolar.json` dosyasında) en yeniden eskiye doğru tutar.
//! Arka plan izleyicisi `GetClipboardSequenceNumber()` ile panoyu her 1200 ms'de bir
//! denetler; yalnızca sıra numarası değiştiğinde `CF_UNICODETEXT` okur ve parola
//! benzeri dizgeleri geçmişe almaz.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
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
        let _ = depo.yenile();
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
        // Baska surec listeyi degistirmis olabilir: okuma ve yazma tek kilit altinda.
        let _k = self.kilitle();
        if self.yenile().is_err() {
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
        self.diske_kaydet().is_ok()
    }

    fn temizle(&mut self) -> Result<(), String> {
        let _k = self.kilitle();
        self.kayitlar.clear();
        self.diske_kaydet()
    }

    fn kilitle(&self) -> Option<std::fs::File> {
        self.dosya.as_deref().and_then(crate::dosya::kilitle)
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

    /// Bellek yalniz onbellektir; her islemden once diskteki liste esas alinir.
    /// Dosya var ama okunamiyorsa hata: ustune yazilmamali.
    fn yenile(&mut self) -> Result<(), String> {
        let Some(ref yol) = self.dosya else {
            return Ok(());
        };
        let ham_liste: Vec<String> = match std::fs::read(yol) {
            Ok(b) => serde_json::from_slice(&b).unwrap_or_else(|_| {
                let _ = crate::dosya::bozugu_sakla(yol);
                Vec::new()
            }),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(e) => return Err(format!("Pano geçmişi okunamadı: {e}")),
        };
        self.kayitlar.clear();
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
        Ok(())
    }

    fn diske_kaydet(&self) -> Result<(), String> {
        let Some(ref yol) = self.dosya else {
            return Ok(());
        };
        let json = serde_json::to_string_pretty(&self.kayitlar).map_err(|e| e.to_string())?;
        crate::dosya::atomik_yaz(yol, json).map_err(|e| format!("Pano geçmişi kaydedilemedi: {e}"))
    }
}

fn varsayilan_dosya_yolu() -> Option<PathBuf> {
    crate::veri_klasoru_yolu().map(|d| d.join("Ajan").join("panolar.json"))
}

fn depo() -> &'static Mutex<PanoDeposu> {
    DEPO.get_or_init(|| Mutex::new(PanoDeposu::yeni(varsayilan_dosya_yolu())))
}

static KAYDETME: AtomicUsize = AtomicUsize::new(0);
/// Izleyicinin en son baktigi pano sirasi.
static SON_SIRA: AtomicU32 = AtomicU32::new(0);
/// Tasidigi: baslarken pano sirasi.
pub(crate) struct Kaydetme(u32);
impl Drop for Kaydetme {
    fn drop(&mut self) {
        // Izleyici seyrek bakar: is bittikten sonra uyandiginda gecici metni kullanici kopyasi sanmasin.
        // Basta bakilmamis bir kopya varsa dokunulmaz; geri konan metin odur ve gecmise girmeli.
        let _ = SON_SIRA.compare_exchange(self.0, pano_sira_no(), Ordering::SeqCst, Ordering::SeqCst);
        KAYDETME.fetch_sub(1, Ordering::SeqCst);
    }
}
/// Dönen değer yaşadıkça panoya düşen metin geçmişe alınmaz (dikte denetimi).
pub(crate) fn kaydetme() -> Kaydetme {
    KAYDETME.fetch_add(1, Ordering::SeqCst);
    Kaydetme(pano_sira_no())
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
                SON_SIRA.store(pano_sira_no(), Ordering::SeqCst);
                let dilim_sayisi = (KONTROL_ARALIGI_MS / UYKU_DILIMI_MS).max(1);
                while !dur_is.load(Ordering::Relaxed) {
                    for _ in 0..dilim_sayisi {
                        if dur_is.load(Ordering::Relaxed) {
                            return;
                        }
                        std::thread::sleep(Duration::from_millis(UYKU_DILIMI_MS));
                    }
                    let yeni_sira = pano_sira_no();
                    if KAYDETME.load(Ordering::SeqCst) > 0 {
                        continue;
                    }
                    if yeni_sira != SON_SIRA.swap(yeni_sira, Ordering::SeqCst) {
                        if !crate::kilit::arka_plan_gorevlisi() {
                            continue;
                        }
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
    depo().lock().map(|mut d| d.yenile().map(|()| d.liste()).unwrap_or_default()).unwrap_or_default()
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
    depo.yenile()?;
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
    let kesik = if metin.chars().count() >= MAX_KARAKTER {
        format!("\nUyarı: geçmişte metnin yalnız ilk {MAX_KARAKTER} karakteri saklanıyor; devamı kopyalanmadı.")
    } else {
        String::new()
    };
    Ok(format!("Panoya kopyalandı (#{no}): {}{kesik}", onizleme(&metin, ONIZLEME_KARAKTER)))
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
        return match depo.yenile() {
            Ok(()) => listeyi_bicimle(&depo.kayitlar),
            Err(e) => e,
        };
    }

    if temiz.eq_ignore_ascii_case("temizle") || temiz.eq_ignore_ascii_case("sil") {
        return match depo.temizle() {
            Ok(()) => "Pano geçmişi temizlendi.".into(),
            Err(e) => e,
        };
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

/// Bilinen gizli anahtar / token önekleri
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

/// Çok satırlı metinde: `.env` anahtarı ya da "şifre: ...". `password: String` gibi kod satırı sayılmaz.
fn gizli_satir(satir: &str) -> bool {
    let k = guvenlik::fold(satir.trim());
    let deger = k.split_once(['=', ':']).map_or(k.as_str(), |(_, d)| d).trim().trim_matches(['"', '\'']);
    let anahtar = deger.len() >= 20 && !deger.contains(char::is_whitespace) && GIZLI_ONEKLER.iter().any(|p| deger.starts_with(p));
    let ad = ["sifre:", "sifre=", "sifresi:", "parola:", "parola=", "parolasi:"].iter().any(|a| k.strip_prefix(a).is_some_and(|d| !d.trim().is_empty()));
    anahtar || ad
}

/// Parola, API anahtarı veya özel anahtar benzeri hassas metinleri tespit eder.
pub(crate) fn sifre_benzeri_mi(metin: &str) -> bool {
    let t = metin.trim();
    if t.is_empty() {
        return false;
    }

    // "Şifre:" büyük Ş ile de yazılır.
    let kucuk = guvenlik::fold(t);

    // Özel anahtar blokları (PEM vb.)
    if t.contains("-----BEGIN ") && t.contains("PRIVATE KEY-----") {
        return true;
    }

    // Çok satırlı metin genelde normal metin/kod parçasıdır; açık bir anahtar ya da "şifre: ..." satırı değilse.
    if t.contains('\n') || t.contains('\r') {
        return t.lines().any(gizli_satir);
    }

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

/// Panoda ne var; ustune yazmadan once bakilir.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum PanoIcerigi {
    Bos,
    /// `gizli`: kopyalayan program "gecmise alma" isareti koymus.
    Metin { metin: String, gizli: bool },
    /// Resim, dosya gibi geri konamayacak icerik.
    Baska,
    Okunamadi,
}

#[cfg(windows)]
mod win_pano {
    use super::PanoIcerigi;
    use std::ffi::c_void;
    use std::time::Duration;

    const CF_UNICODETEXT: u32 = 13;
    const CF_HDROP: u32 = 15;
    const GMEM_MOVEABLE: u32 = 0x0002;

    #[link(name = "user32")]
    extern "system" {
        fn GetClipboardSequenceNumber() -> u32;
        fn OpenClipboard(hwnd_new_owner: *mut c_void) -> i32;
        fn CloseClipboard() -> i32;
        fn EmptyClipboard() -> i32;
        fn CountClipboardFormats() -> i32;
        fn IsClipboardFormatAvailable(format: u32) -> i32;
        fn GetClipboardData(format: u32) -> *mut c_void;
        fn RegisterClipboardFormatW(ad: *const u16) -> u32;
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

    fn bicim(ad: &str) -> u32 {
        let g: Vec<u16> = ad.encode_utf16().chain(std::iter::once(0)).collect();
        unsafe { RegisterClipboardFormatW(g.as_ptr()) }
    }

    /// Parola yoneticilerinin koydugu "gecmise alma" isaretleri. Pano acikken cagrilir.
    unsafe fn kaydedilmesin() -> bool {
        let var = |ad: &str| {
            let b = bicim(ad);
            b != 0 && IsClipboardFormatAvailable(b) != 0
        };
        if var("ExcludeClipboardContentFromMonitorProcessing") || var("Clipboard Viewer Ignore") {
            return true;
        }
        // Bu bicim DWORD tasir: 0 almayin, 1 alabilirsiniz. Okunamazsa alinmaz.
        if !var("CanIncludeInClipboardHistory") {
            return false;
        }
        let h = GetClipboardData(bicim("CanIncludeInClipboardHistory"));
        if h.is_null() || GlobalSize(h) < 4 {
            return true;
        }
        let p = GlobalLock(h) as *const u32;
        if p.is_null() {
            return true;
        }
        let izin = p.read_unaligned() != 0;
        let _ = GlobalUnlock(h);
        !izin
    }

    /// Pano acikken cagrilir.
    unsafe fn acik_metin() -> Option<String> {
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

    pub fn metin_oku() -> Option<String> {
        let _kilit = PanoKilidi::ac()?;
        unsafe {
            if IsClipboardFormatAvailable(CF_UNICODETEXT) == 0 || kaydedilmesin() {
                return None;
            }
            acik_metin()
        }
    }

    pub fn icerik() -> PanoIcerigi {
        unsafe {
            if CountClipboardFormats() == 0 {
                return PanoIcerigi::Bos;
            }
            let Some(_kilit) = PanoKilidi::ac() else {
                return PanoIcerigi::Okunamadi;
            };
            if IsClipboardFormatAvailable(CF_HDROP) != 0 || IsClipboardFormatAvailable(CF_UNICODETEXT) == 0 {
                return PanoIcerigi::Baska;
            }
            let gizli = kaydedilmesin();
            acik_metin().map_or(PanoIcerigi::Okunamadi, |metin| PanoIcerigi::Metin { metin, gizli })
        }
    }

    /// Metnin yanindaki bicimli kopyalar (Word, Excel, tarayici). Cok buyukse alinmaz.
    pub fn ek_bicimler() -> Vec<(u32, Vec<u8>)> {
        const EN_COK: usize = 16 << 20;
        let Some(_kilit) = PanoKilidi::ac() else {
            return Vec::new();
        };
        let mut v = Vec::new();
        for ad in ["HTML Format", "Rich Text Format", "XML Spreadsheet", "Biff12", "Biff8", "Csv"] {
            unsafe {
                let b = bicim(ad);
                if b == 0 || IsClipboardFormatAvailable(b) == 0 {
                    continue;
                }
                let h = GetClipboardData(b);
                if h.is_null() {
                    continue;
                }
                let boy = GlobalSize(h);
                let p = GlobalLock(h) as *const u8;
                if p.is_null() {
                    continue;
                }
                if boy > 0 && boy <= EN_COK {
                    v.push((b, std::slice::from_raw_parts(p, boy).to_vec()));
                }
                let _ = GlobalUnlock(h);
            }
        }
        v
    }

    /// Pano acikken cagrilir; veri panoya devredilir.
    unsafe fn koy(bicim: u32, veri: &[u8]) -> bool {
        let hmem = GlobalAlloc(GMEM_MOVEABLE, veri.len());
        if hmem.is_null() {
            return false;
        }
        let dst = GlobalLock(hmem) as *mut u8;
        if dst.is_null() {
            let _ = GlobalFree(hmem);
            return false;
        }
        std::ptr::copy_nonoverlapping(veri.as_ptr(), dst, veri.len());
        let _ = GlobalUnlock(hmem);
        if SetClipboardData(bicim, hmem).is_null() {
            let _ = GlobalFree(hmem);
            return false;
        }
        true
    }

    /// `gizli`: metin "gecmise alma" isaretleriyle birlikte konur.
    pub fn metin_yaz(metin: &str, gizli: bool, ek: &[(u32, Vec<u8>)]) -> bool {
        let utf16: Vec<u8> =
            metin.encode_utf16().chain(std::iter::once(0)).flat_map(u16::to_le_bytes).collect();
        let Some(_kilit) = PanoKilidi::ac() else {
            return false;
        };
        unsafe {
            if EmptyClipboard() == 0 {
                return false;
            }
            if gizli {
                for ad in ["ExcludeClipboardContentFromMonitorProcessing", "CanIncludeInClipboardHistory"] {
                    // Isaret konamadiysa parola isaretsiz birakilmaz.
                    if !koy(bicim(ad), &0u32.to_le_bytes()) {
                        return false;
                    }
                }
            }
            // Ek bicim konamazsa duz metin yine geri gelir.
            let tamam = koy(CF_UNICODETEXT, &utf16);
            for (b, veri) in ek {
                koy(*b, veri);
            }
            tamam
        }
    }
}

#[cfg(windows)]
pub(crate) fn pano_sira_no() -> u32 {
    win_pano::sira_no()
}

#[cfg(windows)]
fn pano_metin_oku() -> Option<String> {
    win_pano::metin_oku()
}

#[cfg(windows)]
fn pano_metin_yaz(metin: &str) -> bool {
    win_pano::metin_yaz(metin, false, &[])
}

#[cfg(windows)]
pub(crate) fn pano_icerigi() -> PanoIcerigi {
    win_pano::icerik()
}

#[cfg(not(windows))]
pub(crate) fn pano_icerigi() -> PanoIcerigi {
    match pano_metin_oku() {
        Some(metin) if !metin.is_empty() => PanoIcerigi::Metin { metin, gizli: false },
        _ => PanoIcerigi::Bos,
    }
}

/// Alinan icerigi geri koyar.
#[cfg(windows)]
pub(crate) fn pano_geri_koy(metin: &str, gizli: bool, ek: &[(u32, Vec<u8>)]) -> bool {
    win_pano::metin_yaz(metin, gizli, ek)
}

#[cfg(windows)]
pub(crate) fn pano_ek_bicimler() -> Vec<(u32, Vec<u8>)> {
    win_pano::ek_bicimler()
}

#[cfg(not(windows))]
pub(crate) fn pano_ek_bicimler() -> Vec<(u32, Vec<u8>)> {
    Vec::new()
}

#[cfg(not(windows))]
pub(crate) fn pano_geri_koy(metin: &str, _gizli: bool, _ek: &[(u32, Vec<u8>)]) -> bool {
    pano_metin_yaz(metin)
}

#[cfg(not(windows))]
pub(crate) fn pano_sira_no() -> u32 {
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

        for m in ["Şifre: benimparolam", "ŞİFRE=123456", "PORT=80\nOPENAI_API_KEY=sk-proj-1234567890abcdef", "kullanıcı: ali\nŞifre: mavi12"] {
            assert!(!d.ekle(m), "{m}");
        }
        for m in ["struct A {\n    password: String,\n}", "bir\niki", "Şifremi unuttum\nne yapmalıyım"] {
            assert!(d.ekle(m), "{m}");
        }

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
    fn baska_surecin_temizledigi_liste_geri_yazilmaz() {
        let d = std::env::temp_dir().join(format!("ajan-panolar-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let yol = d.join("panolar.json");
        // Iki depo iki sureci temsil eder.
        let mut uygulama = PanoDeposu::yeni(Some(yol.clone()));
        assert!(uygulama.ekle("bir") && uygulama.ekle("iki"));
        let mut komut = PanoDeposu::yeni(Some(yol.clone()));
        assert_eq!(komut_isle_ile(&mut komut, "temizle", |_| true), "Pano geçmişi temizlendi.");

        assert!(komut_isle_ile(&mut uygulama, "", |_| true).contains("henüz boş"));
        assert!(komut_isle_ile(&mut uygulama, "1", |_| panic!("silinen kayit kopyalandi")).contains("boş"));
        assert!(uygulama.ekle("üç"));
        assert_eq!(PanoDeposu::yeni(Some(yol.clone())).liste(), ["üç"]);
        // Digerinin ekledigi de korunur.
        assert!(komut.ekle("dört") && uygulama.ekle("beş"));
        assert_eq!(uygulama.liste(), ["beş", "dört", "üç"]);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    #[cfg(windows)]
    fn okunamayan_gecmisin_ustune_yazilmaz() {
        let d = std::env::temp_dir().join(format!("ajan-panolar-kilitli-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let yol = d.join("panolar.json");
        let mut depo = PanoDeposu::yeni(Some(yol.clone()));
        assert!(depo.ekle("eski"));
        let tutan = crate::dosya::testler::okunamaz_yap(&yol);
        assert!(!depo.ekle("yeni"));
        assert!(komut_isle_ile(&mut depo, "", |_| true).contains("okunamadı"));
        drop(tutan);
        assert_eq!(PanoDeposu::yeni(Some(yol)).liste(), ["eski"]);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn izleyici_temiz_durur() {
        let izleyici = PanoIzleyici::baslat();
        drop(izleyici);
    }
}
