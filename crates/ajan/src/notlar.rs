//! Hizli notlar (`/not`) ve calisma rutinleri (`/rutin`).
//! - `/not <metin>`: `AJAN_NOT_KLASORU/000-Inbox/Ajan-Notlar.md` (varsa) veya `%LOCALAPPDATA%\Ajan\notlar.md` dosyasina ekler.
//! - `/not`: son 5 notu gosterir.
//! - `/rutin`: `%LOCALAPPDATA%\Ajan\rutinler.json` dosyasinda uygulama/URL/klasor rutinlerini yonetir ve baslatir.

use guvenlik::fold;
use serde::{Deserialize, Serialize};
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
#[cfg(not(windows))]
use std::process::{Command, Stdio};

const SON_NOT_ADET: usize = 5;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Rutin {
    pub ad: String,
    pub hedefler: Vec<String>,
}

#[cfg(any(test, not(windows)))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HedefTur {
    UrlVeyaYol,
    Uygulama,
}

// ---------------------------------------------------------------------------
// Zaman damgasi (YYYY-MM-DD HH:MM)
// ---------------------------------------------------------------------------

#[cfg(windows)]
#[repr(C)]
struct WinSystemTime {
    year: u16,
    month: u16,
    day_of_week: u16,
    day: u16,
    hour: u16,
    minute: u16,
    second: u16,
    milliseconds: u16,
}

#[cfg(windows)]
#[link(name = "kernel32")]
extern "system" {
    fn GetLocalTime(lp_system_time: *mut WinSystemTime);
}

/// Yerel saati `YYYY-MM-DD HH:MM` biciminde dondurur.
#[cfg(windows)]
pub fn simdi_zaman_damgasi() -> String {
    let mut st = WinSystemTime {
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
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}",
        st.year, st.month, st.day, st.hour, st.minute
    )
}

#[cfg(not(windows))]
pub fn simdi_zaman_damgasi() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let sn = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs()) as i64;
    let gun = sn.div_euclid(86_400);
    let gun_ici = sn.rem_euclid(86_400);
    let saat = gun_ici / 3600;
    let dakika = (gun_ici % 3600) / 60;
    // Howard Hinnant civil-from-days (UTC)
    let z = gun + 719_468;
    let era = z.div_euclid(146_097);
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02} {saat:02}:{dakika:02}")
}

// ---------------------------------------------------------------------------
// Hizli Notlar (/not)
// ---------------------------------------------------------------------------

fn not_dosyasi_sec(not_kok: Option<&Path>, local_appdata: Option<&Path>) -> Result<PathBuf, String> {
    if let Some(kok) = not_kok.filter(|p| p.is_dir()) {
        return Ok(kok.join("000-Inbox").join("Ajan-Notlar.md"));
    }
    local_appdata
        .map(|d| d.join("Ajan").join("notlar.md"))
        .ok_or_else(|| "Not dosyası yolu belirlenemedi (veri klasörü bulunamadı).".into())
}

/// `AJAN_NOT_KLASORU` varsa `<kok>/000-Inbox/Ajan-Notlar.md`, yoksa yerel uygulama veri klasorundeki `notlar.md` doner.
pub fn not_dosyasi() -> Result<PathBuf, String> {
    let not_kok = std::env::var_os("AJAN_NOT_KLASORU").map(PathBuf::from);
    let local = crate::veri_klasoru_yolu();
    not_dosyasi_sec(not_kok.as_deref(), local.as_deref())
}

