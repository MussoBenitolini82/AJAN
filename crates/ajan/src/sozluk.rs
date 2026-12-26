//! Kişisel ses sözlüğü ve otomatik konuşma düzeltme (`/sozluk`).
//! Whisper konuşma tanıma hatalarını (yerleşik Türkçe düzeltmeler + kullanıcı kuralları)
//! büyük/küçük harf duyarsız ve sözcük sınırı korumalı biçimde düzeltir.
//! Kullanıcı kuralları `%LOCALAPPDATA%\Ajan\ses_sozluk.json` dosyasında saklanır.

use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::UNIX_EPOCH;

static DOSYA_KILIDI: Mutex<()> = Mutex::new(());
/// Dosyanin (degisme ani, boyu).
type Imza = (u64, u64);
static KURALLAR_ONBELLEK: Mutex<Option<(PathBuf, Imza, Vec<Kural>)>> = Mutex::new(None);

const KULLANIM: &str = "Kullanım:\n\
  - `/sozluk` — kayıtlı kuralları listeler\n\
  - `/sozluk ekle <yanlış> = <doğru>` (veya `->`) — yeni düzeltme kuralı ekler\n\
  - `/sozluk sil <yanlış>` — kullanıcı kuralını siler";

/// Kullanıcı tanımlı ses düzeltme kuralı.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Kural {
    pub yanlis: String,
    pub dogru: String,
    /// Ogrenildigi an (ms); eski dosyada yoktur.
    #[serde(default, skip_serializing_if = "sifir_mi")]
    pub zaman: u64,
}

fn sifir_mi(z: &u64) -> bool {
    *z == 0
}

/// Yaygın Türkçe Whisper yanlış duymaları için yerleşik düzeltme kuralları.
/// Kişi adları ve günlük Türkçede anlamı olan sözcükler buraya girmez; onlar kullanıcının sözlüğündedir.
const YERLESIK_KURALLAR: &[(&str, &str)] = &[
    ("vatsabı", "WhatsApp'ı"),
    ("batsabı", "WhatsApp'ı"),
    ("vat sabahç", "WhatsApp'ı"),
    ("vatsap", "WhatsApp"),
    ("batsap", "WhatsApp"),
    ("pahkır", "pah kır"),
    ("std olarak kaydet", "STL olarak kaydet"),
    ("dayot", "Riot"),
    ("rayot", "Riot"),
    ("ilayut", "Riot"),
    ("kaysay", "Kai'Sa"),
    ("bo co", "boş alana"),
    ("sessim", "sesimi"),
    ("vatsapı", "WhatsApp'ı"),
    ("vatsapa", "WhatsApp'a"),
    ("batsapa", "WhatsApp'a"),
    ("lollat", "LoL'ü aç"),
    ("rajot", "Riot"),
    ("şifle", "şifre"),
    ("solüksiyon", "SolidWorks"),
    ("solid works", "SolidWorks"),
];

/// Kullanıcı sözlüğü JSON dosyasının varsayılan yolu (`%LOCALAPPDATA%\Ajan\ses_sozluk.json`).
pub fn dosya_yolu() -> Option<PathBuf> {
    crate::veri_klasoru_yolu().map(|d| d.join("Ajan").join("ses_sozluk.json"))
}

/// Kullanıcı sözlüğündeki boş olmayan `dogru` değerlerini tekrarsız biçimde döndürür.
pub fn ipucu_kelimeleri() -> Vec<String> {
    let kurallar = dosya_yolu().and_then(|y| yukle_yoldan(&y).ok()).unwrap_or_default();
    ipucu_kelimeleri_kurallardan(&kurallar)
}

fn ipucu_kelimeleri_kurallardan(kurallar: &[Kural]) -> Vec<String> {
    let mut gorulen = HashSet::<String>::new();
    let mut cikti = Vec::new();
    for k in kurallar {
        let d = k.dogru.trim();
        if d.is_empty() {
            continue;
        }
        if gorulen.insert(tr_kucuk(d)) {
            cikti.push(d.to_string());
        }
    }
    cikti
}

