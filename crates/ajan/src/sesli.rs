//! Mikrofon dugmesi: dinler, yaziya cevirir ve yazilmis istek gibi cubuga verir.
//! Ajan soylenerek sorulana sesli cevap verir (`agiz`). Ses kaydi diske yazilmaz.
use arayuz::Ui;
use guvenlik::fold;
use ortak::{GuardState, StopToken};
use ses::kayit::{dinle_denetimli, Anlik, Ayar, Denetim};
use ses::konus::Soylenen;
use ses::yazi::{Cevrilen, Yazici};
use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard, TryLockError, Weak};
use std::time::{Duration, Instant};

fn sade(metin: &str) -> String {
    fold(metin).trim_matches(|c: char| !c.is_alphanumeric() && !c.is_whitespace()).trim().to_string()
}

/// Kullanici "dur" / "iptal" ("Ajan, dur") dediginde calisan gorevi aninda kesmek icin kontrol.
pub fn dur_komutu_mu(metin: &str) -> bool {
    dur_sozu(metin) || uyandirma_sonrasi(metin, Some(AJAN)).is_some_and(dur_sozu)
}

fn dur_sozu(metin: &str) -> bool {
    matches!(sade(metin).as_str(), "dur" | "durdur" | "iptal" | "iptal et" | "birak" | "kes" | "stop" | "cancel")
}

/// "Kes" hem durdurma hem kesme (Ctrl+X) olabilir.
pub fn kes_mi(metin: &str) -> bool {
    sade(uyandirma_sonrasi(metin, Some(AJAN)).unwrap_or(metin)) == "kes"
}

/// Surekli dinleme (sohbet) modunu sesle kapatma komutlari.
pub fn sohbet_kapat_komutu_mu(metin: &str) -> bool {
    matches!(
        sade(uyandirma_sonrasi(metin, Some(AJAN)).unwrap_or(metin)).as_str(),
        "sohbeti kapat" | "sohbeti bitir" | "dinlemeyi kapat" | "dinlemeyi durdur" | "sessiz ol" | "sus"
    )
}

/// Kucuk harf; `fold`dan farkli olarak "şöyle" ile "söyle"yi, "şu" ile "su"yu ayirir.
fn kucuk(s: &str) -> String {
    s.replace('İ', "i").replace('I', "ı").to_lowercase()
}

/// Cumle devami beklenen bir kalipla mi bitiyor ("şunu yaz", "Ahmet'e mesaj at", "çünkü")? Icerigi belli
/// ("Ahmet'e geliyorum diye mesaj at") ya da tam olan ("Chrome'u aç") komutta false.
pub fn devam_bekler(metin: &str) -> bool {
    const BAGLAC: &[&str] = &["ve", "veya", "yahut", "ama", "fakat", "lakin", "cunku", "ancak", "eger", "yani"];
    const ISARET: &[&str] = &["şu", "şunu", "şunları", "şunlar", "şunlardır", "şudur", "şöyle"];
    const YAZ: &[&str] = &["yaz", "yazsana", "yazin", "yazar", "yazabilir"];
    const FIIL: &[&str] = &[
        "soyle", "soylesene", "soyler", "soyleyebilir", "de", "desene", "der", "ilet", "iletir", "ara", "arat",
        "aratsana", "sor", "sorsana", "sorar", "hatirlat", "hatirlatsana", "hatirlatir",
    ];
    const MESAJ: &[&str] =
        &["at", "atsana", "atar", "atabilir", "atin", "gonder", "gondersene", "gonderir", "gonderebilir"];
    const NOT: &[&str] = &["al", "alsana", "alir", "et", "ekle", "dus"];
    const DOLGU: &[&str] = &[
        "bir", "bi", "kisa", "yeni", "bana", "hemen", "hizlica", "simdi", "once", "ajan", "hey", "tamam", "da", "de",
        "uzerinden", "uygulamasindan", "internette", "internetten",
    ];
    const UYGULAMA: &[&str] =
        &["whatsapp", "vatsap", "instagram", "telegram", "discord", "youtube", "google", "spotify", "chrome", "gmail"];
    const KIME: &[&str] = &[
        "ona", "onlara", "anneme", "babama", "ablama", "abime", "kardesime", "esime", "sevgilime", "arkadasima",
        "hocama", "hocaya", "patrona", "gruba", "sinifa", "herkese", "buraya", "suraya", "oraya", "deftere", "defterine",
    ];

    let m = metin.trim().trim_matches('"').trim();
    if m.ends_with([':', ',']) {
        return true;
    }
    let m = m.trim_end_matches(|c: char| !c.is_alphanumeric());
    // Yalniz son cumlecik: "3.5" ve "x.com" bolunmez.
    let bas = m
        .char_indices()
        .map(|(i, c)| (i + c.len_utf8(), c))
        .filter(|&(i, c)| matches!(c, '.' | '!' | '?' | ';' | ':' | ',') && m[i..].starts_with(char::is_whitespace))
        .last()
        .map_or(0, |(i, _)| i);
    let mut soz: Vec<(String, String)> = m[bas..]
        .split_whitespace()
        .map(|w| w.trim_matches(|c: char| !c.is_alphanumeric()))
        .filter(|w| !w.is_empty())
        .map(|w| (kucuk(w), fold(w).replace('’', "'")))
        .collect();
    while soz.last().is_some_and(|(_, f)| matches!(f.as_str(), "lutfen" | "hadi" | "misin" | "misiniz")) {
        soz.pop();
    }
    let Some((son_ham, son)) = soz.last().map(|(h, f)| (h.as_str(), f.as_str())) else { return false };
    let onceki = soz.len().checked_sub(2).map_or("", |i| soz[i].1.as_str());
    if BAGLAC.contains(&son)
        || ISARET.contains(&son_ham)
        || matches!((onceki, son), ("ya", "da") | ("su", "sekilde"))
        || (son == "ki" && matches!(onceki, "de" | "dedi" | "diyor" | "diyorum" | "soyle" | "yaz" | "sor"))
    {
        return true;
    }

    let mesaj = onceki == "mesaj" && (MESAJ.contains(&son) || YAZ.contains(&son));
    let fiil_boyu = if mesaj || (onceki == "not" && NOT.contains(&son)) {
        2
    } else if YAZ.contains(&son) || FIIL.contains(&son) {
        1
    } else {
        return false;
    };
    let once = &soz[..soz.len() - fiil_boyu];
    let bas = once.iter().rposition(|(_, f)| matches!(f.as_str(), "ve" | "sonra" | "ardindan")).map_or(0, |i| i + 1);
    let once = &once[bas..];
    // Icerik ya cumlede ya da ekranda.
    if once.iter().any(|(_, f)| matches!(f.as_str(), "diye" | "bunu" | "onu" | "bunlari" | "onlari" | "secili")) {
        return false;
    }
    if once.iter().any(|(h, _)| matches!(h.as_str(), "şunu" | "şunları" | "şöyle")) {
        return true;
    }
    let dolgu = |f: &str| DOLGU.contains(&f) || UYGULAMA.iter().any(|u| f.starts_with(u));
    let kime = |f: &str| {
        KIME.contains(&f)
            || f.split_once('\'').is_some_and(|(_, ek)| matches!(ek, "a" | "e" | "ya" | "ye" | "na" | "ne"))
            || (mesaj && f.len() > 2 && f.ends_with(['a', 'e']))
    };
    let once: Vec<&str> = once.iter().map(|(_, f)| f.as_str()).filter(|f| !dolgu(f)).collect();
    // Kisi adi en cok uc sozcuk; oncesi ya da sonrasi varsa icerik soylenmistir.
    match once.iter().rposition(|f| kime(f)) {
        Some(i) => i <= 2 && i + 1 == once.len(),
        None => once.is_empty(),
    }
}

fn devamini_ekle(metin: &str, ek: &str) -> String {
    format!("{} {}", metin.trim_end().trim_end_matches(['.', '…', ',']), ek.trim())
}

/// Is surerken ayarda uyandirma sozcugu yoksa beklenen sozcuk.
const AJAN: &str = "ajan";
/// Konusma tanimanin "Ajan" yerine yazabildikleri (katlanmis).
const AJAN_BENZERI: &[&str] = &["acan", "ajani", "ajans", "ajen"];

/// Uyandirma sozcugu tanimliysa metnin basindan (istege bagli "hey/alo" ile) ayirir.
/// Eslesmezse `None` doner (cevre konusmasi yok sayilir).
pub fn uyandirma_ayikla(metin: &str, uyandirma: Option<&str>) -> Option<String> {
    uyandirma_sonrasi(metin, uyandirma).filter(|k| !k.is_empty()).map(str::to_string)
}

/// Uyandirma sozcugunden sonrasi; yalniz sozcuk soylendiyse bos metin.
fn uyandirma_sonrasi<'a>(metin: &'a str, uyandirma: Option<&str>) -> Option<&'a str> {
    let uy = fold(uyandirma.unwrap_or_default().trim());
    if uy.is_empty() {
        return Some(metin.trim());
    }
    // Orijinal metni noktalama/bosluktan ayirarak sozcuk baslangic indeksleriyle tara.
    let mut parcalar: Vec<(usize, usize, String)> = Vec::new();
    let mut i = 0;
    let bytes = metin.as_bytes();
    while i < bytes.len() {
        let ch = metin[i..].chars().next()?;
        if ch.is_alphanumeric() {
            let bas = i;
            while i < bytes.len() {
                let c = metin[i..].chars().next()?;
                if !c.is_alphanumeric() {
                    break;
                }
                i += c.len_utf8();
            }
            parcalar.push((bas, i, fold(&metin[bas..i])));
        } else {
            i += ch.len_utf8();
        }
    }
    let uy_parcalari: Vec<&str> = uy.split(|c: char| !c.is_alphanumeric()).filter(|p| !p.is_empty()).collect();
    if uy_parcalari.is_empty() {
        return Some(metin.trim());
    }
    if parcalar.len() < uy_parcalari.len() {
        return None;
    }
    // Sozcugun kendisi "hey ajan" olabilir.
    let selam = matches!(parcalar[0].2.as_str(), "hey" | "alo" | "merhaba") && uy_parcalari[0] != parcalar[0].2;
    let baslangic = usize::from(selam);
    if parcalar.len() < baslangic + uy_parcalari.len() {
        return None;
    }
    let tam = uy_parcalari.iter().enumerate().all(|(k, beklenen)| parcalar[baslangic + k].2 == *beklenen);
    if !tam && !(uy == AJAN && AJAN_BENZERI.contains(&parcalar[baslangic].2.as_str())) {
        return None;
    }
    let son_idx = parcalar[baslangic + uy_parcalari.len() - 1].1;
    let kalan = metin[son_idx..]
        .trim_start_matches(|c: char| c.is_whitespace() || matches!(c, ',' | ':' | '.' | '…' | '!' | '?' | ';' | '-'))
        .trim();
    // "Ajans haberleri…", "Açan çiçekler…" cagirma degildir: bozuk sozcukten sonra seslenme ya da net komut aranir.
    if !tam
        && !metin[son_idx..].starts_with([',', '!', ':'])
        && !dur_sozu(kalan)
        && crate::aninda::sinifla(kalan).is_none()
    {
        return None;
    }
    Some(kalan)
}

/// Duyulan metin Ajan'in kendi sesinin yankisi mi: sozcuklerinin cogu soylenende geciyor.
fn yanki_mi(duyulan: &str, soylenen: &str) -> bool {
    let sozcukler = |s: &str| -> Vec<String> {
        fold(s).split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_string).collect()
    };
    let (d, s) = (sozcukler(duyulan), sozcukler(soylenen));
    let ortak = d.iter().filter(|w| s.contains(w)).count();
    !d.is_empty() && ortak * 10 >= d.len() * 6
}

/// Kulaklik sanilan hoparlor: duyulan soz okunanin icinde ayni sirayla geciyor.
fn kesin_yanki(duyulan: &str, soylenen: &str) -> bool {
    let sozcukler = |s: &str| -> Vec<String> {
        fold(s).split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_string).collect()
    };
    let (d, s) = (sozcukler(duyulan), sozcukler(soylenen));
    let ardisik = (0..d.len())
        .flat_map(|i| (0..s.len()).map(move |j| (i, j)))
        .map(|(i, j)| d[i..].iter().zip(&s[j..]).take_while(|(a, b)| a == b).count())
        .max()
        .unwrap_or(0);
    ardisik >= 3 && ardisik * 10 >= d.len() * 6
}

/// Is surerken hoparlorden gelen sozle karisan "dur". Okunan metinde gecen sozcuk sayilmaz.
fn karisik_dur(m: &str, yanki: &str) -> bool {
    let y = fold(yanki);
    let y: Vec<&str> = y.split(|c: char| !c.is_alphanumeric()).collect();
    fold(m).split(|c: char| !c.is_alphanumeric()).any(|w| matches!(w, "dur" | "durdur" | "iptal" | "stop") && !y.contains(&w))
}

/// Ajan konusurken soylenen soz yalniz sesini mi kesiyor? `siki`: is de suruyor, "dur" isi durdurur.
/// `yanki`: hoparlorden gelip kayda karisan metin; "dur" onun icinde gecmiyorsa kullanicinindir.
fn susturur_mu(m: &str, uy: Option<&str>, siki: bool, yanki: Option<&str>) -> bool {
    const SUS: &[&str] = &["sus", "sessiz ol", "yeter", "tamam yeter", "tamam sus"];
    let y = yanki.map(fold);
    let yankida = |w: &str| y.as_deref().is_some_and(|y| y.split(|c: char| !c.is_alphanumeric()).any(|x| x == w));
    let s = sade(uyandirma_sonrasi(m, Some(AJAN)).or_else(|| uyandirma_sonrasi(m, uy)).unwrap_or(m));
    if SUS.contains(&s.as_str()) {
        // "Tamam" okunan metinde gecse de "sus" kullanicinindir.
        return !s.split(' ').any(|w| matches!(w, "sus" | "sessiz" | "yeter") && yankida(w));
    }
    if siki {
        return false;
    }
    let tek = |w: &str| matches!(w, "dur" | "sus" | "yeter" | "stop");
    match yanki {
        None => dur_sozu(&s),
        Some(_) => s.split(|c: char| !c.is_alphanumeric()).any(|w| tek(w) && !yankida(w)),
    }
}

/// Surekli dinlemede duyulan sozden ne yapilacagi.
#[derive(Debug, PartialEq, Eq)]
enum Niyet {
    Dur,
    Kapat,
    Is(String),
    Yok,
}

/// `is_surerken`: yalniz kisa denetim komutu ya da uyandirma sozcuguyle baslayan istek gecer.
/// `soylenen`: kayit sirasinda Ajan'in sesli okudugu metin.
fn niyet_bul(m: &str, uyandirma: Option<&str>, is_surerken: bool, ornek: usize, soylenen: Option<&str>) -> Niyet {
    if soylenen.is_some_and(|s| yanki_mi(m, s)) {
        return Niyet::Yok;
    }
    let denetim = |k: &str| match () {
        // Is yokken "kes" secimi keser (Ctrl+X).
        _ if dur_komutu_mu(k) && (is_surerken || !kes_mi(k)) => Some(Niyet::Dur),
        _ if sohbet_kapat_komutu_mu(k) => Some(Niyet::Kapat),
        _ => None,
    };
    // Uyandirma sozcugu olmadan da durdurulabilir ve kapatilabilir.
    let komut = uyandirma_ayikla(m, uyandirma);
    if let Some(n) = denetim(m).or_else(|| komut.as_deref().and_then(denetim)) {
        // Uzun bir konusmanin (video) icinden tek sozcuk anlasildiysa komut degildir.
        return if is_surerken && ornek > KISA_SOZ { Niyet::Yok } else { n };
    }
    match komut {
        Some(k) if soylenen.is_none() => Niyet::Is(k),
        // Uyandirma sozcugu gecmedi: cevre konusmasi yok sayilir.
        _ => Niyet::Yok,
    }
}

/// Hoparlorden okunurken kaydedilen soz kimin?
#[derive(Debug, PartialEq, Eq)]
enum Karisim {
    Yanki,
    /// Kullanici da konustu ama sozu yankidan ayrilamiyor.
    Karisik,
    Temiz,
}

/// Yanki cogu zaman yanlis yazilir ("yağmurlu" -> "yağmur"): yakin sozcukler de okunandan sayilir.
fn benzer(a: &str, b: &str) -> bool {
    if a == b {
        return true;
    }
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    if a.len().min(b.len()) < 4 {
        return false;
    }
    let mut satir: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut capraz = satir[0];
        satir[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            let yeni = (capraz + usize::from(x != y)).min(satir[j] + 1).min(satir[j + 1] + 1);
            capraz = std::mem::replace(&mut satir[j + 1], yeni);
        }
    }
    satir[b.len()] * 3 <= a.len().max(b.len())
}

fn karisim(duyulan: &str, soylenen: &str) -> Karisim {
    let sozcukler = |s: &str| -> Vec<String> {
        fold(s).split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_string).collect()
    };
    let (d, s) = (sozcukler(duyulan), sozcukler(soylenen));
    let yabanci = d.iter().filter(|w| !s.iter().any(|x| benzer(w, x))).count();
    match () {
        _ if yabanci < 2 => Karisim::Yanki,
        _ if yabanci * 4 >= d.len() * 3 => Karisim::Temiz,
        _ if yabanci * 5 >= d.len() * 2 => Karisim::Karisik,
        _ => Karisim::Yanki,
    }
}

