//! Turkce sozlerin gittigi yol: `Cubuk::isle` ile ayni sira, hicbir sey calistirmaz.
use super::*;
use karar::{karar_ver, Karar, Seviye};
use ortak::Action;
use std::time::{Duration, Instant};

fn yol(m: &str) -> String {
    if crate::dikte::baslat_mi(m) {
        return "dikte".into();
    }
    if let Some(k) = crate::zamanla::cumle(m).or_else(|| crate::calis::bul::niyet(m)).or_else(|| crate::dogal::komut(m)) {
        return k;
    }
    if let Some(i) = coz(m) {
        return match i {
            Istek::Komut(AnindaKomut::UygulamaAc(a) | AnindaKomut::UrlAc(a, _)) => format!("ac {a}"),
            Istek::Komut(AnindaKomut::TarayicidaAc(t, a, _)) => format!("ac {t} {a}"),
            Istek::Komut(k) => format!("{k:?}"),
            Istek::Pencere(_) => "pencere".into(),
            i => format!("{i:?}"),
        };
    }
    if let Some(i) = crate::mesaj::coz(m) {
        return format!("mesaj {}", i.metin);
    }
    if let Some(i) = crate::hazir::coz(m) {
        return format!("{i:?}");
    }
    match Parser::new().parse(m, 0) {
        Parsed::NotInstant => {}
        Parsed::Actions(v) => {
            return v
                .iter()
                .map(|a| match a {
                    Action::Key { combo } => format!("tus {combo}"),
                    Action::OpenApp { name } => format!("uygulama {name}"),
                    Action::OpenUrl { url } => format!("adres {url}"),
                    Action::Scroll { dy, .. } => format!("kaydir {dy}"),
                    Action::ClickElement { no, .. } => format!("tikla {no}"),
                    a => format!("{a:?}"),
                })
                .collect::<Vec<_>>()
                .join(", ")
        }
        p => return format!("{p:?}"),
    }
    match karar_ver(m) {
        Karar::Sor(c) if !c.ends_with('?') => "cevap".into(),
        Karar::Sor(_) => "sor".into(),
        Karar::Model { seviye: Seviye::Kolay, .. } => "kolay".into(),
        Karar::Model { .. } => "zor".into(),
    }
}

/// Sesle gelince once bozuk duyulmus uygulama adi aranir.
fn sesli(m: &str) -> String {
    use crate::okunus::{olabilir, uygulama, Tahmin};
    if olabilir(m) && sinifla(m).is_none() && crate::hazir::coz(m).is_none() && crate::mesaj::coz(m).is_none() {
        match uygulama(m, &okunuslar(), &[]) {
            Some(Tahmin::Ac(a)) => return format!("ac {a}"),
            Some(Tahmin::Sor(a)) => return format!("sor {a}"),
            None => {}
        }
    }
    yol(m)
}

/// Yeni sozlerin yolunu gosterir: `KESIF=dosya cargo test sinav::kesif -- --nocapture`.
#[test]
fn kesif() {
    let Ok(d) = std::env::var("KESIF") else { return };
    for m in std::fs::read_to_string(d).unwrap().lines() {
        let (y, s) = (yol(m), sesli(m));
        println!("{y}\t{m}{}", if s == y { String::new() } else { format!("\t[ses: {s}]") });
    }
}

/// Her satir: beklenen yol, sekme, soz. "model": hizli ya da guclu; "zor": yalniz guclu model.
#[test]
fn sozler_dogru_yola_gider() {
    let mut yanlis = vec![];
    let mut n = 0;
    for s in include_str!("sozler.txt").lines() {
        let (beklenen, m) = s.split_once('\t').unwrap();
        let y = yol(m);
        n += 1;
        if y != beklenen && !(beklenen == "model" && matches!(y.as_str(), "kolay" | "zor")) {
            yanlis.push(format!("{m}: beklenen {beklenen}, gelen {y}"));
        }
    }
    assert!(n > 1000 && yanlis.is_empty(), "{n} söz\n{}", yanlis.join("\n"));
}

