//! Hazir isler: herkesin sik istedigi, adimlari hep ayni olan isler modele gitmeden yapilir.
//! Cumle tam uymuyorsa `None` doner ve istek her zamanki gibi modele gider.
use guvenlik::fold;
use ortak::{Mode, StopToken};
use std::path::PathBuf;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Dokunma {
    Sekme,
    Ac,
    /// Yalniz secmek ya da tiklamak istendi.
    Tikla,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Is {
    /// Ilk video acilir.
    YoutubeOynat(String),
    YoutubeAra(String),
    SpotifyCal(String),
    GoogleAra(String),
    VikipediAc(String),
    /// Windows ayar sayfasi ve gosterilen adi.
    Ayar(&'static str, &'static str),
    /// `araclar`in bildigi klasor adi.
    KlasorAc(&'static str),
    KlasorYeni(&'static str, String),
    Hesap(String, f64),
    HesapMakinesi { tuslar: String, islem: String, sonuc: f64 },
    Cozunurluk,
    /// Ondeki pencere; `false` tam ekrandan cikar.
    TamEkran(bool),
    /// Ondeki pencerede adi tam yazan oge.
    Dokun(String, Dokunma),
    /// Ondeki YouTube videosuna tek tus ve soylenecek cumle.
    VideoTusu(&'static str, &'static str),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Son {
    Bitti(String),
    /// Istek modele kalir; modele verilecek bilgi.
    Modele(String),
}

struct Soz<'a> {
    ham: &'a str,
    sade: String,
}

fn kenar(c: char) -> bool {
    ".,!?:;…\"“”'’‘".contains(c)
}

fn ayir(metin: &str) -> Vec<Soz<'_>> {
    metin
        .split_whitespace()
        .map(|w| Soz { ham: w.trim_matches(kenar), sade: fold(w).replace(['’', '‘', '`', '´'], "'").trim_matches(kenar).to_string() })
        .filter(|s| !s.sade.is_empty())
        .collect()
}

fn ham(v: &[Soz]) -> String {
    v.iter().map(|s| s.ham).collect::<Vec<_>>().join(" ")
}

const BULUNMA: &[&str] = &["da", "de", "ta", "te", "dan", "den", "tan", "ten"];

/// `v` basinda "youtube'da", "youtubeda" ya da "youtube da" varsa kapladigi sozcuk sayisi.
fn yerde(v: &[Soz], adlar: &[&str]) -> Option<usize> {
    let ilk = &v.first()?.sade;
    adlar.iter().find_map(|a| {
        let ek = ilk.strip_prefix(a)?;
        if ek.is_empty() {
            return v.get(1).filter(|s| BULUNMA.contains(&s.sade.as_str())).map(|_| 2);
        }
        BULUNMA.contains(&ek.trim_start_matches('\'')).then_some(1)
    })
}

const AC: &[&str] = &["ac", "acsana", "acar misin", "acabilir misin", "oynat", "oynatsana", "oynatir misin", "cal", "calsana", "calar misin", "izlet"];
const ARA: &[&str] = &["ara", "arat", "arasana", "arar misin", "aratir misin", "arama yap"];

/// Cumlenin sonundaki fiili ayirir; olumsuz ve baska fiiller `None`.
fn fiil<'a, 'b>(v: &'a [Soz<'b>], fiiller: &[&str]) -> Option<&'a [Soz<'b>]> {
    (1..=2).rev().find_map(|n| {
        let i = v.len().checked_sub(n)?;
        let son = v[i..].iter().map(|s| s.sade.as_str()).collect::<Vec<_>>().join(" ");
        fiiller.contains(&son.as_str()).then_some(&v[..i])
    })
}

/// Baska is, soru ya da arayuz istegi gibi duran sorgu hazir is sayilmaz.
fn sorgu(v: &[Soz], arayuz: bool) -> Option<String> {
    const BAGLAC: &[&str] = &[
        "sonra", "ardindan", "acip", "arayip", "bulup", "girip", "yazip", "tiklayip", "secip", "kapat", "gonder", "indir", "kaydet",
        "nasil", "neden", "nicin", "eger", "bana", "bunu", "sunu", "onu", "buradaki", "ekrandaki", "sekmede", "sekme", "gizli",
        "bu", "su", "drive'da", "drive'dan", "haritalar'da", "haritalarda", "gmail'de",
    ];
    const ARAYUZ: &[&str] = &[
        "oturum", "oturumu", "hesap", "hesabi", "hesabimi", "hesabim", "bildirim", "bildirimler", "bildirimleri", "altyazi", "altyaziyi", "ses",
        "sesi", "sesini", "ekran", "ekrani", "gecmis", "gecmisi", "gecmisimi", "izledigim", "izledigimi", "abone", "abonelikler", "aboneliklerimi",
        "abonelikleri", "olduklarimi", "begendigim", "begendiklerimi", "listemi", "listelerimi", "listesi", "listesini", "kanalimi", "kanalini",
        "ayarlar", "ayarlari", "ayarlarini", "yorumlari", "aciklamayi", "acik", "olan", "son", "ilk", "ikinci", "ucuncu", "siradaki", "sonraki",
        "onceki", "videoyu", "sarkiyi", "muzigi", "videosunu", "bir", "sey", "seyler", "reklami", "canli", "yayini",
        "moda", "modu", "modunu", "tam", "indirdigim", "kaydettigim", "otomatik", "oynatmayi", "tarayici", "harita", "haritayi", "haritalar", "haritalari", "takvim", "takvimi", "drive", "drive'i",
        "ceviri", "ceviriyi", "belgeler", "fotograflar", "fotograflari", "hizi", "hizini", "kalite", "kaliteyi", "kalitesini", "anasayfayi", "anasayfa",
    ];
    if v.is_empty() || v.len() > 12 {
        return None;
    }
    let kotu = v.iter().any(|s| {
        let s = s.sade.as_str();
        BAGLAC.contains(&s) || s.contains('/') || s.contains('\\')
    });
    // Arayuz sozcugu sorgunun icinde gecebilir ("tam ekran" degil "ekran kartı incelemesi"); acma isteginde hic gecmesin.
    let arayuzlu = arayuz && v.iter().any(|s| ARAYUZ.contains(&s.sade.as_str()));
    // "lofi aç, Spotify aç": iki is.
    let ikili = v.iter().any(|s| AC.contains(&s.sade.as_str()) || ARA.contains(&s.sade.as_str()));
    let genel = v.iter().all(|s| ["muzik", "sarki", "video", "film"].contains(&s.sade.as_str()));
    (!kotu && !genel && !arayuzlu && !ikili).then(|| ham(v)).filter(|s| !s.is_empty())
}

/// "Ankara'yı" -> "Ankara"; yalniz tek sozcukte ve kesmeliyse.
fn eksiz(s: String) -> String {
    if s.contains(' ') {
        return s;
    }
    match s.rsplit_once(['\'', '’', '‘']) {
        Some((k, e)) if !k.is_empty() && ["i", "u", "yi", "yu", "ni", "nu"].contains(&fold(e).as_str()) => k.to_string(),
        _ => s,
    }
}

pub fn coz(metin: &str) -> Option<Is> {
    let metin = metin.trim();
    if metin.starts_with('/') || metin.contains(['\n', '\r']) || metin.chars().count() > 160 {
        return None;
    }
    let v = ayir(metin);
    let bas = v.iter().take_while(|s| ["lutfen", "hadi", "bi", "bana", "ajan", "kanka", "simdi", "hemen", "hey"].contains(&s.sade.as_str())).count();
    let mut v = &v[bas..];
    while v.last().is_some_and(|s| s.sade == "lutfen") {
        v = &v[..v.len() - 1];
    }
    if v.len() < 2 {
        return None;
    }
    youtube(v)
        .or_else(|| spotify(v))
        .or_else(|| arama(v))
        .or_else(|| vikipedi(v))
        .or_else(|| ayar(v))
        .or_else(|| klasor(v))
        .or_else(|| hesap(v))
        .or_else(|| cozunurluk(v))
        .or_else(|| tam_ekran_sozu(v).map(Is::TamEkran))
        .or_else(|| video_tusu(v))
}

const YOUTUBE: &[&str] = &["youtube", "yutub", "yutup"];

fn youtube(v: &[Soz]) -> Option<Is> {
    if let Some(n) = yerde(v, YOUTUBE) {
        let v = &v[n..];
        if let Some(q) = fiil(v, ARA) {
            return sorgu(q, false).map(Is::YoutubeAra);
        }
        return fiil(v, AC).and_then(|q| sorgu(q, true)).map(Is::YoutubeOynat);
    }
    // "lofi girl aç youtube'da"
    for n in 1..=2 {
        let Some(i) = v.len().checked_sub(n).filter(|i| *i > 0) else { continue };
        if yerde(&v[i..], YOUTUBE) == Some(n) {
            return fiil(&v[..i], AC).and_then(|q| sorgu(q, true)).map(Is::YoutubeOynat);
        }
    }
    // "YouTube'u açıp lofi ara ve ilk videoyu oynat"
    let s: Vec<&str> = v.iter().map(|x| x.sade.as_str()).collect();
    let acik = YOUTUBE.iter().any(|y| s[0].strip_prefix(y).is_some_and(|e| ["", "'u", "u", "'yi", "'i"].contains(&e))) && s[1] == "acip";
    if !acik {
        return None;
    }
    let kalan = &v[2..];
    let k = &s[2..];
    let ara = k.iter().position(|w| ["ara", "arat", "arayip", "aratip"].contains(w))?;
    let q = sorgu(kalan.get(..ara)?, false)?;
    match k.get(ara + 1..)? {
        [] => Some(Is::YoutubeAra(q)),
        [son @ ..] => {
            let son = son.strip_prefix(&["ve"]).unwrap_or(son);
            matches!(son, ["ilk", "videoyu" | "cikani" | "sonucu", "ac" | "oynat" | "baslat"]).then_some(Is::YoutubeOynat(q))
        }
    }
}

const SPOTIFY: &[&str] = &["spotify", "spotifay"];
const CAL: &[&str] = &["ac", "acsana", "acar misin", "acabilir misin", "oynat", "oynatsana", "cal", "calsana", "calar misin", "calabilir misin", "dinlet"];

/// "Spotify'da Tarkan çal", "lofi çal Spotify'dan", "Spotify'ı açıp lofi çal"
fn spotify(v: &[Soz]) -> Option<Is> {
    let ara = |v: &[Soz]| fiil(v, CAL).and_then(|q| sorgu(q, true)).map(eksiz_muzik).filter(|q| !q.is_empty()).map(Is::SpotifyCal);
    if let Some(n) = yerde(v, SPOTIFY) {
        return ara(&v[n..]);
    }
    for n in 1..=2 {
        let Some(i) = v.len().checked_sub(n).filter(|i| *i > 0) else { continue };
        if yerde(&v[i..], SPOTIFY) == Some(n) {
            return ara(&v[..i]);
        }
    }
    let ilk = &v.first()?.sade;
    let acik = SPOTIFY.iter().any(|y| ilk.strip_prefix(y).is_some_and(|e| ["", "'i", "i", "'yi", "yi"].contains(&e)));
    match v.get(1)?.sade.as_str() {
        "acip" if acik => ara(&v[2..]),
        "ac" if acik && v.get(2)?.sade == "ve" => ara(&v[3..]),
        _ => None,
    }
}

