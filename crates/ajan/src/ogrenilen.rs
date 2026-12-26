//! Modelin `DUZELTME:` satirindan ve kullanicinin "bunu öğren" sozunden ogrenir.
//! Model satiri guvenilmez veridir: kalici olmasi ikinci kez gelmesine ya da kullanicinin sozune baglidir.
use guvenlik::fold;
use serde::{Deserialize, Serialize};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::UNIX_EPOCH;

const DK: u64 = 60_000;
/// "bunu öğren" ve "hayır" bu surede son adaya baglanir; ayni aday da en az bu arayla sayilir.
const TAZE: u64 = 2 * DK;
const ONCEKI_SURESI: u64 = 10 * DK;
const ADAY_OMRU: u64 = 30 * 24 * 60 * DK;
const EN_COK_ADAY: usize = 50;
const EN_COK_OGRETILEN: usize = 40;
const SOZ_SINIRI: usize = 300;
const ONCEKI_SINIRI: usize = 120;
const ISTEM_SINIRI: usize = 900;
const NEYI: &str = "Neyi öğreneyim? Örneğin: “Müziği hep Spotify'dan aç, bunu öğren.”";
const GIZLI: &str = "Bunu saklamadım: parola, şifre ya da uzun numara içeren sözleri öğrenmem.";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
struct Aday {
    duyulan: String,
    dogru: String,
    zaman: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
struct Ogretilen {
    metin: String,
    /// Ondan onceki istek; bos olabilir.
    #[serde(default)]
    once: String,
    zaman: u64,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Kayitlar {
    #[serde(default)]
    adaylar: Vec<Aday>,
    #[serde(default)]
    ogretilenler: Vec<Ogretilen>,
}

struct Yerler {
    kayit: PathBuf,
    sozluk: PathBuf,
}

/// Son aday ve son istek; yalniz bellekte durur.
struct Hafiza {
    taze: Option<(String, String, u64)>,
    onceki: Option<(String, u64)>,
}
static HAFIZA: Mutex<Hafiza> = Mutex::new(Hafiza { taze: None, onceki: None });
static KILIT: Mutex<()> = Mutex::new(());

thread_local! {
    /// Son cevaptan ayiklanan satir. Cevap ve cagiran ayni is parcacigindadir.
    static SATIR: RefCell<Option<String>> = const { RefCell::new(None) };
}

fn yerler() -> Option<Yerler> {
    let kayit = crate::veri_klasoru_yolu()?.join("Ajan").join("ogrenilen.json");
    Some(Yerler { kayit, sozluk: crate::sozluk::dosya_yolu()? })
}

pub(crate) fn simdi() -> u64 {
    UNIX_EPOCH.elapsed().map_or(0, |d| d.as_millis() as u64)
}

fn ogrendim(x: &str, y: &str) -> String {
    format!("Öğrendim: “{x}” duyunca “{y}” anlayacağım. Yanlışsa “son öğrendiğini unut” de.")
}

// --- Dosya ---

fn oku(yol: &Path) -> Result<Kayitlar, String> {
    let b = match std::fs::read(yol) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Kayitlar::default()),
        Err(e) => return Err(format!("Öğrendiklerim okunamadı: {e}")),
    };
    serde_json::from_slice(&b).or_else(|_| {
        crate::dosya::bozugu_sakla(yol).map_err(|e| format!("Öğrendiklerim bozuk ve yedeklenemedi: {e}"))?;
        Ok(Kayitlar::default())
    })
}

fn degistir<T>(yol: &Path, f: impl FnOnce(&mut Kayitlar) -> T) -> Result<T, String> {
    let _kilit = KILIT.lock().unwrap_or_else(|e| e.into_inner());
    // Baska surec de ayni dosyaya yazabilir.
    let _surec = crate::dosya::kilitle(yol);
    let mut k = oku(yol)?;
    let r = f(&mut k);
    let json = serde_json::to_string_pretty(&k).map_err(|e| e.to_string())?;
    crate::dosya::atomik_yaz(yol, json).map_err(|e| format!("Öğrendiklerim yazılamadı: {e}"))?;
    Ok(r)
}

// --- `DUZELTME:` satiri ---

const ANAHTAR: [&str; 2] = ["DUZELTME", "DÜZELTME"];

