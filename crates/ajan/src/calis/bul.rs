//! Duz cumleyi calisma istegine cevirir ("beni lineerden çalıştır") ve ders dosyasini bulur.
use super::{DERS_NO, EN_COK_ADET, VARSAYILAN_ADET};
use crate::dosya_birak::EN_BUYUK_DOSYA;
use guvenlik::fold;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

const EN_DERIN: usize = 8;
const EN_COK_GIRDI: usize = 60_000;
const EN_COK_ADAY: usize = 12;

/// Dersi degil belge turunu anlatan sozcukler (onek olarak bakilir).
const GENEL: [&str; 11] = ["final", "vize", "quiz", "sinav", "butunleme", "ders", "not", "konu", "ozet", "cikmis", "slayt"];
/// Adinda bunlar gecen dosya anlatim icerir; cikmis sinavdan once gelir.
const ANLATIM: [&str; 5] = ["not", "ozet", "ders", "konu", "slayt"];
const DOLGU: [&str; 20] = [
    "beni", "bana", "bir", "biraz", "hadi", "haydi", "ajan", "lutfen", "simdi", "tane", "adet", "soru", "test", "hakkinda",
    "konusunda", "konusundan", "icin", "birlikte", "dosyasindan", "pdf",
];
/// Ekrana, secime ya da dosya disi bir ise donuk istek modele kalir.
const BASKA_IS: [&str; 31] = [
    "bu", "su", "bunu", "bundan", "ekran", "sayfa", "video", "secili", "metin", "site", "web", "pano", "uzerinde", "uzerine", "proje",
    // Ders degil yer, zaman ya da arac.
    "evde", "evden", "ofis", "ofiste", "ofisten", "yarin", "yeniden", "zaten", "bastan", "kod", "kodu", "koddan", "chatgpt", "google",
    "internet", "vscode",
];
/// Ozel adlara gelen ekler; uzun olan once denenmez, hepsi adaydir.
const EKLER: [&str; 42] = [
    "", "den", "dan", "ten", "tan", "nden", "ndan", "de", "da", "te", "ta", "e", "a", "ye", "ya", "i", "u", "yi", "yu", "si", "su", "in", "un",
    "nin", "nun", "le", "la", "yle", "yla", "ine", "ina", "inden", "indan", "sine", "sina", "sinden", "sindan", "ime", "ima", "imden", "imdan",
    "unden",
];

fn sozcukler(s: &str) -> Vec<String> {
    fold(s).split(|c: char| !c.is_alphanumeric()).filter(|t| !t.is_empty()).map(str::to_string).collect()
}

fn genel_mi(t: &str) -> bool {
    GENEL.iter().any(|g| t.starts_with(g))
}

/// Sozcugun kendisi ve eki atilmis halleri.
fn govdeler(t: &str) -> impl Iterator<Item = &str> {
    EKLER.iter().filter_map(move |e| t.strip_suffix(e)).filter(move |g| g.len() == t.len() || g.chars().count() >= 3)
}