/// Türkçe uyumlu tek karakter küçültme (`İ` -> `i`, `I` -> `ı`).
fn tr_kucuk_char(c: char) -> char {
    match c {
        'İ' => 'i',
        'I' => 'ı',
        'Ç' => 'ç',
        'Ğ' => 'ğ',
        'Ö' => 'ö',
        'Ş' => 'ş',
        'Ü' => 'ü',
        'A'..='Z' => (c as u8 + 32) as char,
        _ => c.to_lowercase().next().unwrap_or(c),
    }
}

pub(crate) fn tr_kucuk(s: &str) -> String {
    s.chars().map(tr_kucuk_char).collect()
}

fn sozcuk_karakteri_mi(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn dosya_imzasi(yol: &Path) -> Option<Imza> {
    let meta = std::fs::metadata(yol).ok()?;
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos() as u64);
    Some((mtime, meta.len()))
}

fn onbellek_guncelle(yol: &Path, imza: Option<Imza>, kurallar: &[Kural]) {
    let mut g = KURALLAR_ONBELLEK.lock().unwrap_or_else(|e| e.into_inner());
    *g = imza.map(|i| (yol.to_path_buf(), i, kurallar.to_vec()));
}

/// Belirtilen JSON dosyasından kullanıcı kurallarını yükler. Dosya yoksa boş liste döner.
/// Var ama okunamıyorsa hata döner.
/// Dosyanın `(mtime, len)` imzası değişmediyse bellek içi önbellekten döner.
pub fn yukle_yoldan(yol: &Path) -> Result<Vec<Kural>, String> {
    if let Some(imza) = dosya_imzasi(yol) {
        let g = KURALLAR_ONBELLEK.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((y, i, kurallar)) = &*g {
            if y == yol && *i == imza {
                return Ok(kurallar.clone());
            }
        }
    }
    let _kilit = DOSYA_KILIDI.lock().unwrap_or_else(|e| e.into_inner());
    // Imza okumadan once alinir: arada degisen dosya bir sonrakinde yeniden okunur.
    let imza = dosya_imzasi(yol);
    let kurallar = yukle_kilitsiz(yol)?;
    onbellek_guncelle(yol, imza, &kurallar);
    Ok(kurallar)
}

fn yukle_kilitsiz(yol: &Path) -> Result<Vec<Kural>, String> {
    crate::dosya::json_liste(yol)
}

fn kaydet_kilitsiz(yol: &Path, kurallar: &[Kural]) -> Result<(), String> {
    if let Some(ust) = yol.parent() {
        std::fs::create_dir_all(ust).map_err(|e| format!("Klasör oluşturulamadı: {e}"))?;
    }
    let json = serde_json::to_string_pretty(kurallar)
        .map_err(|e| format!("Sözlük JSON oluşturulamadı: {e}"))?;
    crate::dosya::atomik_yaz(yol, json).map_err(|e| format!("Sözlük dosyası yazılamadı: {e}"))
}

/// Kullanıcı kurallarını varsayılan `%LOCALAPPDATA%\Ajan\ses_sozluk.json` dosyasından okur
/// ve yerleşik kurallarla birlikte metne uygular.
pub fn duzelt(metin: &str) -> String {
    let kullanici = dosya_yolu().and_then(|y| yukle_yoldan(&y).ok()).unwrap_or_default();
    duzelt_kurallarla(metin, &kullanici)
}