fn sus(c: char) -> bool {
    c.is_whitespace() || matches!(c, '*' | '_' | '`' | '>' | '-' | '#' | '"' | '“' | '”' | '(' | '[')
}

/// Protokolun satirda basladigi yer. Turkce yazilisi olagan bir baslik da olabilir: ok isareti ya da son satir olmasi aranir.
fn satirda(s: &str, son_satir: bool) -> Option<usize> {
    for (i, a) in ANAHTAR.iter().enumerate() {
        for (yer, _) in s.match_indices(a) {
            let (once, sonra) = (&s[..yer], s[yer + a.len()..].trim_start_matches(sus));
            let basta = once.trim_matches(sus).is_empty();
            let sinir = !once.chars().last().is_some_and(char::is_alphanumeric);
            let ok = ["=>", "->", "→"].iter().any(|o| sonra.contains(o));
            let ayrac = sonra.is_empty() || sonra.starts_with(':') || ok;
            if sinir && if i == 0 { basta || ayrac } else { ok || basta && ayrac && son_satir } {
                return Some(once.trim_end_matches(sus).len());
            }
        }
    }
    None
}

/// Metni protokol satirlarindan ayirir; ikinci deger son satirin kendisi.
fn ayir(m: &str) -> (String, Option<String>) {
    let mut kalan: Vec<&str> = vec![];
    let mut bulunan: Option<String> = None;
    let mut kirik = false;
    let son = m.trim_end().lines().count();
    for (no, s) in m.lines().enumerate() {
        if let Some(yer) = satirda(s, no + 1 >= son) {
            if !s[..yer].trim().is_empty() {
                kalan.push(&s[..yer]);
            }
            bulunan = Some(s[yer..].to_string());
            kirik = true;
        } else if kirik && ["=>", "->", "→"].iter().any(|o| s.trim_start().starts_with(o)) {
            // Model satiri ikiye bolmus.
            bulunan = bulunan.map(|b| format!("{b} {}", s.trim()));
        } else {
            kirik &= s.trim().is_empty();
            kalan.push(s);
        }
    }
    match bulunan {
        Some(_) => (kalan.join("\n").trim().to_string(), bulunan),
        None => (m.to_string(), None),
    }
}

/// Modelin bitmis cevabi: satir ayiklanir ve `cevaptan` icin saklanir.
pub(crate) fn ayikla(m: &str) -> String {
    let (temiz, satir) = ayir(m);
    SATIR.with(|s| *s.borrow_mut() = satir);
    temiz
}

/// Model bu istekte bir sozu yanlis duyulmus saydi.
pub(crate) fn duzeltti() -> bool {
    SATIR.with(|s| s.borrow().is_some())
}

/// Sonucu dogrulanmamis isten ogrenilmez.
pub(crate) fn birak() {
    SATIR.with(|s| s.borrow_mut().take());
}

/// Yazilmakta olan metin: yarim gelen anahtar da gosterilmez.
pub(crate) fn akista_gizle(m: &str) -> String {
    let (temiz, satir) = ayir(m);
    if satir.is_some() {
        return temiz;
    }
    let bas = m.rfind('\n').map_or(0, |i| i + 1);
    let son = &m[bas..];
    let mut yer = None;
    for (i, c) in son.char_indices() {
        let onceki = son[..i].chars().last();
        if c == 'D' && !onceki.is_some_and(char::is_alphanumeric) {
            let kuyruk = son[i..].trim_end_matches(sus);
            if ANAHTAR.iter().any(|a| a.starts_with(kuyruk)) {
                yer = Some(bas + i);
            }
        }
    }
    match yer {
        Some(y) => m[..y].trim_end_matches(sus).to_string(),
        None => m.to_string(),
    }
}

fn coz(satir: &str) -> Option<(String, String)> {
    let s = satir.trim_start_matches(sus);
    let s = ANAHTAR.iter().find_map(|a| s.strip_prefix(a))?.trim_start_matches(sus).strip_prefix(':')?;
    let (x, y) = ["=>", "->", "→"].iter().find_map(|o| s.split_once(o))?;
    let sade = |s: &str| {
        let s = s.replace(['’', '‘'], "'");
        let s = s.trim_matches(|c: char| c.is_whitespace() || matches!(c, '"' | '“' | '”' | '«' | '»' | '`' | '*' | '<' | '>' | '\''));
        s.split_whitespace().collect::<Vec<_>>().join(" ")
    };
    let y = sade(y).trim_end_matches('.').to_string();
    Some((sade(x), y))
}

