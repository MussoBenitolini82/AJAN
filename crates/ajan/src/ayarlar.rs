//! Kullanici ayarlari: `%LOCALAPPDATA%\Ajan\ayarlar.json`.
//! Eksik alanlar varsayilan degerini alir; dosyada degisiklik yapilinca sonraki komutta okunur.
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Ayarlar {
    /// Varsayilan saglayici: "claude", "gemini", "hibrit", "ollama", "api", "gemini-api".
    pub saglayici: String,
    /// Hizli Claude modeli.
    pub claude_hizli: String,
    /// Guclu Claude modeli.
    pub claude_guclu: String,
    /// Hizli Gemini (Antigravity) modeli.
    pub gemini_hizli: String,
    /// Guclu Gemini (Antigravity) modeli.
    pub gemini_guclu: String,
    /// Claude Code surecini gorevler arasinda acik tut (hizlandirma).
    pub claude_acik_tut: bool,
    pub ollama_on_yukle: bool,
    pub ollama_sicak: bool,
    pub ollama_dinamik: bool,
    /// Komut cubugu genel kisayolu (or. "ctrl+shift+space"). Bos ise varsayilan.
    pub kisayol: Option<String>,
    /// Yerel sinir agi Turkce ses (Piper) kullanilsin mi.
    pub piper_kullan: bool,
    /// Istege bagli ozel piper.exe yolu.
    pub piper_exe: Option<String>,
    /// Istege bagli ozel .onnx Turkce ses modeli yolu.
    pub piper_model: Option<String>,
    /// Sure gunlugu kaydedilsin mi (metin/goruntu asla yazilmaz).
    pub gunluk_acik: bool,
    /// `ajan cubuk` acilinca surekli dinleme (sohbet modu) kendiliginden baslasin mi.
    pub sohbet_modu: bool,
    /// Surekli dinlemede uyandirma sozcugu (or. "ajan"). Bos ise her konusma islenir.
    pub uyandirma: Option<String>,
    /// Yerel Ollama OpenAI-uyumlu adresi (varsayilan http://127.0.0.1:11434/v1).
    pub ollama_url: String,
    /// Yerel Ollama model adi (or. "qwen3:4b" hizli, "qwen3:8b" dengeli).
    pub ollama_model: String,
    /// Yerel Ollama aciksa kolay gorevleri once yerelde coz, takilirsa buluta (Claude/Gemini) gec.
    pub hibrit_yerel: bool,
    /// Yerel Ollama gorsel (Vision) model adi (or. "qwen2.5vl:7b").
    pub ollama_vision_model: String,
    /// Yerel semantik dosya aramasi icin Ollama embedding modeli (or. "nomic-embed-text").
    pub ollama_embed_model: String,
    /// Semantik aramada taranacak ozel klasorler (bos ise Masaustu, Belgeler, Indirilenler).
    pub arama_klasorleri: Vec<String>,
    /// Genel OpenAI-uyumlu API taban adresi (LM Studio, OpenRouter, DeepSeek vb.).
    pub api_taban_url: String,
    /// OpenAI-uyumlu API model adi.
    pub api_model: String,
    /// Istege bagli API anahtari (bos ise OPENAI_API_KEY ortam degiskenine bakilir).
    pub api_anahtar: Option<String>,
    /// Dogrudan Gemini REST API modeli (or. "gemini-2.5-flash").
    pub gemini_api_model: String,
    /// Istege bagli Gemini API anahtari (bos ise GEMINI_API_KEY ortam degiskenine bakilir).
    pub gemini_api_anahtar: Option<String>,
    /// Notlarin (Obsidian kasasi) klasoru. Bos ise AJAN_NOT_KLASORU ortam degiskenine bakilir.
    pub kasa_klasoru: Option<String>,
    /// Sabah ilk acilista kisa ozet (yaklasan sinavlar, hatirlaticilar, yarim isler) gosterilsin mi.
    pub sabah_ozeti: bool,
    /// Tek seferlik ilk kullanim izninden sonra islemlerde tekrar onay sorulmasin mi.
    /// Banka/odeme, yonetici (UAC) ve parola alanlari bu ayardan etkilenmez.
    pub onaysiz_calis: bool,
    /// Ilk kullanim izni karti kullaniciya sorulup yanitlandi mi.
    pub ilk_izin_soruldu: bool,
    /// Whisper ve modele verilecek ozel adlar/kisi adlari listesi.
    pub ses_kelimeleri: Vec<String>,
    /// Sesli komuttaki bozuk ad, ondeki pencerenin dugme ve menu adlariyla duzeltilsin mi.
    pub ekrana_gore: bool,
    /// Surekli konusma acikken cevaplar sesli de okunsun mu.
    pub sesli_cevap: bool,
    /// "ada": siyah dinamik ada; "cam": yari saydam ada; "cubuk": eski gorunum.
    pub gorunum: String,
    /// Ada bosta da kucuk hap olarak dursun mu.
    pub ada_hap: bool,
    /// Ajan ekrana bakarken kenarlarda cam cerceve gorunsun mu.
    pub cam_kenar: bool,
    /// Adada yuz (gozler ve agiz) gorunsun mu.
    pub yuz: bool,
    /// Ajan'in kendi imlecinin hizi: "yavas", "normal", "hizli", "anlik".
    pub imlec_hizi: String,
    /// Tusla konusulurken adi gecen uygulama soz bitmeden acilmaya baslasin mi.
    pub konusurken_ac: bool,
    /// Windows mikrofonunda surucu ses efektlerini atlamayi dene.
    pub ham_mikrofon: bool,
    /// Ses bu kadar dakika kullanilmazsa konusma modeli bellekten birakilir; 0: hic birakilmaz.
    pub ses_bosta_dk: u32,
    /// Konusma tanima ayari; "sesimi ayarla" kullanicinin kendi kayitlariyla secer.
    #[serde(default)]
    pub ses_ayari: crate::ses_ayar::SesAyari,
}