/// Verilen kullanıcı kuralları + yerleşik kurallarla tek geçişli, sözcük sınırı korumalı
/// ve büyük/küçük harf duyarsız düzeltme uygular.
/// Aynı `yanlis` için kullanıcı kuralı yerleşik kuralı geçersiz kılar.
pub fn duzelt_kurallarla(metin: &str, kullanici_kurallari: &[Kural]) -> String {
    if metin.is_empty() {
        return String::new();
    }

    struct DerliKural<'a> {
        desen: Vec<char>,
        dogru: &'a str,
        bas_sozcuk: bool,
        son_sozcuk: bool,
    }

    let mut gorulen = HashSet::<String>::new();
    let mut derli: Vec<DerliKural<'_>> = Vec::new();

    for k in kullanici_kurallari {
        let yanlis = k.yanlis.trim();
        if yanlis.is_empty() {
            continue;
        }
        let anahtar = tr_kucuk(yanlis);
        if gorulen.insert(anahtar.clone()) {
            let desen: Vec<char> = anahtar.chars().collect();
            let bas_sozcuk = desen.first().copied().is_some_and(sozcuk_karakteri_mi);
            let son_sozcuk = desen.last().copied().is_some_and(sozcuk_karakteri_mi);
            derli.push(DerliKural { desen, dogru: k.dogru.as_str(), bas_sozcuk, son_sozcuk });
        }
    }

    for &(yanlis, dogru) in YERLESIK_KURALLAR {
        let anahtar = tr_kucuk(yanlis);
        if gorulen.insert(anahtar.clone()) {
            let desen: Vec<char> = anahtar.chars().collect();
            let bas_sozcuk = desen.first().copied().is_some_and(sozcuk_karakteri_mi);
            let son_sozcuk = desen.last().copied().is_some_and(sozcuk_karakteri_mi);
            derli.push(DerliKural { desen, dogru, bas_sozcuk, son_sozcuk });
        }
    }

    // Uzun desenler önce denenir (kararlı sıralama ile kullanıcı önceliği korunur).
    derli.sort_by(|a, b| b.desen.len().cmp(&a.desen.len()));

    let orig: Vec<char> = metin.chars().collect();
    let low: Vec<char> = orig.iter().copied().map(tr_kucuk_char).collect();

    let mut sonuc = String::with_capacity(metin.len() + 16);
    let mut pos = 0;
    while pos < orig.len() {
        let onceki_sozcuk = pos > 0 && sozcuk_karakteri_mi(orig[pos - 1]);
        let mut eslesti = false;

        for k in &derli {
            let len = k.desen.len();
            if pos + len > orig.len() {
                continue;
            }
            if k.bas_sozcuk && onceki_sozcuk {
                continue;
            }
            if k.son_sozcuk && pos + len < orig.len() && sozcuk_karakteri_mi(orig[pos + len]) {
                continue;
            }
            if low[pos..pos + len] == k.desen[..] {
                sonuc.push_str(k.dogru);
                pos += len;
                eslesti = true;
                break;
            }
        }

        if !eslesti {
            sonuc.push(orig[pos]);
            pos += 1;
        }
    }

    sonuc
}

/// Kullanıcının düzeltmesinden öğrenilen kuralı kaydeder; olmazsa `false`.
pub fn ogren(yanlis: &str, dogru: &str) -> bool {
    dosya_yolu().is_some_and(|y| ogren_yola(yanlis, dogru, &y, true))
}

/// `ez`: aynı söz için var olan kural değişebilir.
pub(crate) fn ogren_yola(yanlis: &str, dogru: &str, yol: &Path, ez: bool) -> bool {
    // Ayraçlar `ekle` biçimini bozar.
    let temiz = |s: &str| !s.contains(['=', '>', '\n']);
    temiz(yanlis) && temiz(dogru) && ekle_isle(&format!("{yanlis} = {dogru}"), yol, ez).starts_with("Sözlük kuralı")
}

/// Kullanıcının bu söz için kuralı var mı? Okunamayan sözlükte de `true`: üstüne yazılmasın.
pub(crate) fn kural_var(yanlis: &str, yol: &Path) -> bool {
    yukle_yoldan(yol).map_or(true, |v| v.iter().any(|k| tr_kucuk(&k.yanlis) == tr_kucuk(yanlis)))
}

/// En son öğrenilen kural; eski kayıtlarda dosyadaki son sıra geçerlidir.
pub(crate) fn son_kural(yol: &Path) -> Result<Option<Kural>, String> {
    Ok(yukle_yoldan(yol)?.into_iter().max_by_key(|k| k.zaman))
}

/// `/sozluk` komutunu varsayılan dosya yoluyla işler.
pub fn komut_isle(arg: &str) -> String {
    let Some(yol) = dosya_yolu() else {
        return "LOCALAPPDATA ortam değişkeni bulunamadığı için sözlük dosyasına erişilemedi.".into();
    };
    komut_isle_yolla(arg, &yol)
}

