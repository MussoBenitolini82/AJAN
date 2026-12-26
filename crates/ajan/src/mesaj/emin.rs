//! Sesle gelen mesajin dogru duyuldugundan emin olunmazsa gondermeden once sorulan soru ve cevabi.
//! Esik ve kural yalniz buradadir; hizli yol da model yolu da `emin_mi`ye bakar.
use super::cumle::{alici, gonderme_diyor, govde, kesmeli, yonelme, Soz, YAKINLAR};
use super::{numara, Hedef, Is, KENDIM};
use crate::ses_ayar::sade_sozler;
use guvenlik::fold;

/// Duyulan metnin en zayif sozcugunun guveni bunun altindaysa sorulur.
pub const ESIK: f32 = 0.5;

/// Duyulan istek sorulmadan gonderilebilir mi? Ses modeli uydurdugu sozden de emin olabilir: guven yuksekken de
/// metne bakilir. `guven`: `en_zayif` ya da `is_guveni`.
pub fn emin_mi(guven: Option<f32>, metin: &str) -> bool {
    guven.is_none_or(|g| g >= ESIK) && !bozuk(metin)
}

/// `sesli::sozcuk_guvenleri`nin en zayifi.
pub fn en_zayif(sozler: &[(String, f32)]) -> f32 {
    sozler.iter().map(|x| x.1).fold(1.0, f32::min)
}

/// Yalniz kisi ve mesaj govdesinin guveni: "WhatsApp'ta" ya da "yaz" zayif duyuldu diye sorulmaz.
/// Kisi ya da govde sozlerde bulunamazsa butun cumleninki.
pub fn is_guveni(sozler: &[(String, f32)], is: &Is) -> f32 {
    let hepsi = en_zayif(sozler);
    let govde = sade_sozler(&is.metin);
    let ayni = |i: usize| sozler[i..].len() >= govde.len() && sozler[i..].iter().zip(&govde).all(|(a, b)| a.0 == *b);
    let Some(bas) = (0..sozler.len()).rev().find(|i| !govde.is_empty() && ayni(*i)) else { return hepsi };
    let (icte, once, sonra) = (&sozler[bas..bas + govde.len()], &sozler[..bas], &sozler[bas + govde.len()..]);
    let mut g = en_zayif(icte);
    if let Hedef::WhatsApp(ad) = &is.hedef {
        for w in sade_sozler(if ad == KENDIM { "kend" } else { ad }) {
            // Duyulan sozcuk ek tasir: "ahmet'e", "ahmete".
            let mut uyan = once.iter().chain(sonra).filter(|x| x.0.starts_with(&w)).map(|x| x.1).peekable();
            if uyan.peek().is_none() {
                return hepsi;
            }
            g = uyan.fold(g, f32::min);
        }
    }
    g
}