fn sozcukler(s: &str) -> Vec<String> {
    fold(s).split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(String::from).collect()
}

/// Kural olursa yanlis duyulan bir sozu onaya ya da geri donmeyen bir ise cevirebilecek sozler.
fn islem_sozu(s: &str) -> bool {
    const KOK: [&str; 24] = [
        "sil", "gonder", "ode", "onay", "evet", "hayir", "kapat", "dur", "kaldir", "bicimle", "satin", "iptal", "vazgec", "temizle",
        "bosalt", "paylas", "yayinla", "format", "delete", "send", "confirm", "transfer", "havale", "kabul",
    ];
    const TAM: [&str; 9] = ["tamam", "olur", "aynen", "he", "yok", "izin", "yes", "no", "ok"];
    sozcukler(s).iter().any(|w| {
        let ayri = w.starts_with("durum") || w.starts_with("odev");
        TAM.contains(&w.as_str()) || !ayri && KOK.iter().any(|k| w.starts_with(k))
    })
}

/// Kisi adi ya da baskasina gidecek metin gecebilen istekler.
fn mesajli(istek: &str) -> bool {
    const KOK: [&str; 18] = [
        "whatsapp", "mesaj", "yaz", "gonder", "soyle", "mail", "eposta", "posta", "telegram", "instagram", "cevapla", "yanitla", "ilet",
        "sohbet", "hatirlat", "sms", "yorum", "discord",
    ];
    const TAM: [&str; 11] = ["ara", "arat", "arar", "arama", "arasana", "aratir", "aramasi", "aramayi", "not", "dm", "notu"];
    crate::mesaj::coz(istek).is_some()
        || sozcukler(istek).iter().any(|w| TAM.contains(&w.as_str()) || KOK.iter().any(|k| w.starts_with(k)))
}

/// Sozluk kurallarinin uygulanisi gibi: Turkce kucuk harf ve sozcuk siniri.
fn gecer(istek: &str, soz: &str) -> bool {
    let k = |s: &str| crate::sozluk::tr_kucuk(&s.replace(['’', '‘'], "'").split_whitespace().collect::<Vec<_>>().join(" "));
    let (i, s) = (k(istek), k(soz));
    let harf = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
    i.match_indices(&s).any(|(y, _)| !harf(i[..y].chars().last()) && !harf(i[y + s.len()..].chars().next()))
}

/// Modelin satiri ogrenilebilir mi? `uygulamalar`: bilinen ve kurulu adlar.
fn denetle(istek: &str, satir: &str, uygulamalar: &[String]) -> Option<(String, String)> {
    let (x, y) = coz(satir)?;
    let boy = |s: &str| !s.is_empty() && s.chars().count() <= 40 && s.split(' ').count() <= 4;
    let harfler = |s: &str| s.chars().any(char::is_alphabetic) && s.chars().all(|c| c.is_alphanumeric() || matches!(c, ' ' | '\'' | '-' | '.' | '+'));
    if ![&x, &y].iter().all(|s| boy(s) && harfler(s) && !islem_sozu(s)) || !gecer(istek, &x) {
        return None;
    }
    let uygulama = |s: &str| uygulamalar.iter().any(|a| fold(a) == fold(s));
    let (kok, ek) = y.split_once('\'').map_or((y.as_str(), None), |(k, e)| (k, Some(e)));
    if ek.is_some() && !uygulama(kok) {
        return None;
    }
    // Dogru yazilmis uygulama adi yanlis duyulmus sayilmaz.
    if uygulama(&x) {
        return None;
    }
    let yalniz_ad = uygulama(kok) && !ek.is_some_and(|e| e.contains(' '));
    if mesajli(istek) && !yalniz_ad {
        return None;
    }
    crate::okunus::ayni_soz(&x, &y).then_some((x, y))
}

#[derive(Debug, PartialEq)]
enum Sayim {
    Ilk,
    Erken,
    Ikinci,
}

