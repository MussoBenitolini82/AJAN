//! Sabah ozeti: yaklasan sinav/teslim/randevular, bugunku hatirlaticilar, yarim isler.
//! Model kullanmaz; yalniz kasadaki notlari ve yerel hatirlaticilari okur.

use crate::hatirlat::Hatirlatma;
use guvenlik::fold;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub type Tarih = (i32, u32, u32);

const UFUK_GUN: i64 = 14;
const EN_COK_OLAY: usize = 8;
const EN_COK_HATIRLATMA: usize = 5;
const EN_COK_IS: usize = 3;
/// Bundan eski dosyadaki yilsiz tarih gecen yildan kalmis olabilir.
const YILSIZ_EN_ESKI_GUN: i64 = 180;

const AYLAR: [&str; 12] = [
    "Ocak", "Şubat", "Mart", "Nisan", "Mayıs", "Haziran", "Temmuz", "Ağustos", "Eylül", "Ekim", "Kasım", "Aralık",
];
const GUNLER: [&str; 7] = ["Pazartesi", "Salı", "Çarşamba", "Perşembe", "Cuma", "Cumartesi", "Pazar"];

// ---------------------------------------------------------------------------
// Takvim
// ---------------------------------------------------------------------------

/// 1970-01-01'den bu yana gun sayisi.
pub(crate) fn gun_no((y, a, g): Tarih) -> i64 {
    let y = y as i64 - (a <= 2) as i64;
    let cag = y.div_euclid(400);
    let yc = y - cag * 400;
    let ay = (a as i64 + 9) % 12;
    let yg = (153 * ay + 2) / 5 + g as i64 - 1;
    cag * 146_097 + yc * 365 + yc / 4 - yc / 100 + yg - 719_468
}

pub(crate) fn gunden_tarih(gun: i64) -> Tarih {
    let z = gun + 719_468;
    let cag = z.div_euclid(146_097);
    let cg = z - cag * 146_097;
    let yc = (cg - cg / 1460 + cg / 36_524 - cg / 146_096) / 365;
    let yg = cg - (365 * yc + yc / 4 - yc / 100);
    let am = (5 * yg + 2) / 153;
    let g = (yg - (153 * am + 2) / 5 + 1) as u32;
    let a = if am < 10 { am + 3 } else { am - 9 } as u32;
    ((yc + cag * 400 + (a <= 2) as i64) as i32, a, g)
}

fn gecerli((y, a, g): Tarih) -> bool {
    (1..=12).contains(&a) && (1..=31).contains(&g) && gunden_tarih(gun_no((y, a, g))) == (y, a, g)
}

/// "2026-12-22 08:15" -> (tarih, saat).
fn damga_coz(damga: &str) -> Option<(Tarih, u32)> {
    let (t, s) = damga.split_once(' ')?;
    let mut p = t.split('-');
    let tarih = (p.next()?.parse().ok()?, p.next()?.parse().ok()?, p.next()?.parse().ok()?);
    Some((tarih, s.split(':').next()?.parse().ok()?)).filter(|(t, _)| gecerli(*t))
}

/// Yerel saatin UTC'den farki (saniye), ceyrek saate yuvarlanmis.
fn yerel_fark() -> i64 {
    let simdi = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs()) as i64;
    let damga = crate::sesnot::simdi_zaman_damgasi();
    let Some((tarih, saat)) = damga_coz(&damga) else { return 0 };
    let dk: i64 = damga.rsplit(':').next().and_then(|d| d.parse().ok()).unwrap_or(0);
    let yerel = gun_no(tarih) * 86_400 + saat as i64 * 3600 + dk * 60;
    ((yerel - simdi) as f64 / 900.0).round() as i64 * 900
}

// ---------------------------------------------------------------------------
// Metindeki tarihler
// ---------------------------------------------------------------------------

/// Yazildigi haliyle tarih; ay ya da yil eksik olabilir.
#[derive(Clone, Copy)]
struct Yazili {
    g: u32,
    a: Option<u32>,
    y: Option<i32>,
}

#[derive(Debug, PartialEq)]
struct Bulgu {
    bas: i64,
    son: i64,
    yer: Range<usize>,
}

fn rakamlar(s: &str) -> (&str, &str) {
    s.split_at(s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len()))
}

fn kelime_sonu(s: &str) -> usize {
    s.find(|c: char| !c.is_alphabetic()).unwrap_or(s.len())
}

fn ay_adi(kelime: &str) -> Option<u32> {
    const KOKLER: [&str; 12] =
        ["oca", "subat", "mart", "nisan", "mayis", "haziran", "temmuz", "agusto", "eylul", "ekim", "kasim", "arali"];
    let k = fold(kelime);
    let i = KOKLER.iter().position(|x| k.starts_with(x))?;
    // "Araligin", "Ocakta" olur; "martilar" olmaz.
    (k.len() >= 4 && k.len() <= fold(AYLAR[i]).len() + 3).then_some(i as u32 + 1)
}

fn gun_adi_mi(kelime: &str) -> bool {
    matches!(
        fold(kelime).as_str(),
        "pazartesi" | "sali" | "carsamba" | "persembe" | "cuma" | "cumartesi" | "pazar" | "pzt" | "sal" | "car"
            | "per" | "pers" | "cum" | "cmt" | "paz"
    )
}

