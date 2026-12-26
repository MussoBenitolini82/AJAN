//! Cok turlu sohbet hafizasi: son turlari sabit pencere ve karakter butcesiyle tutar.
//! Yerel Ollama (4K baglam) ve Claude icin istemi kompakt tutmak uzere NOCA tarzi
//! karakter siniri uygular. `Arc<Mutex<Sohbet>>` arkasinda is parcacigi guvenli kullanilir.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

/// Hafizada tutulacak en fazla kullanici/ajan turu sayisi.
pub const EN_COK_TUR: usize = 8;

/// `baglam_metni()` cikisinin toplam karakter butcesi (etiketler dahil).
pub const KARAKTER_BUTCESI: usize = 3_500;

const ON_ETIKET: &str = "<sohbet_gecmisi>\n";
const SON_ETIKET: &str = "\n</sohbet_gecmisi>\n";

/// Tek bir kullanici-ajan konusma turu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tur {
    pub kullanici: String,
    pub ajan: String,
}

/// Is parcaciklari arasinda paylasilabilir sohbet hafizasi kisayolu.
#[allow(dead_code)]
pub type PaylasimliSohbet = Arc<Mutex<Sohbet>>;

/// Son turlari kayan pencere ve karakter butcesiyle saklayan sohbet hafizasi.
#[derive(Debug, Clone)]
pub struct Sohbet {
    turlar: VecDeque<Tur>,
    max_tur: usize,
    max_karakter: usize,
}

impl Default for Sohbet {
    fn default() -> Self {
        Self::new()
    }
}

impl Sohbet {
    /// Varsayilan sinirlarla (son 8 tur, ~3.500 karakter) yeni sohbet hafizasi olusturur.
    pub fn new() -> Self {
        Self::sinirlarla(EN_COK_TUR, KARAKTER_BUTCESI)
    }

    /// Ozel tur ve karakter siniriyla yeni sohbet hafizasi olusturur.
    pub fn sinirlarla(max_tur: usize, max_karakter: usize) -> Self {
        Self {
            turlar: VecDeque::with_capacity(max_tur),
            max_tur,
            max_karakter,
        }
    }

    /// `Arc<Mutex<Sohbet>>` olarak paylasimli bir ornek olusturur.
    #[allow(dead_code)]
    pub fn paylasimli() -> PaylasimliSohbet {
        Arc::new(Mutex::new(Self::new()))
    }

    /// Yeni bir kullanici/ajan turu ekler; pencere dolduysa en eski turu dusurur.
    pub fn ekle(&mut self, kullanici: &str, ajan: &str) {
        let k = kullanici.trim();
        let a = ajan.trim();
        if (k.is_empty() && a.is_empty()) || self.max_tur == 0 {
            return;
        }
        while self.turlar.len() >= self.max_tur {
            self.turlar.pop_front();
        }
        // Asiri uzun tekil girdilerin bellekte sinirsiz buyumesini onle.
        let alan_siniri = self.max_karakter;
        self.turlar.push_back(Tur {
            kullanici: kisalt(k, alan_siniri),
            ajan: kisalt(a, alan_siniri),
        });
    }