/// Canli modda is surerken "dur" sozun basindaysa da durdurur: "Dur, yanlış oldu". "Durdur, …" ve "iptal, …"
/// noktalama ister: "Durdur müziği" bir istektir.
fn canli_dur(m: &str, uy: Option<&str>) -> bool {
    let k = uyandirma_sonrasi(m, Some(AJAN)).or_else(|| uyandirma_sonrasi(m, uy)).unwrap_or(m);
    let k = k.trim_start_matches(|c: char| !c.is_alphanumeric());
    let ilk = k.split(|c: char| !c.is_alphanumeric()).next().unwrap_or_default();
    let ayri = k[ilk.len()..].chars().next().is_none_or(|c| !c.is_whitespace() && c != '\'' && c != '’');
    match fold(ilk).as_str() {
        "dur" => true,
        "durdur" | "iptal" | "vazgec" | "stop" => ayri,
        _ => dur_sozu(k),
    }
}

/// "Dur, kalınlığı 10 mm yap": durdurmanin ardindan ne yapilacagi da soylendi. Donen: "dur"dan sonrasi.
/// Emirle bitmeyen her soz ("Dur, yanlış oldu", "Dur, gönderme") yalniz durdurur.
pub(crate) fn dur_duzeltmesi<'a>(m: &'a str, uy: Option<&str>) -> Option<&'a str> {
    const EMIR: &[&str] = &[
        "yap", "ac", "kapat", "yaz", "gonder", "yolla", "sec", "tikla", "bas", "ciz", "sil", "ekle", "koy", "tasi", "degistir", "kaydet",
        "goster", "git", "olsun", "kullan", "cevir", "kaldir", "yuvarla", "buyut", "kucult", "indir", "cikar", "del", "dondur",
    ];
    let k = uyandirma_sonrasi(m, Some(AJAN)).or_else(|| uyandirma_sonrasi(m, uy)).unwrap_or(m);
    let k = k.trim_start_matches(|c: char| !c.is_alphanumeric());
    let ilk = k.split(|c: char| !c.is_alphanumeric()).next()?;
    let kalan = k[ilk.len()..].trim_start_matches(|c: char| !c.is_alphanumeric());
    let f = fold(kalan);
    let v: Vec<&str> = f.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    (fold(ilk) == "dur" && v.len() >= 2 && v.last().is_some_and(|s| EMIR.contains(s))).then_some(kalan)
}

/// Kayit surerken: "dur"dan sonra soz suruyorsa duzeltme olabilir, sonu beklenir.
fn dur_surer(m: &str, uy: Option<&str>) -> bool {
    let k = uyandirma_sonrasi(m, Some(AJAN)).or_else(|| uyandirma_sonrasi(m, uy)).unwrap_or(m);
    let f = fold(k);
    let mut v = f.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty());
    v.next() == Some("dur") && v.any(|w| w != "dur")
}

/// Yalniz onay ya da ret: bekleyen izne sesle cevap verilemez, sonraki soruya da kaymasin.
fn onay_sozu(m: &str) -> bool {
    const ONAY: &[&str] = &[
        "evet", "hayir", "tamam", "tamamdir", "olur", "olmaz", "onay", "onayla", "onayliyorum", "izin", "ver", "veriyorum", "kabul", "et",
        "ediyorum", "aynen", "dogru", "he", "hee", "tabii", "tabi", "elbette", "lutfen", "yes", "ok", "okey", "gonder", "yolla", "devam",
    ];
    fold(m).split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).all(|w| ONAY.contains(&w))
}

#[derive(Debug, PartialEq, Eq)]
enum CanliNiyet {
    Niyet(Niyet),
    /// Kullanici konustu ama sozu yarim ya da yankiyla karisik: yanlis is yapmaktansa yeniden sorulur.
    Tekrar,
}

/// Canli Kontrol Modunda duyulan soz. Is surerken ve Ajan konusurken cagirma sozcugu istenmez; ayarda ozel
/// sozcuk varsa o yine aranir. `kesik`: kayit soz bitmeden kapandi.
fn canli_niyet(m: &str, uy: Option<&str>, siki: bool, kesik: bool, yanki: Option<&str>) -> CanliNiyet {
    use CanliNiyet::{Niyet as N, Tekrar};
    if siki && yanki.is_none() && canli_dur(m, uy) {
        // Yarida kesilen sozun gerisi bilinmez: yalniz durulur.
        if let Some(k) = dur_duzeltmesi(m, uy).filter(|_| !kesik) {
            return N(Niyet::Is(format!("Dur, {k}")));
        }
        return N(Niyet::Dur);
    }
    let temel = niyet_bul(m, uy, siki, 0, yanki);
    if matches!(temel, Niyet::Dur | Niyet::Kapat) || (!siki && yanki.is_none()) {
        return N(temel);
    }
    let Some(k) = uyandirma_ayikla(m, uy) else { return N(Niyet::Yok) };
    match yanki.map(|y| karisim(m, y)) {
        Some(Karisim::Yanki) => return N(Niyet::Yok),
        Some(Karisim::Karisik) => return Tekrar,
        Some(Karisim::Temiz) | None => {}
    }
    let k = match uyandirma_sonrasi(&k, Some(AJAN)) {
        Some(s) => s.to_string(),
        None => k,
    };
    // Tek sozcuk cogu zaman gurultudur; bilinen komutsa gecer.
    let tek = k.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).count() < 2;
    if onay_sozu(&k) || (tek && !crate::agiz::bitmis_mi(&k) && crate::aninda::sinifla(&k).is_none()) {
        return N(Niyet::Yok);
    }
    if kesik { Tekrar } else { N(Niyet::Is(k)) }
}

/// Whisper `initial_prompt` icin temel Turkce/Ingilizce bilgisayar komut terimleri.
const TEMEL_IPUCU_TERIMLERI: &[&str] = &[
    "Ajan", "Riot Games", "Riot Client", "League of Legends", "LoL", "Valorant", "Steam",
    "Discord", "WhatsApp", "Chrome", "Opera", "Edge", "YouTube", "Spotify", "Instagram",
    "Gmail", "GitHub", "Visual Studio Code", "VS Code", "CodeBlocks", "Antigravity",
    "SolidWorks", "Obsidian", "PowerPoint", "Word", "Excel", "PDF", "Claude", "Gemini",
    "Ollama", "Not Defteri", "gönder", "mesaj", "sohbet", "ara", "bul",
    "aç", "kapat", "yaz", "tıkla", "giriş yap", "kullanıcı adı", "şifre", "yeni bölüm",
];
/// Ornek cumleler listenin sonunda durur: ses modeli uzun ipucunun basini atar. Son cumle olcusuz birakildi;
/// sessizlikte ipucu geri yazilirsa bir is baslamaz.
const IPUCU_CUMLELERI: &str = ". WhatsApp'ı aç. Spotify'da lofi çal. SolidWorks'ü aç. Claude uygulamasını aç. STL olarak kaydet. Ortasına 8 mm delik aç, kenarlara pah kır.";
const IPUCU_BAYT_SINIRI: usize = 700;

/// Temel komut terimlerini, kullanici sozlugunu ve ek kelimeleri tekrarsiz birlestirip
/// UTF-8 oge sinirinda ~700 baytla keser.
pub fn ipucu_olustur(ek: &[String]) -> String {
    // Sinir dolarsa once sozluk kirpilir: kisi adlari yalniz `ses_kelimeleri`nde.
    ipucu_birlestir(TEMEL_IPUCU_TERIMLERI, ek, &crate::sozluk::ipucu_kelimeleri()) + IPUCU_CUMLELERI
}

/// Ozel uyandirma sozcugu de taninsin diye kullanici sozcuklerinin basina eklenir.
/// `bicim`: `ses_ayar::IPUCU_BICIMLERI`; taninmayan "tam" sayilir.
pub(crate) fn ses_ipucu(bicim: &str) -> Option<String> {
    let a = crate::ayarlar::Ayarlar::yukle();
    let ek: Vec<String> = a.uyandirma.into_iter().chain(a.ses_kelimeleri).collect();
    match bicim {
        "yok" => None,
        "terim" => Some(ipucu_birlestir(TEMEL_IPUCU_TERIMLERI, &ek, &crate::sozluk::ipucu_kelimeleri())),
        "ozel" => Some(ipucu_birlestir(&["Ajan"], &ek, &crate::sozluk::ipucu_kelimeleri()) + IPUCU_CUMLELERI),
        _ => Some(ipucu_olustur(&ek)),
    }
}

fn ipucu_birlestir(temel: &[&str], ek: &[String], sozluk: &[String]) -> String {
    let mut gorulen = std::collections::HashSet::<String>::new();
    let mut out = String::new();
    let adaylar = temel
        .iter()
        .copied()
        .chain(ek.iter().map(String::as_str))
        .chain(sozluk.iter().map(String::as_str));
    for ham in adaylar {
        let t = ham.trim().trim_matches(|c: char| c == ',' || c == '\0').trim();
        if t.is_empty() {
            continue;
        }
        let anahtar = fold(t);
        if anahtar.is_empty() || !gorulen.insert(anahtar) {
            continue;
        }
        let ek_boy = if out.is_empty() { t.len() } else { 2 + t.len() };
        if out.len() + ek_boy > IPUCU_BAYT_SINIRI {
            break;
        }
        if !out.is_empty() {
            out.push_str(", ");
        }
        out.push_str(t);
    }
    out
}

/// Son yaziya cevrilen `metin`in guveni (0-1, en zayif sozcuk); bilinmiyorsa None.
pub fn duyma_guveni(metin: &str) -> Option<f32> {
    crate::ses_ayar::guven(metin)
}

/// Ayni metnin sade sozcukleri, her biri guveniyle.
pub fn sozcuk_guvenleri(metin: &str) -> Option<Vec<(String, f32)>> {
    crate::ses_ayar::sozler(metin)
}

/// Surekli dinleme art arda bu kadar hatadan sonra kapanir.
const HATA_SINIRI: u32 = 3;
/// Yarim kalan cumlenin devami icin konusmanin baslamasi bu kadar beklenir.
const DEVAM_BEKLE: Duration = Duration::from_secs(5);
const UZATMA_SINIRI: usize = 3;
/// Onizleme bundan yavassa (ekran karti yok) o kayitta birakilir.
const YAVAS_ONIZLEME: Duration = Duration::from_secs(2);

/// Is surerken "dur"un gelebilecegi en uzun kayit (16 kHz ornek, bastaki ve sondaki sessizlik dahil).
const KISA_SOZ: usize = 16_000 * 5 / 2;
/// Is surerken kisa sozden sonraki bekleme: "dur" cabuk islensin.
const DUR_SESSIZLIGI: Duration = Duration::from_millis(700);
/// Is surerken bir kayit: kesintisiz video sesi "dur"u uzun sure ortmesin.
const ARKA_EN_UZUN: Duration = Duration::from_secs(20);
/// Isten ise geciste gosterge yanip sonmesin diye is bu kadar daha suruyor sayilir.
const IS_GECISI: Duration = Duration::from_millis(500);
/// Ajan'in sesi bittikten sonra bu kadar daha yanki beklenir.
const YANKI_PAYI: Duration = Duration::from_millis(1500);
/// Hoparlordeki son hece bitmeden mikrofon yeniden acilmaz.
const YANKI_SONU: Duration = Duration::from_millis(350);
/// Hoparlorden okurken kayit kisa tutulur: araya giren "dur" beklemesin.
const YANKILI_EN_UZUN: Duration = Duration::from_secs(4);
/// Hoparlorden okurken bu kadar uzun kayit `YANKILI_EN_UZUN` ile kesilmis olabilir (ornek).
const YANKILI_KESIK: usize = 16_000 * 7 / 2;
/// Is surerken bu kadar uzun kesintisiz ses istek degil, videodur (ornek).
const ARKA_KESINTISIZ: usize = 16_000 * 19;
/// Kulaklikla bu kadar konusulunca (bastaki ~0,3 sn sessizlik dahil) Ajan susar: oksuruk kesmesin.
const ARAYA_GIRME: Duration = Duration::from_millis(700);
/// Bitmis gorunen cumlede bu kadar sessizlik yeter.
const CABUK_SESSIZLIK: Duration = Duration::from_millis(450);

/// Surekli dinleme oturumu. Her acilis yeni numara alir; eski is parcacigi yenisinin yerine gecemez
/// ve yenisini kapatamaz.
#[derive(Default)]
struct Oturum {
    sira: AtomicU64,
    /// Acik oturumun numarasi; 0: kapali.
    acik: AtomicU64,
}

impl Oturum {
    /// Zaten acik oturum varsa `None`.
    fn ac(&self) -> Option<u64> {
        let no = self.sira.fetch_add(1, Ordering::SeqCst) + 1;
        self.acik.compare_exchange(0, no, Ordering::SeqCst, Ordering::SeqCst).ok().map(|_| no)
    }

    fn acik_mi(&self, no: u64) -> bool {
        self.acik.load(Ordering::SeqCst) == no
    }

    fn var_mi(&self) -> bool {
        !self.acik_mi(0)
    }

    /// Hangisi acikse kapatir.
    fn kapat(&self) -> bool {
        self.acik.swap(0, Ordering::SeqCst) != 0
    }

    /// Yalniz bu oturumu kapatir.
    fn bitir(&self, no: u64) -> bool {
        self.acik.compare_exchange(no, 0, Ordering::SeqCst, Ordering::SeqCst).is_ok()
    }
}

/// Dinleme dongusunun cubuktan kullandigi kisim.
trait Yuzey: Sync {
    fn say(&self, m: &str);
    fn notify(&self, m: &str);
    fn set_chat_mode(&self, acik: bool);
    fn dinleme_goster(&self, sure: Duration, seviye: f32);
    fn dinleme_bitti(&self);
    fn onizleme(&self, m: &str);
}
impl Yuzey for Ui {
    fn say(&self, m: &str) {
        Ui::say(self, m);
    }
    fn notify(&self, m: &str) {
        Ui::notify(self, m);
    }
    fn set_chat_mode(&self, acik: bool) {
        Ui::set_chat_mode(self, acik);
    }
    fn dinleme_goster(&self, sure: Duration, seviye: f32) {
        Ui::dinleme_goster(self, sure, seviye);
    }
    fn dinleme_bitti(&self) {
        Ui::dinleme_bitti(self);
    }
    fn onizleme(&self, m: &str) {
        Ui::onizleme(self, m);
    }
}

/// Is surerken dinleme gorunmez: suren isin durum metni yerinde kalir.
struct Sessiz;
impl Yuzey for Sessiz {
    fn say(&self, _: &str) {}
    fn notify(&self, _: &str) {}
    fn set_chat_mode(&self, _: bool) {}
    fn dinleme_goster(&self, _: Duration, _: f32) {}
    fn dinleme_bitti(&self) {}
    fn onizleme(&self, _: &str) {}
}

/// Dinleme nasil biterse bitsin gosterge kalkar.
struct Gosterge<'a>(&'a dyn Yuzey);
impl Drop for Gosterge<'_> {
    fn drop(&mut self) {
        self.0.dinleme_bitti();
    }
}

type Bayrak<'a> = &'a dyn Fn() -> bool;
/// Kayit is parcacigi duraksamanin sahibidir. Yeni soze gecince eski ceviri
/// ne kaydi bitirebilir ne de bekleyen uygulama acma istegini baslatabilir.
#[derive(Default)]
struct Duraklama {
    izin: Arc<()>,
    bitmis: AtomicBool,
}

type Parca = (Vec<f32>, Weak<Duraklama>);
/// Kayittan gelen parcalar, "dur" bayragi ve geciciyi gosteren islev.
type Onizleyici<'a> = &'a (dyn Fn(Receiver<Parca>, &AtomicBool, &dyn Fn(&str, Weak<()>)) + Sync);

/// Suren kaydin disaridan yonetimi.
#[derive(Default)]
struct Bayraklar {
    iptal: AtomicBool,
    bitir: AtomicBool,
    /// Kayit basili tutmayla acildi: yalniz birakinca biter.
    basili: AtomicBool,
}
impl Bayraklar {
    fn sifirla(&self, basili: bool) {
        self.basili.store(basili, Ordering::SeqCst);
        self.iptal.store(false, Ordering::SeqCst);
        self.bitir.store(false, Ordering::SeqCst);
    }
}

/// Mikrofon ve yazici; testte sahtesi verilir.
struct Kulak<'a> {
    bayrak: &'a Bayraklar,
    /// Verilirse konusmanin baslamasi o kadar beklenir, yoksa kulagin kendi suresi kadar.
    dinle: &'a dyn Fn(Option<Duration>, &Denetim) -> Result<Option<Vec<f32>>, String>,
    cevir: &'a dyn Fn(&[f32]) -> Result<String, String>,
    /// Kayit surerken ayri is parcaciginda calisir; `None`: onizleme yok.
    onizle: Option<Onizleyici<'a>>,
    /// Onizlemesi bitmis cumle (`agiz::bitmis_mi`) uzun sessizlik beklemez.
    cabuk: bool,
    /// Hatadan sonraki ilk bekleme; art arda hatada uzar.
    hata_molasi: Duration,
}