/// `s` basindaki tarihi ve uzunlugunu verir.
fn yazili_tarih(s: &str) -> Option<(Yazili, usize)> {
    let bitti = |k: &str| !k.starts_with(|c: char| c.is_alphanumeric());
    let (r1, k1) = rakamlar(s);
    if r1.len() == 4 {
        let (r2, k2) = rakamlar(k1.strip_prefix('-')?);
        let (r3, k3) = rakamlar(k2.strip_prefix('-')?);
        if r2.len() != 2 || r3.len() != 2 || !bitti(k3) {
            return None;
        }
        let t = (r1.parse().ok()?, r2.parse().ok()?, r3.parse().ok()?);
        return gecerli(t).then_some((Yazili { g: t.2, a: Some(t.1), y: Some(t.0) }, s.len() - k3.len()));
    }
    if r1.is_empty() || r1.len() > 2 {
        return None;
    }
    let g: u32 = r1.parse().ok()?;
    if let Some(ayrac) = k1.chars().next().filter(|c| matches!(c, '.' | '/')) {
        let (r2, k2) = rakamlar(&k1[1..]);
        let a: u32 = r2.parse().ok().filter(|_| r2.len() <= 2)?;
        if let Some(k) = k2.strip_prefix(ayrac) {
            let (r3, k3) = rakamlar(k);
            if !r3.is_empty() {
                let y: i32 = match r3.len() {
                    4 => r3.parse().ok()?,
                    2 => 2000 + r3.parse::<i32>().ok()?,
                    _ => return None,
                };
                return (gecerli((y, a, g)) && bitti(k3))
                    .then_some((Yazili { g, a: Some(a), y: Some(y) }, s.len() - k3.len()));
            }
        }
        // "10.1" bolum numarasi, "1/12" kesir olabilir.
        let olur = ayrac == '.' && r2.len() == 2 && gecerli((2024, a, g)) && bitti(k2);
        return olur.then_some((Yazili { g, a: Some(a), y: None }, s.len() - k2.len()));
    }
    let k = k1.trim_start_matches([' ', '\u{a0}']);
    let son = kelime_sonu(k);
    if k.len() == k1.len() || son == 0 {
        return None;
    }
    let a = ay_adi(&k[..son]).filter(|a| gecerli((2024, *a, g)))?;
    let k = &k[son..];
    let (r3, k3) = rakamlar(k.trim_start());
    if r3.len() == 4 && r3.starts_with("20") && bitti(k3) {
        let y = r3.parse().ok()?;
        return gecerli((y, a, g)).then_some((Yazili { g, a: Some(a), y: Some(y) }, s.len() - k3.len()));
    }
    Some((Yazili { g, a: Some(a), y: None }, s.len() - k.len()))
}

/// Tarihten sonraki "'de" ekini ve gun adini gecer.
fn ek_gec(s: &str) -> usize {
    let mut n = 0;
    if let Some(k) = s.strip_prefix(['\'', '’']) {
        n = s.len() - k.len() + kelime_sonu(k);
    }
    let k = s[n..].trim_start();
    let son = kelime_sonu(k);
    if son > 0 && gun_adi_mi(&k[..son]) {
        n = s.len() - k.len() + son;
    }
    n
}

fn tire_gec(s: &str) -> Option<&str> {
    s.trim_start().strip_prefix(['-', '–', '—']).map(str::trim_start)
}

/// Yili yazilmamis araligi bugune en yakin yila koyar.
fn yerlestir(b: Yazili, s: Yazili, bugun: i64) -> Option<(i64, i64)> {
    let (sa, ba) = (s.a?, b.a.or(s.a)?);
    // Yil gecisi: 28 Aralik - 7 Ocak.
    let gecis = ((ba, b.g) > (sa, s.g)) as i32;
    let kur = |y: i32| {
        let (bt, st) = ((y, ba, b.g), (y + gecis, sa, s.g));
        (gecerli(bt) && gecerli(st)).then(|| (gun_no(bt), gun_no(st)))
    };
    if let Some(y) = b.y.or(s.y.map(|y| y - gecis)) {
        return kur(y);
    }
    let bu_yil = gunden_tarih(bugun).0;
    (bu_yil - 1..=bu_yil + 1)
        .filter_map(kur)
        .min_by_key(|(b, s)| if bugun < *b { b - bugun } else { (bugun - s).max(0) })
}

fn tarihler(metin: &str, bugun: i64, yilsiz_olur: bool) -> Vec<Bulgu> {
    let mut v = Vec::new();
    let mut i = 0;
    while let Some(d) = metin[i..].find(|c: char| c.is_ascii_digit()) {
        let bas = i + d;
        let kalan = &metin[bas..];
        i = bas + rakamlar(kalan).0.len();
        let mut once = metin[..bas].chars().rev();
        let (o1, o2) = (once.next(), once.next());
        let bitisik = o1.is_some_and(|c| c.is_alphanumeric() || matches!(c, '.' | ',' | '/' | '\\' | '_' | ':'))
            || (o1.is_some_and(|c| matches!(c, '-' | '–')) && o2.is_some_and(char::is_alphanumeric));
        if bitisik || fold(&metin[..bas]).ends_with("saat") {
            continue;
        }
        // "28.12 15.05": tarihin hemen ardindaki GG.AA saattir.
        let ardinda = v.last().is_some_and(|b: &Bulgu| metin[b.yer.end..bas].trim().is_empty());
        if ardinda && saat_bul(kalan).is_some_and(|(_, y)| y.start == 0) {
            continue;
        }
        let (ilk, mut boy) = match yazili_tarih(kalan) {
            Some(x) => x,
            None => {
                // "11-16 Ocak", "22-24.12": ay yalniz sonda.
                let (r, k) = rakamlar(kalan);
                match r.parse::<u32>() {
                    Ok(g) if r.len() <= 2 && (1..=31).contains(&g) && tire_gec(k).is_some() => {
                        (Yazili { g, a: None, y: None }, r.len())
                    }
                    _ => continue,
                }
            }
        };
        if ilk.a.is_some() {
            boy += ek_gec(&kalan[boy..]);
        }
        let mut son = ilk;
        if let Some(k) = tire_gec(&kalan[boy..]) {
            if let Some((s, n)) = yazili_tarih(k) {
                son = s;
                boy = kalan.len() - k.len() + n;
                boy += ek_gec(&kalan[boy..]);
            }
        }
        if son.a.is_none() || (!yilsiz_olur && ilk.y.or(son.y).is_none()) {
            continue;
        }
        if let Some((b, s)) = yerlestir(ilk, son, bugun) {
            // Aylar suren aralik sinav/teslim gunu degildir.
            if s - b <= 45 {
                v.push(Bulgu { bas: b, son: s, yer: bas..bas + boy });
            }
        }
        i = bas + boy;
    }
    v
}

/// "15.00–17.00" ya da "15:00": baslangic dakikasi ve metindeki yeri.
fn saat_bul(metin: &str) -> Option<(u32, Range<usize>)> {
    let oku = |s: &str| -> Option<(u32, usize)> {
        let (r1, k1) = rakamlar(s);
        let (r2, k2) = rakamlar(k1.strip_prefix(['.', ':'])?);
        let (s1, d) = (r1.parse::<u32>().ok()?, r2.parse::<u32>().ok()?);
        (r1.len() <= 2 && r2.len() == 2 && s1 < 24 && d < 60 && !k2.starts_with(|c: char| c.is_alphanumeric()))
            .then_some((s1 * 60 + d, s.len() - k2.len()))
    };
    let mut i = 0;
    while let Some(d) = metin[i..].find(|c: char| c.is_ascii_digit()) {
        let bas = i + d;
        let kalan = &metin[bas..];
        i = bas + rakamlar(kalan).0.len();
        if metin[..bas].ends_with(|c: char| c.is_alphanumeric() || matches!(c, '.' | ',' | '/')) {
            continue;
        }
        if let Some((dk, mut boy)) = oku(kalan) {
            if let Some(k) = tire_gec(&kalan[boy..]) {
                if let Some((_, n)) = oku(k) {
                    boy = kalan.len() - k.len() + n;
                }
            }
            return Some((dk, bas..bas + boy));
        }
    }
    None
}

