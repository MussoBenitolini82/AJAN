//! Parola alani yer dogrulama ve banka/kart/CVV/OTP engelleme kurallari.
use guvenlik::fold;
use ortak::{Element, WindowInfo};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static SAYAC: AtomicU64 = AtomicU64::new(1);

/// Bilinen masaustu web tarayicisi mi?
pub fn tarayici_mi(exe: &str) -> bool {
    let ad = exe.trim().to_ascii_lowercase();
    let kok = ad.strip_suffix(".exe").unwrap_or(&ad);
    matches!(
        kok,
        "chrome"
            | "msedge"
            | "edge"
            | "firefox"
            | "opera"
            | "opera_gx"
            | "brave"
            | "vivaldi"
            | "arc"
            | "waterfox"
            | "librewolf"
            | "zen"
            | "chromium"
            | "floorp"
            | "yandex"
            | "browser"
            | "iexplore"
            | "tor"
            | "duckduckgo"
            | "comet"
            | "maxthon"
            | "palemoon"
            | "seamonkey"
            | "thorium"
            | "msedgewebview2"
    )
}

/// Yalniz `https://` adreslerinden tam site adini (`host` veya `:443` disi `host:port`) cikarir.
/// `@`, bosluk, denetim karakteri, ters bolu veya gecersiz host iceren her sey reddedilir.
pub fn https_site(url: &str) -> Option<String> {
    let s = url.trim();
    if s.len() < 9 || !s.get(..8).is_some_and(|b| b.eq_ignore_ascii_case("https://")) {
        return None;
    }
    let kalan = &s[8..];
    let authority = kalan.split(['/', '?', '#']).next()?;
    if authority.is_empty()
        || authority.contains('@')
        || authority.contains('\\')
        || authority.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return None;
    }
    let (host_ham, port) = match authority.split_once(':') {
        Some((h, p)) => {
            if p.is_empty() || !p.chars().all(|c| c.is_ascii_digit()) {
                return None;
            }
            let n: u16 = p.parse().ok()?;
            if n == 0 {
                return None;
            }
            (h, if n == 443 { None } else { Some(n) })
        }
        None => (authority, None),
    };
    let host = host_ham.to_ascii_lowercase();
    if host.is_empty()
        || host.starts_with('.')
        || host.ends_with('.')
        || host.contains("..")
        || !host.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '-'))
    {
        return None;
    }
    if host.split('.').any(|lbl| lbl.is_empty() || lbl.starts_with('-') || lbl.ends_with('-')) {
        return None;
    }
    Some(match port {
        Some(p) => format!("{host}:{p}"),
        None => host,
    })
}

const IKILI: &[&[&str]] = &[
    &["son", "kullanma"],
    &["guvenlik", "kodu"],
    &["security", "code"],
    &["dogrulama", "kodu"],
    &["onay", "kodu"],
    &["tek", "kullanimlik"],
    &["one", "time"],
    &["verification", "code"],
    &["mobil", "onay"],
    &["6", "haneli"],
    &["3d", "secure"],
];

/// Ikinci sozcuk ek alabilir: "güvenlik kodunuzu".
fn ikili_var(k: &[String], ikili: &[&[&str]]) -> bool {
    k.windows(2).any(|w| ikili.iter().any(|p| w[0] == p[0] && w[1].starts_with(p[1])))
}

/// "kart", "kartı", "kartınızın"; "kartal", "karton" degil.
fn kart_mi(t: &str) -> bool {
    t.starts_with("kart") && !["kartal", "karton", "kartus", "kartvizit", "kartopu", "kartel"].iter().any(|b| t.starts_with(b))
}

/// Parola diye isaretlenmemis ama yazilani saklanmamasi gereken alan: banka sitesi, kart ve tek kullanimlik kod.
pub fn gizli_yazi_yeri(e: &Element, site: Option<&str>) -> bool {
    if site.is_some_and(|s| guvenlik::is_banking_host(s.split(':').next().unwrap_or(s))) {
        return true;
    }
    let k = kelimeler(&e.name);
    const TEKLI: &[&str] = &["cvv2", "cvc2", "totp", "2fa", "mfa", "authenticator", "epin", "expiry", "expiration"];
    const KART: &[&[&str]] = &[&["card", "number"], &["sms", "kod"], &["sms", "code"]];
    k.iter().any(|t| TEKLI.contains(&t.as_str()))
        || ikili_var(&k, IKILI)
        || ikili_var(&k, KART)
        || k.windows(2).any(|w| kart_mi(&w[0]) && (w[1] == "no" || w[1].starts_with("numara")))
}

