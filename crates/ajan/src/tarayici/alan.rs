//! Hangi alan gizlidir? Parola, kart, CVV ve tek kullanimlik kod alanlari okunmaz ve doldurulmaz.
//! Belirsizde gizli sayilir: yazmamak zararsizdir, kullanici kendisi doldurur.
use guvenlik::fold;
use ortak::{Element, WindowInfo};

/// Sayfadaki alanin bildirdikleri.
#[derive(Default)]
pub struct Alan<'a> {
    pub tip: &'a str,
    /// autocomplete niteligi
    pub oto: &'a str,
    /// name ve id nitelikleri
    pub kod_adi: &'a str,
    /// Etiket, ipucu ve cevresindeki yazi.
    pub adlar: &'a [String],
    /// Adi olsa da yanindaki yazi ve aciklamasi.
    pub yakin: &'a str,
    /// Bu sayfada daha once gizli gorulmus: "Göster" dugmesi turunu degistirmis olabilir.
    pub sakli: bool,
    pub maskeli: bool,
    pub rakam: bool,
    pub en_uzun: i64,
}

fn parcalar(s: &str) -> Vec<String> {
    // "cardNumber" -> "card number"
    let mut a = String::new();
    let mut kucuk = false;
    for c in s.chars() {
        if c.is_uppercase() && kucuk {
            a.push(' ');
        }
        kucuk = c.is_lowercase();
        a.push(c);
    }
    fold(&a).split(|c: char| !c.is_alphanumeric()).filter(|p| !p.is_empty()).map(String::from).collect()
}

pub fn gizli_mi(a: &Alan, w: &WindowInfo, e: &Element, site: &str) -> bool {
    if a.tip == "password" || a.maskeli || a.sakli {
        return true;
    }
    let oto = a.oto.to_ascii_lowercase();
    if oto.split_whitespace().any(|t| t.starts_with("cc-") || matches!(t, "current-password" | "new-password" | "one-time-code")) {
        return true;
    }
    // Hane hane kod kutusu.
    if a.en_uzun == 1 {
        return true;
    }
    let yazilar: Vec<&str> = a.adlar.iter().map(String::as_str).chain([a.yakin]).collect();
    if yazilar.iter().any(|ad| crate::ogret::parola::yasak_parola_yeri(w, &Element { name: ad.to_string(), ..e.clone() }, Some(site))) {
        return true;
    }
    let parola = |t: &String| {
        t.starts_with("parola")
            || t.starts_with("sifre") && !t.starts_with("sifrele")
            || t.starts_with("passw")
            || matches!(t.as_str(), "passcode" | "pwd" | "karti" | "kartin" | "kartiniz" | "kartinizin")
    };
    let adlar: Vec<String> = yazilar.iter().flat_map(|s| parcalar(s)).collect();
    let kod = parcalar(a.kod_adi);
    if adlar.iter().chain(&kod).any(parola) {
        return true;
    }
    if kod.iter().any(|t| matches!(t.as_str(), "otp" | "totp" | "cvv" | "cvc" | "cvv2" | "cvc2" | "csc" | "mfa" | "2fa" | "pin" | "sifre")) {
        return true;
    }
    let bitisik = kod.concat();
    const KART: &[&str] = &[
        "cardnumber", "cardno", "cardnum", "ccnum", "creditcard", "kartno", "kartnumara", "kredikart", "cardexp", "expmonth",
        "expyear", "cvv", "cvc", "securitycode", "guvenlikkodu", "onetime", "verificationcode", "verifycode", "smscode",
        "smskodu", "dogrulamakodu", "onaykodu", "authcode", "otpcode",
    ];
    if KART.iter().any(|k| bitisik.contains(k)) {
        return true;
    }
    // Yalniz "Kod" yazan kisa sayi kutusu tek kullanimlik koddur; posta ve kupon kodu degil.
    let hepsi: Vec<&String> = adlar.iter().chain(&kod).collect();
    let masum = ["posta", "zip", "postal", "ulke", "country", "alan", "area", "kupon", "coupon", "indirim", "promo", "urun", "ders", "product"];
    (a.rakam || (4..=8).contains(&a.en_uzun))
        && hepsi.iter().any(|t| matches!(t.as_str(), "kod" | "kodu" | "kodunu" | "code"))
        && !hepsi.iter().any(|t| masum.contains(&t.as_str()))
}