// ---------------------------------------------------------------------------
// Notlardan olay cikarma
// ---------------------------------------------------------------------------

struct Olay {
    bas: i64,
    son: i64,
    saat: Option<u32>,
    ad: String,
    kelimeler: Vec<String>,
    tur: Option<&'static str>,
    /// Kendi satirinda ders/is adi var mi; yoksa ad baslikdan ya da dosyadan gelir.
    konulu: bool,
}

fn kelimelere(s: &str) -> Vec<String> {
    fold(s).split(|c: char| !c.is_alphanumeric()).filter(|k| !k.is_empty()).map(String::from).collect()
}

/// Metindeki olay turu: ekranda yazilacak ad.
fn tur(s: &str) -> Option<&'static str> {
    let k = kelimelere(s);
    for (i, w) in k.iter().enumerate() {
        let sonraki = k.get(i + 1).map_or("", String::as_str);
        match w.as_str() {
            w if w.starts_with("final") && !w.starts_with("finalis") && !w.starts_with("finaliz") => return Some("final"),
            w if w.starts_with("vize") => return Some("vize"),
            w if w.starts_with("quiz") => return Some("quiz"),
            w if w.starts_with("sinav") => return Some("sınav"),
            w if w.starts_with("teslim") => return Some("teslim"),
            w if w.starts_with("randevu") => return Some("randevu"),
            "son" if matches!(sonraki, "gun" | "gunu") => return Some("son gün"),
            "son" if sonraki.starts_with("yukleme") => return Some("son yükleme"),
            _ => {}
        }
    }
    None
}

fn iceriyor(s: &str, kokler: &[&str]) -> bool {
    kelimelere(s).iter().any(|w| kokler.iter().any(|k| w.starts_with(k)))
}

/// Ders ya da is adi tasiyan sozcukler ("final", "saat", "2" gibi genel olanlar haric).
fn konu_kelimeleri(s: &str) -> Vec<String> {
    const GENEL: &[&str] = &[
        "ara", "arasi", "iki", "son", "gun", "gunu", "saat", "yukleme", "yeri", "yer", "tarih", "tarihi", "bakilacak", "ile", "icin",
        "donem", "donemi", "ici", "ilk", "yarin", "bugun", "amfi", "derslik", "salon", "sinif", "sinifi", "kat", "blok",
    ];
    kelimelere(s)
        .into_iter()
        .filter(|w| w.chars().count() >= 3 && !w.chars().all(|c| c.is_ascii_digit()))
        .filter(|w| !GENEL.contains(&w.as_str()) && tur(w).is_none() && !gun_adi_mi(w) && ay_adi(w).is_none())
        .collect()
}

/// Ustu cizili metni ve Markdown isaretlerini atar; baglantinin gorunen adini birakir.
fn sadelestir(satir: &str) -> String {
    let mut s = String::new();
    for (i, p) in satir.split("~~").enumerate() {
        // Kapanmayan "~~" ustu cizili sayilmaz.
        if i % 2 == 0 || i == satir.matches("~~").count() {
            s.push_str(p);
        }
    }
    while let Some(b) = s.find("[[") {
        let Some(n) = s[b..].find("]]") else { break };
        let ic = s[b + 2..b + n].to_string();
        // Yol iceren takma adsiz baglanti ad degil gonderme ("→ [[Proje/Okul]]").
        let yalin = if ic.contains('/') { "" } else { ic.split('#').next().unwrap_or("") };
        let ad = ic.split_once('|').map_or(yalin, |(_, a)| a);
        s.replace_range(b..b + n + 2, ad);
    }
    while let Some(o) = s.find("](") {
        let (Some(b), Some(n)) = (s[..o].rfind('['), s[o..].find(')')) else { break };
        let ad = s[b + 1..o].to_string();
        s.replace_range(b..o + n + 1, &ad);
    }
    s.replace(['*', '`', '→'], "").trim().to_string()
}

/// Nokta ve buyuk harfle ayrilan cumleler; "2. ara", "28.12. Pzt" bolunmez.
fn cumleler(s: &str) -> Vec<&str> {
    let mut v = Vec::new();
    let mut bas = 0;
    for (i, _) in s.match_indices(['.', '!', '?']) {
        let kalan = &s[i + 1..];
        let yeni = kalan.starts_with(' ') && kalan.trim_start().starts_with(char::is_uppercase);
        let sonraki = &kalan.trim_start()[..kelime_sonu(kalan.trim_start())];
        // "2. Ara sinav" sira sayisidir; "15.00. Yer" ise cumle sonu.
        let once = s[..i].rsplit(' ').next().unwrap_or("");
        let sira = once.ends_with(|c: char| c.is_ascii_digit()) && !once.contains(['.', ':']);
        if yeni && !sira && !gun_adi_mi(sonraki) {
            v.push(&s[bas..=i]);
            bas = i + 1;
        }
    }
    v.push(&s[bas..]);
    v
}

/// Virgulle siralanmis tarihleri ayirir; tarihsiz parca oncekine katilir.
fn virgulden_bol(s: &str, bugun: i64) -> Vec<String> {
    if tarihler(s, bugun, true).len() < 2 {
        return vec![s.to_string()];
    }
    let mut v: Vec<String> = Vec::new();
    for p in s.split(", ") {
        let yeni = !tarihler(p, bugun, true).is_empty();
        match v.last_mut() {
            Some(o) if !yeni || tarihler(o, bugun, true).is_empty() => {
                o.push_str(", ");
                o.push_str(p);
            }
            _ => v.push(p.to_string()),
        }
    }
    v
}

