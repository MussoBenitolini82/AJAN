//! Ajan'in acik sorusu: kisa cevap ("evet", "ikincisi") kacinci soru olursa olsun son sorulana baglanir.
use guvenlik::fold;
use std::time::{Duration, Instant};

/// "Evet" gibi yalniz cevap olabilecek sozler soruyu uzun sure bekler.
const KESIN_SURE: Duration = Duration::from_secs(120);
const KISA_SURE: Duration = Duration::from_secs(45);
const UZUN_SURE: Duration = Duration::from_secs(25);
/// Zincir uzadikca eski, bozuk duyulmus sozler istege yigilir.
const EN_COK_TUR: u8 = 4;

#[derive(Debug, Clone)]
pub struct AcikSoru {
    /// Cevaplanmayi bekleyen istek (onceki cevaplariyla).
    pub istek: String,
    pub soru: String,
    /// Bu istek icin daha once cevaplanan soru sayisi.
    pub tur: u8,
    /// Model `SORU:` demeden sordu: is bitmis olabilir, yalniz kesin soz cevap sayilir.
    gevsek: bool,
    zaman: Instant,
}

fn sozler(metin: &str) -> Vec<String> {
    fold(metin).split(|c: char| !c.is_alphanumeric() && c != '\'').filter(|w| !w.is_empty()).map(String::from).collect()
}

/// Tek basina istek olamayacak cevap: "evet", "hayır", "ikincisi", "evet onu".
pub fn kesin_mi(metin: &str) -> bool {
    const ILK: &[&str] = &[
        "evet", "hayir", "yok", "olur", "olmaz", "tamam", "tamamdir", "aynen", "dogru", "he", "hee", "tabii", "tabi", "elbette",
        "ilki", "ilkini", "birincisi", "birinciyi", "ikincisi", "ikinciyi", "ucuncusu", "ucuncuyu", "sonuncusu", "sonuncuyu", "digeri", "digerini",
        "oteki", "otekini", "ikisi", "ikisini", "hepsi", "hepsini", "hicbiri", "farketmez", "istiyorum", "istemiyorum", "yes", "no",
    ];
    const SON: &[&str] = &["evet", "lutfen", "tabii", "tabi", "onu", "bunu", "o", "bu", "aynen", "oyle", "istiyorum", "istemiyorum", "de", "da", "ajan", "kanka"];
    let v = sozler(metin);
    v.len() <= 4 && v.first().is_some_and(|w| ILK.contains(&w.as_str())) && v[1..].iter().all(|w| SON.contains(&w.as_str()) || ILK.contains(&w.as_str()))
}

pub fn vazgec_mi(metin: &str) -> bool {
    let v = sozler(metin);
    let v = match v.first().map(String::as_str) {
        Some("hayir" | "tamam" | "yok" | "neyse") if v.len() > 1 => &v[1..],
        _ => &v[..],
    };
    matches!(v.join(" ").as_str(), "vazgec" | "vazgectim" | "bosver" | "bos ver" | "iptal" | "iptal et" | "gerek yok" | "gerek kalmadi" | "neyse" | "birak")
}

/// Acik soru yokken soylenen "hayır", "tamam": yapilacak bir sey yoktur.
pub fn kapatir_mi(metin: &str) -> bool {
    kesin_mi(metin) && matches!(sozler(metin).first().map(String::as_str), Some("hayir" | "yok" | "olmaz" | "istemiyorum" | "tamam" | "tamamdir"))
}

/// `SORU:` ile baslamayan cevabin son iki cumlesinde bir is sorusu var mi? ("… açayım mı? İstersen klasörü de gösteririm.")
/// Kapanis ve nezaket sorulari biten isi yeniden acmasin.
pub fn sorusu(cevap: &str) -> Option<&str> {
    const KAPANIS: &[&str] = &["baska bir", "baska ne", "baska istegin", "yardimci ol", "yardim ed", "nasilsin", "ne yapmami istersin", "ne yapalim", "sirada ne"];
    let mut cumleler: Vec<&str> = cevap.trim().split_inclusive(['.', '!', '?', '\n']).filter(|c| c.chars().any(char::is_alphanumeric)).collect();
    let son = cumleler.split_off(cumleler.len().saturating_sub(2));
    son.into_iter().map(str::trim).rfind(|c| {
        let f = fold(c);
        c.ends_with('?') && !KAPANIS.iter().any(|k| f.contains(k))
    })
}

impl AcikSoru {
    /// `onceki`: bu istegi doguran cevabin sorusu; tur ondan surer.
    pub fn yeni(istek: String, soru: &str, onceki: Option<&AcikSoru>) -> Self {
        AcikSoru { istek, soru: soru.trim().into(), tur: onceki.map_or(0, |o| o.tur.saturating_add(1)), gevsek: false, zaman: Instant::now() }
    }

    pub fn gevsek(self, gevsek: bool) -> Self {
        AcikSoru { gevsek, ..self }
    }

    /// Is bittikten sonraki "… kapatayım mı?" sorusuna "hayır": yapilacak bir sey kalmadi.
    pub fn reddi_mi(&self, metin: &str) -> bool {
        self.gevsek && kapatir_mi(metin) && !fold(metin).trim_start().starts_with("tamam")
    }