/// Surekli dinlemenin kulaklari.
struct Kulaklar<'a> {
    on: Kulak<'a>,
    /// Is surerken.
    arka: Kulak<'a>,
    /// Ajan'in su anda ya da az once sesli okudugu metin.
    soylenen: &'a dyn Fn() -> Option<Soylenen>,
    /// Ajan'in sesini keser.
    sustur: &'a dyn Fn(),
}

#[derive(Debug, PartialEq, Eq)]
enum Duyulan {
    Metin(String),
    Sessizlik,
    /// Dinlerken ya da yaziya cevrilirken iptal edildi, durduruldu.
    Birakildi,
}

/// `Ses::sahip`: mikrofonu kim kullaniyor. Is surerken dinleyen oturum `ARKA + no`dur; dugme onun yerine gecebilir.
const BOS: u64 = 0;
const ELLE: u64 = 1;
const SOHBET: u64 = 2;
const ARKA: u64 = 2;

/// `Ses::mikrofon`un tuttugu mikrofon.
pub struct Mikrofon<'a>(&'a Ses);
impl Mikrofon<'_> {
    pub fn dinle(&self, ayar: &Ayar, iptal: &dyn Fn() -> bool, izle: &dyn Fn(Anlik)) -> Result<Option<Vec<f32>>, String> {
        let b = &self.0.on;
        // Yalniz onceki sozun bitisi silinir; birakma istegi mikrofon birakilana dek gecerlidir.
        b.bitir.store(false, Ordering::SeqCst);
        dinle_denetimli(
            ayar,
            &Denetim {
                bitir: &|| b.bitir.load(Ordering::SeqCst),
                iptal: &|| iptal() || b.iptal.load(Ordering::SeqCst),
                basili: &|| false,
                izle,
            },
        )
    }

    /// Dinleme disaridan kapatildi mi?
    pub fn birakildi(&self) -> bool {
        self.0.on.iptal.load(Ordering::SeqCst)
    }

    /// Dugmeye yeniden basildi: soylenen alinip bitirilsin.
    pub fn bitir(&self) -> bool {
        self.0.on.bitir.load(Ordering::SeqCst)
    }
}
impl Drop for Mikrofon<'_> {
    fn drop(&mut self) {
        self.0.yazici.dokun();
        self.0.sahip.store(BOS, Ordering::SeqCst);
    }
}

/// Yasadigi surece surekli dinleme bekler.
pub struct OlcumSuruyor<'a>(&'a AtomicBool);
impl Drop for OlcumSuruyor<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

type Hazirlik = Box<dyn Fn(&str, Weak<()>) -> bool + Send + Sync>;

pub struct Ses {
    sahip: AtomicU64,
    sohbet: Oturum,
    on: Bayraklar,
    arka: Bayraklar,
    yazici: Arc<Depo<Yazici>>,
    /// Suren is var mi? Bilinmiyorsa "kes" durdurma sayilir.
    mesgul: std::sync::OnceLock<Arc<AtomicBool>>,
    /// Kullanici suren sozden sessizce vazgecti.
    vazgecti: AtomicBool,
    /// Ses ayari olculuyor: surekli dinleme ayni modeli kullanip sureleri bozmasin.
    olcum: AtomicBool,
    /// Suren kaydin ilk duraksamada cevrilen basi: ses, ayar ve sonuc.
    onceden: Mutex<Option<(Vec<f32>, crate::ses_ayar::SesAyari, Cevrilen)>>,
    /// Tusla konusulurken duyulan ilk sozler; true: hazirlik basladi, bu soz icin yeniden sorulmaz.
    hazirlik: std::sync::OnceLock<Hazirlik>,
    /// Surekli konusmanin sesli cevabi.
    pub agiz: Arc<crate::agiz::Agiz>,
    /// Testler ortak mod bayragini degistirip birbirini etkilemesin.
    #[cfg(test)]
    canli_dene: AtomicBool,
}

/// `kayit`, `parca`nin sondaki sessizligi kisaltilmis ya da uzamis hali mi? Oyleyse yeniden cevirmek ayni sonucu verir.
fn ayni_soz(parca: &[f32], kayit: &[f32]) -> bool {
    const CERCEVE: usize = 320;
    const SESSIZ: usize = ses::kayit::ONIZLEME_SESSIZ_ORNEK;
    if parca.len() <= SESSIZ {
        return false;
    }
    if kayit.len() <= parca.len() {
        return parca.len() - kayit.len() <= SESSIZ && parca.starts_with(kayit);
    }
    let duzey = |s: &[f32]| s.chunks(CERCEVE).map(|c| (c.iter().map(|x| x * x).sum::<f32>() / c.len() as f32).sqrt()).collect::<Vec<_>>();
    let mut son = duzey(&parca[parca.len() - SESSIZ..]);
    son.sort_by(f32::total_cmp);
    // Ortanca: tek bir tikirti siniri yukseltmesin.
    let sinir = son[son.len() / 2] * 2.0;
    kayit.len() - parca.len() <= 2 * SESSIZ && kayit.starts_with(parca) && duzey(&kayit[parca.len()..]).iter().all(|d| *d <= sinir)
}

/// Oturum nasil biterse bitsin ses de kapanir; bu arada yeni oturum acildiysa onunkine dokunulmaz.
struct AgizKapanisi<'a>(&'a Ses, u64);
impl Drop for AgizKapanisi<'_> {
    fn drop(&mut self) {
        if self.0.sohbet.acik_mi(self.1) || !self.0.sohbet.var_mi() {
            self.0.agiz.kapat();
        }
    }
}

/// Konusma modelinin yeri. Kilit yukleme, ceviri ve birakma boyunca tutulur: ceviri surerken birakilmaz,
/// birakirken gelen istek bekleyip modeli yeniden yukler.
struct Depo<M> {
    yer: Mutex<Option<M>>,
    /// Sesin son kullanildigi an.
    son: Mutex<Instant>,
    #[allow(clippy::type_complexity)]
    yukle: Box<dyn Fn(&mut Option<M>) + Send + Sync>,
}

/// Kilidi birakinca bosta gecen sure bastan sayilir.
struct Tutulan<'a, M> {
    yer: MutexGuard<'a, Option<M>>,
    son: &'a Mutex<Instant>,
}
impl<M> std::ops::Deref for Tutulan<'_, M> {
    type Target = Option<M>;
    fn deref(&self) -> &Option<M> {
        &self.yer
    }
}
impl<M> std::ops::DerefMut for Tutulan<'_, M> {
    fn deref_mut(&mut self) -> &mut Option<M> {
        &mut self.yer
    }
}
impl<M> Drop for Tutulan<'_, M> {
    fn drop(&mut self) {
        *self.son.lock().unwrap_or_else(|x| x.into_inner()) = Instant::now();
    }
}

/// 0 dakika: hic birakilmaz.
fn bosta_siniri(dk: u32) -> Option<Duration> {
    (dk > 0).then(|| Duration::from_secs(u64::from(dk) * 60))
}

fn birakilsin_mi(bosta: Duration, sinir: Option<Duration>, kullanimda: bool) -> bool {
    !kullanimda && sinir.is_some_and(|s| bosta >= s)
}

impl<M: Send + 'static> Depo<M> {
    fn new(yukle: impl Fn(&mut Option<M>) + Send + Sync + 'static) -> Self {
        Depo { yer: Mutex::new(None), son: Mutex::new(Instant::now()), yukle: Box::new(yukle) }
    }

    fn dokun(&self) {
        *self.son.lock().unwrap_or_else(|x| x.into_inner()) = Instant::now();
    }

    fn dene(&self) -> Option<Tutulan<'_, M>> {
        let yer = match self.yer.try_lock() {
            Ok(y) => y,
            Err(TryLockError::Poisoned(p)) => p.into_inner(),
            Err(TryLockError::WouldBlock) => return None,
        };
        Some(Tutulan { yer, son: &self.son })
    }

    /// Kilit baska bir ceviride ya da yuklemede olabilir; beklerken de iptal gecerlidir.
    fn al(&self, iptal: &AtomicBool) -> Result<Tutulan<'_, M>, String> {
        loop {
            if let Some(y) = self.dene() {
                return Ok(y);
            }
            if iptal.load(Ordering::SeqCst) {
                return Err("Dinleme bırakıldı.".into());
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// Secili modeli yukler; yukluyse ucuzdur.
    fn hazirla(&self) -> Tutulan<'_, M> {
        let mut y = Tutulan { yer: self.yer.lock().unwrap_or_else(|x| x.into_inner()), son: &self.son };
        (self.yukle)(&mut y);
        y
    }

    /// Kayit surerken model arkada yuklensin. Hata burada susar: ceviri yeniden dener ve soyler.
    fn arkada_hazirla(self: &Arc<Self>) {
        self.dokun();
        // Kilit doluysa birakiliyor olabilir; o zaman da sirada beklenir.
        if self.yer.try_lock().is_ok_and(|y| y.is_some()) {
            return;
        }
        let d = self.clone();
        let _ = std::thread::Builder::new().name("ses-isit".into()).spawn(move || drop(d.hazirla()));
    }

    /// Bosta kalan modeli birakir. true: birakildi.
    fn uyut(&self, sinir: Option<Duration>, kullanimda: &dyn Fn() -> bool) -> bool {
        if kullanimda() {
            self.dokun();
            return false;
        }
        let mut y = match self.yer.try_lock() {
            Ok(y) => y,
            Err(TryLockError::Poisoned(p)) => p.into_inner(),
            Err(TryLockError::WouldBlock) => return false,
        };
        let bosta = self.son.lock().unwrap_or_else(|x| x.into_inner()).elapsed();
        // Kilit alinirken dinleme baslamis olabilir.
        if y.is_none() || !birakilsin_mi(bosta, sinir, kullanimda()) {
            return false;
        }
        *y = None;
        true
    }
}

impl Ses {
    pub fn new() -> Self {
        // Birim testi gercek modeli yuklemesin.
        Self::yukleyiciyle(|y| if !cfg!(test) {
            let _ = crate::ses_ayar::secili().hazirla(y);
        })
    }

    fn yukleyiciyle(yukle: impl Fn(&mut Option<Yazici>) + Send + Sync + 'static) -> Self {
        Ses {
            sahip: AtomicU64::new(BOS),
            sohbet: Oturum::default(),
            on: Bayraklar::default(),
            arka: Bayraklar::default(),
            yazici: Arc::new(Depo::new(yukle)),
            mesgul: std::sync::OnceLock::new(),
            vazgecti: AtomicBool::new(false),
            olcum: AtomicBool::new(false),
            onceden: Mutex::default(),
            hazirlik: Default::default(),
            agiz: Arc::default(),
            #[cfg(test)]
            canli_dene: AtomicBool::new(false),
        }
    }

    /// Kullanici Canli Kontrol Modunu acti mi?
    fn canli(&self) -> bool {
        #[cfg(test)]
        return self.canli_dene.load(Ordering::SeqCst);
        #[cfg(not(test))]
        crate::canli::acik()
    }

    pub fn hazirligi_bagla(&self, f: impl Fn(&str, Weak<()>) -> bool + Send + Sync + 'static) {
        let _ = self.hazirlik.set(Box::new(f));
    }

    /// Her onizleme bir onceki metnin bekleyen acma istegini gecersiz kilar.
    fn hazirla(&self, basladi: &AtomicBool, m: &str, gecerli: Weak<()>) {
        if basladi.load(Ordering::SeqCst) || self.on.iptal.load(Ordering::SeqCst) {
            return;
        }
        if self.hazirlik.get().is_some_and(|f| f(m, gecerli)) {
            basladi.store(true, Ordering::SeqCst);
        }
    }

    pub fn mesgulu_bagla(&self, m: Arc<AtomicBool>) {
        self.agiz.mesgulu_bagla(m.clone());
        let _ = self.mesgul.set(m);
    }

    /// Is yokken soylenen "kes" secimi keser (Ctrl+X), yazilan "kes" gibi.
    fn kesme_mi(&self, metin: &str) -> bool {
        kes_mi(metin) && self.mesgul.get().is_some_and(|m| !m.load(Ordering::SeqCst))
    }