/// "Duman şarkısını" -> "Duman": Spotify aramasinda tur sozu gurultudur.
fn eksiz_muzik(q: String) -> String {
    let son = q.rsplit(' ').next().unwrap_or_default();
    let tur = ["sarkisini", "sarkilarini", "muzigini", "albumunu", "listesini"].contains(&fold(son).as_str());
    if tur { q[..q.len() - son.len()].trim().to_string() } else { q }
}

/// Sonuclardaki ilk calinabilir satir: (ad, calma dugmesinin no'su); dugme "Duraklat" ise zaten caliyordur (None).
/// Kitaplikta da "Çal: …" vardir; yalniz sonuclarda "diğer seçenekler" bulunur.
fn spotify_satiri(o: &[ortak::Element]) -> Option<(String, Option<u32>)> {
    let mut satir: Vec<(i32, &str)> = o.iter().filter_map(|x| {
        let ad = x.name.strip_suffix(" için diğer seçenekler").or_else(|| x.name.strip_prefix("More options for "))?;
        Some((orta(x.rect), ad))
    }).collect();
    satir.sort();
    satir.into_iter().find_map(|(y, ad)| {
        let dugme = |adlar: [&str; 2]| o.iter().find(|x| {
            let n = adlar.iter().find_map(|a| x.name.strip_prefix(a)).map(|n| n.trim_start_matches(':').trim());
            // Ayni adli hucre de vardir; ona basmak calmaz.
            x.role == "button" && (orta(x.rect) - y).abs() < 25 && n.is_some_and(|n| n.is_empty() || n == ad)
        });
        if dugme(["Duraklat", "Pause"]).is_some() {
            return Some((ad.to_string(), None));
        }
        dugme(["Çal", "Play"]).map(|d| (ad.to_string(), Some(d.no)))
    })
}

fn orta(r: ortak::Rect) -> i32 {
    r.y + r.h / 2
}

fn arama(v: &[Soz]) -> Option<Is> {
    const GOOGLE: &[&str] = &["google", "internet"];
    let ic = fiil(v, ARA)?;
    let q = match yerde(ic, GOOGLE) {
        // "internetten annemi ara" telefon istegi olabilir.
        Some(n) if ic[..n].iter().map(|s| s.sade.as_str()).collect::<String>().replace('\'', "") == "internetten" => return None,
        Some(n) => &ic[n..],
        // "hava durumunu Google'da ara"
        None => {
            let i = (1..=2).filter_map(|n| ic.len().checked_sub(n).filter(|i| yerde(&ic[*i..], GOOGLE) == Some(n))).next()?;
            &ic[..i]
        }
    };
    sorgu(q, false).map(eksiz).map(Is::GoogleAra)
}

fn vikipedi(v: &[Soz]) -> Option<Is> {
    let n = yerde(v, &["vikipedi", "vikipedia", "wikipedia", "vikipediya"])?;
    let q = fiil(&v[n..], &["ac", "acsana", "acar misin", "ara", "arat", "bul", "goster"])?;
    let q = match q.last().map(|s| s.sade.as_str()) {
        Some("maddesini" | "sayfasini") if q.len() > 1 && !["ingilizce", "turkce", "almanca", "ana"].contains(&q[0].sade.as_str()) => &q[..q.len() - 1],
        Some("maddesini" | "sayfasini") => return None,
        _ => q,
    };
    sorgu(q, true).map(eksiz).map(Is::VikipediAc)
}

const AYARLAR: &[(&[&str], &str, &str)] = &[
    (&["bluetooth", "blutut"], "ms-settings:bluetooth", "Bluetooth ayarları"),
    (&["wifi", "wi-fi", "kablosuz"], "ms-settings:network-wifi", "Wi-Fi ayarları"),
    (&["ag", "internet"], "ms-settings:network-status", "Ağ ayarları"),
    (&["ses"], "ms-settings:sound", "Ses ayarları"),
    (&["ekran", "goruntu"], "ms-settings:display", "Ekran ayarları"),
    (&["gece isigi"], "ms-settings:nightlight", "Gece ışığı ayarları"),
    (&["bildirim"], "ms-settings:notifications", "Bildirim ayarları"),
    (&["pil", "guc"], "ms-settings:powersleep", "Güç ayarları"),
    (&["yazici"], "ms-settings:printers", "Yazıcı ayarları"),
    (&["fare", "mouse"], "ms-settings:mousetouchpad", "Fare ayarları"),
    (&["klavye"], "ms-settings:easeofaccess-keyboard", "Klavye ayarları"),
    (&["depolama"], "ms-settings:storagesense", "Depolama ayarları"),
    (&["uygulama"], "ms-settings:appsfeatures", "Uygulama ayarları"),
    (&["windows guncelleme", "guncelleme"], "ms-settings:windowsupdate", "Windows güncelleme"),
    (&["varsayilan uygulama"], "ms-settings:defaultapps", "Varsayılan uygulamalar"),
    (&["duvar kagidi", "arka plan"], "ms-settings:personalization-background", "Arka plan ayarları"),
    (&["mikrofon"], "ms-settings:privacy-microphone", "Mikrofon izinleri"),
    (&["saat", "tarih", "tarih ve saat"], "ms-settings:dateandtime", "Tarih ve saat ayarları"),
    (&["dil"], "ms-settings:regionlanguage", "Dil ayarları"),
    (&["windows", "bilgisayar"], "ms-settings:", "Windows ayarları"),
];

fn ayar(v: &[Soz]) -> Option<Is> {
    let v = fiil(v, &["ac", "acsana", "acar misin", "goster", "gir"]).unwrap_or(v);
    let (son, bas) = v.split_last()?;
    let ad = bas.iter().map(|s| s.sade.as_str()).collect::<Vec<_>>().join(" ");
    let ad = match son.sade.as_str() {
        "ayarlari" | "ayarlarini" | "ayarlarina" | "ayari" | "ayarini" => ad,
        "uygulamalar" | "uygulamalari" if ad == "varsayilan" => "varsayilan uygulama".into(),
        _ => return None,
    };
    let ad = ad.strip_prefix("windows ").filter(|k| *k != "guncelleme").unwrap_or(&ad);
    AYARLAR.iter().find(|(a, ..)| a.contains(&ad)).map(|(_, u, g)| Is::Ayar(u, g))
}

/// Klasor adi ve ekleri: ("indirilenler", kalan ek)
fn yer(s: &str) -> Option<(&'static str, &str)> {
    const YER: &[(&str, &str)] = &[
        ("indirilenler", "indirilenler"), ("masaustu", "masaustu"), ("belgelerim", "belgeler"), ("belgeler", "belgeler"),
        ("resimlerim", "resimler"), ("resimler", "resimler"), ("videolarim", "videolar"), ("videolar", "videolar"),
        ("muziklerim", "muzikler"), ("muzikler", "muzikler"),
    ];
    YER.iter().find_map(|(a, k)| s.strip_prefix(a).map(|e| (*k, e.trim_start_matches('\''))))
}

fn klasor(v: &[Soz]) -> Option<Is> {
    let (k, ek) = yer(&v[0].sade)?;
    let acik = fiil(v, &["ac", "acsana", "acar misin", "olustur", "olusturur musun", "yap"])?;
    let olusturur = !v.last().is_some_and(|s| s.sade == "yap") || acik.len() > 2;
    let s: Vec<&str> = acik.iter().map(|x| x.sade.as_str()).collect();
    match s[1..] {
        [] if matches!(ek, "" | "i" | "ni") && k != "masaustu" => return ac_mi(v).then_some(Is::KlasorAc(k)),
        ["klasorunu"] if ek.is_empty() => return ac_mi(v).then_some(Is::KlasorAc(k)),
        _ => {}
    }
    if !olusturur || !["e", "a", "ne", "nde", "de", "da", "n", "na"].contains(&ek) {
        return None;
    }
    // "<ad> diye|adinda|adli|isimli [bir|yeni] klasor"
    let ic = &acik[1..];
    // "Masaüstüne Ödev klasörü oluştur"
    if s.last() == Some(&"klasoru") && v.last().is_some_and(|x| x.sade == "olustur") && ic.len() > 1 {
        let ad = ham(&ic[..ic.len() - 1]);
        let sade = !ic.iter().any(|x| ["diye", "adinda", "adli", "isimli", "isminde", "bir", "yeni", "dosya"].contains(&x.sade.as_str()));
        return (sade && !icice(&ad) && klasor_adi(&ad)).then_some(Is::KlasorYeni(k, ad));
    }
    let i = ic.iter().position(|x| ["diye", "adinda", "adli", "isimli", "isminde"].contains(&x.sade.as_str()))?;
    let kalan: Vec<&str> = ic[i + 1..].iter().map(|x| x.sade.as_str()).filter(|x| !["bir", "yeni", "bi", "dosya"].contains(x)).collect();
    // "Ödev adlı klasörü aç" var olani acmaktir.
    let yeni = kalan[..] == ["klasor"] || kalan[..] == ["klasoru"] && (!ac_mi(v) || s[i + 1..].contains(&"dosya"));
    if !yeni {
        return None;
    }
    let ad = ham(&ic[..i]);
    (!icice(&ad) && klasor_adi(&ad)).then_some(Is::KlasorYeni(k, ad))
}

/// "Ödev klasörünün içine Rapor": baska bir klasorun ici istenmis.
fn icice(ad: &str) -> bool {
    fold(ad).split(' ').any(|w| w.starts_with("klasor") || w.starts_with("icin"))
}

fn ac_mi(v: &[Soz]) -> bool {
    fiil(v, &["ac", "acsana", "acar misin"]).is_some()
}

fn klasor_adi(ad: &str) -> bool {
    let kok = fold(ad.split('.').next().unwrap_or_default());
    let ayrilmis = ["con", "prn", "aux", "nul"].contains(&kok.as_str())
        || (kok.len() == 4 && (kok.starts_with("com") || kok.starts_with("lpt")) && kok.ends_with(|c: char| c.is_ascii_digit()));
    !ad.is_empty()
        && ad.chars().count() <= 100
        && !ad.contains(|c: char| c.is_control() || "\\/:*?\"<>|".contains(c))
        && !ad.ends_with(['.', ' '])
        && !ayrilmis
}

