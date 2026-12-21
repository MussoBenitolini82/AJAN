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

fn onbellek_guncelle(yol: &Path, liste: &[Beceri]) {
    let mut g = BECERI_ONBELLEK.lock().unwrap_or_else(|e| e.into_inner());
    *g = dosya_imzasi(yol).map(|(m, l)| (m, l, liste.to_vec()));
}

fn yukle_yoldan(yol: &Path) -> Vec<Beceri> {
    let Some((mtime, len)) = dosya_imzasi(yol) else {
        return Vec::new();
    };
    {
        let g = BECERI_ONBELLEK.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((cm, cl, ref liste)) = *g {
            if cm == mtime && cl == len {
                return liste.clone();
            }
        }
    }
    let liste: Vec<Beceri> = std::fs::read_to_string(yol)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    if let Some((m, l)) = dosya_imzasi(yol) {
        let mut g = BECERI_ONBELLEK.lock().unwrap_or_else(|e| e.into_inner());
        *g = Some((m, l, liste.clone()));
    }
    liste
}

fn kaydet_yola(yol: &Path, liste: &[Beceri]) -> Result<(), String> {
    if let Some(ust) = yol.parent() {
        let _ = std::fs::create_dir_all(ust);
    }
    let veri = serde_json::to_string_pretty(liste).map_err(|e| e.to_string())?;
    std::fs::write(yol, veri).map_err(|e| format!("Beceriler kaydedilemedi: {e}"))
}

pub fn listele() -> Vec<Beceri> {
    dosya_yolu().map_or_else(Vec::new, |p| yukle_yoldan(&p))
}

pub fn ekle(ad: &str, adimlar: &str) -> Result<String, String> {
    let ad = ad.trim();
    let adimlar = adimlar.trim();
    if ad.is_empty() || adimlar.is_empty() {
        return Err("Örnek: `/beceri ekle ders : Chrome ve Not Defteri aç`".into());
    }
    let yol = dosya_yolu().ok_or("LOCALAPPDATA bulunamadı")?;
    let mut liste = yukle_yoldan(&yol);
    let anahtar = fold(ad);
    if let Some(b) = liste.iter_mut().find(|x| fold(&x.ad) == anahtar) {
        b.adimlar = adimlar.to_string();
    } else {
        liste.push(Beceri { ad: ad.to_string(), adimlar: adimlar.to_string() });
    }
    kaydet_yola(&yol, &liste)?;
    onbellek_guncelle(&yol, &liste);
    Ok(format!("Beceri kaydedildi: **{ad}**"))
}

pub fn sil(ad: &str) -> Result<String, String> {
    let yol = dosya_yolu().ok_or("LOCALAPPDATA bulunamadı")?;
    let mut liste = yukle_yoldan(&yol);
    let anahtar = fold(ad.trim());
    let once = liste.len();
    liste.retain(|x| fold(&x.ad) != anahtar);
    if liste.len() == once {
        return Err(format!("\"{}\" adında beceri yok.", ad.trim()));
    }
    kaydet_yola(&yol, &liste)?;
    onbellek_guncelle(&yol, &liste);
    Ok(format!("Beceri silindi: **{}**", ad.trim()))
}

/// Kullanici istegiyle eslesen en fazla 2 beceriyi doner (NOCA skill injection).
pub fn eslesenler(istek: &str) -> Vec<Beceri> {
    eslesenler_listeden(&listele(), istek)
}

fn eslesenler_listeden(liste: &[Beceri], istek: &str) -> Vec<Beceri> {
    let kat = fold(istek);
    if kat.is_empty() || liste.is_empty() {
        return Vec::new();
    }
    let mut bulunan: Vec<Beceri> = liste
        .iter()
        .filter(|b| {
            let ad = fold(&b.ad);
            !ad.is_empty() && (kat.contains(&ad) || ad.split_whitespace().all(|w| w.len() >= 3 && kat.contains(w)))
        })
        .cloned()
        .collect();
    bulunan.truncate(2);
    bulunan
}

pub fn komut_isle(arg: &str) -> String {
    let t = arg.trim();
    if t.is_empty() || t.eq_ignore_ascii_case("listele") {
        let l = listele();
        if l.is_empty() {
            return "Henüz kayıtlı beceri yok. Eklemek için: `/beceri ekle ders : Chrome ve Not Defteri aç`".into();
        }
        let mut s = String::from("**Kayıtlı beceriler:**\n");
        for b in l {
            s.push_str(&format!("- **{}**: {}\n", b.ad, b.adimlar));
        }
        return s.trim_end().to_string();
    }
    if let Some(kalan) = t.strip_prefix("ekle ").or_else(|| t.strip_prefix("Ekle ")) {
        if let Some((ad, adimlar)) = kalan.split_once(':') {
            return ekle(ad, adimlar).unwrap_or_else(|e| e);
        }
        return "Ayırıcı `:` gerekli. Örnek: `/beceri ekle ders : Chrome ve Not Defteri aç`".into();
    }
    if let Some(ad) = t.strip_prefix("sil ").or_else(|| t.strip_prefix("Sil ")) {
        return sil(ad).unwrap_or_else(|e| e);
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
}