    pub fn olcum_basladi(&self) -> OlcumSuruyor<'_> {
        self.olcum.store(true, Ordering::SeqCst);
        OlcumSuruyor(&self.olcum)
    }

    /// Sesli not icin mikrofonu tek basina alir: surekli dinleme bu sirada soylenenleri komut sanmasin.
    pub fn not_dinle(&self, ayar: &Ayar, iptal: &dyn Fn() -> bool) -> Result<Option<Vec<f32>>, String> {
        self.mikrofon(iptal)?.map_or(Ok(None), |m| m.dinle(ayar, iptal, &|_| {}))
    }

    /// Mikrofon birakilana dek yalniz cagiranindir. None: beklerken iptal edildi.
    pub fn mikrofon(&self, iptal: &dyn Fn() -> bool) -> Result<Option<Mikrofon<'_>>, String> {
        let bas = Instant::now();
        while !self.elle_al(false) {
            if self.sahip.load(Ordering::SeqCst) == SOHBET {
                self.on.iptal.store(true, Ordering::SeqCst);
            }
            if iptal() {
                return Ok(None);
            }
            if bas.elapsed() > Duration::from_secs(5) {
                return Err("Mikrofon başka bir kayıtta; o bitince yeniden söyle.".into());
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        Ok(Some(Mikrofon(self)))
    }

    /// Dikte parcasi; yazilan metinle ayni sozluk ve ipucu kullanilir.
    pub fn dikte_yaz(&self, pcm: &[f32], iptal: &AtomicBool) -> Result<String, String> {
        self.yaziya_cevir(pcm, iptal)
    }

    /// Suren kaydi, soyleneni de alarak bitirir (mikrofon dugmesine ikinci tik gibi).
    pub fn kaydi_bitir(&self) {
        if self.sahip.load(Ordering::SeqCst) == ELLE {
            self.on.bitir.store(true, Ordering::SeqCst);
        }
    }

    pub fn not_yaz(&self, pcm: &[f32]) -> Result<String, String> {
        self.yaziya_cevir(pcm, &AtomicBool::new(false))
    }

    /// Kullaniciya gosterilen dinleme; is surerken arkadan dinleme sayilmaz.
    pub fn dinliyor(&self) -> bool {
        matches!(self.sahip.load(Ordering::SeqCst), ELLE | SOHBET)
    }

    /// Whisper modelini onceden yukler (ilk sesli komutta gecikme olmasin).
    pub fn onceden_yukle(&self) {
        self.yazici.hazirla();
    }

    /// Mikrofon, surekli dinleme ya da baska bir modelle dinlenen ders acik.
    fn kullanimda(&self) -> bool {
        self.sahip.load(Ordering::SeqCst) != BOS || self.sohbet.var_mi() || ses::yazi::yuklu_sayisi() > 1
    }

    /// Ses `ses_bosta_dk` dakikadir kullanilmadiysa modeli birakir (~2 GB); sonraki dinleme onu yeniden yukler.
    pub fn vram_uyut_gerekirse(&self) {
        let sinir = bosta_siniri(crate::ayarlar::Ayarlar::yukle().ses_bosta_dk);
        self.yazici.uyut(sinir, &|| self.kullanimda());
        if !self.dinliyor() {
            self.agiz.uyut(sinir);
        }
    }

    pub fn sus(&self) {
        self.on.iptal.store(true, Ordering::SeqCst);
        self.on.bitir.store(false, Ordering::SeqCst);
        self.arka.iptal.store(true, Ordering::SeqCst);
    }

    pub fn sohbet_acik(&self) -> bool {
        self.sohbet.var_mi()
    }

    pub fn sohbet_ac_kapat(
        self: &Arc<Self>,
        ui: &Ui,
        stop: &StopToken,
        mesgul: &Arc<AtomicBool>,
        isler: &Sender<(String, bool)>,
    ) {
        if self.sohbet.var_mi() {
            self.sohbet_kapat(ui);
        } else {
            self.sohbet_baslat(ui, stop, mesgul, isler);
        }
    }

    /// API'siz eller serbest surekli dinleme dongusunu baslatir.
    pub fn sohbet_baslat(
        self: &Arc<Self>,
        ui: &Ui,
        stop: &StopToken,
        mesgul: &Arc<AtomicBool>,
        isler: &Sender<(String, bool)>,
    ) {
        let Some(no) = self.sohbet.ac() else { return };
        ui.set_chat_mode(true);
        ui.say("Sürekli dinleme açık. Konuşabilirsin; kapatmak için \"sohbeti kapat\" de.");
        let (s, u, stop, mesgul, isler) =
            (self.clone(), ui.clone(), stop.clone(), mesgul.clone(), isler.clone());
        let ok = std::thread::Builder::new().name("sohbet".into()).spawn(move || {
            s.agiz.ac();
            let _kapanis = AgizKapanisi(&s, no);
            // Ilk soz modelin yuklenmesini beklemesin.
            s.yazici.arkada_hazirla();
            let ayar = Ayar { baslama_bekle: Duration::from_secs(60), ..crate::ses_ayar::mikrofon_ayari() };
            let arka_ayar = Ayar { kisa_sessizlik: DUR_SESSIZLIGI, en_uzun: ARKA_EN_UZUN, ..ayar.clone() };
            let kayit = |ayar: &Ayar, bekle: Option<Duration>, d: &Denetim| {
                let yankili = ses::konus::soylenen(Duration::ZERO).is_some_and(|s| !s.kulaklik);
                let en_uzun = if yankili { YANKILI_EN_UZUN } else { ayar.en_uzun };
                ses::kayit::dinle_komut(&Ayar { baslama_bekle: bekle.unwrap_or(ayar.baslama_bekle), en_uzun, ..ayar.clone() }, d)
            };
            let onizle = |p: Receiver<Parca>, dur: &AtomicBool, goster: &dyn Fn(&str, Weak<()>)| s.onizle(p, dur, goster);

            let kulaklar = Kulaklar {
                on: Kulak {
                    bayrak: &s.on,
                    dinle: &|bekle, d| kayit(&ayar, bekle, d),
                    cevir: &|pcm| s.yaziya_cevir(pcm, &s.on.iptal),
                    onizle: Some(&onizle),
                    cabuk: true,
                    hata_molasi: Duration::from_secs(2),
                },
                arka: Kulak {
                    bayrak: &s.arka,
                    dinle: &|bekle, d| kayit(&arka_ayar, bekle, d),
                    cevir: &|pcm| s.yaziya_cevir(pcm, &s.arka.iptal),
                    onizle: None,
                    cabuk: false,
                    hata_molasi: Duration::from_secs(2),
                },
                soylenen: &|| ses::konus::soylenen(YANKI_PAYI),
                sustur: &|| if s.canli() { s.agiz.araya_gir() } else { s.agiz.sus() },
            };
            s.sohbet_dongusu(no, &u, &stop, &mesgul, &isler, &kulaklar);
        });
        if ok.is_err() && self.sohbet.bitir(no) {
            ui.set_chat_mode(false);
        }
    }

    /// `no` numarali oturum acik kaldikca dinler. Is surerken de dinler ama sessizce ve yalniz
    /// `niyet_bul`un gecirdiklerini isler.
    fn sohbet_dongusu(
        &self,
        no: u64,
        u: &dyn Yuzey,
        stop: &StopToken,
        mesgul: &AtomicBool,
        isler: &Sender<(String, bool)>,
        kulaklar: &Kulaklar,
    ) {
        let mut hata = 0;
        let son_is = Cell::new(None::<Instant>);
        let is_suruyor = || {
            if mesgul.load(Ordering::SeqCst) {
                son_is.set(Some(Instant::now()));
            }
            son_is.get().is_some_and(|t| t.elapsed() < IS_GECISI)
        };
        while self.sohbet.acik_mi(no) && stop.state() != GuardState::Stopped {
            let arka = is_suruyor();
            // Kullanici fareye dokundugunda (duraklama) yalniz suren is dinlenir.
            if self.sahip.load(Ordering::SeqCst) != BOS || self.olcum.load(Ordering::SeqCst) || (!arka && stop.state() != GuardState::Ready) {
                std::thread::sleep(Duration::from_millis(80));
                continue;
            }
            // Hoparlorde calan soz mikrofona gelir; kulaklikta gelmez.
            let yankili = || (kulaklar.soylenen)().filter(|s| !s.kulaklik);
            if yankili().is_some_and(|s| s.gecen.is_some_and(|g| g < YANKI_SONU)) {
                std::thread::sleep(Duration::from_millis(40));
                continue;
            }
            let basta_yankili = yankili().is_some_and(|s| s.gecen.is_none());
            let (kulak, benim) = if arka { (&kulaklar.arka, ARKA + no) } else { (&kulaklar.on, SOHBET) };
            if self.sahip.compare_exchange(BOS, benim, Ordering::SeqCst, Ordering::SeqCst).is_err() {
                continue;
            }
            kulak.bayrak.sifirla(false);
            let uy = crate::ayarlar::Ayarlar::yukle().uyandirma.filter(|u| !u.trim().is_empty());
            let canli = self.canli();
            let uy = uy.as_deref();
            let ozel_uy = uy;
            let uy = uy.or((arka && !canli).then_some(AJAN));
            // Ajan susunca kapanan kayitta kullanicinin sozu yarim kalmis olabilir.
            let kesik = Cell::new(false);
            let (konustu, ornek, soylenen) = (Cell::new(false), Cell::new(0), RefCell::new(None));
            // Kullanici Ajan konusurken konustu.
            let ustune = Cell::new(false);
            let kulakta = RefCell::new(None::<String>);
            self.agiz.dinleniyor(false);
            let sonuc = Kulak {
                dinle: &|bekle, d| {
                    (kulak.dinle)(
                        bekle,
                        &Denetim {
                            // Kimse konusmadan is basladi ya da bittiyse oteki kulaga gecilir.
                            iptal: &|| {
                                if (d.iptal)() || (!konustu.get() && is_suruyor() != arka) {
                                    return true;
                                }
                                if arka && soylenen.borrow().is_some() {
                                    return false;
                                }
                                // Ajan sustu ya da konusmaya basladi: kendi sesiyle karisan kayit birakilir, temizi alinir.
                                let simdi = yankili().is_some_and(|s| s.gecen.is_none());
                                if soylenen.borrow().is_some() { !simdi } else { !konustu.get() && simdi != basta_yankili }
                            },
                            // Is surerken kayit atilmaz: icinde "dur" olabilir.
                            bitir: &|| {
                                let sustu = arka && soylenen.borrow().is_some() && !yankili().is_some_and(|s| s.gecen.is_none());
                                if sustu {
                                    kesik.set(true);
                                }
                                sustu || (d.bitir)()
                            },
                            izle: &|a| {
                                if !a.sure.is_zero() {
                                    if !arka && !konustu.replace(true) && !yankili().is_some_and(|s| s.gecen.is_none()) {
                                        self.agiz.dinleniyor(true);
                                    }
                                    konustu.set(true);
                                    if let Some(s) = (kulaklar.soylenen)().filter(|s| s.gecen.is_none()) {
                                        ustune.set(true);
                                        if !s.kulaklik {
                                            soylenen.replace(Some(s.metin));
                                        } else {
                                            kulakta.replace(Some(s.metin));
                                            // Sondaki sessizlik konusma degildir.
                                            if (!arka || canli) && a.sure.saturating_sub(a.sessiz) >= ARAYA_GIRME {
                                                (kulaklar.sustur)();
                                            }
                                        }
                                    }
                                }
                                // Kendi sesi kullanicinin sozu gibi gosterilmez.
                                if soylenen.borrow().is_none() {
                                    (d.izle)(a);
                                }
                            },
                            ..*d
                        },
                    )
                },
                cevir: &|pcm| {
                    ornek.set(pcm.len());
                    (kulak.cevir)(pcm)
                },
                // Uyandirma sozcugu varken cevre konusmasi ekrana dokulmez.
                onizle: kulak.onizle.filter(|_| uy.is_none()),
                ..*kulak
            }
            .dinle_tam(
                if arka { &Sessiz } else { u },
                stop,
                &|| self.sohbet.acik_mi(no) && self.sahip.load(Ordering::SeqCst) == benim,
                &|m| match uyandirma_sonrasi(m, uy) {
                    // "Ajan…" deyip duraksadi: istegi simdi gelecek.
                    Some("") => uy.is_some(),
                    Some(k) => devam_bekler(k) || (canli && uyandirma_sonrasi(k, Some(AJAN)) == Some("")),
                    None => false,
                },
                &|m| matches!(niyet_bul(m, uy, false, 0, None), Niyet::Dur | Niyet::Kapat) || (canli && arka && canli_dur(m, uy) && !dur_surer(m, uy)),
            );
            // Bekleyen duyurular bir sonraki dinlemeyi beklemesin; o hic gelmeyebilir.
            // Mikrofonu dugme aldiysa kullanici konusuyordur.
            if self.sahip.load(Ordering::SeqCst) == benim {
                self.agiz.dinleniyor(false);
            }
            let bende = self.sahip.compare_exchange(benim, BOS, Ordering::SeqCst, Ordering::SeqCst).is_ok();
            if !self.sohbet.acik_mi(no) || stop.state() == GuardState::Stopped {
                break;
            }
            // Kullanici dugmeyle konusmaya basladi.
            if !bende {
                continue;
            }
            let m = match sonuc {
                Ok(d) => {
                    hata = 0;
                    match d {
                        Duyulan::Metin(m) if !m.is_empty() => m,
                        _ => continue,
                    }
                }
                Err(e) => {
                    hata += 1;
                    if hata >= HATA_SINIRI {
                        if self.sohbet.bitir(no) {
                            u.set_chat_mode(false);
                            let m = format!("{e}\nSürekli dinleme kapatıldı.");
                            // Is surerken acilan cubuk tiklamalarin onune gecer.
                            if arka { u.say(&m) } else { u.notify(&m) }
                        }
                        break;
                    }
                    if !arka {
                        u.say(&e);
                    }
                    std::thread::sleep(kulak.hata_molasi * hata);
                    continue;
                }
            };
            // Is soz surerken basladiysa da ayni sikilik gecerli: cevre sesi yeni isi kesmesin.
            let siki = arka || is_suruyor();
            if kulakta.borrow().as_deref().is_some_and(|k| kesin_yanki(&m, k)) {
                ses::konus::yanki_duyuldu();
                continue;
            }
            // Yalniz cevap okunuyorken "dur" sesi keser; konusma ve is surer.
            if ustune.get() && susturur_mu(&m, uy, siki, soylenen.borrow().as_deref()) {
                (kulaklar.sustur)();
                // Canlida `sustur` yalniz suren sozu keser; "sus" diyen cevabin gerisini de istemiyor.
                if canli {
                    self.agiz.sus();
                }
                continue;
            }
            // Mod bu arada kapandiysa cagirma sozcugu yeniden aranir.
            let canli = canli && self.canli();
            let uy = if canli { ozel_uy } else { uy.or(siki.then_some(AJAN)) };
            let niyet = match soylenen.borrow().as_deref() {
                Some(y) if siki && karisik_dur(&m, y) => Niyet::Dur,
                y if canli => {
                    let kesik = kesik.get() || (y.is_some() && ornek.get() >= YANKILI_KESIK);
                    match canli_niyet(&m, uy, siki, kesik, y) {
                        CanliNiyet::Niyet(Niyet::Is(_)) if arka && ornek.get() >= ARKA_KESINTISIZ => Niyet::Yok,
                        CanliNiyet::Niyet(n) => n,
                        CanliNiyet::Tekrar => {
                            (kulaklar.sustur)();
                            u.say("Sözünü tam duyamadım, baştan söyler misin?");
                            continue;
                        }
                    }
                }
                y => niyet_bul(&m, uy, siki, ornek.get(), y),
            };
            let komut = match niyet {
                Niyet::Dur => {
                    stop.stop();
                    self.sohbet_bitir(no, u);
                    u.notify("Durduruldu.");
                    break;
                }
                Niyet::Kapat => {
                    self.sohbet_bitir(no, u);
                    break;
                }
                Niyet::Yok => continue,
                Niyet::Is(k) => k,
            };
            // Duzeltme suren ise de verilebilir: o isin turu kapanmaz, yalniz sesi kesilir.
            let surene = canli && siki;
            if surene { self.agiz.araya_gir() } else { self.agiz.yeni_tur() }
            u.say(&format!("Duydum: {komut}"));
            if isler.send((komut, true)).is_err() {
                break;
            }
            if surene {
                continue;
            }
            // Cubuk is parcaciginin gorevi almasi icin kisa bekleme.
            std::thread::sleep(Duration::from_millis(250));
        }
        // Bu arada yeni oturum acildiysa onun durumuna dokunulmaz.
        if self.sohbet.bitir(no) {
            u.set_chat_mode(false);
        }
    }

    fn sohbet_bitir(&self, no: u64, u: &dyn Yuzey) {
        if self.sohbet.bitir(no) {
            u.set_chat_mode(false);
            u.say("Sürekli dinleme kapatıldı.");
        }
    }
}

impl Kulak<'_> {
    /// Dinler; metin yarim kaldiysa (`uzat`) devamini da dinleyip birlestirir. Devaminda soylenen `kes`
    /// komutu eldeki metnin yerine gecer. Sozu dugmeyle bitirdiyse ne kadar konusulacagini kullanici belirledi: uzatilmaz.
    fn dinle_tam(
        &self,
        u: &dyn Yuzey,
        stop: &StopToken,
        gecerli: Bayrak,
        uzat: &dyn Fn(&str) -> bool,
        kes: &dyn Fn(&str) -> bool,
    ) -> Result<Duyulan, String> {
        let mut metin = match self.dinle_ve_cevir(u, stop, gecerli, None)? {
            Duyulan::Metin(m) => m,
            d => return Ok(d),
        };
        for _ in 0..UZATMA_SINIRI {
            let bitirdi = self.bayrak.basili.load(Ordering::SeqCst) || self.bayrak.bitir.load(Ordering::SeqCst);
            if bitirdi || kes(&metin) || !uzat(&metin) {
                break;
            }
            u.say("Devam et, dinliyorum…");
            match self.dinle_ve_cevir(u, stop, gecerli, Some(DEVAM_BEKLE)) {
                Ok(Duyulan::Metin(ek)) if kes(&ek) => return Ok(Duyulan::Metin(ek)),
                // Oksuruk gibi anlasilmayan ses: devami yine beklenir.
                Ok(Duyulan::Metin(ek)) if ek.is_empty() => {}
                Ok(Duyulan::Metin(ek)) => metin = devamini_ekle(&metin, &ek),
                Ok(Duyulan::Birakildi) => return Ok(Duyulan::Birakildi),
                Ok(Duyulan::Sessizlik) | Err(_) => break,
            }
        }
        Ok(Duyulan::Metin(metin))
    }

    /// Mikrofonun sahibi alinmisken cagrilir. Yaziya cevirme surerken gelen iptal ve durdurma da gecerlidir.
    fn dinle_ve_cevir(
        &self,
        u: &dyn Yuzey,
        stop: &StopToken,
        gecerli: Bayrak,
        bekle: Option<Duration>,
    ) -> Result<Duyulan, String> {
        let birakildi =
            || self.bayrak.iptal.load(Ordering::SeqCst) || !gecerli() || stop.state() == GuardState::Stopped;
        let onizleme_dursun = AtomicBool::new(false);
        let duraklama = RefCell::new(None::<Arc<Duraklama>>);
        let sessiz = Cell::new(Duration::ZERO);
        // Kapsam bitince onizleme de bitmis, yazicinin kilidi bosalmistir.
        let pcm = std::thread::scope(|s| {
            let gosterge = Gosterge(u);
            let (tx, rx) = channel::<Parca>();
            if let Some(onizle) = self.onizle {
                let dur = &onizleme_dursun;
                let _ = std::thread::Builder::new()
                    .name("onizleme".into())
                    .spawn_scoped(s, move || {
                        onizle(rx, dur, &|m, _| u.onizleme(m))
                    });
            }
            let pcm = (self.dinle)(
                bekle,
                &Denetim {
                    bitir: &|| {
                        self.bayrak.bitir.load(Ordering::SeqCst)
                            || (!self.bayrak.basili.load(Ordering::SeqCst)
                                && self.cabuk
                                && sessiz.get() >= CABUK_SESSIZLIK
                                && duraklama.borrow().as_ref().is_some_and(|d| d.bitmis.load(Ordering::Acquire)))
                    },
                    iptal: &birakildi,
                    basili: &|| self.bayrak.basili.load(Ordering::SeqCst),
                    izle: &|a| {
                        u.dinleme_goster(a.sure, a.seviye);
                        if a.sessiz < sessiz.replace(a.sessiz) {
                            duraklama.take();
                        }
                        if let Some(p) = a.parca.filter(|_| self.onizle.is_some()) {
                            let d = Arc::new(Duraklama::default());
                            let bag = Arc::downgrade(&d);
                            duraklama.replace(Some(d));
                            let _ = tx.send((p.to_vec(), bag));
                        }
                    },
                },
            );
            duraklama.take();
            onizleme_dursun.store(true, Ordering::SeqCst);
            // Gosterge bundan sonra kalkar: balon kapanip yeniden acilmaz.
            if matches!(pcm, Ok(Some(_))) && !birakildi() {
                u.say("Yazıya çevriliyor…");
            }
            drop(gosterge);
            pcm
        });
        if birakildi() {
            return Ok(Duyulan::Birakildi);
        }
        let Some(pcm) = pcm? else { return Ok(Duyulan::Sessizlik) };
        let metin = (self.cevir)(&pcm);
        if birakildi() {
            return Ok(Duyulan::Birakildi);
        }
        Ok(Duyulan::Metin(metin?))
    }
}

impl Ses {
    pub fn sohbet_kapat(&self, ui: &Ui) {
        let acikti = self.sohbet.kapat();
        self.agiz.kapat();
        self.on.iptal.store(true, Ordering::SeqCst);
        self.arka.iptal.store(true, Ordering::SeqCst);
        ui.set_chat_mode(false);
        if acikti {
            ui.say("Sürekli dinleme kapatıldı.");
        }
    }

    /// Dinlemiyorsa baslar; dinliyorsa sozu bitirip yaziya cevirir. Surekli dinlemede soylenen atilir,
    /// dinleme surer.
    pub fn dinle_ya_da_bitir(self: &Arc<Self>, ui: &Ui, stop: &StopToken, isler: &Sender<(String, bool)>) {
        if !self.tikla_bitir() {
            self.baslat(ui, stop, isler, false);
        }
    }