/// Tek satirlik Markdown not bicimi uretir: `- [YYYY-MM-DD HH:MM] <metin>`.
pub fn not_satiri_bicimle(zaman: &str, metin: &str) -> String {
    let temiz = metin
        .replace(['\r', '\n'], " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    format!("- [{zaman}] {temiz}")
}

/// Verilen dosya yoluna not satiri ekler; ust klasorleri gerekirse olusturur.
pub fn not_ekle_yola(yol: &Path, zaman: &str, metin: &str) -> Result<String, String> {
    let temiz = metin.trim();
    if temiz.is_empty() {
        return Err("Kaydedilecek not metni boş. Örnek: `/not Statik ödevini kontrol et`".into());
    }
    if let Some(ust) = yol.parent() {
        std::fs::create_dir_all(ust)
            .map_err(|e| format!("Not klasörü oluşturulamadı ({}): {e}", ust.display()))?;
    }
    let yeni_satir_gerekli = match std::fs::read(yol) {
        Ok(b) => !b.is_empty() && !b.ends_with(b"\n"),
        Err(_) => false,
    };
    let satir = not_satiri_bicimle(zaman, temiz);
    let mut dosya = OpenOptions::new()
        .create(true)
        .append(true)
        .open(yol)
        .map_err(|e| format!("Not dosyası açılamadı ({}): {e}", yol.display()))?;
    if yeni_satir_gerekli {
        dosya
            .write_all(b"\n")
            .map_err(|e| format!("Not yazılamadı: {e}"))?;
    }
    writeln!(dosya, "{satir}").map_err(|e| format!("Not yazılamadı: {e}"))?;
    Ok(satir)
}

/// Guncel zaman damgasiyla varsayilan not dosyasina not ekler.
pub fn not_ekle(metin: &str) -> Result<(PathBuf, String), String> {
    let yol = not_dosyasi()?;
    let zaman = simdi_zaman_damgasi();
    let satir = not_ekle_yola(&yol, &zaman, metin)?;
    Ok((yol, satir))
}

/// Verilen not dosyasindaki son `adet` not satirini (kronolojik sirada) dondurur.
pub fn son_notlar_yoldan(yol: &Path, adet: usize) -> Vec<String> {
    if adet == 0 {
        return Vec::new();
    }
    let Ok(icerik) = std::fs::read_to_string(yol) else {
        return Vec::new();
    };
    let mut satirlar: Vec<String> = icerik
        .lines()
        .map(str::trim)
        .filter(|l| l.starts_with("- "))
        .map(str::to_string)
        .collect();
    if satirlar.len() > adet {
        satirlar.drain(..satirlar.len() - adet);
    }
    satirlar
}

/// Varsayilan not dosyasindaki son `adet` notu dondurur.
pub fn son_notlar(adet: usize) -> Vec<String> {
    not_dosyasi().map_or_else(|_| Vec::new(), |p| son_notlar_yoldan(&p, adet))
}

/// `/not` ve `/not <metin>` komutlarini isler.
pub fn not_komut_isle(arg: &str) -> String {
    let t = arg.trim();
    if t.is_empty() {
        let notlar = son_notlar(SON_NOT_ADET);
        if notlar.is_empty() {
            return "Henüz kayıtlı not yok. Eklemek için: `/not <metin>`".into();
        }
        let mut s = String::from("**Son notlar:**\n");
        for n in notlar {
            s.push_str(&n);
            s.push('\n');
        }
        return s.trim_end().to_string();
    }
    match not_ekle(t) {
        Ok((yol, satir)) => format!("Not kaydedildi (`{}`):\n{satir}", yol.display()),
        Err(e) => e,
    }
}

// ---------------------------------------------------------------------------
// Calisma Rutinleri (/rutin)
// ---------------------------------------------------------------------------

pub fn rutin_dosyasi() -> Option<PathBuf> {
    crate::veri_klasoru_yolu().map(|d| d.join("Ajan").join("rutinler.json"))
}

/// Dosya yoksa bos liste; var ama okunamiyorsa hata.
pub fn rutinleri_yukle_yoldan(yol: &Path) -> Result<Vec<Rutin>, String> {
    crate::dosya::json_liste(yol)
}

pub fn rutinleri_kaydet_yola(yol: &Path, liste: &[Rutin]) -> Result<(), String> {
    if let Some(ust) = yol.parent() {
        std::fs::create_dir_all(ust)
            .map_err(|e| format!("Rutin klasörü oluşturulamadı: {e}"))?;
    }
    let veri = serde_json::to_string_pretty(liste).map_err(|e| e.to_string())?;
    crate::dosya::atomik_yaz(yol, veri).map_err(|e| format!("Rutinler kaydedilemedi: {e}"))
}

pub fn rutinleri_listele() -> Result<Vec<Rutin>, String> {
    rutin_dosyasi().map_or_else(|| Ok(Vec::new()), |p| rutinleri_yukle_yoldan(&p))
}

/// `<ad> : <hedef1>, <hedef2>, ...` bicimini ayristirir.
pub fn rutin_ekle_ayristir(girdi: &str) -> Result<(String, Vec<String>), String> {
    let Some((ham_ad, ham_hedefler)) = girdi.split_once(':') else {
        return Err(
            "Ayırıcı `:` gerekli. Örnek: `/rutin ekle calisma : chrome, https://example.com, notepad`"
                .into(),
        );
    };
    let ad = ham_ad.trim();
    if ad.is_empty() {
        return Err(
            "Rutin adı boş olamaz. Örnek: `/rutin ekle calisma : chrome, https://example.com`".into(),
        );
    }
    let hedefler: Vec<String> = ham_hedefler
        .split(',')
        .map(|h| {
            let t = h.trim();
            if t.len() >= 2 && t.starts_with('"') && t.ends_with('"') {
                t[1..t.len() - 1].trim().to_string()
            } else {
                t.to_string()
            }
        })
        .filter(|h| !h.is_empty())
        .collect();
    if hedefler.is_empty() {
        return Err(
            "En az bir hedef gerekli. Örnek: `/rutin ekle calisma : chrome, https://example.com, notepad`"
                .into(),
        );
    }
    Ok((ad.to_string(), hedefler))
}

pub fn rutin_ekle_yola(yol: &Path, ad: &str, hedefler: Vec<String>) -> Result<String, String> {
    let ad = ad.trim();
    if ad.is_empty() || hedefler.is_empty() {
        return Err(
            "Örnek: `/rutin ekle calisma : chrome, https://example.com, notepad`".into(),
        );
    }
    let _k = crate::dosya::kilitle(yol);
    let mut liste = rutinleri_yukle_yoldan(yol)?;
    let anahtar = fold(ad);
    let guncellendi = if let Some(r) = liste.iter_mut().find(|x| fold(&x.ad) == anahtar) {
        r.ad = ad.to_string();
        r.hedefler = hedefler.clone();
        true
    } else {
        liste.push(Rutin {
            ad: ad.to_string(),
            hedefler: hedefler.clone(),
        });
        false
    };
    rutinleri_kaydet_yola(yol, &liste)?;
    let durum = if guncellendi { "güncellendi" } else { "kaydedildi" };
    Ok(format!(
        "Rutin {durum}: **{ad}** ({} hedef: {})",
        hedefler.len(),
        hedefler.join(", ")
    ))
}

pub fn rutin_ekle(ad: &str, hedefler: Vec<String>) -> Result<String, String> {
    let yol = rutin_dosyasi().ok_or("LOCALAPPDATA bulunamadı")?;
    rutin_ekle_yola(&yol, ad, hedefler)
}

pub fn rutin_sil_yola(yol: &Path, ad: &str) -> Result<String, String> {
    let ad = ad.trim();
    if ad.is_empty() {
        return Err("Örnek: `/rutin sil ders`".into());
    }
    let _k = crate::dosya::kilitle(yol);
    let mut liste = rutinleri_yukle_yoldan(yol)?;
    let anahtar = fold(ad);
    let once = liste.len();
    liste.retain(|x| fold(&x.ad) != anahtar);
    if liste.len() == once {
        return Err(format!("\"{ad}\" adında rutin yok."));
    }
    rutinleri_kaydet_yola(yol, &liste)?;
    Ok(format!("Rutin silindi: **{ad}**"))
}

pub fn rutin_sil(ad: &str) -> Result<String, String> {
    let yol = rutin_dosyasi().ok_or("LOCALAPPDATA bulunamadı")?;
    rutin_sil_yola(&yol, ad)
}

pub fn rutin_bul_listeden<'a>(liste: &'a [Rutin], ad: &str) -> Option<&'a Rutin> {
    let anahtar = fold(ad.trim());
    if anahtar.is_empty() {
        return None;
    }
    liste.iter().find(|x| fold(&x.ad) == anahtar)
}

