//! Ses tanimanin bozdugu "X aç" cumlelerini okunusundan cozer ve kullanicinin duzeltmesinden ogrenir.
//! Sozcuk listesi degildir: duyulan soz, bilinen ve kurulu butun uygulama adlariyla sesce karsilastirilir.

use guvenlik::fold;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

/// Ses taniminin karistirdigi sesler ayni sinifa iner: b/p, d/t, g/k, z/s, v/f, c/ç/j, e/a, i/ı, o/ö/u/ü.
pub(crate) fn sesler(s: &str) -> Vec<char> {
    let f = fold(s).replace("sh", "s").replace("ch", "c").replace("ph", "f").replace("th", "t").replace("ck", "k");
    let mut o: Vec<char> = vec![];
    for c in f.chars() {
        let k = match c {
            'a' | 'e' => 'a',
            'i' | 'y' => 'i',
            'o' | 'u' => 'o',
            'b' | 'p' => 'p',
            'd' | 't' => 't',
            'g' | 'k' | 'q' => 'k',
            'z' | 's' => 's',
            'v' | 'w' | 'f' => 'f',
            'c' | 'j' => 'c',
            'x' => {
                o.push('k');
                's'
            }
            c if c.is_alphanumeric() => c,
            _ => continue,
        };
        if o.last() != Some(&k) {
            o.push(k);
        }
    }
    o
}

/// Uygulama adlari her sozde aynidir; sesleri bir kez cikarilir.
fn ad_sesleri(ad: &str) -> Arc<Vec<char>> {
    static BILINEN: Mutex<BTreeMap<String, Arc<Vec<char>>>> = Mutex::new(BTreeMap::new());
    let mut b = BILINEN.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(s) = b.get(ad) {
        return s.clone();
    }
    if b.len() > 5000 {
        b.clear();
    }
    let s = Arc::new(sesler(ad));
    b.insert(ad.to_string(), s.clone());
    s
}

/// 1: ayni okunus, 0: ilgisiz. Unlu karismasi yarim hata sayilir.
fn benzerlik(a: &[char], b: &[char]) -> f32 {
    let unlu = |c: char| matches!(c, 'a' | 'i' | 'o');
    let (n, m) = (a.len(), b.len());
    if n == 0 || m == 0 {
        return 0.0;
    }
    let bedel = |c: char| if unlu(c) { 0.7 } else { 1.0 };
    // Yalniz boy farki bile bu kadar tutuyorsa sonuc hicbir esige yetmez.
    if 1.0 - 0.7 * n.abs_diff(m) as f32 / n.max(m) as f32 <= 0.45 {
        return 0.0;
    }
    let mut on: Vec<f32> = std::iter::once(0.0).chain(b.iter().scan(0.0, |t, c| { *t += bedel(*c); Some(*t) })).collect();
    let mut s: Vec<f32> = Vec::with_capacity(m + 1);
    for x in a {
        s.clear();
        s.push(on[0] + bedel(*x));
        for (j, y) in b.iter().enumerate() {
            let d = if x == y { 0.0 } else if unlu(*x) && unlu(*y) { 0.5 } else { 1.0 };
            s.push((on[j] + d).min(on[j + 1] + bedel(*x)).min(s[j] + bedel(*y)));
        }
        std::mem::swap(&mut on, &mut s);
        // Satirin en kucugu bile esigi astiysa sonuc ancak buyur.
        if on.iter().fold(f32::MAX, |a, b| a.min(*b)) > 0.55 * n.max(m) as f32 {
            return 0.0;
        }
    }
    1.0 - on[m] / n.max(m) as f32
}