fn toparla(s: &str) -> String {
    let s = s.replace("()", " ").replace("( ", "(").replace(" )", ")");
    let kirp = |c: char| c.is_whitespace() || matches!(c, ',' | ';' | ':' | '-' | '–' | '—' | '.' | '+');
    let mut h: Vec<&str> = s.split('·').map(|p| p.trim_matches(kirp)).filter(|p| !p.is_empty()).collect();
    // Tablodaki "bakilacak" gibi bos hucreler.
    if h.iter().any(|p| !konu_kelimeleri(p).is_empty()) {
        h.retain(|p| !konu_kelimeleri(p).is_empty() || tur(p).is_some());
    }
    let s = h.join(" · ");
    let s = s.split_whitespace().filter(|k| fold(k) != "saat").collect::<Vec<_>>().join(" ");
    s.replace(" ,", ",").replace(" :", ":").replace(",,", ",")
}

fn kisalt(s: &str, en_cok: usize) -> String {
    if s.chars().count() <= en_cok {
        return s.to_string();
    }
    let k: String = s.chars().take(en_cok).collect();
    format!("{}…", k.rsplit_once(' ').map_or(k.as_str(), |(a, _)| a).trim_end_matches([',', ';', ':', ' ']))
}

/// Bir satirin (ya da tablo satirinin) cevresi.
struct Baglam<'a> {
    bugun: i64,
    yilsiz_olur: bool,
    dosya: &'a str,
    baslik: &'a str,
    /// Turu kendi yazmayan parca icin ust satirdan/basliktan gelen tur.
    miras: Option<&'static str>,
}

/// Bugunun tarihini tasiyan "(Ali, 2026-12-22)" ya da "bugun yazildi" gibi kayitlar randevu degildir.
fn gunluk_kaydi(parca: &str, b: &Bulgu) -> bool {
    let iso = parca[b.yer.clone()].contains('-');
    let once = parca[..b.yer.start].trim();
    let parantezde = once.rfind('(') > once.rfind(')');
    // Yalniz -di eki yetmez: "saati", "toplantı", "görüntü" fiil degildir.
    const FIIL: &[&str] = &["ildi", "uldu", "indi", "undu", "endi", "andi", "yazdi", "yapti", "soyledi", "konustu", "bitti", "oldu"];
    let gecmis = b.bas == b.son
        && kelimelere(parca).iter().any(|w| FIIL.iter().any(|e| w.ends_with(e)) && !matches!(w.as_str(), "simdi" | "kendi" | "ikindi" | "efendi"));
    gecmis || (iso && parantezde)
}

fn parca_isle(parca: &str, bas_soz: &str, b: &Baglam, cikan: &mut Vec<Olay>) {
    let Some(t) = tur(parca).or(tur(bas_soz)).or(b.miras) else { return };
    // Mazeret ve butunleme herkes icin degil; plan satiri da sinav gunu degil.
    let eler = ["iptal", "mazeret", "butunleme", "gecti", "tamamlandi"];
    if iceriyor(parca, &eler)
        || iceriyor(bas_soz, &eler)
        || kelimelere(parca).iter().any(|w| matches!(w.as_str(), "plan" | "plani" | "planina" | "planinda"))
        || (iceriyor(parca, &["arasi"]) && !parca.contains(['–', '-']))
        || fold(parca).contains("teslim edildi")
        || fold(parca).contains("teslim ettim")
    {
        return;
    }
    let mut bulgular = tarihler(parca, b.bugun, b.yilsiz_olur);
    let yerler: Vec<_> = bulgular.iter().map(|x| x.yer.clone()).collect();
    if iceriyor(parca, &["ertelen", "kaydirildi"]) && bulgular.len() > 1 {
        bulgular.drain(..bulgular.len() - 1);
    }
    bulgular.retain(|x| {
        x.son >= b.bugun && x.bas <= b.bugun + UFUK_GUN && (x.bas != b.bugun || !gunluk_kaydi(parca, x))
    });
    if bulgular.is_empty() {
        return;
    }
    let mut metin = parca.to_string();
    for y in yerler.into_iter().rev() {
        metin.replace_range(y, "");
    }
    let saat = saat_bul(&metin).map(|(dk, y)| {
        metin.replace_range(y, "");
        dk
    });
    let mut ad = toparla(&metin);
    // Uzun duzyazida gecen aralik ya da miras tur sinav gunu degildir.
    let uzun = ad.chars().count() > 90;
    let aralik = bulgular.iter().any(|x| x.bas != x.son);
    let kendi = tur(parca).or(tur(bas_soz)).is_some();
    if (uzun && (aralik || !kendi)) || (aralik && !kendi) {
        return;
    }
    let bas_soz = toparla(bas_soz);
    let govdede = !konu_kelimeleri(&ad).is_empty();
    let bas_sozde = !konu_kelimeleri(&bas_soz).is_empty();
    let konulu = govdede || bas_sozde;
    if !bas_soz.is_empty() && !(govdede && bas_sozde) {
        ad = if ad.is_empty() { bas_soz } else { format!("{bas_soz}: {ad}") };
    }
    // Tarih araligi ("Finaller 28 Aralik - 7 Ocak") tek basina anlamli.
    if konu_kelimeleri(&ad).is_empty() && bulgular.iter().any(|x| x.bas == x.son) {
        let ust = b.baslik.split(" (").next().unwrap_or("").trim();
        let ust = if konu_kelimeleri(ust).is_empty() { b.dosya } else { ust };
        ad = if ad.is_empty() { ust.to_string() } else { format!("{ust}: {ad}") };
    }
    let mut ad = kisalt(&ad, 90);
    if tur(&ad).is_none() {
        ad = format!("{ad} ({t})");
    }
    let kelimeler = konu_kelimeleri(&ad);
    cikan.extend(bulgular.iter().map(|x| Olay {
        bas: x.bas,
        son: x.son,
        saat,
        ad: ad.clone(),
        kelimeler: kelimeler.clone(),
        tur: tur(&ad),
        konulu,
    }));
}