impl Default for Ayarlar {
    fn default() -> Self {
        Self {
            saglayici: "claude".into(),
            claude_hizli: "claude-sonnet-5-6".into(),
            claude_guclu: "claude-opus-5-6".into(),
            gemini_hizli: "gemini-2.5-flash".into(),
            gemini_guclu: "gemini-2.5-pro".into(),
            claude_acik_tut: true,
            ollama_on_yukle: false,
            ollama_sicak: false,
            ollama_dinamik: false,
            kisayol: None,
            piper_kullan: true,
            piper_exe: None,
            piper_model: None,
            gunluk_acik: true,
            sohbet_modu: false,
            uyandirma: None,
            ollama_url: "http://127.0.0.1:11434/v1".into(),
            ollama_model: "qwen3:4b".into(),
            hibrit_yerel: true,
            ollama_vision_model: "qwen2.5vl:7b".into(),
            ollama_embed_model: "nomic-embed-text".into(),
            arama_klasorleri: Vec::new(),
            api_taban_url: String::new(),
            api_model: String::new(),
            api_anahtar: None,
            gemini_api_model: "gemini-2.5-flash".into(),
            gemini_api_anahtar: None,
            kasa_klasoru: None,
            sabah_ozeti: true,
            onaysiz_calis: false,
            ilk_izin_soruldu: false,
            ses_kelimeleri: Vec::new(),
            ekrana_gore: false,
            sesli_cevap: true,
            gorunum: "ada".into(),
            ada_hap: false,
            cam_kenar: true,
            yuz: true,
            imlec_hizi: "normal".into(),
            konusurken_ac: false,
            ham_mikrofon: false,
            ses_bosta_dk: 10,
            ses_ayari: Default::default(),
        }
    }
}

impl Ayarlar {
    pub fn model_suresi(&self) -> serde_json::Value {
        if self.ollama_sicak && crate::akis::yerel_sunucu_adresi(&self.ollama_url).is_some() {
            serde_json::json!(-1)
        } else {
            serde_json::json!(crate::api::OLLAMA_KEEP_ALIVE)
        }
    }

    pub fn yol() -> Option<PathBuf> {
        crate::veri_klasoru_yolu().map(|d| d.join("Ajan").join("ayarlar.json"))
    }

    pub fn yukle() -> Self {
        Self::yol().map_or_else(Self::default, |p| Self::yoldan_yukle(&p))
    }

    pub fn yoldan_yukle(yol: &Path) -> Self {
        let Ok(metin) = std::fs::read_to_string(yol) else {
            return Self::default();
        };
        match Self::coz(&metin) {
            Ok(a) => a,
            Err(e) => {
                eprintln!("ayarlar.json okunamadi, varsayilan kullaniliyor: {e}");
                let _ = crate::dosya::bozugu_sakla(yol);
                Self::default()
            }
        }
    }

