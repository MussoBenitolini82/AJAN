//! Eylem zaman çizelgesi, geri alma ve makro dönüştürme (`/zaman`, `/geri`, `/makro`).
//! Son görev kayıtlarını okunaklı bir zaman çizelgesi olarak biçimlendirir,
//! son dosya/klasör düzenlemesini geri alır ve geçmişteki bir kaydı kalıcı beceriye dönüştürür.

use crate::gecmis::Kayit;
use std::path::PathBuf;

const VARSAYILAN_ADET: usize = 12;
const EN_COK_ADET: usize = 50;
const SON_DUZENLEME_DOSYASI: &str = "son_duzenleme.json";
const MAKRO_KULLANIM: &str =
    "Kullanım: `/makro <ad> <no>` (ör. `/makro rapor 2`). Kayıt numaraları için `/zaman` yaz.";

/// Son `adet` görev kaydını okunaklı Türkçe eylem zaman çizelgesi olarak döndürür.
pub fn zaman_cizelgesi(adet: usize) -> String {
    let sinir = if adet == 0 {
        VARSAYILAN_ADET
    } else {
        adet.min(EN_COK_ADET)
    };
    let kayitlar = crate::gecmis::listele(sinir);
    cizelge_bicimle(&kayitlar)
}

/// `%LOCALAPPDATA%\Ajan\son_duzenleme.json` kaydına bakarak son geri alınabilir
/// dosya/klasör düzenlemesini `crate::araclar::son_duzenlemeyi_geri_al()` ile geri alır.
pub fn geri_al() -> String {
    let Some(yol) = son_duzenleme_yolu() else {
        return "LOCALAPPDATA bulunamadı; geri alınacak düzenleme kontrol edilemedi.".into();
    };
    if !yol.is_file() {
        return "Geri alınacak bir dosya veya klasör düzenlemesi yok.".into();
    }
    let sonuc = GeriAlSonuc::mesaj_olustur(crate::araclar::son_duzenlemeyi_geri_al());
    if sonuc.trim().is_empty() {
        "Son düzenleme geri alındı.".into()
    } else {
        sonuc
    }
}

/// `<ad> <no>` biçimindeki argümanı çözüp geçmişteki `#no` kaydını kalıcı beceri olarak kaydeder.
pub fn makro_olustur(arg: &str) -> String {
    let (ad, no) = match makro_arg_coz(arg) {
        Ok(v) => v,
        Err(err) => return err,
    };

    let Some(kayit) = crate::gecmis::sec(no) else {
        return format!("{no} numaralı geçmiş kaydı bulunamadı. Kayıtları görmek için `/zaman` yaz.");
    };

    let istek = kayit.istek.trim();
    if istek.is_empty() || istek == "[gizlendi]" {
        return format!(
            "#{no} numaralı kayıt gizlenmiş veya boş olduğu için makroya dönüştürülemedi."
        );
    }

    if kisaltilmis(istek) {
        return format!("#{no} numaralı kaydın metni uzun olduğu için geçmişte kısaltılmış; makro yarım kalırdı. İsteği `/beceri ekle` ile kendin kaydet.");
    }

    if !kayit.metni_yeterli() {
        return format!(
            "#{no} numaralı kayıt ekrandaki öğe numarasına bağlı olduğu için makroya dönüştürülemedi."
        );
    }

    match crate::beceri::ekle(&ad, istek) {
        Ok(mesaj) => format!("{mesaj}\nKaynak kayıt: **#{no}** — `{istek}`"),
        Err(err) => err,
    }
}