fn nottan_olaylar(metin: &str, dosya: &str, bugun: i64, yilsiz_olur: bool, cikan: &mut Vec<Olay>) {
    let mut baslik = String::new();
    let mut tablo: Option<String> = None;
    let mut kod = false;
    for ham in metin.lines() {
        let s = ham.trim();
        if s.starts_with("```") || s.starts_with("~~~") {
            kod = !kod;
            continue;
        }
        if kod || s.is_empty() {
            tablo = None;
            continue;
        }
        let basligi_mi = s.starts_with('#') && s.trim_start_matches('#').starts_with(' ');
        if basligi_mi {
            baslik = sadelestir(s.trim_start_matches('#'));
        }
        let plan = |x: &str| iceriyor(x, &["plan", "calisilacak", "iptal"]);
        if s.starts_with('|') {
            let ust = tablo.get_or_insert_with(|| s.to_string());
            let b = Baglam { bugun, yilsiz_olur, dosya, baslik: &baslik, miras: tur(&baslik).or(tur(ust)) };
            if !plan(&baslik) && !plan(ust) {
                let satir = sadelestir(s).split('|').map(str::trim).filter(|h| !h.is_empty()).collect::<Vec<_>>().join(" · ");
                parca_isle(&satir, "", &b, cikan);
            }
            continue;
        }
        tablo = None;
        let govde = s.trim_start_matches(['#', '>', ' ']);
        let isaret = govde.strip_prefix(['-', '*', '+']).filter(|k| k.starts_with(' '));
        let govde = isaret.unwrap_or(govde).trim_start();
        if govde.starts_with("[x]") || govde.starts_with("[X]") || (!basligi_mi && iceriyor(&baslik, &["iptal"])) {
            continue;
        }
        let sade = sadelestir(govde.strip_prefix("[ ]").unwrap_or(govde));
        // "- 2026-12-21: ..." gunluk kaydidir; icindeki tarihler anlatidir.
        if sade.len() > 11 && sade.as_bytes()[10] == b':' && yazili_tarih(&sade).is_some_and(|(_, n)| n == 10) {
            continue;
        }
        for c in cumleler(&sade) {
            // "MAT101 Matematik: vize ...; final ..." -> bas soz her parcaya konu olur.
            let (bas_soz, kalan) = match c.split_once(": ") {
                Some((a, k)) if a.chars().count() <= 80 && tarihler(a, bugun, true).is_empty() => (a.trim(), k),
                // "MAK finalleri (12.12'de okundu): ..."
                Some((a, k)) if a.ends_with(')') && a.find(" (").is_some_and(|i| i <= 80) => {
                    (a.split(" (").next().unwrap_or("").trim(), k)
                }
                _ => ("", c),
            };
            if iceriyor(bas_soz, &["iptal"]) {
                continue;
            }
            let miras = tur(c).or(if isaret.is_some() { tur(&baslik) } else { None });
            let b = Baglam { bugun, yilsiz_olur, dosya, baslik: &baslik, miras };
            for p in kalan.split([';', '·', '•']) {
                for q in virgulden_bol(p, bugun) {
                    parca_isle(&q, bas_soz, &b, cikan);
                }
            }
        }
    }
}

/// Bir dersin ayni gun iki sinavi olmaz: "vize" ile "final" notlardaki etiket farkidir. Sinav ile teslim ayri istir.
fn tur_uyar(a: Option<&str>, b: Option<&str>) -> bool {
    let (Some(a), Some(b)) = (a, b) else { return true };
    let sinav = |t| matches!(t, "final" | "vize" | "quiz" | "sınav");
    let teslim = |t| matches!(t, "teslim" | "son gün" | "son yükleme");
    a == b || (sinav(a) && sinav(b)) || (teslim(a) && teslim(b))
}

fn ayni_olay(a: &Olay, b: &Olay) -> bool {
    // Ders ya da kisi ayirt etmeyen sozler; baska sozu olmayanlar yine bunlarla eslesir.
    const TUR_SOZU: &[&str] = &["odev", "odevi", "proje", "projesi", "rapor", "raporu", "sunum", "sunumu", "doktor", "doktoru", "muayene"];
    let ayirt = |o: &Olay| o.kelimeler.iter().any(|w| !TUR_SOZU.contains(&w.as_str()));
    let ortak: &[&str] = if ayirt(a) && ayirt(b) { TUR_SOZU } else { &[] };
    (a.bas, a.son) == (b.bas, b.son)
        && (a.saat == b.saat || a.saat.is_none() || b.saat.is_none())
        && tur_uyar(a.tur, b.tur)
        && (a.kelimeler.is_empty()
            || b.kelimeler.is_empty()
            || a.kelimeler.iter().filter(|x| !ortak.contains(&x.as_str())).any(|x| b.kelimeler.iter().any(|y| x.starts_with(y.as_str()) || y.starts_with(x.as_str()))))
}

/// Ayni sinav birkac notta yazilidir: tek satira indirir, en okunur adi tutar.
fn birlestir(olaylar: Vec<Olay>) -> Vec<Olay> {
    let puan = |o: &Olay| {
        let okunur = o.kelimeler.iter().any(|w| !w.contains(|c: char| c.is_ascii_digit()));
        (okunur, o.saat.is_some(), std::cmp::Reverse(o.ad.chars().count()))
    };
    let mut v: Vec<Olay> = Vec::new();
    for mut o in olaylar {
        while let Some(i) = v.iter().position(|x| ayni_olay(x, &o)) {
            let x = v.swap_remove(i);
            let (mut iyi, diger) = if puan(&x) >= puan(&o) { (x, o) } else { (o, x) };
            iyi.saat = iyi.saat.or(diger.saat);
            iyi.kelimeler.extend(diger.kelimeler);
            iyi.konulu |= diger.konulu;
            o = iyi;
        }
        v.push(o);
    }
    // "28 Aralik: final donemi", ayni gunun adli sinavi varken bir sey soylemez.
    let adli: Vec<i64> = v.iter().filter(|o| o.konulu).map(|o| o.bas).collect();
    v.retain(|o| o.konulu || o.bas != o.son || !adli.contains(&o.bas));
    // Ayni gun biten iki konusuz aralik ("final donemi", "finaller") tek seydir; dar olani kalir.
    let araliklar: Vec<(i64, i64)> = v.iter().filter(|o| !o.konulu && o.bas != o.son).map(|o| (o.bas, o.son)).collect();
    v.retain(|o| o.konulu || !araliklar.iter().any(|(b, s)| *s == o.son && *b > o.bas));
    v.sort_by(|a, b| (a.bas, a.saat, &a.ad).cmp(&(b.bas, b.saat, &b.ad)));
    v
}

fn gun_yaz(gun: i64, gun_adiyla: bool) -> String {
    let (_, a, g) = gunden_tarih(gun);
    let ay = AYLAR[a as usize - 1];
    if gun_adiyla {
        format!("{g} {ay} {}", GUNLER[(gun + 3).rem_euclid(7) as usize])
    } else {
        format!("{g} {ay}")
    }
}