/// Hedefin URL/dosya-klasor yolu mu yoksa uygulama adi mi oldugunu siniflandirir.
#[cfg(any(test, not(windows)))]
pub fn hedef_turu(hedef: &str) -> HedefTur {
    let t = hedef.trim();
    let low = t.to_ascii_lowercase();
    if low.starts_with("http://")
        || low.starts_with("https://")
        || low.starts_with("file://")
        || low.starts_with("mailto:")
        || low.starts_with("ms-settings:")
    {
        return HedefTur::UrlVeyaYol;
    }
    if let Some(idx) = t.find("://") {
        if idx > 0 && t[..idx].chars().all(|c| c.is_ascii_alphanumeric() || c == '+' || c == '-' || c == '.') {
            return HedefTur::UrlVeyaYol;
        }
    }
    let b = t.as_bytes();
    let surucu_yolu = b.len() >= 3
        && b[0].is_ascii_alphabetic()
        && b[1] == b':'
        && (b[2] == b'\\' || b[2] == b'/');
    if surucu_yolu
        || t.starts_with(r"\\")
        || t.contains('\\')
        || t.contains('/')
        || (t.starts_with('%') && t[1..].contains('%'))
        || Path::new(t).exists()
    {
        return HedefTur::UrlVeyaYol;
    }
    HedefTur::Uygulama
}