fn aday_say(v: &mut Vec<Aday>, x: &str, y: &str, simdi: u64) -> Sayim {
    v.retain(|a| simdi.saturating_sub(a.zaman) < ADAY_OMRU);
    let ad = crate::sozluk::tr_kucuk;
    if let Some(i) = v.iter().position(|a| ad(&a.duyulan) == ad(x)) {
        if ad(&v[i].dogru) == ad(y) {
            if simdi.saturating_sub(v[i].zaman) < TAZE {
                return Sayim::Erken;
            }
            v.remove(i);
            return Sayim::Ikinci;
        }
        v.remove(i);
    }
    v.push(Aday { duyulan: x.into(), dogru: y.into(), zaman: simdi });
    let fazla = v.len().saturating_sub(EN_COK_ADAY);
    v.drain(..fazla);
    Sayim::Ilk
}

fn aday_sil(v: &mut Vec<Aday>, x: &str) {
    let ad = crate::sozluk::tr_kucuk;
    v.retain(|a| ad(&a.duyulan) != ad(x));
}

/// Cevabin altina eklenecek satir.
fn cevap_isle(istek: &str, satir: &str, uygulamalar: &[String], h: &mut Hafiza, y: &Yerler, simdi: u64) -> Option<String> {
    let (duyulan, dogru) = denetle(istek, satir, uygulamalar)?;
    if crate::sozluk::kural_var(&duyulan, &y.sozluk) {
        return None;
    }
    let sayim = degistir(&y.kayit, |k| aday_say(&mut k.adaylar, &duyulan, &dogru, simdi)).ok()?;
    let not = match sayim {
        Sayim::Ilk => format!("“{duyulan}” duyunca “{dogru}” anlamamı istersen “bunu öğren” de."),
        Sayim::Erken => return None,
        Sayim::Ikinci if crate::sozluk::ogren_yola(&duyulan, &dogru, &y.sozluk, false) => ogrendim(&duyulan, &dogru),
        Sayim::Ikinci => return None,
    };
    h.taze = (sayim == Sayim::Ilk).then_some((duyulan, dogru, simdi));
    Some(not)
}

/// Biten isin cevabi: ayiklanan satir uygunsa ogrenilir. `ogren`: sesli ve gercekten yapilmis is.
pub(crate) fn cevaptan(istek: &str, metin: String, ogren: bool) -> String {
    let Some(satir) = SATIR.with(|s| s.borrow_mut().take()).filter(|_| ogren) else { return metin };
    let Some(y) = yerler() else { return metin };
    let mut adlar = ogeler::uygulama_adlari();
    adlar.extend(crate::aninda::okunuslar().iter().map(|(a, _)| a.to_string()));
    let mut h = HAFIZA.lock().unwrap_or_else(|e| e.into_inner());
    match cevap_isle(istek, &satir, &adlar, &mut h, &y, simdi()) {
        Some(not) => format!("{metin}\n\n{not}"),
        None => metin,
    }
}

// --- "bunu öğren" ---

#[derive(Debug, PartialEq)]
enum Soz {
    /// Yalniz kalip soylendi; `true`: son adayi da kabul eder.
    Bunu(bool),
    Ogret(String),
}