fn olay_yaz(o: &Olay, bugun: i64) -> String {
    let mut s = gun_yaz(o.bas, true);
    if o.son > o.bas {
        s += &format!(" – {}", gun_yaz(o.son, false));
    }
    s += &match o.bas - bugun {
        n if n < 0 => ", sürüyor".into(),
        0 => ", bugün".into(),
        1 => ", yarın".into(),
        n => format!(", {n} gün kaldı"),
    };
    s += &format!(": {}", o.ad);
    if let Some(dk) = o.saat {
        s += &format!(", saat {:02}.{:02}", dk / 60, dk % 60);
    }
    s
}

// ---------------------------------------------------------------------------
// Yarim isler
// ---------------------------------------------------------------------------

/// Threads.md "Active Threads" altinda "Açık:" yazan basliklar: (baslik, acik kalan).
fn yarim_isler(threads: &str) -> Vec<(String, String)> {
    let mut v: Vec<(String, String)> = Vec::new();
    let (mut etkin, mut baslik) = (false, String::new());
    for satir in threads.lines() {
        if let Some(b) = satir.strip_prefix("## ") {
            etkin = fold(b).starts_with("active threads");
        } else if let Some(b) = satir.strip_prefix("### ") {
            baslik = sadelestir(b);
        } else if etkin && !baslik.is_empty() && v.last().is_none_or(|(b, _)| *b != baslik) {
            let s = sadelestir(satir);
            let yer = ["Açık:", "AÇIK:", "açık:"].iter().find_map(|a| s.find(a).map(|i| i + a.len()));
            if let Some(i) = yer {
                let acik = cumleler(s[i..].trim())[0].trim().trim_end_matches('.').to_string();
                if !acik.is_empty() {
                    v.push((baslik.clone(), kisalt(&acik, 110)));
                }
            }
        }
    }
    v.truncate(EN_COK_IS);
    v
}

// ---------------------------------------------------------------------------
// Ozet
// ---------------------------------------------------------------------------

pub fn ozet(kok: Option<&Path>, bugun: Tarih, hatirlatmalar: &[Hatirlatma]) -> String {
    ozet_farkla(kok, bugun, hatirlatmalar, yerel_fark())
}

fn ozet_farkla(kok: Option<&Path>, bugun: Tarih, hatirlatmalar: &[Hatirlatma], fark: i64) -> String {
    let bugun = gun_no(bugun);
    let mut bolumler: Vec<String> = Vec::new();
    let (mut olaylar, mut isler) = (Vec::new(), Vec::new());
    for d in kok.map(|k| crate::kasa::md_dosyalari(k, &|| false)).unwrap_or_default() {
        if ["template", "sablon", "arsiv", "archive"].iter().any(|x| fold(&d.goreli).contains(x)) {
            continue;
        }
        let Some(metin) = crate::kasa::not_oku(&d.yol) else { continue };
        let ad = d.yol.file_stem().unwrap_or_default().to_string_lossy();
        let degisim = d.degisim.duration_since(UNIX_EPOCH).map_or(0, |x| x.as_secs() as i64 / 86_400);
        nottan_olaylar(&metin, &ad, bugun, bugun - degisim <= YILSIZ_EN_ESKI_GUN, &mut olaylar);
        if isler.is_empty() && ad == "Threads" {
            isler = yarim_isler(&metin);
        }
    }

    let olaylar = birlestir(olaylar);
    if !olaylar.is_empty() {
        let mut s = "**Yaklaşanlar**".to_string();
        for o in olaylar.iter().take(EN_COK_OLAY) {
            s += &format!("\n- {}", olay_yaz(o, bugun));
        }
        if olaylar.len() > EN_COK_OLAY {
            s += &format!("\n- ve {} tane daha", olaylar.len() - EN_COK_OLAY);
        }
        bolumler.push(s);
    }

    let mut bugunku: Vec<(i64, &str)> = hatirlatmalar
        .iter()
        .map(|h| ((h.tetik_unix.min(i64::MAX as u64 / 2) as i64) + fark, h.mesaj.as_str()))
        .filter(|(t, _)| t.div_euclid(86_400) == bugun)
        .collect();
    bugunku.sort();
    if !bugunku.is_empty() {
        let mut s = "**Bugünkü hatırlatıcılar**".to_string();
        for (t, m) in bugunku.iter().take(EN_COK_HATIRLATMA) {
            let dk = t.rem_euclid(86_400) / 60;
            s += &format!("\n- {:02}.{:02}: {}", dk / 60, dk % 60, kisalt(m, 110));
        }
        if bugunku.len() > EN_COK_HATIRLATMA {
            s += &format!("\n- ve {} tane daha", bugunku.len() - EN_COK_HATIRLATMA);
        }
        bolumler.push(s);
    }

    if !isler.is_empty() {
        let satirlar: Vec<_> = isler.iter().map(|(b, a)| format!("\n- {b}: {a}")).collect();
        bolumler.push(format!("**Yarım işler**{}", satirlar.concat()));
    }
    bolumler.join("\n\n")
}

/// Sabah (04-13) ilk acilista ozeti verir; ayni gun ikinci kez vermez.
/// `acik`: `Ayarlar::sabah_ozeti`.
pub fn acilista_goster(acik: bool, kok: Option<&Path>, hatirlatmalar: impl Fn() -> Vec<Hatirlatma>) -> Option<String> {
    if !acik {
        return None;
    }
    let durum = crate::veri_klasoru_yolu()?.join("Ajan").join("sabah.txt");
    goster_yoldan(&durum, &crate::sesnot::simdi_zaman_damgasi(), &|gun| ozet(kok, gun, &hatirlatmalar()))
}

/// Istek uzerine bugunun ozeti.
pub fn simdiki(kok: Option<&Path>, hatirlatmalar: &[Hatirlatma]) -> String {
    damga_coz(&crate::sesnot::simdi_zaman_damgasi()).map_or(String::new(), |(gun, _)| ozet(kok, gun, hatirlatmalar))
}