/// Tek bir hedefi baslatir.
pub fn hedef_baslat(hedef: &str) -> Result<(), String> {
    let t = hedef.trim();
    if t.is_empty() {
        return Err("Boş hedef".into());
    }
    kabuk_ac(t).map_err(|e| format!("{t}: {e}"))
}

/// Komut satiri kurulmaz: hedefteki `&` ve benzeri isaretler ikinci bir komut olamaz.
#[cfg(windows)]
fn kabuk_ac(hedef: &str) -> Result<(), String> {
    use windows::core::PCWSTR;
    use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE};
    use windows::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_DOENVSUBST, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW};
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let genis: Vec<u16> = hedef.encode_utf16().chain([0]).collect();
    let mut b = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI | SEE_MASK_DOENVSUBST,
        lpFile: PCWSTR(genis.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    unsafe {
        let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE).is_ok();
        let r = ShellExecuteExW(&mut b);
        if com {
            CoUninitialize();
        }
        r.map_err(|e| e.message())
    }
}

#[cfg(not(windows))]
fn kabuk_ac(hedef: &str) -> Result<(), String> {
    let ac = if cfg!(target_os = "macos") { "open" } else { "xdg-open" };
    let mut c = Command::new(ac);
    if cfg!(target_os = "macos") && hedef_turu(hedef) == HedefTur::Uygulama {
        c.arg("-a");
    }
    c.arg(hedef).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().map(|_| ()).map_err(|e| e.to_string())
}