/// Sayi ve islemler; baska her sozcukte `None`. (gosterim, tuslar, sonuc)
fn islem(v: &[Soz]) -> Option<(String, String, f64)> {
    let mut sayilar: Vec<(f64, String)> = vec![];
    let mut isler: Vec<char> = vec![];
    for s in v {
        // "100-45" cikarma; "2026-12-23" tarih olabilir.
        let tire = s.sade.matches('-').count();
        if tire > 1 {
            return None;
        }
        let ayrik = s.sade.replace('-', " - ").replace('*', " * ").replace('×', " * ").replace('+', " + ").replace('/', " / ").replace('÷', " / ");
        for w in ayrik.split(' ').filter(|w| !w.is_empty()) {
            let is = match w {
                "carpi" | "kere" | "x" | "*" => Some('*'),
                "bolu" | "/" => Some('/'),
                "arti" | "+" => Some('+'),
                "eksi" | "-" => Some('-'),
                _ => None,
            };
            match is {
                Some(c) if isler.len() + 1 == sayilar.len() => isler.push(c),
                None if isler.len() == sayilar.len() => {
                    let n = w.replace(',', ".");
                    // "1.250" bin mi, ondalik mi belli degil.
                    let belirsiz = w.split_once('.').is_some_and(|(_, k)| k.len() == 3);
                    let sayi = n.bytes().all(|b| b.is_ascii_digit() || b == b'.') && n.len() <= 15 && !belirsiz;
                    sayilar.push((n.parse().ok().filter(|_| sayi)?, w.replace('.', ",")));
                }
                _ => return None,
            }
        }
    }
    if isler.is_empty() || sayilar.len() != isler.len() + 1 {
        return None;
    }
    let (mut goster, mut tus) = (sayilar[0].1.clone(), sayilar[0].1.clone());
    let mut toplam = vec![sayilar[0].0];
    for (c, (n, w)) in isler.iter().zip(&sayilar[1..]) {
        let im = match c { '*' => '×', '/' => '÷', '-' => '−', c => *c };
        goster += &format!(" {im} {w}");
        tus += &format!("{c}{w}");
        match c {
            '*' => *toplam.last_mut()? *= n,
            '/' if *n == 0.0 => return None,
            '/' => *toplam.last_mut()? /= n,
            '-' => toplam.push(-n),
            _ => toplam.push(*n),
        }
    }
    let t: f64 = toplam.iter().sum();
    t.is_finite().then_some((goster, tus, t))
}

fn hesap(v: &[Soz]) -> Option<Is> {
    let s: Vec<&str> = v.iter().map(|x| x.sade.as_str()).collect();
    if s[0] == "hesap" && s[1].starts_with("makinesi") {
        let n = match s[1] {
            "makinesinde" => 2,
            "makinesini" | "makinesi" if s.get(2) == Some(&"acip") => 3,
            _ => return None,
        };
        let ic = fiil(v.get(n..)?, &["yap", "yaz", "hesapla", "yapsana", "hesaplar misin"])?;
        let (islem, tuslar, sonuc) = islem(ic)?;
        // Standart hesap makinesi islem onceligi bilmez.
        let sade = tuslar.chars().filter(|c| "*/+-".contains(*c)).count() == 1;
        // Motor bir partide en cok 20 adim alir.
        return (sade && tuslar.len() <= 18).then(|| Is::HesapMakinesi { tuslar: tuslar + "=", islem, sonuc });
    }
    let son = ["kac", "kac eder", "kac yapar", "ne eder", "hesapla", "kactir"];
    let ic = fiil(v, &son)?;
    // "200'un yuzde 15'i"
    let oran = match ic {
        [a, y, b] if y.sade == "yuzde" => Some((a, b.sade.as_str())),
        [a, b] => b.sade.strip_prefix('%').map(|b| (a, b)),
        _ => None,
    };
    if let Some((a, b)) = oran {
        {
            let sayi = |x: &str| {
                let x = x.split('\'').next()?;
                let belirsiz = x.split_once('.').is_some_and(|(_, k)| k.len() == 3);
                let rakam = x.len() <= 15 && x.bytes().all(|b| b.is_ascii_digit() || b == b'.' || b == b',');
                x.replace(',', ".").parse::<f64>().ok().filter(|_| rakam && !belirsiz)
            };
            let (n, o) = (sayi(&a.sade)?, sayi(b)?);
            return Some(Is::Hesap(format!("{} × %{}", yaz(n), yaz(o)), n * o / 100.0));
        }
    }
    islem(ic).map(|(g, _, t)| Is::Hesap(g, t))
}

fn cozunurluk(v: &[Soz]) -> Option<Is> {
    let s = v.iter().map(|x| x.sade.as_str()).collect::<Vec<_>>().join(" ");
    let k = s.strip_prefix("ekran cozunurlugu").or_else(|| s.strip_prefix("ekranimin cozunurlugu"))?;
    matches!(k.trim_start(), "m kac" | "m ne" | "m nedir" | "kac" | "nedir" | "ne").then_some(Is::Cozunurluk)
}

/// En cok 6 ondalik, virgullu.
/// Yalin "büyüt" ve "YouTube'da tam ekran aç" belirsizdir; onlar modele kalir.
fn tam_ekran_sozu(v: &[Soz]) -> Option<bool> {
    const AC: &[&str] = &[
        "tam ekran yap", "tam ekran yapsana", "tam ekran yapar misin", "tam ekran yapabilir misin", "tam ekran ac", "tam ekran acsana",
        "tam ekran acar misin", "tam ekrana al", "tam ekrana alsana", "tam ekrana alir misin", "tam ekrana gec", "tam ekrana gecer misin",
        "ekranda buyut", "ekranda buyutsene", "ekranda buyutur musun",
    ];
    const CIK: &[&str] = &[
        "tam ekrandan cik", "tam ekrandan ciksana", "tam ekrandan cikar misin", "tam ekrandan cikar", "tam ekrani kapat", "tam ekrani kapatsana",
        "tam ekrani kapatir misin",
    ];
    let s: Vec<&str> = v.iter().map(|x| x.sade.as_str()).collect();
    let s = s.strip_prefix(&["bu"]).unwrap_or(&s);
    let video = matches!(s.first(), Some(&("videoyu" | "filmi" | "diziyi")));
    if !video && s.len() != v.len() {
        return None;
    }
    let is = s[usize::from(video)..].join(" ");
    match is.as_str() {
        "buyut" | "buyutsene" | "buyutur musun" if video => Some(true),
        k if AC.contains(&k) => Some(true),
        k if CIK.contains(&k) => Some(false),
        _ => None,
    }
}

/// Yalniz ondeki YouTube videosunda yapilir; baska sayfada istek modele kalir.
fn video_tusu(v: &[Soz]) -> Option<Is> {
    let s: Vec<&str> = v.iter().map(|x| x.sade.as_str()).collect();
    let (tus, soz) = match s.join(" ").as_str() {
        "10 saniye ileri sar" | "on saniye ileri sar" | "videoyu ileri sar" | "videoyu 10 saniye ileri sar" | "videoyu on saniye ileri sar" => ("l", "10 saniye ileri sarma tuşuna bastım."),
        "10 saniye geri sar" | "on saniye geri sar" | "videoyu geri sar" | "videoyu 10 saniye geri sar" | "videoyu on saniye geri sar" => ("j", "10 saniye geri sarma tuşuna bastım."),
        "sonraki video" | "sonraki videoya gec" | "sonraki videoyu ac" => ("shift+n", "Sonraki video tuşuna bastım."),
        _ => return None,
    };
    Some(Is::VideoTusu(tus, soz))
}

fn video_tusla(e: &motor::Engine, stop: &StopToken, tus: &str, soz: &str) -> ortak::Result<Son> {
    use ortak::{Action, Error};
    let modele = || Ok(Son::Modele(String::new()));
    crate::mesaj::iptalli(stop, |c| {
        let Ok(o) = e.observe(&motor::ObserveOptions { image: false, ..Default::default() }) else { return modele() };
        let Some(w) = &o.window else { return modele() };
        // Tam ekranda adres gorunmez; baslik yeter.
        let video = match adres_cubugu(&o.elements) {
            Some(a) => youtube_videosu(a),
            None => fold(&w.title).contains("youtube") && video_sayfasi(&w.exe, &w.title, None),
        };
        let uygun = tarayici_mi(&w.exe) && video && !o.elements.is_empty() && !o.elements.iter().any(yazi_alani);
        if !uygun {
            return modele();
        }
        match crate::mesaj::eyle(e, Some(o.id), vec![Action::Key { combo: tus.into() }], c) {
            Err(Error::Stale(_) | Error::NotFound(_) | Error::Unsupported(_)) => modele(),
            r => r.map(|_| Son::Bitti(soz.into())),
        }
    })
}

/// Baska sitenin adresinde parametre olarak gecen YouTube adresi sayilmaz.
fn youtube_videosu(adres: &str) -> bool {
    let a = adres.to_ascii_lowercase();
    a.split_once("://").map_or(a.as_str(), |(_, k)| k).trim_start_matches("www.").starts_with("youtube.com/watch")
}

fn yaz(n: f64) -> String {
    let s = format!("{n:.6}");
    let s = s.trim_end_matches('0').trim_end_matches('.').replace('.', ",");
    if s == "-0" { "0".into() } else { s }
}

fn kodla(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' => char::from(b).to_string(),
            b' ' => "+".into(),
            b => format!("%{b:02X}"),
        })
        .collect()
}