/// Alan kart bilgisi istiyor mu? Yanindaki kisa sayilar CVV ya da son kullanma tarihi olabilir.
pub fn kart_alani(a: &Alan) -> bool {
    const BITISIK: &[&str] = &["cardn", "ccnum", "creditcard", "kartno", "kartnumara", "kredikart", "cardexp", "cvv", "cvc"];
    let bitisik = parcalar(a.kod_adi).concat();
    a.oto.to_ascii_lowercase().split_whitespace().any(|t| t.starts_with("cc-"))
        || BITISIK.iter().any(|k| bitisik.contains(k))
        || parcalar(a.kod_adi)
            .iter()
            .chain(&a.adlar.iter().chain([&a.yakin.to_string()]).flat_map(|s| parcalar(s)).collect::<Vec<_>>())
            .any(|t| matches!(t.as_str(), "kart" | "karti" | "kartin" | "kartiniz" | "kartinizin" | "card" | "cc" | "cvv" | "cvc" | "cardnumber" | "kartno"))
}

/// 13-19 haneli, Luhn denetimi tutan sayi.
pub fn kart_no_mu(v: &str) -> bool {
    let mut kume = String::new();
    let tutar = |s: &str| {
        (13..=19).contains(&s.len())
            && s.bytes().any(|b| b != b'0')
            && s.bytes().rev().enumerate().map(|(i, b)| {
                let d = u32::from(b - b'0');
                if i % 2 == 0 { d } else { d * 2 / 10 + d * 2 % 10 }
            }).sum::<u32>() % 10 == 0
    };
    // Bosluk ve tireyle bolunmus olabilir; baska her sey sayiyi bitirir.
    for c in v.chars().chain(['.']) {
        match c {
            c if c.is_ascii_digit() => kume.push(c),
            ' ' | '-' | '\u{a0}' => {}
            _ if tutar(&kume) => return true,
            _ => kume.clear(),
        }
    }
    false
}

/// "P@ssw0rd!" e-posta degildir.
fn eposta_mi(p: &str) -> bool {
    let p = p.trim_matches(|c: char| "<>()[],;:.\"'".contains(c));
    let Some((ad, alan)) = p.split_once('@') else { return false };
    !ad.is_empty()
        && ad.chars().all(|c| c.is_alphanumeric() || "._%+-".contains(c))
        && alan.chars().all(|c| c.is_alphanumeric() || matches!(c, '.' | '-'))
        && alan.rsplit_once('.').is_some_and(|(o, s)| !o.is_empty() && s.len() >= 2 && s.chars().all(char::is_alphabetic))
}