const EKLI: &[(&str, &str, &str)] = &[
    // (belirtme, yonelme, acilan)
    ("chrome'u", "chrome'a", "Chrome"), ("Chrome’u", "Chrome’a", "Chrome"), ("chromeu", "chromea", "Chrome"), ("opera'yı", "opera'ya", "Opera"),
    ("WhatsApp'ı", "WhatsApp'a", "WhatsApp"), ("vatsabı", "vatsaba", "WhatsApp"), ("spotify'ı", "spotify'a", "Spotify"),
    ("Discord'u", "Discord'a", "Discord"), ("STEAM'İ", "STEAM'E", "Steam"), ("not defterini", "not defterine", "Not Defteri"),
    ("hesap makinesini", "hesap makinesine", "Hesap Makinesi"), ("youtube'u", "youtube'a", "YouTube"), ("google'ı", "google'a", "Google"),
    ("github'ı", "github'a", "GitHub"), ("instagram'ı", "instagram'a", "Instagram"), ("gmail'i", "gmail'e", "Gmail"),
    ("solidworks'ü", "solidworks'e", "SolidWorks"), ("excel'i", "excel'e", "Excel"),
];

#[test]
fn her_uygulama_her_kibar_bicimde_acilir() {
    let ac = [
        "aç", "Aç.", "AÇ!", "açsana", "açar mısın", "açar mısın?", "açarmısın", "açabilir misin", "açabilirmisin", "açar mısınız", "açın", "açalım", "açıver",
        "aç lütfen", "hemen aç", "bir aç", "başlat", "başlatsana", "başlatır mısın", "aç 🙂",
    ];
    let on = ["", "lütfen ", "hadi ", "Ajan, ", "hey ajan ", "şey ", "eee ", "tamam ", "bana ", "şimdi "];
    for (i, e, ad) in EKLI {
        for o in on {
            for a in ac {
                let m = format!("{o}{i} {a}");
                assert_eq!((yol(&m), sesli(&m)), (format!("ac {ad}"), format!("ac {ad}")), "{m}");
            }
            for g in ["gir", "girsene", "girer misin", "girebilir misin"] {
                let m = format!("{o}{e} {g}");
                assert_eq!(yol(&m), format!("ac {ad}"), "{m}");
            }
        }
    }
}

/// Uygulama yalniz acilmasi istenince acilir: olumsuz, soru, gecmis, zamanli, kosullu ve iki isli sozler acmaz.
#[test]
fn baska_sozler_uygulama_acmaz() {
    let kalip = [
        "{} açma", "{} sakın açma", "sakın {} açma", "{} açma lütfen", "{} açmayın", "{} açmasana", "{} açmak istemiyorum", "{} açmanı istemiyorum",
        "{} kapat", "{} kapatma", "{} kapatır mısın", "{} açtın mı", "{} açtım", "{} açamadım", "{} nasıl açarım", "{} neden açtın", "{} kim açtı",
        "{} açınca haber ver", "{} açarsan kapat", "{} aç ve müziği durdur", "{} açıp kapat", "{} aç, yok kapat", "{} aç kapat",
        "{} yarın aç", "yarın {} aç", "yarın sabah {} aç", "akşam {} aç", "8:30'da {} aç", "yarın 9:00'da {} aç", "her gün 9'da {} aç",
        "10 dakika sonra {} aç", "yirmi beş dakika sonra {} aç", "bir buçuk saat sonra {} aç", "on sekiz otuzda {} aç", "her cuma {} aç",
        "not al: {} aç", "yaz: {} aç", "Ahmet'e WhatsApp'tan {} aç yaz", "{} değil paint aç", "{} aç dedim mi", "{} sil", "{} kaldır",
    ];
    for (i, _, ad) in EKLI {
        for k in kalip {
            let m = k.replace("{}", i);
            for y in [yol(&m), sesli(&m)] {
                assert!(!y.starts_with("ac ") && !y.starts_with("uygulama"), "{m}: {y} ({ad})");
            }
        }
    }
}