pub fn rutin_calistir_yoldan(yol: &Path, ad: &str) -> Result<String, String> {
    let liste = rutinleri_yukle_yoldan(yol)?;
    let Some(rutin) = rutin_bul_listeden(&liste, ad) else {
        return Err(format!(
            "\"{}\" adında rutin yok. Kayıtlı rutinler için `/rutin` yaz.",
            ad.trim()
        ));
    };
    let mut basarili = Vec::new();
    let mut hatali = Vec::new();
    for hedef in &rutin.hedefler {
        match hedef_baslat(hedef) {
            Ok(()) => basarili.push(hedef.as_str()),
            Err(e) => hatali.push(e),
        }
    }
    if hatali.is_empty() {
        Ok(format!(
            "Rutin başlatıldı (**{}**): {}",
            rutin.ad,
            basarili.join(", ")
        ))
    } else if basarili.is_empty() {
        Err(format!(
            "Rutin başlatılamadı (**{}**): {}",
            rutin.ad,
            hatali.join("; ")
        ))
    } else {
        Ok(format!(
            "Rutin kısmen başlatıldı (**{}**): {} | Hata: {}",
            rutin.ad,
            basarili.join(", "),
            hatali.join("; ")
        ))
    }
}

pub fn rutin_calistir(ad: &str) -> Result<String, String> {
    let yol = rutin_dosyasi().ok_or("LOCALAPPDATA bulunamadı")?;
    rutin_calistir_yoldan(&yol, ad)
}

fn ilk_kelime_ayir(s: &str) -> (&str, &str) {
    let t = s.trim();
    match t.find(char::is_whitespace) {
        Some(i) => (&t[..i], t[i..].trim()),
        None => (t, ""),
    }
}

/// `/rutin`, `/rutin listele`, `/rutin ekle ...`, `/rutin sil ...`, `/rutin <ad>` komutlarini isler.
pub fn rutin_komut_isle(arg: &str) -> String {
    let t = arg.trim();
    if t.is_empty() || t.eq_ignore_ascii_case("listele") {
        let l = match rutinleri_listele() {
            Ok(l) => l,
            Err(e) => return e,
        };
        if l.is_empty() {
            return "Henüz kayıtlı rutin yok. Eklemek için: `/rutin ekle calisma : chrome, https://example.com, notepad`".into();
        }
        let mut s = String::from("**Kayıtlı rutinler:**\n");
        for r in l {
            s.push_str(&format!("- **{}**: {}\n", r.ad, r.hedefler.join(", ")));
        }
        return s.trim_end().to_string();
    }

    let (komut, kalan) = ilk_kelime_ayir(t);
    if komut.eq_ignore_ascii_case("ekle") {
        return match rutin_ekle_ayristir(kalan) {
            Ok((ad, hedefler)) => rutin_ekle(&ad, hedefler).unwrap_or_else(|e| e),
            Err(e) => e,
        };
    }
    if komut.eq_ignore_ascii_case("sil") {
        return rutin_sil(kalan).unwrap_or_else(|e| e);
    }

    rutin_calistir(t).unwrap_or_else(|e| e)
}

