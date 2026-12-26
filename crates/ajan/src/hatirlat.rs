//! Yerel hatırlatıcı ve zamanlayıcı (`/hatirlat`).
//! Türkçe göreli süreleri (`25 dk`, `10 sn`, `2 saat`) ve saat biçimini (`18:30`, `09:00`)
//! çözer, etkin kayıtları `%LOCALAPPDATA%\Ajan\hatirlaticilar.json` dosyasında saklar
//! ve arka plan iş parçacığıyla zamanı gelenleri bildirir.

use guvenlik::fold;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const KONTROL_ARALIGI_MS: u64 = 2_000;
const BOSTA_ARALIK_MS: u64 = 8_000;
const UYKU_DILIMI_MS: u64 = 200;
const KULLANIM_ORNEK: &str =
    "Örnekler: `/hatirlat 25 dk mola`, `/hatirlat 10 sn test`, `/hatirlat 2 saat toplantı`, `/hatirlat 18:30 ders`";

static DOSYA_KILIDI: Mutex<()> = Mutex::new(());
/// Yeni kayit bostaki uzun uykuyu keser; "5 sn" gecikmesin.
static YENI: AtomicBool = AtomicBool::new(false);

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Hatirlatma {
    pub id: u64,
    pub tetik_unix: u64,
    pub mesaj: String,
}

/// Arka planda her 2 saniyede bir etkin hatırlatıcıları kontrol eden zamanlayıcı.
pub struct Hatirlatici {
    dur: Arc<AtomicBool>,
    _is: Option<JoinHandle<()>>,
}

impl Hatirlatici {
    /// Varsayılan `%LOCALAPPDATA%\Ajan\hatirlaticilar.json` dosyasıyla izlemeyi başlatır.
    pub fn baslat(bildir: Arc<dyn Fn(&str) + Send + Sync>) -> Self {
        match dosya_yolu() {
            Some(yol) => Self::baslat_kosulla(yol, bildir, crate::kilit::arka_plan_gorevlisi),
            None => Self { dur: Arc::new(AtomicBool::new(true)), _is: None },
        }
    }

    /// Belirtilen JSON dosya yoluyla arka plan izleme iş parçacığını başlatır.
    #[allow(dead_code)]
    pub fn baslat_yolla(yol: PathBuf, bildir: Arc<dyn Fn(&str) + Send + Sync>) -> Self {
        Self::baslat_kosulla(yol, bildir, || true)
    }

    /// `gorevli` yanlissa hatirlatma alinmaz; onu masaustu ornegi gosterir.
    fn baslat_kosulla(yol: PathBuf, bildir: Arc<dyn Fn(&str) + Send + Sync>, gorevli: fn() -> bool) -> Self {
        let dur = Arc::new(AtomicBool::new(false));
        let dur_is = dur.clone();
        let is = std::thread::Builder::new()
            .name("hatirlatici".into())
            .spawn(move || {
                let aktif_dilim = (KONTROL_ARALIGI_MS / UYKU_DILIMI_MS).max(1);
                let bosta_dilim = (BOSTA_ARALIK_MS / UYKU_DILIMI_MS).max(1);
                let mut calinan = Vec::new();
                while !dur_is.load(Ordering::Relaxed) {
                    let (tetiklenenler, etkin_var) = if gorevli() {
                        tetiklenenleri_al_durumla(&yol, simdi_unix(), &mut calinan)
                    } else {
                        (Vec::new(), false)
                    };
                    for h in tetiklenenler {
                        bildir(&format!("⏰ Hatırlatma: {}", h.mesaj));
                    }
                    let dilim_sayisi = if etkin_var { aktif_dilim } else { bosta_dilim };
                    for _ in 0..dilim_sayisi {
                        if dur_is.load(Ordering::Relaxed) || YENI.swap(false, Ordering::Relaxed) {
                            break;
                        }
                        std::thread::sleep(Duration::from_millis(UYKU_DILIMI_MS));
                    }
                }
            })
            .ok();
        Self { dur, _is: is }
    }