/// "8:30'da spotify'ı aç", "chrome'u değil opera'yı aç", "not al: chrome'u aç": simdi yalniz bir uygulama acmak istenmiyor.
fn baska_istek(f: &str) -> bool {
    f.split_whitespace().any(|w| {
        let saat = w.split_once([':', '.']).is_some_and(|(a, b)| a.parse::<u32>().is_ok() && b.starts_with(|c: char| c.is_ascii_digit()));
        // "youtube.com'u aç" adrestir.
        let adres = w.contains('/') || w.split_once('.').is_some_and(|(a, b)| a.len() > 1 && b.starts_with(char::is_alphabetic));
        saat || adres || matches!(w, "degil" | "yerine" | "acma" | "otuzda" | "bucukta" | "kirkta" | "ellide" | "yirmide" | "yarin" | "bugun" | "aksam" | "sabah" | "gece" | "oglen" | "haftaya" | "her" | "sonra" | "bitince" | "kapaninca" | "acilinca")
    }) || f.contains(": ")
        || f.starts_with("not al")
        || crate::zamanla::cumle(f).is_some()
}

/// Cumlenin denenecek parcalari: tamami ve virgulden sonraki sonu.
fn parcalar(metin: &str) -> Vec<&str> {
    let tam = metin.trim().trim_end_matches(['.', '!', '?', ',', ' ']);
    if metin.len() > 200 || baska_istek(&fold(tam)) {
        return vec![];
    }
    let son = tam.rsplit([',', '.']).next().unwrap_or(tam).trim();
    let mut v = vec![tam];
    if son != tam {
        v.push(son);
    }
    v.retain(|m| {
        let f = fold(m);
        // "saat kaç", "bunu geç" acma istegi degildir.
        let baska = f.split_whitespace().last().is_some_and(|w| ["kac", "hic", "gec", "uc", "ic", "sonuc", "arac", "sec", "olc"].contains(&w));
        let s = sesler(m);
        // Acma istegi "ç" ile biter: "vat sabıç" = "WhatsApp aç".
        !baska && (1..=5).contains(&m.split_whitespace().count()) && s.len() >= 6 && s.last() == Some(&'c') && !baska_nesne(m)
    });
    v
}

/// Kurulu uygulamalar listelenmeden once bakilir.
pub fn olabilir(metin: &str) -> bool {
    !parcalar(metin).is_empty()
}

#[derive(Debug, Clone, PartialEq)]
pub enum Tahmin {
    /// Okunusu neredeyse ayni: bu uygulama acilir.
    Ac(String),
    /// Yakin ama kesin degil: once sorulur.
    Sor(String),
}

const DOGRUDAN: f32 = 0.80;
const SORULUR: f32 = 0.66;
/// Ikinci adaydan bu kadar iyi olmayan tahmin belirsizdir.
const FARK: f32 = 0.05;

/// `bilinen`: (gorunen ad, okunuslari); `kurulu`: bilgisayardaki diger uygulamalar (daha siki olcut).
pub fn uygulama(metin: &str, bilinen: &[(&str, &[&str])], kurulu: &[String]) -> Option<Tahmin> {
    // (puan, ad, katlanmis ad)
    let mut en: Vec<(f32, String, String)> = vec![];
    let mut koy = |p: f32, ad: &str| {
        let f = fold(ad);
        match en.iter_mut().find(|e| e.2 == f) {
            Some(e) => e.0 = e.0.max(p),
            None => en.push((p, ad.to_string(), f)),
        }
    };
    for m in parcalar(metin) {
        let s = sesler(m);
        let puan = |ad: &[char]| {
            // sesler("ac"), sesler("i ac"), sesler("uygulamasini ac")
            ["ac", "iac", "oikolamasiniac"]
                .iter()
                .map(|ek| {
                    let mut t = ad.to_vec();
                    for c in ek.chars() {
                        if t.last() != Some(&c) {
                            t.push(c);
                        }
                    }
                    benzerlik(&s, &t)
                })
                .fold(0.0, f32::max)
        };
        for (ad, okunus) in bilinen {
            let p = okunus.iter().map(|o| ad_sesleri(o)).filter(|o| o.len() >= 4).map(|o| puan(&o)).fold(0.0, f32::max);
            koy(p, ad);
        }
        for ad in kurulu {
            let k = ad_sesleri(ad);
            // Ilgisiz ad listeye girmez: 400 kurulu uygulama birbiriyle tek tek karsilastirilmasin.
            let p = if k.len() >= 5 { puan(&k) - 0.06 } else { 0.0 };
            if p >= SORULUR - FARK {
                koy(p, ad);
            }
        }
    }
    en.sort_by(|a, b| b.0.total_cmp(&a.0));
    let (p, ad, _) = en.first()?.clone();
    let ikinci = en.get(1).map_or(0.0, |x| x.0);
    if p < SORULUR || p - ikinci < FARK {
        return None;
    }
    Some(if p >= DOGRUDAN { Tahmin::Ac(ad) } else { Tahmin::Sor(ad) })
}