/// Arama sayfasindaki ilk gercek video (reklam ve kisa video degil).
fn ilk_video(sayfa: &str) -> Option<(String, Option<String>)> {
    let kalan = sayfa.split_once("\"videoRenderer\":{\"videoId\":\"")?.1;
    let id = kalan.get(..11).filter(|i| i.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'))?;
    if kalan.as_bytes().get(11) != Some(&b'"') {
        return None;
    }
    // Ad yalniz gosterilir; sonraki videonun adi alinmasin.
    let kendi = kalan.split("\"videoRenderer\":").next().unwrap_or_default();
    let ad = kendi.split_once("\"title\":{\"runs\":[{\"text\":").and_then(|(_, k)| {
        serde_json::Deserializer::from_str(k).into_iter::<String>().next()?.ok()
    });
    Some((id.to_string(), ad.map(|a| a.chars().filter(|c| !c.is_control()).take(80).collect())))
}

pub fn yap(e: &motor::Engine, stop: &StopToken, is: &Is, durum: &dyn Fn(&str)) -> Result<Son, String> {
    use crate::aninda::adres_ac;
    let dur = || stop.check().map_err(|x| x.to_string());
    // Bunlar motorun kapisindan gecmeden adres acar ya da klasor kurar.
    let motorsuz = !matches!(is, Is::Hesap(..) | Is::Cozunurluk | Is::VideoTusu(..) | Is::Dokun(..) | Is::TamEkran(..));
    if motorsuz && (e.mode() != ortak::Mode::Drive || e.status().only_app.is_some()) {
        return Err("Bu modda ya da tek uygulamayla sınırlıyken bunu yapamam.".into());
    }
    Ok(Son::Bitti(match is {
        Is::VideoTusu(tus, soz) => return video_tusla(e, stop, tus, soz).map_err(|x| x.to_string()),
        Is::Dokun(ad, tur) => return dokun(e, stop, ad, *tur).map_err(|x| x.to_string()),
        Is::TamEkran(ac) => return tam_ekran(e, stop, *ac).map_err(|x| x.to_string()),
        Is::YoutubeOynat(q) => {
            durum(&format!("YouTube'da “{q}” aranıyor…"));
            let ara = format!("https://www.youtube.com/results?search_query={}", kodla(q));
            // `sp`: yalniz videolar.
            let sayfa = crate::winhttp::get_text(&format!("{ara}&sp=EgIQAQ%253D%253D"), TARAYICI, Duration::from_secs(4));
            dur()?;
            match sayfa.ok().as_deref().and_then(ilk_video) {
                Some((id, ad)) => {
                    adres_ac(&format!("https://www.youtube.com/watch?v={id}"));
                    format!("YouTube'da açılıyor: {}.", ad.as_deref().unwrap_or(q))
                }
                None => {
                    adres_ac(&ara);
                    format!("İlk videoyu bulamadım, “{q}” arama sonuçlarını açtım.")
                }
            }
        }
        Is::SpotifyCal(q) => {
            durum(&format!("Spotify'da “{q}” aranıyor…"));
            spotify_cal(e, stop, q).map_err(|x| format!("Spotify'da çalamadım: {x}"))?
        }
        Is::YoutubeAra(q) => {
            adres_ac(&format!("https://www.youtube.com/results?search_query={}", kodla(q)));
            format!("YouTube'da “{q}” aranıyor.")
        }
        Is::GoogleAra(q) => {
            adres_ac(&format!("https://www.google.com/search?q={}", kodla(q)));
            format!("Google'da “{q}” aranıyor.")
        }
        Is::VikipediAc(q) => {
            adres_ac(&format!("https://tr.wikipedia.org/w/index.php?title=%C3%96zel:Ara&go=Git&search={}", kodla(q)));
            format!("Vikipedi'de “{q}” açılıyor.")
        }
        Is::Ayar(uri, ad) => {
            adres_ac(uri);
            format!("{ad} açılıyor.")
        }
        Is::KlasorAc(k) => {
            let yol = klasor_yolu(k)?;
            adres_ac(&yol.to_string_lossy());
            format!("Açılıyor: {}", yol.display())
        }
        Is::KlasorYeni(k, ad) => {
            let yol = klasor_yolu(k)?.join(ad);
            match std::fs::create_dir(&yol) {
                Ok(()) => format!("“{ad}” klasörü oluşturuldu: {}", yol.display()),
                Err(x) if x.kind() == std::io::ErrorKind::AlreadyExists => format!("“{ad}” zaten var: {}", yol.display()),
                Err(x) => return Err(format!("Klasör oluşturulamadı: {x}")),
            }
        }
        Is::Hesap(g, t) => format!("{g} = {}", yaz(*t)),
        Is::HesapMakinesi { tuslar, islem, sonuc } => {
            durum("Hesap Makinesi açılıyor…");
            hesap_makinesi(e, stop, tuslar).map_err(|x| x.to_string())?;
            format!("{islem} = {}", yaz(*sonuc))
        }
        Is::Cozunurluk => {
            let e = e.monitors().map_err(|x| x.to_string())?;
            let e: Vec<String> = e.iter().map(|m| format!("{} × {}", m.w, m.h)).collect();
            match e.as_slice() {
                [] => return Err("Ekran bilgisi okunamadı.".into()),
                [bir] => format!("Ekran çözünürlüğün {bir}."),
                cok => format!("Ekranların: {}.", cok.join(", ")),
            }
        }
    }))
}

/// Site, basliktaki adlari ve videonun acik oldugu yollar (bos: sayfadan anlasilmaz).
type VideoSitesi = (&'static [&'static str], &'static [&'static str], &'static [&'static str]);
const VIDEO: &[VideoSitesi] = &[
    (&["youtube.com"], &["youtube"], &["/watch", "/live/", "/embed/"]),
    (&["netflix.com"], &["netflix"], &["/watch"]),
    (&["primevideo.com"], &["prime video"], &[]),
    (&["amazon.com", "amazon.com.tr", "amazon.co.uk", "amazon.de"], &["prime video"], &["/gp/video", "/video"]),
    (&["disneyplus.com"], &["disney+", "disney plus"], &["/play", "/video", "/tr-tr/play", "/tr-tr/video"]),
    (&["twitch.tv"], &["twitch"], &[]),
    (&["blutv.com", "hbomax.com", "max.com"], &["blutv", "hbo max"], &[]),
    (&["exxen.com"], &["exxen"], &[]),
    (&["gain.tv"], &["gain", "gain tv"], &[]),
    (&["tabii.com", "trtizle.com"], &["tabii", "trt izle"], &[]),
    (&["udemy.com"], &["udemy"], &["/course"]),
];

/// Adres cubugu okunduysa o belirler; yoksa pencere basligi.
fn video_sayfasi(exe: &str, baslik: &str, adres: Option<&str>) -> bool {
    if let Some(a) = adres {
        let a = a.to_ascii_lowercase();
        let a = a.split_once("://").map_or(a.as_str(), |(_, k)| k);
        let (site, yol) = a.split_at(a.find(['/', '?', '#']).unwrap_or(a.len()));
        return VIDEO.iter().any(|(siteler, _, yollar)| {
            siteler.iter().any(|s| site == *s || site.strip_suffix(s).is_some_and(|b| b.ends_with('.')))
                && (yollar.is_empty() || yollar.iter().any(|y| yol.starts_with(y)))
        });
    }
    let b = fold(baslik).replace([':', '|', '–', '—'], " - ");
    let mut p: Vec<&str> = b.split(" - ").map(str::trim).filter(|s| !s.is_empty()).collect();
    if p.last().is_some_and(|s| ["chrome", "edge", "firefox", "opera", "brave", "vivaldi"].iter().any(|t| s.contains(t))) {
        p.pop();
    }
    let ad_mi = |s: &str, ad: &str| s == ad || s.strip_prefix(ad).is_some_and(|k| k.starts_with(" ve ") || k.starts_with(" and "));
    // Edge sonda profil adini da yazar. Prime Video adini basa yazar.
    let sondan = if exe == "msedge.exe" { 2 } else { 1 };
    p.iter().enumerate().any(|(i, s)| {
        VIDEO.iter().flat_map(|v| v.1).any(|ad| {
            let yerinde = i + sondan >= p.len() || *ad == "prime video" && i == 0;
            // "YouTube" tek basina ana sayfadir.
            yerinde && ad_mi(s, ad) && (*ad != "youtube" || i > 0)
        })
    })
}

pub(crate) fn tarayici_mi(exe: &str) -> bool {
    ["chrome.exe", "msedge.exe", "firefox.exe", "opera.exe", "brave.exe", "vivaldi.exe"].contains(&exe)
}

/// Sirayla denenecek tuslar; `None`: pencere taninmiyor.
fn tam_tuslari(ac: bool, exe: &str, baslik: &str, adres: Option<&str>) -> Option<&'static [&'static str]> {
    Some(match (exe, ac) {
        (x, true) if tarayici_mi(x) => if video_sayfasi(x, baslik, adres) { &["f"] } else { &["f11"] },
        // F11 ile acilan tam ekran Esc ile kapanmaz.
        (x, false) if tarayici_mi(x) => &["esc", "f11"],
        ("vlc.exe", true) if fold(baslik).contains("vlc") => &["f"],
        ("microsoft.media.player.exe" | "video.ui.exe", true) => &["f11"],
        ("wmplayer.exe", true) => &["alt+enter"],
        ("vlc.exe" | "microsoft.media.player.exe" | "video.ui.exe" | "wmplayer.exe", false) => &["esc"],
        _ => return None,
    })
}

fn kaplar(p: ortak::Rect, ekranlar: &[ortak::Rect]) -> bool {
    ekranlar.iter().any(|m| m.w > 0 && p.x <= m.x && p.y <= m.y && p.x + p.w >= m.x + m.w && p.y + p.h >= m.y + m.h)
}

/// Tek harf buraya yazi olarak gider.
fn yazi_alani(x: &ortak::Element) -> bool {
    let yazilir = x.acts.contains(&ortak::ElementAct::SetValue) && !matches!(x.role.as_str(), "document" | "slider");
    x.focused && (x.password || yazilir || matches!(x.role.as_str(), "field" | "combobox"))
}

fn adres_cubugu(o: &[ortak::Element]) -> Option<&str> {
    const ADLAR: &[&str] = &["adres ve arama", "address and search", "adres girin", "enter address", "adres cubugu", "address bar", "address field"];
    let x = o.iter().find(|x| matches!(x.role.as_str(), "field" | "combobox") && ADLAR.iter().any(|a| fold(&x.name).contains(a)))?;
    x.value.as_deref().map(str::trim).filter(|v| v.contains('.') && !v.contains(' '))
}