    /// Arka plan izleme döngüsünü durdurur.
    #[allow(dead_code)]
    pub fn durdur(&self) {
        self.dur.store(true, Ordering::SeqCst);
    }
}

impl Drop for Hatirlatici {
    fn drop(&mut self) {
        self.durdur();
    }
}

#[allow(dead_code)]
pub fn dosya_yolu() -> Option<PathBuf> {
    crate::veri_klasoru_yolu()
        .map(|d| d.join("Ajan").join("hatirlaticilar.json"))
}

fn simdi_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

#[cfg(windows)]
fn yerel_saat_simdi() -> (u32, u32, u32) {
    #[repr(C)]
    #[allow(dead_code)]
    struct SystemTimeWin {
        year: u16,
        month: u16,
        day_of_week: u16,
        day: u16,
        hour: u16,
        minute: u16,
        second: u16,
        milliseconds: u16,
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetLocalTime(lp_system_time: *mut SystemTimeWin);
    }
    let mut st = SystemTimeWin {
        year: 0,
        month: 0,
        day_of_week: 0,
        day: 0,
        hour: 0,
        minute: 0,
        second: 0,
        milliseconds: 0,
    };
    unsafe {
        GetLocalTime(&mut st);
    }
    (st.hour as u32, st.minute as u32, st.second as u32)
}

#[cfg(not(windows))]
pub(crate) fn yerel_saat_simdi() -> (u32, u32, u32) {
    let simdi = simdi_unix() as i64;
    #[repr(C)]
    #[allow(dead_code)]
    struct Tm {
        tm_sec: i32,
        tm_min: i32,
        tm_hour: i32,
        tm_mday: i32,
        tm_mon: i32,
        tm_year: i32,
        tm_wday: i32,
        tm_yday: i32,
        tm_isdst: i32,
        tm_gmtoff: isize,
        tm_zone: *const i8,
    }
    extern "C" {
        fn localtime_r(timep: *const i64, result: *mut Tm) -> *mut Tm;
    }
    let mut tm = Tm {
        tm_sec: 0,
        tm_min: 0,
        tm_hour: 0,
        tm_mday: 0,
        tm_mon: 0,
        tm_year: 0,
        tm_wday: 0,
        tm_yday: 0,
        tm_isdst: 0,
        tm_gmtoff: 0,
        tm_zone: std::ptr::null(),
    };
    unsafe {
        if !localtime_r(&simdi, &mut tm).is_null() {
            return (tm.tm_hour as u32, tm.tm_min as u32, tm.tm_sec as u32);
        }
    }
    let gun_sn = (simdi_unix() % 86_400) as u32;
    (gun_sn / 3600, (gun_sn % 3600) / 60, gun_sn % 60)
}

fn birim_saniye(birim: &str) -> Option<u64> {
    match fold(birim).as_str() {
        "sn" | "saniye" | "s" => Some(1),
        "dk" | "dakika" | "d" => Some(60),
        "saat" | "sa" | "h" => Some(3600),
        _ => None,
    }
}

/// Türkçe göreli süre (`25 dk mola`, `10 sn test`, `2 saat toplantı`) veya
/// saat (`18:30 ders`, `09:00 sınav`) girdisini `(tetik_unix, mesaj)` çiftine çevirir.
#[allow(dead_code)]
pub fn sure_coz(arg: &str) -> Result<(u64, String), String> {
    sure_coz_referansla(arg, simdi_unix(), yerel_saat_simdi())
}