/// `/sozluk` komutunu belirtilen dosya yoluyla işler (test edilebilir çekirdek).
pub fn komut_isle_yolla(arg: &str, yol: &Path) -> String {
    let trim = arg.trim();
    if trim.is_empty() || matches!(tr_kucuk(trim).as_str(), "liste" | "listele") {
        return listele_metni(yol);
    }

    let (alt, kalan) = match trim.split_once(char::is_whitespace) {
        Some((a, k)) => (tr_kucuk(a), k.trim()),
        None => (tr_kucuk(trim), ""),
    };

    match alt.as_str() {
        "ekle" => ekle_isle(kalan, yol, true),
        "sil" => sil_isle(kalan, yol),
        "unut" => match son_kural(yol) {
            Ok(Some(k)) => sil_isle(&k.yanlis, yol),
            Ok(None) => "Öğrendiğim bir düzeltme yok.".into(),
            Err(e) => e,
        },
        _ => KULLANIM.into(),
    }
}

fn ayir_ekle(girdi: &str) -> Option<(&str, &str)> {
    let ok_idx = girdi.find("->");
    let esit_idx = girdi.find('=');
    let (yanlis, dogru) = match (ok_idx, esit_idx) {
        (Some(o), Some(e)) if o < e => girdi.split_once("->")?,
        (Some(_), None) => girdi.split_once("->")?,
        (_, Some(_)) => girdi.split_once('=')?,
        (None, None) => return None,
    };
    let yanlis = yanlis.trim();
    let dogru = dogru.trim();
    if yanlis.is_empty() || dogru.is_empty() {
        return None;
    }
    Some((yanlis, dogru))
}

fn ekle_isle(kalan: &str, yol: &Path, ez: bool) -> String {
    let Some((yanlis, dogru)) = ayir_ekle(kalan) else {
        return "Biçim: `/sozluk ekle <yanlış> = <doğru>` veya `/sozluk ekle <yanlış> -> <doğru>`"
            .into();
    };

    let _kilit = DOSYA_KILIDI.lock().unwrap_or_else(|e| e.into_inner());
    // Baska surec de ayni dosyaya yazabilir.
    let _surec = crate::dosya::kilitle(yol);
    let mut kurallar = match yukle_kilitsiz(yol) {
        Ok(k) => k,
        Err(e) => return e,
    };
    let hedef = tr_kucuk(yanlis);
    let guncellendi = if let Some(mevcut) = kurallar.iter_mut().find(|k| tr_kucuk(&k.yanlis) == hedef) {
        if !ez {
            return format!("`{yanlis}` için zaten bir kural var.");
        }
        mevcut.yanlis = yanlis.to_string();
        mevcut.dogru = dogru.to_string();
        mevcut.zaman = crate::ogrenilen::simdi();
        true
    } else {
        kurallar.push(Kural { yanlis: yanlis.to_string(), dogru: dogru.to_string(), zaman: crate::ogrenilen::simdi() });
        false
    };

    if let Err(e) = kaydet_kilitsiz(yol, &kurallar) {
        return e;
    }
    onbellek_guncelle(yol, dosya_imzasi(yol), &kurallar);

    if guncellendi {
        format!("Sözlük kuralı güncellendi: `{yanlis}` -> `{dogru}`")
    } else {
        format!("Sözlük kuralı eklendi: `{yanlis}` -> `{dogru}`")
    }
}

fn sil_isle(kalan: &str, yol: &Path) -> String {
    let yanlis = kalan.trim();
    if yanlis.is_empty() {
        return "Biçim: `/sozluk sil <yanlış>`".into();
    }

    let _kilit = DOSYA_KILIDI.lock().unwrap_or_else(|e| e.into_inner());
    // Baska surec de ayni dosyaya yazabilir.
    let _surec = crate::dosya::kilitle(yol);
    let mut kurallar = match yukle_kilitsiz(yol) {
        Ok(k) => k,
        Err(e) => return e,
    };
    let hedef = tr_kucuk(yanlis);
    let once = kurallar.len();
    kurallar.retain(|k| tr_kucuk(&k.yanlis) != hedef);

    if kurallar.len() == once {
        return format!("`{yanlis}` için kayıtlı kullanıcı kuralı bulunamadı.");
    }

    if let Err(e) = kaydet_kilitsiz(yol, &kurallar) {
        return e;
    }
    onbellek_guncelle(yol, dosya_imzasi(yol), &kurallar);
    format!("Sözlük kuralı silindi: `{yanlis}`")
}

