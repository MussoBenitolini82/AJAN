//! Model "yaptım" dediginde eldeki kanitla karsilastirir; uymuyorsa cevabin sonuna kisa bir not ekler.
//! Cevap gizlenmez ve degistirilmez. Yanlis alarm rahatsiz eder: olcut bilerek dardir.
use guvenlik::fold;
use karar::Ekran;
use motor::{Kanit, SonAdim, Tekrar};

pub const NOT: &str = "Sonucu ekranda doğrulayamadım; bir bakar mısın?";

/// Aracsiz soylendiginde kesin yanlis olan, bilgisayarda yapilan isler.
const ISLER: &[&str] = &[
    "actim", "yaptim", "gonderdim", "yolladim", "yazdim", "tikladim", "kapattim", "sildim", "kaydettim", "ekledim", "tasidim",
    "indirdim", "baslattim", "oynattim", "durdurdum", "degistirdim", "ayarladim", "kopyaladim", "yapistirdim", "bastim",
    "kaydirdim", "yukledim", "paylastim", "gonderildi", "acildi", "kapatildi", "silindi", "kaydedildi",
];
/// "-dim/-tim" ile biten adlar.
const AD: &[&str] = &["yardim", "egitim", "uretim", "yonetim", "isletim", "iletim", "tuketim", "kaldirim"];

fn sozcukler(s: &str) -> Vec<String> {
    // "Spotify'ı": kesme sozcugu bolmesin.
    fold(s)
        .replace(['\'', '’'], "")
        .split(|c: char| !c.is_alphanumeric())
        .filter(|x| !x.is_empty())
        .map(str::to_string)
        .collect()
}

/// Cevap zaten eksigi ya da belirsizligi soyluyor mu?
fn cekinceli(t: &[String]) -> bool {
    const SOZ: &[&str] = &[
        "hata", "basarisiz", "engellendi", "reddedildi", "zaten", "yok", "yarim", "olabilir", "sanirim", "belirsiz", "degil",
        "degilim", "bakar", "ancak", "ama", "fakat",
    ];
    const EK: &[&str] = &["madim", "medim", "madi", "medi", "madin", "medin", "miyor", "muyor", "miyorum", "muyorum", "mamis", "memis"];
    t.iter().any(|x| SOZ.contains(&x.as_str()) || EK.iter().any(|e| x.ends_with(e)))
}

fn basari(t: &[String]) -> bool {
    const SOZ: &[&str] = &["tamam", "hazir", "bitti", "tamamlandi"];
    const EK: &[&str] = &["dim", "dum", "tim", "tum", "ildi", "uldu", "indi", "undu", "andi", "endi"];
    t.iter().any(|x| {
        SOZ.contains(&x.as_str()) || x.len() > 4 && !AD.contains(&x.as_str()) && EK.iter().any(|e| x.ends_with(e))
    })
}

fn soru_mu(istek: &str) -> bool {
    const SORU: &[&str] = &["ne", "neler", "nasil", "kim", "hangi", "kac", "neden", "nicin", "niye", "nerede", "mi", "mu"];
    let t = sozcukler(istek);
    let rica = t.iter().any(|x| x.starts_with("misin") || x.starts_with("musun"));
    istek.contains('?') && !rica || t.iter().any(|x| SORU.contains(&x.as_str()))
}

/// Bir cumlesi "... actim" diye bitiyor mu? Uzun, cok satirli ya da alintili cevap icerik sayilir.
fn aracsiz_iddia(metin: &str, bilgi: bool) -> bool {
    let m = metin.trim();
    if m.chars().count() > 160 || m.contains(['\n', ':', '"', '“', '`']) {
        return false;
    }
    m.split(['.', '!', ';', ',']).any(|c| {
        sozcukler(c).last().is_some_and(|s| {
            // Uygulamayi Ajan modelden once acmis olabilir.
            ISLER.contains(&s.as_str()) && !(bilgi && matches!(s.as_str(), "actim" | "acildi"))
        })
    })
}

/// Cevap kanitla uyusmuyorsa notlu hali. `aracsiz`: hicbir arac calismadi. `bilgi`: Ajan modelden once is yapti.
pub fn notlu(metin: &str, istek: &str, ekran: Ekran, k: Kanit, aracsiz: bool, bilgi: bool) -> Option<String> {
    let t = sozcukler(metin);
    if cekinceli(&t) {
        return None;
    }
    let supheli = match k.son {
        SonAdim::Goruldu => false,
        SonAdim::Yok => aracsiz && ekran != Ekran::Yok && !soru_mu(istek) && aracsiz_iddia(metin, bilgi),
        SonAdim::Hata | SonAdim::Etkisiz | SonAdim::Gorulmedi | SonAdim::Belirsiz => !soru_mu(istek) && basari(&t),
    };
    let ara = if metin.contains('\n') { "\n\n" } else { " " };
    supheli.then(|| format!("{}{ara}{NOT}", metin.trim_end()))
}