/// Zamani soylenen is hic hemen yapilmaz; sure de dogru okunur.
#[test]
fn yazili_sayili_sureler() {
    let bir = ["bir", "iki", "üç", "dört", "beş", "altı", "yedi", "sekiz", "dokuz"];
    let on = ["on", "yirmi", "otuz", "kırk", "elli", "altmış", "yetmiş", "seksen", "doksan"];
    let mut sayilar: Vec<(String, usize)> = bir.iter().enumerate().map(|(i, b)| (b.to_string(), i + 1)).collect();
    for (j, o) in on.iter().enumerate() {
        sayilar.push((o.to_string(), (j + 1) * 10));
        sayilar.extend(bir.iter().enumerate().map(|(i, b)| (format!("{o} {b}"), (j + 1) * 10 + i + 1)));
    }
    let yuz: Vec<_> = sayilar.iter().map(|(s, n)| (format!("yüz {s}"), n + 100)).collect();
    sayilar.extend(yuz);
    sayilar.push(("yüz".into(), 100));
    for (s, n) in &sayilar {
        assert_eq!(yol(&format!("{s} dakika sonra çayı hatırlat")), format!("/hatirlat {n} dk çayı"));
        assert_eq!(yol(&format!("Bana {s} dakika sonra çayı hatırlatır mısın?")), format!("/hatirlat {n} dk çayı"));
        let y = yol(&format!("{s} dakika sonra bilgisayarı kapat"));
        assert!(y == format!("/zamanla {n} dakika sonra bilgisayarı kapat") || y == format!("/zamanla {s} dakika sonra bilgisayarı kapat"), "{s}: {y}");
    }
    for (m, k) in [
        ("bir buçuk saat sonra çayı hatırlat", "/hatirlat 90 dk çayı"),
        ("2,5 saat sonra çayı hatırlat", "/hatirlat 150 dk çayı"),
        ("bir buçuk dakika sonra yumurtayı hatırlat", "/hatirlat 90 sn yumurtayı"),
        ("beş on dakika sonra çayı hatırlat", "/hatirlat 10 dk çayı"),
        ("iki yüz dakika sonra çayı hatırlat", "/hatirlat 200 dk çayı"),
        ("yarım saat sonra çayı hatırlat", "/hatirlat 30 dk çayı"),
    ] {
        assert_eq!(yol(m), k, "{m}");
    }
    // Iki birimli sure belirsiz kalir: parcasi okunup erken yapilmaz.
    for m in ["1 saat otuz dakika sonra çayı hatırlat", "bir saat yirmi beş dakika sonra bilgisayarı kapat", "iki saat on dakika sonra sesi kapat"] {
        assert!(matches!(yol(m).as_str(), "kolay" | "zor" | "sor"), "{m}: {}", yol(m));
    }
}

#[test]
fn bozuk_duyulan_adlar_bulunur_baskasi_acilmaz() {
    for (m, ad) in [
        ("votsap aç", "WhatsApp"), ("vadsap aç", "WhatsApp"), ("sipotifay aç", "Spotify"), ("sold vorks aç", "SolidWorks"), ("youtubu aç", "YouTube"),
        ("vördü aç", "Word"), ("nod defteri aç", "Not Defteri"), ("hesap makinasını aç", "Hesap Makinesi"), ("lig of lecends aç", "Riot Client"),
        ("gugıl kromu aç", "Chrome"), ("google aç", "Google"),
    ] {
        assert_eq!(sesli(m), format!("ac {ad}"), "{m}");
    }
    for m in [
        "netflix aç", "netflix'i aç", "regedit aç", "youtube.com aç", "bu linki aç", "projeyi aç", "haberleri aç", "oyun aç", "usb'yi aç", "not al: chrome'u aç",
        "Ahmet'e yaz: spotify'ı aç", "8:30'da spotify'ı aç", "chrome'u değil opera'yı aç", "saat kaç", "dolar kaç", "yarın hava kaç derece",
    ] {
        let y = sesli(m);
        assert!(!y.starts_with("ac ") && !y.starts_with("sor "), "{m}: {y}");
    }
}

/// "Tamam, yapmıyorum." yalniz gercekten yapilmayacaksa soylenir.
#[test]
fn hazir_cevap_yaniltmaz() {
    let c = |m: &str| match karar_ver(m) {
        Karar::Sor(c) => c,
        _ => "",
    };
    assert_eq!(c("müziği kapatma"), "Tamam, yapmıyorum.");
    assert!(c("bilgisayarı kapatma").contains("/bekle iptal"));
    for m in [
        "indirme bitince bilgisayarı kapatma", "her gün 9'da haberleri açma", "yarın 9'da chrome'u açma", "10 dakika sonra bilgisayarı kapatma",
        "chrome'u kapat ama spotify'ı kapatma", "dosyaları silme ama kopyala", "chrome'u açma opera'yı aç", "Ahmet'e \"gelme\" yaz", "google'da arama",
    ] {
        assert!(!c(m).contains("yapmıyorum"), "{m}: {}", c(m));
    }
}

/// Tohumlu uretec: ayni sozler her kosuda yinelenir.
struct Uretec(u64);
impl Uretec {
    fn al(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }
}

fn hepsinden_gecir(m: &str) {
    let _ = (yol(m), sesli(m), onden_acilacak(m), acma_belirsiz_saf(m));
    let _ = (crate::devam::komut_mu(m), crate::devam::vazgec_mi(m), crate::okunus::duzeltme(m), crate::dogal::izin(m, m), crate::bekle::net_mi(m));
    if m.chars().count() < 200 {
        let _ = (crate::okunus::kural(m, "WhatsApp aç"), crate::okunus::ayni_soz("Vatsap aç", m));
    }
}
/// Kurulu uygulama listesi istemeyen kismi.
fn acma_belirsiz_saf(m: &str) -> bool {
    sinifla(m).is_none()
}