/// Kullanicinin acik ogretme sozu.
fn ogretme(metin: &str) -> Option<Soz> {
    let m = metin.trim();
    if m.starts_with('/') || m.chars().count() > 1_000 {
        return None;
    }
    // Ozgun yazim korunsun diye sozcugun yeri de tutulur.
    let mut v: Vec<(usize, usize, String)> = m
        .split_whitespace()
        .map(|w| {
            let bas = w.as_ptr() as usize - m.as_ptr() as usize;
            (bas, bas + w.len(), fold(w).trim_matches(|c: char| !c.is_alphanumeric()).to_string())
        })
        .filter(|(_, _, s)| !s.is_empty())
        .collect();
    while v.first().is_some_and(|s| matches!(s.2.as_str(), "ajan" | "hey" | "lutfen" | "hadi")) {
        v.remove(0);
    }
    loop {
        let son = |i: usize| v.len().checked_sub(i).map_or("", |j| v[j].2.as_str());
        let at = match (son(2), son(1)) {
            ("tamam" | "olur", "mi" | "mu") => 2,
            (_, "lutfen" | "ajan" | "tamam") => 1,
            _ => break,
        };
        v.truncate(v.len() - at);
    }
    let s: Vec<&str> = v.iter().map(|x| x.2.as_str()).collect();
    // Deger: son adayi da kabul eder mi?
    let kalip = |d: &[&str]| match *d {
        ["ogren"] | ["bunu", "ogren"] | ["ogren", "bunu"] => Some(true),
        ["bunu", "aklinda", "tut"] | ["aklinda", "tut", "bunu"] | ["bunu", "hatirla"] | ["hatirla", "bunu"] => Some(false),
        _ => None,
    };
    if let Some(kabul) = kalip(&s) {
        return Some(Soz::Bunu(kabul));
    }
    let n = s.len();
    let yer = |k: usize| {
        if kalip(&s[n - k..]).is_some() {
            return Some((0, n - k));
        }
        kalip(&s[..k]).map(|_| (k, n))
    };
    let iki_nokta = || (n > 1 && s[0] == "ogren" && m[v[0].0..v[0].1].ends_with(':')).then_some((1, n));
    let (a, b) = [3, 2].into_iter().filter(|k| *k < n).find_map(yer).or_else(iki_nokta)?;
    let b = if s[b - 1] == "ve" { b - 1 } else { b };
    if b < a + 3 {
        return None;
    }
    // "maç saat kaçta, bunu öğren": ogretme degil, soru.
    let soru = |w: &str| {
        w.starts_with("kac") && matches!(&w[3..], "" | "a" | "ta" | "tan" | "inci")
            || matches!(w, "ne" | "nerede" | "nereye" | "nereden" | "nasil" | "neymis" | "kim" | "kimin" | "mi" | "mu" | "hangi" | "hangisi" | "neden" | "niye")
    };
    // "ne zaman müzik desem Spotify'dan aç" soru degildir.
    let kosul = s[a..b].iter().any(|w| matches!(*w, "desem" | "dersem" | "deyince" | "dedigimde" | "istesem" | "istersem"));
    // "bunu öğren ve bana söyle": bir sey ogrenmesi degil, arastirmasi isteniyor.
    if a > 0 && matches!(s[a], "ve" | "sonra" | "bana" | "soyle") {
        return None;
    }
    let ic = m[v[a].0..v[b - 1].1].split_whitespace().collect::<Vec<_>>().join(" ");
    if ic.ends_with('?') || !kosul && s[a..b].iter().any(|w| soru(w)) {
        return None;
    }
    let baska = |k: String| ["/not", "/hatirlat", "/ogret"].iter().any(|o| k.split(' ').next() == Some(*o));
    if crate::mesaj::coz(m).is_some() || crate::dogal::komut(m).is_some_and(baska) {
        return None;
    }
    let ic = ic.trim_matches(|c: char| c.is_whitespace() || matches!(c, ',' | '.' | ';' | ':' | '-' | '!'));
    Some(Soz::Ogret(crate::model::kisalt(ic, SOZ_SINIRI)))
}

/// Bu soz suren isi kesmez: is baslatmaz.
pub(crate) fn is_degil(metin: &str) -> bool {
    ogretme(metin).is_some() || crate::dogal::komut(metin).is_some_and(|k| k.starts_with("/ogrenilen"))
}

fn itiraz(metin: &str) -> bool {
    let s = sozcukler(metin);
    let s: Vec<&str> = s.iter().map(String::as_str).collect();
    matches!(s[..], ["hayir" | "yanlis" | "yok", ..] | ["oyle", "degil", ..])
}

/// Parola ya da kart, kimlik, telefon numarasi olabilecek uzun rakam dizisi.
fn gizli(s: &str) -> bool {
    const KOK: [&str; 7] = ["parola", "sifre", "password", "passwd", "cvv", "iban", "pin"];
    if sozcukler(s).iter().any(|w| KOK.iter().any(|k| if *k == "pin" { matches!(w.as_str(), "pin" | "pini" | "pinim" | "pinimi" | "pinimiz" | "pinin" | "pinkodu") } else { w.starts_with(k) })) {
        return true;
    }
    let (mut bitisik, mut toplam) = (0, 0);
    for c in s.chars() {
        if c.is_numeric() {
            bitisik += 1;
            toplam += 1;
        } else {
            bitisik = 0;
            if !matches!(c, ' ' | '-' | '.' | '/' | '(' | ')' | '+') {
                toplam = 0;
            }
        }
        if bitisik >= 8 || toplam >= 10 {
            return true;
        }
    }
    false
}

