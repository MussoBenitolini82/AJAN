//! Adım Adım Etkileşimli Rehber Modu (`/rehber <hedef>`, `/sonraki`, `/rehber kapat`).
//!
//! Verilen bir hedefi yerel Ollama (`think: false`, `keep_alive: "5m"`) ile
//! 3–6 kısa, numaralı Türkçe adıma böler ve kullanıcıyı tek tek yönlendirir.
//! Ollama kapalıysa veya erişilemezse temiz bir 3 adımlı şablona düşer.

use crate::ayarlar::Ayarlar;
use serde_json::json;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const EN_AZ_ADIM: usize = 3;
const EN_COK_ADIM: usize = 6;
const SONRAKI_IPUCU: &str = "Hazır olunca \"/sonraki\" yaz veya \"sonraki adım\" de.";
const SON_ADIM_IPUCU: &str = "Son adım! Tamamlayınca \"/sonraki\" yaz veya \"sonraki adım\" de.";

const REHBER_SISTEM_ISTEMI: &str = "\
Türkçe konuşan pratik bir masaüstü rehber asistanısın. \
Kullanıcının hedefini 3 ile 6 arasında kısa, net, uygulanabilir ve numaralı Türkçe adıma böl. \
Her adım tek satır olsun ve `1. `, `2. `, `3. ` biçiminde başlasın. \
Giriş, kapanış, alt madde veya ekstra açıklama yazma.";

/// Etkin bir adım adım rehber oturumunun durumu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RehberOturum {
    pub hedef: String,
    pub adimlar: Vec<String>,
    pub mevcut: usize,
}

/// İş parçacığı güvenli rehber oturumu yöneticisi.
#[derive(Debug, Clone, Default)]
pub struct RehberYonetici {
    oturum: Arc<Mutex<Option<RehberOturum>>>,
    /// Her baslatma ve kapatmada artar: gec gelen model cevabi yeni ya da kapatilmis rehberin ustune yazmaz.
    nesil: Arc<AtomicU64>,
}

impl RehberYonetici {
    /// Boş bir rehber yöneticisi oluşturur.
    pub fn new() -> Self {
        Self::default()
    }

    /// Etkin bir rehber oturumu olup olmadığını döner.
    #[allow(dead_code)]
    pub fn aktif_mi(&self) -> bool {
        self.oturum
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_some()
    }

    /// Verilen `hedef` için yeni bir adım adım rehber başlatır.
    ///
    /// Yerel Ollama açıksa hedefi 3–6 numaralı Türkçe adıma böler;
    /// kapalıysa veya yanıt alınamazsa 3 adımlı yedek şablonu kullanır.
    /// Oturumu 0. adımda saklar ve 1. adımı döner.
    pub fn baslat(&mut self, ayar: &Ayarlar, hedef: &str) -> String {
        let temiz_hedef = hedef.trim();
        if temiz_hedef.is_empty() {
            return "Kullanım: /rehber <hedef> (ör. /rehber Rust projesi başlat) · /sonraki · /rehber kapat"
                .to_string();
        }

        let nesil = self.nesil.fetch_add(1, Ordering::SeqCst) + 1;
        let uretilen = ollama_adim_uret(ayar, temiz_hedef);
        self.yerlestir(nesil, temiz_hedef, uretilen)
    }

    fn yerlestir(&mut self, nesil: u64, temiz_hedef: &str, uretilen: Option<Vec<String>>) -> String {
        let (adimlar, cevrimdisi) = match uretilen {
            Some(liste) => (liste, false),
            None => (yedek_adimlar(temiz_hedef), true),
        };

        let toplam = adimlar.len();
        let ilk_adim = adimlar[0].clone();

        {
            let mut kilit = self.oturum.lock().unwrap_or_else(|e| e.into_inner());
            if self.nesil.load(Ordering::SeqCst) != nesil {
                return format!("“{temiz_hedef}” rehberi bırakıldı.");
            }
            *kilit = Some(RehberOturum {
                hedef: temiz_hedef.to_string(),
                adimlar,
                mevcut: 0,
            });
        }

        let ipucu = if toplam <= 1 {
            SON_ADIM_IPUCU
        } else {
            SONRAKI_IPUCU
        };

        if cevrimdisi {
            format!(
                "**Rehber:** {temiz_hedef} *(yerel şablon)*\n**Adım 1/{toplam}:** {ilk_adim}\n{ipucu}"
            )
        } else {
            format!("**Rehber:** {temiz_hedef}\n**Adım 1/{toplam}:** {ilk_adim}\n{ipucu}")
        }
    }