fn sure_coz_referansla(
    arg: &str,
    simdi: u64,
    yerel_saat: (u32, u32, u32),
) -> Result<(u64, String), String> {
    let t = arg.trim();
    if t.is_empty() {
        return Err(format!("Süre veya saat belirtilmedi. {KULLANIM_ORNEK}"));
    }

    let (ilk, kalan) = t
        .split_once(char::is_whitespace)
        .map_or((t, ""), |(a, b)| (a, b.trim()));

    // 1. Saat biçimi: HH:MM veya H:MM (aynı gün / ertesi gün)
    if let Some((saat_s, dk_s)) = ilk.split_once(':') {
        if !dk_s.contains(':') && dk_s.len() == 2 {
            let Ok(saat) = saat_s.parse::<u32>() else {
                return Err(format!("Geçersiz saat: `{ilk}`. {KULLANIM_ORNEK}"));
            };
            let Ok(dk) = dk_s.parse::<u32>() else {
                return Err(format!("Geçersiz dakika: `{ilk}`. {KULLANIM_ORNEK}"));
            };
            if saat >= 24 || dk >= 60 {
                return Err(format!("Saat 00:00-23:59 aralığında olmalıdır: `{ilk}`."));
            }
            let simdi_gun_sn = yerel_saat.0 * 3600 + yerel_saat.1 * 60 + yerel_saat.2;
            let hedef_gun_sn = saat * 3600 + dk * 60;
            let fark_sn = if hedef_gun_sn > simdi_gun_sn {
                hedef_gun_sn - simdi_gun_sn
            } else {
                86_400 - simdi_gun_sn + hedef_gun_sn
            };
            let mesaj = if kalan.is_empty() { "Hatırlatma" } else { kalan };
            return Ok((simdi.saturating_add(fark_sn as u64), mesaj.to_string()));
        }
        return Err(format!("Geçersiz saat biçimi: `{ilk}`. Örnek: `18:30 ders`"));
    }

    // 2. Ayrık göreli süre: `<sayı> <birim> [mesaj]`
    if let Ok(sayi) = ilk.parse::<u64>() {
        if sayi == 0 {
            return Err("Süre 0'dan büyük olmalıdır.".into());
        }
        let (birim, mesaj_kalan) = kalan
            .split_once(char::is_whitespace)
            .map_or((kalan, ""), |(a, b)| (a, b.trim()));
        if birim.is_empty() {
            return Err(format!("Süre birimi eksik (`sn`, `dk`, `saat`). {KULLANIM_ORNEK}"));
        }
        let Some(carpan) = birim_saniye(birim) else {
            return Err(format!(
                "Bilinmeyen süre birimi: `{birim}` (`sn`, `dk`, `saat` kullanın)."
            ));
        };
        let ek_sn = sayi.checked_mul(carpan).ok_or("Süre çok büyük.")?;
        let mesaj = if mesaj_kalan.is_empty() { "Hatırlatma" } else { mesaj_kalan };
        return Ok((simdi.saturating_add(ek_sn), mesaj.to_string()));
    }

    // 3. Bitişik göreli süre: `25dk mola`, `10sn test`, `2saat toplantı`
    let rakam_sonu = ilk
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(ilk.len());
    if rakam_sonu > 0 && rakam_sonu < ilk.len() {
        let sayi_s = &ilk[..rakam_sonu];
        let birim_s = &ilk[rakam_sonu..];
        if let (Ok(sayi), Some(carpan)) = (sayi_s.parse::<u64>(), birim_saniye(birim_s)) {
            if sayi == 0 {
                return Err("Süre 0'dan büyük olmalıdır.".into());
            }
            let ek_sn = sayi.checked_mul(carpan).ok_or("Süre çok büyük.")?;
            let mesaj = if kalan.is_empty() { "Hatırlatma" } else { kalan };
            return Ok((simdi.saturating_add(ek_sn), mesaj.to_string()));
        }
    }

    Err(format!("Geçersiz süre veya saat: `{t}`. {KULLANIM_ORNEK}"))
}

fn yukle_kilitsiz(yol: &Path) -> Result<Vec<Hatirlatma>, String> {
    crate::dosya::json_liste(yol)
}

fn kaydet_kilitsiz(yol: &Path, liste: &[Hatirlatma]) -> Result<(), String> {
    let veri = serde_json::to_string_pretty(liste).map_err(|e| e.to_string())?;
    crate::dosya::atomik_yaz(yol, veri).map_err(|e| format!("Hatırlatıcılar kaydedilemedi: {e}"))
}

fn sirala(liste: &mut [Hatirlatma]) {
    liste.sort_by_key(|h| (h.tetik_unix, h.id));
}