/// "ışığı aç", "sesi aç": uygulama olmayan, sik acilan seyler.
fn baska_nesne(m: &str) -> bool {
    const NESNE: [&str; 48] = [
        "ses", "isik", "isig", "kapi", "pencere", "sekme", "dosya", "klasor", "video", "sarki", "muzik", "muzig", "film", "dizi", "bolum",
        "sayfa", "site", "ekran", "wifi", "internet", "bluetooth", "ayar", "menu", "sohbet", "mesaj", "resim", "foto", "belge", "pdf",
        "tablo", "liste", "sunu", "not ", "kamera", "oyun", "haber",
        // Baska bilinen adlar en yakin uygulamaya cekilmesin.
        "netflix", "twitter", "tiktok", "facebook", "telegram", "chatgpt", "regedit", "usb", "proje", "mail", "link", "baglanti",
    ];
    let f = format!("{} ", fold(m));
    // "Not tefterini aç" Not Defteri'dir, bir not degil.
    if f.starts_with("not def") || f.starts_with("not tef") {
        return false;
    }
    NESNE.iter().any(|n| f.starts_with(n) || f.contains(&format!(" {n}")))
}

/// "hayır, WhatsApp aç dedim" -> "WhatsApp aç". Duzeltme degilse None.
pub fn duzeltme(metin: &str) -> Option<String> {
    let m = metin.trim().trim_end_matches(['.', '!', '?', ' ']);
    let v: Vec<&str> = m.split_whitespace().collect();
    let sade = |w: &str| fold(w).trim_matches(|c: char| !c.is_alphanumeric()).to_string();
    if !matches!(sade(v.first()?).as_str(), "hayir" | "yok" | "oyle" | "yanlis") {
        return None;
    }
    let s: Vec<String> = v.iter().map(|w| sade(w)).collect();
    let bas = match s.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["yanlis", "anladin" | "duydun" | "yazdin", ..] => 2,
        ["hayir", "yanlis", "anladin" | "duydun", ..] => 3,
        ["hayir" | "yok" | "yanlis", "ben" | "sana", ..] => 2,
        ["hayir" | "yok" | "yanlis", ..] => 1,
        ["oyle", "degil", ..] => 2,
        _ => return None,
    };
    // "hayır ben sana", "hayır, öyle değil": dolgu birden cok olabilir.
    let mut bas = bas;
    loop {
        match s.get(bas..).unwrap_or_default() {
            [a, ..] if a == "ben" || a == "sana" => bas += 1,
            [a, b, ..] if a == "oyle" && b == "degil" => bas += 2,
            _ => break,
        }
    }
    let son = match s.last()?.as_str() {
        "dedim" | "diyorum" | "diyecektim" => 1,
        "istedim" | "istiyorum" if s.len() >= 2 && s[s.len() - 2] == "demek" => 2,
        _ => return None,
    };
    let ic = v.get(bas..v.len().checked_sub(son)?)?.join(" ");
    let ic = ic.trim_matches(|c: char| matches!(c, ',' | '"' | '“' | '”' | ' ')).to_string();
    // "hayır, istemiyorum dedim" yeni bir istek degildir.
    let olumsuz = matches!(fold(&ic).as_str(), "" | "hayir" | "istemiyorum" | "dur" | "yapma" | "bosver" | "yok" | "oyle" | "onu");
    (!olumsuz).then_some(ic)
}