fn goster_yoldan(durum: &PathBuf, simdi: &str, uret: &dyn Fn(Tarih) -> String) -> Option<String> {
    let (gun, saat) = damga_coz(simdi)?;
    if !(6..13).contains(&saat) {
        return None;
    }
    let damga = simdi.split(' ').next()?;
    let _k = crate::dosya::kilitle(durum);
    if std::fs::read_to_string(durum).is_ok_and(|s| s.trim() == damga) {
        return None;
    }
    let s = uret(gun);
    if s.is_empty() {
        return None;
    }
    // Kaydedilemezse her acilista yinelenirdi.
    if let Err(e) = crate::dosya::atomik_yaz(durum, damga) {
        eprintln!("Sabah özeti durumu yazılamadı: {e}");
        return None;
    }
    Some(s)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kasa::testler::Kasa;

    const BUGUN: Tarih = (2026, 12, 22);

    #[test]
    fn ayni_gunun_farkli_isleri_birlesmez() {
        assert_eq!(olaylar("- MAT101 ödev teslimi 28.12\n- MAT101 final 28.12 saat 10.00").len(), 2);
        assert_eq!(olaylar("- Fizik finali 30.12 Amfi 3 saat 10.00\n- Kimya finali 30.12 Amfi 3").len(), 2);
        assert_eq!(olaylar("- Lineer vizesi 28.12\n- MAT1320 Lineer Cebir finali 28.12 saat 09.00").len(), 1);
        let o = olaylar("- [[Fizik]] finali 28.12\n- [[Kimya]] finali 28.12");
        assert!(o.len() == 2 && o.iter().any(|x| x.contains("Fizik")) && o.iter().any(|x| x.contains("Kimya")), "{o:?}");
    }

    fn olaylar(metin: &str) -> Vec<String> {
        olaylar_gunde(metin, BUGUN)
    }

    fn olaylar_gunde(metin: &str, gun: Tarih) -> Vec<String> {
        let (mut v, bugun) = (Vec::new(), gun_no(gun));
        nottan_olaylar(metin, "Okul", bugun, true, &mut v);
        birlestir(v).iter().map(|o| olay_yaz(o, bugun)).collect()
    }

    #[test]
    fn takvim_dogru() {
        assert_eq!(gun_no((1970, 1, 1)), 0);
        for t in [(2024, 2, 29), (2026, 12, 31), (2027, 1, 1), (2000, 3, 1)] {
            assert_eq!(gunden_tarih(gun_no(t)), t);
        }
        assert!(!gecerli((2026, 2, 29)) && !gecerli((2026, 0, 1)));
        assert_eq!(gun_yaz(gun_no((2026, 12, 28)), true), "28 Aralık Pazartesi");
    }

    #[test]
    fn tarih_bicimleri() {
        let b = gun_no(BUGUN);
        let coz = |s: &str| {
            tarihler(s, b, true).iter().map(|x| (gunden_tarih(x.bas), gunden_tarih(x.son))).collect::<Vec<_>>()
        };
        let a28 = (2026, 12, 28);
        for s in ["2026-12-28", "28.12.2026", "28.12", "28/12/2026", "28 Aralık", "28 aralık'ta", "28 ARALIK 2026", "28 Aralıkta"] {
            assert_eq!(coz(&format!("final {s} günü")), [(a28, a28)], "{s}");
        }
        let o7 = (2027, 1, 7);
        for s in ["28 Aralık – 7 Ocak", "28 Aralık Pazartesi - 7 Ocak Perşembe", "28.12–07.01", "28.12.2026 - 07.01.2027", "28 Aralık - 7 Ocak 2027"] {
            assert_eq!(coz(s), [(a28, o7)], "{s}");
        }
        assert_eq!(coz("11–16 Ocak"), [((2027, 1, 11), (2027, 1, 16))]);
        assert_eq!(coz("22–24.12'de"), [(BUGUN, (2026, 12, 24))]);
        for s in ["15.00–17.00", "09.00-10.10", "saat 10.12", "konu 10.1", "V20.12", "3.12.7", "31.02", "6. Aralık", "1/12", "B1-28.12"] {
            assert_eq!(coz(s), [], "{s}");
        }
    }

    #[test]
    fn yil_gecisi() {
        assert_eq!(olaylar("Lineer finali 04.01 saat 09.00"), ["4 Ocak Pazartesi, 13 gün kaldı: Lineer finali, saat 09.00"]);
        // Yeni yilda gecen yilin 28 Aralik'i bir yil sonrasi sayilmaz.
        assert!(olaylar_gunde("Fizik finali 28.12", (2027, 1, 2)).is_empty());
        assert_eq!(
            olaylar_gunde("Finaller 28 Aralık – 7 Ocak", (2027, 1, 2)),
            ["28 Aralık Pazartesi – 7 Ocak, sürüyor: Finaller"]
        );
    }

    #[test]
    fn olaylar_cikar_ve_adlandirir() {
        assert_eq!(
            olaylar("## FIZ1 Fizik sınavları (site, 2026-12-08'de okundu)\n- 1. ara sınav: 16.11.2026\n- Final: 30.12.2026 Çar 13.00–15.00\n- Mazeret: 24.12.2026\n"),
            ["30 Aralık Çarşamba, 8 gün kaldı: FIZ1 Fizik sınavları: Final, saat 13.00"]
        );
        assert_eq!(
            olaylar("- **MAT1 Matematik:** 2. ara sınav 10.12; mazeret 23.12 Çar; **final 28.12.2026 Pzt 15.00–17.00**; bütünleme 02.01."),
            ["28 Aralık Pazartesi, 6 gün kaldı: MAT1 Matematik: final, saat 15.00"]
        );
        assert_eq!(
            olaylar("**Finaller 28 Aralık – 7 Ocak, bütünleme 2–4 Ocak.**"),
            ["28 Aralık Pazartesi – 7 Ocak, 6 gün kaldı: Finaller"]
        );
        assert_eq!(
            olaylar("Fizik finali: 30.12.2026 Çar 13.00–15.00. Beş sınav incelendi."),
            ["30 Aralık Çarşamba, 8 gün kaldı: Fizik finali, saat 13.00"]
        );
        assert_eq!(olaylar("Son yükleme 23 Aralık 17.00"), ["23 Aralık Çarşamba, yarın: Okul: Son yükleme, saat 17.00"]);
        assert_eq!(olaylar("- [ ] Diş randevusu 22.12 14:30"), ["22 Aralık Salı, bugün: Diş randevusu, saat 14.30"]);
        assert_eq!(
            olaylar("## Sınavlar\n| Gün | Saat | Ders |\n|---|---|---|\n| 29.12 Sal | 12.00 | Tarih Felsefesi |"),
            ["29 Aralık Salı, 7 gün kaldı: Tarih Felsefesi (sınav), saat 12.00"]
        );
    }

    #[test]
    fn bugunun_isi_fiil_sanilip_dusmez() {
        for s in ["- Fizik final saati 22.12 13.00", "- Görüntü işleme finali 22.12", "- Proje toplantı teslimi 22.12"] {
            assert_eq!(olaylar(s).len(), 1, "{s}: {:?}", olaylar(s));
        }
        assert!(olaylar("Fizik finali 22.12 nota eklendi").is_empty());
    }

    #[test]
    fn tarihten_sonraki_noktali_saat_tarih_degil() {
        for s in ["Fizik finali 28.12 15.05", "Fizik finali 28.12 05.01–06.01"] {
            let o = olaylar(s);
            assert!(o.len() == 1 && o[0].contains("28 Aralık"), "{s}: {o:?}");
        }
        assert!(olaylar("Fizik finali 28.12 15.05")[0].contains("15.05"));
        assert_eq!(olaylar("- MAT101 ödev teslimi 28.12\n- FIZ101 ödev teslimi 28.12").len(), 2);
    }

    #[test]
    fn gecmis_iptal_ve_kayit_satirlari_elenir() {
        for s in [
            "Fizik vizesi 08.12",
            "Fizik finali 28.12 iptal",
            "~~Fizik finali 28.12~~",
            "- [x] Rapor teslim 28.12",
            "Rapor 28.12 teslim edildi",
            "Kapı boyası 28.12",
            "Sıkışık yer: 28.12'de iki sınav arası 30 dk",
            "## Sınav\n- Kar yağışı 21–27 Aralık arasında başlar",
            "- 2026-12-21: final planı yazıldı (9 ders, 28.12-06.01)",
            "Fizik finali 28.03",
            "- 2026-12-22: Final kapsamı nota yazıldı",
            "Final kapsamı kesin (Ali, 2026-12-22)",
            "## Günlük plan\n| Gün | Çalışılacak |\n|---|---|\n| 25.12 | eski final süreli |",
            "```\nfinal 28.12\n```",
        ] {
            assert!(olaylar(s).is_empty(), "{s}: {:?}", olaylar(s));
        }
        assert_eq!(olaylar("Fizik finali ~~28.12~~ 30.12"), ["30 Aralık Çarşamba, 8 gün kaldı: Fizik finali"]);
        assert_eq!(olaylar("Fizik finali 28.12'den 30.12'ye ertelendi").len(), 1);
    }

    #[test]
    fn ayni_sinav_bir_kez_yazilir() {
        let v = olaylar(
            "MAK1 Gr2 finali 29.12 Salı 12.00 (A211)\n\n## Sınavlar\n| 29.12 | 12.00 | Etik | A211 |\n| 30.12 | 11.30 | Türkçe |\n| 30.12 | 13.00 | Fizik 1 | bakılacak |\n\
             \nFizik finali 30.12\nFizik 1 finali: 30 Aralık 13.00",
        );
        assert_eq!(v.len(), 3, "{v:?}");
        assert!(v[0].contains("Etik") && v[1].contains("Türkçe") && v[2].contains("Fizik"));
    }

    #[test]
    fn ozet_bolumleri() {
        let k = Kasa::yeni(
            "sabah",
            &[
                ("Okul/Okul.md", "Fizik finali 28.12"),
                ("Eski.md", "Resim finali 29.12"),
                ("Templates/T.md", "Örnek teslim 29.12"),
                (
                    "Z/Threads.md",
                    "# Threads\n## Active Threads\n### Otomat\nDurgun. Açık: motor seçimi, ölçü. Sonra bakılacak. → [[Otomat]]\n### Bitmiş gibi\nBir şey yok.\n\
                     ### B\nAçık: b\n### C\nAçık: c\n### D\nAçık: d\n## Closed Threads\n### E\nAçık: e",
                ),
            ],
        );
        k.eskit("Eski.md", 300);
        let gun = gun_no(BUGUN) as u64 * 86_400;
        let h = |saat: u64, m: &str| Hatirlatma { id: saat, tetik_unix: gun + saat * 3600, mesaj: m.into() };
        // UTC+3: 22.00 UTC yarindir.
        let s = ozet_farkla(Some(&k.0), BUGUN, &[h(22, "yarınki"), h(15, "ilaç")], 3 * 3600);
        assert_eq!(
            s,
            "**Yaklaşanlar**\n- 28 Aralık Pazartesi, 6 gün kaldı: Fizik finali\n\n\
             **Bugünkü hatırlatıcılar**\n- 18.00: ilaç\n\n\
             **Yarım işler**\n- Otomat: motor seçimi, ölçü\n- B: b\n- C: c"
        );
        assert_eq!(ozet(None, BUGUN, &[]), "");
    }

    #[test]
    fn gunde_bir_kez_sabah_gosterilir() {
        let k = Kasa::yeni("durum", &[]);
        let y = k.0.join("sabah.txt");
        let uret = |_: Tarih| "özet".to_string();
        assert_eq!(goster_yoldan(&y, "2026-12-22 05:59", &uret), None);
        assert_eq!(goster_yoldan(&y, "2026-12-22 13:00", &uret), None);
        assert_eq!(goster_yoldan(&y, "2026-12-22 08:00", &|_| String::new()), None);
        // Bos ozet hakki tuketmez; ayni anda acilan surecler bir kez gosterir.
        let n = std::thread::scope(|s| {
            let isler: Vec<_> = (0..6)
                .map(|_| {
                    s.spawn(|| goster_yoldan(&y, "2026-12-22 06:00", &|_| "özet".to_string()).is_some())
                })
                .collect();
            isler.into_iter().map(|i| i.join().unwrap()).filter(|x| *x).count()
        });
        assert_eq!(n, 1);
        assert_eq!(goster_yoldan(&y, "2026-12-23 12:59", &uret).as_deref(), Some("özet"));
        assert!(acilista_goster(false, None, Vec::new).is_none());
    }

    /// Salt okunur: AJAN_DENEME_KASA=C:\Kasa ile, --ignored --nocapture.
    #[test]
    #[ignore]
    fn gercek_sabah() {
        let kok = std::env::var("AJAN_DENEME_KASA").expect("AJAN_DENEME_KASA");
        for gun in [BUGUN, (2026, 12, 30), (2027, 1, 4)] {
            let t = std::time::Instant::now();
            let s = ozet(Some(Path::new(&kok)), gun, &[]);
            println!("\n=== {gun:?} ({:?})\n{s}", t.elapsed());
        }
    }
}
