//! NOCA skill_library.py ilhamiyla: sik kullanilan cok adimli masaustu becerilerini saklar
//! ve kullanici istegiyle eslesince modele otomatik kilavuz olarak enjekte eder.
use guvenlik::fold;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::UNIX_EPOCH;

static BECERI_ONBELLEK: Mutex<Option<(u64, u64, Vec<Beceri>)>> = Mutex::new(None);

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Beceri {
    pub ad: String,
    pub adimlar: String,
}

fn dosya_yolu() -> Option<PathBuf> {
    crate::veri_klasoru_yolu().map(|d| d.join("Ajan").join("beceriler.json"))
}

fn dosya_imzasi(yol: &Path) -> Option<(u64, u64)> {
    let meta = std::fs::metadata(yol).ok()?;
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos() as u64);
    Some((mtime, meta.len()))
}

fn onbellek_guncelle(imza: Option<(u64, u64)>, liste: &[Beceri]) {
    let mut g = BECERI_ONBELLEK.lock().unwrap_or_else(|e| e.into_inner());
    *g = imza.map(|(m, l)| (m, l, liste.to_vec()));
}

/// Dosya yoksa bos liste; var ama okunamiyorsa hata.
fn yukle_yoldan(yol: &Path) -> Result<Vec<Beceri>, String> {
    // Okumadan once alinir: arada yazilan yeni dosyanin imzasi eski listeye yapismasin.
    let imza = dosya_imzasi(yol);
    if let Some((mtime, len)) = imza {
        let g = BECERI_ONBELLEK.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((cm, cl, ref liste)) = *g {
            if cm == mtime && cl == len {
                return Ok(liste.clone());
            }
        }
    }
    let liste: Vec<Beceri> = crate::dosya::json_liste(yol)?;
    onbellek_guncelle(imza, &liste);
    Ok(liste)
}

fn kaydet_yola(yol: &Path, liste: &[Beceri]) -> Result<(), String> {
    if let Some(ust) = yol.parent() {
        let _ = std::fs::create_dir_all(ust);
    }
    let veri = serde_json::to_string_pretty(liste).map_err(|e| e.to_string())?;
    crate::dosya::atomik_yaz(yol, veri).map_err(|e| format!("Beceriler kaydedilemedi: {e}"))
}

pub fn listele() -> Result<Vec<Beceri>, String> {
    dosya_yolu().map_or_else(|| Ok(Vec::new()), |p| yukle_yoldan(&p))
}

pub fn ekle(ad: &str, adimlar: &str) -> Result<String, String> {
    let yol = dosya_yolu().ok_or("LOCALAPPDATA bulunamadı")?;
    ekle_yola(&yol, ad, adimlar)
}

fn ekle_yola(yol: &Path, ad: &str, adimlar: &str) -> Result<String, String> {
    let ad = ad.trim();
    let adimlar = adimlar.trim();
    if ad.is_empty() || adimlar.is_empty() {
        return Err("Örnek: `/beceri ekle ders : Chrome ve Not Defteri aç`".into());
    }
    // Oku-degistir-yaz: baska surecin yazdigi kaybolmasin diye onbellekten degil diskten.
    let _k = crate::dosya::kilitle(yol);
    let mut liste: Vec<Beceri> = crate::dosya::json_liste(yol)?;
    let anahtar = fold(ad);
    if let Some(b) = liste.iter_mut().find(|x| fold(&x.ad) == anahtar) {
        b.adimlar = adimlar.to_string();
    } else {
        liste.push(Beceri { ad: ad.to_string(), adimlar: adimlar.to_string() });
    }
    kaydet_yola(yol, &liste)?;
    onbellek_guncelle(dosya_imzasi(yol), &liste);
    Ok(format!("Beceri kaydedildi: **{ad}**"))
}

pub fn sil(ad: &str) -> Result<String, String> {
    let yol = dosya_yolu().ok_or("LOCALAPPDATA bulunamadı")?;
    sil_yoldan(&yol, ad)
}

fn sil_yoldan(yol: &Path, ad: &str) -> Result<String, String> {
    let _k = crate::dosya::kilitle(yol);
    let mut liste: Vec<Beceri> = crate::dosya::json_liste(yol)?;
    let anahtar = fold(ad.trim());
    let once = liste.len();
    liste.retain(|x| fold(&x.ad) != anahtar);
    if liste.len() == once {
        return Err(format!("\"{}\" adında beceri yok.", ad.trim()));
    }
    kaydet_yola(yol, &liste)?;
    onbellek_guncelle(dosya_imzasi(yol), &liste);
    Ok(format!("Beceri silindi: **{}**", ad.trim()))
}

/// Kullanici istegiyle eslesen en fazla 2 beceriyi doner (NOCA skill injection).
pub fn eslesenler(istek: &str) -> Vec<Beceri> {
    eslesenler_listeden(&listele().unwrap_or_default(), istek)
}

/// Sozcuk ya da ekli hali: "dersi", "ders'e". Uc harflik ad yalniz yaygin eklerle uzar ("not" "noter"de gecmez).
fn sozcuk_mu(s: &str, ad: &str) -> bool {
    s.strip_prefix(ad).is_some_and(|ek| {
        ek.is_empty() || ek.starts_with('\'') || ad.chars().count() >= 4 && ek.chars().count() <= 6
            || ad.chars().count() == 3 && matches!(ek, "i" | "u" | "a" | "e" | "yi" | "yu" | "ya" | "ye" | "da" | "de" | "ta" | "te" | "um" | "im")
    })
}