/// Cumle calisma istegiyse karsiligi olan `/calis` komutu.
pub fn niyet(metin: &str) -> Option<String> {
    if metin.contains(['/', '\\', '"', ':', '\n']) {
        return None;
    }
    let mut t = sozcukler(metin);
    while t.last().is_some_and(|s| matches!(s.as_str(), "lutfen" | "ajan" | "misin" | "musun" | "hadi" | "simdi")) {
        t.pop();
    }
    if t.len() < 2 || t.len() > 10 {
        return None;
    }
    let son = t.pop()?;
    let onceki = t.last().cloned().unwrap_or_default();
    if t.iter().any(|s| BASKA_IS.iter().any(|b| s == b || b.len() > 4 && s.starts_with(b))) {
        return None;
    }
    if t.iter().any(|s| s.starts_with("yanlislar")) && t.len() <= 3
        && matches!(son.as_str(), "sor" | "sorsana" | "sorar" | "tekrar" | "tekrarla" | "calisalim" | "calistir")
    {
        return Some("/calis tekrar".into());
    }
    let konu_var = |t: &[String]| t.iter().any(|s| !DOLGU.contains(&s.as_str()));
    let beni = t.iter().any(|s| s == "beni");
    let ek_var = |s: &String| ["den", "dan", "ten", "tan", "hakkinda", "konusunda"].iter().any(|e| s.ends_with(e));
    let uygun = match son.as_str() {
        "calistir" | "calistirsana" | "calistirir" => beni,
        "yap" | "yapsana" | "yapar" if onceki == "sinav" || onceki == "test" => {
            t.pop();
            beni || t.iter().any(ek_var)
        }
        "sor" | "sorsana" | "sorar" | "hazirla" | "cikar" if onceki == "soru" => t.iter().any(ek_var),
        "hazirla" => beni && t.iter().any(|s| genel_mi(s)),
        "calisalim" => konu_var(&t),
        "istiyorum" if onceki == "calismak" => {
            t.pop();
            konu_var(&t)
        }
        _ => false,
    };
    if !uygun {
        return None;
    }
    // Soru sayisi yalniz "5 soru", "10 tane" gibi yazilinca; "matematik 1" dersin adidir.
    let mut adet = VARSAYILAN_ADET;
    if let Some(i) = t.iter().skip(1).position(|s| matches!(s.as_str(), "soru" | "tane" | "adet")) {
        if let Some(n) = sayi(&t[i]).filter(|n| *n > 0) {
            // "on beş" iki sozcuktur.
            let on = i.checked_sub(1).map(|o| t[o].as_str()).filter(|_| n < 10 && t[i].parse::<usize>().is_err());
            let on = match on {
                Some("on") => 10,
                Some("yirmi") => 20,
                _ => 0,
            };
            adet = (on + n).min(EN_COK_ADET);
            t.remove(i);
            if on > 0 {
                t.remove(i - 1);
            }
        }
    }
    t.retain(|s| !DOLGU.contains(&s.as_str()) && !(EKLER.contains(&s.as_str()) && s.parse::<u32>().is_err()));
    if t.len() > 5 {
        return None;
    }
    // Kucuk yalin sayi ders adina sayilir ("matematik 1").
    let soru = if adet <= DERS_NO { " soru" } else { "" };
    Some(if t.is_empty() { "/calis ders".into() } else { format!("/calis {} {adet}{soru}", t.join(" ")) })
}

fn sayi(s: &str) -> Option<usize> {
    let yazi = ["bir", "iki", "uc", "dort", "bes", "alti", "yedi", "sekiz", "dokuz", "on"];
    s.parse().ok().or_else(|| yazi.iter().position(|y| *y == s).map(|i| i + 1)).or(match s {
        "onbes" => Some(15),
        "yirmi" => Some(20),
        _ => None,
    })
}

struct Aday {
    puan: u32,
    zaman: SystemTime,
    boyut: u64,
    yol: PathBuf,
}

/// Konuya uyan pdf/md/txt dosyalari, en uygunu basta.
pub fn ara(kokler: &[PathBuf], konu: &str) -> Vec<PathBuf> {
    let aranan: Vec<String> = sozcukler(konu).into_iter().filter(|s| !matches!(s.as_str(), "pdf" | "md" | "txt")).collect();
    let (genel, ozel): (Vec<String>, Vec<String>) = aranan.into_iter().partition(|s| genel_mi(s));
    if ozel.is_empty() && genel.iter().all(|g| ["ders", "sinav", "konu", "not"].iter().any(|b| g.starts_with(b))) {
        return Vec::new();
    }
    let mut adaylar = Vec::new();
    for k in kokler {
        // Dev bir klasor oteki koklerin payini yemesin.
        let mut kalan = EN_COK_GIRDI / kokler.len();
        gez(k, &mut Vec::new(), 0, &mut kalan, &mut |yol, klasorler, meta| {
            if let Some(puan) = puanla(yol, klasorler, &ozel, &genel) {
                let zaman = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
                adaylar.push(Aday { puan, zaman, boyut: meta.len(), yol: yol.to_path_buf() });
            }
        });
    }
    adaylar.sort_by(|a, b| b.puan.cmp(&a.puan).then(b.zaman.cmp(&a.zaman)).then_with(|| a.yol.cmp(&b.yol)));
    // Ayni dosyanin baska klasordeki kopyasi bir kez denenir.
    let ad = |a: &Aday| fold(&a.yol.file_name().unwrap_or_default().to_string_lossy());
    let mut gorulen = std::collections::HashSet::new();
    adaylar.retain(|a| gorulen.insert((ad(a), a.boyut)));
    // Ayni adli baska surum sona kalir: "başka dosya" once gercekten baska dosyayi acar.
    let mut adlar = std::collections::HashSet::new();
    let (mut adaylar, surumler): (Vec<Aday>, Vec<Aday>) = adaylar.into_iter().partition(|a| adlar.insert(ad(a)));
    adaylar.extend(surumler);
    adaylar.truncate(EN_COK_ADAY);
    adaylar.into_iter().map(|a| a.yol).collect()
}