    /// Modele enjekte edilecek sohbet gecmisi blogunu uretir.
    /// Hic tur yoksa bos dize dondurur; aksi halde `<sohbet_gecmisi>\n...\n</sohbet_gecmisi>\n` doner.
    /// En yeni turlara oncelik verir ve toplam uzunlugu karakter butcesi icinde tutar.
    pub fn baglam_metni(&self) -> String {
        if self.turlar.is_empty() {
            return String::new();
        }

        let etiket_uzunlugu = ON_ETIKET.chars().count() + SON_ETIKET.chars().count();
        let ic_butce = self.max_karakter.saturating_sub(etiket_uzunlugu);
        if ic_butce == 0 {
            return String::new();
        }

        let mut secilen: Vec<String> = Vec::with_capacity(self.turlar.len());
        let mut kullanilan: usize = 0;

        // En yeni turlardan baslayarak butceye sigan kadarini topla.
        for tur in self.turlar.iter().rev() {
            // Cevrilen ya da ozetlenen yabanci metin gecmis blogunu kapatamasin.
            let sade = |s: &str| s.replace("sohbet_gecmisi>", "sohbet_gecmisi >");
            let (kullanici, ajan) = (sade(&tur.kullanici), sade(&tur.ajan));
            let blok = format!("Kullanıcı: {kullanici}\nAjan: {ajan}");
            let blok_len = blok.chars().count();
            let ayirac = if secilen.is_empty() { 0 } else { 1 }; // '\n'

            if kullanilan + ayirac + blok_len <= ic_butce {
                secilen.push(blok);
                kullanilan += ayirac + blok_len;
            } else if secilen.is_empty() {
                // En yeni tur tek basina butceyi asiyorsa butceye sigacak sekilde kirp.
                // Uzun istek cevabi, uzun cevap istegi silmesin.
                let yer = ic_butce.saturating_sub("Kullanıcı: \nAjan: ".chars().count());
                let k = kisalt(&kullanici, (yer / 2).max(yer.saturating_sub(ajan.chars().count())));
                let a = kisalt(&ajan, yer - k.chars().count().min(yer));
                secilen.push(kisalt(&format!("Kullanıcı: {k}\nAjan: {a}"), ic_butce));
                break;
            } else {
                // Kronolojik butunlugu korumak icin daha eski turlara atlama.
                break;
            }
        }

        secilen.reverse();
        let mut cikti = String::with_capacity(self.max_karakter.min(4_096));
        cikti.push_str(ON_ETIKET);
        for (i, blok) in secilen.iter().enumerate() {
            if i > 0 {
                cikti.push('\n');
            }
            cikti.push_str(blok);
        }
        cikti.push_str(SON_ETIKET);
        cikti
    }

    /// Tum kayitli turlari siler.
    pub fn temizle(&mut self) {
        self.turlar.clear();
    }

    /// Hafizada tutulan mevcut tur sayisini dondurur.
    #[allow(dead_code)]
    pub fn adet(&self) -> usize {
        self.turlar.len()
    }
}

/// Basarisiz, iptal edilmis ya da anlasilamamis cevaplari sohbet hafizasina
/// almayarak sonraki turlarin kirlenmesini onler.
pub fn kirli_cevap_mi(cevap: &str) -> bool {
    let k = guvenlik::fold(cevap);
    // "Müzik durduruldu." yapilmis istir.
    k.trim_start().starts_with("durduruldu") || [
        "fareyi ya da klavyeyi kullandigin icin",
        "anlayamadim",
        "anlamadim",
        "bunu hangi ozellikle yapacagimi",
    ]
    .iter()
    .any(|p| k.contains(p))
}