    /// Gorunen bir dinleme yoksa false.
    fn tikla_bitir(&self) -> bool {
        match self.sahip.load(Ordering::SeqCst) {
            ELLE => self.on.bitir.store(true, Ordering::SeqCst),
            SOHBET => self.on.iptal.store(true, Ordering::SeqCst),
            _ => return false,
        }
        true
    }

    /// Mikrofonu dugme icin alir; is surerken arkadan dinleyen oturum birakir.
    fn elle_al(&self, basili: bool) -> bool {
        loop {
            let onceki = self.sahip.load(Ordering::SeqCst);
            if matches!(onceki, ELLE | SOHBET) {
                return false;
            }
            if self.sahip.compare_exchange(onceki, ELLE, Ordering::SeqCst, Ordering::SeqCst).is_ok() {
                break;
            }
        }
        self.arka.iptal.store(true, Ordering::SeqCst);
        self.vazgecti.store(false, Ordering::SeqCst);
        self.on.sifirla(basili);
        // Bosta birakilan model kullanici konusurken yuklensin.
        self.yazici.arkada_hazirla();
        true
    }

    /// Dugmeye basildi: birakilana kadar dinler (zaten dinliyorsa islem yapmaz). Kisa basis sonradan
    /// `kisa_tik` ile tek tiklik dinlemeye doner.
    pub fn basili_baslat(self: &Arc<Self>, ui: &Ui, stop: &StopToken, isler: &Sender<(String, bool)>) {
        self.baslat(ui, stop, isler, true);
    }

    fn baslat(self: &Arc<Self>, ui: &Ui, stop: &StopToken, isler: &Sender<(String, bool)>, basili: bool) {
        if !self.elle_al(basili) {
            return;
        }
        self.agiz.tusla_dinleniyor();
        let (s, ui, stop, isler) = (self.clone(), ui.clone(), stop.clone(), isler.clone());
        let is = std::thread::Builder::new().name("dinle".into()).spawn(move || {
            ui.say("Dinliyorum…");
            // Panik mikrofonu sonsuza dek alinmis birakmasin.
            let sonuc = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| s.duy(&ui, &stop)))
                .unwrap_or_else(|_| Err("Dinleme beklenmedik biçimde kapandı; yeniden dene.".into()));
            // Mikrofon birakilinca baslayan yeni kayit bayragi sifirlar.
            let vazgecti = s.vazgecti.swap(false, Ordering::SeqCst);
            s.agiz.dinleniyor(false);
            s.sahip.store(BOS, Ordering::SeqCst);
            match sonuc {
                Ok(metin) if metin.is_empty() => ui.say(""),
                Ok(metin) if dur_komutu_mu(&metin) && !s.kesme_mi(&metin) => {
                    stop.stop();
                    ui.notify("Durduruldu.");
                }
                Ok(metin) => {
                    ui.say(&format!("Duydum: {metin}"));
                    let _ = isler.send((metin, true));
                }
                Err(_) if vazgecti => ui.say(""),
                Err(e) => ui.notify(&e),
            }
        });
        if is.is_err() {
            self.agiz.dinleniyor(false);
            self.sahip.store(BOS, Ordering::SeqCst);
        }
    }

    /// Basis kisaydi: konusma bitince kendiliginden biten dinlemeye gecer.
    pub fn kisa_tik(&self) {
        self.on.basili.store(false, Ordering::SeqCst);
    }

    /// Soylenen atilir; surekli dinleme aciksa surer.
    pub fn vazgec(&self) {
        if matches!(self.sahip.load(Ordering::SeqCst), ELLE | SOHBET) {
            self.vazgecti.store(true, Ordering::SeqCst);
            self.on.iptal.store(true, Ordering::SeqCst);
        }
    }

    /// Basili tutma birakilinca kaydi sessizlik beklemeden bitirip yaziya cevirir.
    pub fn basili_bitir(&self) {
        // Tus baska bir kayit surerken basildiysa birakilmasi onu bitirmez.
        if self.sahip.load(Ordering::SeqCst) == ELLE && self.on.basili.load(Ordering::SeqCst) {
            self.on.bitir.store(true, Ordering::SeqCst);
        }
    }

    /// Bos metin: kullanici konusmadan dugmeyle kapatti.
    fn duy(&self, ui: &Ui, stop: &StopToken) -> Result<String, String> {
        let basladi = AtomicBool::new(false);
        let kulak = Kulak {
            bayrak: &self.on,
            dinle: &|bekle, d| {
                let ayar = crate::ses_ayar::mikrofon_ayari();
                ses::kayit::dinle_komut(&Ayar { baslama_bekle: bekle.unwrap_or(ayar.baslama_bekle), ..ayar }, d)
            },
            cevir: &|pcm| self.yaziya_cevir(pcm, &self.on.iptal),
            onizle: Some(&|p, dur, goster| {
                self.onizle(p, dur, &|m, bag| {
                    goster(m, bag.clone());
                    if bag.strong_count() > 0 && !dur.load(Ordering::SeqCst) {
                        self.hazirla(&basladi, m, bag);
                    }
                })
            }),
            cabuk: true,
            hata_molasi: Duration::ZERO,
        };
        self.elle_duyulan(kulak.dinle_tam(ui, stop, &|| true, &devam_bekler, &dur_komutu_mu)?)
    }

    fn elle_duyulan(&self, d: Duyulan) -> Result<String, String> {
        let tikladi = self.on.bitir.load(Ordering::SeqCst) && !self.on.basili.load(Ordering::SeqCst);
        match d {
            Duyulan::Birakildi => Err("Dinleme bırakıldı.".into()),
            Duyulan::Sessizlik if tikladi => Ok(String::new()),
            Duyulan::Sessizlik => Err("Ses duyulmadı.".into()),
            Duyulan::Metin(m) if m.is_empty() => Err("Anlayamadım, yeniden dener misin?".into()),
            Duyulan::Metin(m) => Ok(m),
        }
    }

    /// Kayit surerken duraksamalardaki parcalari gecici olarak yaziya cevirir. Birden cok parcada kesin metin
    /// bundan uretilmez: kaydin tamami bitince yeniden cevrilir. Sozluk ve komutlar gecici metne uygulanmaz.
    fn onizle(&self, parcalar: Receiver<Parca>, dur: &AtomicBool, goster: &dyn Fn(&str, Weak<()>)) {
        let ayar = crate::ses_ayar::secili();
        let onceden = || self.onceden.lock().unwrap_or_else(|x| x.into_inner());
        *onceden() = None;
        let ilk = Cell::new(true);
        onizle_dongusu(parcalar, dur, goster, &|pcm| {
            // Model yuklu degilse ya da yazici doluysa beklenmez, model bunun icin yuklenmez.
            let mut y = self.yazici.dene()?;
            let y = y.as_mut().filter(|y| y.yarida_kesilir())?;
            let c = ayar.cevir(y, pcm, dur).ok()?;
            let metin = c.metin.clone();
            *onceden() = ilk.replace(false).then(|| (pcm.to_vec(), ayar.clone(), c));
            Some(metin)
        });
    }

    fn yaziya_cevir(&self, pcm: &[f32], iptal: &AtomicBool) -> Result<String, String> {
        let ayar = crate::ses_ayar::secili();
        // Tek solukta soylenen soz susulurken cevrildi; ayni ses ikinci kez cevrilip bekletilmez.
        let hazir = self.onceden.lock().unwrap_or_else(|x| x.into_inner()).take();
        if let Some((_, _, c)) = hazir.filter(|(p, a, c)| *a == ayar && !c.metin.is_empty() && ayni_soz(p, pcm)) {
            return Ok(crate::ses_ayar::duyuldu(c));
        }
        self.ayarla_cevir(pcm, &ayar, iptal).map(crate::ses_ayar::duyuldu)
    }

    /// Verilen ayarla cevirir; gerekirse once modelini yukler. Sozluk uygulanmaz.
    pub fn ayarla_cevir(&self, pcm: &[f32], ayar: &crate::ses_ayar::SesAyari, iptal: &AtomicBool) -> Result<Cevrilen, String> {
        let mut y = self.yazici.al(iptal)?;
        ayar.hazirla(&mut y).and_then(|y| ayar.cevir(y, pcm, iptal))
    }

    /// DLL isin sayisini secebiliyor ve guven veriyor mu?
    pub fn olculur(&self) -> bool {
        self.yazici.hazirla().as_ref().is_some_and(Yazici::olculur)
    }
}