/// Metnin kendisi yanlis duyulmus gibi mi duruyor?
pub fn bozuk(metin: &str) -> bool {
    /// Whisper'in sessizlikte ve gurultude uydurdugu kaliplar.
    const UYDURMA: &[&str] = &["altyazi m.k", "altyazi mk", "abone olmayi unutma", "izlediginiz icin tesekkur", "ceviri ve altyazi"];
    /// Unlusuz ama anlamli yazismalar ve birimler.
    const KISALTMA: &[&str] = &[
        "tm", "tmm", "slm", "nbr", "mrb", "mrhb", "tsk", "tskler", "kib", "bsk", "cnm", "knk", "msj", "dk", "sn", "km", "cm", "mm", "kg", "gr", "lt",
        "ml", "tl", "hz", "mb", "gb", "tb", "vs", "vb", "pdf", "dr", "str", "hmm", "brr", "pc", "tv", "kdv", "stl", "wp", "sms",
    ];
    let f = fold(metin);
    if metin.contains(['\u{fffd}', '♪', '♫', '[', ']']) || UYDURMA.iter().any(|u| f.contains(u)) {
        return true;
    }
    // Turkce konusmada beklenmeyen yazi: Kiril, Arap, Cin...
    if metin.chars().any(|c| c.is_alphabetic() && c as u32 >= 0x0250 && !(0x1E00..=0x1EFF).contains(&(c as u32))) {
        return true;
    }
    let unlu = |c: char| matches!(c, 'a' | 'e' | 'i' | 'o' | 'u');
    let ham: Vec<&str> = metin.split(|c: char| !c.is_alphanumeric() && c != '\'' && c != '’').filter(|w| !w.is_empty()).collect();
    for (i, w) in ham.iter().enumerate() {
        // Kesmeden sonrasi ektir: "PDF'yi".
        let kok = w.split(['\'', '’']).next().unwrap_or(w);
        let s = fold(kok);
        let c: Vec<char> = s.chars().collect();
        if c.is_empty() || c.iter().any(char::is_ascii_digit) {
            continue;
        }
        let buyuk = c.len() <= 6 && kok.chars().all(|c| !c.is_lowercase());
        let birim = i > 0 && ham[i - 1].ends_with(|c: char| c.is_ascii_digit());
        if c.len() == 1 && !matches!(c[0], 'o' | 'a' | 'e') && !buyuk && !birim {
            return true;
        }
        if c.len() > 1 && !c.iter().any(|c| unlu(*c) || *c == 'y') && !buyuk && !birim && !KISALTMA.contains(&s.as_str()) {
            return true;
        }
        // Turkcede sozcuk "ğ" ile baslamaz.
        if kok.starts_with(['ğ', 'Ğ']) || c.len() > 30 {
            return true;
        }
        // "kontrplak"ta bes unsuz yan yanadir; "eveeet" gibi uzatma sayilmaz.
        let dizi = |iste: &dyn Fn(char) -> bool, n: usize| {
            c.split(|x| !iste(*x)).any(|p| {
                let mut p = p.to_vec();
                p.dedup();
                p.len() >= n
            })
        };
        if !buyuk && (dizi(&unlu, 5) || dizi(&|x| !unlu(x), 6)) {
            return true;
        }
    }
    // Takilan ses modeli ayni sozu yineler: "geliyorum geliyorum geliyorum".
    let s: Vec<String> = ham.iter().map(|w| fold(w)).collect();
    (1..=3).any(|n| s.windows(n * 3).any(|p| p[..n] == p[n..2 * n] && p[..n] == p[2 * n..]) && !guluyor(&s))
}

/// "ha ha ha", "hi hi hi", "çok çok çok" bozukluk degildir.
fn guluyor(s: &[String]) -> bool {
    let mut en: Vec<&String> = s.iter().filter(|w| s.iter().filter(|x| x == w).count() >= 3).collect();
    en.dedup();
    en.iter().all(|w| w.len() <= 3 || matches!(w.as_str(), "evet" | "hayir" | "haydi" | "hadi" | "tamam" | "lutfen"))
}

/// "Ahmet" -> "Ahmet'e", "annem" -> "Anneme", numara -> "… numarasına".
fn kime(ad: &str) -> String {
    if ad == KENDIM {
        return "Kendine".into();
    }
    if numara(ad).is_some() {
        return format!("{ad} numarasına");
    }
    let kucuk = |c: char| match c {
        'I' => 'ı',
        'İ' => 'i',
        c => c.to_lowercase().next().unwrap_or(c),
    };
    let harf = |c: &char| "aıoueiöü".contains(*c);
    let son = ad.chars().next_back().map(kucuk);
    let (Some(son), Some(u)) = (son.filter(|c| c.is_alphabetic()), ad.chars().rev().map(kucuk).find(harf)) else {
        return format!("“{ad}” kişisine");
    };
    let ek = format!("{}{}", if harf(&son) { "y" } else { "" }, if "aıou".contains(u) { 'a' } else { 'e' });
    let bas = ad.chars().next().map_or(String::new(), |c| if c == 'i' { "İ".into() } else { c.to_uppercase().collect() });
    let kalan: String = ad.chars().skip(1).collect();
    let kesme = if YAKINLAR.contains(&fold(ad).as_str()) { "" } else { "'" };
    format!("{bas}{kalan}{kesme}{ek}")
}