    /// Bir sonraki adıma geçer; son adım da tamamlandıysa oturumu temizleyip bitiş mesajı döner.
    pub fn sonraki(&mut self) -> String {
        let mut kilit = self.oturum.lock().unwrap_or_else(|e| e.into_inner());
        let Some(oturum) = kilit.as_mut() else {
            return "Aktif rehber oturumu yok. Başlatmak için: /rehber <hedef>".to_string();
        };

        let sonraki_indeks = oturum.mevcut + 1;
        let toplam = oturum.adimlar.len();

        if sonraki_indeks >= toplam {
            let hedef = oturum.hedef.clone();
            *kilit = None;
            return format!("Rehber tamamlandı! (\"{hedef}\" — {toplam}/{toplam} adım bitti)");
        }

        oturum.mevcut = sonraki_indeks;
        let adim_no = sonraki_indeks + 1;
        let metin = &oturum.adimlar[sonraki_indeks];
        let ipucu = if adim_no == toplam {
            SON_ADIM_IPUCU
        } else {
            SONRAKI_IPUCU
        };

        format!("**Adım {adim_no}/{toplam}:** {metin}\n{ipucu}")
    }

    /// Mevcut rehber oturumunun özet durumunu döner.
    pub fn durum(&self) -> String {
        let kilit = self.oturum.lock().unwrap_or_else(|e| e.into_inner());
        let Some(oturum) = kilit.as_ref() else {
            return "Aktif rehber oturumu yok. Başlatmak için: /rehber <hedef>".to_string();
        };

        let toplam = oturum.adimlar.len();
        let adim_no = (oturum.mevcut + 1).min(toplam);
        let metin = oturum
            .adimlar
            .get(oturum.mevcut)
            .map(String::as_str)
            .unwrap_or("");
        let kalan = toplam.saturating_sub(adim_no);

        format!(
            "**Aktif Rehber:** {}\n**Adım {adim_no}/{toplam}:** {metin}\nKalan adım: {kalan} · {SONRAKI_IPUCU}",
            oturum.hedef
        )
    }

    /// Etkin rehber oturumunu kapatır ve belleği temizler.
    pub fn kapat(&mut self) -> String {
        let mut kilit = self.oturum.lock().unwrap_or_else(|e| e.into_inner());
        self.nesil.fetch_add(1, Ordering::SeqCst);
        match kilit.take() {
            Some(oturum) => format!("Rehber kapatıldı: {}", oturum.hedef),
            None => "Kapatılacak aktif rehber oturumu yok.".to_string(),
        }
    }
}

// ---------------------------------------------------------------------------
// Yerel Ollama cagrisi ve numarali adim ayiklama
// ---------------------------------------------------------------------------

fn ollama_chat_url(ollama_url: &str) -> String {
    let taban = ollama_url
        .trim()
        .trim_end_matches('/')
        .trim_end_matches("/v1");
    format!("{taban}/api/chat")
}

fn dusunce_temizle(s: &str) -> String {
    let temiz = if let Some((_, arka)) = s.split_once("</think>") {
        arka
    } else {
        s
    };
    temiz.trim().to_string()
}

fn ollama_adim_uret(ayar: &Ayarlar, hedef: &str) -> Option<Vec<String>> {
    if !crate::api::ollama_hazir(&ayar.ollama_url) {
        return None;
    }

    let yanit = ollama_sohbet_istegi(ayar, hedef).ok()?;
    let adimlar = adimlari_ayikla(&yanit);
    if adimlar.len() >= EN_AZ_ADIM {
        Some(adimlar)
    } else {
        None
    }
}

fn ollama_sohbet_istegi(ayar: &Ayarlar, hedef: &str) -> Result<String, String> {
    let url = ollama_chat_url(&ayar.ollama_url);
    let govde = json!({
        "model": ayar.ollama_model,
        "stream": false,
        "think": false,
        "keep_alive": crate::api::OLLAMA_KEEP_ALIVE,
        "options": {
            "temperature": 0.2,
            "num_ctx": 4096
        },
        "messages": [
            {
                "role": "system",
                "content": REHBER_SISTEM_ISTEMI
            },
            {
                "role": "user",
                "content": format!("Hedef: {hedef}\n\n3 ile 6 arasında kısa, numaralı Türkçe adım yaz.")
            }
        ]
    });

    let val = crate::yerel_http::post_json(&url, &govde, Duration::from_secs(45))?;
    let icerik = val["message"]["content"]
        .as_str()
        .ok_or_else(|| "Ollama yanıtında içerik yok".to_string())?;
    Ok(dusunce_temizle(icerik))
}