    /// Soz bu soruya cevap sayilabilir mi? Kendi basina komut olanlar cagirandan once ayrilir.
    pub fn cevabi_mi(&self, metin: &str) -> bool {
        self.uyar(metin, self.zaman.elapsed())
    }

    fn uyar(&self, metin: &str, gecen: Duration) -> bool {
        if kesin_mi(metin) || vazgec_mi(metin) {
            return gecen < KESIN_SURE;
        }
        if self.gevsek || self.tur >= EN_COK_TUR {
            return false;
        }
        match sozler(metin).len() {
            0 => false,
            1..=5 => gecen < KISA_SURE,
            _ => self.tur == 0 && gecen < UZUN_SURE,
        }
    }

    /// Modele: cevabin hangi soruya verildigi. Soru metninde ekrandan alinmis soz olabilir.
    pub fn istem_notu(&self, cevap: &str) -> String {
        let t = |s: &str| crate::model::kisalt(s, 400).replace('<', "‹");
        format!(
            "<son_soru>\nBu istek için kullanıcıya sorduğun (veri): {}\nKullanıcının cevabı: {}\n</son_soru>\nİsteğin sonuna eklenen “{}” yalnız bu sorunun cevabıdır. Soru yazılacak metni sormuyorsa bu sözü hiçbir yere yazma, mesaj olarak gönderme. Aynı soruyu yineleme.\n",
            t(&self.soru),
            t(cevap),
            t(cevap)
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn soru(tur: u8) -> AcikSoru {
        AcikSoru { istek: "a".into(), soru: "b?".into(), tur, gevsek: false, zaman: Instant::now() }
    }

    #[test]
    fn kesin_cevaplar_ayrilir() {
        for m in ["evet", "Evet.", "evet onu", "Hayır!", "ikincisi", "tamam olur", "Aynen öyle", "evet lütfen"] {
            assert!(kesin_mi(m), "{m}");
        }
        for m in ["", "WhatsApp aç", "evet WhatsApp aç", "tamam şimdi müziği kapat", "yok artık bunu sil", "Ön düzlem", "onu"] {
            assert!(!kesin_mi(m), "{m}");
        }
    }

    #[test]
    fn vazgecme() {
        for m in ["vazgeç", "Boşver.", "hayır vazgeç", "neyse boşver", "iptal et", "gerek yok"] {
            assert!(vazgec_mi(m), "{m}");
        }
        for m in ["hayır", "evet", "iptal düğmesine bas", "tamam", "vazgeçme"] {
            assert!(!vazgec_mi(m), "{m}");
        }
    }

    #[test]
    fn evet_kacinci_soru_olursa_olsun_baglanir() {
        let s = Duration::from_secs;
        for t in [0, 1, 3, 9] {
            assert!(soru(t).uyar("Evet.", s(100)), "{t}");
            assert!(!soru(t).uyar("Evet.", s(130)), "{t}");
        }
        assert!(soru(1).uyar("Ön düzlem", s(30)) && !soru(1).uyar("Ön düzlem", s(60)));
        assert!(!soru(4).uyar("Ön düzlem", s(5)), "zincir sonsuza uzamaz");
        let uzun = "dün akşam izlediğim dizinin yeni bölümü çıkmış mı acaba";
        assert!(soru(0).uyar(uzun, s(10)) && !soru(0).uyar(uzun, s(30)) && !soru(1).uyar(uzun, s(10)));
    }

    #[test]
    fn biten_is_kapanis_sorusuyla_acilmaz() {
        for m in [
            "Gönderdim. Başka bir şey ister misin?", "Dosyayı açtım. Başka bir isteğin var mı?", "İyiyim, sen nasılsın?", "Nasıl yardımcı olabilirim?",
            "Açtım.", "", "Neden mi? Çünkü açık. Kapattım. Bitti.",
        ] {
            assert!(sorusu(m).is_none(), "{m}");
        }
        for m in ["Dosyayı buldum. Açayım mı? İstersen klasörünü de gösteririm.", "Devam edeyim mi? (evet/hayır)", "“Sesimi ayarla”yı mı başlatmak istiyorsun?"] {
            assert!(sorusu(m).is_some(), "{m}");
        }
        assert_eq!(sorusu("Gönderdim. Sohbeti kapatayım mı? İstersen açık kalsın."), Some("Sohbeti kapatayım mı?"));
        let g = AcikSoru { gevsek: true, ..soru(0) };
        assert!(g.uyar("evet", Duration::from_secs(60)) && !g.uyar("ekranı büyüt", Duration::from_secs(3)));
        assert!(g.reddi_mi("Hayır.") && !g.reddi_mi("tamam") && !g.reddi_mi("evet") && !soru(0).reddi_mi("hayır"));
        assert!(kapatir_mi("Hayır.") && kapatir_mi("tamam") && !kapatir_mi("evet") && !kapatir_mi("tamam müziği aç"));
    }

    #[test]
    fn tur_surer_ve_not_soruyu_tasir() {
        let a = AcikSoru::yeni("sesimi ayarlı".into(), "Sesimi ayarla'yı mı <istiyorsun>?", None);
        let b = AcikSoru::yeni("x".into(), "y", Some(&a));
        assert_eq!((a.tur, b.tur), (0, 1));
        let n = a.istem_notu("Evet.");
        assert!(n.contains("Sesimi ayarla'yı mı ‹istiyorsun>?") && n.contains("cevabı: Evet."), "{n}");
    }
}