fn kelimeler(metin: &str) -> Vec<String> {
    fold(metin)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
        .map(String::from)
        .collect()
}

/// Banka, odeme, kart, CVV, tek kullanimlik kod veya engelli pencere mi?
/// Boyle alanlara parola kaydedilmez ve yazilmaz; her zaman kullaniciya birakilir.
pub fn yasak_parola_yeri(w: &WindowInfo, e: &Element, site: Option<&str>) -> bool {
    if guvenlik::is_blocked_window(w) || guvenlik::is_banking_or_checkout(w) {
        return true;
    }
    if let Some(s) = site {
        let host = s.split(':').next().unwrap_or(s);
        if guvenlik::is_banking_host(host) {
            return true;
        }
    }
    let alan_k = kelimeler(&e.name);
    let baslik_k = kelimeler(&w.title);
    const TEKLI: &[&str] = &[
        "cvv", "cvv2", "cvc", "cvc2", "cid", "otp", "totp", "2fa", "mfa", "sms", "authenticator",
        "epin", "pin", "card", "expiry", "expiration",
    ];
    if alan_k.iter().any(|t| TEKLI.contains(&t.as_str()) || kart_mi(t)) || ikili_var(&alan_k, IKILI) {
        return true;
    }
    const BASLIK_TEKLI: &[&str] = &["otp", "totp", "2fa", "mfa", "3dsecure", "cvv", "cvc"];
    baslik_k.iter().any(|t| BASLIK_TEKLI.contains(&t.as_str())) || ikili_var(&baslik_k, IKILI)
}