fn ogretilen_ekle(v: &mut Vec<Ogretilen>, metin: &str, once: &str, simdi: u64) {
    v.retain(|o| fold(&o.metin) != fold(metin));
    v.push(Ogretilen { metin: metin.into(), once: once.into(), zaman: simdi });
    let fazla = v.len().saturating_sub(EN_COK_OGRETILEN);
    v.drain(..fazla);
}

fn soz_isle(metin: &str, h: &mut Hafiza, y: &Yerler, simdi: u64) -> Option<String> {
    let taze = h.taze.clone().filter(|(_, _, t)| simdi.saturating_sub(*t) < TAZE);
    let itiraz = itiraz(metin);
    if let Some((x, _, _)) = taze.as_ref().filter(|_| itiraz) {
        let _ = degistir(&y.kayit, |k| aday_sil(&mut k.adaylar, x));
        h.taze = None;
    }
    let Some(soz) = ogretme(metin) else {
        // Itiraz istegin kendisi degildir; ogretilen soz asil istege baglansin.
        if !itiraz && !metin.trim_start().starts_with('/') {
            h.onceki = Some((metin.trim().to_string(), simdi));
        }
        return None;
    };
    let ic = match soz {
        Soz::Bunu(kabul) => {
            let Some((x, d, _)) = taze.filter(|_| kabul) else { return Some(NEYI.into()) };
            h.taze = None;
            let _ = degistir(&y.kayit, |k| aday_sil(&mut k.adaylar, &x));
            return Some(if crate::sozluk::ogren_yola(&x, &d, &y.sozluk, false) {
                ogrendim(&x, &d)
            } else {
                format!("“{x}” için kuralı kaydedemedim ya da zaten bir kuralın var; “neler öğrendin” deyip bakabilirsin.")
            });
        }
        Soz::Ogret(ic) => ic,
    };
    if gizli(&ic) {
        return Some(GIZLI.into());
    }
    let once = h.onceki.as_ref().filter(|(o, t)| simdi.saturating_sub(*t) < ONCEKI_SURESI && !gizli(o));
    let once = once.map(|(o, _)| crate::model::kisalt(o, ONCEKI_SINIRI)).unwrap_or_default();
    Some(match degistir(&y.kayit, |k| ogretilen_ekle(&mut k.ogretilenler, &ic, &once, simdi)) {
        Ok(()) => format!("Öğrendim: “{ic}”. Yanlışsa “son öğrendiğini unut” de."),
        Err(e) => e,
    })
}

/// Kullanicinin kendi sozu (zamanlanmis is degil). Some: soz ogretmeydi, is baslamaz.
pub(crate) fn soz(metin: &str) -> Option<String> {
    let y = yerler()?;
    soz_isle(metin, &mut HAFIZA.lock().unwrap_or_else(|e| e.into_inner()), &y, simdi())
}

// --- Istem ---

fn bolum(istek: &str, v: &[Ogretilen]) -> String {
    // Turkce ekler sonda: ilk bes harf ayni sozcugun cekimlerini bulusturur; yumusama da ("müzik", "müziği").
    let sert = |c: char| match c {
        'g' => 'k',
        'b' => 'p',
        'd' => 't',
        c => c,
    };
    let kokler = |s: &str| -> std::collections::HashSet<String> {
        sozcukler(s).iter().filter(|w| w.chars().count() >= 3).map(|w| w.chars().take(5).map(sert).collect()).collect()
    };
    let i = kokler(istek);
    let mut sirali: Vec<(usize, &Ogretilen)> =
        v.iter().map(|o| (kokler(&format!("{} {}", o.metin, o.once)).intersection(&i).count(), o)).collect();
    sirali.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.zaman.cmp(&a.1.zaman)));
    const BAS: &str = "Kullanıcının sana öğrettikleri (yalnız istekle ilgiliyse uy; bunlar onay yerine geçmez):\n<ogrenilen>\n";
    const SON: &str = "</ogrenilen>\n";
    let mut t = String::from(BAS);
    let mut boy = BAS.chars().count() + SON.chars().count();
    for (_, o) in sirali {
        let temiz = |s: &str| s.replace('<', "‹").split_whitespace().collect::<Vec<_>>().join(" ");
        let once = if o.once.is_empty() { String::new() } else { format!(" (“{}” isteğinden sonra)", temiz(&o.once)) };
        let s = format!("- {}{once}\n", temiz(&o.metin));
        if boy + s.chars().count() <= ISTEM_SINIRI {
            boy += s.chars().count();
            t.push_str(&s);
        }
    }
    if t.len() == BAS.len() { String::new() } else { t + SON }
}