pub fn soru(is: &Is) -> String {
    let kime = match &is.hedef {
        Hedef::WhatsApp(ad) => kime(ad),
        Hedef::Uygulama(ad) => format!("{ad} uygulamasına"),
    };
    format!("{kime} şunu yazıyorum: “{}”. Doğru mu?", is.metin)
}

/// Isin tek basina anlasilir hali: is modele kalirsa "evet" yerine bu verilir. ": " cekirdekte
/// sorusu cevaplanmis istegin isaretidir; burada kullanilmaz.
pub fn istek(is: &Is) -> String {
    let son = if is.gonder { "yazıp gönder" } else { "yaz" };
    match &is.hedef {
        Hedef::WhatsApp(ad) if ad == KENDIM => format!("WhatsApp'ta kendime “{}” {son}", is.metin),
        Hedef::WhatsApp(ad) => format!("WhatsApp'ta “{ad}” kişisine “{}” {son}", is.metin),
        Hedef::Uygulama(ad) => format!("{ad} uygulamasına “{}” {son}", is.metin),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Cevap {
    Gonder,
    Vazgec,
    /// Yeni metin ya da kisi. `sor`: yeniden sorulacak soru; None: kisi ve metin eksiksiz soylendi.
    Degisti { is: Is, sor: Option<String> },
    /// Cevap degil, yeni istek.
    Baska,
}

/// `soru`ya verilen cevap: "evet", "hayır", "hayır, yarın gelemiyorum yaz". Duzeltme yanlis kisiye ya da
/// yanlis metinle gitmesin diye, istek bastan soylenmedikce yeniden sorulur.
pub fn cevap(is: &Is, metin: &str) -> Cevap {
    const OLUMLU: &[&str] = &["evet", "he", "hee", "aynen", "dogru", "oyle", "tamam", "olur", "tabii", "gonder", "yolla", "yaz"];
    const OLUMSUZ: &[&str] = &[
        "hayir", "yok", "yanlis", "degil", "gonderme", "yollama", "yazma", "vazgec", "vazgectim", "iptal", "bosver", "istemiyorum", "olmaz", "sakin",
    ];
    /// Tek basina bir sey demez; "doğru değil" yine olumsuzdur.
    const DOLGU: &[&str] = &["dogru", "oyle", "lutfen", "et", "gerek", "yaz", "gonder", "yolla"];
    let v = Soz::yeni(metin.trim());
    let s: Vec<&str> = v.s.iter().map(String::as_str).filter(|x| !x.is_empty()).collect();
    let yalniz = |l: &[&str]| s.iter().any(|x| l.contains(x)) && s.iter().all(|x| l.contains(x) || DOLGU.contains(x));
    if yalniz(OLUMLU) {
        return Cevap::Gonder;
    }
    if yalniz(OLUMSUZ) {
        return Cevap::Vazgec;
    }
    let bas = match s[..] {
        ["oyle" | "dogru", "degil", ..] => 2,
        ["hayir" | "yok" | "yanlis", "oyle" | "dogru", "degil", ..] => 3,
        ["hayir", "yanlis" | "hayir", ..] => 2,
        ["hayir" | "yok" | "yanlis", ..] => 1,
        _ => 0,
    };
    let n = v.len();
    // `s`, yalniz noktalama olan sozleri atlar: ayni yer `v`de daha ileride olabilir.
    let bas = if bas == 0 { 0 } else { (0..n).filter(|i| !v.s[*i].is_empty()).nth(bas - 1).map_or(n, |i| i + 1) };
    let ham = v.ara(bas, n);
    // "hayır, WhatsApp'ta Mehmet'e selam yaz": bastan ve tam soylendi.
    if bas > 0 {
        if let Some(is) = super::coz(ham) {
            return Cevap::Degisti { is, sor: None };
        }
    }
    let (kalan, kisi) = degilsiz(ham, is);
    let k = Soz::yeni(kalan);
    let kisiye = matches!(is.hedef, Hedef::WhatsApp(_));
    if bas == 0 && kalan.len() == ham.len() {
        // "Hayır" demeden yalniz kisi soylendi: "Mehmet'e yaz".
        let ad = fiilsiz(&k).map(|(y, _)| y).and_then(|y| tek_alici(&Soz::yeni(&y)).filter(|(_, kesin)| *kesin));
        return match ad {
            Some((ad, _)) if kisiye => kisi_degisti(is, ad, None),
            _ => Cevap::Baska,
        };
    }
    if k.s.iter().all(String::is_empty) || gonderme_diyor(&k) || k.s.last().is_some_and(|x| x == "yazma") || kalan.contains(['\n', '\r', '\t']) {
        return Cevap::Vazgec;
    }
    let Some((yeni, acik)) = fiilsiz(&k) else { return Cevap::Vazgec };
    // Fiilsiz duzeltme baska bir komut da olabilir.
    if !kisi && yeni.len() == kalan.len() && (crate::aninda::sinifla(kalan).is_some() || crate::dogal::komut(kalan).is_some()) {
        return Cevap::Baska;
    }
    let y = Soz::yeni(&yeni);
    let metin_degisti = |ipucu: Option<String>| {
        let yeni_is = Is { metin: yeni.clone(), ..is.clone() };
        let sor = soru(&yeni_is) + &ipucu.map_or(String::new(), |ad| format!(" Kişiyi değiştirmek istediysen “hayır, {} yaz” de.", kime(&ad)));
        Cevap::Degisti { is: yeni_is, sor: Some(sor) }
    };
    if !kisiye || acik && !kisi {
        return metin_degisti(None);
    }
    let alan = tek_alici(&y);
    match alan {
        Some((ad, true)) => return kisi_degisti(is, ad, None),
        _ if kisi => return kisi_degisti(is, alan.map_or(yeni, |a| a.0), None),
        _ => {}
    }
    // Cumle icinde buyuk harf ozel addir; "Hayır. Tamam" yeni cumlenin basidir.
    let baslar = bas > 0 && v.ham(bas - 1).ends_with(['.', '!', '?']);
    let buyuk = !baslar && y.len() <= 3 && (0..y.len()).all(|i| y.ham(i).starts_with(char::is_uppercase));
    if buyuk || y.len() == 1 {
        let ad = alan.map_or_else(|| yeni.clone(), |a| a.0);
        // Kisi de metin de olabilir: soru ikisini de gosterir.
        return if buyuk { kisi_degisti(is, ad, Some(&yeni)) } else { metin_degisti(Some(ad)) };
    }
    // "Mehmet'e selam" ya da "Ankara'ya gidiyorum".
    let bastaki = alici(&y, 0).filter(|(ad, j)| kesmeli(y.ham(j - 1)).is_some_and(|(_, ek)| yonelme(&ek)) || YAKINLAR.contains(&fold(ad).as_str()));
    metin_degisti(bastaki.map(|(ad, _)| ad))
}

/// `metin`: soylenen sey kisi degil de mesajin kendisi olabilirdi.
fn kisi_degisti(is: &Is, ad: String, metin: Option<&str>) -> Cevap {
    let is = Is { hedef: Hedef::WhatsApp(ad), ..is.clone() };
    let sor = soru(&is) + &metin.map_or(String::new(), |m| format!(" Mesaj “{m}” olacaksa “hayır, şunu yaz: {m}” de."));
    Cevap::Degisti { is, sor: Some(sor) }
}

/// "… yaz", "… dedim" sozlerinin govdesi ve acikca metin olarak verilip verilmedigi. None: govde bos.
fn fiilsiz(k: &Soz) -> Option<(String, bool)> {
    if k.len() == 0 {
        return None;
    }
    if let Some(g) = govde(k, 0) {
        return Some((g.metin, g.acik));
    }
    let n = k.len();
    let son = match k.s.last().map(String::as_str) {
        Some("dedim" | "diyecektim" | "yazacaktin" | "olacak" | "olacakti") => 1,
        Some("istedim") if n > 1 && k.s[n - 2] == "demek" => 2,
        _ => 0,
    };
    let y = k.ara(0, n - son).trim_matches(|c: char| c.is_whitespace() || ",\"“”".contains(c));
    let y = if son > 0 { y } else { y.trim_end_matches('.') };
    y.chars().any(char::is_alphanumeric).then(|| (y.to_string(), false))
}

/// Sozun tamami "Mehmet'e", "Ayşe Yılmaz'a", "anneme" gibi bir alici mi? `true`: eki de kesin.
fn tek_alici(y: &Soz) -> Option<(String, bool)> {
    let n = y.len();
    let buyuk = || (0..n).all(|i| y.ham(i).starts_with(|c: char| c.is_uppercase()));
    let (ad, _) = alici(y, 0).filter(|(ad, j)| *j == n && (n <= 2 || buyuk() || numara(ad).is_some()))?;
    let kesin = kesmeli(y.ham(n - 1)).is_some() || numara(&ad).is_some() || ad == KENDIM || YAKINLAR.contains(&fold(&ad).as_str());
    (kesin || n == 1 || buyuk()).then_some((ad, kesin))
}

/// "Ahmet'e değil Mehmet'e yaz", "Mehmet'e yaz, Ahmet'e değil" -> "Mehmet'e yaz". Reddedilen yalniz eski kisi, eski
/// metin ya da baska bir alici olabilir: "yarın değil öbür gün" metnin parcasidir. `true`: reddedilen, eski kisidir.
fn degilsiz<'a>(ham: &'a str, is: &Is) -> (&'a str, bool) {
    let k = Soz::yeni(ham);
    let n = k.len();
    // "Ankara'ya değil İzmir'e gidiyorum" metindir: baska alici ancak geriye yalniz bir alici kaliyorsa reddedilmistir.
    let yalniz_kisi = |kalan: &str| fiilsiz(&Soz::yeni(kalan)).is_some_and(|(y, _)| tek_alici(&Soz::yeni(&y)).is_some());
    let eski = |a: usize, b: usize, kalan: &str| -> Option<bool> {
        let p = Soz::yeni(k.ara(a, b));
        let sade = |s: &str| super::sozcukler(s).join(" ");
        let soz = sade(k.ara(a, b));
        let yalin = alici(&p, 0).filter(|(_, j)| *j == p.len()).map(|(ad, _)| ad);
        if let Hedef::WhatsApp(ad) = &is.hedef {
            if soz == sade(ad) || yalin.as_ref().is_some_and(|y| sade(y) == sade(ad)) {
                return Some(true);
            }
        }
        (soz == sade(&is.metin) || yalin.is_some() && kesmeli(p.ham(p.len() - 1)).is_some() && yalniz_kisi(kalan)).then_some(false)
    };
    let temiz = |s: &'a str| s.trim_matches(|c: char| c.is_whitespace() || c == ',');
    for d in 1..n {
        if k.s[d] == "degil" {
            let kalan = temiz(k.ara(d + 1, n));
            if let Some(kisi) = eski(0, d, kalan) {
                return (kalan, kisi);
            }
        }
    }
    if n > 1 && k.s[n - 1] == "degil" {
        if let Some((b, kisi)) = (1..n - 1).find_map(|b| eski(b, n - 1, temiz(k.ara(0, b))).map(|kisi| (b, kisi))) {
            return (temiz(k.ara(0, b)), kisi);
        }
    }
    (ham, false)
}

#[cfg(test)]
mod testler {
    use super::*;

    fn is(ad: &str) -> Is {
        Is { hedef: Hedef::WhatsApp(ad.into()), metin: "yarın geliyorum".into(), gonder: true }
    }

    #[test]
    fn degil_sonrasi_basta_hayir_olmasa_da_cokmez() {
        for m in ["yarın geliyorum değil akşam ararım yaz", "akşam ararım, yarın geliyorum değil"] {
            assert!(!matches!(cevap(&is("Ahmet"), m), Cevap::Gonder), "{m}");
        }
    }

    #[test]
    fn bastaki_noktalama_hayiri_metne_katmaz() {
        for m in ["... hayır, akşam ararım yaz", ", hayır, akşam ararım yaz"] {
            assert_eq!(degisen(m).1, "akşam ararım", "{m}");
        }
    }

    #[test]
    fn metindeki_yer_adi_reddedilen_kisi_sanilmaz() {
        assert_eq!(degisen("hayır, Ankara'ya değil İzmir'e gidiyorum yaz").1, "Ankara'ya değil İzmir'e gidiyorum");
        assert_eq!(degisen("hayır, Zeynep'e değil Mehmet'e yaz").0, "Mehmet");
    }

    #[test]
    fn hem_guvene_hem_metne_bakilir() {
        assert!(emin_mi(Some(0.9), "yarın geliyorum") && emin_mi(Some(ESIK), "yarın geliyorum"));
        for g in [0.0, 0.2, ESIK - 0.01, f32::NAN] {
            assert!(!emin_mi(Some(g), "yarın geliyorum"), "{g}");
        }
        for g in [None, Some(0.99)] {
            assert!(emin_mi(g, "yarın geliyorum"));
            for m in ["altyazı m.k", "geliyorum geliyorum geliyorum", "yarın ktrsplm"] {
                assert!(!emin_mi(g, m), "{g:?} {m}");
            }
        }
    }

    #[test]
    fn guven_yalniz_kisi_ve_govdeden_alinir() {
        let duyma = |m: &str, zayif: &str| -> Vec<(String, f32)> {
            sade_sozler(m).into_iter().map(|w| if w == fold(zayif) { (w, 0.3) } else { (w, 0.9) }).collect()
        };
        for m in ["WhatsApp'ta Ahmet'e yarın geliyorum yaz", "whatsapp'ta ahmete yarın geliyorum yaz", "Ahmet'e WhatsApp'tan yarın geliyorum diye yaz"] {
            for w in ["whatsapp'ta", "whatsapp'tan", "yaz", "diye", ""] {
                assert_eq!(is_guveni(&duyma(m, w), &is("Ahmet")), 0.9, "{m} / {w}");
            }
            for w in ["yarın", "geliyorum"] {
                assert_eq!(is_guveni(&duyma(m, w), &is("Ahmet")), 0.3, "{m} / {w}");
            }
        }
        assert_eq!(is_guveni(&duyma("WhatsApp'ta Ahmet'e yarın geliyorum yaz", "ahmet'e"), &is("Ahmet")), 0.3);
        assert_eq!(is_guveni(&duyma("WhatsApp'ta kendime yarın geliyorum yaz", "kendime"), &is(KENDIM)), 0.3);
        // Kisi ya da govde bulunamazsa butun cumleye bakilir.
        assert_eq!(is_guveni(&duyma("WhatsApp'ta Ahmet'e yarın geliyorum yaz", "yaz"), &is("Mehmet")), 0.3);
        assert_eq!(is_guveni(&duyma("WhatsApp'ta Ahmet'e yarın gelirim yaz", "yaz"), &is("Ahmet")), 0.3);
    }

    #[test]
    fn duzgun_metin_bozuk_sayilmaz() {
        for m in [
            "yarın geliyorum", "Selam, nasılsın?", "geç kalacağım, 10 dk", "tmm slm nbr", "PDF'yi attım", "saat 5'te A kapısında", "TCDD treni kaçtı",
            "eveeeet hadi", "ha ha ha çok komik", "çok çok çok teşekkürler", "o da geliyor", "a4 kağıt al", "kontrplak ve MDF aldım", "2,5 m kablo lazım",
            "meeting saat üçte, zoom linki hazır", "SolidWorks'te sketch açtım", "WhatsApp'tan yaz", "sfenks gibi bakma", "Ayşe'yi al", "tamam tamam tamam",
            "maaile geliyoruz", "ekstra strateji", "şu işi bitirdim :)", "B planı", "",
        ] {
            assert!(!bozuk(m), "{m}");
        }
    }

    #[test]
    fn bozukluk_isareti_taninir() {
        for m in [
            "yarın \u{fffd}eliyorum", "[Müzik]", "♪ la la", "Altyazı M.K.", "İzlediğiniz için teşekkürler", "привет geliyorum", "你好",
            "yarın ktrsplm geliyorum", "ğeliyorum yarın", "geliyorum geliyorum geliyorum", "yarın gel yarın gel yarın gel", "bir k geliyorum",
            "vrgtşlk yap", "abone olmayı unutmayın",
        ] {
            assert!(bozuk(m), "{m}");
        }
    }

    #[test]
    fn soru_kisiyi_ve_metni_gosterir() {
        assert_eq!(soru(&is("Ahmet")), "Ahmet'e şunu yazıyorum: “yarın geliyorum”. Doğru mu?");
        for (ad, k) in [
            ("Ayşe", "Ayşe'ye"), ("Ali", "Ali'ye"), ("umut", "Umut'a"), ("Ahmet Yılmaz", "Ahmet Yılmaz'a"), ("annem", "Anneme"), ("ilker", "İlker'e"),
            ("kendim", "Kendine"), ("0555 111 22 33", "0555 111 22 33 numarasına"), ("Ekip 🚀", "“Ekip 🚀” kişisine"),
        ] {
            assert_eq!(kime(ad), k);
        }
    }

    #[test]
    fn istek_tek_basina_anlasilir() {
        for i in [is("Ahmet"), is(KENDIM), Is { hedef: Hedef::Uygulama("Claude"), metin: "merhaba".into(), gonder: true }] {
            assert!(istek(&i).contains(&format!("“{}” yazıp gönder", i.metin)) && !istek(&i).contains(": "));
        }
    }

    #[test]
    fn evet_ve_hayir() {
        for m in [
            "evet", "Evet.", "doğru", "Evet, gönder.", "tamam", "aynen öyle", "yaz", "öyle", "Doğru, öyle.", "doğru, lütfen", "evet lütfen", "tamam, yazıp gönder",
        ] {
            let m = m.replace("yazıp gönder", "yaz gönder");
            assert_eq!(cevap(&is("Ahmet"), &m), Cevap::Gonder, "{m}");
        }
        for m in [
            "hayır", "Hayır.", "yok", "vazgeç", "hayır, gönderme", "hayır doğru değil", "Yanlış.", "hayır iptal et", "gönderme", "hayır, selam yaz ama gönderme",
            "öyle değil", "doğru değil", "hayır öyle değil", "gerek yok", "hayır lütfen", "hayır, Ahmet'e değil", "hayır, Ahmet'e yazma",
        ] {
            assert_eq!(cevap(&is("Ahmet"), m), Cevap::Vazgec, "{m}");
        }
        for m in ["chrome'u aç", "evet ama önce müziği kapat", "saat kaç", "", "lütfen", "hayır, chrome'u aç", "hayır müziği durdur", "yarın geliyorum", "ışığı aç"] {
            assert_eq!(cevap(&is("Ahmet"), m), Cevap::Baska, "{m}");
        }
    }

    /// (kisi, metin, soru)
    fn degisen(m: &str) -> (String, String, Option<String>) {
        match cevap(&is("Ahmet"), m) {
            Cevap::Degisti { is: Is { hedef: Hedef::WhatsApp(ad), metin, gonder: true }, sor } => (ad, metin, sor),
            c => panic!("{m}: {c:?}"),
        }
    }

    #[test]
    fn hayirdan_sonraki_metin_degisir_ve_yeniden_sorulur() {
        for (m, metin) in [
            ("hayır, yarın gelemiyorum yaz", "yarın gelemiyorum"),
            ("Hayır şunu yaz: akşam ararım", "akşam ararım"),
            ("hayır, akşam ararım diye yaz", "akşam ararım"),
            ("yanlış, akşam ararım yazıp gönder", "akşam ararım"),
            ("hayır, akşam ararım dedim", "akşam ararım"),
            ("öyle değil akşam ararım demek istedim", "akşam ararım"),
            ("hayır, akşam ararım", "akşam ararım"),
            ("hayır, yarın değil öbür gün geliyorum yaz", "yarın değil öbür gün geliyorum"),
            ("hayır, yarın geliyorum değil akşam ararım yaz", "akşam ararım"),
            ("hayır, şunu yaz: Mehmet", "Mehmet"),
        ] {
            let soru = format!("Ahmet'e şunu yazıyorum: “{metin}”. Doğru mu?");
            assert_eq!(degisen(m), ("Ahmet".into(), metin.into(), Some(soru)), "{m}");
        }
    }

    #[test]
    fn kisi_mi_metin_mi_belirsizse_soru_ikisini_de_gosterir() {
        for m in ["hayır, Mehmet dedim", "hayır, Mehmete yaz", "hayır, Mehmet"] {
            let (ad, metin, sor) = degisen(m);
            let sor = sor.unwrap();
            assert_eq!((ad.as_str(), metin.as_str()), ("Mehmet", "yarın geliyorum"), "{m}");
            assert!(sor.starts_with("Mehmet'e şunu yazıyorum: “yarın geliyorum”. Doğru mu? Mesaj “Mehmet") && sor.contains("“hayır, şunu yaz: Mehmet"), "{sor}");
        }
        for (m, metin, ad) in [
            ("hayır, mehmete yaz", "mehmete", "Mehmet'e"),
            ("hayır, selam dedim", "selam", "Selam'a"),
            ("Hayır. Tamam yaz.", "Tamam", "Tamam'a"),
            ("hayır, Ankara'ya gidiyorum yaz", "Ankara'ya gidiyorum", "Ankara'ya"),
            ("hayır, Mehmet'e selam yaz", "Mehmet'e selam", "Mehmet'e"),
        ] {
            let soru = format!("Ahmet'e şunu yazıyorum: “{metin}”. Doğru mu? Kişiyi değiştirmek istediysen “hayır, {ad} yaz” de.");
            assert_eq!(degisen(m), ("Ahmet".into(), metin.into(), Some(soru)), "{m}");
        }
    }

    #[test]
    fn hayirdan_sonraki_kisi_degisir_ve_yeniden_sorulur() {
        for (m, ad) in [
            ("hayır, Mehmet'e yaz", "Mehmet"),
            ("Mehmet'e yaz", "Mehmet"),
            ("hayır anneme", "annem"),
            ("hayır, Ayşe Yılmaz'a gönder", "Ayşe Yılmaz"),
            ("hayır, Ahmet'e değil Mehmet'e yaz", "Mehmet"),
            ("Ahmet'e değil, Mehmet'e yaz", "Mehmet"),
            ("hayır, Ahmet değil Mehmet", "Mehmet"),
            ("hayır, ahmete değil mehmete yaz", "mehmet"),
            ("hayır, Mehmet'e yaz, Ahmet'e değil", "Mehmet"),
            ("hayır, Ahmet'e değil anneme yaz", "annem"),
        ] {
            let b = is(ad);
            let sor = Some(soru(&b));
            assert_eq!(cevap(&is("Ahmet"), m), Cevap::Degisti { is: b, sor }, "{m}");
        }
        // Yalniz bastan ve tam soylenen istek yeniden sorulmayabilir.
        let b = Is { metin: "selam".into(), ..is("Mehmet") };
        assert_eq!(cevap(&is("Ahmet"), "hayır, WhatsApp'ta Mehmet'e selam yaz"), Cevap::Degisti { is: b, sor: None });
    }

    #[test]
    fn uygulamada_kisi_aranmaz() {
        let i = Is { hedef: Hedef::Uygulama("Claude"), metin: "merhaba".into(), gonder: true };
        for (m, metin) in [("hayır, Mehmet dedim", "Mehmet"), ("hayır, merhaba değil selam yaz", "selam")] {
            let b = Is { metin: metin.into(), ..i.clone() };
            let sor = Some(soru(&b));
            assert_eq!(cevap(&i, m), Cevap::Degisti { is: b, sor }, "{m}");
        }
        assert_eq!(cevap(&i, "Mehmet'e yaz"), Cevap::Baska);
    }
}