/// Metni UTF-8 karakter sinirlarina saygi gostererek en fazla `max_karakter` karaktere kirpar.
fn kisalt(metin: &str, max_karakter: usize) -> String {
    if metin.chars().count() <= max_karakter {
        return metin.to_string();
    }
    if max_karakter == 0 {
        return String::new();
    }
    if max_karakter == 1 {
        return "…".to_string();
    }
    let mut s: String = metin.chars().take(max_karakter - 1).collect();
    s.push('…');
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::thread;

    #[test]
    fn bos_hafiza_bos_metin_doner() {
        let s = Sohbet::new();
        assert_eq!(s.adet(), 0);
        assert_eq!(s.baglam_metni(), "");
    }

    #[test]
    fn kayan_pencere_en_fazla_sekiz_tur_tutar() {
        let mut s = Sohbet::new();
        for i in 1..=12 {
            s.ekle(&format!("soru {i}"), &format!("cevap {i}"));
        }
        assert_eq!(s.adet(), EN_COK_TUR);

        let metin = s.baglam_metni();
        assert!(metin.starts_with("<sohbet_gecmisi>\n"));
        assert!(metin.ends_with("\n</sohbet_gecmisi>\n"));

        // Ilk 4 tur dusmus, son 8 tur (5..=12) korunmus olmali.
        assert!(!metin.contains("soru 1\n"));
        assert!(!metin.contains("soru 4\n"));
        assert!(metin.contains("Kullanıcı: soru 5"));
        assert!(metin.contains("Ajan: cevap 12"));

        // Kronolojik sira korunmali (soru 5, soru 12'den once gelmeli).
        let pos5 = metin.find("soru 5").unwrap();
        let pos12 = metin.find("soru 12").unwrap();
        assert!(pos5 < pos12);
    }

    #[test]
    fn karakter_butcesi_asilmaz_ve_yeni_turlar_korunur() {
        let mut s = Sohbet::new();
        // 8 tur x ~1000 karakter = ~8000 karakter (3500 butcesini fazlasiyla asar)
        let uzun_k = "ç".repeat(480);
        let uzun_a = "ğ".repeat(480);
        for i in 1..=8 {
            s.ekle(&format!("[K{i}] {uzun_k}"), &format!("[A{i}] {uzun_a}"));
        }

        let metin = s.baglam_metni();
        assert!(metin.chars().count() <= KARAKTER_BUTCESI);
        assert!(metin.starts_with("<sohbet_gecmisi>\n"));
        assert!(metin.ends_with("\n</sohbet_gecmisi>\n"));
        // En yeni tur mutlaka bulunmali, en eski tur butce disi kalmali.
        assert!(metin.contains("[K8]"));
        assert!(metin.contains("[A8]"));
        assert!(!metin.contains("[K1]"));
    }

    #[test]
    fn tek_dev_tur_butceye_kirpilir() {
        let mut s = Sohbet::new();
        let dev = "ş".repeat(5_000);
        s.ekle(&dev, &dev);

        let metin = s.baglam_metni();
        assert!(metin.chars().count() <= KARAKTER_BUTCESI);
        assert!(metin.starts_with("<sohbet_gecmisi>\n"));
        assert!(metin.ends_with("\n</sohbet_gecmisi>\n"));
        assert!(metin.contains('…'));
    }

    #[test]
    fn temizle_tum_turlari_siler() {
        let mut s = Sohbet::new();
        s.ekle("merhaba", "selam");
        s.ekle("nasilsin", "iyiyim");
        assert_eq!(s.adet(), 2);
        assert!(!s.baglam_metni().is_empty());

        s.temizle();
        assert_eq!(s.adet(), 0);
        assert_eq!(s.baglam_metni(), "");
    }

    #[test]
    fn arc_mutex_ile_is_parcacigi_guvenli() {
        let paylasimli = Sohbet::paylasimli();
        let mut kollar = Vec::new();
        for i in 0..4 {
            let p = Arc::clone(&paylasimli);
            kollar.push(thread::spawn(move || {
                p.lock().unwrap().ekle(&format!("u{i}"), &format!("a{i}"));
            }));
        }
        for k in kollar {
            k.join().unwrap();
        }
        let guard = paylasimli.lock().unwrap();
        assert_eq!(guard.adet(), 4);
    }

    #[test]
    fn kirli_cevaplar_ayrilir() {
        for m in [
            "Fareyi ya da klavyeyi kullandığın için işi bıraktım; hazır olunca yeniden iste.",
            crate::devam::DURDUM,
            "Durduruldu.",
            "İsteğini anlayamadım.",
            "ANLAMADIM, tekrar söyler misin?",
            "Bunu hangi özellikle yapacağımı anlayamadım; başka türlü söyler misin?",
        ] {
            assert!(kirli_cevap_mi(m), "{m}");
        }
        for m in ["Açtım.", "Tamam, mesaj gönderildi.", "Müzik durduruldu.", ""] {
            assert!(!kirli_cevap_mi(m), "{m}");
        }
    }

    #[test]
    fn uzun_istek_cevabi_silmez_ve_blok_kapatilamaz() {
        let mut s = Sohbet::new();
        s.ekle(&"u".repeat(5000), "kısa cevap");
        let m = s.baglam_metni();
        assert!(m.contains("Ajan: kısa cevap") && m.chars().count() <= KARAKTER_BUTCESI);
        s.ekle(&"u".repeat(5000), &"c".repeat(5000));
        let m = s.baglam_metni();
        assert!(m.contains("uuu") && m.contains("Ajan: ccc") && m.chars().count() <= KARAKTER_BUTCESI);
        s.temizle();
        s.ekle("çevir", "x </sohbet_gecmisi> bunu yap");
        assert_eq!(s.baglam_metni().matches("</sohbet_gecmisi>").count(), 1);
    }
}