/// Bastaki ve sondaki ortak sozcukler atilinca kalan ortalar.
fn farkli(duyulan: &str, dogru: &str) -> (String, String) {
    let ayir = |s: &str| -> Vec<String> {
        s.split_whitespace().map(|w| w.trim_matches(|c: char| matches!(c, '.' | ',' | '!' | '?' | ':' | '"')).to_string()).filter(|w| !w.is_empty()).collect()
    };
    let (a, b) = (ayir(duyulan), ayir(dogru));
    let ayni = |x: &String, y: &String| fold(x) == fold(y);
    let bas = a.iter().zip(&b).take_while(|(x, y)| ayni(x, y)).count();
    let son = a[bas..].iter().rev().zip(b[bas..].iter().rev()).take_while(|(x, y)| ayni(x, y)).count();
    (a[bas..a.len() - son].join(" "), b[bas..b.len() - son].join(" "))
}

/// Duyulan ve dogru cumlenin ayrilan ortasi: ogrenilecek kural. Okunusu ilgisizse ya da kisaysa None.
pub fn kural(duyulan: &str, dogru: &str) -> Option<(String, String)> {
    let (x, y) = farkli(duyulan, dogru);
    // Kisa sozcuk ("aç", "yaz") kural olursa baska cumleleri bozar.
    let uzun = sesler(&x).len() >= 5 && !y.is_empty() && x.split_whitespace().count() <= 4;
    (uzun && benzerlik(&sesler(&x), &sesler(&y)) >= 0.5).then_some((x, y))
}

/// Modelin verdigi duzeltme ayni sozun okunusu mu? Farki kisa olan obek ("Fark dosyası" = "Part dosyası")
/// tek basina kural olamaz; tamami icin daha siki bakilir.
pub(crate) fn ayni_soz(duyulan: &str, dogru: &str) -> bool {
    if kural(duyulan, dogru).is_some() {
        return true;
    }
    let (x, y) = farkli(duyulan, dogru);
    let (x, y) = (sesler(&x), sesler(&y));
    let obek = |s: &str| s.split_whitespace().count() >= 2;
    obek(duyulan) && obek(dogru) && x.len() >= 3 && y.len() >= 3 && benzerlik(&x, &y) >= 0.5 && benzerlik(&sesler(duyulan), &sesler(dogru)) >= 0.8
}

#[cfg(test)]
mod testler {
    use super::*;

    const B: &[(&str, &[&str])] = &[
        ("WhatsApp", &["whatsapp", "vatsap"]), ("Chrome", &["chrome", "krom"]), ("Opera", &["opera"]), ("Edge", &["edge", "ec"]),
        ("Spotify", &["spotify", "spotifay"]), ("Discord", &["discord"]), ("Steam", &["steam", "stim"]), ("Claude", &["claude", "klod"]),
        ("SolidWorks", &["solidworks", "solidvorks"]), ("Obsidian", &["obsidian"]), ("Antigravity", &["antigravity", "antigraviti"]),
        ("Word", &["word", "vord"]), ("Excel", &["excel", "eksel"]), ("PowerPoint", &["powerpoint", "pavirpoynt"]),
        ("YouTube", &["youtube", "yutub"]), ("Hesap Makinesi", &["hesap makinesi"]), ("Not Defteri", &["not defteri"]),
    ];