// ---------------------------------------------------------------------------
// Birim testleri
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    /// Kabuk isaretleri ikinci bir komut calistirmaz; bulunamayan program basari sayilmaz.
    #[cfg(windows)]
    #[test]
    fn olmayan_hedef_hata_verir_ve_kabuktan_gecmez() {
        let iz = std::env::temp_dir().join(format!("ajan-rutin-iz-{}", std::process::id()));
        let _ = std::fs::remove_file(&iz);
        for h in ["ajan_olmayan_program".to_string(), format!("ajan_olmayan&echo.>{}", iz.display()), r"C:\ajan-olmayan\x.txt".into()] {
            assert!(hedef_baslat(&h).is_err(), "{h}");
        }
        assert!(!iz.exists());
    }

    fn gecici_klasor(etiket: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!(
            "ajan-notlar-test-{etiket}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).expect("gecici klasor olusturulamadi");
        p
    }

    #[test]
    fn not_satiri_bicimle_ve_son_bes_not() {
        assert_eq!(
            not_satiri_bicimle("2026-12-21 19:05", "  Statik\n  ödevini   bitir  "),
            "- [2026-12-21 19:05] Statik ödevini bitir"
        );

        let kok = gecici_klasor("not");
        let dosya = kok.join("000-Inbox").join("Ajan-Notlar.md");

        // Ust klasor otomatik olusturulur ve 7 not eklenir.
        for i in 1..=7 {
            let s = not_ekle_yola(&dosya, "2026-12-21 19:00", &format!("Not {i}"))
                .expect("not eklenemedi");
            assert_eq!(s, format!("- [2026-12-21 19:00] Not {i}"));
        }

        let son5 = son_notlar_yoldan(&dosya, 5);
        assert_eq!(son5.len(), 5);
        assert_eq!(son5[0], "- [2026-12-21 19:00] Not 3");
        assert_eq!(son5[4], "- [2026-12-21 19:00] Not 7");

        // Bos metin reddedilir.
        assert!(not_ekle_yola(&dosya, "2026-12-21 19:00", "   ").is_err());

        let _ = std::fs::remove_dir_all(&kok);
    }

    #[test]
    fn not_dosyasi_satir_sonu_eksikse_duzeltir() {
        let kok = gecici_klasor("eol");
        let dosya = kok.join("notlar.md");
        std::fs::write(&dosya, "- [2026-12-21 18:00] Ilk not").unwrap();

        not_ekle_yola(&dosya, "2026-12-21 19:00", "Ikinci not").unwrap();
        let son = son_notlar_yoldan(&dosya, 5);
        assert_eq!(
            son,
            vec![
                "- [2026-12-21 18:00] Ilk not",
                "- [2026-12-21 19:00] Ikinci not",
            ]
        );

        let _ = std::fs::remove_dir_all(&kok);
    }

    #[test]
    fn not_dosyasi_secimi_kasa_ve_yedek() {
        let kok = gecici_klasor("secim");
        let kasa_kok = kok.join("Notlar");
        let appdata = kok.join("LocalAppData");

        // Ozel kasa yokken LOCALAPPDATA yedegine duser.
        let yedek = not_dosyasi_sec(Some(&kasa_kok), Some(&appdata)).unwrap();
        assert_eq!(yedek, appdata.join("Ajan").join("notlar.md"));
        let yedek2 = not_dosyasi_sec(None, Some(&appdata)).unwrap();
        assert_eq!(yedek2, appdata.join("Ajan").join("notlar.md"));

        // Ozel kasa varken 000-Inbox\Ajan-Notlar.md secilir.
        std::fs::create_dir_all(&kasa_kok).unwrap();
        let kasa = not_dosyasi_sec(Some(&kasa_kok), Some(&appdata)).unwrap();
        assert_eq!(kasa, kasa_kok.join("000-Inbox").join("Ajan-Notlar.md"));

        let _ = std::fs::remove_dir_all(&kok);
    }

    #[test]
    fn rutin_ekle_ayristirma() {
        let (ad, hedefler) = rutin_ekle_ayristir(
            r#"calisma modu : notepad, https://example.com, "C:\Notlar\000-Inbox", chrome"#,
        )
        .unwrap();
        assert_eq!(ad, "calisma modu");
        assert_eq!(
            hedefler,
            vec![
                "notepad",
                "https://example.com",
                r"C:\Notlar\000-Inbox",
                "chrome",
            ]
        );

        assert!(rutin_ekle_ayristir("ders notepad").is_err());
        assert!(rutin_ekle_ayristir(" : notepad").is_err());
        assert!(rutin_ekle_ayristir("ders : , , ").is_err());
    }

    #[test]
    fn rutin_crud_ve_arama() {
        let kok = gecici_klasor("rutin");
        let dosya = kok.join("rutinler.json");

        // Ekle
        let m1 = rutin_ekle_yola(
            &dosya,
            "Çalışma",
            vec!["notepad".into(), "https://example.com".into()],
        )
        .unwrap();
        assert!(m1.contains("kaydedildi"));

        let liste = rutinleri_yukle_yoldan(&dosya).unwrap();
        assert_eq!(liste.len(), 1);
        assert_eq!(liste[0].ad, "Çalışma");

        // Turkce katlama ile bulma ve guncelleme
        assert!(rutin_bul_listeden(&liste, "calisma").is_some());
        let m2 = rutin_ekle_yola(
            &dosya,
            "calisma",
            vec!["code".into(), r"C:\Notlar".into()],
        )
        .unwrap();
        assert!(m2.contains("güncellendi"));
        let liste2 = rutinleri_yukle_yoldan(&dosya).unwrap();
        assert_eq!(liste2.len(), 1);
        assert_eq!(liste2[0].hedefler, vec!["code", r"C:\Notlar"]);

        // Sil
        let m3 = rutin_sil_yola(&dosya, "ÇALIŞMA").unwrap();
        assert!(m3.contains("silindi"));
        assert!(rutinleri_yukle_yoldan(&dosya).unwrap().is_empty());

        // Olmayan rutini silme hatasi
        assert!(rutin_sil_yola(&dosya, "yok").is_err());

        let _ = std::fs::remove_dir_all(&kok);
    }

    #[test]
    #[cfg(windows)]
    fn okunamayan_rutin_dosyasinin_ustune_yazilmaz() {
        let kok = gecici_klasor("rutin-kilitli");
        let dosya = kok.join("rutinler.json");
        rutin_ekle_yola(&dosya, "ders", vec!["notepad".into()]).unwrap();
        let once = std::fs::read(&dosya).unwrap();
        let tutan = crate::dosya::testler::okunamaz_yap(&dosya);
        assert!(rutin_ekle_yola(&dosya, "oyun", vec!["steam".into()]).unwrap_err().contains("okunamadı"));
        assert!(rutin_sil_yola(&dosya, "ders").unwrap_err().contains("okunamadı"));
        assert!(rutin_calistir_yoldan(&dosya, "ders").unwrap_err().contains("okunamadı"));
        drop(tutan);
        assert_eq!(std::fs::read(&dosya).unwrap(), once);
        let _ = std::fs::remove_dir_all(&kok);
    }

    #[test]
    fn es_zamanli_rutin_eklemeleri_kaybolmaz() {
        let kok = gecici_klasor("rutin-yaris");
        let dosya = kok.join("rutinler.json");
        std::thread::scope(|s| {
            for i in 0..8 {
                let dosya = &dosya;
                s.spawn(move || {
                    for j in 0..5 {
                        rutin_ekle_yola(dosya, &format!("r{i}-{j}"), vec!["notepad".into()]).unwrap();
                    }
                });
            }
        });
        assert_eq!(rutinleri_yukle_yoldan(&dosya).unwrap().len(), 40);
        let _ = std::fs::remove_dir_all(&kok);
    }

    #[test]
    fn hedef_turu_siniflandirma() {
        assert_eq!(hedef_turu("notepad"), HedefTur::Uygulama);
        assert_eq!(hedef_turu("chrome"), HedefTur::Uygulama);
        assert_eq!(hedef_turu("code"), HedefTur::Uygulama);
        assert_eq!(hedef_turu("https://example.com"), HedefTur::UrlVeyaYol);
        assert_eq!(hedef_turu("http://localhost:8080"), HedefTur::UrlVeyaYol);
        assert_eq!(hedef_turu("mailto:test@example.com"), HedefTur::UrlVeyaYol);
        assert_eq!(hedef_turu(r"C:\Notlar"), HedefTur::UrlVeyaYol);
        assert_eq!(hedef_turu(r"\\sunucu\paylasim"), HedefTur::UrlVeyaYol);
        assert_eq!(hedef_turu(r"%USERPROFILE%\Desktop"), HedefTur::UrlVeyaYol);
    }
}