fn listele_yoldan(yol: &Path) -> Vec<Hatirlatma> {
    let _k = DOSYA_KILIDI.lock().unwrap_or_else(|e| e.into_inner());
    let mut liste = yukle_kilitsiz(yol).unwrap_or_default();
    sirala(&mut liste);
    liste
}

fn ekle_yola(yol: &Path, tetik_unix: u64, mesaj: &str) -> Result<Hatirlatma, String> {
    let _k = DOSYA_KILIDI.lock().unwrap_or_else(|e| e.into_inner());
    let _s = crate::dosya::kilitle(yol);
    let mut liste = yukle_kilitsiz(yol)?;
    let yeni_id = liste.iter().map(|h| h.id).max().unwrap_or(0) + 1;
    let kayit = Hatirlatma {
        id: yeni_id,
        tetik_unix,
        mesaj: mesaj.to_string(),
    };
    liste.push(kayit.clone());
    sirala(&mut liste);
    kaydet_kilitsiz(yol, &liste)?;
    YENI.store(true, Ordering::Relaxed);
    Ok(kayit)
}

fn sil_yoldan(yol: &Path, id: u64) -> Result<Hatirlatma, String> {
    let _k = DOSYA_KILIDI.lock().unwrap_or_else(|e| e.into_inner());
    let _s = crate::dosya::kilitle(yol);
    let mut liste = yukle_kilitsiz(yol)?;
    let Some(pos) = liste.iter().position(|h| h.id == id) else {
        return Err(format!("#{id} numaralı hatırlatıcı bulunamadı."));
    };
    let silinen = liste.remove(pos);
    kaydet_kilitsiz(yol, &liste)?;
    Ok(silinen)
}

fn temizle_yoldan(yol: &Path) -> Result<usize, String> {
    let _k = DOSYA_KILIDI.lock().unwrap_or_else(|e| e.into_inner());
    let _s = crate::dosya::kilitle(yol);
    let liste = yukle_kilitsiz(yol)?;
    let adet = liste.len();
    if adet > 0 {
        kaydet_kilitsiz(yol, &[])?;
    }
    Ok(adet)
}

/// Zamanı gelmiş (`tetik_unix <= simdi`) hatırlatıcıları diskten çıkarır ve
/// kalan etkin hatırlatıcı olup olmadığını döner.
/// Diskten çıkarılamayanlar `calinan` listesinde tutulur ki bu süreçte yeniden çalmasın.
fn tetiklenenleri_al_durumla(
    yol: &Path,
    simdi: u64,
    calinan: &mut Vec<Hatirlatma>,
) -> (Vec<Hatirlatma>, bool) {
    let _k = DOSYA_KILIDI.lock().unwrap_or_else(|e| e.into_inner());
    if !yol.exists() {
        return (Vec::new(), false);
    }
    let _s = crate::dosya::kilitle(yol);
    let Ok(liste) = yukle_kilitsiz(yol) else { return (Vec::new(), true) };
    if liste.is_empty() {
        return (Vec::new(), false);
    }
    let (mut tetiklenen, mut kalan): (Vec<_>, Vec<_>) =
        liste.into_iter().partition(|h| h.tetik_unix <= simdi);
    let etkin_var = !kalan.is_empty();
    if !tetiklenen.is_empty() {
        sirala(&mut tetiklenen);
        sirala(&mut kalan);
        let kaydedildi = kaydet_kilitsiz(yol, &kalan);
        tetiklenen.retain(|h| !calinan.contains(h));
        match kaydedildi {
            Ok(()) => calinan.clear(),
            Err(e) => {
                if !tetiklenen.is_empty() {
                    eprintln!("{e}");
                }
                calinan.extend(tetiklenen.iter().cloned());
            }
        }
    }
    (tetiklenen, etkin_var)
}

#[cfg(test)]
fn tetiklenenleri_al(yol: &Path, simdi: u64) -> Vec<Hatirlatma> {
    tetiklenenleri_al_durumla(yol, simdi, &mut Vec::new()).0
}

#[allow(dead_code)]
pub fn listele() -> Vec<Hatirlatma> {
    dosya_yolu().map_or_else(Vec::new, |p| listele_yoldan(&p))
}