fn eslesenler_listeden(liste: &[Beceri], istek: &str) -> Vec<Beceri> {
    let kat = fold(istek).replace(['’', '‘'], "'");
    if kat.is_empty() || liste.is_empty() {
        return Vec::new();
    }
    let sozler: Vec<&str> = kat.split(|c: char| !c.is_alphanumeric() && c != '\'').filter(|w| !w.is_empty()).collect();
    let mut bulunan: Vec<Beceri> = liste
        .iter()
        .filter(|b| {
            let ad = fold(&b.ad);
            let mut adlar = ad.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).peekable();
            adlar.peek().is_some() && adlar.all(|w| sozler.iter().any(|s| sozcuk_mu(s, w)))
        })
        .cloned()
        .collect();
    bulunan.truncate(2);
    bulunan
}

pub fn komut_isle(arg: &str) -> String {
    let t = arg.trim();
    let (ilk, kalan) = t.split_once(char::is_whitespace).unwrap_or((t, ""));
    let ilk = fold(ilk);
    if t.is_empty() || ilk == "listele" && kalan.is_empty() {
        let l = match listele() {
            Ok(l) => l,
            Err(e) => return e,
        };
        if l.is_empty() {
            return "Henüz kayıtlı beceri yok. Eklemek için: `/beceri ekle ders : Chrome ve Not Defteri aç`".into();
        }
        let mut s = String::from("**Kayıtlı beceriler:**\n");
        for b in l {
            s.push_str(&format!("- **{}**: {}\n", b.ad, b.adimlar));
        }
        return s.trim_end().to_string();
    }
    if ilk == "ekle" && !kalan.is_empty() {
        if let Some((ad, adimlar)) = kalan.split_once(':') {
            return ekle(ad, adimlar).unwrap_or_else(|e| e);
        }
        return "Ayırıcı `:` gerekli. Örnek: `/beceri ekle ders : Chrome ve Not Defteri aç`".into();
    }
    if ilk == "sil" && !kalan.is_empty() {
        return sil(kalan).unwrap_or_else(|e| e);
    }
    "Kullanım: `/beceri`, `/beceri ekle <ad> : <adımlar>`, `/beceri sil <ad>`".into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn beceri_eslesir() {
        let l = vec![
            Beceri { ad: "ders modu".into(), adimlar: "Chrome ve PDF aç".into() },
            Beceri { ad: "oyun modu".into(), adimlar: "Ollama VRAM boşalt".into() },
        ];
        let m = eslesenler_listeden(&l, "Hadi ders modu başlat");
        assert_eq!(m.len(), 1);
        assert_eq!(m[0].ad, "ders modu");
        assert!(eslesenler_listeden(&l, "havalar nasıl").is_empty());
    }

    #[test]
    fn beceri_baska_sozcugun_icinde_aranmaz() {
        let b = |ad: &str| [Beceri { ad: ad.into(), adimlar: "x".into() }];
        for (ad, m) in [("kod", "barkod oku"), ("not", "noter adresi"), ("iş", "bilgisayar neden yavaş"), ("ara", "karar ver"), ("ders modu", "önderse modül ekle")] {
            assert!(eslesenler_listeden(&b(ad), m).is_empty(), "{ad} / {m}");
        }
        for (ad, m) in [("kod", "kod yaz"), ("not", "notu aç"), ("ders modu", "ders modunu aç"), ("Ders", "Ders’e başla"), ("oyun modu", "OYUN MODU"), ("iş", "iş başlat")] {
            assert_eq!(eslesenler_listeden(&b(ad), m).len(), 1, "{ad} / {m}");
        }
        assert!(komut_isle("SİL").starts_with("Kullanım") && komut_isle("EKLE ders").contains("Ayırıcı"));
    }

    fn gecici(ad: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("ajan-beceri-{ad}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d.join("beceriler.json")
    }

    #[test]
    #[cfg(windows)]
    fn okunamayan_dosyanin_ustune_yazilmaz() {
        let yol = gecici("kilitli");
        ekle_yola(&yol, "ders", "Chrome aç").unwrap();
        let once = std::fs::read(&yol).unwrap();
        let tutan = crate::dosya::testler::okunamaz_yap(&yol);
        assert!(ekle_yola(&yol, "oyun", "Steam aç").unwrap_err().contains("okunamadı"));
        assert!(sil_yoldan(&yol, "ders").unwrap_err().contains("okunamadı"));
        drop(tutan);
        assert_eq!(std::fs::read(&yol).unwrap(), once);
        let _ = std::fs::remove_dir_all(yol.parent().unwrap());
    }

    #[test]
    fn es_zamanli_eklemeler_kaybolmaz() {
        let yol = gecici("yaris");
        std::thread::scope(|s| {
            for i in 0..8 {
                let yol = &yol;
                s.spawn(move || {
                    for j in 0..5 {
                        ekle_yola(yol, &format!("b{i}-{j}"), "adım").unwrap();
                    }
                });
            }
        });
        assert_eq!(crate::dosya::json_liste::<Beceri>(&yol).unwrap().len(), 40);
        let _ = std::fs::remove_dir_all(yol.parent().unwrap());
    }
}