fn tam_ekran(e: &motor::Engine, stop: &StopToken, ac: bool) -> ortak::Result<Son> {
    use ortak::{Action, Error};
    let modele = |s: &str| Ok(Son::Modele(s.into()));
    crate::mesaj::iptalli(stop, |c| {
        let bas = Instant::now();
        let w = loop {
            stop.check()?;
            // Odak Ajan'dan onceki pencereye donuyor olabilir.
            if let Some(w) = e.windows()?.into_iter().find(|w| w.foreground) {
                break w;
            }
            if bas.elapsed() > Duration::from_millis(800) {
                return modele("Önde bir pencere bulunamadı; tam ekran için hiçbir tuşa basılmadı.");
            }
            std::thread::sleep(Duration::from_millis(40));
        };
        if tam_tuslari(ac, &w.exe, &w.title, None).is_none() {
            return modele("Öndeki pencerenin tam ekran tuşu bilinmiyor; hiçbir tuşa basılmadı.");
        }
        let ekranlar = e.monitors()?;
        // Gorev cubugu gizliyken buyutulmus pencere de ekrani kaplar; onun basligi durur.
        let baslikli = |h| (tarayici_mi(&w.exe) || w.exe == "vlc.exe") && crate::pencere_duzen::baslik_cubuklu(h);
        let tam = |r| kaplar(r, &ekranlar) && !baslikli(w.hwnd);
        if tam(w.rect) == ac {
            return Ok(Son::Bitti(if ac { "Zaten tam ekran." } else { "Tam ekranda değil." }.into()));
        }
        let bak = || e.observe(&motor::ObserveOptions { image: false, window: Some(w.hwnd), ..Default::default() });
        let mut o = match bak() {
            Err(Error::Stale(_) | Error::NotFound(_)) => return modele("Pencere değişti; tam ekran için hiçbir tuşa basılmadı."),
            o => o?,
        };
        let tuslar = tam_tuslari(ac, &w.exe, &w.title, adres_cubugu(&o.elements)).unwrap_or_default();
        // Ogeleri okunamayan sayfada odagin nerede oldugu bilinmez.
        if tuslar == ["f"] && (o.elements.iter().any(yazi_alani) || o.elements.is_empty() && tarayici_mi(&w.exe)) {
            return modele("Odak yazı alanında olabilir; f tuşuna basılmadı.");
        }
        for (i, t) in tuslar.iter().enumerate() {
            if i > 0 {
                o = bak()?;
            }
            match crate::mesaj::eyle(e, Some(o.id), vec![Action::Key { combo: t.to_string() }], c) {
                Err(Error::Stale(_) | Error::NotFound(_) | Error::Unsupported(_)) if i == 0 => {
                    return modele("Pencere değişti; tam ekran için hiçbir tuşa basılmadı.");
                }
                r => r?,
            };
            let bas = Instant::now();
            loop {
                stop.check()?;
                let Some(p) = e.windows()?.into_iter().find(|p| p.hwnd == w.hwnd) else { break };
                if tam(p.rect) == ac {
                    return Ok(Son::Bitti(if ac { "Tam ekran yaptım." } else { "Tam ekrandan çıktım." }.into()));
                }
                if bas.elapsed() > Duration::from_millis(1500) {
                    break;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        }
        // Ayni tus yinelenirse gec gelen degisimi geri cevirir.
        let sonuc = if ac { "tam ekran olmadı" } else { "tam ekrandan çıkmadı" };
        Ok(Son::Modele(format!("{} tuşuna basıldı ama pencere {sonuc}. Aynı tuşa yeniden basmadan önce ekrana bak.", tuslar.join(", "))))
    })
}

/// "Haberler sekmesine geç", "Ders Programı'nı aç". Ad ekranda aynen yazmiyorsa istek modele kalir.
pub fn dokunma_sozu(metin: &str) -> Option<Is> {
    let metin = metin.trim().trim_end_matches(kenar);
    if metin.starts_with('/') || metin.contains(['\n', '\r', ',', ';', ':', '?', '"', '“']) || metin.chars().count() > 100 {
        return None;
    }
    let v = ayir(metin);
    let son: Vec<&str> = v.iter().rev().take(2).map(|s| s.sade.as_str()).collect();
    let (tur, atilacak) = match son.as_slice() {
        ["gec" | "git" | "ac" | "don" | "tikla", "sekmesine" | "sekmesini" | "sekmesi"] => (Dokunma::Sekme, 2),
        ["ac", ..] => (Dokunma::Ac, 1),
        ["sec" | "tikla", ..] => (Dokunma::Tikla, 1),
        _ => return None,
    };
    let v = &v[..v.len() - atilacak];
    const BAGLI: &[&str] = &[
        "bu", "su", "o", "bunu", "sunu", "onu", "buna", "suna", "ona", "bana", "ilk", "son", "sonraki", "onceki", "diger", "ve", "sonra", "yeni", "acip", "girip",
        "gidip", "icin", "degil", "sag", "sol", "cift", "kez", "kere", "tane", "hepsini",
    ];
    let harf: usize = v.iter().map(|s| s.sade.chars().count()).sum();
    let bagli = v.first().is_some_and(|s| BAGLI.contains(&s.sade.as_str())) || v.iter().any(|s| ["ve", "sonra", "acip", "girip", "gidip"].contains(&s.sade.as_str()));
    // Tek sozcuklu "X aç" uygulama, dosya ya da klasor de olabilir.
    let az = tur == Dokunma::Ac && v.len() < 2;
    (!v.is_empty() && v.len() <= 10 && harf >= 3 && !bagli && !az).then(|| Is::Dokun(ham(v), tur))
}

/// Soylenen adin ekte ayrilmis halleri; ilki oldugu gibidir.
fn yalin_haller(ad: &str) -> Vec<String> {
    let f = fold(ad).replace(['’', '‘'], "'");
    let mut v = vec![f.clone()];
    for ek in ["yi", "yu", "ni", "nu", "ye", "ya", "ne", "na", "i", "u", "e", "a"] {
        if let Some(k) = f.strip_suffix(ek).map(|k| k.trim_end_matches('\'')).filter(|k| k.chars().count() >= 3) {
            v.push(k.to_string());
        }
    }
    v
}

/// Silme, gonderme, odeme ve onay dugmeleri.
pub(crate) fn riskli(ad: &str) -> bool {
    const RISKLI: &[&str] = &["sil", "gonder", "satin", "ode", "odeme", "siparis", "onayla", "kaldir", "delete", "remove", "send", "buy", "pay", "submit", "confirm", "kabul", "accept"];
    ayir(ad).iter().any(|s| RISKLI.iter().any(|r| s.sade == *r || r.len() > 3 && s.sade.starts_with(r)))
}

/// Adi tam tutan tek oge; tarayici sekme adinin sonuna bellek bilgisi ekler.
fn adli_oge<'a>(o: &'a [ortak::Element], ad: &str, sekme: bool) -> Option<&'a ortak::Element> {
    use ortak::ElementAct::{Expand, Invoke, Select};
    yalin_haller(ad).iter().find_map(|k| {
        let uyar = |x: &&ortak::Element| {
            let a = fold(&x.name);
            let tutar = a == *k || x.role == "tab" && a.strip_prefix(k.as_str()).is_some_and(|s| s.starts_with(" - "));
            tutar && x.enabled && !x.password && if sekme { x.role == "tab" } else { x.role == "tab" || x.acts.iter().any(|a| matches!(a, Invoke | Select | Expand)) }
        };
        let mut b = o.iter().filter(uyar);
        // Ayni adla iki oge varsa hangisinin istendigi bilinmez.
        b.next().filter(|_| b.next().is_none())
    })
}

fn dokun(e: &motor::Engine, stop: &StopToken, ad: &str, tur: Dokunma) -> ortak::Result<Son> {
    use ortak::{Action, Button, Error};
    let modele = || Ok(Son::Modele(String::new()));
    // Kurulu bir uygulama kastedilmis olabilir.
    let haller = yalin_haller(ad);
    // Geri alinamayan isler dogrudan yapilmaz; model ve onay yolu oldugu gibi kalir.
    if riskli(ad) {
        return modele();
    }
    if tur != Dokunma::Sekme && ogeler::uygulama_adlari().iter().any(|u| haller.contains(&fold(u))) {
        return modele();
    }
    crate::mesaj::iptalli(stop, |c| {
        let Ok(o) = e.observe(&motor::ObserveOptions { image: false, ..Default::default() }) else { return modele() };
        let Some(x) = adli_oge(&o.elements, ad, tur == Dokunma::Sekme) else { return modele() };
        // Liste satirina tek tik yalniz secer, acmaz.
        if tur == Dokunma::Ac && matches!(x.role.as_str(), "row" | "cell") {
            return modele();
        }
        let hal = |o: &motor::Observation| {
            // Sayac ve saat tek basina degisiklik sayilmaz.
            let rakamsiz = |s: &str| s.chars().filter(|c| !c.is_ascii_digit()).collect::<String>();
            let l: Vec<_> = o.elements.iter().map(|e| (e.role.clone(), rakamsiz(&e.name))).collect();
            (o.window.as_ref().map(|w| (w.hwnd, rakamsiz(&w.title))), l)
        };
        let ne = x.name.clone();
        match crate::mesaj::eyle(e, Some(o.id), vec![Action::ClickElement { no: x.no, button: Button::Left, count: 1 }], c) {
            Err(Error::Stale(_) | Error::NotFound(_)) => modele(),
            Err(Error::Timeout | Error::Os(_)) => Ok(Son::Modele(format!("“{}” öğesine tıklanmış olabilir; yeniden tıklamadan önce ekrana bak.", crate::model::kisalt(&ne, 60)))),
            Err(x) => Err(x),
            Ok(Some(y)) if hal(&y) != hal(&o) && !motor::sorun_belirdi(&o.elements, o.window.as_ref(), &y.elements, y.window.as_ref()) => {
                let ne = crate::model::kisalt(&ne, 60);
                Ok(Son::Bitti(if tur == Dokunma::Tikla { format!("“{ne}” öğesine tıkladım.") } else { format!("“{ne}” açıldı.") }))
            }
            Ok(_) => Ok(Son::Modele(format!("“{}” öğesine bir kez tıklandı ama işin bittiği görülmedi; yeniden tıklamadan önce ekrana bak.", crate::model::kisalt(&ne, 60)))),
        }
    })
}

const TARAYICI: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0 Safari/537.36";

fn klasor_yolu(k: &str) -> Result<PathBuf, String> {
    crate::araclar::bilinen_klasor(k).ok_or_else(|| "Klasör bulunamadı.".into())
}