fn listele_metni(yol: &Path) -> String {
    let kurallar = match yukle_yoldan(yol) {
        Ok(k) => k,
        Err(e) => return e,
    };
    let mut out = String::new();
    if kurallar.is_empty() {
        out.push_str("Kayıtlı kullanıcı sözlük kuralı yok.\n");
    } else {
        out.push_str(&format!("**Kişisel Ses Sözlüğü ({} kural):**\n", kurallar.len()));
        for (i, k) in kurallar.iter().enumerate() {
            out.push_str(&format!("{}. `{}` -> `{}`\n", i + 1, k.yanlis, k.dogru));
        }
    }
    out.push_str(&format!(
        "\nYerleşik otomatik düzeltme sayısı: {}.\n\
         Eklemek için: `/sozluk ekle <yanlış> = <doğru>` | Silmek için: `/sozluk sil <yanlış>`",
        YERLESIK_KURALLAR.len()
    ));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn gecici_dosya(ad: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        std::env::temp_dir()
            .join(format!("ajan_sozluk_test_{ad}_{}_{nanos}", std::process::id()))
            .join("ses_sozluk.json")
    }

    #[test]
    fn yerlesik_duzeltmeler_calisir() {
        assert_eq!(duzelt_kurallarla("Batsabı aç", &[]), "WhatsApp'ı aç");
        assert_eq!(duzelt_kurallarla("Dayot Games", &[]), "Riot Games");
        assert_eq!(duzelt_kurallarla("vatsabı kontrol et", &[]), "WhatsApp'ı kontrol et");
        assert_eq!(duzelt_kurallarla("vat sabahç aç", &[]), "WhatsApp'ı aç");
        assert_eq!(duzelt_kurallarla("vatsap ve batsap", &[]), "WhatsApp ve WhatsApp");
        assert_eq!(duzelt_kurallarla("rayot ile ilayut", &[]), "Riot ile Riot");
        assert_eq!(duzelt_kurallarla("kaysay oyna", &[]), "Kai'Sa oyna");
        assert_eq!(duzelt_kurallarla("bo co tıkla", &[]), "boş alana tıkla");
        assert_eq!(duzelt_kurallarla("sessim geliyor mu", &[]), "sesimi geliyor mu");
    }

    #[test]
    fn buyuk_kucuk_harf_ve_sozcuk_siniri_korunur() {
        assert_eq!(duzelt_kurallarla("VATSABI AÇ!", &[]), "WhatsApp'ı AÇ!");
        assert_eq!(duzelt_kurallarla("İLAYUT istemcisi", &[]), "Riot istemcisi");
        assert_eq!(duzelt_kurallarla("Dayot'un penceresi", &[]), "Riot'un penceresi");
        // Sözcük sınırı koruması: kısmi eşleşmeler bozulmamalı
        assert_eq!(duzelt_kurallarla("sessimiz güzel", &[]), "sessimiz güzel");
        assert_eq!(duzelt_kurallarla("boco veya bo cola", &[]), "boco veya bo cola");
        assert_eq!(duzelt_kurallarla("kaysak yiyelim", &[]), "kaysak yiyelim");
        // Anlamlı sözcükler ve adlar değişmez.
        for m in ["ayağı kaysa düşer", "Umut Sabaç aradı", "Kara yoğlu mahallesi", "avanox"] {
            assert_eq!(duzelt_kurallarla(m, &[]), m);
        }
    }

    #[test]
    #[cfg(windows)]
    fn okunamayan_sozlugun_ustune_yazilmaz() {
        let yol = gecici_dosya("kilitli");
        assert!(komut_isle_yolla("ekle disko = Discord", &yol).contains("eklendi"));
        let once = std::fs::read(&yol).unwrap();
        let tutan = crate::dosya::testler::okunamaz_yap(&yol);
        assert!(komut_isle_yolla("ekle kod = Code", &yol).contains("okunamadı"));
        assert!(komut_isle_yolla("sil disko", &yol).contains("okunamadı"));
        drop(tutan);
        assert_eq!(std::fs::read(&yol).unwrap(), once);
        let _ = std::fs::remove_dir_all(yol.parent().unwrap());
    }

    /// Baska surec, surecler arasi dosya kilidiyle temsil edilir.
    #[test]
    fn baska_surecin_ekledigi_kural_kaybolmaz() {
        let yol = gecici_dosya("surec");
        let kilit = crate::dosya::kilitle(&yol).unwrap();
        std::thread::scope(|s| {
            let is = s.spawn(|| komut_isle_yolla("ekle kod = Code", &yol));
            std::thread::sleep(std::time::Duration::from_millis(150));
            assert!(!is.is_finished(), "kilit beklenmedi");
            kaydet_kilitsiz(&yol, &[Kural { yanlis: "disko".into(), dogru: "Discord".into(), zaman: 0 }]).unwrap();
            drop(kilit);
            assert!(is.join().unwrap().contains("eklendi"));
        });
        assert_eq!(yukle_kilitsiz(&yol).unwrap().len(), 2);
        let _ = std::fs::remove_dir_all(yol.parent().unwrap());
    }

    #[test]
    fn kullanici_crud_gecici_klasorde_calisir() {
        let yol = gecici_dosya("crud");

        // Başlangıçta boş liste
        let ilk = komut_isle_yolla("", &yol);
        assert!(ilk.contains("yok"));

        // `=` ile ekle
        let ekle1 = komut_isle_yolla("ekle disko = Discord", &yol);
        assert!(ekle1.contains("eklendi"));

        // `->` ile ekle
        let ekle2 = komut_isle_yolla("ekle kod bloks -> Code::Blocks", &yol);
        assert!(ekle2.contains("eklendi"));

        // Güncelleme (büyük/küçük harf duyarsız)
        let guncel = komut_isle_yolla("ekle DİSKO = Discord App", &yol);
        assert!(guncel.contains("güncellendi"));

        // Listeleme ve kalıcılık doğrulaması
        let kurallar = yukle_yoldan(&yol).unwrap();
        assert_eq!(kurallar.len(), 2);
        let liste = komut_isle_yolla("", &yol);
        assert!(liste.contains("Discord App"));
        assert!(liste.contains("Code::Blocks"));

        // Düzeltme uygulaması
        assert_eq!(
            duzelt_kurallarla("Disko ve kod bloks aç", &kurallar),
            "Discord App ve Code::Blocks aç"
        );

        // Kullanıcı kuralı yerleşik kuralı geçersiz kılabilir
        let _ = komut_isle_yolla("ekle dayot = ÖzelRiot", &yol);
        let kurallar = yukle_yoldan(&yol).unwrap();
        assert_eq!(duzelt_kurallarla("Dayot aç", &kurallar), "ÖzelRiot aç");

        // Silme (büyük/küçük harf duyarsız)
        let sil = komut_isle_yolla("sil DİSKO", &yol);
        assert!(sil.contains("silindi"));
        assert_eq!(yukle_yoldan(&yol).unwrap().len(), 2);

        let sil_yok = komut_isle_yolla("sil olmayan", &yol);
        assert!(sil_yok.contains("bulunamadı"));

        // Temizlik
        let _ = std::fs::remove_dir_all(yol.parent().unwrap());
    }

    #[test]
    fn yeni_yerlesik_kurallar_ve_ipucu_kelimeleri() {
        assert_eq!(duzelt_kurallarla("vatsapı aç", &[]), "WhatsApp'ı aç");
        assert_eq!(duzelt_kurallarla("vatsapa ve batsapa yaz", &[]), "WhatsApp'a ve WhatsApp'a yaz");
        assert_eq!(duzelt_kurallarla("lollat", &[]), "LoL'ü aç");
        assert_eq!(duzelt_kurallarla("rajot istemcisi", &[]), "Riot istemcisi");
        assert_eq!(duzelt_kurallarla("şifle gir", &[]), "şifre gir");
        assert_eq!(duzelt_kurallarla("solüksiyon ve solid works", &[]), "SolidWorks ve SolidWorks");

        let yol = gecici_dosya("ipucu");
        let _ = komut_isle_yolla("ekle disko = Discord", &yol);
        let _ = komut_isle_yolla("ekle dıskort = discord", &yol);
        let _ = komut_isle_yolla("ekle ahmed = Ahmet", &yol);
        let mut kurallar = yukle_yoldan(&yol).unwrap();
        kurallar.push(Kural { yanlis: "bos".into(), dogru: "   ".into(), zaman: 0 });
        let kelimeler = ipucu_kelimeleri_kurallardan(&kurallar);
        assert_eq!(kelimeler, vec!["Discord".to_string(), "Ahmet".to_string()]);
        let _ = std::fs::remove_dir_all(yol.parent().unwrap());
    }
}