/// `cevir` None donerse (yazici hazir degil) ses sonraki parcayla birlikte yeniden denenir.
fn onizle_dongusu(
    parcalar: Receiver<Parca>,
    dur: &AtomicBool,
    goster: &dyn Fn(&str, Weak<()>),
    cevir: &dyn Fn(&[f32]) -> Option<String>,
) {
    let (mut bekleyen, mut metin) = (Vec::new(), String::new());
    let mut sirada = None;
    while let Some((p, mut bag)) = sirada.take().or_else(|| parcalar.recv().ok()) {
        bekleyen.extend(p);
        for (p, yeni) in parcalar.try_iter() {
            bekleyen.extend(p);
            bag = yeni;
        }
        if dur.load(Ordering::SeqCst) {
            return;
        }
        let bas = Instant::now();
        let Some(m) = cevir(&bekleyen) else { continue };
        if dur.load(Ordering::SeqCst) {
            return;
        }
        bekleyen.clear();
        if !m.is_empty() {
            if !metin.is_empty() {
                metin.push(' ');
            }
            metin.push_str(&m);
            sirada = parcalar.try_recv().ok();
            let izin = if sirada.is_none() {
                bag.upgrade().map(|d| {
                    d.bitmis.store(crate::agiz::bitmis_mi(&metin), Ordering::Release);
                    Arc::downgrade(&d.izin)
                })
            } else {
                None
            };
            goster(&metin, izin.unwrap_or_default());
        }
        if bas.elapsed() > YAVAS_ONIZLEME {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Tutulan mikrofon surekli dinlemeye gecmez; birakinca geri doner.
    #[test]
    fn mikrofon_tek_sahipli() {
        let ses = Ses::new();
        let m = ses.mikrofon(&|| false).unwrap().unwrap();
        assert!(ses.dinliyor() && !ses.elle_al(false) && !m.birakildi());
        assert!(ses.mikrofon(&|| true).unwrap().is_none(), "beklerken iptal");
        ses.on.iptal.store(true, Ordering::SeqCst);
        assert!(m.birakildi());
        drop(m);
        assert!(!ses.dinliyor() && ses.elle_al(false));
    }

    #[test]
    fn susarken_cevrilen_ses_yeniden_cevrilmez() {
        let soz: Vec<f32> = (0..16_000).map(|i| (i as f32 * 0.3).sin() * 0.2).collect();
        let sessiz = |n: usize| (0..n).map(|i| (i as f32 * 1.7).sin() * 0.001).collect::<Vec<f32>>();
        let kat = |v: &[&[f32]]| v.concat();
        let parca = kat(&[&soz, &sessiz(6400)]);
        // Kendiliginden biten kayitta sondaki sessizlik kisaltilir, cabuk bitende biraz uzar.
        assert!(ayni_soz(&parca, &parca[..19_200]) && ayni_soz(&parca, &parca));
        assert!(ayni_soz(&parca, &kat(&[&parca, &sessiz(4800)])));
        // Duraksamadan sonra yeniden konusulmus, soz kesilmis ya da baska bir kayit.
        assert!(!ayni_soz(&parca, &kat(&[&parca, &sessiz(1600), &soz[..3200]])));
        assert!(!ayni_soz(&parca, &kat(&[&parca, &soz[..640]])));
        assert!(!ayni_soz(&parca, &parca[..12_000]) && !ayni_soz(&parca, &parca[320..]));
        assert!(!ayni_soz(&parca, &kat(&[&parca, &sessiz(16_000)])));
        assert!(!ayni_soz(&sessiz(3200), &sessiz(3200)) && !ayni_soz(&[], &[]));
        // Tikirti siniri yukseltmez.
        let mut tik = parca.clone();
        tik[17_000..17_100].fill(0.5);
        assert!(!ayni_soz(&tik, &kat(&[&tik, &soz[..3200]])));

        let ses = Ses::new();
        let hazir = |ayar| *ses.onceden.lock().unwrap() = Some((parca.clone(), ayar, Cevrilen { metin: "Chrome'u aç.".into(), sozler: vec![] }));
        let yok = AtomicBool::new(false);
        hazir(crate::ses_ayar::secili());
        assert_eq!(ses.yaziya_cevir(&parca[..19_200], &yok).unwrap(), "Chrome'u aç.");
        assert!(ses.onceden.lock().unwrap().is_none(), "sonraki soze kalmamali");
        // Uymayan ses ve degisen ayar gercek ceviriye gider; yazici dolu, orada iptal gorulur.
        let _dolu = ses.yazici.dene();
        let yok = AtomicBool::new(true);
        hazir(crate::ses_ayar::secili());
        assert!(ses.yaziya_cevir(&soz[..12_000], &yok).is_err());
        hazir(crate::ses_ayar::SesAyari { isin: 1, ..crate::ses_ayar::secili() });
        assert!(ses.yaziya_cevir(&parca, &yok).is_err());
    }

    #[test]
    fn devami_beklenen_cumleler() {
        for m in [
            "Şunu yaz.", "şunu yazsana", "Şunu yazar mısın?", "Ahmet'e şunu yaz", "Not defterini aç ve şunu yaz.",
            "Şöyle yaz", "Ona şöyle söyle", "Sıkıntılar şunlar.", "Yapılacaklar şunlardır", "İstediğim şu", "de ki",
            "Ahmet'e de ki...", "Toplantıya geleceğim ve", "istiyorum ama", "Gelemem çünkü.", "bugün ya da", "Şöyle:",
            "Mesaj at", "Mesaj at lütfen.", "Ahmet'e mesaj at.", "Ahmet’e mesaj atar mısın?", "anneme mesaj gönder",
            "ahmete whatsapptan mesaj at", "WhatsApp'tan Ahmet Yılmaz'a mesaj at", "Chrome'u aç ve Ahmet'e mesaj at",
            "Ahmet'e yaz", "Anneme söyle", "Buraya yaz", "YouTube'da ara", "Google'da arat", "not al", "Bana hatırlat",
            "Ajan, şunu yaz", "Şu şekilde", "IŞIK'A MESAJ AT",
        ] {
            assert!(devam_bekler(m), "{m}");
        }
        for m in [
            "Chrome'u aç.", "Chrome'u aç", "Ahmet'e geliyorum diye mesaj at", "Ahmet'e geliyorum yaz",
            "Bunu Ahmet'e mesaj at", "Ahmet'e geç kalacağım mesaj at", "Ahmet'e mesaj at. Yarın geliyorum.",
            "Ahmet'i ara", "Hava durumunu söyle", "Bana hava durumunu söyle", "makale yaz", "bir şiir yaz",
            "merhaba yaz", "YouTube'da müzik ara", "şunu kapat", "bunu sil", "bir bardak su", "Yarın beşte hatırlat",
            "not defterini aç", "belki", "dur", "", "...", "5", "saat kaç?", "sesi kıs", "Ali'ye mail at diyen notu aç",
            "bu yaz", "github.com", "mesajları göster", "ekran görüntüsü al", "Gruba toplantı saat beşte mesaj at",
        ] {
            assert!(!devam_bekler(m), "{m}");
        }
        assert_eq!(devamini_ekle("Şunu yaz.", " Yarın geliyorum."), "Şunu yaz Yarın geliyorum.");
        assert_eq!(devamini_ekle("Şöyle:", "tamam"), "Şöyle: tamam");
    }

    /// Sirayla verilen metinleri "duyan" kulakla `dinle_tam`; "" sessizliktir. (sonuc, dinleme sayisi)
    fn tam_dinle(ses: &Ses, u: &SahteYuzey, stop: &StopToken, sozler: &[&str]) -> (Result<Duyulan, String>, usize) {
        let sira = std::cell::Cell::new(0);
        let kulak = Kulak {
            bayrak: &ses.on,
            dinle: &|bekle, d| {
                assert_eq!(bekle, (sira.get() > 0).then_some(DEVAM_BEKLE));
                (d.izle)(Anlik { sure: Duration::from_secs(1), seviye: 0.5, sessiz: Duration::ZERO, parca: None });
                sira.set(sira.get() + 1);
                Ok(sozler.get(sira.get() - 1).filter(|s| !s.is_empty()).map(|_| vec![0.0; 8]))
            },
            cevir: &|_| {
                let m = sozler[sira.get() - 1];
                match m {
                    "<iptal>" => ses.sus(),
                    "<dur>" => stop.stop(),
                    "<oksuruk>" => return Ok(String::new()),
                    _ => {}
                }
                Ok(m.into())
            },
            onizle: None,
            cabuk: false, hata_molasi: Duration::ZERO,
        };
        ses.on.iptal.store(false, Ordering::SeqCst);
        let r = kulak.dinle_tam(u, stop, &|| true, &devam_bekler, &dur_komutu_mu);
        (r, sira.get())
    }

    #[test]
    fn yarim_cumle_devamiyla_birlesir() {
        let (ses, u, stop) = (Ses::new(), SahteYuzey::default(), StopToken::new());
        let metin = |m: &str| Ok(Duyulan::Metin(m.into()));
        assert_eq!(tam_dinle(&ses, &u, &stop, &["Chrome'u aç."]), (metin("Chrome'u aç."), 1));
        assert!(!u.0.lock().unwrap().iter().any(|m| m.contains("Devam et")));
        let r = tam_dinle(&ses, &u, &stop, &["Ahmet'e mesaj at.", "Yarın geliyorum."]);
        assert_eq!(r, (metin("Ahmet'e mesaj at Yarın geliyorum."), 2));
        assert!(u.0.lock().unwrap().contains(&"say Devam et, dinliyorum…".to_string()));
        // Devam gelmezse eldeki gider; en cok uc uzatma.
        assert_eq!(tam_dinle(&ses, &u, &stop, &["Şunu yaz", ""]), (metin("Şunu yaz"), 2));
        assert_eq!(tam_dinle(&ses, &u, &stop, &["Şunu yaz", "<oksuruk>", "merhaba"]), (metin("Şunu yaz merhaba"), 3));
        assert_eq!(tam_dinle(&ses, &u, &stop, &["a ve", "b ve", "c ve", "d ve", "e"]), (metin("a ve b ve c ve d ve"), 4));
        // Durdurma her asamada kazanir ve eldeki metni dusurur.
        assert_eq!(tam_dinle(&ses, &u, &stop, &["Şunu yaz", "İptal."]), (metin("İptal."), 2));
        assert_eq!(tam_dinle(&ses, &u, &stop, &["Şunu yaz", "<iptal>"]), (Ok(Duyulan::Birakildi), 2));
        assert_eq!(tam_dinle(&ses, &u, &stop, &["<iptal>"]), (Ok(Duyulan::Birakildi), 1));
        // Basili tutmada kullanici biraktiysa soz bitmistir.
        ses.on.basili.store(true, Ordering::SeqCst);
        assert_eq!(tam_dinle(&ses, &u, &stop, &["Şunu yaz", "x"]), (metin("Şunu yaz"), 1));
        ses.kisa_tik();
        assert_eq!(tam_dinle(&ses, &u, &stop, &["Şunu yaz", "<dur>"]), (Ok(Duyulan::Birakildi), 2));
        let k = u.0.lock().unwrap();
        let say = |ne: &str| k.iter().filter(|m| m.starts_with(ne)).count();
        assert_eq!(say("gosterge 1"), say("gosterge bitti"), "{k:?}");
    }

    #[test]
    fn onizleme_gecici_kalir_ve_kaydi_bekletmez() {
        let (ses, u, stop) = (Ses::new(), SahteYuzey::default(), StopToken::new());
        let suren = AtomicBool::new(false);
        let kulak = Kulak {
            bayrak: &ses.on,
            dinle: &|_, d| {
                let bas = Instant::now();
                for i in 0..4 {
                    (d.izle)(Anlik { sure: Duration::ZERO, seviye: 0.0, sessiz: Duration::ZERO, parca: Some(&[i as f32; 4]) });
                }
                assert!(bas.elapsed() < Duration::from_millis(100), "kayit onizlemeyi bekledi");
                while !suren.load(Ordering::SeqCst) {
                    std::thread::yield_now();
                }
                Ok(Some(vec![1.0; 16]))
            },
            cevir: &|pcm| {
                assert_eq!(pcm.len(), 16, "kesin metin butun kayittan uretilir");
                Ok("kesin".into())
            },
            // Suren onizleme ancak "dur" ile biter; metni artik gosterilmez.
            onizle: Some(&|p, dur, goster| {
                onizle_dongusu(p, dur, goster, &|_| {
                    suren.store(true, Ordering::SeqCst);
                    while !dur.load(Ordering::SeqCst) {
                        std::thread::yield_now();
                    }
                    Some("dur".into())
                })
            }),
            cabuk: false, hata_molasi: Duration::ZERO,
        };
        let r = kulak.dinle_tam(&u, &stop, &|| true, &devam_bekler, &dur_komutu_mu);
        assert_eq!(r, Ok(Duyulan::Metin("kesin".into())));
        assert_eq!(stop.state(), GuardState::Ready);
        let k = u.0.lock().unwrap();
        assert!(!k.iter().any(|m| m.starts_with("gecici")), "{k:?}");
    }

    #[test]
    fn bir_sozde_tek_hazirlik_baslar() {
        let (ses, kac) = (Ses::new(), Arc::new(AtomicU64::new(0)));
        let k = kac.clone();
        ses.hazirligi_bagla(move |m, _| {
            k.fetch_add(1, Ordering::SeqCst);
            m.contains("aç")
        });
        let b = AtomicBool::new(false);
        for m in ["Spotify'ı", "Spotify'ı aç", "Spotify'ı aç ve çal"] {
            ses.hazirla(&b, m, Weak::new());
        }
        assert_eq!(kac.load(Ordering::SeqCst), 2, "basladiktan sonra sorulmaz");
        // Vazgecilen sozden is cikmaz.
        ses.on.iptal.store(true, Ordering::SeqCst);
        ses.hazirla(&AtomicBool::new(false), "Spotify'ı aç", Weak::new());
        assert_eq!(kac.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn gec_cevrilen_parca_yeni_komutu_kesmez_ve_hazirlik_baslatmaz() {
        let (tx, rx) = channel();
        let ilk = RefCell::new(Some(Arc::new(Duraklama::default())));
        tx.send((vec![0.5; 4], Arc::downgrade(ilk.borrow().as_ref().unwrap()))).unwrap();
        drop(tx);
        let gorundu = Cell::new(false);
        onizle_dongusu(rx, &AtomicBool::new(false), &|_, izin| {
            gorundu.set(true);
            assert!(izin.upgrade().is_none());
        }, &|_| {
            ilk.take(); // Ceviri surerken tekrar konustu.
            Some("Chrome'u aç".into())
        });
        assert!(gorundu.get());
    }

    #[test]
    fn onizleme_parcalari_kayipsiz_biriktirir() {
        let (tx, rx) = channel();
        for i in 0..5 {
            tx.send((vec![i as f32; 3], Weak::new())).unwrap();
        }
        let (gorulen, gosterilen, deneme) =
            (Mutex::new(Vec::new()), Mutex::new(Vec::new()), std::cell::Cell::new(0));
        let dur = AtomicBool::new(false);
        std::thread::scope(|s| {
            s.spawn(|| {
                std::thread::sleep(Duration::from_millis(80));
                tx.send((vec![9.0; 3], Weak::new())).unwrap();
                std::thread::sleep(Duration::from_millis(80));
                tx.send((vec![7.0; 3], Weak::new())).unwrap();
                drop(tx);
            });
            onizle_dongusu(rx, &dur, &|m, _| gosterilen.lock().unwrap().push(m.to_string()), &|p| {
                deneme.set(deneme.get() + 1);
                // Ilk denemede yazici mesgul: ses atilmaz.
                (deneme.get() > 1).then(|| {
                    gorulen.lock().unwrap().extend_from_slice(p);
                    format!("p{}", deneme.get())
                })
            });
        });
        assert_eq!(gorulen.lock().unwrap().len(), 7 * 3);
        assert_eq!(*gosterilen.lock().unwrap(), ["p2", "p2 p3"]);
    }

    #[test]
    fn dur_komutu_taninir() {
        for s in ["Ajan, dur!", "ajan dur", "Hey Ajan dur.", "Acan, dur.", "Ajanı durdur", "dur", "Dur!", "DURDUR.", "iptal", "İptal et", "bırak", "stop", "  dur  "] {
            assert!(dur_komutu_mu(s), "{s}");
        }
        for s in ["Ajan, durum ne", "Ajan", "aman dur", "ajan orada dur", "durum ne", "müziği durdur", "durdurma düğmesine bas", "not defterini aç"] {
            assert!(!dur_komutu_mu(s), "{s}");
        }
    }

    #[test]
    fn sohbet_kapat_taninir() {
        for s in ["sohbeti kapat", "Sohbeti bitir.", "Dinlemeyi kapat!", "sessiz ol", "sus"] {
            assert!(sohbet_kapat_komutu_mu(s), "{s}");
        }
        for s in ["sohbet aç", "not defterini kapat"] {
            assert!(!sohbet_kapat_komutu_mu(s), "{s}");
        }
    }

    #[test]
    fn uyandirma_sozcugu_ayiklanir() {
        assert_eq!(uyandirma_ayikla("not defterini aç", None), Some("not defterini aç".into()));
        assert_eq!(
            uyandirma_ayikla("Ajan, not defterini aç", Some("ajan")),
            Some("not defterini aç".into())
        );
        assert_eq!(
            uyandirma_ayikla("Hey ajan: aşağı kaydır", Some("ajan")),
            Some("aşağı kaydır".into())
        );
        assert_eq!(uyandirma_ayikla("odadaki başka konuşma", Some("ajan")), None);
        assert_eq!(uyandirma_ayikla("ajan", Some("ajan")), None);
        assert_eq!(uyandirma_sonrasi("Hey Ajan…", Some("ajan")), Some(""));
        // Bozuk yazilan "Ajan" yalniz seslenme ya da net komutsa.
        for m in ["Acan, müzik çal", "Ajans! müzik çal"] {
            assert_eq!(uyandirma_ayikla(m, Some("Ajan")), Some("müzik çal".into()), "{m}");
        }
        assert_eq!(uyandirma_ayikla("Ajanı Chrome'u aç", Some("ajan")), Some("Chrome'u aç".into()));
        for m in ["Ajans haberlerine göre", "Açan çiçekler", "Ajanı yakaladılar.", "gizli ajan, kaç", "Aman, dikkat", "Alan, dur"] {
            assert_eq!(uyandirma_ayikla(m, Some("ajan")), None, "{m}");
        }
        assert_eq!(uyandirma_ayikla("Acan, müzik çal", Some("jarvis")), None);
    }

    #[test]
    fn is_surerken_yalniz_dur_ve_cagri_gecer() {
        const KISA: usize = 16_000;
        let n = |m: &str| niyet_bul(m, Some("ajan"), true, KISA, None);
        for m in ["Dur.", "durdur", "iptal", "bırak", "Ajan, dur"] {
            assert_eq!(n(m), Niyet::Dur, "{m}");
            assert_eq!(niyet_bul(m, Some("ajan"), true, KISA_SOZ + 1, None), Niyet::Yok, "{m}");
            // Is yokken sinir bugunku gibi.
            assert_eq!(niyet_bul(m, None, false, KISA_SOZ + 1, None), Niyet::Dur, "{m}");
        }
        assert_eq!(n("Dinlemeyi kapat."), Niyet::Kapat);
        assert_eq!(n("Ajan, sus"), Niyet::Kapat);
        assert_eq!(n("Ajan, şimdi Chrome'u aç"), Niyet::Is("şimdi Chrome'u aç".into()));
        for m in ["Chrome'u aç", "evet", "izin ver", "Sonra adam dur dedi ve kaçtı", "Ajan", "dur bir dakika bakalım", "..."] {
            assert_eq!(n(m), Niyet::Yok, "{m}");
        }
        assert_eq!(niyet_bul("Jarvis, dur", Some("jarvis"), true, KISA, None), Niyet::Dur);
        assert_eq!(niyet_bul("Ajan, Chrome'u aç", Some("jarvis"), true, KISA, None), Niyet::Yok);
    }

    #[test]
    fn bosta_kes_dinlemeyi_kapatmaz() {
        assert_eq!(niyet_bul("Kes", None, false, 8000, None), Niyet::Is("Kes".into()));
        assert_eq!(niyet_bul("Kes", None, true, 8000, None), Niyet::Dur);
        assert_eq!(niyet_bul("Dur", None, false, 8000, None), Niyet::Dur);
    }

    #[test]
    fn selamla_baslayan_uyandirma_sozcugu() {
        for uy in ["Hey Ajan", "hey-ajan"] {
            assert_eq!(uyandirma_ayikla("Hey Ajan, Chrome'u aç", Some(uy)).as_deref(), Some("Chrome'u aç"));
            assert_eq!(uyandirma_ayikla("Hey Ali, Chrome'u aç", Some(uy)), None);
        }
        assert_eq!(uyandirma_ayikla("Hey Jarvis, dur", Some("jarvis")).as_deref(), Some("dur"));
    }

    #[test]
    fn ozel_sozcukle_ve_yankida_susturulur() {
        assert!(susturur_mu("Jarvis, dur", Some("jarvis"), false, None));
        assert!(susturur_mu("Tamam sus", None, true, Some("Tamam, açıyorum")));
        assert!(!susturur_mu("Tamam sus", None, true, Some("Susmam için sus de")));
    }

    #[test]
    fn birakilan_tus_baska_kaydi_bitirmez() {
        let s = Ses::new();
        s.sahip.store(ELLE, Ordering::SeqCst);
        s.basili_bitir();
        assert!(!s.on.bitir.load(Ordering::SeqCst));
        s.on.basili.store(true, Ordering::SeqCst);
        s.basili_bitir();
        assert!(s.on.bitir.load(Ordering::SeqCst));
    }

    #[test]
    fn kendi_sesi_komut_sanilmaz() {
        let s = Some("Dosya hazır. Durdurmak için dur de, Chrome'u açtım.");
        for is_var in [true, false] {
            let n = |m: &str| niyet_bul(m, None, is_var, 8000, s);
            assert_eq!(n("Durdurmak için dur de"), Niyet::Yok);
            assert_eq!(n("dur"), Niyet::Yok, "soylenende gecen dur");
            assert_eq!(n("Dosya hazır Chrome'u açtı"), Niyet::Yok);
            assert_eq!(n("Hava nasıl"), Niyet::Yok, "konusurken yalniz dur");
            assert_eq!(n("İptal"), Niyet::Dur);
            assert_eq!(niyet_bul("dur", None, is_var, 8000, Some("Chrome açıldı.")), Niyet::Dur);
        }
    }

    /// Mesgul iken sirayla `sozler`i duyan oturum. Sozler bitince oturum kapanir. (yuzey, istekler, stop, on kulak sayisi)
    fn iste_dinle(sozler: &[&str], soylenen: Option<&str>, uzun: bool) -> (Vec<String>, Vec<String>, GuardState, usize) {
        modda_dinle(false, sozler, soylenen, uzun)
    }

    fn modda_dinle(canli: bool, sozler: &[&str], soylenen: Option<&str>, uzun: bool) -> (Vec<String>, Vec<String>, GuardState, usize) {
        let (ses, u, stop) = (Ses::new(), SahteYuzey::default(), StopToken::new());
        ses.canli_dene.store(canli, Ordering::SeqCst);
        let (tx, rx) = channel();
        let (sira, on) = (Cell::new(0), Cell::new(0));
        let kulaklar = Kulaklar {
            on: Kulak {
                bayrak: &ses.on,
                dinle: &|_, _| {
                    on.set(on.get() + 1);
                    ses.sohbet.kapat();
                    Ok(None)
                },
                cevir: &|_| unreachable!(),
                onizle: None,
                cabuk: false, hata_molasi: Duration::ZERO,
            },
            arka: Kulak {
                bayrak: &ses.arka,
                dinle: &|_, d| {
                    assert!(!ses.dinliyor(), "is surerken gosterge dinliyor olmaz");
                    (d.izle)(Anlik { sure: Duration::from_secs(1), seviye: 0.5, sessiz: Duration::ZERO, parca: None });
                    sira.set(sira.get() + 1);
                    match sozler.get(sira.get() - 1) {
                        Some(_) => Ok(Some(vec![0.0; if uzun { KISA_SOZ + 1 } else { 8000 }])),
                        None => {
                            ses.sohbet.kapat();
                            Ok(None)
                        }
                    }
                },
                cevir: &|_| match sozler[sira.get() - 1] {
                    "<kapat>" => {
                        ses.sohbet.kapat();
                        Ok("Ajan, geç kalan istek".into())
                    }
                    "<hata>" => Err("Mikrofon koptu".into()),
                    s => Ok(s.into()),
                },
                onizle: None,
                cabuk: false, hata_molasi: Duration::ZERO,
            },
            soylenen: &|| soylenen.map(|m| Soylenen { metin: m.into(), gecen: None, kulaklik: false }),
            sustur: &|| {},
        };
        let no = ses.sohbet.ac().unwrap();
        ses.sohbet_dongusu(no, &u, &stop, &AtomicBool::new(true), &tx, &kulaklar);
        assert_eq!(ses.sahip.load(Ordering::SeqCst), BOS);
        drop(kulaklar);
        drop(tx);
        let k = u.0.lock().unwrap().clone();
        (k, rx.iter().map(|(m, sesli)| { assert!(sesli); m }).collect(), stop.state(), on.get())
    }

    #[test]
    fn canli_modda_is_surerken_duzeltme_cagirmadan_gider() {
        let (k, istek, durum, _) = modda_dinle(true, &["Hayır, soldakine tıkla", "Ajan, sesi kıs", "Ajan…", "Chrome'u aç"], None, false);
        assert_eq!(istek, ["Hayır, soldakine tıkla", "sesi kıs", "Chrome'u aç"], "{k:?}");
        assert_eq!(durum, GuardState::Ready);
        // Mod kapaliyken eskisi gibi.
        assert!(iste_dinle(&["Hayır, soldakine tıkla"], None, false).1.is_empty());
        // Bekleyen izne sesle cevap verilemez; gurultu istek olmaz.
        let (_, istek, durum, _) = modda_dinle(true, &["evet", "izin ver", "Tamam, onayla.", "...", "hmm"], None, false);
        assert!(istek.is_empty() && durum == GuardState::Ready, "{istek:?}");
    }

    #[test]
    fn canli_modda_dur_ve_iptal_once_gelir() {
        for m in ["Dur.", "Ajan, dur", "iptal", "Dur, yanlış oldu", "dur dur dur", "İptal, vazgeçtim", "Vazgeç"] {
            for uzun in [false, true] {
                let (_, istek, durum, _) = modda_dinle(true, &[m, "Chrome'u aç"], None, uzun);
                assert!(istek.is_empty() && durum == GuardState::Stopped, "{m}: {istek:?}");
            }
        }
        // Ne yapilacagi da soylendiyse is durup duzeltmeyle surer.
        for m in ["Dur, kalınlığı 10 mm yap", "Ajan, dur kalınlığı 10 mm yap."] {
            let (_, istek, durum, _) = modda_dinle(true, &[m], None, false);
            assert!(istek.len() == 1 && istek[0].starts_with("Dur, kalınlığı 10 mm yap") && durum == GuardState::Ready, "{m}: {istek:?}");
        }
        for m in ["Dur, gönderme", "Dur, yanlış oldu", "dur dur dur", "Durumu değiştir yap", "Dur yap"] {
            assert!(dur_duzeltmesi(m, None).is_none(), "{m}");
        }
        assert!(dur_surer("Dur, kalınlığı", None) && !dur_surer("dur dur", None) && !dur_surer("Ajan, dur.", None));
        for m in ["Durdur müziği", "Durumu göster", "İptal düğmesine bas"] {
            assert!(!canli_dur(m, None), "{m}");
        }
        let s = Some("Dosyayı açıyorum, biraz sürebilir.");
        assert_eq!(modda_dinle(true, &["dosyayı açıyorum dur"], s, true).2, GuardState::Stopped);
    }

    #[test]
    fn canli_modda_kendi_sesi_istek_olmaz() {
        let s = "Yarın hava yağmurlu olacak, şemsiye almayı unutma.";
        let n = |m: &str, kesik| canli_niyet(m, None, true, kesik, Some(s));
        // Yanlis yazilmis yanki da.
        for m in ["Yarın hava yağmurlu olacak", "yarım hava yağmur olacak", "şemsiye almayı unut", "hava"] {
            assert_eq!(n(m, false), CanliNiyet::Niyet(Niyet::Yok), "{m}");
        }
        assert_eq!(n("Soldaki pencereyi kapat", false), CanliNiyet::Niyet(Niyet::Is("Soldaki pencereyi kapat".into())));
        // Yankiyla karisan ya da yarida kesilen soz calistirilmaz.
        assert_eq!(n("hava yağmurlu soldaki pencereyi", false), CanliNiyet::Tekrar);
        assert_eq!(n("Soldaki pencereyi kapat", true), CanliNiyet::Tekrar);
        assert_eq!(canli_niyet("evet onayla", None, false, false, Some(s)), CanliNiyet::Niyet(Niyet::Yok));
        // Ayardaki ozel sozcuk canlida da aranir.
        assert_eq!(canli_niyet("Sesi biraz kıs", Some("jarvis"), true, false, None), CanliNiyet::Niyet(Niyet::Yok));
        assert_eq!(canli_niyet("Jarvis, sesi kıs", Some("jarvis"), true, false, None), CanliNiyet::Niyet(Niyet::Is("sesi kıs".into())));
        assert_eq!(canli_niyet("Jarvis, dur", Some("jarvis"), true, false, None), CanliNiyet::Niyet(Niyet::Dur));
    }

    /// Is yokken Ajan cevabini okurken duyulan soz. (giden istekler, susturma sayisi, oturum acik kaldi mi)
    fn okurken_duy(soz: &'static str, kulaklik: bool, sure_ms: u64) -> (Vec<String>, usize, bool) {
        let (ses, u, stop) = (Ses::new(), SahteYuzey::default(), StopToken::new());
        let (tx, rx) = channel();
        let (tur, sustu, acikti) = (Cell::new(0), Cell::new(0), Cell::new(false));
        let dinle = |_: Option<Duration>, d: &Denetim| {
                tur.set(tur.get() + 1);
                if tur.get() > 1 {
                    acikti.set(ses.sohbet.var_mi());
                    ses.sohbet.kapat();
                    return Ok(None);
                }
                (d.izle)(Anlik { sure: Duration::from_millis(sure_ms), seviye: 0.5, sessiz: Duration::ZERO, parca: None });
                Ok(Some(vec![0.0; 8000]))
        };
        let cevir = |_: &[f32]| Ok(soz.into());
        let kulak = |b| Kulak {
            bayrak: b,
            dinle: &dinle,
            cevir: &cevir,
            onizle: None,
            cabuk: true,
            hata_molasi: Duration::ZERO,
        };
        let k = Kulaklar {
            on: kulak(&ses.on),
            arka: kulak(&ses.arka),
            soylenen: &|| (tur.get() < 2 && sustu.get() == 0).then(|| Soylenen { metin: "Yarın hava yağmurlu olacak.".into(), gecen: None, kulaklik }),
            sustur: &|| sustu.set(sustu.get() + 1),
        };
        let no = ses.sohbet.ac().unwrap();
        ses.sohbet_dongusu(no, &u, &stop, &AtomicBool::new(false), &tx, &k);
        drop(tx);
        assert_eq!(stop.state(), GuardState::Ready, "{soz}: yalniz ses kesilir");
        (rx.iter().map(|(m, _)| m).collect(), sustu.get(), acikti.get())
    }

    #[test]
    fn cevap_okunurken_araya_girilir() {
        // Kulaklikla: konusunca susar, istek gider.
        assert_eq!(okurken_duy("Sesi kıs", true, 700), (vec!["Sesi kıs".into()], 1, true));
        assert_eq!(okurken_duy("Hava yağmurlu mu yarın", true, 700).0.len(), 1, "kulaklikta yanki olmaz");
        // Kisa ses susturmaz.
        assert_eq!(okurken_duy("", true, 400), (vec![], 0, true));
        for m in ["Dur.", "Ajan, dur", "sus", "yeter"] {
            assert_eq!(okurken_duy(m, true, 700).0.len(), 0, "{m}");
            assert_eq!(okurken_duy(m, false, 700), (vec![], 1, true), "{m}");
        }
        // Hoparlorden: karisik kayitta "dur" anlasilir, baska soz istek sayilmaz.
        assert_eq!(okurken_duy("Yarın hava dur yağmurlu", false, 700), (vec![], 1, true));
        for m in ["Yarın hava yağmurlu", "Chrome'u aç", "Dosyaları sil"] {
            assert_eq!(okurken_duy(m, false, 700), (vec![], 0, true), "{m}");
        }
    }

    #[test]
    fn hoparlorde_kendi_sozu_ve_dur_ayrilir() {
        let s = "Dosyayı açıyorum, biraz sürebilir.";
        assert!(kesin_yanki("Dosyayı açıyorum biraz", s) && kesin_yanki("dosyayı açıyorum biraz sürer", s));
        for m in ["Dosyayı aç", "Sesi kıs", "biraz açıyorum dosyayı", ""] {
            assert!(!kesin_yanki(m, s), "{m}");
        }
        assert!(karisik_dur("dosyayı dur açıyorum", s) && !karisik_dur("dosyayı açıyorum", s));
        assert!(!karisik_dur("durdurmak için dur de", "Durdurmak için dur de"));
        // Is surerken, hoparlorden okurken: uzun kayitta bile isi durdurur.
        let (_, istek, durum, _) = iste_dinle(&["dosyayı açıyorum dur"], Some(s), true);
        assert!(istek.is_empty() && durum == GuardState::Stopped);
        assert_eq!(iste_dinle(&["dosyayı açıyorum biraz"], Some(s), true).2, GuardState::Ready);
    }

    /// Bitmis cumlede kayit kisa sessizlikte biter; yarim cumlede bitmez.
    #[test]
    fn bitmis_cumle_uzun_sessizlik_beklemez() {
        for (soz, cabuk, biter) in [("Müziği durdur.", true, true), ("Müziği durdur.", false, false), ("YouTube'da", true, false)] {
            let (ses, u) = (Ses::new(), SahteYuzey::default());
            let bitti = Cell::new(false);
            let kulak = Kulak {
                bayrak: &ses.on,
                dinle: &|_, d| {
                    let anlik = |ms, parca| Anlik { sure: Duration::from_secs(1), seviye: 0.0, sessiz: Duration::from_millis(ms), parca };
                    (d.izle)(anlik(400, Some(&[0.0; 4])));
                    assert!(!(d.bitir)());
                    std::thread::sleep(Duration::from_millis(80));
                    (d.izle)(anlik(420, None));
                    assert!(!(d.bitir)(), "sessizlik daha dolmadi");
                    (d.izle)(anlik(500, None));
                    ses.on.basili.store(true, Ordering::SeqCst);
                    assert!(!(d.bitir)(), "basili tutarken kesilmemeli");
                    ses.on.basili.store(false, Ordering::SeqCst);
                    bitti.set((d.bitir)());
                    // Yeniden konusmaya basladi.
                    (d.izle)(anlik(0, None));
                    assert!(!(d.bitir)());
                    (d.izle)(anlik(500, None));
                    assert!(!(d.bitir)(), "eski onizleme sonraki duraksamayi bitiremez");
                    Ok(Some(vec![0.0; 4]))
                },
                cevir: &|_| Ok(soz.into()),
                onizle: Some(&|p, dur, goster| onizle_dongusu(p, dur, goster, &|_| Some(soz.into()))),
                cabuk,
                hata_molasi: Duration::ZERO,
            };
            assert_eq!(kulak.dinle_ve_cevir(&u, &StopToken::new(), &|| true, None), Ok(Duyulan::Metin(soz.into())));
            assert_eq!(bitti.get(), biter, "{soz} {cabuk}");
        }
    }

    #[test]
    fn is_surerken_gurultu_ve_video_iz_birakmaz() {
        let video = ["", "Sonra dedim ki dur orada", "Chrome'u açıyoruz", "evet izin ver", "Ajans haberlerine göre"];
        let (k, istek, durum, on) = iste_dinle(&video, None, false);
        assert!(k.is_empty(), "suren isin yazisina dokunuldu: {k:?}");
        assert!(istek.is_empty() && durum == GuardState::Ready && on == 0);
        // Uzun kayittan cikan tek "dur" da komut degil.
        let (k, _, durum, _) = iste_dinle(&["Dur."], None, true);
        assert!(k.is_empty() && durum == GuardState::Ready, "{k:?}");
        // Tek hata sessiz gecer.
        assert!(iste_dinle(&["<hata>", "x"], None, false).0.is_empty());
    }

    #[test]
    fn is_surerken_dur_her_seyi_durdurur() {
        for m in ["Dur.", "Ajan, dur!", "iptal"] {
            let (k, istek, durum, _) = iste_dinle(&["müzik sesi", m, "Ajan, Chrome'u aç"], None, false);
            assert_eq!(durum, GuardState::Stopped, "{m}");
            assert!(istek.is_empty() && k.contains(&"bildir Durduruldu.".into()), "{k:?}");
        }
        // Cagirip duraksadiktan sonra.
        assert_eq!(iste_dinle(&["Ajan.", "dur"], None, false).2, GuardState::Stopped);
    }

    #[test]
    fn is_surerken_cagri_yeni_istegi_sirayla_gonderir() {
        let (k, istek, durum, _) = iste_dinle(&["Ajan, şimdi Chrome'u aç", "Hey Ajan sesi kıs"], None, false);
        assert_eq!(istek, ["şimdi Chrome'u aç", "sesi kıs"]);
        assert_eq!((k.len(), durum), (2, GuardState::Ready), "{k:?}");
        assert_eq!(iste_dinle(&["Ajan…", "Chrome'u aç"], None, false).1, ["Chrome'u aç"]);
        // Oturum kapanirken cevrilen soz gitmez.
        assert!(iste_dinle(&["<kapat>"], None, false).1.is_empty());
        // Ajan'in kendi sesi.
        let s = Some("Ajan, Chrome'u aç diyebilirsin; dur dersen dururum.");
        let (k, istek, durum, _) = iste_dinle(&["Ajan, Chrome'u aç", "Ajan, müzik çal", "dur"], s, false);
        assert!(k.is_empty() && istek.is_empty() && durum == GuardState::Ready, "{k:?}");
    }

    /// Bekleyen onay "dur"la reddedilir; sesli "evet" onay sayilmaz.
    #[test]
    fn onay_beklerken_sesle_izin_verilemez() {
        let evet = iste_dinle(&["evet", "izin ver", "onayla"], None, false);
        assert!(evet.0.is_empty() && evet.1.is_empty() && evet.2 == GuardState::Ready);
        // `Ui::ask` durdurulmus belirtecte false doner.
        assert_eq!(iste_dinle(&["dur"], None, false).2, GuardState::Stopped);
    }

    #[test]
    fn is_baslayip_bitince_kulak_degisir() {
        let (ses, u, stop, mesgul) = (Ses::new(), SahteYuzey::default(), StopToken::new(), AtomicBool::new(false));
        let (tx, rx) = channel();
        let sira = RefCell::new(Vec::new());
        // Kimse konusmazken yalniz `iptal` bitirir.
        let bekle = |ad: &'static str, d: &Denetim, is: bool| {
            sira.borrow_mut().push(ad);
            if sira.borrow().len() == 3 {
                ses.sohbet.kapat();
                return Ok(None);
            }
            mesgul.store(is, Ordering::SeqCst);
            let bas = Instant::now();
            while !(d.iptal)() {
                assert!(bas.elapsed() < Duration::from_secs(5), "{ad} birakmadi");
                std::thread::sleep(Duration::from_millis(5));
            }
            Ok(None)
        };
        let k = Kulaklar {
            on: Kulak { bayrak: &ses.on, dinle: &|_, d| bekle("on", d, true), cevir: &|_| unreachable!(), onizle: None, cabuk: false, hata_molasi: Duration::ZERO },
            arka: Kulak { bayrak: &ses.arka, dinle: &|_, d| bekle("arka", d, false), cevir: &|_| unreachable!(), onizle: None, cabuk: false, hata_molasi: Duration::ZERO },
            soylenen: &|| None, sustur: &|| {},
        };
        let no = ses.sohbet.ac().unwrap();
        ses.sohbet_dongusu(no, &u, &stop, &mesgul, &tx, &k);
        assert_eq!(*sira.borrow(), ["on", "arka", "on"]);
        assert!(rx.try_recv().is_err());
    }

    /// Soz surerken baska yerden is baslarsa cagirma sozcugu aranir.
    #[test]
    fn soz_surerken_baslayan_is_cevre_sesiyle_kesilmez() {
        for (soz, giden) in [("Chrome'u açıyoruz", 0), ("Ajan, Chrome'u aç", 1)] {
            let (ses, u, stop, mesgul) = (Ses::new(), SahteYuzey::default(), StopToken::new(), AtomicBool::new(false));
            let (tx, rx) = channel();
            let dinle = |_: Option<Duration>, d: &Denetim| {
                if mesgul.swap(true, Ordering::SeqCst) {
                    ses.sohbet.kapat();
                    return Ok(None);
                }
                mesgul.store(false, Ordering::SeqCst);
                (d.izle)(Anlik { sure: Duration::from_secs(1), seviye: 0.5, sessiz: Duration::ZERO, parca: None });
                mesgul.store(true, Ordering::SeqCst);
                assert!(!(d.iptal)(), "baslayan soz kesilmez");
                Ok(Some(vec![0.0; 8000]))
            };
            let cevir = |_: &[f32]| Ok(soz.into());
            let kulak = |bayrak| Kulak {
                bayrak,
                dinle: &dinle,
                cevir: &cevir,
                onizle: None,
                cabuk: false, hata_molasi: Duration::ZERO,
            };
            let k = Kulaklar { on: kulak(&ses.on), arka: kulak(&ses.arka), soylenen: &|| None, sustur: &|| {} };
            let no = ses.sohbet.ac().unwrap();
            ses.sohbet_dongusu(no, &u, &stop, &mesgul, &tx, &k);
            assert_eq!(rx.try_iter().count(), giden, "{soz}");
        }
    }

    #[test]
    fn dugme_arkadan_dinleyenin_yerine_gecer() {
        let ses = Ses::new();
        let u = SahteYuzey::default();
        let (tx, rx) = channel();
        let tur = Cell::new(0);
        let dinle = |_: Option<Duration>, d: &Denetim| {
            tur.set(tur.get() + 1);
            (d.izle)(Anlik { sure: Duration::from_secs(1), seviye: 0.5, sessiz: Duration::ZERO, parca: None });
            assert!(ses.elle_al(true));
            assert!((d.iptal)() && ses.dinliyor(), "arka kulak birakmali");
            assert!(!ses.elle_al(false), "ikinci basis yok sayilir");
            ses.kisa_tik();
            assert!(!ses.on.basili.load(Ordering::SeqCst));
            ses.sohbet.kapat();
            Ok(Some(vec![0.0; 8000]))
        };
        let kulak = |bayrak| Kulak {
            bayrak,
            dinle: &dinle,
            cevir: &|_| unreachable!("birakilan kayit cevrilmez"),
            onizle: None,
            cabuk: false, hata_molasi: Duration::ZERO,
        };
        let k = Kulaklar { on: kulak(&ses.on), arka: kulak(&ses.arka), soylenen: &|| None, sustur: &|| {} };
        let no = ses.sohbet.ac().unwrap();
        ses.sohbet_dongusu(no, &u, &StopToken::new(), &AtomicBool::new(true), &tx, &k);
        assert_eq!((tur.get(), ses.sahip.load(Ordering::SeqCst)), (1, ELLE), "eski dongu dugmenin mikrofonunu birakmamali");
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn ikinci_tik_bitirip_cevirir_konusma_yoksa_sessiz_kapanir() {
        let (ses, u, stop) = (Ses::new(), SahteYuzey::default(), StopToken::new());
        assert!(!ses.tikla_bitir(), "dinlenmiyorken baslatmali");
        let dinle = |konusma: bool, metin: &str| {
            assert!(ses.elle_al(false));
            let kulak = Kulak {
                bayrak: &ses.on,
                dinle: &|bekle, d| {
                    assert_eq!(bekle, None, "bitirilen soz uzatilmaz");
                    assert!(ses.tikla_bitir());
                    assert!((d.bitir)() && !(d.iptal)());
                    Ok(konusma.then(|| vec![0.0; 8000]))
                },
                cevir: &|_| Ok(metin.into()),
                onizle: None,
                cabuk: false, hata_molasi: Duration::ZERO,
            };
            let d = kulak.dinle_tam(&u, &stop, &|| true, &devam_bekler, &dur_komutu_mu).unwrap();
            let r = ses.elle_duyulan(d);
            ses.sahip.store(BOS, Ordering::SeqCst);
            r
        };
        assert_eq!(dinle(true, "Ahmet'e mesaj at"), Ok("Ahmet'e mesaj at".into()));
        assert_eq!(dinle(false, ""), Ok(String::new()));
        assert_eq!(dinle(true, ""), Err("Anlayamadım, yeniden dener misin?".into()));
        // Tiklanmadan ses gelmezse bugunku gibi soylenir.
        ses.on.sifirla(false);
        assert!(ses.elle_duyulan(Duyulan::Sessizlik).is_err());
        // Surekli dinlemede tik sozu atar.
        ses.sahip.store(SOHBET, Ordering::SeqCst);
        assert!(ses.tikla_bitir() && ses.on.iptal.load(Ordering::SeqCst) && !ses.on.bitir.load(Ordering::SeqCst));
    }

    #[test]
    fn yazici_mesgulken_iptal_beklemez() {
        let ses = Ses::new();
        let tutan = ses.yazici.yer.lock().unwrap();
        let bas = Instant::now();
        std::thread::scope(|s| {
            let t = s.spawn(|| ses.yaziya_cevir(&[0.0; 8000], &ses.arka.iptal));
            std::thread::sleep(Duration::from_millis(50));
            ses.sus();
            assert!(t.join().unwrap().is_err());
        });
        drop(tutan);
        assert!(bas.elapsed() < Duration::from_secs(2));
    }

    #[derive(Default)]
    struct SahteYuzey(Mutex<Vec<String>>);
    impl Yuzey for SahteYuzey {
        fn say(&self, m: &str) {
            self.0.lock().unwrap().push(format!("say {m}"));
        }
        fn notify(&self, m: &str) {
            self.0.lock().unwrap().push(format!("bildir {m}"));
        }
        fn set_chat_mode(&self, acik: bool) {
            self.0.lock().unwrap().push(format!("kip {acik}"));
        }
        fn dinleme_goster(&self, sure: Duration, _seviye: f32) {
            self.0.lock().unwrap().push(format!("gosterge {}", sure.as_secs()));
        }
        fn dinleme_bitti(&self) {
            self.0.lock().unwrap().push("gosterge bitti".into());
        }
        fn onizleme(&self, m: &str) {
            self.0.lock().unwrap().push(format!("gecici {m}"));
        }
    }

    #[test]
    fn mikrofon_tek_elde_kalir_ve_geri_verilir() {
        let ses = Ses::new();
        ses.kaydi_bitir();
        assert!(!ses.on.bitir.load(Ordering::SeqCst), "kayit yokken islemez");
        let m = ses.mikrofon(&|| false).unwrap().unwrap();
        assert!(ses.dinliyor() && !m.bitir());
        assert!(matches!(ses.mikrofon(&|| true), Ok(None)));
        ses.kaydi_bitir();
        assert!(m.bitir() && !m.birakildi());
        drop(m);
        assert!(!ses.dinliyor());
        // Surekli dinleme mikrofonu birakana dek beklenir.
        ses.sahip.store(SOHBET, Ordering::SeqCst);
        std::thread::scope(|s| {
            s.spawn(|| {
                while !ses.on.iptal.load(Ordering::SeqCst) {
                    std::thread::sleep(Duration::from_millis(5));
                }
                ses.sahip.store(BOS, Ordering::SeqCst);
            });
            let m = ses.mikrofon(&|| false).unwrap().unwrap();
            assert!(!m.birakildi(), "eski iptal yeni kaydi kapatmaz");
        });
    }

    #[test]
    fn ceviri_surerken_iptal_edilen_metin_gonderilmez() {
        let ses = Ses::new();
        let stop = StopToken::new();
        let u = SahteYuzey::default();
        let duy = |cevir: &dyn Fn(&[f32]) -> Result<String, String>| {
            ses.on.iptal.store(false, Ordering::SeqCst);
            let kulak = Kulak { bayrak: &ses.on, dinle: &|_, _| Ok(Some(vec![0.0; 8])), cevir, onizle: None, cabuk: false, hata_molasi: Duration::ZERO };
            kulak.dinle_ve_cevir(&u, &stop, &|| true, None)
        };
        assert_eq!(duy(&|_| Ok("aç".into())), Ok(Duyulan::Metin("aç".into())));
        assert_eq!(
            duy(&|_| {
                ses.sus();
                Ok("dosyayı sil".into())
            }),
            Ok(Duyulan::Birakildi)
        );
        assert_eq!(
            duy(&|_| {
                stop.stop();
                Ok("dosyayı sil".into())
            }),
            Ok(Duyulan::Birakildi)
        );
    }

    #[test]
    fn surekli_dinleme_mikrofon_hatasinda_bir_kez_bildirip_kapanir() {
        let ses = Ses::new();
        let u = SahteYuzey::default();
        let (tx, _rx) = std::sync::mpsc::channel();
        let deneme = std::cell::Cell::new(0);
        let dinle = |_: Option<Duration>, _: &Denetim| {
            deneme.set(deneme.get() + 1);
            assert!(deneme.get() < 20, "sonsuz deneme");
            Err("Mikrofon açılamadı.".into())
        };
        let kulak = || Kulak {
            bayrak: &ses.on,
            dinle: &dinle,
            cevir: &|_| unreachable!(),
            onizle: None,
            cabuk: false, hata_molasi: Duration::ZERO,
        };
        let no = ses.sohbet.ac().unwrap();
        let k = Kulaklar { on: kulak(), arka: kulak(), soylenen: &|| None, sustur: &|| {} };
        ses.sohbet_dongusu(no, &u, &StopToken::new(), &AtomicBool::new(false), &tx, &k);
        assert_eq!(deneme.get(), HATA_SINIRI);
        assert!(!ses.sohbet.var_mi() && !ses.dinliyor());
        let k = u.0.lock().unwrap();
        assert_eq!(k.iter().filter(|m| m.starts_with("bildir")).count(), 1, "{k:?}");
        assert!(k.iter().any(|m| m == "kip false") && k.iter().any(|m| m.contains("kapatıldı")), "{k:?}");
    }

    #[test]
    fn kapat_ac_yarisinda_eski_oturum_yenisine_karismaz() {
        let ses = Ses::new();
        let u = SahteYuzey::default();
        let (tx, rx) = std::sync::mpsc::channel();
        let eski = ses.sohbet.ac().unwrap();
        assert_eq!(ses.sohbet.ac(), None, "ikinci dongu acilmamali");
        let yeni = std::cell::Cell::new(0);
        // Eski dongu yaziya cevirirken kullanici kapatip yeniden acar.
        let cevir = |_: &[f32]| {
            assert_eq!(yeni.get(), 0, "eski dongu dinlemeyi surdurdu");
            assert!(ses.sohbet.kapat());
            yeni.set(ses.sohbet.ac().unwrap());
            Ok("eski komut".into())
        };
        let kulak = || Kulak {
            bayrak: &ses.on,
            dinle: &|_, _| Ok(Some(vec![0.0; 8])),
            cevir: &cevir,
            onizle: None,
            cabuk: false, hata_molasi: Duration::ZERO,
        };
        let k = Kulaklar { on: kulak(), arka: kulak(), soylenen: &|| None, sustur: &|| {} };
        ses.sohbet_dongusu(eski, &u, &StopToken::new(), &AtomicBool::new(false), &tx, &k);
        assert!(ses.sohbet.acik_mi(yeni.get()), "yeni oturum acik kalmali");
        assert!(rx.try_recv().is_err(), "kapatilan oturumun komutu gitmemeli");
        assert!(!u.0.lock().unwrap().iter().any(|m| m.starts_with("kip")));
    }

    #[test]
    fn model_ancak_suresi_dolunca_ve_kullanilmiyorken_birakilir() {
        let dk = |n: u64| Duration::from_secs(n * 60);
        assert_eq!(bosta_siniri(0), None);
        assert_eq!(bosta_siniri(10), Some(dk(10)));
        assert!(birakilsin_mi(dk(10), bosta_siniri(10), false));
        assert!(!birakilsin_mi(dk(10) - Duration::from_millis(1), bosta_siniri(10), false));
        assert!(!birakilsin_mi(dk(600), bosta_siniri(10), true), "kullanimda");
        assert!(!birakilsin_mi(dk(600), bosta_siniri(0), false), "0: hic");
        assert!(!birakilsin_mi(dk(600), bosta_siniri(u32::MAX), false));
    }

    #[test]
    fn dinleme_acikken_model_kullanimda_sayilir() {
        let ses = Ses::new();
        assert!(!ses.kullanimda());
        let m = ses.mikrofon(&|| false).unwrap().unwrap();
        assert!(ses.kullanimda(), "dikte, not, ses ayari");
        drop(m);
        assert!(!ses.kullanimda());
        let no = ses.sohbet.ac().unwrap();
        assert!(ses.kullanimda(), "surekli dinleme");
        assert!(ses.sohbet.bitir(no) && !ses.kullanimda());
        ses.sahip.store(ARKA + 5, Ordering::SeqCst);
        assert!(ses.kullanimda(), "is surerken dinleme");
    }

    /// Her birakilista sayaci artiran sahte model.
    struct Sahte(Arc<AtomicU64>, Arc<AtomicBool>);
    impl Drop for Sahte {
        fn drop(&mut self) {
            assert!(!self.1.load(Ordering::SeqCst), "ceviri surerken birakildi");
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }
    type SahteDepo = (Arc<Depo<Sahte>>, Arc<AtomicU64>, Arc<AtomicBool>);
    fn sahte_depo(yukleme: Duration) -> SahteDepo {
        let (birakilan, ceviride) = (Arc::new(AtomicU64::new(0)), Arc::new(AtomicBool::new(false)));
        let (b, c) = (birakilan.clone(), ceviride.clone());
        let depo = Depo::new(move |y| if y.is_none() {
            std::thread::sleep(yukleme);
            *y = Some(Sahte(b.clone(), c.clone()));
        });
        (Arc::new(depo), birakilan, ceviride)
    }

    #[test]
    fn bosta_model_birakilir_ve_yeniden_yuklenir() {
        let (d, birakilan, _) = sahte_depo(Duration::ZERO);
        let hemen = Some(Duration::ZERO);
        assert!(!d.uyut(hemen, &|| false), "yuklu degil");
        drop(d.hazirla());
        assert!(!d.uyut(None, &|| false) && !d.uyut(bosta_siniri(10), &|| false) && !d.uyut(hemen, &|| true));
        assert_eq!(birakilan.load(Ordering::SeqCst), 0);
        // Kilit alinirken tusa basildi.
        let sorulan = Cell::new(0);
        assert!(!d.uyut(hemen, &|| sorulan.replace(sorulan.get() + 1) > 0));
        {
            let _ceviri = d.al(&AtomicBool::new(false)).unwrap();
            assert!(!d.uyut(hemen, &|| false), "ceviri suruyor");
        }
        assert!(d.uyut(hemen, &|| false) && !d.uyut(hemen, &|| false));
        assert_eq!(birakilan.load(Ordering::SeqCst), 1);
        assert!(d.hazirla().is_some());
    }

    #[test]
    fn kullanim_bitince_sure_bastan_sayilir() {
        let (d, ..) = sahte_depo(Duration::ZERO);
        let sinir = Duration::from_millis(300);
        drop(d.hazirla());
        std::thread::sleep(sinir);
        assert!(!d.uyut(Some(sinir), &|| true));
        assert!(!d.uyut(Some(sinir), &|| false), "dinleme az once kapandi");
        std::thread::sleep(sinir);
        drop(d.al(&AtomicBool::new(false)).unwrap());
        assert!(!d.uyut(Some(sinir), &|| false), "ceviri az once bitti");
        std::thread::sleep(sinir);
        assert!(d.uyut(Some(sinir), &|| false));
    }

    #[test]
    fn mikrofon_alininca_model_arkada_yuklenir() {
        let (tx, rx) = channel();
        let ses = Ses::yukleyiciyle(move |_| {
            std::thread::sleep(Duration::from_millis(300));
            let _ = tx.send(());
        });
        let bas = Instant::now();
        assert!(ses.elle_al(true));
        assert!(bas.elapsed() < Duration::from_millis(250), "kayit yuklemeyi beklemez");
        rx.recv_timeout(Duration::from_secs(5)).expect("tusla yuklenmeli");
        ses.sahip.store(BOS, Ordering::SeqCst);
        let _m = ses.mikrofon(&|| false).unwrap().unwrap();
        rx.recv_timeout(Duration::from_secs(5)).expect("dikte ve notla yuklenmeli");
    }

    #[test]
    fn yuklenirken_soylenen_cevrilir_iptal_beklemez() {
        let (d, ..) = sahte_depo(Duration::from_millis(400));
        d.arkada_hazirla();
        while d.dene().is_some() {
            std::thread::sleep(Duration::from_millis(1));
        }
        let bas = Instant::now();
        assert!(d.al(&AtomicBool::new(true)).is_err());
        assert!(bas.elapsed() < Duration::from_millis(200));
        assert!(d.al(&AtomicBool::new(false)).unwrap().is_some());
    }

    #[test]
    fn birakma_ve_ceviri_yarisinda_istek_kaybolmaz() {
        let (d, birakilan, ceviride) = sahte_depo(Duration::ZERO);
        let (bitti, iptal) = (AtomicBool::new(false), AtomicBool::new(false));
        let cevrilen = std::thread::scope(|s| {
            s.spawn(|| {
                while !bitti.load(Ordering::SeqCst) {
                    d.uyut(Some(Duration::ZERO), &|| false);
                    std::thread::yield_now();
                }
            });
            let isler: Vec<_> = (0..3)
                .map(|_| {
                    s.spawn(|| {
                        let mut n = 0;
                        for _ in 0..100 {
                            d.arkada_hazirla();
                            let mut y = d.al(&iptal).unwrap();
                            (d.yukle)(&mut y);
                            ceviride.store(true, Ordering::SeqCst);
                            std::thread::yield_now();
                            n += u32::from(y.is_some());
                            ceviride.store(false, Ordering::SeqCst);
                        }
                        n
                    })
                })
                .collect();
            let n: u32 = isler.into_iter().map(|i| i.join().unwrap()).sum();
            while birakilan.load(Ordering::SeqCst) == 0 {
                std::thread::yield_now();
            }
            bitti.store(true, Ordering::SeqCst);
            n
        });
        assert_eq!(cevrilen, 300);
    }

    #[test]
    fn ipucu_olustur_ekler_tekrarsiz_ve_sinirli() {
        let ek = vec![
            "SolidWorks".to_string(),
            "solidworks".to_string(),
            "ZeytinTestKelime".to_string(),
            "zeytintestkelime".to_string(),
            "   ".to_string(),
        ];
        let sonuc = ipucu_olustur(&ek);
        // Ornek cumleler sondadir ve listenin sozcuklerini bilerek yineler.
        let sonuc = sonuc.strip_suffix(IPUCU_CUMLELERI).unwrap().to_string();
        assert!(sonuc.contains("yeni bölüm"));
        assert!(sonuc.contains("ZeytinTestKelime"));
        assert_eq!(sonuc.matches("ZeytinTestKelime").count(), 1);
        assert_eq!(sonuc.to_lowercase().matches("solidworks").count(), 1);
        assert!(sonuc.len() <= IPUCU_BAYT_SINIRI);

        let uzun_ek: Vec<String> = (0..100).map(|i| format!("ÖzelTerimĞüŞİÖÇ_{i}")).collect();
        let uzun = ipucu_birlestir(TEMEL_IPUCU_TERIMLERI, &uzun_ek, &[]);
        assert!(uzun.len() <= IPUCU_BAYT_SINIRI, "uzunluk: {}", uzun.len());
        assert!(!uzun.ends_with(", "), "virgul ile bitmemeli");
    }
}