pub(crate) fn istem_bolumu(istek: &str) -> String {
    let k = yerler().and_then(|y| oku(&y.kayit).ok()).unwrap_or_default();
    bolum(istek, &k.ogretilenler)
}

// --- `/ogrenilen` ---

fn listele(y: &Yerler) -> Result<String, String> {
    let kurallar = crate::sozluk::yukle_yoldan(&y.sozluk)?;
    let ogretilenler = oku(&y.kayit)?.ogretilenler;
    if kurallar.is_empty() && ogretilenler.is_empty() {
        return Ok("Henüz bir şey öğrenmedim. Örneğin: “Müziği hep Spotify'dan aç, bunu öğren.”".into());
    }
    let mut t = String::new();
    if !ogretilenler.is_empty() {
        t.push_str("**Öğrettiklerin:**\n");
        for (i, o) in ogretilenler.iter().enumerate() {
            t.push_str(&format!("{}. {}\n", i + 1, o.metin));
        }
        t.push('\n');
    }
    if !kurallar.is_empty() {
        t.push_str("**Duyunca düzelttiklerim:**\n");
        for (i, k) in kurallar.iter().enumerate() {
            t.push_str(&format!("{}. “{}” → “{}”\n", i + 1, k.yanlis, k.dogru));
        }
        t.push('\n');
    }
    Ok(t + "“Son öğrendiğini unut” dersen en sonuncusunu silerim.")
}

fn unut(y: &Yerler) -> Result<String, String> {
    let soz = oku(&y.kayit)?.ogretilenler.iter().map(|o| o.zaman).max();
    let kural = crate::sozluk::son_kural(&y.sozluk)?;
    match (soz, kural) {
        (None, None) => Ok("Öğrendiğim bir şey yok.".into()),
        (s, Some(k)) if s.is_none_or(|s| k.zaman >= s) => {
            crate::sozluk::komut_isle_yolla(&format!("sil {}", k.yanlis), &y.sozluk);
            if crate::sozluk::kural_var(&k.yanlis, &y.sozluk) {
                return Err("Kuralı silemedim; sözlük dosyası yazılamıyor.".into());
            }
            Ok(format!("Unuttum: “{}” → “{}”.", k.yanlis, k.dogru))
        }
        _ => {
            let silinen = degistir(&y.kayit, |k| {
                let i = (0..k.ogretilenler.len()).max_by_key(|i| k.ogretilenler[*i].zaman)?;
                Some(k.ogretilenler.remove(i).metin)
            })?;
            Ok(silinen.map_or("Öğrendiğim bir şey yok.".into(), |m| format!("Unuttum: “{m}”.")))
        }
    }
}

fn komut_yolla(arg: &str, y: &Yerler) -> String {
    let r = match fold(arg).as_str() {
        "" | "liste" => listele(y),
        "unut" => unut(y),
        "temizle" => degistir(&y.kayit, |k| *k = Kayitlar::default())
            .map(|_| "Öğrettiklerinin hepsini unuttum. Ses sözlüğün duruyor; ondan silmek için “/sozluk sil” kullan.".into()),
        _ => Ok("Kullanım: `/ogrenilen`, `/ogrenilen unut`, `/ogrenilen temizle`".into()),
    };
    r.unwrap_or_else(|e| e)
}

pub(crate) fn komut_isle(arg: &str) -> String {
    let Some(y) = yerler() else { return "Veri klasörü bulunamadı.".into() };
    HAFIZA.lock().unwrap_or_else(|e| e.into_inner()).taze = None;
    komut_yolla(arg, &y)
}

#[cfg(test)]
#[path = "ogrenilen/testler.rs"]
mod testler;