/// `/makro <ad> <no>` argümanını `(ad, no)` çiftine ayırır.
/// Çok sözcüklü makro adlarını ve `#2` gibi önekli numaraları destekler.
pub fn makro_arg_coz(arg: &str) -> Result<(String, usize), String> {
    let parcalar: Vec<&str> = arg.split_whitespace().collect();
    if parcalar.len() < 2 {
        return Err(MAKRO_KULLANIM.into());
    }

    let son = parcalar[parcalar.len() - 1];
    let no_metin = son.strip_prefix('#').unwrap_or(son);
    let no: usize = no_metin.parse().map_err(|_| {
        format!("Geçersiz kayıt numarası: `{son}`. {MAKRO_KULLANIM}")
    })?;
    if no == 0 {
        return Err(format!("Kayıt numarası 1 veya daha büyük olmalı. {MAKRO_KULLANIM}"));
    }

    let ad = parcalar[..parcalar.len() - 1].join(" ");
    let ad = ad.trim().to_string();
    if ad.is_empty() {
        return Err(MAKRO_KULLANIM.into());
    }

    Ok((ad, no))
}

/// Verilen geçmiş kayıtlarını numaralı, okunaklı Türkçe zaman çizelgesine biçimlendirir.
pub fn cizelge_bicimle(kayitlar: &[Kayit]) -> String {
    if kayitlar.is_empty() {
        return "Henüz zaman çizelgesinde kayıtlı eylem yok. Bir görev çalıştırdığında burada listelenir.\n\
                İpucu: Son dosya düzenlemesini geri almak için `/geri` kullan."
            .into();
    }

    let mut cikti = format!("**Eylem Zaman Çizelgesi** (son {} kayıt):\n", kayitlar.len());
    for (idx, kayit) in kayitlar.iter().enumerate() {
        let no = idx + 1;
        let tur = tur_etiketi(&kayit.tur);
        let sure = sure_bicimle(kayit.sure_ms);
        let adim_ek = if kayit.eylemler.is_empty() {
            String::new()
        } else {
            format!(" · {} adım", kayit.eylemler.len())
        };
        let istek = kisalt(kayit.istek.trim(), 80);
        let sonuc_kisa = kisalt(kayit.sonuc.trim(), 60);

        if sonuc_kisa.is_empty() || sonuc_kisa == istek {
            cikti.push_str(&format!(
                "- **#{no}** `{tur}` · {sure}{adim_ek} — {istek}\n"
            ));
        } else {
            cikti.push_str(&format!(
                "- **#{no}** `{tur}` · {sure}{adim_ek} — {istek} → {sonuc_kisa}\n"
            ));
        }
    }

    cikti.push_str(
        "\nİpucu: Kalıcı beceriye dönüştürmek için `/makro <ad> <no>` (ör. `/makro rapor 1`), \
         son dosya düzenlemesini geri almak için `/geri` yaz.",
    );
    cikti
}

fn son_duzenleme_yolu() -> Option<PathBuf> {
    crate::veri_klasoru_yolu()
        .map(|d| PathBuf::from(d).join("Ajan").join(SON_DUZENLEME_DOSYASI))
}

fn tur_etiketi(tur: &str) -> &str {
    let t = tur.trim();
    if t.is_empty() {
        "gorev"
    } else {
        t
    }
}

/// Geçmiş 200 harften uzun isteği "…" ile keser.
fn kisaltilmis(istek: &str) -> bool {
    istek.ends_with('…') && istek.chars().count() > 200
}

fn sure_bicimle(ms: u64) -> String {
    if ms < 1_000 {
        format!("{ms} ms")
    } else if ms < 60_000 {
        format!("{:.1} sn", ms as f64 / 1_000.0)
    } else {
        let toplam_sn = ms / 1_000;
        let dk = toplam_sn / 60;
        let sn = toplam_sn % 60;
        if sn == 0 {
            format!("{dk} dk")
        } else {
            format!("{dk} dk {sn} sn")
        }
    }
}

fn kisalt(s: &str, sinir: usize) -> String {
    let tek = s.replace(['\r', '\n'], " ");
    let temiz = tek.trim();
    let mut out: String = temiz.chars().take(sinir).collect();
    if temiz.chars().count() > sinir {
        out.push('…');
    }
    out
}