/// "iki kez gönder", "5 kere aşağı bas". Tirnak icindeki yazi sayilmaz.
pub fn tekrar(istek: &str) -> Tekrar {
    const SAYI: &[&str] = &["iki", "uc", "dort", "bes", "alti", "yedi", "sekiz", "dokuz", "on", "yirmi", "birkac", "defalarca"];
    const FIIL: &[&str] = &["gonder", "yolla", "yaz", "at", "bas", "tikla", "kaydir", "yap", "sil", "gec", "git", "ilerlet", "asagi", "yukari", "daha"];
    let mut disari = String::new();
    let mut icinde = false;
    for c in istek.chars() {
        match c {
            '"' | '“' | '”' | '«' | '»' => {
                icinde = !icinde;
                disari.push(' ');
            }
            c if !icinde => disari.push(c),
            _ => {}
        }
    }
    let t = sozcukler(disari.split_once(": ").map_or(disari.as_str(), |x| x.0));
    let coklu = |x: &str| SAYI.contains(&x) || x.parse::<u32>().is_ok_and(|n| n > 1);
    let mut son = Tekrar::Hayir;
    for i in 0..t.len() {
        let kez = i > 0 && matches!(t[i].as_str(), "kez" | "kere" | "defa") && coklu(&t[i - 1]) || t[i] == "defalarca";
        if !kez {
            continue;
        }
        // "iki kez daha önce gönderdiğim": gecmisi anlatir.
        if t.get(i + 1).is_some_and(|x| x == "daha") && t.get(i + 2).is_some_and(|x| x == "once") {
            continue;
        }
        if t.get(i + 1).is_some_and(|x| FIIL.iter().any(|f| x.starts_with(f))) {
            return Tekrar::Evet;
        }
        son = Tekrar::Belki;
    }
    son
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dene(metin: &str, istek: &str, son: SonAdim, arac: u32) -> bool {
        let r = notlu(metin, istek, Ekran::Liste, Kanit { arac, son }, arac == 0, false);
        if let Some(r) = &r {
            assert!(r.starts_with(metin) && r.ends_with(NOT), "{r}");
        }
        r.is_some()
    }

    #[test]
    fn kanitsiz_basari_notlanir() {
        for son in [SonAdim::Hata, SonAdim::Etkisiz, SonAdim::Gorulmedi, SonAdim::Belirsiz] {
            for m in ["Mesajı gönderdim.", "Tamam.", "Dosya kaydedildi.", "Spotify'ı açtım, çalıyor."] {
                assert!(dene(m, "spotify aç", son, 2), "{son:?} {m}");
            }
        }
    }

    #[test]
    fn gorulen_ya_da_durust_cevap_notlanmaz() {
        assert!(!dene("Mesajı gönderdim.", "ahmete selam yaz", SonAdim::Goruldu, 3));
        for m in [
            "Mesajı gönderemedim.", "Düğmeye bastım ama ekran değişmedi.", "Pencere zaten açıktı.", "Gönderdim, sonucu görmedim.",
            "Onay vermediğin için bıraktım; gönderilmedi.", "Ekranda üç dosya var.",
        ] {
            assert!(!dene(m, "gönder", SonAdim::Hata, 2), "{m}");
        }
        assert!(!dene("Yönetim sekmesinde eğitim başlığı var.", "ekranı oku", SonAdim::Etkisiz, 2), "ad fiil sanilmaz");
        assert!(!dene("Mail dün gönderildi.", "bu mail ne zaman gönderilmiş?", SonAdim::Etkisiz, 2), "bilgi sorusu");
    }

    #[test]
    fn aracsiz_iddia_yakalanir_sohbet_yakalanmaz() {
        for (m, i) in [
            ("Spotify'ı açtım.", "spotify aç"),
            ("Tamam, mesajı Ahmet'e gönderdim.", "ahmete selam gönder"),
            ("Dosyayı sildim!", "eski dosyayı siler misin?"),
        ] {
            assert!(dene(m, i, SonAdim::Yok, 0), "{m}");
        }
        for (m, i) in [
            ("Merhaba! Nasıl yardımcı olabilirim?", "merhaba"),
            ("Rica ederim.", "teşekkürler"),
            ("Ankara.", "türkiyenin başkenti neresi"),
            ("Az önce mesajı gönderdim.", "mesajı gönderdin mi"),
            ("Sana kısa bir şiir yazdım:\nGece iner\nsessizce.", "bana şiir yaz"),
            ("Çeviri: I sent the mail.", "maili gönderdim cümlesini çevir"),
            ("Tamam.", "bunu unutma"),
            ("Anladım.", "ben ali"),
        ] {
            assert!(!dene(m, i, SonAdim::Yok, 0), "{m}");
        }
        let k = Kanit::default();
        assert_eq!(notlu("Spotify'ı açtım.", "spotify aç", Ekran::Liste, k, true, true), None, "Ajan acmisti");
        assert!(notlu("Şarkıyı başlattım.", "spotifyda rock aç", Ekran::Liste, k, true, true).is_some());
        assert_eq!(notlu("Açtım.", "x", Ekran::Yok, k, true, false), None);
        assert_eq!(notlu("Açtım.", "x", Ekran::Liste, Kanit { arac: 1, ..k }, false, false), None, "arac calisti");
    }

    #[test]
    fn istenen_tekrar_anlasilir() {
        for m in ["ahmete selamı iki kez gönder", "5 kere aşağı bas", "Üç defa tıkla", "iki kez Gönder'e bas"] {
            assert_eq!(tekrar(m), Tekrar::Evet, "{m}");
        }
        assert_eq!(tekrar("selamı iki kez ahmete gönder"), Tekrar::Belki);
        for m in ["iki kez daha önce gönderdiğim mesajı bul", "ahmete selam gönder", "tekrar gönder", "bir kez gönder", "ahmete \"iki kez gönder\" yaz", "ahmete şunu yaz: üç kez gönder", "1 kez bas"] {
            assert_eq!(tekrar(m), Tekrar::Hayir, "{m}");
        }
    }
}