/// Her parola adimi icin benzersiz Windows Kimlik Bilgileri Yöneticisi anahtari.
/// Is adi ya da parola icermez.
pub fn yeni_kimlik() -> String {
    let ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0u128, |d| d.as_millis());
    let n = SAYAC.fetch_add(1, Ordering::Relaxed);
    format!("Ajan:ogret:{ms:x}_{n}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use ortak::Rect;

    fn win(exe: &str, title: &str) -> WindowInfo {
        WindowInfo {
            hwnd: 1,
            pid: 100,
            start_time: 1,
            exe: exe.into(),
            title: title.into(),
            rect: Rect { x: 0, y: 0, w: 800, h: 600 },
            foreground: true,
            elevated: false,
        }
    }

    fn el(name: &str) -> Element {
        Element {
            no: 1,
            role: "field".into(),
            name: name.into(),
            value: None,
            rect: Rect { x: 0, y: 0, w: 120, h: 24 },
            enabled: true,
            focused: true,
            password: true,
            hwnd: 1,
            runtime_id: vec![1],
            acts: vec![],
        }
    }

    #[test]
    fn https_site_sahtekarligi_ve_http_reddedilir() {
        assert_eq!(https_site("https://GitHub.com/login").as_deref(), Some("github.com"));
        assert_eq!(https_site("https://app.example.com:443/a?b=1").as_deref(), Some("app.example.com"));
        assert_eq!(https_site("https://localhost:8443/giris").as_deref(), Some("localhost:8443"));
        assert_eq!(https_site("http://github.com/login"), None);
        assert_eq!(https_site("https://github.com@evil.com/login"), None);
        assert_eq!(https_site("https://evil.com\\github.com"), None);
        assert_eq!(https_site("https://"), None);
        assert_eq!(https_site("https://a..b.com/"), None);
        assert_eq!(https_site("https://site.com:abc/"), None);
        assert_eq!(https_site("ftp://site.com/"), None);
    }

    #[test]
    fn banka_kart_cvv_otp_yasaktir() {
        assert!(yasak_parola_yeri(&win("chrome.exe", "Giriş"), &el("Parola"), Some("online.ziraat.com.tr")));
        assert!(yasak_parola_yeri(&win("chrome.exe", "Giriş"), &el("Parola"), Some("odeme.magaza.com")));
        assert!(yasak_parola_yeri(&win("chrome.exe", "Akbank İnternet"), &el("Şifre"), Some("example.com")));
        assert!(yasak_parola_yeri(&win("chrome.exe", "Giriş"), &el("CVV Kodu"), Some("example.com")));
        assert!(yasak_parola_yeri(&win("chrome.exe", "Giriş"), &el("Tek kullanımlık kod"), Some("example.com")));
        assert!(yasak_parola_yeri(&win("chrome.exe", "Giriş"), &el("2FA Code"), Some("example.com")));
        assert!(yasak_parola_yeri(&win("chrome.exe", "3D Secure Onay"), &el("Kod"), Some("example.com")));
        assert!(yasak_parola_yeri(&win("chrome.exe", "Giriş"), &el("Kart PIN"), Some("example.com")));
        for ad in ["Kredi Kartı Şifresi", "Güvenlik Kodunu Girin", "Doğrulama Kodunuz", "Onay Kodunu Yazınız"] {
            assert!(yasak_parola_yeri(&win("chrome.exe", "Giriş"), &el(ad), Some("example.com")), "{ad}");
        }
        assert!(!yasak_parola_yeri(&win("chrome.exe", "Giriş"), &el("Kartal Lisesi parolası"), Some("example.com")));
        assert!(!yasak_parola_yeri(&win("chrome.exe", "Sign in"), &el("Password"), Some("github.com")));
        assert!(!yasak_parola_yeri(&win("uygulama.exe", "Giriş"), &el("Parola"), None));
    }

    #[test]
    fn gercek_banka_alan_adlari_yasak_masum_adlar_serbest() {
        let yasak = |site: &str| yasak_parola_yeri(&win("chrome.exe", "Giriş"), &el("Parola"), Some(site));
        for site in [
            "sube.garantibbva.com.tr", "www.garantibbva.com.tr", "ziraatbank.com.tr", "bireysel.ziraatbank.com.tr",
            "isbank.com.tr", "www.isbank.com.tr", "qnb.com.tr", "internetsubesi.qnb.com.tr", "qnbfinansbank.com",
            "teb.com.tr", "www.cepteteb.com.tr", "ing.com.tr", "ingbank.com.tr", "akbank.com", "halkbank.com.tr",
            "vakifbank.com.tr", "internetsube.yapikredi.com.tr", "kuveytturk.com.tr", "sekerbank.com.tr",
            "odeabank.com.tr", "fibabanka.com.tr", "hsbc.com.tr", "ziraatkatilim.com.tr", "vakifkatilim.com.tr",
            "albaraka.com.tr", "turkiyefinans.com.tr", "bankofamerica.com", "deutsche-bank.de", "fake.bank",
            "bankabilgi.com", "guvenliodeme.com", "odemesayfasi.com", "securepayment.com", "enpara.com:8443",
            "SUBE.GarantiBBVA.com.tr", "databankbank.com",
        ] {
            assert!(yasak(site), "{site}");
        }
        for site in [
            "shopping.com", "databank.com", "powerbankshop.com", "kanbankit.com", "burbank.gov", "github.com",
            "tebrikler.com", "learning.com", "garantiliurun.com", "paparazzi.com", "accounts.google.com",
            "trendyol.com", "obs.universite.edu.tr", "stripes.com", "display.com", "cardiff.ac.uk", "modem.com",
        ] {
            assert!(!yasak(site), "{site}");
        }
    }

    #[test]
    fn gizli_yazi_yeri_siradan_alani_serbest_birakir() {
        for ad in ["Doğrulama Kodu", "SMS Kodu", "2FA Code", "Son Kullanma Tarihi", "Kart Numarası", "Kredi kartınızın numarası"] {
            assert!(gizli_yazi_yeri(&el(ad), None), "{ad}");
        }
        assert!(gizli_yazi_yeri(&el("Müşteri Numarası"), Some("online.ziraat.com.tr")));
        for ad in ["Kart başlığı", "Ad", "Fatura no", "Posta kodu", "SMS metni", "Müşteri Numarası"] {
            assert!(!gizli_yazi_yeri(&el(ad), Some("trello.com")), "{ad}");
        }
    }

    #[test]
    fn az_bilinen_tarayicilar_da_taninir() {
        for e in ["thorium.exe", "DuckDuckGo.exe", "chrome.exe", "seamonkey.exe"] {
            assert!(tarayici_mi(e), "{e}");
        }
        assert!(!tarayici_mi("notepad.exe"));
    }

    #[test]
    fn kimlik_benzersiz_ve_sade() {
        let a = yeni_kimlik();
        let b = yeni_kimlik();
        assert_ne!(a, b);
        assert!(a.starts_with("Ajan:ogret:"));
    }
}