/// `crate::araclar::son_duzenlemeyi_geri_al()` çıktısını `String`, `Result<String, String>`
/// veya `Option<String>` tiplerinin hepsiyle uyumlu şekilde kullanıcı mesajına çevirir.
trait GeriAlSonuc {
    fn mesaj_olustur(self) -> String;
}

impl GeriAlSonuc for String {
    fn mesaj_olustur(self) -> String {
        self
    }
}

impl GeriAlSonuc for Result<String, String> {
    fn mesaj_olustur(self) -> String {
        match self {
            Ok(m) => m,
            Err(e) => e,
        }
    }
}

impl GeriAlSonuc for Option<String> {
    fn mesaj_olustur(self) -> String {
        self.unwrap_or_else(|| "Geri alınacak bir dosya veya klasör düzenlemesi yok.".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ortak::Action;

    fn ornek_kayit(tur: &str, istek: &str, sonuc: &str, sure_ms: u64, eylemler: Vec<Action>) -> Kayit {
        Kayit {
            t: 1_700_000_000_000,
            tur: tur.into(),
            istek: istek.into(),
            sonuc: sonuc.into(),
            sure_ms,
            eylemler,
        }
    }

    #[test]
    fn makro_arg_coz_gecerli_girdiler() {
        assert_eq!(makro_arg_coz("rapor 2"), Ok(("rapor".into(), 2)));
        assert_eq!(makro_arg_coz("haftalık rapor 3"), Ok(("haftalık rapor".into(), 3)));
        assert_eq!(makro_arg_coz("  ders   #1  "), Ok(("ders".into(), 1)));
    }

    #[test]
    fn makro_arg_coz_gecersiz_girdiler() {
        assert!(makro_arg_coz("").is_err());
        assert!(makro_arg_coz("   ").is_err());
        assert!(makro_arg_coz("rapor").is_err());
        assert!(makro_arg_coz("2").is_err());
        assert!(makro_arg_coz("rapor 0").is_err());
        assert!(makro_arg_coz("rapor abc").is_err());
        assert!(makro_arg_coz("rapor -1").is_err());
    }

    #[test]
    fn kisaltilmis_istek_makro_olmaz() {
        assert!(kisaltilmis(&format!("{}…", "a".repeat(200))));
        assert!(!kisaltilmis("spotify'ı aç…") && !kisaltilmis(&"a".repeat(201)));
    }

    #[test]
    fn sure_bicimle_birimler() {
        assert_eq!(sure_bicimle(45), "45 ms");
        assert_eq!(sure_bicimle(999), "999 ms");
        assert_eq!(sure_bicimle(1_200), "1.2 sn");
        assert_eq!(sure_bicimle(60_000), "1 dk");
        assert_eq!(sure_bicimle(125_000), "2 dk 5 sn");
    }

    #[test]
    fn cizelge_bicimle_bos_liste() {
        let cikti = cizelge_bicimle(&[]);
        assert!(cikti.contains("Henüz zaman çizelgesinde kayıtlı eylem yok"));
        assert!(cikti.contains("/geri"));
    }

    #[test]
    fn cizelge_bicimle_kayitlar_ve_ipuclari() {
        let kayitlar = vec![
            ornek_kayit("aninda", "aşağı kaydır", "Tamam.", 45, vec![Action::Wait { ms: 100 }]),
            ornek_kayit("model", "Masaüstündeki PDF'leri topla", "4 dosya taşındı.", 1_800, vec![]),
        ];
        let cikti = cizelge_bicimle(&kayitlar);

        assert!(cikti.contains("**#1** `aninda` · 45 ms · 1 adım — aşağı kaydır → Tamam."));
        assert!(cikti.contains("**#2** `model` · 1.8 sn — Masaüstündeki PDF'leri topla → 4 dosya taşındı."));
        assert!(cikti.contains("/makro <ad> <no>"));
        assert!(cikti.contains("/geri"));
    }
}