fn gez(
    klasor: &Path, ust: &mut Vec<String>, derinlik: usize, kalan: &mut usize,
    bulundu: &mut dyn FnMut(&Path, &[String], &std::fs::Metadata),
) {
    let Ok(rd) = std::fs::read_dir(klasor) else { return };
    for g in rd.flatten() {
        if *kalan == 0 {
            return;
        }
        *kalan -= 1;
        let ad = g.file_name().to_string_lossy().into_owned();
        // Baglantilar izlenmez: file_type baglantiyi klasor saymaz.
        let Ok(tur) = g.file_type() else { continue };
        if ad.starts_with(['.', '~', '$']) {
            continue;
        }
        if tur.is_dir() {
            let f = fold(&ad);
            if derinlik < EN_DERIN && !matches!(f.as_str(), "node_modules" | "target" | "venv" | "tmp" | "temp" | "build" | "dist") {
                ust.push(f);
                gez(&g.path(), ust, derinlik + 1, kalan, bulundu);
                ust.pop();
            }
        } else if tur.is_file() {
            let yol = g.path();
            let uz = yol.extension().and_then(|u| u.to_str()).unwrap_or_default().to_ascii_lowercase();
            if matches!(uz.as_str(), "pdf" | "md" | "txt") {
                if let Some(m) = g.metadata().ok().filter(|m| m.len() <= EN_BUYUK_DOSYA) {
                    bulundu(&yol, ust, &m);
                }
            }
        }
    }
}

/// Aranan sozcuk bu parcalarda ne kadar geciyor: 0 yok, 2 bas kismi, 3 kendisi.
fn uyum(aranan: &str, parcalar: &[String]) -> u32 {
    govdeler(aranan).map(|g| {
        let sayi = g.bytes().all(|b| b.is_ascii_digit());
        parcalar.iter().map(|p| {
            if p == g { 3 } else if !sayi && g.chars().count() >= 4 && p.starts_with(g) { 2 } else { 0 }
        }).max().unwrap_or(0)
    }).max().unwrap_or(0)
}

fn puanla(yol: &Path, klasorler: &[String], ozel: &[String], genel: &[String]) -> Option<u32> {
    let ad = sozcukler(&yol.file_stem()?.to_string_lossy());
    let ust: Vec<String> = klasorler.iter().flat_map(|k| sozcukler(k)).collect();
    // Ad, klasorden cok sayilir.
    let bak = |s: &String| (uyum(s, &ad) * 4).max(uyum(s, &ust) * 2);
    let gerekli = if ozel.is_empty() { genel } else { ozel };
    let puanlar: Vec<u32> = gerekli.iter().map(bak).collect();
    // Tek basina sayi ("matematik 1" icindeki 1) dersi belirlemez.
    let sozcuk_uydu = gerekli.iter().zip(&puanlar).any(|(s, p)| *p > 0 && s.parse::<u32>().is_err());
    let uyan = puanlar.iter().filter(|p| **p > 0).count();
    if !sozcuk_uydu || uyan * 2 < gerekli.len() || ozel.is_empty() && uyan < gerekli.len() {
        return None;
    }
    let mut puan = puanlar.iter().sum::<u32>();
    if !ozel.is_empty() {
        puan += genel.iter().filter(|s| uyum(s, &ad) > 0).count() as u32 * 2;
    }
    if ad.iter().any(|p| ANLATIM.iter().any(|a| p.starts_with(a))) {
        puan += 3;
    }
    Some(puan)
}