/// Alanda duran deger modele gosterilmeyecek bir sey mi? `kart`: sayfada kart alani var.
pub fn gizli_deger(v: &str, tip: &str, kart: bool) -> bool {
    if matches!(tip, "date" | "time" | "month" | "week" | "datetime-local" | "select" | "color") {
        return false;
    }
    let t = v.trim();
    if kart_no_mu(t) {
        return true;
    }
    let rakam = t.chars().filter(char::is_ascii_digit).count();
    if kart && (3..=6).contains(&rakam) && t.len() <= 7 && t.chars().all(|c| c.is_ascii_digit() || matches!(c, '/' | ' ' | '-')) {
        return true;
    }
    if t.contains("-----BEGIN ") {
        return true;
    }
    const ONEK: &[&str] = &["sk-", "sk_", "rk_", "ghp_", "gho_", "ghs_", "github_pat_", "glpat-", "xox", "akia", "asia", "aiza", "eyj"];
    t.split_whitespace().any(|p| {
        let k = p.to_ascii_lowercase();
        let harf = p.bytes().any(|b| b.is_ascii_alphabetic());
        let sayi = p.bytes().any(|b| b.is_ascii_digit());
        let onekli = p.len() >= 16 && sayi && ONEK.iter().any(|o| k.starts_with(o));
        let uzun_hex = p.len() >= 32 && harf && sayi && p.bytes().all(|b| b.is_ascii_hexdigit());
        // E-posta ve adres de harf, rakam ve isaret tasir.
        onekli || uzun_hex || (!eposta_mi(p) && !p.contains("://") && crate::panolar::sifre_benzeri_mi(p))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use ortak::Rect;

    fn bak(a: Alan, site: &str) -> bool {
        let r = Rect { x: 0, y: 0, w: 9, h: 9 };
        let w = WindowInfo { hwnd: 0, pid: 1, start_time: 0, exe: "msedge.exe".into(), title: format!("Sayfa - {site}"), rect: r, foreground: true, elevated: false };
        let e = Element { no: 1, role: "field".into(), name: String::new(), value: None, rect: r, enabled: true, focused: false, password: false, hwnd: 0, runtime_id: vec![], acts: vec![] };
        gizli_mi(&a, &w, &e, site)
    }

    #[test]
    fn et_isaretli_parola_eposta_sayilmaz() {
        for p in ["P@ssw0rd!2026", "Admin@2026!"] {
            assert!(gizli_deger(p, "text", false), "{p}");
        }
        for p in ["ali.veli2026@gmail.com", "<Ali123@okul.edu.tr>"] {
            assert!(!gizli_deger(p, "text", false), "{p}");
        }
    }

    #[test]
    fn gizli_alanlar_taninir() {
        let ad = |s: &str| vec![s.to_string()];
        assert!(bak(Alan { tip: "password", ..Default::default() }, "a.com"));
        assert!(bak(Alan { tip: "text", maskeli: true, ..Default::default() }, "a.com"));
        for o in ["current-password", "section-x cc-number", "one-time-code", "CC-CSC"] {
            assert!(bak(Alan { oto: o, ..Default::default() }, "a.com"), "{o}");
        }
        for k in ["cardNumber", "card_number", "cvv", "user_otp", "userPassword", "smsCode", "kart-no", "pwd"] {
            assert!(bak(Alan { kod_adi: k, ..Default::default() }, "a.com"), "{k}");
        }
        for n in ["Şifre", "Parolanız", "Kart Numarası", "Kredi kartı numarası", "CVV", "Doğrulama kodu", "Tek kullanımlık şifre", "SMS kodu", "One-time code"] {
            assert!(bak(Alan { adlar: &ad(n), ..Default::default() }, "a.com"), "{n}");
        }
        assert!(bak(Alan { adlar: &ad("Kod"), rakam: true, ..Default::default() }, "a.com"));
        assert!(bak(Alan { en_uzun: 1, ..Default::default() }, "a.com"));
        assert!(bak(Alan { adlar: &ad("Tutar"), ..Default::default() }, "www.isbank.com.tr"), "banka sitesinde her alan");
    }

    #[test]
    fn yakindaki_yazi_ve_gecmis_gizliligi_belirler() {
        let ad = vec!["Buraya yazın".to_string()];
        assert!(bak(Alan { adlar: &ad, yakin: "Şifre", ..Default::default() }, "a.com"));
        assert!(bak(Alan { adlar: &ad, yakin: "Kart numarası", ..Default::default() }, "a.com"));
        assert!(bak(Alan { adlar: &ad, sakli: true, tip: "text", ..Default::default() }, "a.com"));
        assert!(!bak(Alan { adlar: &ad, yakin: "Mesajınız", en_uzun: -1, ..Default::default() }, "a.com"));
    }

    #[test]
    fn deger_kart_cvv_ya_da_anahtar_gibiyse_gizlidir() {
        for v in ["4111 1111 1111 1111", "5555-5555-5555-4444", "Kart: 4111111111111111.", "sk-proj-abc123def456ghi7", "Xy7!kLm92#qp",
            "0123456789abcdef0123456789abcdef", "eyJhbGciOiJIUzI1NiJ9.e30.x"] {
            assert!(gizli_deger(v, "text", false), "{v}");
        }
        for v in ["4111 1111 1111 1112", "ilke.b1@ornek.com.tr", "https://a.com/x?y=1", "0532 111 22 33", "Ayşe Yılmaz", "123", "12/27", "", "Çağrı \"3\" kez", "00000000000000"] {
            assert!(!gizli_deger(v, "text", false), "{v}");
        }
        assert!(gizli_deger("123", "text", true) && gizli_deger("12/27", "text", true) && !gizli_deger("34000 İstanbul", "text", true));
        assert!(!gizli_deger("2026-03-04T09:30", "datetime-local", false));
        assert!(kart_alani(&Alan { oto: "cc-name", ..Default::default() }) && kart_alani(&Alan { yakin: "Kart no", ..Default::default() }));
        assert!(!kart_alani(&Alan { kod_adi: "company", ..Default::default() }));
    }

    #[test]
    fn siradan_alanlar_acik_kalir() {
        for (n, k) in [
            ("Ad Soyad", "fullName"), ("E-posta", "email"), ("Ara", "q"), ("Mesaj yazın", "message"), ("Posta kodu", "zip_code"),
            ("İndirim kodu", "coupon-code"), ("Telefon", "phone"), ("Açıklama", "description"), ("Şirket", "company"), ("Not", "hotpot"),
        ] {
            assert!(!bak(Alan { adlar: &[n.to_string()], kod_adi: k, rakam: true, en_uzun: -1, ..Default::default() }, "ornek.com"), "{n}");
        }
    }
}