fn spotify_cal(e: &motor::Engine, stop: &StopToken, q: &str) -> ortak::Result<String> {
    use ortak::{Action, Button};
    let exe = crate::pencere_duzen::exeler("Spotify");
    let pencere = || Ok::<_, ortak::Error>(e.windows()?.into_iter().find(|w| exe.contains(&w.exe.as_str()) && !w.title.is_empty()));
    let bak = |h: isize| e.observe(&motor::ObserveOptions { image: false, window: Some(h), ..Default::default() });
    let sade = |s: &str| fold(s).split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ");
    let istenen = sade(q);
    let kutuda = |o: &motor::Observation| o.elements.iter().any(|x| x.value.as_deref().is_some_and(|v| sade(v) == istenen));
    let (mut onceki, mut eski) = (String::new(), None);
    if let Some(w) = pencere()? {
        // Arama kutusu sonuclardan once degisir; onceki aramanin ilk satiri taninsin.
        eski = bak(w.hwnd).ok().filter(|o| !kutuda(o)).and_then(|o| spotify_satiri(&o.elements)).map(|s| s.0);
        onceki = w.title;
    }
    crate::aninda::adres_ac(&format!("spotify:search:{}", kodla(q).replace('+', "%20")));
    let bas = Instant::now();
    crate::mesaj::iptalli(stop, |c| {
        let (mut son, mut basilan): (Option<String>, Option<(String, Instant)>) = (None, None);
        let (mut geldi, mut deneme): (Option<Instant>, u8) = (None, 0);
        loop {
            stop.check()?;
            // Kapaliysa acilisi uzun surer.
            if bas.elapsed() > Duration::from_secs(25) {
                return Err(ortak::Error::Os("sonuçlar gelmedi; Spotify kurulu ve oturum açık mı?".into()));
            }
            std::thread::sleep(Duration::from_millis(120));
            let Some(w) = pencere()? else { continue };
            if let Some((ad, an)) = &basilan {
                // Calarken pencere basligi "Sanatçı - Şarkı" olur.
                if w.title.contains(" - ") && w.title != onceki {
                    return Ok(format!("Spotify'da çalıyor: {}.", w.title));
                }
                if an.elapsed() < Duration::from_millis(1800) {
                    continue;
                }
                if deneme >= 3 {
                    return Ok(format!("Spotify'da “{ad}” için çal düğmesine bastım, çalmaya başladığını göremedim."));
                }
            }
            if !w.foreground {
                continue;
            }
            // Acilirken gecici pencere kapanip asil pencere gelir.
            let o = match bak(w.hwnd) {
                Err(ortak::Error::Stale(_) | ortak::Error::NotFound(_)) => continue,
                r => r?,
            };
            if !kutuda(&o) {
                continue;
            }
            let geldi = *geldi.get_or_insert_with(Instant::now);
            let Some((ad, no)) = spotify_satiri(&o.elements) else { continue };
            if eski.as_ref() == Some(&ad) && geldi.elapsed() < Duration::from_millis(2500) {
                continue;
            }
            // Liste yerlesene kadar beklenir: art arda iki bakista ayni ilk sonuc.
            if son.as_ref() != Some(&ad) {
                son = Some(ad);
                continue;
            }
            let Some(no) = no else { return Ok(format!("Spotify'da çalıyor: {ad}.")) };
            match crate::mesaj::eyle(e, Some(o.id), vec![Action::ClickElement { no, button: Button::Left, count: 1 }], c) {
                Ok(_) => {
                    deneme += 1;
                    basilan = Some((ad, Instant::now()));
                }
                Err(ortak::Error::Stale(_)) => {}
                Err(x) => return Err(x),
            }
        }
    })
}

fn hesap_makinesi(e: &motor::Engine, stop: &StopToken, tuslar: &str) -> ortak::Result<()> {
    const AD: &str = "Hesap Makinesi";
    let exe = crate::pencere_duzen::exeler(AD);
    crate::mesaj::iptalli(stop, |c| {
        crate::mesaj::one_getir(e, AD, c)?;
        let bas = Instant::now();
        let h = loop {
            stop.check()?;
            let onde = e.windows()?.into_iter().find(|w| w.foreground);
            if let Some(w) = onde.filter(|w| e.mode() == Mode::Drive && exe.contains(&w.exe.as_str())) {
                break w.hwnd;
            }
            if bas.elapsed() > Duration::from_secs(5) {
                return Err(ortak::Error::Os("Hesap Makinesi öne gelmedi".into()));
            }
            std::thread::sleep(Duration::from_millis(60));
        };
        // Hesap Makinesi yapistirmayi kabul etmeyebiliyor; tek tek basilir.
        crate::mesaj::tusla(e, h, makine_tuslari(tuslar, ondalik_ayrac()), c)
    })
}

fn makine_tuslari(tuslar: &str, ayrac: char) -> impl Iterator<Item = String> + '_ {
    let tuslar = tuslar.chars().map(move |t| match t {
        '=' => "enter".to_string(),
        ',' => ayrac.to_string(),
        t => t.to_string(),
    });
    std::iter::once("esc".to_string()).chain(tuslar)
}

/// Hesap Makinesi yalniz Windows bolge ayarindaki ondalik ayraci kabul eder.
fn ondalik_ayrac() -> char {
    #[cfg(windows)]
    {
        #[link(name = "kernel32")]
        extern "system" {
            fn GetLocaleInfoEx(ad: *const u16, tur: u32, veri: *mut u16, boy: i32) -> i32;
        }
        const LOCALE_SDECIMAL: u32 = 0xE;
        let mut b = [0u16; 8];
        if unsafe { GetLocaleInfoEx(std::ptr::null(), LOCALE_SDECIMAL, b.as_mut_ptr(), b.len() as i32) } == 2 && b[0] == u16::from(b'.') {
            return '.';
        }
    }
    ','
}

#[cfg(test)]
#[path = "../../motor/tests/ortam/mod.rs"]
pub(crate) mod ortam;

#[cfg(test)]
mod testler {
    use super::*;
    use ortak::{ElementAct, Rect};

    const EKRAN: Rect = Rect { x: 0, y: 0, w: 1920, h: 1080 };
    const PENCERE: Rect = Rect { x: 0, y: 0, w: 1920, h: 1032 };