/// Model çıktısından numaralı adımları (`1. ...`, `1) ...`, `1- ...`, `Adım 1: ...`) ayıklar.
/// En çok `EN_COK_ADIM` (6) adım döner.
pub fn adimlari_ayikla(ham: &str) -> Vec<String> {
    let temiz = dusunce_temizle(ham);
    let mut adimlar = Vec::new();

    for satir in temiz.lines() {
        if let Some(metin) = numarali_satiri_coz(satir) {
            adimlar.push(metin);
            if adimlar.len() >= EN_COK_ADIM {
                break;
            }
        }
    }

    adimlar
}

/// Tek bir satır numaralı adım biçimindeyse numara önekini temizleyip içeriği döner.
fn numarali_satiri_coz(satir: &str) -> Option<String> {
    let mut s = satir.trim();
    if s.is_empty() {
        return None;
    }

    // Başta liste işareti veya kalın markdown varsa sıyır (ör. "- **1.** ..." veya "**1)** ...").
    s = s.trim_start_matches(['-', '*', '•', ' ']);
    s = s.strip_prefix("**").unwrap_or(s).trim_start();

    // İsteğe bağlı "Adım " / "Adim " / "Step " öneki (UTF-8 güvenli).
    for on in ["Adım ", "adım ", "ADIM ", "Adim ", "adim ", "Step ", "step ", "STEP "] {
        if let Some(devam) = s.strip_prefix(on) {
            s = devam.trim_start();
            break;
        }
    }

    // En az bir rakamla başlamalı.
    let rakam_sonu = s.bytes().take_while(|b| b.is_ascii_digit()).count();
    if rakam_sonu == 0 {
        return None;
    }
    let kalan = &s[rakam_sonu..];

    // Rakamdan sonra `.`, `)`, `:` veya `-` ayırıcı gelmeli (isteğe bağlı `**` kapanışı / boşluk ile).
    let kalan = kalan.strip_prefix("**").unwrap_or(kalan).trim_start();
    let ilk = kalan.chars().next()?;
    if !matches!(ilk, '.' | ')' | ':' | '-') {
        return None;
    }

    let devam = &kalan[ilk.len_utf8()..];
    // "3.5 sürümü", "3-6 adımda", "2026-12-26" adim degildir.
    if devam.starts_with(|c: char| c.is_ascii_digit()) {
        return None;
    }
    let devam = devam.trim_start();
    let icerik = devam.strip_prefix("**").unwrap_or(devam).trim();

    if icerik.is_empty() {
        None
    } else {
        Some(bosluk_daralt(icerik))
    }
}