    /// Not Defteri dosyanin basina BOM koyabilir.
    fn coz(metin: &str) -> serde_json::Result<Self> {
        serde_json::from_str(metin.trim_start_matches('\u{feff}'))
    }

    /// Ayar dosyasi varsayilana donulmesine yol aciyorsa kullaniciya gosterilecek neden.
    pub fn sorun() -> Option<String> {
        Self::yol().and_then(|p| Self::yol_sorunu(&p))
    }

    fn yol_sorunu(yol: &Path) -> Option<String> {
        let neden = match std::fs::read_to_string(yol) {
            Ok(m) => format!("bozuk, satır {}", Self::coz(&m).err()?.line()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
            Err(e) => format!("okunamadı ({e})"),
        };
        Some(format!("Ayar dosyan {neden}; varsayılan ayarlar kullanılıyor. `/ayarlar` ile düzelt: `{}`", yol.display()))
    }

    pub fn yola_kaydet(&self, yol: &Path) -> std::io::Result<()> {
        let metin = serde_json::to_string_pretty(self).map_err(std::io::Error::other)?;
        crate::dosya::atomik_yaz(yol, metin)
    }

    /// Mevcut alanlari bozmadan yalniz izin tercihlerini kaydeder.
    pub fn izin_kaydet(onaysiz: bool) -> std::io::Result<()> {
        let yol = Self::yol().ok_or_else(|| std::io::Error::other("veri klasörü bulunamadı"))?;
        Self::yola_izin_kaydet(&yol, onaysiz)
    }

    pub fn yola_izin_kaydet(yol: &Path, onaysiz: bool) -> std::io::Result<()> {
        Self::alanlari_kaydet(yol, &[("ilk_izin_soruldu", true.into()), ("onaysiz_calis", onaysiz.into())])
    }

    /// Dosyadaki ham deger; bu surumun bilmedigi alan da okunur.
    pub fn ham_alan(yol: &Path, ad: &str) -> Option<serde_json::Value> {
        let m = std::fs::read_to_string(yol).ok()?;
        serde_json::from_str::<serde_json::Value>(m.trim_start_matches('\u{feff}')).ok()?.get(ad).cloned()
    }

    /// Yalniz verilen alanlari yazar; oteki alanlar oldugu gibi kalir. Bozuk dosyanin ustune yazmaz.
    pub fn alanlari_kaydet(yol: &Path, alanlar: &[(&str, serde_json::Value)]) -> std::io::Result<()> {
        let _k = crate::dosya::kilitle(yol);
        let mut obj = match std::fs::read_to_string(yol) {
            Ok(m) => match serde_json::from_str::<serde_json::Value>(m.trim_start_matches('\u{feff}')) {
                Ok(serde_json::Value::Object(o)) => o,
                Ok(_) => return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "ayarlar.json nesne değil")),
                Err(e) => return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, e)),
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => serde_json::Map::new(),
            Err(e) => return Err(e),
        };
        obj.extend(alanlar.iter().map(|(a, d)| (a.to_string(), d.clone())));
        let metin = serde_json::to_string_pretty(&serde_json::Value::Object(obj)).map_err(std::io::Error::other)?;
        crate::dosya::atomik_yaz(yol, metin)
    }

    /// Dosya yoksa varsayilanlarla olusturur ve yolunu doner.
    pub fn hazirla() -> std::io::Result<PathBuf> {
        let yol = Self::yol().ok_or_else(|| std::io::Error::other("veri klasörü bulunamadı"))?;
        if !yol.exists() {
            Self::default().yola_kaydet(&yol)?;
        }
        Ok(yol)
    }

    /// Ayar dosyasini varsayilan duzenleyicide acar.
    pub fn ac() -> Result<PathBuf, String> {
        let yol = Self::hazirla().map_err(|e| format!("Ayarlar dosyası açılamadı: {e}"))?;
        let editor = if cfg!(windows) {
            "notepad.exe"
        } else if cfg!(target_os = "macos") {
            "open"
        } else {
            "xdg-open"
        };
        std::process::Command::new(editor)
            .arg(&yol)
            .spawn()
            .map_err(|e| format!("Ayarlar düzenleyicisi başlatılamadı: {e}"))?;
        Ok(yol)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eksik_alanlar_varsayilan_alir() {
        let a: Ayarlar = serde_json::from_str(r#"{"saglayici":"gemini","claude_acik_tut":false}"#).unwrap();
        assert_eq!(a.saglayici, "gemini");
        assert!(!a.claude_acik_tut);
        assert_eq!(a.claude_hizli, "claude-sonnet-5-6");
        assert!(a.piper_kullan);
        assert!(a.ses_kelimeleri.is_empty());
        assert!(!a.ekrana_gore);
        assert_eq!(a.ses_bosta_dk, 10);
        assert_eq!(serde_json::from_str::<Ayarlar>(r#"{"ses_bosta_dk":0}"#).unwrap().ses_bosta_dk, 0);
    }

    #[test]
    fn kaydet_ve_oku_korunur() {
        let yol = std::env::temp_dir().join(format!("ajan-ayar-test-{}.json", std::process::id()));
        let mut a = Ayarlar::default();
        a.claude_hizli = "claude-sonnet-test".into();
        a.piper_kullan = false;
        a.ses_kelimeleri = vec!["İlke".into(), "SolidWorks".into()];
        a.yola_kaydet(&yol).unwrap();
        let okunan = Ayarlar::yoldan_yukle(&yol);
        let _ = std::fs::remove_file(&yol);
        assert_eq!(okunan, a);
    }

    #[test]
    fn bozuk_ayar_soylenir_bom_kabul_edilir() {
        let yol = std::env::temp_dir().join(format!("ajan-ayar-sorun-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&yol);
        assert_eq!(Ayarlar::yol_sorunu(&yol), None);
        std::fs::write(&yol, "\u{feff}{\"piper_kullan\": false}").unwrap();
        assert_eq!(Ayarlar::yol_sorunu(&yol), None);
        assert!(!Ayarlar::yoldan_yukle(&yol).piper_kullan);
        std::fs::write(&yol, "{\n\"piper_kullan\": false,,\n}").unwrap();
        assert!(Ayarlar::yol_sorunu(&yol).unwrap().contains("bozuk, satır 2"));
        let _ = std::fs::remove_file(&yol);
        let _ = std::fs::remove_file(yol.with_extension("json.bozuk"));
    }

    #[test]
    fn es_zamanli_kaydeden_oteki_alani_ezmez() {
        let yol = std::env::temp_dir().join(format!("ajan-ayar-kilit-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&yol);
        std::thread::scope(|s| {
            for i in 0..8 {
                let yol = &yol;
                s.spawn(move || Ayarlar::alanlari_kaydet(yol, &[(&format!("alan{i}"), i.into())]).unwrap());
            }
        });
        for i in 0..8 {
            assert_eq!(Ayarlar::ham_alan(&yol, &format!("alan{i}")), Some(i.into()));
        }
        let _ = std::fs::remove_file(&yol);
        let _ = std::fs::remove_file(yol.with_extension("json.kilit"));
    }

    #[test]
    fn erken_acma_ancak_kullanici_secerse_acilir() {
        let eski: Ayarlar = serde_json::from_str("{}").unwrap();
        let secili: Ayarlar = serde_json::from_str(r#"{"konusurken_ac":true}"#).unwrap();
        assert!(!eski.konusurken_ac);
        assert!(secili.konusurken_ac);
    }

    #[test]
    fn izin_varsayilani_kapali_ve_diger_alanlar_korunur() {
        let varsayilan = Ayarlar::default();
        assert!(!varsayilan.onaysiz_calis);
        assert!(!varsayilan.ilk_izin_soruldu);

        let yol = std::env::temp_dir().join(format!("ajan-ayar-izin-{}.json", std::process::id()));
        std::fs::write(&yol, r#"{"kasa_klasoru":"C:\\Kasa","ollama_model":"qwen3:8b"}"#).unwrap();
        Ayarlar::yola_izin_kaydet(&yol, true).unwrap();
        let okunan = Ayarlar::yoldan_yukle(&yol);
        let _ = std::fs::remove_file(&yol);
        assert!(okunan.onaysiz_calis);
        assert!(okunan.ilk_izin_soruldu);
        assert_eq!(okunan.kasa_klasoru.as_deref(), Some(r"C:\Kasa"));
        assert_eq!(okunan.ollama_model, "qwen3:8b");
    }
}