#[allow(dead_code)]
pub fn ekle(tetik_unix: u64, mesaj: &str) -> Result<Hatirlatma, String> {
    let yol = dosya_yolu().ok_or("LOCALAPPDATA bulunamadı")?;
    ekle_yola(&yol, tetik_unix, mesaj)
}

#[allow(dead_code)]
pub fn sil(id: u64) -> Result<Hatirlatma, String> {
    let yol = dosya_yolu().ok_or("LOCALAPPDATA bulunamadı")?;
    sil_yoldan(&yol, id)
}

#[allow(dead_code)]
pub fn temizle() -> Result<usize, String> {
    let yol = dosya_yolu().ok_or("LOCALAPPDATA bulunamadı")?;
    temizle_yoldan(&yol)
}

fn kalan_metni(tetik_unix: u64, simdi: u64) -> String {
    let fark = tetik_unix.saturating_sub(simdi);
    if fark == 0 {
        return "şimdi".into();
    }
    if fark < 60 {
        return format!("< 1 dk ({fark} sn)");
    }
    let top_dk = (fark + 59) / 60;
    if top_dk < 60 {
        return format!("{top_dk} dk");
    }
    let saat = top_dk / 60;
    let dk = top_dk % 60;
    if dk == 0 {
        format!("{saat} saat")
    } else {
        format!("{saat} saat {dk} dk")
    }
}

fn oneki_soy(arg: &str) -> &str {
    let t = arg.trim();
    let (ilk, kalan) = t.split_once(char::is_whitespace).unwrap_or((t, ""));
    if fold(ilk) == "/hatirlat" { kalan.trim() } else { t }
}

/// `/hatirlat` komutunu işler:
/// - `/hatirlat` veya `/hatirlat listele`: etkin hatırlatıcıları kalan süreleriyle listeler.
/// - `/hatirlat sil <id>`: ilgili hatırlatıcıyı iptal eder.
/// - `/hatirlat temizle`: tüm hatırlatıcıları temizler.
/// - `/hatirlat <süre/saat> <mesaj>`: yeni hatırlatıcı ekler.
pub fn komut_isle(arg: &str) -> String {
    let Some(yol) = dosya_yolu() else {
        return "LOCALAPPDATA bulunamadı.".into();
    };
    komut_isle_yolla(&yol, arg, simdi_unix(), yerel_saat_simdi())
}