    /// Sahte pencere; `tuslar` tam ekrani ceviren tuslardir.
    fn tam_dene(ac: bool, exe: &str, baslik: &str, tam: bool, tuslar: &'static [&'static str], oge: Vec<ortak::Element>) -> (Son, Vec<String>) {
        let k = ortam::guvenli_kit();
        k.fake.with(|w| {
            let mut p = ortam::window(1, exe, baslik);
            (p.foreground, p.rect) = (true, if tam { EKRAN } else { PENCERE });
            (w.windows, w.monitors, w.focused, w.elements) = (vec![p], vec![EKRAN], oge.iter().find(|x| x.focused).cloned(), oge);
            w.on_send = Some(Box::new(move |w| {
                let s = w.sent.last().unwrap().clone();
                if tuslar.iter().any(|t| s == format!("tus {t}")) {
                    let r = w.win(1).rect;
                    w.win(1).rect = if r == EKRAN { PENCERE } else { EKRAN };
                }
            }));
        });
        let son = yap(&k.engine, &k.stop, &Is::TamEkran(ac), &|_| {}).unwrap();
        (son, k.fake.sent())
    }
    fn sayfa(adres: &str) -> Vec<ortak::Element> {
        let mut a = ortam::element(1, "field", "Adres ve arama çubuğu", 10, &[ElementAct::SetValue]);
        a.value = Some(adres.into());
        vec![a, ortam::element(2, "button", "Oynat", 90, &[ElementAct::Invoke])]
    }
    const YT: &str = "Lofi - YouTube - Google Chrome";
    fn bitti(s: &str) -> Son {
        Son::Bitti(s.into())
    }

    #[test]
    fn tam_ekran_cumleleri() {
        for (m, ac) in [
            ("tam ekran yap", true), ("Tam ekrana al.", true), ("videoyu tam ekran yap", true), ("filmi tam ekran yap", true),
            ("diziyi tam ekran yapar mısın", true), ("videoyu büyüt", true), ("ekranda büyüt", true), ("tam ekran aç", true),
            ("bu videoyu tam ekran yap lütfen", true), ("tam ekrandan çık", false), ("tam ekranı kapat", false),
        ] {
            assert_eq!(coz(m), Some(Is::TamEkran(ac)), "{m}");
            // Daha once bakan cozuculer cumleyi kapmasin.
            assert!(crate::aninda::sinifla(m).is_none() && crate::pencere_duzen::coz(m).is_none() && crate::mesaj::coz(m).is_none(), "{m}");
        }
        for m in [
            "büyüt", "küçült", "ekranı büyüt", "yazıyı büyüt", "resmi büyüt", "videoyu küçült", "pencereyi büyüt", "YouTube'da tam ekran aç", "tam ekran", "tam ekran yapma",
            "videoyu tam ekran yapma", "tam ekrandan çıkma", "tam ekran nasıl yapılır", "videoyu tam ekran yap ve sesi aç", "bu tam ekran yap", "videoyu kapat",
            "pencereyi tam ekran yap", "Chrome'u tam ekran yap", "PowerPoint sunumunu tam ekran oynat",
        ] {
            assert_eq!(coz(m), None, "{m}");
        }
    }

    #[test]
    fn tam_ekran_tusu_pencereye_gore_secilir() {
        let t = |exe: &str, b: &str, adres: Option<&str>| tam_tuslari(true, exe, b, adres).map(|t| t[0]);
        for (exe, b) in [
            ("chrome.exe", YT), ("chrome.exe", "(3) Lofi - YouTube"), ("firefox.exe", "Lofi - YouTube — Mozilla Firefox"),
            ("msedge.exe", "Lofi - YouTube ve 3 sayfa daha - Kişisel - Microsoft\u{200b} Edge"), ("chrome.exe", "Netflix - Google Chrome"),
            ("chrome.exe", "Prime Video: Yüzüklerin Efendisi - Google Chrome"), ("opera.exe", "Kanal - Twitch - Opera"), ("chrome.exe", "Loki | Disney+ - Google Chrome"),
            ("chrome.exe", "Kurs: Python | Udemy - Google Chrome"), ("vlc.exe", "film.mkv - VLC medya oynatıcısı"),
        ] {
            assert_eq!(t(exe, b, None), Some("f"), "{b}");
        }
        for b in ["YouTube - Google Chrome", "Ödev - Google Docs - Google Chrome", "netflix - Google'da Ara - Google Chrome", "YouTube tarihi - Vikipedi - Google Chrome", ""] {
            assert_eq!(t("chrome.exe", b, None), Some("f11"), "{b}");
        }
        // Arama sonuclarinin basligi video sayfasininkine benzer; adres ayirir.
        assert_eq!(t("chrome.exe", YT, Some("youtube.com/results?search_query=lofi")), Some("f11"));
        assert_eq!(t("chrome.exe", YT, Some("https://www.youtube.com/watch?v=1")), Some("f"));
        assert_eq!(t("chrome.exe", YT, Some("sahteyoutube.com/watch?v=1")), Some("f11"));
        assert_eq!(t("microsoft.media.player.exe", "Medya Oynatıcı", None), Some("f11"));
        assert_eq!(t("wmplayer.exe", "Windows Media Player", None), Some("alt+enter"));
        assert_eq!(tam_tuslari(false, "chrome.exe", YT, None), Some(&["esc", "f11"][..]));
        for exe in ["notepad.exe", "explorer.exe", "powerpnt.exe", ""] {
            assert!(tam_tuslari(true, exe, "Lofi - YouTube", None).is_none() && tam_tuslari(false, exe, "", None).is_none(), "{exe}");
        }
    }

    #[test]
    fn ekrani_kaplama() {
        let sol = Rect { x: -2560, y: -200, w: 2560, h: 1440 };
        assert!(kaplar(EKRAN, &[sol, EKRAN]) && kaplar(sol, &[EKRAN, sol]) && kaplar(Rect { x: -8, y: -8, w: 1936, h: 1096 }, &[EKRAN]));
        assert!(!kaplar(PENCERE, &[EKRAN, sol]) && !kaplar(Rect { x: 1, ..EKRAN }, &[EKRAN]) && !kaplar(EKRAN, &[]));
    }

    #[test]
    fn tam_ekran_yapilir_ve_cikilir() {
        let y = || sayfa("youtube.com/watch?v=1");
        assert_eq!(tam_dene(true, "chrome.exe", YT, false, &["f"], y()), (bitti("Tam ekran yaptım."), vec!["tus f".into()]));
        assert_eq!(tam_dene(true, "chrome.exe", "Vikipedi - Google Chrome", false, &["f11"], sayfa("tr.wikipedia.org")), (bitti("Tam ekran yaptım."), vec!["tus f11".into()]));
        assert_eq!(tam_dene(false, "chrome.exe", YT, true, &["esc"], y()), (bitti("Tam ekrandan çıktım."), vec!["tus esc".into()]));
        // F11 ile acilmis.
        assert_eq!(tam_dene(false, "chrome.exe", YT, true, &["f11"], y()), (bitti("Tam ekrandan çıktım."), vec!["tus esc".into(), "tus f11".into()]));
        // Zaten istenen halde: tusa basilmaz.
        assert_eq!(tam_dene(true, "chrome.exe", YT, true, &["f"], y()), (bitti("Zaten tam ekran."), vec![]));
        assert_eq!(tam_dene(false, "vlc.exe", "a - VLC", false, &["esc"], vec![]), (bitti("Tam ekranda değil."), vec![]));
        assert_eq!(tam_dene(true, "vlc.exe", "a - VLC", false, &["f"], vec![]).0, bitti("Tam ekran yaptım."));
    }

    #[test]
    fn tam_ekran_emin_degilse_modele_kalir() {
        let modele = |(son, giden): (Son, Vec<String>), beklenen: &[&str]| {
            assert!(matches!(son, Son::Modele(_)), "{son:?}");
            assert_eq!(giden, beklenen);
        };
        // Tus ise yaramadi: bir kez basilir.
        modele(tam_dene(true, "chrome.exe", YT, false, &[], sayfa("youtube.com/watch?v=1")), &["tus f"]);
        modele(tam_dene(true, "notepad.exe", "Not", false, &["f11"], vec![]), &[]);
        // Odak yazi alaninda ya da bilinmiyor.
        for (rol, acts) in [("field", &[][..]), ("combobox", &[]), ("group", &[ElementAct::SetValue])] {
            let mut o = sayfa("youtube.com/watch?v=1");
            o.push(ortak::Element { focused: true, ..ortam::element(3, rol, "Yorum ekle", 300, acts) });
            modele(tam_dene(true, "chrome.exe", YT, false, &["f"], o), &[]);
        }
        modele(tam_dene(true, "chrome.exe", YT, false, &["f"], vec![]), &[]);
        let mut o = sayfa("youtube.com/watch?v=1");
        o.push(ortak::Element { focused: true, ..ortam::element(3, "document", "Lofi", 100, &[ElementAct::Focus]) });
        assert_eq!(tam_dene(true, "chrome.exe", YT, false, &["f"], o).0, bitti("Tam ekran yaptım."));
    }

    #[test]
    fn tam_ekran_kullanici_dokununca_durur() {
        let k = ortam::guvenli_kit();
        let s = k.stop.clone();
        k.fake.with(|w| {
            let mut p = ortam::window(1, "chrome.exe", YT);
            (p.foreground, p.rect) = (true, EKRAN);
            (w.windows, w.monitors, w.elements) = (vec![p], vec![EKRAN], sayfa("youtube.com/watch?v=1"));
            w.on_send = Some(Box::new(move |_| s.pause()));
        });
        assert!(yap(&k.engine, &k.stop, &Is::TamEkran(false), &|_| {}).is_err());
        assert_eq!(k.fake.sent(), ["tus esc"], "ikinci tusa gecilmez");
    }

    #[test]
    fn kisa_dokunustan_sonra_kendiliginden_surer() {
        // (is birakildi mi, gonderilenler): kullanici ilk girdide dokunur, sonra `sonra` olur.
        let dene = |is: Is, sonra: fn(&StopToken)| {
            let k = ortam::guvenli_kit();
            let s = k.stop.clone();
            let mut ilk = true;
            k.fake.with(|w| {
                let mut p = ortam::window(1, "chrome.exe", YT);
                (p.foreground, p.rect) = (true, EKRAN);
                (w.windows, w.monitors, w.elements) = (vec![p], vec![EKRAN], sayfa("youtube.com/watch?v=1"));
                w.on_send = Some(Box::new(move |_| {
                    if std::mem::take(&mut ilk) {
                        s.pause();
                        sonra(&s);
                    }
                }));
            });
            let (_, kesildi) = crate::cekirdek::hazir_yap(&k.engine, &k.stop, &is, &|_| {});
            (kesildi, k.fake.sent())
        };
        let (kesildi, v) = dene(Is::TamEkran(false), |s| {
            let s = s.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(60));
                s.clear_pause();
            });
        });
        assert!(!kesildi && v.len() > 1, "{v:?}");
        let tek = || vec!["tus esc".to_string()];
        assert_eq!(dene(Is::TamEkran(false), |s| s.esc_basildi()), (true, tek()));
        assert_eq!(dene(Is::TamEkran(false), |s| s.stop()), (false, tek()), "durdurma araya girme degildir");
    }

    #[test]
    fn taninan_cumleler() {
        let s = String::from;
        for (m, is) in [
            ("YouTube'da lofi aç", Is::YoutubeOynat(s("lofi"))),
            ("youtube'dan Tarkan Kuzu Kuzu çal", Is::YoutubeOynat(s("Tarkan Kuzu Kuzu"))),
            ("lofi girl aç youtube'da", Is::YoutubeOynat(s("lofi girl"))),
            ("youtube da lofi girl açar mısın", Is::YoutubeOynat(s("lofi girl"))),
            ("Kanka YouTube’da Barış Manço oynat lütfen.", Is::YoutubeOynat(s("Barış Manço"))),
            ("YouTube'u açıp lofi ara ve ilk videoyu oynat", Is::YoutubeOynat(s("lofi"))),
            ("YouTube'u açıp türev konu anlatımı ara", Is::YoutubeAra(s("türev konu anlatımı"))),
            ("yutub'da ekran kartı incelemesi ara", Is::YoutubeAra(s("ekran kartı incelemesi"))),
            ("Google'da hava durumu İstanbul ara", Is::GoogleAra(s("hava durumu İstanbul"))),
            ("google'dan Ankara'yı arat", Is::GoogleAra(s("Ankara"))),
            ("internette ucuz uçak bileti ara", Is::GoogleAra(s("ucuz uçak bileti"))),
            ("Vikipedi'de Ankara'yı aç", Is::VikipediAc(s("Ankara"))),
            ("vikipedide Mimar Sinan ara", Is::VikipediAc(s("Mimar Sinan"))),
            ("İndirilenler'i aç", Is::KlasorAc("indirilenler")),
            ("indirilenler klasörünü aç", Is::KlasorAc("indirilenler")),
            ("belgelerim klasörünü aç", Is::KlasorAc("belgeler")),
            ("resimleri aç", Is::KlasorAc("resimler")),
            ("Masaüstüne Ödev diye klasör aç", Is::KlasorYeni("masaustu", s("Ödev"))),
            ("masaüstünde Ödev adında yeni klasör oluştur", Is::KlasorYeni("masaustu", s("Ödev"))),
            ("belgelere Lab Raporu adlı bir klasör aç", Is::KlasorYeni("belgeler", s("Lab Raporu"))),
            ("12 çarpı 8 kaç", Is::Hesap(s("12 × 8"), 96.0)),
            ("144 bölü 12 kaç eder", Is::Hesap(s("144 ÷ 12"), 12.0)),
            ("100 eksi 45 hesapla", Is::Hesap(s("100 − 45"), 55.0)),
            ("12*8 kaç", Is::Hesap(s("12 × 8"), 96.0)),
            ("3,5 çarpı 2 kaç", Is::Hesap(s("3,5 × 2"), 7.0)),
            ("2 artı 3 çarpı 4 kaç", Is::Hesap(s("2 + 3 × 4"), 14.0)),
            ("200'ün yüzde 15'i kaç", Is::Hesap(s("200 × %15"), 30.0)),
            ("ekran çözünürlüğüm kaç", Is::Cozunurluk),
            ("Spotify'da Tarkan Kuzu Kuzu çal", Is::SpotifyCal(s("Tarkan Kuzu Kuzu"))),
            ("Spotify'dan Duman şarkısını aç", Is::SpotifyCal(s("Duman"))),
            ("lofi çal spotify'da", Is::SpotifyCal(s("lofi"))),
            ("Spotify'ı aç ve lofi çal", Is::SpotifyCal(s("lofi"))),
            ("Spotify'ı açıp Barış Manço çal", Is::SpotifyCal(s("Barış Manço"))),
            ("Masaüstüne Ödev diye dosya klasörü aç", Is::KlasorYeni("masaustu", s("Ödev"))),
            ("Masaüstüne Ödev klasörü oluştur", Is::KlasorYeni("masaustu", s("Ödev"))),
            ("YouTube'da lofi müzik aç", Is::YoutubeOynat(s("lofi müzik"))),
            ("hava durumunu Google'da ara", Is::GoogleAra(s("hava durumunu"))),
            ("Google'da Yeni Zelanda ara", Is::GoogleAra(s("Yeni Zelanda"))),
            ("Vikipedi'de Küçük Prens ara", Is::VikipediAc(s("Küçük Prens"))),
            ("100-45 kaç", Is::Hesap(s("100 − 45"), 55.0)),
            ("200'ün %15'i kaç", Is::Hesap(s("200 × %15"), 30.0)),
        ] {
            assert_eq!(coz(m), Some(is), "{m}");
        }
        for m in ["hesap makinesinde 12 çarpı 8 yap", "Hesap makinesini açıp 12 çarpı 8 yaz"] {
            assert_eq!(coz(m), Some(Is::HesapMakinesi { tuslar: s("12*8="), islem: s("12 × 8"), sonuc: 96.0 }), "{m}");
        }
        for (m, uri) in [
            ("Bluetooth ayarlarını aç", "ms-settings:bluetooth"),
            ("wifi ayarları", "ms-settings:network-wifi"),
            ("windows ses ayarlarını aç", "ms-settings:sound"),
            ("Windows güncelleme ayarlarını aç", "ms-settings:windowsupdate"),
            ("windows ayarlarını aç", "ms-settings:"),
            ("varsayılan uygulamaları aç", "ms-settings:defaultapps"),
            ("gece ışığı ayarlarını aç", "ms-settings:nightlight"),
        ] {
            assert!(matches!(coz(m), Some(Is::Ayar(u, _)) if u == uri), "{m}: {:?}", coz(m));
        }
    }

    #[test]
    fn supheli_cumle_modele_kalir() {
        for m in [
            "youtube'u aç", "YouTube'da lofi açma", "YouTube'da nasıl video açılır", "YouTube'da açık olan videoyu kapat",
            "YouTube'da bildirimleri aç", "YouTube'da altyazıyı aç", "YouTube'da sesi aç", "YouTube'da son izlediğim videoyu aç",
            "YouTube'da abone olduklarımı aç", "YouTube'da tam ekran aç", "YouTube'da lofi aç ve sesi kıs", "YouTube'da lofi açıp bana linkini gönder",
            "YouTube'u açıp lofi ara ve ikinci videoyu oynat", "Google'da oturum aç", "Google'da arama yapma", "Google'da hava durumunu ara sonra bana söyle",
            "google'da uçak bileti arayıp en ucuzunu bul", "ayarlarını aç", "Ajan'ın ayarlarını aç", "WhatsApp ayarlarını aç", "youtube ayarlarını aç",
            "masaüstünü göster", "masaüstünü aç", "indirilenleri sil", "indirilenlerdeki ödevi aç", "masaüstüne a/b diye klasör aç", "masaüstüne CON diye klasör aç",
            "masaüstüne .. diye klasör aç", "masaüstüne diye klasör aç", "masaüstüne Ödev diye klasör aç ve içine dosya koy", "masaüstüne Ödev diye dosya aç",
            "5 bölü 0 kaç", "12 çarpı kaç", "saat kaç", "12 elma kaç", "1.250 artı 5 kaç", "3 kaç", "hesap makinesinde 2 artı 3 çarpı 4 yap",
            "hesap makinesinde ortalamamı hesapla", "ekran çözünürlüğünü değiştir", "/ara lofi", "1e200 yüzde 1e200 kaç", "1.000'in yüzde 20'si kaç", "2026-12-23 kaç",
            "Masaüstünde Ödev klasörünün içine Rapor adında klasör oluştur", "YouTube'da lofi aç, Spotify aç", "YouTube'dan indirdiğim dosyayı aç",
            "Google'da Drive'da ödev ara", "YouTube'da bu kanalda Python ara", "YouTube'da otomatik oynatmayı aç", "YouTube'da bu kanalı aç",
            "Vikipedi'de İngilizce sayfasını aç", "internetten annemi ara", "internet'ten annemi ara", "internet ten annemi ara", "YouTube'da müzik aç", "annemi ara", "Spotify'ı aç", "Spotify'da müzik çal", "Spotify'da bu şarkıyı çal", "Spotify'da çalma listemi aç", "Spotify'ı kapat", "Masaüstünde Ödev adlı klasörü aç", "hesap makinesinde 1234567890 çarpı 123456789 yap", "YouTube'da lofi aç\nsil", "", "aç", "youtube'da aç",
        ] {
            assert_eq!(coz(m), None, "{m}");
        }
    }

    #[test]
    fn video_adresi_ve_ondalik_ayrac() {
        assert!(youtube_videosu("https://www.youtube.com/watch?v=1") && youtube_videosu("HTTPS://WWW.YOUTUBE.COM/watch?v=1") && youtube_videosu("youtube.com/watch?v=1"));
        assert!(!youtube_videosu("https://ornek.com/not?link=https://www.youtube.com/watch?v=1") && !youtube_videosu("https://www.youtube.com/"));
        assert!(video_sayfasi("chrome.exe", "", Some("HTTPS://WWW.YouTube.com/watch?v=1")));
        let t = |a| makine_tuslari("3,5*2=", a).collect::<Vec<_>>();
        assert_eq!(t('.'), ["esc", "3", ".", "5", "*", "2", "enter"]);
        assert_eq!(t(',')[2], ",");
        assert!([',', '.'].contains(&ondalik_ayrac()));
    }

    #[test]
    fn ilk_video_okunur() {
        let s = r#"x"adSlotRenderer":{"videoId":"REKLAM00000"},"videoRenderer":{"videoId":"jfKfPfyJRdk","title":{"runs":[{"text":"lofi \"hip\" hop"}]}},"videoRenderer":{"videoId":"b"}"#;
        assert_eq!(ilk_video(s), Some(("jfKfPfyJRdk".into(), Some("lofi \"hip\" hop".into()))));
        assert_eq!(ilk_video(r#""videoRenderer":{"videoId":"../../kotu""#), None);
        assert_eq!(ilk_video(r#""videoRenderer":{"videoId":"kısa"#), None);
        assert_eq!(ilk_video("yok"), None);
        assert_eq!(kodla("türev & a+b"), "t%C3%BCrev+%26+a%2Bb");
        assert_eq!((yaz(96.0), yaz(0.1 + 0.2), yaz(-0.0)), ("96".into(), "0,3".into(), "0".into()));
    }

    #[test]
    fn spotify_ilk_calinabilir_satiri_secer() {
        let oge = |no: u32, ad: &str, x: i32, y: i32| ortak::Element {
            no, role: "button".into(), name: ad.into(), value: None, rect: ortak::Rect { x, y, w: 40, h: 40 }, enabled: true,
            focused: false, password: false, hwnd: 1, runtime_id: vec![], acts: vec![],
        };
        let hucre = ortak::Element { role: "cell".into(), ..oge(9, "Çal: lofi beats", 425, 330) };
        // Profil satirinda calma dugmesi yoktur; kitapliktaki "Çal: …" sonuc degildir.
        let mut v = vec![
            oge(1, "Çal: Kitaplık", 30, 330), hucre, oge(2, "Lofi Girl için diğer seçenekler", 1346, 205), oge(3, "Çal: lofi beats", 425, 330),
            oge(4, "lofi beats için diğer seçenekler", 1437, 330), oge(5, "Çal", 940, 1109),
        ];
        assert_eq!(spotify_satiri(&v), Some(("lofi beats".into(), Some(3))));
        v[3].name = "Duraklat: lofi beats".into();
        assert_eq!(spotify_satiri(&v), Some(("lofi beats".into(), None)));
        assert_eq!(spotify_satiri(&v[..1]), None);
    }

    #[test]
    fn dokunma_sozleri() {
        let d = |m: &str| match dokunma_sozu(m) {
            Some(Is::Dokun(a, s)) => Some((a, s)),
            _ => None,
        };
        assert_eq!(d("Haberler sekmesine geç."), Some(("Haberler".into(), Dokunma::Sekme)));
        assert_eq!(d("Son işlemler tıkla"), None);
        assert_eq!(d("Ders programını aç"), Some(("Ders programını".into(), Dokunma::Ac)));
        assert_eq!(d("Abonelikler seç"), Some(("Abonelikler".into(), Dokunma::Tikla)));
        for m in ["blender aç", "bunu aç", "ilk videoyu aç", "şunu seç", "dosyayı açma", "haberleri aç ve oku", "x'i aç, sonra kapat", "sekmesine geç", "neden aç?"] {
            assert_eq!(d(m), None, "{m}");
        }
    }

    #[test]
    fn adli_oge_yalniz_tam_ve_tek_eslesir() {
        use ortak::ElementAct::Invoke;
        let mut o: Vec<ortak::Element> = [("tab", "Haberler - Bellek kullanımı - 90 MB"), ("link", "Ders Programı"), ("link", "Kaydol"), ("button", "Kaydol"), ("text", "Duyurular Listesi")]
            .iter()
            .enumerate()
            .map(|(i, (r, a))| ortam::element(i as u32 + 1, r, a, 30 * i as i32, &[Invoke][usize::from(*r == "text")..]))
            .collect();
        let no = |o: &[ortak::Element], ad: &str, s| adli_oge(o, ad, s).map(|x| x.no);
        assert_eq!(no(&o, "Haberler", true), Some(1));
        assert_eq!(no(&o, "Ders programını", false), Some(2));
        assert_eq!(no(&o, "Ders programı", true), None, "sekme degil");
        assert_eq!(no(&o, "Kaydol", false), None, "iki tane");
        assert_eq!(no(&o, "Duyurular listesi", false), None, "tiklanmaz");
        assert_eq!(no(&o, "Ders", false), None);
        o[1].enabled = false;
        assert_eq!(no(&o, "Ders programı", false), None);
    }

    #[test]
    fn dokun_acar_ya_da_modele_birakir() {
        let dene = |ad: &str, degisir: bool| {
            let k = ortam::guvenli_kit();
            k.fake.with(|w| {
                w.elements = vec![ortam::element(1, "tab", "Haberler", 10, &[ElementAct::Select]), ortam::element(2, "button", "Hesabı sil", 60, &[ElementAct::Invoke]), ortam::element(4, "row", "Ders Programı", 90, &[ElementAct::Select])];
                w.on_send = Some(Box::new(move |w| {
                    if degisir {
                        w.elements.push(ortam::element(3, "text", "Gündem", 200, &[]));
                    }
                }));
            });
            let son = yap(&k.engine, &k.stop, &Is::Dokun(ad.into(), Dokunma::Ac), &|_| {}).unwrap();
            (son, k.fake.sent().len())
        };
        assert_eq!(dene("Haberler", true), (bitti("“Haberler” açıldı."), 1));
        let (son, n) = dene("Haberler", false);
        assert!(matches!(son, Son::Modele(m) if m.contains("bir kez tıklandı")) && n == 1);
        assert_eq!(dene("Spor", true), (Son::Modele(String::new()), 0));
        assert_eq!(dene("Hesabı sil", true), (Son::Modele(String::new()), 0));
        assert_eq!(dene("Ders programını", true), (Son::Modele(String::new()), 0), "satir secilir, acilmaz");
    }

    #[test]
    fn video_tusu_yalniz_izlenen_videoda_basilir() {
        assert!(matches!(coz("10 saniye ileri sar"), Some(Is::VideoTusu("l", _))));
        assert!(matches!(coz("videoyu geri sar."), Some(Is::VideoTusu("j", _))));
        for m in ["geri sar", "ileri sarma", "videoyu 5 saniye ileri sar", "sonraki videoyu açma"] {
            assert_eq!(coz(m), None, "{m}");
        }
        let dene = |oge: Vec<ortak::Element>| {
            let k = ortam::guvenli_kit();
            k.fake.with(|w| {
                let mut p = ortam::window(1, "chrome.exe", YT);
                p.foreground = true;
                (w.windows, w.focused, w.elements) = (vec![p], oge.iter().find(|x| x.focused).cloned(), oge);
            });
            (yap(&k.engine, &k.stop, &Is::VideoTusu("l", "Bastım."), &|_| {}).unwrap(), k.fake.sent())
        };
        assert_eq!(dene(sayfa("youtube.com/watch?v=1")), (bitti("Bastım."), vec!["tus l".to_string()]));
        assert_eq!(dene(sayfa("ornek.com/yazi")).1, Vec::<String>::new());
        let mut yazarken = sayfa("youtube.com/watch?v=1");
        yazarken.push(ortam::element(3, "field", "Yorum ekle", 300, &[]));
        yazarken[2].focused = true;
        assert_eq!(dene(yazarken), (Son::Modele(String::new()), vec![]));
    }
}