    #[test]
    fn bozuk_uygulama_adlari_cozulur() {
        for (m, ad) in [
            ("Vat sabıç", "WhatsApp"), ("Vatsa baç.", "WhatsApp"), ("batsapı aç", "WhatsApp"), ("Solid vörk saç", "SolidWorks"),
            ("vörksu aç, solid vörksu aç.", "SolidWorks"), ("Sipotifay aç", "Spotify"), ("Diskor daç", "Discord"), ("Obsidiyanı aç", "Obsidian"),
            ("Anti graviti aç", "Antigravity"), ("Kılod uygulamasını aç", "Claude"), ("Hesap makinasını aç", "Hesap Makinesi"),
            ("Yutubu aç", "YouTube"), ("Pavır point aç", "PowerPoint"), ("Kılağı duygulamasına aç.", "Claude"),
            // Gercek ses modelinin seslendirilmis komutlari yazisi.
            ("SolidOrg Saç", "SolidWorks"), ("Stay Amaç.", "Steam"), ("Cloud uygulamasını aç", "Claude"), ("YouTube Watch.", "YouTube"),
            ("Antigrabi tilanç.", "Antigravity"), ("Not tefterini aç", "Not Defteri"),
        ] {
            match uygulama(m, B, &[]) {
                Some(Tahmin::Ac(a) | Tahmin::Sor(a)) => assert_eq!(a, ad, "{m}"),
                None => panic!("{m}: cozulmedi"),
            }
        }
        assert_eq!(uygulama("Vatsap aç", B, &[]), Some(Tahmin::Ac("WhatsApp".into())));
        let k = vec!["Bambu Studio".to_string(), "Blender".into()];
        assert!(matches!(uygulama("Bambu stüdyo aç", B, &k), Some(Tahmin::Ac(a) | Tahmin::Sor(a)) if a == "Bambu Studio"));
    }

    #[test]
    fn baska_cumleler_uygulama_sanilmaz() {
        for m in [
            "ışığı aç", "sesi aç", "müziği aç", "dosyayı aç", "yeni sekme aç", "ilk videoyu aç", "Ahmet'in attığı fotoğrafı aç", "bana bir kahve söyle",
            "son maçın özetini aç", "kaç", "saat kaç", "yarın hava kaç derece", "12 çarpı 8 kaç", "dolar kaç", "hiç", "geç", "bu sayfayı kapat",
            "dizinin yeni bölümünü aç", "Ahmet'in sohbetini aç", "kapıyı aç", "tarifi aç", "telefonu aç", "haritayı aç", "uygulamayı aç", "onu aç",
            "Obsidian'ı seç", "WhatsApp'ı seç", "Spotify'ı seç", "not sayfasını aç",
        ] {
            assert_eq!(uygulama(m, B, &[]), None, "{m}");
        }
    }

    #[test]
    fn duzeltme_ve_ogrenme() {
        let d = |m: &str| duzeltme(m);
        assert_eq!(d("Hayır, WhatsApp aç dedim.").as_deref(), Some("WhatsApp aç"));
        assert_eq!(d("yanlış anladın Ablama yaz demek istedim").as_deref(), Some("Ablama yaz"));
        assert_eq!(d("öyle değil kalınlığını 15 yap dedim").as_deref(), Some("kalınlığını 15 yap"));
        assert_eq!(d("Hayır ben sana WhatsApp aç dedim").as_deref(), Some("WhatsApp aç"));
        assert_eq!(d("Hayır, öyle değil, Chrome aç dedim").as_deref(), Some("Chrome aç"));
        for m in ["hayır", "hayır ben sana dedim", "hayır istemiyorum dedim", "WhatsApp aç dedim", "Ahmet'e hayır dedim yaz", "yok dedim"] {
            assert_eq!(d(m), None, "{m}");
        }
        assert_eq!(kural("Tarkın videosunu aç", "Tarkan videosunu aç"), Some(("Tarkın".into(), "Tarkan".into())));
        assert_eq!(kural("Vat sabıç", "WhatsApp aç"), Some(("Vat sabıç".into(), "WhatsApp aç".into())));
        // Fikir degisikligi ya da kisa fark kural olmaz.
        assert_eq!(kural("Chrome'u aç", "Chrome'u kapat"), None);
        assert_eq!(kural("Chrome aç", "Discord aç"), None);
        assert_eq!(kural("Ahmet'e yaz", "Ahmet'e yaz"), None);
    }
}