fn komut_isle_yolla(
    yol: &Path,
    arg: &str,
    simdi: u64,
    yerel_saat: (u32, u32, u32),
) -> String {
    let t = oneki_soy(arg);
    let sade = fold(t);
    if matches!(sade.as_str(), "" | "listele" | "liste") {
        let liste = listele_yoldan(yol);
        if liste.is_empty() {
            return format!("Etkin hatırlatıcı yok. {KULLANIM_ORNEK}");
        }
        let mut s = String::from("**Etkin hatırlatıcılar:**\n");
        for h in liste {
            s.push_str(&format!(
                "- **#{}** ({} kaldı): {}\n",
                h.id,
                kalan_metni(h.tetik_unix, simdi),
                h.mesaj
            ));
        }
        return s.trim_end().to_string();
    }

    if sade == "temizle" {
        return match temizle_yoldan(yol) {
            Ok(0) => "Silinecek etkin hatırlatıcı yok.".into(),
            Ok(n) => format!("{n} hatırlatıcı temizlendi."),
            Err(e) => e,
        };
    }

    let (ilk, kalan) = t
        .split_once(char::is_whitespace)
        .map_or((t, ""), |(a, b)| (a, b.trim()));
    if matches!(fold(ilk).as_str(), "sil" | "iptal") {
        let id_s = kalan.trim_start_matches('#');
        let Ok(id) = id_s.parse::<u64>() else {
            return "Örnek: `/hatirlat sil 1`".into();
        };
        return match sil_yoldan(yol, id) {
            Ok(h) => format!("Hatırlatıcı iptal edildi: **#{}** ({})", h.id, h.mesaj),
            Err(e) => e,
        };
    }

    match sure_coz_referansla(t, simdi, yerel_saat) {
        Ok((tetik_unix, mesaj)) => match ekle_yola(yol, tetik_unix, &mesaj) {
            Ok(h) => format!(
                "⏰ Hatırlatıcı kuruldu (**#{}**, {} sonra): {}",
                h.id,
                kalan_metni(h.tetik_unix, simdi),
                h.mesaj
            ),
            Err(e) => e,
        },
        Err(e) => e,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    fn gecici_yol(ad: &str) -> PathBuf {
        static SAYAC: AtomicUsize = AtomicUsize::new(0);
        let n = SAYAC.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir().join(format!(
            "ajan_hatirlat_test_{}_{}_{}.json",
            std::process::id(),
            ad,
            n
        ))
    }

    #[test]
    fn goreli_sureler_cozulur() {
        let simdi = 1_700_000_000;
        let saat = (14, 0, 0);

        let (t, m) = sure_coz_referansla("25 dk mola", simdi, saat).unwrap();
        assert_eq!(t, simdi + 25 * 60);
        assert_eq!(m, "mola");

        let (t, m) = sure_coz_referansla("10 sn test", simdi, saat).unwrap();
        assert_eq!(t, simdi + 10);
        assert_eq!(m, "test");

        let (t, m) = sure_coz_referansla("1 saat toplantı", simdi, saat).unwrap();
        assert_eq!(t, simdi + 3600);
        assert_eq!(m, "toplantı");

        let (t, m) = sure_coz_referansla("2 saat büyük toplantı", simdi, saat).unwrap();
        assert_eq!(t, simdi + 7200);
        assert_eq!(m, "büyük toplantı");

        // Bitişik biçim
        let (t, m) = sure_coz_referansla("15dk kahve", simdi, saat).unwrap();
        assert_eq!(t, simdi + 15 * 60);
        assert_eq!(m, "kahve");
    }

    #[test]
    fn saat_bicimi_ayni_ve_ertesi_gun_cozulur() {
        let simdi = 1_700_000_000;
        let saat = (14, 20, 30);

        // Aynı gün: 18:30 (4 saat 9 dk 30 sn sonra)
        let (t, m) = sure_coz_referansla("18:30 ders", simdi, saat).unwrap();
        assert_eq!(t, simdi + 4 * 3600 + 9 * 60 + 30);
        assert_eq!(m, "ders");

        // Ertesi gün: 09:00 (18 saat 39 dk 30 sn sonra)
        let (t, m) = sure_coz_referansla("09:00 sınav", simdi, saat).unwrap();
        assert_eq!(t, simdi + 18 * 3600 + 39 * 60 + 30);
        assert_eq!(m, "sınav");
    }

    #[test]
    fn gecersiz_girdiler_reddedilir() {
        let simdi = 1_700_000_000;
        let saat = (10, 0, 0);

        assert!(sure_coz_referansla("", simdi, saat).is_err());
        assert!(sure_coz_referansla("0 dk mola", simdi, saat).is_err());
        assert!(sure_coz_referansla("25 hafta tatil", simdi, saat).is_err());
        assert!(sure_coz_referansla("25:00 ders", simdi, saat).is_err());
        assert!(sure_coz_referansla("12:60 ders", simdi, saat).is_err());
    }

    #[test]
    fn crud_ve_tetikleme_calisir() {
        let yol = gecici_yol("crud");
        let _ = std::fs::remove_file(&yol);

        let h1 = ekle_yola(&yol, 1000, "ilk").unwrap();
        let h2 = ekle_yola(&yol, 2000, "ikinci").unwrap();
        let h3 = ekle_yola(&yol, 1500, "ortanca").unwrap();
        assert_eq!(h1.id, 1);
        assert_eq!(h2.id, 2);
        assert_eq!(h3.id, 3);

        // Listeleme zamana göre sıralı gelir
        let liste = listele_yoldan(&yol);
        assert_eq!(liste.len(), 3);
        assert_eq!(liste[0].id, 1);
        assert_eq!(liste[1].id, 3);
        assert_eq!(liste[2].id, 2);

        // Silme
        let silinen = sil_yoldan(&yol, 3).unwrap();
        assert_eq!(silinen.mesaj, "ortanca");
        assert!(sil_yoldan(&yol, 99).is_err());
        assert_eq!(listele_yoldan(&yol).len(), 2);

        // Zamanı gelenler diskten çıkarılır, gelecek olanlar kalır
        let tetiklenen = tetiklenenleri_al(&yol, 1200);
        assert_eq!(tetiklenen.len(), 1);
        assert_eq!(tetiklenen[0].id, 1);
        let kalan = listele_yoldan(&yol);
        assert_eq!(kalan.len(), 1);
        assert_eq!(kalan[0].id, 2);

        // Temizle
        assert_eq!(temizle_yoldan(&yol).unwrap(), 1);
        assert!(listele_yoldan(&yol).is_empty());

        let _ = std::fs::remove_file(&yol);
    }

    #[test]
    #[cfg(windows)]
    fn kaydedilemeyen_hatirlatma_bir_kez_calar() {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_SHARE_READ: u32 = 1;
        let yol = gecici_yol("kilitli");
        ekle_yola(&yol, 1000, "mola").unwrap();
        ekle_yola(&yol, 1100, "ders").unwrap();
        // Dosya okunur ama yerine yenisi konamaz.
        let tutan = std::fs::OpenOptions::new().read(true).share_mode(FILE_SHARE_READ).open(&yol).unwrap();
        let mut calinan = Vec::new();
        let mut cal = |simdi| -> Vec<u64> {
            tetiklenenleri_al_durumla(&yol, simdi, &mut calinan).0.iter().map(|h| h.id).collect()
        };
        assert_eq!(cal(1050), [1]);
        assert!(cal(1052).is_empty(), "ayni hatirlatma yeniden caldi");
        assert_eq!(cal(1100), [2]);
        assert!(cal(1102).is_empty());
        assert_eq!(listele_yoldan(&yol).len(), 2);
        // Dosya acilinca calinanlar sessizce silinir, yenisi normal calar.
        drop(tutan);
        assert!(cal(1104).is_empty());
        assert!(listele_yoldan(&yol).is_empty());
        ekle_yola(&yol, 1200, "yeni").unwrap();
        assert_eq!(cal(1200), [1]);
        let _ = std::fs::remove_file(&yol);
    }

    #[test]
    fn komut_isle_akisini_dogrular() {
        let yol = gecici_yol("komut");
        let _ = std::fs::remove_file(&yol);
        let simdi = 1_700_000_000;
        let saat = (12, 0, 0);

        let bos = komut_isle_yolla(&yol, "", simdi, saat);
        assert!(bos.contains("Etkin hatırlatıcı yok"));

        let eklendi = komut_isle_yolla(&yol, "25 dk mola", simdi, saat);
        assert!(eklendi.contains("#1"));
        assert!(eklendi.contains("25 dk"));
        assert!(eklendi.contains("mola"));

        let liste = komut_isle_yolla(&yol, "listele", simdi, saat);
        assert!(liste.contains("#1"));
        assert!(liste.contains("25 dk kaldı"));

        let silindi = komut_isle_yolla(&yol, "sil 1", simdi, saat);
        assert!(silindi.contains("iptal edildi"));
        assert!(listele_yoldan(&yol).is_empty());

        let _ = komut_isle_yolla(&yol, "10 sn test", simdi, saat);
        let temiz = komut_isle_yolla(&yol, "temizle", simdi, saat);
        assert!(temiz.contains("1 hatırlatıcı temizlendi"));

        for (komut, beklenen) in [
            ("/HATIRLAT 10 SANİYE test", "#1"), ("/Hatırlat 5 DAKİKA mola", "#2"), ("LİSTELE", "mola"), ("SİL 1", "iptal edildi"),
            ("İPTAL #2", "iptal edildi"), ("TEMİZLE", "Silinecek etkin"), ("/hatirlatma 5 dk", "Geçersiz süre"),
        ] {
            let y = komut_isle_yolla(&yol, komut, simdi, saat);
            assert!(y.contains(beklenen), "{komut}: {y}");
        }

        let _ = std::fs::remove_file(&yol);
    }
}