#[test]
fn rastgele_metin_hicbir_ayristiriciyi_cokertmez() {
    const PARCA: &[&str] = &[
        "aç", "AÇ", "kapat", "kapatma", "chrome'u", "WhatsApp’tan", "Ahmet'e", "yaz", "yaz:", ":", ",", ".", "...", "?", "!", "\"", "“", "”", "'", "’", "«", "»", "İ", "ı",
        "i\u{307}", "I\u{307}ÇİN", "🙂", "👨‍👩‍👧", "🇹🇷", "\u{200d}", "\u{202e}", "\0", "\u{feff}", "ß", "ﬁ", "ŉ", "Ω", "你好", "مرحبا", "%50", "2'ye", "12:60", "25:99'da", "8:30'da",
        "1.5", "2,5", ",5", "5.", "99999999999999999999", "0", "-1", "on", "yirmi", "beş", "yüz", "buçuk", "dakika", "saat", "sonra", "her", "gün", "bitince", "kapanınca",
        "hatırlat", "sesi", "biraz", "mısın", "misin", "mi", "ma", "tikla", "bas", "ctrl+", "+", "alt+f4", "/", "/zamanla", "\\", "C:\\a", "x.png", ".png", "https://", "a.b", "canlı",
        "ekranı", "izleme", "not", "al", "plaka", "çiz", "100x60", "tamam", "ajan", "\n", "\t", "\u{a0}",
    ];
    let mut u = Uretec(0x9E37_79B9_7F4A_7C15);
    let bas = Instant::now();
    for tur in 0..6000 {
        let n = u.al(if tur % 50 == 0 { 60 } else { 9 });
        let mut m = String::new();
        for _ in 0..n {
            m.push_str(PARCA[u.al(PARCA.len())]);
            if u.al(5) != 0 {
                m.push(' ');
            }
        }
        // Harfleri de bozar.
        if tur % 3 == 0 {
            m = m.chars().filter(|_| u.al(7) != 0).collect();
        }
        hepsinden_gecir(&m);
        if bas.elapsed() > Duration::from_secs(60) {
            break;
        }
    }
    for m in ["", " ", "\n", "🙂", "'", "''", "' aç", "'u aç", "aç", "ac ac", "mısın", "misin misin", &"a".repeat(3000), &"aç ".repeat(2000), &"🙂".repeat(500), &"yüz ".repeat(60), &format!("{}dakika sonra hatırlat", "yirmi ".repeat(40))] {
        hepsinden_gecir(m);
    }
}

#[test]
fn okunus_aramasi_kurulu_uygulamalarla_hizli() {
    use crate::okunus::{uygulama, Tahmin};
    let mut kurulu: Vec<String> = (0..400).map(|i| format!("Örnek Uygulama Paketi {i} Sürümü")).collect();
    kurulu.extend(["Bambu Studio", "Blender", "Minecraft Launcher"].map(String::from));
    let b = Instant::now();
    for _ in 0..20 {
        assert!(matches!(uygulama("Bambu stüdyo aç", &okunuslar(), &kurulu), Some(Tahmin::Ac(a) | Tahmin::Sor(a)) if a == "Bambu Studio"));
    }
    let s = b.elapsed() / 20;
    println!("400 kurulu uygulamayla okunuş araması: {s:?}");
    assert!(s < Duration::from_millis(200), "{s:?}");
}

/// Her istekte calisan zincir. Hata ayiklama derlemesi yavastir; sinir takilan makinede de tutmali.
#[test]
fn zincir_hizli() {
    let sozler: Vec<&str> = include_str!("sozler.txt").lines().filter_map(|s| s.split_once('\t').map(|x| x.1)).collect();
    let mut sure: Vec<(Duration, &str)> = sozler
        .iter()
        .map(|m| {
            let en_az = (0..3).map(|_| {
                let b = Instant::now();
                std::hint::black_box(sesli(m));
                b.elapsed()
            });
            (en_az.min().unwrap(), *m)
        })
        .collect();
    sure.sort();
    let (orta, son) = (sure[sure.len() / 2].0, sure[sure.len() - 1]);
    println!("{} söz, ortanca {orta:?}, en uzun {:?}", sure.len(), &sure[sure.len() - 8..]);
    assert!(orta < Duration::from_millis(20) && son.0 < Duration::from_millis(100), "{orta:?} {son:?}");
}