fn bosluk_daralt(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Ollama kapalıysa veya yanıt üretilemezse kullanılan 3 adımlı temiz yedek şablon.
fn yedek_adimlar(hedef: &str) -> Vec<String> {
    vec![
        format!("\"{hedef}\" için gerekli uygulama, klasör ve araçları açıp hazırla."),
        format!("\"{hedef}\" hedefinin ana işlemini tek seferde ve dikkatle uygula."),
        format!("Sonucu kontrol et, değişiklikleri kaydet ve \"{hedef}\" hedefini doğrula."),
    ]
}

// ---------------------------------------------------------------------------
// Birim testleri
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn cevrimdisi_ayar() -> Ayarlar {
        let mut a = Ayarlar::default();
        // Kapali port: ollama_hazir() hizlica false doner, ag cagrisi yapilmaz.
        a.ollama_url = "http://127.0.0.1:1/v1".into();
        a
    }

    #[test]
    fn gec_gelen_rehber_kapatilani_ve_yenisini_ezmez() {
        let mut r = RehberYonetici::new();
        let adimlar = || Some(vec!["a".to_string(), "b".into(), "c".into()]);
        r.nesil.store(1, Ordering::SeqCst);
        assert!(r.yerlestir(1, "ilk", adimlar()).contains("Adım 1/3"));
        r.kapat();
        assert!(r.yerlestir(1, "ilk", adimlar()).contains("bırakıldı") && !r.aktif_mi());
        let nesil = r.nesil.load(Ordering::SeqCst);
        r.yerlestir(nesil, "yeni", adimlar());
        r.yerlestir(1, "ilk", adimlar());
        assert!(r.durum().contains("yeni"));
    }

    #[test]
    fn sayiyla_baslayan_duz_satir_adim_degil() {
        for s in ["3-6 adımda yapabilirsin:", "3.5 sürümü gerekir.", "2026-12-26: Not"] {
            assert_eq!(numarali_satiri_coz(s), None, "{s}");
        }
        for s in ["1.Aç", "1. Aç", "**1.** Aç", "1- Aç"] {
            assert_eq!(numarali_satiri_coz(s).as_deref(), Some("Aç"), "{s}");
        }
    }

    #[test]
    fn adimlari_ayikla_standart_numarali() {
        let cikti = "\
1. Terminali aç ve proje klasörüne geç.
2. `cargo init` ile yeni Rust projesi oluştur.
3. `cargo run` ile çalıştırıp çıktıyı doğrula.";
        let adimlar = adimlari_ayikla(cikti);
        assert_eq!(adimlar.len(), 3);
        assert_eq!(adimlar[0], "Terminali aç ve proje klasörüne geç.");
        assert_eq!(adimlar[1], "`cargo init` ile yeni Rust projesi oluştur.");
        assert_eq!(adimlar[2], "`cargo run` ile çalıştırıp çıktıyı doğrula.");
    }

    #[test]
    fn adimlari_ayikla_farkli_bicimler_ve_think_blogu() {
        let cikti = "\
<think>Önce adımları düşüneyim.</think>
İşte adımlar:
1) Ayarlar menüsünü aç.
**2.** Dil bölümüne tıkla.
Adım 3: Türkçe seçeneğini etkinleştir.
4 - Değişiklikleri kaydet.
Umarım yardımcı olur!";
        let adimlar = adimlari_ayikla(cikti);
        assert_eq!(
            adimlar,
            vec![
                "Ayarlar menüsünü aç.",
                "Dil bölümüne tıkla.",
                "Türkçe seçeneğini etkinleştir.",
                "Değişiklikleri kaydet.",
            ]
        );
    }

    #[test]
    fn adimlari_ayikla_en_cok_alti_adim_alir() {
        let cikti = "\
1. Bir
2. İki
3. Üç
4. Dört
5. Beş
6. Altı
7. Yedi
8. Sekiz";
        let adimlar = adimlari_ayikla(cikti);
        assert_eq!(adimlar.len(), 6);
        assert_eq!(adimlar[5], "Altı");
    }

    #[test]
    fn baslat_sonraki_durum_tamamlanma_akisi() {
        let ayar = cevrimdisi_ayar();
        let mut yonetici = RehberYonetici::new();

        assert!(!yonetici.aktif_mi());
        assert!(yonetici.durum().contains("Aktif rehber oturumu yok"));

        let s1 = yonetici.baslat(&ayar, "Git deposu oluştur");
        assert!(yonetici.aktif_mi());
        assert!(s1.contains("**Adım 1/3:**"));
        assert!(s1.contains("\"/sonraki\""));

        let d1 = yonetici.durum();
        assert!(d1.contains("Git deposu oluştur"));
        assert!(d1.contains("**Adım 1/3:**"));
        assert!(d1.contains("Kalan adım: 2"));

        let s2 = yonetici.sonraki();
        assert!(s2.contains("**Adım 2/3:**"));

        let s3 = yonetici.sonraki();
        assert!(s3.contains("**Adım 3/3:**"));

        let bitis = yonetici.sonraki();
        assert!(bitis.contains("Rehber tamamlandı!"));
        assert!(!yonetici.aktif_mi());

        let bos = yonetici.sonraki();
        assert!(bos.contains("Aktif rehber oturumu yok"));
    }

    #[test]
    fn kapat_oturumu_temizler() {
        let ayar = cevrimdisi_ayar();
        let mut yonetici = RehberYonetici::new();

        let _ = yonetici.baslat(&ayar, "PDF birleştir");
        assert!(yonetici.aktif_mi());

        let kapat_msj = yonetici.kapat();
        assert!(kapat_msj.contains("Rehber kapatıldı: PDF birleştir"));
        assert!(!yonetici.aktif_mi());

        let tekrar = yonetici.kapat();
        assert!(tekrar.contains("Kapatılacak aktif rehber oturumu yok"));
    }

    #[test]
    fn bos_hedef_oturum_baslatmaz() {
        let ayar = cevrimdisi_ayar();
        let mut yonetici = RehberYonetici::new();

        let msj = yonetici.baslat(&ayar, "   ");
        assert!(msj.contains("/rehber <hedef>"));
        assert!(!yonetici.aktif_mi());
    }

    #[test]
    fn metin_modeli_kisa_sure_bellekte_kalir() {
        let (url, is) = crate::akis::tests::sahte_ollama("ok");
        let ayar = Ayarlar { ollama_url: url, ..Ayarlar::default() };
        assert_eq!(ollama_sohbet_istegi(&ayar, "h"), Ok("ok".into()));
        assert_eq!(is.join().unwrap()["keep_alive"], "5m");
    }
}
